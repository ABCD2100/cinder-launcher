//! Optional Bluetooth transport. Runs on the existing audio worker so USB
//! and wireless can never drain the mixer rings concurrently.
use super::super::{Feedback, playstation::BluetoothOutput};
use super::{bluetooth::Encoder, *};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode { Off, Haptics, Speaker }

fn mode(raw: Option<&str>) -> Mode {
    match raw.map(str::trim) {
        Some("speaker") => Mode::Speaker,
        Some("haptics") => Mode::Haptics,
        _ => Mode::Off,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Quality { #[default] Normal, Buffered, NoSpeaker, Fallback }

impl Quality {
    fn lower(self) -> Self {
        match self {
            Self::Normal => Self::Buffered,
            Self::Buffered => Self::NoSpeaker,
            _ => Self::Fallback,
        }
    }
}

pub(super) struct Player {
    mode: Mode,
    last: Option<u64>,
    quality: Quality,
}

struct Playing;

impl Drop for Playing {
    fn drop(&mut self) {
        invalidate_stream();
        sync_ps5_layers();
        clear_rings();
    }
}

fn drain(ring: &mut Option<Ring>, out: &mut [[f32; 2]], backlog: usize) {
    let n = ring.as_mut().map_or(0, |r| {
        r.trim(backlog);
        r.pop_into(out)
    });
    out[n..].fill([0.0; 2]);
}

impl Player {
    pub(super) fn from_env() -> Self {
        Self {
            mode: mode(std::env::var("CINDER_DS_BLUETOOTH").ok().as_deref()),
            last: None,
            quality: Quality::Normal,
        }
    }

    /// A failed connection stays on ordinary motors until a new connection
    /// ID arrives. No global audio-device change or forced Bluetooth disconnect.
    pub(super) fn play(&mut self) -> bool {
        if self.mode == Mode::Off || !any_endpoint_feature_wanted() || SPEAKER_READERS.load(Ordering::Acquire) != 0 {
            return false;
        }
        let exclude = if self.quality == Quality::Fallback { self.last } else { None };
        let Some(pad) = BluetoothOutput::connect(exclude) else { return false };
        if self.last != Some(pad.id) {
            self.quality = Quality::Normal;
            self.last = Some(pad.id);
        }
        let speaker = self.wants_speaker();
        if !speaker && !haptics_active() { return false; }
        if !self.stream(&pad, speaker) && pad.current() && !STOPPING.load(Ordering::Acquire) {
            self.quality = self.quality.lower();
            tracing::warn!(level = ?self.quality, "DualSense Bluetooth audio: output failed or repeatedly missed deadlines");
        }
        true
    }

    fn wants_speaker(&self) -> bool {
        self.mode == Mode::Speaker && self.quality != Quality::NoSpeaker && SPEAKER.load(Ordering::Acquire)
    }

    fn stream(&self, pad: &BluetoothOutput, speaker: bool) -> bool {
        let Some(mut encoder) = Encoder::new(speaker) else { return false };
        let mut bytes = Vec::with_capacity(pad.report_capacity().max(547));
        let n = encoder.frames();
        if !(1..=BACKLOG).contains(&n) { return false; }
        let period = Duration::from_secs_f64(n as f64 / f64::from(RATE));
        let mut hands = vec![[0.0; 2]; n];
        let mut voice = hands.clone();
        let mut synth = RumbleSynth::new();
        let mut band = band::Band::new();
        let mut applied = Feedback::current();
        let mut misses = 0u8;
        let mut playing = None;
        clear_rings();
        let backlog = if self.quality == Quality::Normal { n + FRAME } else { BACKLOG };
        let mut limiter = SpeakerStats::default();
        let mut logged = Instant::now();
        let mut deadline = Instant::now();
        while pad.current() && !STOPPING.load(Ordering::Acquire)
            && SPEAKER_READERS.load(Ordering::Acquire) == 0 && speaker == self.wants_speaker()
        {
            if deadline.elapsed() > Duration::from_millis(50) {
                return false;
            }
            let feedback = Feedback::current();
            let enabled = haptics_active();
            if !enabled && !speaker { break; }
            if applied != feedback || !enabled {
                synth = RumbleSynth::new();
                band.reset();
                applied = feedback;
            }
            drain(&mut lock(), &mut hands, backlog);
            if enabled && feedback.allows() {
                let gain = f32::from_bits(GAIN.load(Ordering::Relaxed));
                let mix = f32::from_bits(RUMBLE_MIX.load(Ordering::Relaxed));
                let (low, high) = current_rumble();
                for sample in &mut hands {
                    *sample = band.push(synth.process_frame(*sample, gain, low, high, mix));
                }
            } else {
                hands.fill([0.0; 2]);
            }
            if speaker {
                drain(&mut lock_speaker(), &mut voice, backlog);
                let gain = f32::from_bits(SPK_GAIN.load(Ordering::Relaxed));
                if LOG.load(Ordering::Relaxed) {
                    limiter.observe(&voice, gain);
                    if logged.elapsed() >= Duration::from_secs(5) {
                        limiter.report("Bluetooth");
                        logged = Instant::now();
                    }
                }
                for channel in voice.iter_mut().flatten() {
                    *channel = limit_at(*channel * gain, SPEAKER_KNEE);
                }
            }
            let Some(()) = encoder.encode_into(&hands, &voice, &mut bytes) else { return false };
            if STOPPING.load(Ordering::Acquire) || speaker != self.wants_speaker() { break; }
            if !pad.send(&mut bytes) { return false; }
            if playing.is_none() {
                // Do not divert game audio until the first write has succeeded.
                BT_SPEAKER.store(speaker, Ordering::Release);
                BT_PAD.store(pad.id, Ordering::Release);
                PLAYING.store(true, Ordering::Release);
                playing = Some(Playing);
                refresh_route_six();
                if self.quality == Quality::Buffered {
                    deadline += period;
                }
                tracing::info!(speaker, frames = n, quality = ?self.quality, "DualSense Bluetooth audio active");
            }
            sync_ps5_layers();
            deadline += period;
            let now = Instant::now();
            if now >= deadline {
                misses += 1;
                if misses >= 4 { return false; }
                deadline = now;
            } else {
                misses = misses.saturating_sub(1);
                std::thread::sleep(deadline - now);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wireless_is_opt_in_and_degrades_to_hid() {
        for value in [None, Some("off"), Some("true"), Some("unknown")] {
            assert_eq!(mode(value), Mode::Off);
        }
        assert_eq!(mode(Some("speaker")), Mode::Speaker);
        assert_eq!(mode(Some("haptics")), Mode::Haptics);
        assert_eq!(Quality::Normal.lower().lower(), Quality::NoSpeaker);
        assert_eq!(Quality::NoSpeaker.lower().lower(), Quality::Fallback);
    }

    #[test]
    fn underflow_is_silent_and_old_audio_is_trimmed() {
        let mut ring = Some(Ring::new(8));
        ring.as_mut().unwrap().push(&[1., 2., 3.], &[4., 5., 6.]);
        let mut output = [[9.0; 2]; 3];
        drain(&mut ring, &mut output, 2);
        assert_eq!(output, [[2., 5.], [3., 6.], [0., 0.]]);
        drain(&mut ring, &mut output, 2);
        assert_eq!(output, [[0.; 2]; 3]);
    }
}

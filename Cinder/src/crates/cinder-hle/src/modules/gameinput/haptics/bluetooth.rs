//! DualSense Bluetooth media reports, including the report ID and CRC but no
//! Windows HID write padding. The caller paces writes at frames() / 48_000 s
//! and creates a new encoder when restarting a stream after a gap (>50 ms).
//!
//! Wire references (use the paired D5/D2 speaker layout throughout):
//! https://github.com/vingt-2/dualsense-companion/blob/6840578dcd6e69eff7c678e4cbce12249cb9e777/haptics.py#L10-L42
//! https://github.com/vingt-2/dualsense-companion/blob/6840578dcd6e69eff7c678e4cbce12249cb9e777/media.py#L27-L73
//! https://github.com/vingt-2/dualsense-companion/blob/6840578dcd6e69eff7c678e4cbce12249cb9e777/bridge.py#L147-L172
//! Timing cross-check (different D2/D3 layout):
//! https://github.com/Jindantesparda/dualsense_BT_audio/blob/8a75d15885147eb98d47948ba17ec69e091612bb/src/ds5.h#L3-L32

use opus_pure::{Application, OpusEncoder, RateControl};
use zlib_rs::crc32::crc32;

const DECIMATION: usize = 48_000 / 3_000;
const BLOCK: usize = 32 * DECIMATION;
const OPUS_FRAMES: usize = 480;
const OPUS_BYTES: usize = 200;

// This encoder already uses a 32-block field for 0x32 reports. Leave
// paired speaker/haptics (0x39) and the USB endpoint alone.
fn buffer_field(raw: Option<&str>) -> u8 {
    raw.and_then(|value| value.trim().parse::<u32>().ok())
        .map_or(32, |value| value.clamp(8, 255) as u8)
}

pub(crate) struct Encoder {
    buffer: u8,
    opus: Option<OpusEncoder>,
    packet: u8,
}

impl Encoder {
    pub(crate) fn new(speaker: bool) -> Option<Self> {
        let opus = if speaker {
            let mut codec = OpusEncoder::new(48_000, 2, Application::RestrictedLowDelay).ok()?;
            codec.rate_control = RateControl::Cbr;
            codec.bitrate_bps = 160_000;
            codec.complexity = 5;
            Some(codec)
        } else {
            None
        };
        let buffer = buffer_field(std::env::var("CINDER_DS_BT_HAPTICS_BUFFER").ok().as_deref());
        Some(Self { opus, packet: 0, buffer })
    }

    /// Input stereo frames per active stream (10 2/3 or 21 1/3 ms).
    pub(crate) fn frames(&self) -> usize {
        if self.opus.is_some() {
            2 * BLOCK
        } else {
            BLOCK
        }
    }

    /// Supply exactly one period of gain-adjusted PCM, using zeros for muted
    /// channels. In haptics-only mode the speaker slice is ignored.
    pub(crate) fn encode_into(&mut self, haptics: &[[f32; 2]], speaker: &[[f32; 2]], report: &mut Vec<u8>) -> Option<()> {
        report.clear();
        let frames = self.frames();
        if haptics.len() != frames || (self.opus.is_some() && speaker.len() != frames) {
            return None;
        }

        // The high nibble counts reports. The config counter counts 32-frame
        // haptic blocks. Both start at zero, with mic off and pad input on.
        let tag = self.packet << 4;
        let report_len = if self.opus.is_some() { 547 } else { 142 };
        if let Some(codec) = &mut self.opus {
            let counter = self.packet.wrapping_mul(2);
            report.extend([0x39, tag, 0x91, 6, 0x7e, 0x51, 0x1f, 0x62, 0x3c, counter]);
            report.extend([0xd5, OPUS_BYTES as u8]);
            for block in speaker.chunks_exact(BLOCK) {
                let pcm = speaker_pcm(block);
                let mut encoded = [0; OPUS_BYTES];
                if codec.encode(&pcm, OPUS_FRAMES, &mut encoded).ok()? != OPUS_BYTES {
                    return None;
                }
                report.extend(encoded);
            }
            report.extend([0xd2, 64]);
        } else {
            report.extend([0x32, tag, 0x91, 7, 0xfe, 0, 0, 0, 0, self.buffer, self.packet]);
            report.extend([0x92, 64]);
        }

        // Average before decimation, preserving signed L/R interleaving.
        for chunk in haptics.chunks_exact(DECIMATION) {
            for channel in 0..2 {
                let sum: f32 = chunk.iter().map(|frame| sample(frame[channel])).sum();
                let scaled = sum * (128.0 / DECIMATION as f32);
                report.push(scaled.round() as i8 as u8);
            }
        }

        // HIDP output prefix participates in CRC only. Reserved bytes before
        // the trailer are covered even when the HID writer later pads to 547.
        report.resize(report_len - 4, 0);
        let crc = crc32(crc32(0, &[0xa2]), report);
        report.extend(crc.to_le_bytes());
        self.packet = self.packet.wrapping_add(1);
        Some(())
    }

    #[cfg(test)]
    fn encode(&mut self, haptics: &[[f32; 2]], speaker: &[[f32; 2]]) -> Option<Vec<u8>> {
        let mut report = Vec::new();
        self.encode_into(haptics, speaker, &mut report)?;
        Some(report)
    }
}

fn sample(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

// The speaker consumes 480 samples in the time of 512 input frames (45 kHz
// effective playback). Sample at a 16:15 ratio with no fractional carry
// across blocks. Feed the mono driver both channels of the same downmix.
fn speaker_pcm(block: &[[f32; 2]]) -> [f32; 2 * OPUS_FRAMES] {
    let mono = |[l, r]: [f32; 2]| (sample(l) + sample(r)) * 0.5;
    let mut pcm = [0.0; 2 * OPUS_FRAMES];
    for (i, pair) in pcm.chunks_exact_mut(2).enumerate() {
        let pos = i * BLOCK;
        let index = pos / OPUS_FRAMES;
        let fraction = (pos % OPUS_FRAMES) as f32 / OPUS_FRAMES as f32;
        let a = mono(block[index]);
        let b = mono(block[index + 1]);
        pair.fill(a + (b - a) * fraction);
    }
    pcm
}

#[cfg(test)]
mod tests {
    use super::*;
    use opus_pure::OpusDecoder;

    #[test]
    fn haptic_buffer_overrides_are_bounded_and_covered_by_crc() {
        for (raw, expected) in [(None, 32), (Some("bad"), 32), (Some("-1"), 32), (Some("0"), 8),
                                (Some(" 64 "), 64), (Some("999"), 255)] {
            let mut encoder = Encoder::new(false).unwrap();
            encoder.buffer = buffer_field(raw);
            let report = encoder.encode(&[[0.0; 2]; 512], &[]).unwrap();
            assert_eq!(report[9], expected);
            assert_eq!(&report[138..], &crc32(crc32(0, &[0xa2]), &report[..138]).to_le_bytes());
        }
    }

    #[test]
    fn haptics_windows_length_crc_and_wrap() {
        let mut encoder = Encoder::new(false).unwrap();
        encoder.buffer = buffer_field(None);
        assert_eq!(encoder.frames(), 512);
        let silence = [[0.0; 2]; 512];
        assert!(encoder.encode(&silence[..511], &[]).is_none());
        let p = encoder.encode(&silence, &[]).unwrap();
        assert_eq!(p.len(), 142);
        assert_eq!(
            &p[..13],
            &[0x32, 0, 0x91, 7, 0xfe, 0, 0, 0, 0, 32, 0, 0x92, 64]
        );
        assert!(p[13..138].iter().all(|&b| b == 0));
        // Independent Python zlib.crc32 over A2, the header and 125 zeros.
        assert_eq!(&p[138..], &[0xd8, 0xb5, 0xdb, 0x16]);
        encoder.packet = 255;
        for expected in [255, 0, 1] {
            let p = encoder.encode(&silence, &[]).unwrap();
            assert_eq!((p[1], p[10]), (expected << 4, expected));
        }
    }

    #[test]
    fn haptics_average_round_clip_and_preserve_channels() {
        let mut input = [[0.0; 2]; 512];
        input[0] = [1.0, -1.0];
        input[16..32].fill([-2.0, 2.0]);
        input[32] = [f32::NAN, f32::INFINITY];
        input[511] = [-0.0625, 0.0625];
        let p = Encoder::new(false).unwrap().encode(&input, &[]).unwrap();
        assert_eq!(&p[13..19], &[8, 248, 128, 127, 0, 0]);
        assert_eq!(&p[75..77], &[255, 1]);
    }

    #[test]
    fn paired_audio_has_two_decodable_frames_and_counts_blocks() {
        let mut encoder = Encoder::new(true).unwrap();
        assert_eq!(encoder.frames(), 1024);
        let mut input = [[0.0; 2]; 1024];
        input[512..].fill([0.25, -0.5]);
        assert!(encoder.encode(&input, &input[..1023]).is_none());
        assert!(encoder.encode(&input[..512], &input).is_none());
        let p = encoder.encode(&input, &input).unwrap();
        assert_eq!(p.len(), 547);
        assert_eq!(
            &p[..12],
            &[0x39, 0, 0x91, 6, 0x7e, 0x51, 0x1f, 0x62, 0x3c, 0, 0xd5, 200]
        );
        let mut decoder = OpusDecoder::new(48_000, 2).unwrap();
        let mut pcm = [0.0; 960];
        for frame in [&p[12..212], &p[212..412]] {
            assert_eq!(decoder.decode(frame, 480, &mut pcm).unwrap(), 480);
        }
        assert!(pcm.iter().any(|s| s.abs() > 0.01));
        assert_eq!(&p[412..414], &[0xd2, 64]);
        assert_eq!(&p[414..478], &[0; 64]);
        assert!(p[478..542].chunks_exact(2).all(|lr| lr == [32, 192]));
        assert_eq!(p[542], 0);
        let crc = crc32(0, &[&[0xa2][..], &p[..543]].concat());
        assert_eq!(&p[543..], &crc.to_le_bytes());
        let next = encoder.encode(&input, &input).unwrap();
        assert_eq!((next[1], next[9]), (0x10, 2));
    }
}

#[test]
fn padded_reports_reuse_the_same_wire_buffer() {
    for speaker in [false, true] {
        let mut encoder = Encoder::new(speaker).unwrap();
        let samples = vec![[0.0; 2]; encoder.frames()];
        let mut bytes = Vec::with_capacity(600);
        let ptr = bytes.as_ptr();
        for _ in 0..8 {
            encoder.encode_into(&samples, &samples, &mut bytes).unwrap();
            assert_eq!(bytes.len(), if speaker { 547 } else { 142 });
            let end = bytes.len() - 4;
            assert_eq!(bytes[end..], crc32(crc32(0, &[0xa2]), &bytes[..end]).to_le_bytes());
            bytes.resize(600, 0xa5);
            assert_eq!(ptr, bytes.as_ptr());
        }
    }
}

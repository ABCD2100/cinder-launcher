//! 1.5 kHz anti-aliasing low-pass filter for the 48 kHz DualSense USB actuator
//! stream (channels 3 and 4 only; never applied to the pad speaker).
//!
//! The DualSense drives its voice-coil actuators at 3 kHz by taking every 16th
//! sample of the 48 kHz USB audio stream without pre-filtering, so frequencies
//! above 1.5 kHz fold back into the actuator band as harsh aliasing buzz.
//! A 385-tap Kaiser-windowed sinc filter (beta 5, cutoff 1.3 kHz, 4 ms group
//! delay) stays flat through 1.1 kHz and attenuates tones at or above 1.5 kHz
//! by more than 53 dB.
//!
//! Ported from `Chris346logo/dualsense-ps5-parity` (`dualsense/haptics.rs`,
//! GPL-3.0-or-later).

use std::sync::LazyLock;

use super::RATE;

/// Filter length: 385 taps at 48 kHz (192-sample / 4 ms linear-phase delay).
const TAPS: usize = 385;
const CUTOFF_HZ: f64 = 1300.0;
const BETA: f64 = 5.0;

static FILTER: LazyLock<[f32; TAPS]> = LazyLock::new(|| {
    // Zeroth-order modified Bessel function of the first kind.
    let i0 = |x: f64| {
        let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
        while term > 1e-12 * sum {
            term *= (x / (2.0 * k)).powi(2);
            sum += term;
            k += 1.0;
        }
        sum
    };
    let middle = (TAPS - 1) as f64 / 2.0;
    let cut = 2.0 * CUTOFF_HZ / f64::from(RATE);
    let taps: Vec<f64> = (0..TAPS)
        .map(|n| {
            let m = n as f64 - middle;
            let sinc = if m == 0.0 {
                1.0
            } else {
                (std::f64::consts::PI * cut * m).sin() / (std::f64::consts::PI * cut * m)
            };
            let r = m / middle;
            sinc * i0(BETA * (1.0 - r * r).sqrt()) / i0(BETA)
        })
        .collect();
    let sum: f64 = taps.iter().sum();
    std::array::from_fn(|n| (taps[n] / sum) as f32)
});

/// Per-stream 1.5 kHz low-pass filter on stereo actuator frames.
pub(super) struct Band {
    /// Each channel's last [`TAPS`] samples stored twice so the active window
    /// is always one contiguous slice (oldest first).
    history: Box<[[f32; 2 * TAPS]; 2]>,
    at: usize,
    /// Remaining non-zero tail samples after the last non-silent input.
    tail: usize,
}

impl Band {
    pub(super) fn new() -> Self {
        Self {
            history: Box::new([[0.0; 2 * TAPS]; 2]),
            at: 0,
            tail: 0,
        }
    }

    /// Whether the filter still has non-silent tail energy to flush.
    #[allow(dead_code)]
    pub(super) fn has_tail(&self) -> bool {
        self.tail > 0
    }

    /// Filters one stereo 48 kHz actuator frame (clamping non-finite inputs to 0).
    pub(super) fn push(&mut self, frame: [f32; 2]) -> [f32; 2] {
        let mut active = false;
        for (history, x) in self.history.iter_mut().zip(frame) {
            let x = if x.is_finite() { x.clamp(-1.0, 1.0) } else { 0.0 };
            if x.abs() > 1e-6 {
                active = true;
            }
            history[self.at] = x;
            history[self.at + TAPS] = x;
        }
        self.at = (self.at + 1) % TAPS;
        if active {
            self.tail = TAPS;
        } else {
            self.tail = self.tail.saturating_sub(1);
        }
        let at = self.at;
        self.history
            .each_ref()
            .map(|history| dot(&history[at..at + TAPS], &FILTER[..]).clamp(-1.0, 1.0))
    }

    pub(super) fn reset(&mut self) {
        self.history[0].fill(0.0);
        self.history[1].fill(0.0);
        self.at = 0;
        self.tail = 0;
    }
}

/// `a . b` in eight lanes for clean auto-vectorization.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut lanes = [0f32; 8];
    let (a8, b8) = (a.chunks_exact(8), b.chunks_exact(8));
    let tail: f32 = a8
        .remainder()
        .iter()
        .zip(b8.remainder())
        .map(|(x, y)| x * y)
        .sum();
    for (x, y) in a8.zip(b8) {
        for i in 0..8 {
            lanes[i] += x[i] * y[i];
        }
    }
    lanes.iter().sum::<f32>() + tail
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine_peak(hz: f32) -> f32 {
        let mut band = Band::new();
        let mut peak = 0.0f32;
        for n in 0..(TAPS * 3) {
            let x = (std::f32::consts::TAU * hz * n as f32 / RATE as f32).sin();
            let y = band.push([x, -x]);
            assert!((y[0] + y[1]).abs() < 1e-5);
            if n >= TAPS * 2 {
                peak = peak.max(y[0].abs());
            }
        }
        peak
    }

    #[test]
    fn passes_haptic_band_and_attenuates_above_1500_hz() {
        // 120 Hz & 1000 Hz pass cleanly near unity.
        assert!((sine_peak(120.0) - 1.0).abs() < 0.01);
        assert!((sine_peak(1000.0) - 1.0).abs() < 0.02);
        // 1600 Hz and 2800 Hz (which would alias into 200 Hz at 3 kHz) are >50 dB down (< 0.003).
        assert!(sine_peak(1600.0) < 0.003, "1600 Hz peak too high");
        assert!(sine_peak(2800.0) < 0.003, "2800 Hz peak too high");
    }

    #[test]
    fn reset_clears_tail() {
        let mut band = Band::new();
        band.push([1.0, 1.0]);
        assert!(band.has_tail());
        band.reset();
        assert!(!band.has_tail());
        assert_eq!(band.push([0.0, 0.0]), [0.0, 0.0]);
    }
}

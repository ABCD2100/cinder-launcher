//! DualSense USB audio: actuator haptics (`CINDER_DS_HAPTICS`) on USB
//! channels 3 and 4 (PS5 `PadHaptics` submix + fused rumble + discrete menu
//! taps with 1.5 kHz anti-aliasing low-pass filter) and built-in pad speaker
//! (`CINDER_DS_SPEAKER` / `CINDER_DS_POLICE_RADIO`) on USB channels 1 and 2
//! (PS5 `Pad` group: phone, dial tones, GPS, police radio; or 3.5 mm jack when
//! headphones are plugged in). Haptics and speaker share the 4-channel USB
//! endpoint but are gated independently so disabling actuator haptics does not
//! silence the pad speaker or police radio.
//!
//! Combines:
//! - `skuza-oss/vodka#3451` (`cinder/cinder#3116` + `#1909` + `#550` 5.1/7.1
//!   surround centre fold + review fixes);
//! - `skuza-oss/vodka#1705` (8 ms zero-DC menu tap replacing continuous buzz);
//! - `Chris346logo/dualsense-ps5-parity` (385-tap 1.5 kHz Kaiser-sinc actuator
//!   low-pass filter preventing 3 kHz decimation aliasing).
//!
//! GPL-3.0-or-later, Windows USB wired native path.

use std::f32::consts::TAU;
#[cfg(windows)]
use std::sync::Condvar;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

mod band;
#[cfg(windows)]
mod bluetooth;
#[cfg(windows)]
mod wireless;
#[cfg(windows)]
mod endpoint;
mod menu;

/// The mixer's per-group output step (title offset) and its first 17 bytes
/// (`push rsi; push rdi; push rbx; sub rsp, 0xa0; mov rsi, [rcx+0x7b0]`, all
/// position independent).
const OUTPUT_STEP: usize = 0x4e5_9960;
const OUTPUT_PROLOGUE: [u8; 17] = [
    0x56, 0x57, 0x53, 0x48, 0x81, 0xec, 0xa0, 0x00, 0x00, 0x00, 0x48, 0x8b, 0xb1, 0xb0, 0x07, 0x00,
    0x00,
];
/// The mix group manager (a pointer, title offset) and the `PadHaptics`
/// group's index (u16, a field of the audio engine object at 0x14aa31d00).
const MANAGER: usize = 0xa92_4088;
const PAD_HAPTICS_ID: usize = 0xaa3_6944;
/// In the manager: group count (u32) and the groups (pointer).
const GROUP_COUNT: usize = 0x14;
const GROUPS: usize = 0x18;
const GROUP_SIZE: usize = 0x820;
/// In a group: channel buffer pointers, channel count, output object,
/// output (send) count.
const GROUP_BUFFERS: usize = 0x670;
const BUFFERS_MAX: usize = 36;
const GROUP_CHANNELS: usize = 0x7d0;
const GROUP_OUTPUT: usize = 0x7b0;
const GROUP_SENDS: usize = 0x7cc;
/// In the manager: how many groups its array has room for (u32, 132).
const GROUP_CAPACITY: usize = 0x10;
/// In the manager: the groups the mixer runs without an output (pointers)
/// and their count (i32), which `register_group` appends to.
const REGISTERED: usize = 0x1240;
const REGISTERED_COUNT: usize = 0x12d0;
const REGISTERED_MAX: i32 = ((REGISTERED_COUNT - REGISTERED) / 8) as i32;

/// `PadHaptics`'s maker tail-calls `register_group(manager, group)`:
/// `jmp 0x1458fbaa0`, pointed at [`after_pad_haptics`] to also make `Pad`.
const PAD_HAPTICS_TAIL: usize = 0x5cb_302b;
const PAD_HAPTICS_TAIL_BYTES: [u8; 5] = [0xe9, 0x70, 0x8a, 0xc4, 0xff];
const REGISTER_GROUP: usize = 0x58f_baa0;
const REGISTER_GROUP_PROLOGUE: [u8; 7] = [0x48, 0x63, 0x81, 0xd0, 0x12, 0x00, 0x00];
const CREATE_GROUP: usize = 0x180_e380;
const CREATE_GROUP_PROLOGUE: [u8; 12] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x38,
];
/// Route switch jump table (i32 offsets from table, routes 2..=14).
const ROUTE_TABLE: usize = 0x674_f470;
const ROUTE_FIRST: usize = 2;
const ROUTE_SPEAKER: usize = 6;
const ROUTE_HAPTICS: usize = 7;
const ROUTE_NONE_TARGET: usize = 0x4de_7317;
const ROUTE_HAPTICS_TARGET: usize = 0x4de_7344;
/// Voice path route 6 -> 2 rewrite (`mov edi, 2; jmp 0x144de67b8`).
const ROUTE_REWRITE: usize = 0x4de_69cf;
const ROUTE_REWRITE_BYTES: [u8; 10] = [0xbf, 0x02, 0x00, 0x00, 0x00, 0xe9, 0xdf, 0xfd, 0xff, 0xff];
const ROUTE_REWRITE_NEXT: usize = 0x4de_67b8;
/// Voice path route 6 skip branch (`je 0x144de6fbc`), NOP'd so route 6 uses
/// the ordinary send when the pad speaker is active.
const ROUTE6_BRANCH: usize = 0x4de_6bc0;
const ROUTE6_BRANCH_BYTES: [u8; 6] = [0x0f, 0x84, 0xf6, 0x03, 0x00, 0x00];
const NOP6: [u8; 6] = [0x66, 0x0f, 0x1f, 0x44, 0x00, 0x00];

/// PS5 haptics layers gate (`CINDER_HAPTICS_PS5_LAYERS`, default on): patches
/// `jne +6` to `jmp +6` while DualSense haptics play so global audio variable
/// `0x78271aca` becomes 1.0 as on PS5 (collisions, wheels, surfaces, boats).
const PS5_LAYERS_GATE: usize = 0x43_b9e0;
const PS5_LAYERS_GATE_BYTES: [u8; 2] = [0x75, 0x06];
const PS5_LAYERS_GATE_PATCH: [u8; 2] = [0xeb, 0x06];
static PS5_LAYERS_AT: AtomicUsize = AtomicUsize::new(0);
static PS5_LAYERS_ON: Mutex<bool> = Mutex::new(false);
static PS5_LAYERS_PATCHED: AtomicBool = AtomicBool::new(false);

/// Police radio on the pad speaker (`CINDER_DS_POLICE_RADIO`, default on).
const RADIO_GROUP_STORE: usize = 0xb9_a3bd;
const RADIO_GROUP_STORE_BYTES: [u8; 9] = [0x66, 0x41, 0x89, 0x84, 0x24, 0x82, 0x03, 0x00, 0x00];
const RADIO_GROUP_STORE_NEXT: usize = RADIO_GROUP_STORE + RADIO_GROUP_STORE_BYTES.len();
const RADIO_ROUTE_STORE: [u8; 9] = [0x41, 0xc6, 0x84, 0x24, 0x94, 0x03, 0x00, 0x00, 0x06];
const RADIO_UPDATE: usize = 0xb9_9f80;
const RADIO_UPDATE_PROLOGUE: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xec, 0x08,
    0x04, 0x00, 0x00,
];
const RADIO_SOUND_B: usize = 0x18;
const SOUND_OF_HANDLE: usize = 0x4da_31b0;
const SOUND_OF_HANDLE_PROLOGUE: [u8; 5] = [0x44, 0x0f, 0xb6, 0x41, 0x06];
const SOUND_STOP: usize = 0x95_19a0;
const SOUND_STOP_PROLOGUE: [u8; 6] = [0x41, 0x56, 0x56, 0x57, 0x55, 0x53];
const SOUND_STOP_HASH: u32 = 0x7585_d45d;

/// 6-channel `Pad` group (FL, FR, SL, SR, C, LFE) so 5.1/7.1 centre-panned
/// route 6 sounds are captured and folded to stereo (`#550`).
const PAD_CHANNELS: u32 = 6;
const CENTRE: usize = 4;
const CENTRE_FOLD: f32 = 0.707;
const OUTPUT_LAYOUT: usize = 0x9ab_3c74;

/// Samples per channel in a mixer frame.
const FRAME: usize = 256;
/// The mixer's and the controller's rate.
const RATE: u32 = 48_000;
/// Ring capacity in stereo frames (~85 ms); older audio is dropped beyond it.
const RING: usize = 4096;
/// Most frames kept waiting for the player (~43 ms).
const BACKLOG: usize = 2048;
/// Matches PS5 `Haptics_PS5_Gain` (+20 dB) with soft-knee limiting.
const DEFAULT_GAIN_DB: f32 = 20.0;
const DEFAULT_RUMBLE_MIX: f32 = 0.65;
const LIMITER_KNEE: f32 = 0.75;
const SPEAKER_KNEE: f32 = 0.85;

static IMAGE: AtomicUsize = AtomicUsize::new(0);
static TRAMPOLINE: AtomicUsize = AtomicUsize::new(0);
static HOOKED: AtomicBool = AtomicBool::new(false);
static PLAYER_STARTED: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static STREAMING: AtomicBool = AtomicBool::new(false);
/// Disables USB actuator haptics on channels 3–4 (PadHaptics, rumble fusion,
/// menu taps, and PS5 haptics layers) independently of the pad speaker on
/// channels 1–2.
static HAPTICS_DISABLED: AtomicBool = AtomicBool::new(false);
static STOPPING: AtomicBool = AtomicBool::new(false);
static LOG: AtomicBool = AtomicBool::new(false);
static DESCRIBED: AtomicBool = AtomicBool::new(false);
/// Linear actuator gain, as f32 bits.
static GAIN: AtomicU32 = AtomicU32::new(0);
/// Synthesized rumble mix level (`0.0..=1.5`), as f32 bits.
static RUMBLE_MIX: AtomicU32 = AtomicU32::new(0);
/// Current motors request for the wired DualSense playing the USB stream.
static RUMBLE_LEVELS: AtomicU64 = AtomicU64::new(0);
/// 1.5 kHz anti-aliasing low-pass filter on USB actuator channels 3 and 4.
static LOWPASS: AtomicBool = AtomicBool::new(true);
/// Whether channels 1 and 2 (the pad's speaker) play the `Pad` group.
static SPEAKER: AtomicBool = AtomicBool::new(true);
/// Whether the controller's USB audio endpoint is currently streaming.
static PLAYING: AtomicBool = AtomicBool::new(false);
/// Wired DualSense readers open in `playstation.rs`.
static SPEAKER_READERS: AtomicUsize = AtomicUsize::new(0);
// Reader count alone cannot detect a disconnect/reconnect between audio buffers.
#[cfg(any(windows, test))]
static READER_GENERATION: AtomicU64 = AtomicU64::new(0);
/// The `Pad` mix group (0: none yet), its index, and the manager.
static PAD_GROUP: AtomicUsize = AtomicUsize::new(0);
static PAD_ID: AtomicU32 = AtomicU32::new(0);
static PAD_MANAGER: AtomicUsize = AtomicUsize::new(0);
static PAD_DESCRIBED: AtomicBool = AtomicBool::new(false);
static OUTPUT_LAYOUT_AT: AtomicUsize = AtomicUsize::new(0);
static ROUTED: AtomicU32 = AtomicU32::new(0);
static ROUTE_SLOT: AtomicUsize = AtomicUsize::new(0);
static RADIO: AtomicBool = AtomicBool::new(true);
static RADIO_SLOT: AtomicUsize = AtomicUsize::new(0);
static RADIO_GEN: AtomicU32 = AtomicU32::new(0);
static RADIO_WAS_ON: AtomicBool = AtomicBool::new(false);
static RADIO_SEEN: Mutex<Vec<(usize, u32)>> = Mutex::new(Vec::new());
static RADIO_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static RADIO_BASE: AtomicUsize = AtomicUsize::new(0);
/// Speaker gain, as f32 bits (linear; 0x3f80_0000 is 1.0 / 0 dB).
static SPK_GAIN: AtomicU32 = AtomicU32::new(0x3f80_0000);

// Menu single-tap handoff (`skuza-oss/vodka#1705`): only hand off a single
// wired DualSense on a running 48 kHz 4-channel USB stream while in a menu.
const NO_PAD: u64 = u64::MAX;
static MENU_PAD: AtomicU64 = AtomicU64::new(NO_PAD);
static USB_READY: AtomicBool = AtomicBool::new(false);
static BT_PAD: AtomicU64 = AtomicU64::new(NO_PAD);
static BT_SPEAKER: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
pub(super) fn bluetooth_owns(id: u64) -> bool {
    BT_PAD.load(Ordering::Acquire) == id && haptics_active()
}

#[cfg(windows)]
pub(super) fn bluetooth_speaker(id: u64) -> bool {
    BT_PAD.load(Ordering::Acquire) == id && BT_SPEAKER.load(Ordering::Acquire)
}

fn haptics_active() -> bool {
    ACTIVE.load(Ordering::Acquire)
        && !HAPTICS_DISABLED.load(Ordering::Acquire)
        && !STOPPING.load(Ordering::Acquire)
}

pub(super) fn observe_menu(candidate: Option<u64>) {
    let id = candidate
        .filter(|_| {
            USB_READY.load(Ordering::Acquire)
                && haptics_active()
                && crate::mousehook::menu_or_paused().is_some()
        })
        .unwrap_or(NO_PAD);
    MENU_PAD.store(id, Ordering::Release);
}

pub(super) fn menu_for(id: u64) -> bool {
    MENU_PAD.load(Ordering::Acquire) == id && haptics_active() && USB_READY.load(Ordering::Acquire)
}

pub(super) fn menu_request(id: u64, request: Option<super::Motors>) {
    let mut guard = lock();
    let Some(ring) = guard.as_mut() else {
        return;
    };
    match request {
        Some(motors) if menu_for(id) => ring.menu = Some((id, motors)),
        None if ring.menu.is_some_and(|(owner, _)| owner == id) => ring.menu = None,
        _ => {}
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HapticsSetting {
    Off,
    Auto,
    ForceOn,
}

fn parse_haptics_setting(raw: Option<&str>) -> HapticsSetting {
    let Some(val) = raw.map(str::trim) else {
        return HapticsSetting::Auto;
    };
    if val.is_empty() {
        return HapticsSetting::Auto;
    }
    if val == "0"
        || val.eq_ignore_ascii_case("off")
        || val.eq_ignore_ascii_case("false")
        || val.eq_ignore_ascii_case("no")
    {
        return HapticsSetting::Off;
    }
    if val == "1"
        || val.eq_ignore_ascii_case("on")
        || val.eq_ignore_ascii_case("true")
        || val.eq_ignore_ascii_case("yes")
    {
        return HapticsSetting::ForceOn;
    }
    HapticsSetting::Auto
}

fn parse_rumble_mix(raw: Option<&str>) -> f32 {
    let Some(val) = raw.map(str::trim) else {
        return DEFAULT_RUMBLE_MIX;
    };
    if val.is_empty() {
        return DEFAULT_RUMBLE_MIX;
    }
    if val == "0"
        || val.eq_ignore_ascii_case("off")
        || val.eq_ignore_ascii_case("false")
        || val.eq_ignore_ascii_case("no")
    {
        return 0.0;
    }
    val.parse::<f32>()
        .ok()
        .filter(|v| v.is_finite())
        .map_or(DEFAULT_RUMBLE_MIX, |v| v.clamp(0.0, 1.5))
}

#[cfg(windows)]
fn rumble_mix_from_env() -> f32 {
    parse_rumble_mix(std::env::var("CINDER_HAPTICS_RUMBLE_MIX").ok().as_deref())
}

/// Whether the USB 4-channel WASAPI DualSense actuator haptics stream is
/// currently active (independent of the pad speaker on channels 1–2).
#[cfg(any(windows, test))]
pub(super) fn is_streaming() -> bool {
    STREAMING.load(Ordering::Acquire)
        && ACTIVE.load(Ordering::Acquire)
        && !HAPTICS_DISABLED.load(Ordering::Acquire)
}

/// Whether exactly one wired DualSense HID reader is open.
#[cfg(any(windows, test))]
pub(super) fn one_wired_reader() -> bool {
    SPEAKER_READERS.load(Ordering::Acquire) == 1
}

/// Publishes the title's motor request for the wired DualSense playing USB haptics.
pub(super) fn set_rumble(request: super::Motors) {
    RUMBLE_LEVELS.store(request.0, Ordering::Relaxed);
}

#[cfg(any(windows, test))]
fn current_rumble() -> (f32, f32) {
    let (low, high) = super::Motors(RUMBLE_LEVELS.load(Ordering::Relaxed)).speeds();
    (
        f32::from(low) / f32::from(u16::MAX),
        f32::from(high) / f32::from(u16::MAX),
    )
}

/// C1-continuous soft-knee limiter: transparent for `|x| <= 0.75`, smoothly
/// saturating asymptotically into `(-1.0, 1.0)` above the knee.
pub(super) fn soft_limit(x: f32) -> f32 {
    limit_at(x, LIMITER_KNEE)
}

fn limit_at(x: f32, knee: f32) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    let a = x.abs();
    if a <= knee {
        x
    } else {
        let room = 1.0 - knee;
        let y = knee + room * ((a - knee) / room).tanh();
        y.copysign(x)
    }
}

/// Band-limited stereo VCM waveform synthesizer that fuses `SetRumbleState`
/// scalar levels into the 48 kHz DualSense audio haptics stream with
/// sidechain ducking when authored `PadHaptics` is loud (`cinder#1909`).
pub(super) struct RumbleSynth {
    phase_low: f32,
    phase_high: f32,
    phase_high2: f32,
    env_low: f32,
    env_high: f32,
    pad_env: f32,
}

impl RumbleSynth {
    pub(super) fn new() -> Self {
        Self {
            phase_low: 0.0,
            phase_high: 0.0,
            phase_high2: 0.0,
            env_low: 0.0,
            env_high: 0.0,
            pad_env: 0.0,
        }
    }

    pub(super) fn is_active(&self, target_low: f32, target_high: f32, mix: f32) -> bool {
        mix > 0.0
            && (target_low > 0.0
                || target_high > 0.0
                || self.env_low >= 1e-4
                || self.env_high >= 1e-4)
    }

    pub(super) fn process_frame(
        &mut self,
        pad: [f32; 2],
        pad_gain: f32,
        target_low: f32,
        target_high: f32,
        mix: f32,
    ) -> [f32; 2] {
        const ATTACK: f32 = 0.005_195;
        const RELEASE: f32 = 0.001_157;
        const PAD_ATTACK: f32 = 0.010_363;
        const PAD_RELEASE: f32 = 0.000_417;

        let c_low = if target_low > self.env_low {
            ATTACK
        } else {
            RELEASE
        };
        let c_high = if target_high > self.env_high {
            ATTACK
        } else {
            RELEASE
        };
        self.env_low += (target_low - self.env_low) * c_low;
        self.env_high += (target_high - self.env_high) * c_high;
        if self.env_low < 1e-5 && target_low == 0.0 {
            self.env_low = 0.0;
        }
        if self.env_high < 1e-5 && target_high == 0.0 {
            self.env_high = 0.0;
        }

        let pad_l = pad[0] * pad_gain;
        let pad_r = pad[1] * pad_gain;
        let pad_mag = pad_l.abs().max(pad_r.abs());
        let c_pad = if pad_mag > self.pad_env {
            PAD_ATTACK
        } else {
            PAD_RELEASE
        };
        self.pad_env += (pad_mag - self.pad_env) * c_pad;

        if mix <= 0.0 || (self.env_low < 1e-4 && self.env_high < 1e-4) {
            return [pad_l.clamp(-1.0, 1.0), pad_r.clamp(-1.0, 1.0)];
        }

        let duck = 1.0 - 0.65 * (self.pad_env / 0.35).clamp(0.0, 1.0);
        let inv_rate = 1.0 / RATE as f32;

        let f_low = 52.0 + 16.0 * self.env_low;
        self.phase_low = (self.phase_low + f_low * inv_rate).fract();
        let w_low =
            ((TAU * self.phase_low).sin() + 0.30 * (2.0 * TAU * self.phase_low).sin()) * 0.78;

        let f_high = 145.0 + 40.0 * self.env_high;
        self.phase_high = (self.phase_high + f_high * inv_rate).fract();
        self.phase_high2 = (self.phase_high2 + (f_high * 1.62) * inv_rate).fract();
        let w_high =
            ((TAU * self.phase_high).sin() + 0.28 * (TAU * self.phase_high2).sin()) * 0.78;

        let s_low = self.env_low * w_low;
        let s_high = self.env_high * w_high;
        let scale = mix * duck;
        let synth_l = (s_low * 1.0 + s_high * 0.80) * scale;
        let synth_r = (s_low * 0.85 + s_high * 1.0) * scale;

        [soft_limit(pad_l + synth_l), soft_limit(pad_r + synth_r)]
    }
}

/// Stateful linear resampler for endpoints whose Windows shared-mode mix rate
/// differs from 48 kHz (bypassed when `rate == 48_000`).
pub(super) struct Resampler {
    step: f64,
    pos: f64,
    prev: [f32; 2],
    has_prev: bool,
}

impl Resampler {
    pub(super) fn new(out_rate: u32) -> Self {
        let step = if out_rate == 0 {
            1.0
        } else {
            f64::from(RATE) / f64::from(out_rate)
        };
        Self {
            step,
            pos: 0.0,
            prev: [0.0; 2],
            has_prev: false,
        }
    }

    pub(super) fn process(&mut self, input: &[[f32; 2]], out: &mut [[f32; 2]]) -> usize {
        if input.is_empty() || out.is_empty() {
            return 0;
        }
        let mut written = 0;
        while written < out.len() {
            let idx = self.pos.floor() as isize;
            if idx >= input.len() as isize {
                break;
            }
            let frac = (self.pos - idx as f64) as f32;
            let a = if idx < 0 {
                if self.has_prev { self.prev } else { input[0] }
            } else {
                input[idx as usize]
            };
            let next_idx = idx + 1;
            let b = if next_idx < 0 {
                a
            } else if (next_idx as usize) < input.len() {
                input[next_idx as usize]
            } else {
                break;
            };
            out[written] = [a[0] + (b[0] - a[0]) * frac, a[1] + (b[1] - a[1]) * frac];
            written += 1;
            self.pos += self.step;
        }
        self.prev = input[input.len() - 1];
        self.has_prev = true;
        self.pos = (self.pos - input.len() as f64).max(-1.0);
        written
    }
}

/// Stereo frames from the mixer to the player.
struct Ring {
    menu: Option<(u64, super::Motors)>,
    data: Box<[[f32; 2]]>,
    start: usize,
    len: usize,
    frames: u64,
    dropped: u64,
    peak: f32,
}

impl Ring {
    fn new(capacity: usize) -> Self {
        Self {
            menu: None,
            data: vec![[0.0; 2]; capacity].into_boxed_slice(),
            start: 0,
            len: 0,
            frames: 0,
            dropped: 0,
            peak: 0.0,
        }
    }

    fn push(&mut self, left: &[f32], right: &[f32]) {
        let cap = self.data.len();
        for (&l, &r) in left.iter().zip(right) {
            if self.len == cap {
                self.start = (self.start + 1) % cap;
                self.len -= 1;
                self.dropped += 1;
            }
            self.data[(self.start + self.len) % cap] = [l, r];
            self.len += 1;
            self.peak = self.peak.max(l.abs()).max(r.abs());
        }
        self.frames += 1;
    }

    fn pop_into(&mut self, out: &mut [[f32; 2]]) -> usize {
        let n = out.len().min(self.len);
        let cap = self.data.len();
        for (i, o) in out[..n].iter_mut().enumerate() {
            *o = self.data[(self.start + i) % cap];
        }
        self.start = (self.start + n) % cap;
        self.len -= n;
        n
    }

    fn trim(&mut self, max: usize) {
        if self.len > max {
            let extra = self.len - max;
            self.start = (self.start + extra) % self.data.len();
            self.len = max;
            self.dropped += extra as u64;
        }
    }

    fn clear(&mut self) {
        self.start = 0;
        self.len = 0;
    }
}

static RING_STATE: Mutex<Option<Ring>> = Mutex::new(None);

fn lock() -> std::sync::MutexGuard<'static, Option<Ring>> {
    RING_STATE.lock().unwrap_or_else(|e| e.into_inner())
}

static SPEAKER_RING: Mutex<Option<Ring>> = Mutex::new(None);

fn lock_speaker() -> std::sync::MutexGuard<'static, Option<Ring>> {
    SPEAKER_RING.lock().unwrap_or_else(|e| e.into_inner())
}

fn clear_haptics_ring() {
    if let Some(ring) = lock().as_mut() {
        ring.menu = None;
        ring.clear();
    }
}

fn clear_speaker_ring() {
    if let Some(ring) = lock_speaker().as_mut() {
        ring.clear();
    }
}

#[cfg(any(windows, test))]
fn audio_unavailable() {
    invalidate_stream();
    clear_rings();
    #[cfg(windows)]
    sync_ps5_layers();
}

fn clear_rings() {
    clear_haptics_ring();
    clear_speaker_ring();
}

#[derive(Default)]
struct SpeakerStats {
    limited: u64,
    over: u64,
    peak: f32,
}

impl SpeakerStats {
    fn observe(&mut self, frames: &[[f32; 2]], gain: f32) {
        for sample in frames.iter().flatten() {
            let level = (sample * gain).abs();
            self.limited += u64::from(level > SPEAKER_KNEE);
            self.over += u64::from(level > 1.0);
            self.peak = self.peak.max(level);
        }
    }

    fn report(&mut self, transport: &str) {
        tracing::info!(transport, limited = self.limited, over = self.over,
            peak_dbfs = 20.0 * self.peak.max(1e-9).log10(), "DualSense speaker before limiting");
        *self = Self::default();
    }
}

/// Fills `out` (interleaved `channels` per frame): `speaker` on channels 1–2
/// and `haptics` on channels 3–4.
fn interleave(
    haptics: &[[f32; 2]],
    speaker: &[[f32; 2]],
    gain: f32,
    speaker_gain: f32,
    channels: usize,
    out: &mut [f32],
) {
    out.fill(0.0);
    if channels < 4 {
        return;
    }
    for (i, o) in out.chunks_exact_mut(channels).enumerate() {
        if let Some(frame) = speaker.get(i) {
            o[0] = limit_at(frame[0] * speaker_gain, SPEAKER_KNEE);
            o[1] = limit_at(frame[1] * speaker_gain, SPEAKER_KNEE);
        }
        if let Some(frame) = haptics.get(i) {
            o[2] = (frame[0] * gain).clamp(-1.0, 1.0);
            o[3] = (frame[1] * gain).clamp(-1.0, 1.0);
        }
    }
}

/// Actuator gain range in dB (`CINDER_HAPTICS_GAIN_DB` and F10).
const GAIN_DB_RANGE: std::ops::RangeInclusive<f32> = -24.0..=24.0;

fn linear_gain(db: f32) -> Option<f32> {
    db.is_finite()
        .then(|| 10f32.powf(db.clamp(*GAIN_DB_RANGE.start(), *GAIN_DB_RANGE.end()) / 20.0))
}

fn gain_from_text(text: Option<&str>) -> f32 {
    let db = text
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|db| db.is_finite());
    if let Some(db) = db.filter(|db| !GAIN_DB_RANGE.contains(db)) {
        tracing::warn!(db, "CINDER_HAPTICS_GAIN_DB is outside -24..+24 dB; clamped");
    }
    db.and_then(linear_gain)
        .unwrap_or_else(|| 10f32.powf(DEFAULT_GAIN_DB / 20.0))
}

#[cfg(windows)]
fn gain_from_env() -> f32 {
    gain_from_text(std::env::var("CINDER_HAPTICS_GAIN_DB").ok().as_deref())
}

/// Pad speaker gain range in dB (`CINDER_DS_SPEAKER_GAIN_DB` and F10).
const SPEAKER_GAIN_DB_RANGE: std::ops::RangeInclusive<f32> = -24.0..=6.0;

fn speaker_gain_from_text(text: Option<&str>) -> f32 {
    let db = text
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|db| db.is_finite());
    if let Some(db) = db.filter(|db| !SPEAKER_GAIN_DB_RANGE.contains(db)) {
        tracing::warn!(db, "CINDER_DS_SPEAKER_GAIN_DB is outside -24..+6 dB; clamped");
    }
    let db = db
        .unwrap_or(0.0)
        .clamp(*SPEAKER_GAIN_DB_RANGE.start(), *SPEAKER_GAIN_DB_RANGE.end());
    10f32.powf(db / 20.0)
}

#[cfg(windows)]
fn speaker_gain_from_env() -> f32 {
    speaker_gain_from_text(std::env::var("CINDER_DS_SPEAKER_GAIN_DB").ok().as_deref())
}

/// The `PadHaptics` group, once the title has made it.
///
/// # Safety
/// The title's image is mapped at `base`.
unsafe fn pad_haptics_group(base: usize) -> Option<usize> {
    unsafe {
        let manager = std::ptr::read_volatile((base + MANAGER) as *const usize);
        if manager == 0 {
            return None;
        }
        let id = std::ptr::read_volatile((base + PAD_HAPTICS_ID) as *const u16);
        let count = std::ptr::read_volatile((manager + GROUP_COUNT) as *const u32);
        let groups = std::ptr::read_volatile((manager + GROUPS) as *const usize);
        (id != 0xffff && u32::from(id) < count && groups != 0)
            .then(|| groups + usize::from(id) * GROUP_SIZE)
    }
}

/// In front of the mixer's per-group output step.
#[cfg(windows)]
unsafe extern "system" fn output_step(group: usize) -> usize {
    let feedback = super::Feedback::current();
    if ACTIVE.load(Ordering::Relaxed) {
        let base = IMAGE.load(Ordering::Relaxed);
        // SAFETY: the title's group, on its mixer thread, after its mix.
        unsafe {
            if pad_haptics_group(base) == Some(group) {
                if !HAPTICS_DISABLED.load(Ordering::Relaxed) && feedback.enabled() {
                    take(
                        group,
                        &RING_STATE,
                        Some(feedback),
                        &DESCRIBED,
                        "haptics: first PadHaptics frame",
                    );
                }
            } else if group != 0
                && SPEAKER.load(Ordering::Relaxed)
                && PAD_GROUP.load(Ordering::Relaxed) == group
            {
                take(
                    group,
                    &SPEAKER_RING,
                    None,
                    &PAD_DESCRIBED,
                    "haptics: first Pad (speaker) frame",
                );
            }
        }
    }
    let original = TRAMPOLINE.load(Ordering::Relaxed);
    // SAFETY: trampoline executes the displaced prologue and jumps back.
    unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(usize) -> usize>(original)(group) }
}

/// The title's stereo fold of its 5.1 channels (`0x144dad8e6`).
fn fold(
    [front_left, front_right, side_left, side_right, centre]: [Option<&[f32]>; CENTRE + 1],
) -> [[f32; FRAME]; 2] {
    let side = |front: Option<&[f32]>, side: Option<&[f32]>| {
        std::array::from_fn(|i| {
            let at = |channel: Option<&[f32]>| channel.map_or(0.0, |c| c[i]);
            at(front) + at(side) + CENTRE_FOLD * at(centre)
        })
    };
    [side(front_left, side_left), side(front_right, side_right)]
}

/// Copies the group's frame into `ring`: folds 5.1/7.1 centre into stereo for
/// `Pad`, copies stereo/mono directly for `PadHaptics`.
///
/// # Safety
/// `group` is one of the title's live mix groups during its output step.
unsafe fn take(
    group: usize,
    ring: &Mutex<Option<Ring>>,
    feedback: Option<super::Feedback>,
    described: &AtomicBool,
    what: &str,
) {
    unsafe {
        let channels = std::ptr::read_volatile((group + GROUP_CHANNELS) as *const u32) as usize;
        let buffers = (group + GROUP_BUFFERS) as *const *const f32;
        if LOG.load(Ordering::Relaxed) && !described.swap(true, Ordering::Relaxed) {
            tracing::info!(
                group = format_args!("{group:#x}"),
                channels,
                output = format_args!(
                    "{:#x}",
                    std::ptr::read_volatile((group + GROUP_OUTPUT) as *const usize)
                ),
                sends = std::ptr::read_volatile((group + GROUP_SENDS) as *const u32),
                buffers = (0..channels.min(BUFFERS_MAX))
                    .filter(|&i| !(*buffers.add(i)).is_null())
                    .count(),
                "{what}"
            );
        }
        if channels == 0 {
            return;
        }
        let channel = |i: usize| {
            let buffer = *buffers.add(i);
            (!buffer.is_null()).then(|| std::slice::from_raw_parts(buffer, FRAME))
        };
        let folded;
        let (left, right) = if channels > CENTRE {
            folded = fold(std::array::from_fn(channel));
            (&folded[0][..], &folded[1][..])
        } else {
            let left = channel(0);
            let right = if channels >= 2 { channel(1) } else { left };
            let (Some(left), Some(right)) = (left, right) else {
                return;
            };
            (left, right)
        };
        if let Some(ring) = ring.lock().unwrap_or_else(|e| e.into_inner()).as_mut()
            && feedback.is_none_or(super::Feedback::allows)
        {
            ring.push(left, right);
        }
    }
}

/// Tail-call replacement after `PadHaptics`'s maker: registers `PadHaptics`,
/// then creates and registers the 6-channel `Pad` group.
#[cfg(windows)]
unsafe extern "system" fn after_pad_haptics(manager: usize, group: usize) -> usize {
    let base = IMAGE.load(Ordering::Relaxed);
    let result = unsafe {
        std::mem::transmute::<usize, unsafe extern "system" fn(usize, usize) -> usize>(
            base + REGISTER_GROUP,
        )(manager, group)
    };
    unsafe { make_pad_group(base, manager) };
    result
}

#[cfg(windows)]
unsafe fn make_pad_group(base: usize, manager: usize) {
    if manager == 0 || PAD_MANAGER.swap(manager, Ordering::AcqRel) == manager {
        return;
    }
    unsafe {
        let capacity = std::ptr::read_volatile((manager + GROUP_CAPACITY) as *const u32);
        let count = std::ptr::read_volatile((manager + GROUP_COUNT) as *const u32);
        let registered = std::ptr::read_volatile((manager + REGISTERED_COUNT) as *const i32);
        if count >= capacity || !(0..REGISTERED_MAX).contains(&registered) {
            tracing::warn!(
                count,
                capacity,
                registered,
                "haptics: no room for the Pad group; the pad speaker's sounds stay on the TV"
            );
            return;
        }
        let create = std::mem::transmute::<
            usize,
            unsafe extern "system" fn(usize, *const u8, u32, u8, u8, i32) -> usize,
        >(base + CREATE_GROUP);
        let group = create(manager, c"Pad".as_ptr().cast(), PAD_CHANNELS, 1, 0, -1);
        let groups = std::ptr::read_volatile((manager + GROUPS) as *const usize);
        if group == 0
            || groups == 0
            || group < groups
            || !(group - groups).is_multiple_of(GROUP_SIZE)
        {
            tracing::warn!("haptics: the title did not make the Pad group");
            return;
        }
        let register = std::mem::transmute::<usize, unsafe extern "system" fn(usize, usize) -> usize>(
            base + REGISTER_GROUP,
        );
        register(manager, group);
        let id = ((group - groups) / GROUP_SIZE) as u32;
        PAD_ID.store(id, Ordering::Relaxed);
        PAD_GROUP.store(group, Ordering::Release);
        refresh_route_six();
        tracing::info!(
            id,
            group = format_args!("{group:#x}"),
            "haptics: made the Pad group (route 6, 6-ch surround-safe pad speaker)"
        );
    }
}

fn output_layout() -> Option<u32> {
    let at = OUTPUT_LAYOUT_AT.load(Ordering::Relaxed);
    (at != 0).then(|| unsafe { std::ptr::read_volatile(at as *const u32) })
}

/// Whether the pad speaker plays the `Pad` group now.
/// Independent of actuator haptics (`HAPTICS_DISABLED`) so turning off
/// voice-coil haptics does not silence the controller speaker or police radio.
pub(super) fn speaker_live() -> bool {
    ACTIVE.load(Ordering::Relaxed)
        && PLAYING.load(Ordering::Relaxed)
        && !STOPPING.load(Ordering::Acquire)
        && if BT_PAD.load(Ordering::Acquire) == NO_PAD {
            SPEAKER_READERS.load(Ordering::Acquire) == 1
        } else {
            BT_SPEAKER.load(Ordering::Acquire) && SPEAKER_READERS.load(Ordering::Acquire) == 0
        }
        && SPEAKER.load(Ordering::Relaxed)
        && PAD_GROUP.load(Ordering::Acquire) != 0
}

/// RAII guard for a wired DualSense HID reader that can switch channels 1–2
/// to the pad speaker.
#[cfg(any(windows, test))]
pub(super) fn speaker_reader() -> SpeakerReader {
    SPEAKER_READERS.fetch_add(1, Ordering::AcqRel);
    readers_changed();
    SpeakerReader
}

#[cfg(any(windows, test))]
fn readers_changed() {
    READER_GENERATION.fetch_add(1, Ordering::AcqRel);
    invalidate_stream();
    #[cfg(windows)]
    wake_player();
}

#[cfg(any(windows, test))]
fn invalidate_stream() {
    BT_SPEAKER.store(false, Ordering::Release);
    BT_PAD.store(NO_PAD, Ordering::Release);
    STREAMING.store(false, Ordering::Release);
    PLAYING.store(false, Ordering::Release);
    USB_READY.store(false, Ordering::Release);
    MENU_PAD.store(NO_PAD, Ordering::Release);
    RUMBLE_LEVELS.store(0, Ordering::Relaxed);
    refresh_route_six();
}

#[cfg(any(windows, test))]
fn same_reader(generation: u64) -> bool {
    one_wired_reader() && READER_GENERATION.load(Ordering::Acquire) == generation
}

#[cfg(any(windows, test))]
pub(super) struct SpeakerReader;

#[cfg(any(windows, test))]
impl Drop for SpeakerReader {
    fn drop(&mut self) {
        SPEAKER_READERS.fetch_sub(1, Ordering::AcqRel);
        readers_changed();
    }
}

fn route_six() -> u32 {
    if speaker_live() { 6 } else { 2 }
}

fn refresh_route_six() {
    let slot = ROUTE_SLOT.load(Ordering::Acquire);
    if slot != 0 {
        unsafe { (*(slot as *const AtomicU32)).store(route_six(), Ordering::Relaxed) };
    }
    let slot = RADIO_SLOT.load(Ordering::Acquire);
    if slot != 0 {
        unsafe { (*(slot as *const AtomicU32)).store(u32::from(radio_on()), Ordering::Relaxed) };
    }
    let on = radio_on();
    if RADIO_WAS_ON.swap(on, Ordering::Relaxed) != on {
        RADIO_GEN.fetch_add(1, Ordering::Relaxed);
    }
}

fn radio_needs_restart(seen: &mut Vec<(usize, u32)>, emitter: usize, generation: u32) -> bool {
    if generation == 0 {
        return false;
    }
    if let Some(entry) = seen.iter_mut().find(|(e, _)| *e == emitter) {
        if entry.1 == generation {
            return false;
        }
        entry.1 = generation;
        return true;
    }
    if seen.len() >= 64 {
        seen.remove(0);
    }
    seen.push((emitter, generation));
    true
}

#[cfg(windows)]
extern "system" fn radio_update(emitter: usize, a: usize, b: usize, c: usize) -> usize {
    let generation = RADIO_GEN.load(Ordering::Relaxed);
    let restart = emitter != 0
        && radio_needs_restart(
            &mut RADIO_SEEN.lock().unwrap_or_else(|e| e.into_inner()),
            emitter,
            generation,
        );
    let base = RADIO_BASE.load(Ordering::Acquire);
    if restart && base != 0 {
        unsafe {
            let sound_of: extern "system" fn(usize) -> usize =
                std::mem::transmute(base + SOUND_OF_HANDLE);
            let stop: extern "system" fn(usize, u8, u32) = std::mem::transmute(base + SOUND_STOP);
            let sound = sound_of(emitter + RADIO_SOUND_B);
            if sound != 0 {
                stop(sound, 1, SOUND_STOP_HASH);
                tracing::info!(
                    emitter = format_args!("{emitter:#x}"),
                    "haptics: police radio restarted on its new route"
                );
            }
        }
    }
    let original: extern "system" fn(usize, usize, usize, usize) -> usize =
        unsafe { std::mem::transmute(RADIO_ORIGINAL.load(Ordering::Acquire)) };
    original(emitter, a, b, c)
}

fn radio_on() -> bool {
    RADIO.load(Ordering::Relaxed) && speaker_live()
}

/// Unified default-on switch parser (`CINDER_DS_SPEAKER`, `CINDER_DS_POLICE_RADIO`,
/// `CINDER_HAPTICS_PS5_LAYERS`, `CINDER_HAPTICS_LOWPASS`).
fn on_unless_off(name: &str, raw: Option<&str>) -> bool {
    let v = raw.map_or("", str::trim);
    let is = |words: &[&str]| words.iter().any(|w| v.eq_ignore_ascii_case(w));
    if is(&["0", "off", "false", "no"]) {
        return false;
    }
    if !v.is_empty() && !is(&["1", "on", "true", "yes"]) {
        tracing::warn!(value = v, "{name} is not an on/off word; read as on");
    }
    true
}

fn parse_radio(raw: &str) -> bool {
    on_unless_off("CINDER_DS_POLICE_RADIO", Some(raw))
}

/// Turns the police radio on the pad speaker on or off live from F10.
pub(super) fn set_police_radio(on: &str) {
    RADIO.store(parse_radio(on), Ordering::Relaxed);
    refresh_route_six();
}

/// Turns the 1.5 kHz actuator low-pass filter on or off live from F10.
pub(super) fn set_lowpass(on: &str) {
    LOWPASS.store(
        on_unless_off("CINDER_HAPTICS_LOWPASS", Some(on)),
        Ordering::Relaxed,
    );
}

fn radio_stub(at: usize, flag: usize, back: usize) -> Option<[u8; 44]> {
    let disp = i32::try_from(flag as i64 - (at + 19) as i64).ok()?;
    let mut c = [0u8; 44];
    c[0..9].copy_from_slice(&RADIO_GROUP_STORE_BYTES);
    c[9..11].copy_from_slice(&[0xf7, 0x05]);
    c[11..15].copy_from_slice(&disp.to_le_bytes());
    c[15..19].copy_from_slice(&1u32.to_le_bytes());
    c[19..21].copy_from_slice(&[0x74, 30 - 21]);
    c[21..30].copy_from_slice(&RADIO_ROUTE_STORE);
    c[30..32].copy_from_slice(&[0xff, 0x25]);
    c[36..44].copy_from_slice(&(back as u64).to_le_bytes());
    Some(c)
}

extern "system" fn speaker_route(_engine: usize, _route: u32, _flag: u32) -> i32 {
    if speaker_live() {
        ROUTED.fetch_add(1, Ordering::Relaxed);
        PAD_ID.load(Ordering::Relaxed) as i32
    } else {
        0
    }
}

#[cfg(windows)]
fn start_player() {
    if STOPPING.load(Ordering::Acquire) || PLAYER_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    *lock() = Some(Ring::new(RING));
    *lock_speaker() = Some(Ring::new(RING));
    ACTIVE.store(true, Ordering::Release);
    if let Err(e) = std::thread::Builder::new()
        .name("cinder-haptics".into())
        .spawn(player::run)
    {
        ACTIVE.store(false, Ordering::Release);
        PLAYER_STARTED.store(false, Ordering::Release);
        tracing::warn!(error = %e, "haptics: the player thread did not start");
        return;
    }
    tracing::info!(
        gain_db = format_args!(
            "{:.1}",
            20.0 * f32::from_bits(GAIN.load(Ordering::Relaxed)).log10()
        ),
        speaker = SPEAKER.load(Ordering::Relaxed),
        police_radio = RADIO.load(Ordering::Relaxed),
        lowpass_1500hz = LOWPASS.load(Ordering::Relaxed),
        log = LOG.load(Ordering::Relaxed),
        "haptics: PadHaptics + fused rumble + menu taps on USB ch 3-4, Pad speaker (route 6) on ch 1-2"
    );
}

#[cfg(windows)]
static WAKE_SEQ: Mutex<u64> = Mutex::new(0);
#[cfg(windows)]
static WAKE: Condvar = Condvar::new();

#[cfg(windows)]
fn wake_seq() -> u64 {
    *WAKE_SEQ
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(windows)]
fn wake_player() {
    let mut seq = WAKE_SEQ
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *seq = seq.wrapping_add(1);
    WAKE.notify_all();
}

#[cfg(windows)]
fn wait_for_retry(since_seq: u64, timeout: std::time::Duration) {
    let guard = WAKE_SEQ
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _ = WAKE.wait_timeout_while(guard, timeout, |seq| {
        *seq == since_seq && !STOPPING.load(Ordering::Acquire)
    });
}

#[cfg(windows)]
fn any_endpoint_feature_wanted() -> bool {
    !HAPTICS_DISABLED.load(Ordering::Acquire) || SPEAKER.load(Ordering::Acquire)
}

#[cfg(windows)]
pub(super) fn on_playstation_connected() {
    if HOOKED.load(Ordering::Acquire)
        && !STOPPING.load(Ordering::Acquire)
        && any_endpoint_feature_wanted()
    {
        if PLAYER_STARTED.load(Ordering::Acquire) {
            ACTIVE.store(true, Ordering::Release);
        } else {
            start_player();
        }
        wake_player();
        refresh_route_six();
        sync_ps5_layers();
    }
}

/// Updates the USB actuator gain live in dB (clamped to `-24..=24` dB).
pub(super) fn set_gain_db(db: f32) {
    if let Some(linear) = linear_gain(db) {
        GAIN.store(linear.to_bits(), Ordering::Relaxed);
    }
}

/// Turns the pad speaker on or off live from F10.
pub(super) fn set_speaker(mode: &str) {
    let on = on_unless_off("CINDER_DS_SPEAKER", Some(mode));
    SPEAKER.store(on, Ordering::Release);
    if !on {
        clear_speaker_ring();
    }
    #[cfg(windows)]
    if HOOKED.load(Ordering::Acquire) && !STOPPING.load(Ordering::Acquire) {
        if on {
            if PLAYER_STARTED.load(Ordering::Acquire) {
                ACTIVE.store(true, Ordering::Release);
                wake_player();
            } else if super::playstation::present() {
                start_player();
            }
        } else if HAPTICS_DISABLED.load(Ordering::Acquire) {
            ACTIVE.store(false, Ordering::Release);
        }
    }
    refresh_route_six();
}

/// Updates the pad speaker's gain live in dB (clamped to `-24..=6` dB).
pub(super) fn set_speaker_gain_db(db: f32) {
    if !db.is_finite() {
        return;
    }
    let db = db.clamp(*SPEAKER_GAIN_DB_RANGE.start(), *SPEAKER_GAIN_DB_RANGE.end());
    SPK_GAIN.store(10f32.powf(db / 20.0).to_bits(), Ordering::Relaxed);
}

#[cfg(windows)]
pub(super) fn is_hooked() -> bool {
    HOOKED.load(Ordering::Acquire)
}

#[cfg(windows)]
pub(super) fn set_live_mode(mode: &str) -> bool {
    if !HOOKED.load(Ordering::Acquire) || STOPPING.load(Ordering::Acquire) {
        return false;
    }
    let speaker_on = SPEAKER.load(Ordering::Acquire);
    match parse_haptics_setting(Some(mode)) {
        HapticsSetting::Off => {
            HAPTICS_DISABLED.store(true, Ordering::Release);
            MENU_PAD.store(NO_PAD, Ordering::Release);
            clear_haptics_ring();
            if !speaker_on {
                ACTIVE.store(false, Ordering::Release);
                clear_speaker_ring();
            }
        }
        HapticsSetting::ForceOn => {
            HAPTICS_DISABLED.store(false, Ordering::Release);
            if PLAYER_STARTED.load(Ordering::Acquire) {
                ACTIVE.store(true, Ordering::Release);
                wake_player();
            } else {
                start_player();
            }
        }
        HapticsSetting::Auto => {
            HAPTICS_DISABLED.store(false, Ordering::Release);
            if super::playstation::present() {
                if PLAYER_STARTED.load(Ordering::Acquire) {
                    ACTIVE.store(true, Ordering::Release);
                    wake_player();
                } else {
                    start_player();
                }
            } else if !speaker_on {
                ACTIVE.store(false, Ordering::Release);
                MENU_PAD.store(NO_PAD, Ordering::Release);
                clear_rings();
            } else {
                MENU_PAD.store(NO_PAD, Ordering::Release);
                clear_haptics_ring();
            }
        }
    }
    refresh_route_six();
    sync_ps5_layers();
    true
}

/// Drops queued `PadHaptics` audio when the title's Vibration & Haptics
/// Strength slider moves to 0.
pub(super) fn clear_pending() {
    if let Some(ring) = lock().as_mut() {
        ring.clear();
    }
}

#[cfg(windows)]
pub(super) fn stop() {
    STOPPING.store(true, Ordering::Release);
    ACTIVE.store(false, Ordering::Release);
    STREAMING.store(false, Ordering::Release);
    USB_READY.store(false, Ordering::Release);
    MENU_PAD.store(NO_PAD, Ordering::Release);
    RUMBLE_LEVELS.store(0, Ordering::Relaxed);
    refresh_route_six();
    sync_ps5_layers();
    clear_rings();
    wake_player();
}

#[cfg(all(windows, test))]
pub(super) fn player_started_for_test() -> bool {
    PLAYER_STARTED.load(Ordering::Acquire)
}

#[cfg(all(windows, test))]
pub(super) fn reset_for_test() {
    STOPPING.store(false, Ordering::Release);
    ACTIVE.store(false, Ordering::Release);
    STREAMING.store(false, Ordering::Release);
    USB_READY.store(false, Ordering::Release);
    MENU_PAD.store(NO_PAD, Ordering::Release);
    HAPTICS_DISABLED.store(false, Ordering::Release);
    RUMBLE_LEVELS.store(0, Ordering::Relaxed);
}

#[cfg(windows)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HookDisabledBy {
    AllOff,
    DualSense,
}

#[cfg(windows)]
fn hook_disabled_by(
    setting: HapticsSetting,
    speaker_on: bool,
    mode: impl FnOnce() -> super::playstation::Mode,
) -> Option<HookDisabledBy> {
    if setting == HapticsSetting::Off && !speaker_on {
        return Some(HookDisabledBy::AllOff);
    }
    if setting != HapticsSetting::ForceOn && mode() == super::playstation::Mode::Off {
        return Some(HookDisabledBy::DualSense);
    }
    None
}

#[cfg(windows)]
pub(super) unsafe fn apply_asked(base: usize, size: usize) {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE,
        PAGE_READWRITE, VirtualAlloc, VirtualFree, VirtualProtect,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    let setting = parse_haptics_setting(std::env::var("CINDER_DS_HAPTICS").ok().as_deref());
    let speaker_raw = std::env::var("CINDER_DS_SPEAKER").ok();
    let speaker_on = on_unless_off("CINDER_DS_SPEAKER", speaker_raw.as_deref());
    match hook_disabled_by(setting, speaker_on, super::playstation::mode) {
        Some(HookDisabledBy::AllOff) => {
            tracing::debug!(
                "haptics: mixer hook skipped because both CINDER_DS_HAPTICS=0 and CINDER_DS_SPEAKER=0"
            );
            return;
        }
        Some(HookDisabledBy::DualSense) => {
            tracing::debug!("haptics: skipped because CINDER_DUALSENSE=0");
            return;
        }
        None => {}
    }
    LOG.store(
        super::playstation::env_flag("CINDER_HAPTICS_LOG"),
        Ordering::Relaxed,
    );
    if OUTPUT_STEP + OUTPUT_PROLOGUE.len() > size {
        return;
    }
    let at = base + OUTPUT_STEP;
    let found = unsafe { std::slice::from_raw_parts(at as *const u8, OUTPUT_PROLOGUE.len()) };
    if found != OUTPUT_PROLOGUE {
        tracing::warn!(
            "haptics: not hooked, the mixer's output step is not the expected code (another build?)"
        );
        return;
    }
    let jump = |to: usize| -> [u8; 14] {
        let mut j = [0xff, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        j[6..].copy_from_slice(&(to as u64).to_le_bytes());
        j
    };
    // W^X: allocate RW, write trampoline, lock down to RX, flush icache.
    let trampoline = unsafe {
        VirtualAlloc(
            std::ptr::null(),
            64,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        )
    }
    .cast::<u8>();
    if trampoline.is_null() {
        return;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(OUTPUT_PROLOGUE.as_ptr(), trampoline, OUTPUT_PROLOGUE.len());
        let back = jump(at + OUTPUT_PROLOGUE.len());
        std::ptr::copy_nonoverlapping(
            back.as_ptr(),
            trampoline.add(OUTPUT_PROLOGUE.len()),
            back.len(),
        );
        let mut old = 0;
        if VirtualProtect(trampoline.cast(), 64, PAGE_EXECUTE_READ, &mut old) == 0 {
            let _ = VirtualFree(trampoline.cast(), 0, MEM_RELEASE);
            tracing::warn!("haptics: not hooked, trampoline page would not become RX");
            return;
        }
        let _ = FlushInstructionCache(GetCurrentProcess(), trampoline.cast(), 64);
    }
    GAIN.store(gain_from_env().to_bits(), Ordering::Relaxed);
    RUMBLE_MIX.store(rumble_mix_from_env().to_bits(), Ordering::Relaxed);
    HAPTICS_DISABLED.store(setting == HapticsSetting::Off, Ordering::Release);
    SPEAKER.store(speaker_on, Ordering::Release);
    SPK_GAIN.store(speaker_gain_from_env().to_bits(), Ordering::Relaxed);
    let lowpass = std::env::var("CINDER_HAPTICS_LOWPASS").ok();
    LOWPASS.store(
        on_unless_off("CINDER_HAPTICS_LOWPASS", lowpass.as_deref()),
        Ordering::Relaxed,
    );
    TRAMPOLINE.store(trampoline as usize, Ordering::Relaxed);
    IMAGE.store(base, Ordering::Relaxed);
    let mut patch = [0x90u8; OUTPUT_PROLOGUE.len()];
    patch[..14].copy_from_slice(&jump(
        output_step as unsafe extern "system" fn(usize) -> usize as usize,
    ));
    let mut old = 0;
    unsafe {
        if VirtualProtect(
            at as *const _,
            patch.len(),
            PAGE_EXECUTE_READWRITE,
            &mut old,
        ) == 0
        {
            TRAMPOLINE.store(0, Ordering::Relaxed);
            let _ = VirtualFree(trampoline.cast(), 0, MEM_RELEASE);
            tracing::warn!("haptics: not hooked, the mixer's code would not become writable");
            return;
        }
        std::ptr::copy_nonoverlapping(patch.as_ptr(), at as *mut u8, patch.len());
        VirtualProtect(at as *const _, patch.len(), old, &mut old);
        let _ = FlushInstructionCache(GetCurrentProcess(), at as *const _, patch.len());
    }
    if !unsafe { hook_pad_speaker(base, size) } {
        tracing::warn!(
            "haptics: the pad speaker is not hooked (another build?); its sounds stay on the TV"
        );
    } else if OUTPUT_LAYOUT + size_of::<u32>() <= size {
        OUTPUT_LAYOUT_AT.store(base + OUTPUT_LAYOUT, Ordering::Relaxed);
    }
    let ps5_layers = std::env::var("CINDER_HAPTICS_PS5_LAYERS").ok();
    if !on_unless_off("CINDER_HAPTICS_PS5_LAYERS", ps5_layers.as_deref()) {
        tracing::info!("haptics: PS5 haptics layers off (CINDER_HAPTICS_PS5_LAYERS)");
    } else if PS5_LAYERS_GATE + PS5_LAYERS_GATE_BYTES.len() <= size
        && unsafe {
            std::slice::from_raw_parts(
                (base + PS5_LAYERS_GATE) as *const u8,
                PS5_LAYERS_GATE_BYTES.len(),
            )
        } == PS5_LAYERS_GATE_BYTES
    {
        PS5_LAYERS_AT.store(base + PS5_LAYERS_GATE, Ordering::Release);
        tracing::info!(
            "haptics: PS5 haptics layers follow DualSense haptics (audio var 0x78271aca = 1 while playing)"
        );
    } else {
        tracing::warn!("haptics: the PS5 haptics layers are not enabled (another build?)");
    }
    HOOKED.store(true, Ordering::Release);
    let force_speaker = speaker_raw
        .as_deref()
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"));
    if setting == HapticsSetting::ForceOn
        || ((setting != HapticsSetting::Off || force_speaker) && super::playstation::present())
    {
        start_player();
    } else {
        tracing::info!(
            "haptics: mixer hook ready in standby (starts automatically when a Sony 0x054C PlayStation pad connects)"
        );
    }
}

#[cfg(windows)]
unsafe fn alloc_near(base: usize) -> *mut u8 {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc,
    };
    const GRANULE: usize = 0x1_0000;
    const REACH: usize = 0x6000_0000;
    let mut at = (base & !(GRANULE - 1)).saturating_sub(GRANULE);
    let lowest = base.saturating_sub(REACH).max(GRANULE);
    while at >= lowest {
        let page = unsafe {
            VirtualAlloc(
                at as *const _,
                0x1000,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_EXECUTE_READWRITE,
            )
        };
        if !page.is_null() {
            return page.cast();
        }
        at -= GRANULE;
    }
    std::ptr::null_mut()
}

#[cfg(windows)]
unsafe fn free_page(page: *mut u8) {
    use windows_sys::Win32::System::Memory::{MEM_RELEASE, VirtualFree};
    unsafe { VirtualFree(page.cast(), 0, MEM_RELEASE) };
}

#[cfg(windows)]
unsafe fn write_image(at: usize, bytes: &[u8]) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut old = 0;
    unsafe {
        if VirtualProtect(
            at as *const _,
            bytes.len(),
            PAGE_EXECUTE_READWRITE,
            &mut old,
        ) == 0
        {
            return false;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len());
        VirtualProtect(at as *const _, bytes.len(), old, &mut old);
        let _ = FlushInstructionCache(GetCurrentProcess(), at as *const _, bytes.len());
    }
    true
}

#[cfg(windows)]
pub(super) fn sync_ps5_layers() {
    let at = PS5_LAYERS_AT.load(Ordering::Acquire);
    if at == 0 {
        return;
    }
    let want = ACTIVE.load(Ordering::Acquire)
        && PLAYING.load(Ordering::Acquire)
        && !HAPTICS_DISABLED.load(Ordering::Acquire)
        && !STOPPING.load(Ordering::Acquire);
    if PS5_LAYERS_PATCHED.load(Ordering::Acquire) == want {
        return;
    }
    let mut on = PS5_LAYERS_ON.lock().unwrap_or_else(|e| e.into_inner());
    if *on == want {
        return;
    }
    let bytes = if want {
        &PS5_LAYERS_GATE_PATCH
    } else {
        &PS5_LAYERS_GATE_BYTES
    };
    if unsafe { write_image(at, bytes) } {
        *on = want;
        PS5_LAYERS_PATCHED.store(want, Ordering::Release);
        tracing::info!(
            on = want,
            "haptics: PS5 haptics layers {}",
            if want {
                "on (DualSense haptics playing)"
            } else {
                "off (no DualSense haptics)"
            }
        );
    }
}

#[cfg(windows)]
unsafe fn hook_pad_speaker(base: usize, size: usize) -> bool {
    let entry = |route: usize| ROUTE_TABLE + (route - ROUTE_FIRST) * 4;
    let in_image = |at: usize, len: usize| at + len <= size;
    if !in_image(PAD_HAPTICS_TAIL, 5)
        || !in_image(ROUTE_REWRITE, ROUTE_REWRITE_BYTES.len())
        || !in_image(ROUTE6_BRANCH, ROUTE6_BRANCH_BYTES.len())
        || !in_image(RADIO_GROUP_STORE, RADIO_GROUP_STORE_BYTES.len())
        || !in_image(RADIO_UPDATE, RADIO_UPDATE_PROLOGUE.len())
        || !in_image(SOUND_OF_HANDLE, SOUND_OF_HANDLE_PROLOGUE.len())
        || !in_image(SOUND_STOP, SOUND_STOP_PROLOGUE.len())
        || !in_image(REGISTER_GROUP, REGISTER_GROUP_PROLOGUE.len())
        || !in_image(CREATE_GROUP, CREATE_GROUP_PROLOGUE.len())
        || !in_image(entry(ROUTE_HAPTICS), 4)
    {
        return false;
    }
    let bytes = |at: usize, len: usize| unsafe {
        std::slice::from_raw_parts((base + at) as *const u8, len)
    };
    let table =
        |route: usize| unsafe { std::ptr::read_unaligned((base + entry(route)) as *const i32) };
    let points_at = |route: usize, target: usize| {
        (ROUTE_TABLE as i64 + i64::from(table(route))) == target as i64
    };
    if bytes(PAD_HAPTICS_TAIL, 5) != PAD_HAPTICS_TAIL_BYTES
        || bytes(ROUTE_REWRITE, ROUTE_REWRITE_BYTES.len()) != ROUTE_REWRITE_BYTES
        || bytes(ROUTE6_BRANCH, ROUTE6_BRANCH_BYTES.len()) != ROUTE6_BRANCH_BYTES
        || bytes(RADIO_GROUP_STORE, RADIO_GROUP_STORE_BYTES.len()) != RADIO_GROUP_STORE_BYTES
        || bytes(RADIO_UPDATE, RADIO_UPDATE_PROLOGUE.len()) != RADIO_UPDATE_PROLOGUE
        || bytes(SOUND_OF_HANDLE, SOUND_OF_HANDLE_PROLOGUE.len()) != SOUND_OF_HANDLE_PROLOGUE
        || bytes(SOUND_STOP, SOUND_STOP_PROLOGUE.len()) != SOUND_STOP_PROLOGUE
        || bytes(REGISTER_GROUP, REGISTER_GROUP_PROLOGUE.len()) != REGISTER_GROUP_PROLOGUE
        || bytes(CREATE_GROUP, CREATE_GROUP_PROLOGUE.len()) != CREATE_GROUP_PROLOGUE
        || !points_at(ROUTE_SPEAKER, ROUTE_NONE_TARGET)
        || !points_at(ROUTE_HAPTICS, ROUTE_HAPTICS_TARGET)
    {
        return false;
    }
    let page = unsafe { alloc_near(base) };
    if page.is_null() {
        return false;
    }
    let page = page as usize;
    let give_up = || {
        unsafe { free_page(page as *mut u8) };
        false
    };
    let tail_stub = page;
    let route_stub = page + 16;
    let rewrite_stub = page + 32;
    let slot = page + 64;
    let radio_flag = page + 72;
    let radio_at = page + 96;
    let update_trampoline = page + 160;
    let update_stub = page + 208;
    let jump = |to: usize| -> [u8; 14] {
        let mut j = [0xff, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        j[6..].copy_from_slice(&(to as u64).to_le_bytes());
        j
    };
    let rel = |from: usize, to: usize| i32::try_from(to as i64 - from as i64).ok();
    let (Some(tail_rel), Some(route_rel), Some(rewrite_rel), Some(slot_rel)) = (
        rel(base + PAD_HAPTICS_TAIL + 5, tail_stub),
        rel(base + ROUTE_TABLE, route_stub),
        rel(base + ROUTE_REWRITE + 5, rewrite_stub),
        rel(rewrite_stub + 6, slot),
    ) else {
        return give_up();
    };
    let Some(update_rel) = rel(base + RADIO_UPDATE + 5, update_stub) else {
        return give_up();
    };
    let (Some(radio), Some(radio_rel)) = (
        radio_stub(radio_at, radio_flag, base + RADIO_GROUP_STORE_NEXT),
        rel(base + RADIO_GROUP_STORE + 5, radio_at),
    ) else {
        return give_up();
    };
    unsafe {
        let after =
            jump(after_pad_haptics as unsafe extern "system" fn(usize, usize) -> usize as usize);
        std::ptr::copy_nonoverlapping(after.as_ptr(), tail_stub as *mut u8, after.len());
        let route = jump(speaker_route as extern "system" fn(usize, u32, u32) -> i32 as usize);
        std::ptr::copy_nonoverlapping(route.as_ptr(), route_stub as *mut u8, route.len());
        let mut load = [0x8b, 0x3d, 0, 0, 0, 0];
        load[2..].copy_from_slice(&slot_rel.to_le_bytes());
        std::ptr::copy_nonoverlapping(load.as_ptr(), rewrite_stub as *mut u8, load.len());
        let on = jump(base + ROUTE_REWRITE_NEXT);
        std::ptr::copy_nonoverlapping(on.as_ptr(), (rewrite_stub + 6) as *mut u8, on.len());
        (*(slot as *const AtomicU32)).store(2, Ordering::Relaxed);
        std::ptr::copy_nonoverlapping(radio.as_ptr(), radio_at as *mut u8, radio.len());
        (*(radio_flag as *const AtomicU32)).store(0, Ordering::Relaxed);
        let prologue = RADIO_UPDATE_PROLOGUE;
        std::ptr::copy_nonoverlapping(
            prologue.as_ptr(),
            update_trampoline as *mut u8,
            prologue.len(),
        );
        let back = jump(base + RADIO_UPDATE + prologue.len());
        std::ptr::copy_nonoverlapping(
            back.as_ptr(),
            (update_trampoline + prologue.len()) as *mut u8,
            back.len(),
        );
        let ours =
            jump(radio_update as extern "system" fn(usize, usize, usize, usize) -> usize as usize);
        std::ptr::copy_nonoverlapping(ours.as_ptr(), update_stub as *mut u8, ours.len());
    }
    ROUTE_SLOT.store(slot, Ordering::Release);
    RADIO_SLOT.store(radio_flag, Ordering::Release);
    RADIO_ORIGINAL.store(update_trampoline, Ordering::Release);
    RADIO_BASE.store(base, Ordering::Release);
    let mut update_jump = [0xe9, 0, 0, 0, 0];
    update_jump[1..].copy_from_slice(&update_rel.to_le_bytes());
    RADIO.store(
        parse_radio(&std::env::var("CINDER_DS_POLICE_RADIO").unwrap_or_default()),
        Ordering::Relaxed,
    );
    let mut radio_jump = [0xe9, 0, 0, 0, 0, 0x0f, 0x1f, 0x40, 0x00];
    radio_jump[1..5].copy_from_slice(&radio_rel.to_le_bytes());
    let mut tail = [0xe9, 0, 0, 0, 0];
    tail[1..].copy_from_slice(&tail_rel.to_le_bytes());
    let mut rewrite = [0xe9, 0, 0, 0, 0];
    rewrite[1..].copy_from_slice(&rewrite_rel.to_le_bytes());
    unsafe {
        write_image(base + PAD_HAPTICS_TAIL, &tail)
            && write_image(base + entry(ROUTE_SPEAKER), &route_rel.to_le_bytes())
            && write_image(base + ROUTE6_BRANCH, &NOP6)
            && write_image(base + ROUTE_REWRITE, &rewrite)
            && write_image(base + RADIO_GROUP_STORE, &radio_jump)
            && write_image(base + RADIO_UPDATE, &update_jump)
    }
}

/// Plays the USB 4-channel stream on the controller's audio endpoint.
#[cfg(windows)]
mod player {
    use super::super::Feedback;
    use super::{
        BACKLOG, FRAME, GAIN, HAPTICS_DISABLED, LOG, LOWPASS, PLAYING, RATE, ROUTED, RUMBLE_MIX,
        Resampler, RumbleSynth, SPEAKER, SPK_GAIN, STOPPING, STREAMING, USB_READY, band,
        current_rumble, endpoint, interleave, lock, lock_speaker, menu,
    };
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::{E_FAIL, E_POINTER};
    use windows::Win32::Media::Audio::{
        AUDCLNT_E_UNSUPPORTED_FORMAT, AUDCLNT_SHAREMODE_SHARED, DEVICE_STATE_ACTIVE, IAudioClient,
        IAudioRenderClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eRender,
    };
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    };
    use windows::core::GUID;

    const BUFFER_HNS: i64 = 400_000;
    const PCM_TAG: u16 = 1;
    const FLOAT_TAG: u16 = 3;
    const EXTENSIBLE_TAG: u16 = 0xfffe;
    const PCM_SUBTYPE: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
    const FLOAT_SUBTYPE: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

    #[derive(Default)]
    struct ProbeRetry {
        generation: u64,
        failures: u32,
        announced: std::collections::HashSet<String>,
    }

    impl ProbeRetry {
        fn failed(&mut self, generation: u64, reason: &str) -> (Duration, bool) {
            if self.generation != generation {
                *self = Self { generation, ..Self::default() };
            }
            let delay = (50u64 << self.failures.min(7)).min(5000);
            self.failures = self.failures.saturating_add(1);
            let announce = self.announced.len() < 16 && self.announced.insert(reason.to_owned());
            (Duration::from_millis(delay), announce)
        }
    }

    #[test]
    fn audio_probe_caps_delays_and_resets_on_hotplug_or_success() {
        let mut retry = ProbeRetry::default();
        for (i, ms) in [50,100,200,400,800,1600,3200,5000,5000].into_iter().enumerate() {
            assert_eq!(retry.failed(1, "busy"), (Duration::from_millis(ms), i == 0));
        }
        assert!(retry.failed(1, "missing").1);
        assert!(!retry.failed(1, "busy").1);
        assert_eq!(retry.failed(2, "busy"), (Duration::from_millis(50), true));
        retry = ProbeRetry::default();
        assert_eq!(retry.failed(2, "busy"), (Duration::from_millis(50), true));
    }

    pub fn run() {
        if let Err(e) = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok() {
            tracing::warn!(error = %e, "haptics: no COM; not played");
            return;
        }
        let mut retry = ProbeRetry::default();
        let mut wireless = super::wireless::Player::from_env();
        while !STOPPING.load(Ordering::Acquire) {
            let before_probe = super::wake_seq();
            let generation = super::READER_GENERATION.load(Ordering::Acquire);
            if wireless.play() {
                retry = ProbeRetry::default();
                super::clear_rings();
                super::wait_for_retry(before_probe, Duration::from_millis(250));
                continue;
            }
            let mut delay = Duration::from_secs(3);
            match unsafe { find(generation) } {
                Ok(Some(opened)) => {
                    retry = ProbeRetry::default();
                    if let Err(e) = unsafe { stream(&opened, generation) } {
                        if !STOPPING.load(Ordering::Acquire) {
                            tracing::warn!(error = %e, "haptics: playback stopped; looking for the controller again");
                        }
                    }
                }
                Ok(None) => retry = ProbeRetry::default(),
                Err(e) => {
                    // Do not redirect to the default device or request exclusive
                    // access. Relinquish the pad audio route before retrying.
                    super::audio_unavailable();
                    let reason = e.to_string();
                    let (next, announce) = retry.failed(generation, &reason);
                    delay = next;
                    if announce {
                        let busy = e.code() == windows::Win32::Media::Audio::AUDCLNT_E_DEVICE_IN_USE;
                        tracing::warn!(%reason, busy, "haptics: USB audio unavailable; keeping HID rumble and retrying");
                    }
                }
            }
            super::clear_rings();
            if STOPPING.load(Ordering::Acquire) {
                break;
            }
            super::wait_for_retry(before_probe, delay);
        }
    }

    // Called from the COM-initialized audio worker and the silent hardware test.
    unsafe fn verified_device(pad: endpoint::Controller) -> windows::core::Result<IMMDevice> {
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let list = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            let mut candidates = Vec::new();
            let count = list.GetCount()?;
            for i in 0..count {
                let device = list.Item(i)?;
                let identity = endpoint::identity(&device);
                candidates.push((device, identity));
            }
            // Never probe or start another device when the verified one fails.
            endpoint::unique(pad, candidates).map_err(|reason| {
                windows::core::Error::new(E_FAIL, format!("{reason} ({count} active outputs)"))
            })
        }
    }

    unsafe fn find(generation: u64) -> windows::core::Result<Option<Opened>> {
        if super::SPEAKER_READERS.load(Ordering::Acquire) > 1 {
            return Err(windows::core::Error::new(
                E_FAIL,
                "multiple wired DualSense readers",
            ));
        }
        if !super::same_reader(generation) {
            return Ok(None);
        }
        let pad = endpoint::active().ok_or_else(|| {
            windows::core::Error::new(
                E_FAIL,
                "could not verify the DualSense HID device and USB parent",
            )
        })?;
        unsafe {
            let device = verified_device(pad)?;
            if !super::same_reader(generation) {
                return Ok(None);
            }
            let opened = open(&device)?;
            // Drop samples captured while no verified controller owned the stream.
            super::clear_rings();
            if !super::same_reader(generation) {
                return Ok(None);
            }
            opened.client.Start()?;
            Ok(Some(opened))
        }
    }

    struct Opened {
        client: IAudioClient,
        render: IAudioRenderClient,
        size: u32,
        channels: usize,
        float: bool,
        rate: u32,
        bits: u16,
    }

    #[test]
    #[ignore = "requires exactly one wired DualSense and its active USB playback device"]
    fn connected_dualsense_usb_audio() {
        use windows::Win32::System::Com::CoUninitialize;
        let pads: Vec<_> = super::super::playstation::hid_paths()
            .into_iter()
            .filter_map(endpoint::from_hid_path)
            .collect();
        assert_eq!(
            pads.len(),
            1,
            "expected one physical USB DualSense HID collection"
        );
        // SAFETY: isolated COM apartment. Start and stop a silent shared stream
        // only on the verified controller. No sound samples or HID reports.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            {
                let device = verified_device(pads[0]).expect("no unique USB playback endpoint");
                let opened = open(&device).expect("four-channel WASAPI initialization");
                assert_eq!(opened.channels, 4);
                let frames = opened.size.min(480);
                assert!(frames > 0);
                let _buffer = opened.render.GetBuffer(frames).unwrap();
                let silent = windows::Win32::Media::Audio::AUDCLNT_BUFFERFLAGS_SILENT;
                opened
                    .render
                    .ReleaseBuffer(frames, silent.0 as u32)
                    .unwrap();
                opened.client.Start().unwrap();
                std::thread::sleep(Duration::from_millis(60));
                assert!(opened.client.GetCurrentPadding().unwrap() < frames);
                opened.client.Stop().unwrap();
                eprintln!(
                    "USB DualSense verified: unique endpoint, {} channels at {} Hz, {} bits, float={}, buffer={} frames, silent buffer drained, start/stop OK",
                    opened.channels, opened.rate, opened.bits, opened.float, opened.size
                );
            }
            CoUninitialize();
        }
    }

    fn supported_format(
        tag: u16,
        subtype: Option<GUID>,
        bits: u16,
        channels: usize,
        align: u16,
    ) -> bool {
        channels == 4
            && ((bits == 32
                && align == 16
                && (tag == FLOAT_TAG || (tag == EXTENSIBLE_TAG && subtype == Some(FLOAT_SUBTYPE))))
                || (bits == 16
                    && align == 8
                    && (tag == PCM_TAG || (tag == EXTENSIBLE_TAG && subtype == Some(PCM_SUBTYPE)))))
    }

    #[test]
    fn usb_requires_uncompressed_quad_with_correct_stride() {
        assert!(supported_format(FLOAT_TAG, None, 32, 4, 16));
        assert!(supported_format(PCM_TAG, None, 16, 4, 8));
        assert!(supported_format(
            EXTENSIBLE_TAG,
            Some(FLOAT_SUBTYPE),
            32,
            4,
            16
        ));
        assert!(supported_format(
            EXTENSIBLE_TAG,
            Some(PCM_SUBTYPE),
            16,
            4,
            8
        ));
        assert!(!supported_format(FLOAT_TAG, None, 32, 2, 8));
        assert!(!supported_format(PCM_TAG, None, 16, 4, 4));
        assert!(!supported_format(EXTENSIBLE_TAG, None, 16, 4, 8));
        assert!(!supported_format(
            EXTENSIBLE_TAG,
            Some(FLOAT_SUBTYPE),
            16,
            4,
            8
        ));
        assert!(!supported_format(2, None, 16, 4, 8));
    }

    unsafe fn open(device: &IMMDevice) -> windows::core::Result<Opened> {
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = client.GetMixFormat()?;
            if format.is_null() {
                tracing::warn!("haptics: controller returned null mix format");
                return Err(E_POINTER.into());
            }
            let f = *format;
            let subtype = (f.wFormatTag == EXTENSIBLE_TAG && f.cbSize >= 22).then(|| {
                (format as *const u8)
                    .add(24)
                    .cast::<GUID>()
                    .read_unaligned()
            });
            let channels = usize::from(f.nChannels);
            let rate = f.nSamplesPerSec;
            let bits = f.wBitsPerSample;
            let float = f.wFormatTag == FLOAT_TAG || subtype == Some(FLOAT_SUBTYPE);
            if rate == 0 || !supported_format(f.wFormatTag, subtype, bits, channels, f.nBlockAlign)
            {
                CoTaskMemFree(Some(format as *const _));
                return Err(windows::core::Error::new(
                    AUDCLNT_E_UNSUPPORTED_FORMAT,
                    format!(
                        "need 4-channel float32 or PCM16; got {channels} channels, {rate} Hz, {bits} bits, float={float}"
                    ),
                ));
            }
            let result =
                client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, BUFFER_HNS, 0, format, None);
            CoTaskMemFree(Some(format as *const _));
            result?;
            if rate != RATE {
                tracing::info!(
                    rate,
                    "haptics: controller mix rate differs from 48 kHz; enabling linear resampler"
                );
            }
            let size = client.GetBufferSize()?;
            let render: IAudioRenderClient = client.GetService()?;
            Ok(Opened {
                client,
                render,
                size,
                channels,
                float,
                rate,
                bits,
            })
        }
    }

    unsafe fn stream(opened: &Opened, generation: u64) -> windows::core::Result<()> {
        let &Opened {
            ref client,
            ref render,
            size,
            channels,
            float,
            rate,
            bits,
        } = opened;
        unsafe {
            struct Playing;
            impl Drop for Playing {
                fn drop(&mut self) {
                    super::invalidate_stream();
                    super::sync_ps5_layers();
                }
            }
            STREAMING.store(true, Ordering::Release);
            PLAYING.store(true, Ordering::Release);
            USB_READY.store(rate == RATE && channels == 4, Ordering::Release);
            let _playing = Playing;
            if !super::same_reader(generation) {
                let _ = client.Stop();
                return Ok(());
            }
            super::refresh_route_six();
            tracing::info!(
                channels,
                rate,
                bits,
                buffer = size,
                rumble_mix =
                    format_args!("{:.2}", f32::from_bits(RUMBLE_MIX.load(Ordering::Relaxed))),
                speaker = SPEAKER.load(Ordering::Relaxed),
                lowpass_1500hz = LOWPASS.load(Ordering::Relaxed),
                "haptics: playing on the controller: PadHaptics + fused rumble on channels 3 and 4, the Pad group (speaker) on 1 and 2"
            );
            let target = ((u64::from(rate) * 25 / 1000) as u32)
                .max(FRAME as u32)
                .min(size);
            let in_cap = ((size as f64 * f64::from(RATE) / f64::from(rate.max(1))).ceil() as usize
                + 4)
            .max(size as usize);
            let mut frames = vec![[0f32; 2]; in_cap];
            let mut spoken = vec![[0f32; 2]; in_cap];
            let mut resampled = vec![[0f32; 2]; size as usize];
            let mut resampled_speaker = vec![[0f32; 2]; size as usize];
            let mut mixed = vec![0f32; size as usize * channels];
            let mut reported = [false; 2];
            let mut authored = false;
            let mut synth = RumbleSynth::new();
            let mut tap = menu::Tap::default();
            let mut band_filter = band::Band::new();
            let mut applied = Feedback::current();
            let mut resampler = Resampler::new(rate);
            let mut speaker_resampler = Resampler::new(rate);
            let mut logged = Instant::now();
            let (mut played, mut starved) = (0u64, 0u64);
            let level_db = std::env::var("CINDER_HAPTICS_LEVEL_DB")
                .ok()
                .and_then(|s| s.trim().parse::<f32>().ok())
                .unwrap_or(-60.0);
            let level_thresh = 10f32.powf(level_db / 20.0);
            let mut edge_logged = Instant::now();
            let mut win_peak = 0f32;
            let mut limiter = super::SpeakerStats::default();
            let mut event = false;
            let mut event_since = Instant::now();
            let mut quiet = 0u32;
            while !STOPPING.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(3));
                if !super::same_reader(generation) {
                    break;
                }
                super::refresh_route_six();
                super::sync_ps5_layers();
                if STOPPING.load(Ordering::Acquire) {
                    break;
                }
                let now = Feedback::current();
                if now != applied {
                    synth = RumbleSynth::new();
                    tap = menu::Tap::default();
                    band_filter.reset();
                    applied = now;
                }
                let haptics_on = !HAPTICS_DISABLED.load(Ordering::Acquire);
                let speaker_on = SPEAKER.load(Ordering::Acquire);
                if !haptics_on && !speaker_on {
                    synth = RumbleSynth::new();
                    tap = menu::Tap::default();
                    band_filter.reset();
                    continue;
                }
                let padding = client.GetCurrentPadding()?;
                if padding >= target {
                    continue;
                }
                let want = (target - padding) as usize;
                let in_want = if rate == RATE {
                    want.min(frames.len())
                } else {
                    ((want as f64 * f64::from(RATE) / f64::from(rate.max(1))).floor() as usize)
                        .max(1)
                        .min(frames.len())
                };
                let reset =
                    LOG.load(Ordering::Relaxed) && logged.elapsed() >= Duration::from_secs(5);
                let (got_haptics, stats, active_menu) = if haptics_on {
                    let mut guard = lock();
                    let Some(ring) = guard.as_mut() else {
                        return Ok(());
                    };
                    ring.trim(BACKLOG);
                    let got = ring.pop_into(&mut frames[..in_want]);
                    let stats = (ring.frames, ring.dropped, ring.peak);
                    if reset {
                        ring.frames = 0;
                        ring.dropped = 0;
                        ring.peak = 0.0;
                    }
                    (got, stats, ring.menu)
                } else {
                    synth = RumbleSynth::new();
                    tap = menu::Tap::default();
                    band_filter.reset();
                    (0, (0, 0, 0.0), None)
                };
                let (got_speaker, speaker_stats) = if speaker_on {
                    let mut guard = lock_speaker();
                    if let Some(ring) = guard.as_mut() {
                        ring.trim(BACKLOG);
                        let got = ring.pop_into(&mut spoken[..in_want]);
                        let stats = (ring.frames, ring.dropped, ring.peak);
                        if reset {
                            ring.frames = 0;
                            ring.dropped = 0;
                            ring.peak = 0.0;
                        }
                        (got, stats)
                    } else {
                        (0, (0, 0, 0.0))
                    }
                } else {
                    (0, (0, 0, 0.0))
                };
                if !haptics_on || !applied.allows() {
                    frames[..got_haptics].fill([0.0; 2]);
                }
                // Observe the title bus before the rumble synth or menu tap can contribute.
                if !authored
                    && frames[..got_haptics]
                        .iter()
                        .any(|f| f[0].abs().max(f[1].abs()) >= 1.0 / 32767.0)
                {
                    authored = true;
                    tracing::info!("haptics: first non-silent PadHaptics input from the title");
                }
                let gain = f32::from_bits(GAIN.load(Ordering::Relaxed));
                let lowpass = LOWPASS.load(Ordering::Relaxed);
                let (target_low, target_high) = current_rumble();
                let mix = f32::from_bits(RUMBLE_MIX.load(Ordering::Relaxed));

                let mut got;
                if !haptics_on {
                    got = got_speaker;
                    frames[..got].fill([0.0; 2]);
                } else if let Some((_, motors)) = active_menu.filter(|(id, _)| super::menu_for(*id))
                {
                    // Menu tap mode (`#1705`): crisp 8 ms tap or authored stereo PadHaptics;
                    // suppress RumbleSynth so sustained menu motor requests never buzz.
                    synth = RumbleSynth::new();
                    let (low, high) = motors.speeds();
                    let level = f32::from(low.max(high)) / f32::from(u16::MAX);
                    let got_menu = if applied.allows() {
                        tap.render(&mut frames[..in_want], got_haptics, level, gain)
                    } else {
                        tap = menu::Tap::default();
                        0
                    };
                    got = got_menu.max(got_speaker);
                    frames[got_menu..got].fill([0.0; 2]);
                    spoken[got_speaker..got].fill([0.0; 2]);
                } else {
                    tap = menu::Tap::default();
                    got = got_haptics.max(got_speaker);
                    if got == 0 && applied.allows() && synth.is_active(target_low, target_high, mix)
                    {
                        got = in_want.min(FRAME);
                    }
                    frames[got_haptics..got].fill([0.0; 2]);
                    spoken[got_speaker..got].fill([0.0; 2]);
                    if got > 0 {
                        let (rl, rh) = if applied.allows() {
                            (target_low, target_high)
                        } else {
                            (0.0, 0.0)
                        };
                        for frame in &mut frames[..got] {
                            *frame = synth.process_frame(*frame, gain, rl, rh, mix);
                        }
                    }
                }

                // 1.5 kHz anti-aliasing low-pass filter on USB actuator channels 3-4 only.
                if haptics_on && lowpass {
                    if got == 0 && band_filter.has_tail() {
                        got = in_want.min(FRAME);
                        frames[..got].fill([0.0; 2]);
                        spoken[..got].fill([0.0; 2]);
                    }
                    if got > 0 {
                        for frame in &mut frames[..got] {
                            *frame = band_filter.push(*frame);
                        }
                    }
                } else if band_filter.has_tail() {
                    band_filter.reset();
                }

                if LOG.load(Ordering::Relaxed) {
                    if got_speaker > 0 {
                        let mut peak = 0f32;
                        for &[l, r] in &spoken[..got_speaker] {
                            peak = peak.max(l.abs()).max(r.abs());
                        }
                        win_peak = win_peak.max(peak);
                    }
                    if edge_logged.elapsed() >= Duration::from_millis(500) {
                        let secs = edge_logged.elapsed().as_secs_f32();
                        let peak = std::mem::replace(&mut win_peak, 0f32);
                        edge_logged = Instant::now();
                        if peak >= level_thresh {
                            let peak_db = 20.0 * peak.log10();
                            if !event {
                                event = true;
                                event_since = Instant::now();
                                tracing::info!(peak_db, "haptics: pad speaker sound started");
                            }
                            quiet = 0;
                            tracing::info!(peak_db, window_s = secs, "haptics: pad speaker level");
                        } else if event {
                            quiet += 1;
                            if quiet >= 2 {
                                tracing::info!(
                                    duration_s = event_since.elapsed().as_secs_f32(),
                                    "haptics: pad speaker sound ended"
                                );
                                event = false;
                                quiet = 0;
                            }
                        }
                    }
                }

                if got > 0 {
                    let haptics_gain = if haptics_on { 1.0 } else { 0.0 };
                    let speaker_gain = if speaker_on {
                        f32::from_bits(SPK_GAIN.load(Ordering::Relaxed))
                    } else {
                        0.0
                    };
                    let (ready, ready_speaker): (&[[f32; 2]], &[[f32; 2]]) = if rate == RATE {
                        (&frames[..got], &spoken[..got])
                    } else {
                        let n = resampler.process(&frames[..got], &mut resampled[..want]);
                        let m = speaker_resampler
                            .process(&spoken[..got], &mut resampled_speaker[..want]);
                        let n = n.min(m);
                        (&resampled[..n], &resampled_speaker[..n])
                    };
                    if !ready.is_empty() {
                        if !super::same_reader(generation) {
                            break;
                        }
                        if LOG.load(Ordering::Relaxed) {
                            limiter.observe(ready_speaker, speaker_gain);
                        }
                        let out_frames = ready.len();
                        let data = render.GetBuffer(out_frames as u32)?;
                        let out = &mut mixed[..out_frames * channels];
                        interleave(
                            ready,
                            ready_speaker,
                            haptics_gain,
                            speaker_gain,
                            channels,
                            out,
                        );
                        if float {
                            std::ptr::copy_nonoverlapping(
                                out.as_ptr(),
                                data.cast::<f32>(),
                                out.len(),
                            );
                        } else {
                            let data =
                                std::slice::from_raw_parts_mut(data.cast::<i16>(), out.len());
                            for (d, &s) in data.iter_mut().zip(out.iter()) {
                                *d = (s * 32767.0) as i16;
                            }
                        }
                        render.ReleaseBuffer(out_frames as u32, 0)?;
                        // One confirmation per pair, only after a successful WASAPI write.
                        // The actuator pair may contain fused rumble as well as PadHaptics.
                        for (pair, seen) in reported.iter_mut().enumerate() {
                            if !*seen
                                && out.chunks_exact(4).any(|f| {
                                    f[pair * 2].abs().max(f[pair * 2 + 1].abs()) >= 1.0 / 32767.0
                                })
                            {
                                *seen = true;
                                let route = if pair == 0 {
                                    "speaker 1-2"
                                } else {
                                    "actuators 3-4"
                                };
                                tracing::info!(
                                    route,
                                    "haptics: first non-silent USB output submitted"
                                );
                            }
                        }
                        played += out_frames as u64;
                    }
                } else if padding == 0 {
                    starved += 1;
                }

                if LOG.load(Ordering::Relaxed) && logged.elapsed() >= Duration::from_secs(5) {
                    limiter.report("USB");
                    let secs = logged.elapsed().as_secs_f32();
                    tracing::info!(
                        mixer_frames_per_s = stats.0 as f32 / secs,
                        dropped = stats.1,
                        peak_db = 20.0 * stats.2.max(1e-9).log10(),
                        gain_db = 20.0 * f32::from_bits(GAIN.load(Ordering::Relaxed)).log10(),
                        speaker_frames_per_s = speaker_stats.0 as f32 / secs,
                        speaker_peak_db = 20.0 * speaker_stats.2.max(1e-9).log10(),
                        route6_lookups = ROUTED.swap(0, Ordering::Relaxed),
                        output_layout = super::output_layout(),
                        rumble_heavy = format_args!("{target_low:.2}"),
                        rumble_light = format_args!("{target_high:.2}"),
                        played_per_s = played as f32 / secs,
                        starved,
                        "haptics: levels"
                    );
                    logged = Instant::now();
                    played = 0;
                    starved = 0;
                }
            }
            let _ = client.Stop();
            Ok(())
        }
    }
}

#[cfg(windows)]
pub(super) fn install() {
    static INSTALLED: AtomicBool = AtomicBool::new(false);
    if INSTALLED.swap(true, Ordering::AcqRel) {
        return;
    }
    let Some(base) = crate::runtime::main_image() else {
        return;
    };
    // SAFETY: called while the HLE modules are set up, before the title runs.
    unsafe { apply_asked(base, crate::runtime::image_size(base)) };
}

#[cfg(test)]
mod tests {
    use super::*;

    static ROUTE_STATE: Mutex<()> = Mutex::new(());

    #[test]
    fn ring_keeps_order_and_drops_oldest() {
        let mut r = Ring::new(4);
        r.push(&[1.0, 2.0, 3.0], &[-1.0, -2.0, -3.0]);
        r.push(&[4.0, 5.0], &[-4.0, -5.0]);
        assert_eq!(r.dropped, 1);
        assert_eq!(r.frames, 2);
        assert_eq!(r.peak, 5.0);
        let mut out = [[0.0; 2]; 8];
        assert_eq!(r.pop_into(&mut out), 4);
        assert_eq!(
            out[..4],
            [[2.0, -2.0], [3.0, -3.0], [4.0, -4.0], [5.0, -5.0]]
        );
        assert_eq!(r.pop_into(&mut out), 0);
        r.push(&[1.0, 2.0, 3.0], &[0.0; 3]);
        r.trim(1);
        assert_eq!(r.pop_into(&mut out), 1);
        assert_eq!(out[0], [3.0, 0.0]);
    }

    #[test]
    fn speaker_knee_and_peak_counts_are_independent_of_actuators() {
        let frames = [[0.85, -0.85], [0.93, -1.1535], [8.0, f32::NAN]];
        let mut out = [0.0; 12];
        interleave(&[[1.5, -1.5]; 3], &frames, 1.0, 1.0, 4, &mut out);
        assert_eq!(&out[..4], &[0.85, -0.85, 1.0, -1.0]);
        assert!((0.85..0.93).contains(&out[4]));
        assert!(out[5] > -1.0 && -out[5] > out[4]);
        assert_eq!(&out[8..10], &[1.0, 0.0]);
        let mut stats = SpeakerStats::default();
        stats.observe(&frames, 1.0);
        assert_eq!((stats.limited, stats.over, stats.peak), (3, 2, 8.0));
    }

    #[test]
    fn interleaves_speaker_and_haptics_channels() {
        let mut out = [9.0f32; 8];
        interleave(
            &[[0.1, -0.2], [0.5, 0.9]],
            &[[0.25, 0.25]],
            1.0,
            2.0,
            4,
            &mut out,
        );
        assert_eq!(out, [0.5, 0.5, 0.1, -0.2, 0.0, 0.0, 0.5, 0.9]);
        let mut out = [9.0f32; 4];
        interleave(&[[0.1, 0.2]], &[[0.1, 0.2]], 1.0, 1.0, 2, &mut out);
        assert_eq!(out, [0.0; 4]);
    }

    #[test]
    fn soft_limiter_is_linear_inside_knee_and_monotonic_above() {
        assert_eq!(soft_limit(0.0), 0.0);
        assert_eq!(soft_limit(0.75), 0.75);
        assert_eq!(soft_limit(-0.75), -0.75);
        assert_eq!(soft_limit(f32::NAN), 0.0);
        assert_eq!(soft_limit(f32::INFINITY), 0.0);
        let a = soft_limit(0.9);
        let b = soft_limit(1.25);
        let c = soft_limit(4.0);
        assert!(a > 0.75 && a < b && b < c && c <= 1.0);
        assert!((soft_limit(-1.25) + b).abs() < 1e-6);
    }

    #[test]
    fn rumble_synth_fuses_ducks_and_decays() {
        let mut synth = RumbleSynth::new();
        assert!(!synth.is_active(0.0, 0.0, DEFAULT_RUMBLE_MIX));
        assert!(synth.is_active(0.6, 0.0, DEFAULT_RUMBLE_MIX));
        assert!(!synth.is_active(0.6, 0.0, 0.0));
        assert_eq!(
            synth.process_frame([0.9, -1.2], 1.0, 0.0, 0.0, DEFAULT_RUMBLE_MIX),
            [0.9, -1.0]
        );
        let mut energy_l = 0.0f32;
        let mut energy_r = 0.0f32;
        for _ in 0..2400 {
            let [l, r] = synth.process_frame([0.0, 0.0], 1.0, 0.8, 0.0, 0.65);
            assert!(l.abs() <= 1.0 && r.abs() <= 1.0);
            energy_l += l * l;
            energy_r += r * r;
        }
        assert!(energy_l > energy_r && energy_r > 1.0);
        for _ in 0..12_000 {
            synth.process_frame([0.0, 0.0], 1.0, 0.0, 0.0, 0.65);
        }
        assert!(!synth.is_active(0.0, 0.0, 0.65));
    }

    #[test]
    fn resampler_preserves_rate_ratios() {
        let input: Vec<[f32; 2]> = (0..480)
            .map(|i| {
                let s = (TAU * 100.0 * i as f32 / RATE as f32).sin();
                [s, -s]
            })
            .collect();
        let mut down = Resampler::new(44_100);
        let mut out_44 = vec![[0.0; 2]; 512];
        let n44 = down.process(&input, &mut out_44);
        assert!((439..=442).contains(&n44), "got {n44}");
        let mut up = Resampler::new(96_000);
        let mut out_96 = vec![[0.0; 2]; 1024];
        let n96 = up.process(&input, &mut out_96);
        assert!((956..=960).contains(&n96), "got {n96}");
    }

    #[test]
    fn pad_group_centre_folds_for_surround_output() {
        let silence = [0.0f32; FRAME];
        let mut centre = [0.5f32; FRAME];
        centre[FRAME - 1] = -1.0;
        let quiet = Some(&silence[..]);
        let [left, right] = fold([quiet, quiet, quiet, quiet, Some(&centre)]);
        assert_eq!(left, right);
        assert_eq!((left[0], left[FRAME - 1]), (0.5 * 0.707, -0.707));
    }

    #[test]
    fn route_table_and_radio_stub_match_build() {
        assert_eq!(ROUTE_TABLE + (ROUTE_SPEAKER - ROUTE_FIRST) * 4, 0x674_f480);
        assert_eq!(ROUTE_TABLE + (ROUTE_HAPTICS - ROUTE_FIRST) * 4, 0x674_f484);
        assert_eq!(REGISTERED_MAX, 18);
        let rel = i32::from_le_bytes(PAD_HAPTICS_TAIL_BYTES[1..].try_into().unwrap());
        assert_eq!(
            (PAD_HAPTICS_TAIL as i64 + 5 + i64::from(rel)) as usize,
            REGISTER_GROUP
        );
        let rel = i32::from_le_bytes(ROUTE_REWRITE_BYTES[6..].try_into().unwrap());
        assert_eq!(
            (ROUTE_REWRITE as i64 + 10 + i64::from(rel)) as usize,
            ROUTE_REWRITE_NEXT
        );
        let rel = i32::from_le_bytes(ROUTE6_BRANCH_BYTES[2..].try_into().unwrap());
        assert_eq!(
            (ROUTE6_BRANCH as i64 + 6 + i64::from(rel)) as usize,
            0x4de_6fbc
        );
        let (at, flag, back) = (0x1_0000_0060usize, 0x1_0000_0048usize, 0x1_40b9_a3c6usize);
        let c = radio_stub(at, flag, back).unwrap();
        assert_eq!(c[..9], RADIO_GROUP_STORE_BYTES);
        let disp = i32::from_le_bytes(c[11..15].try_into().unwrap()) as i64;
        assert_eq!(at as i64 + 19 + disp, flag as i64);
        assert_eq!(c[21..30], RADIO_ROUTE_STORE);
        assert!(radio_stub(0x1_0000_0000, 0x4_0000_0000, back).is_none());
    }

    #[test]
    fn speaker_and_radio_route_gating() {
        let _one = ROUTE_STATE.lock().unwrap_or_else(|e| e.into_inner());
        let reader = speaker_reader();
        RADIO.store(true, Ordering::Relaxed);
        SPEAKER.store(true, Ordering::Relaxed);
        PAD_GROUP.store(0x1000, Ordering::Release);
        PAD_ID.store(23, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Release);
        HAPTICS_DISABLED.store(false, Ordering::Release);
        PLAYING.store(true, Ordering::Release);
        refresh_route_six();
        assert_eq!(
            (route_six(), speaker_route(0, 6, 0), radio_on()),
            (6, 23, true)
        );
        // Turning off actuator haptics keeps the pad speaker and police radio live.
        HAPTICS_DISABLED.store(true, Ordering::Release);
        STREAMING.store(true, Ordering::Release);
        refresh_route_six();
        assert!(!is_streaming());
        assert_eq!(
            (route_six(), speaker_route(0, 6, 0), radio_on()),
            (6, 23, true)
        );
        STREAMING.store(false, Ordering::Release);
        HAPTICS_DISABLED.store(false, Ordering::Release);
        set_speaker("0");
        assert_eq!(
            (route_six(), speaker_route(0, 6, 0), radio_on()),
            (2, 0, false)
        );
        set_speaker("1");
        set_police_radio("0");
        assert_eq!((route_six(), radio_on()), (6, false));
        set_police_radio("1");
        drop(reader);
        assert_eq!(route_six(), 2);
        PLAYING.store(false, Ordering::Release);
        PAD_GROUP.store(0, Ordering::Release);
        ACTIVE.store(false, Ordering::Release);
        refresh_route_six();
    }

    #[cfg(windows)]
    #[test]
    fn hook_install_keeps_speaker_enabled_when_haptics_is_off() {
        use super::super::playstation::Mode;
        assert_eq!(hook_disabled_by(HapticsSetting::Off, true, || Mode::Auto), None);
        assert_eq!(
            hook_disabled_by(HapticsSetting::Off, false, || Mode::Auto),
            Some(HookDisabledBy::AllOff)
        );
        assert_eq!(
            hook_disabled_by(HapticsSetting::Off, true, || Mode::Off),
            Some(HookDisabledBy::DualSense)
        );
        assert_eq!(
            hook_disabled_by(HapticsSetting::ForceOn, false, || Mode::Off),
            None
        );
    }

    #[cfg(windows)]
    #[test]
    fn live_disabling_haptics_preserves_active_speaker() {
        let _one = ROUTE_STATE.lock().unwrap_or_else(|e| e.into_inner());
        let reader = speaker_reader();
        HOOKED.store(true, Ordering::Release);
        STOPPING.store(false, Ordering::Release);
        PLAYER_STARTED.store(true, Ordering::Release);
        ACTIVE.store(true, Ordering::Release);
        PLAYING.store(true, Ordering::Release);
        STREAMING.store(true, Ordering::Release);
        SPEAKER.store(true, Ordering::Release);
        RADIO.store(true, Ordering::Release);
        PAD_GROUP.store(0x2000, Ordering::Release);
        PAD_ID.store(19, Ordering::Relaxed);
        HAPTICS_DISABLED.store(false, Ordering::Release);

        assert!(set_live_mode("0"));
        assert!(!is_streaming());
        assert!(speaker_live());
        assert!(radio_on());

        set_speaker("0");
        assert!(!speaker_live());
        assert!(!ACTIVE.load(Ordering::Acquire));

        set_speaker("1");
        assert!(speaker_live());
        assert!(!is_streaming());

        // Restore static test flags.
        PLAYER_STARTED.store(false, Ordering::Release);
        HOOKED.store(false, Ordering::Release);
        ACTIVE.store(false, Ordering::Release);
        PLAYING.store(false, Ordering::Release);
        STREAMING.store(false, Ordering::Release);
        HAPTICS_DISABLED.store(false, Ordering::Release);
        PAD_GROUP.store(0, Ordering::Release);
        drop(reader);
        refresh_route_six();
    }

    #[test]
    fn menu_handoff_requires_active_usb_and_matching_pad_id() {
        let _one = ROUTE_STATE.lock().unwrap_or_else(|e| e.into_inner());
        *lock() = Some(Ring::new(8));
        ACTIVE.store(true, Ordering::Release);
        HAPTICS_DISABLED.store(false, Ordering::Release);
        MENU_PAD.store(0, Ordering::Release);
        USB_READY.store(false, Ordering::Release);
        assert!(!menu_for(0));
        USB_READY.store(true, Ordering::Release);
        assert!(menu_for(0));
        assert!(!menu_for(1));
        let motors = super::super::Feedback::current().motors(100, 200);
        menu_request(0, Some(motors));
        menu_request(1, None);
        assert_eq!(lock().as_ref().unwrap().menu, Some((0, motors)));
        menu_request(0, None);
        assert!(lock().as_ref().unwrap().menu.is_none());
        MENU_PAD.store(NO_PAD, Ordering::Release);
        USB_READY.store(false, Ordering::Release);
        ACTIVE.store(false, Ordering::Release);
    }

    #[test]
    fn speaker_and_actuator_gains_clamp_safely() {
        let _one = ROUTE_STATE.lock().unwrap_or_else(|e| e.into_inner());
        let db = |text: Option<&str>| 20.0 * speaker_gain_from_text(text).log10();
        assert!(db(None).abs() < 1e-4);
        assert!((db(Some("+24")) - 6.0).abs() < 1e-3);
        assert!((db(Some("-60")) + 24.0).abs() < 1e-3);
        let hdb = |text: Option<&str>| 20.0 * gain_from_text(text).log10();
        assert!((hdb(None) - DEFAULT_GAIN_DB).abs() < 1e-3);
        assert!((hdb(Some("40")) - 24.0).abs() < 1e-3);
        assert!((hdb(Some("-100")) + 24.0).abs() < 1e-3);
        assert_eq!(parse_rumble_mix(None), DEFAULT_RUMBLE_MIX);
        assert_eq!(parse_rumble_mix(Some("0")), 0.0);
        assert_eq!(parse_rumble_mix(Some("5.0")), 1.5);
    }

    #[test]
    fn radio_emitter_restarts_once_per_generation() {
        let mut seen = Vec::new();
        assert!(!radio_needs_restart(&mut seen, 0x10, 0));
        assert!(radio_needs_restart(&mut seen, 0x10, 1));
        assert!(!radio_needs_restart(&mut seen, 0x10, 1));
        assert!(radio_needs_restart(&mut seen, 0x10, 2));
        for e in 0..100 {
            radio_needs_restart(&mut seen, 0x1000 + e, 2);
        }
        assert_eq!(seen.len(), 64);
    }

    #[test]
    fn busy_audio_relinquishes_both_queues_without_disabling_hid() {
        let _one = ROUTE_STATE.lock().unwrap_or_else(|e| e.into_inner());
        let reader = speaker_reader();
        let generation = READER_GENERATION.load(Ordering::Acquire);
        for mut queue in [lock(), lock_speaker()] {
            *queue = Some(Ring::new(8));
            queue.as_mut().unwrap().push(&[1.0], &[1.0]);
        }
        USB_READY.store(true, Ordering::Release);
        STREAMING.store(true, Ordering::Release);
        PLAYING.store(true, Ordering::Release);
        audio_unavailable();
        assert!(same_reader(generation));
        assert!(!USB_READY.load(Ordering::Acquire));
        assert!(!STREAMING.load(Ordering::Acquire));
        assert!(!PLAYING.load(Ordering::Acquire));
        assert_eq!(lock().as_ref().unwrap().len, 0);
        assert_eq!(lock_speaker().as_ref().unwrap().len, 0);
        drop(reader);
    }

    #[test]
    fn reader_replacement_invalidates_stream_even_when_count_returns_to_one() {
        let _one = ROUTE_STATE.lock().unwrap_or_else(|e| e.into_inner());
        let first = speaker_reader();
        let generation = READER_GENERATION.load(Ordering::Acquire);
        assert!(same_reader(generation));
        RUMBLE_LEVELS.store(123, Ordering::Relaxed);
        STREAMING.store(true, Ordering::Release);
        PLAYING.store(true, Ordering::Release);
        USB_READY.store(true, Ordering::Release);
        let second = speaker_reader();
        assert!(!same_reader(generation));
        assert_eq!(RUMBLE_LEVELS.load(Ordering::Relaxed), 0);
        assert!(!STREAMING.load(Ordering::Acquire));
        assert!(!PLAYING.load(Ordering::Acquire));
        assert!(!USB_READY.load(Ordering::Acquire));
        drop(first);
        assert!(one_wired_reader());
        assert!(!same_reader(generation));
        drop(second);
        assert!(!same_reader(READER_GENERATION.load(Ordering::Acquire)));
    }

    #[cfg(windows)]
    #[test]
    fn wake_player_interrupts_retry_promptly() {
        use std::time::{Duration, Instant};
        let seq = wake_seq();
        let waker = std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(20));
            wake_player();
        });
        let started = Instant::now();
        wait_for_retry(seq, Duration::from_secs(3));
        assert!(started.elapsed() < Duration::from_millis(500));
        waker.join().unwrap();
    }
}

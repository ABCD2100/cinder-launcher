//! `gameinput.dll`: input devices from the host. Gamepads (host slots 0-3)
//! come from SDL3 when available, else from XInput (`host`), with native
//! PlayStation HID alongside either backend when enabled;
//! while none is connected, the keyboard drives one
//! stand-in gamepad (`FALLBACK_BUTTONS`). The keyboard is a device of its own
//! too. A poll thread turns host state into readings (a new one per change)
//! and runs device callbacks on connect and disconnect. `CINDER_INPUT_SCRIPT`
//! plays a script of presses on host slot 0 (`script`).
#![allow(non_snake_case)]
// Title code calls these through the objects, passing pointers the real API
// would trust.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::collections::VecDeque;
use std::ffi::c_void;
use std::ops::Deref;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Condvar, LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use super::xasync::{E_INVALIDARG, E_NOTIMPL};
use super::xgameruntime::{HRESULT, S_OK};
use crate::{HleExport, HleModule};

pub mod mouse;
mod feedback;
mod haptics;
mod letters;
pub use letters::printed_letters;
mod taps;
mod routing;
mod playstation;
mod ps5_trigger;
mod script;
mod sdl;
mod stats;
#[cfg(any(windows, test))]
mod touchpad;

pub(crate) use feedback::set_feedback_strength;
use feedback::{Feedback, Motors};

/// Whether a PlayStation pad (DualSense, DualSense Edge, or DualShock 4) is connected over HID.
pub fn playstation_pad_present() -> bool {
    playstation::present()
}

/// Whether PlayStation capacitive touchpad world-map navigation should keep
/// the `mapmouse` camera hooks installed even under `CINDER_CONTROLS=pad`.
pub(crate) fn playstation_touchpad_map_enabled() -> bool {
    playstation::touchpad_map_enabled()
}

/// Stops rumble and releases DualSense adaptive trigger resistance on all open
/// PlayStation pads before process exit (#875).
pub fn stop_playstation_rumble() -> bool {
    #[cfg(windows)]
    {
        playstation::stop_rumble()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Whether an XInput pad (an Xbox pad, or one a remapper shows as one) is in
/// any of the four slots right now. Asked once at start for the prompt style:
/// an empty slot can take up to ~67 ms to answer.
#[cfg(windows)]
pub fn xinput_pad_present() -> bool {
    use windows_sys::Win32::UI::Input::XboxController::{XINPUT_STATE, XInputGetState};
    (0..4u32).any(|slot| {
        let mut state = XINPUT_STATE::default();
        // SAFETY: room for the state.
        unsafe { XInputGetState(slot, &mut state) == 0 }
    })
}

#[cfg(not(windows))]
pub fn xinput_pad_present() -> bool {
    false
}

/// Installs the DualSense adaptive-trigger, R2 vehicle notch, PS5 rumble curve,
/// dynamic lightbar, and USB PadHaptics audio hooks, and registers a console
/// control handler so Ctrl+C / console close releases active triggers cleanly.
pub fn install_dualsense_triggers() {
    #[cfg(windows)]
    {
        if playstation::mode() != playstation::Mode::Off {
            playstation::install_hook();
            haptics::install();
            playstation::watch();
        }
        install_console_ctrl_handler();
    }
}

/// Turns the DualSense built-in pad speaker on or off live from F10.
pub fn set_dualsense_speaker(mode: &str) {
    haptics::set_speaker(mode);
}

/// Updates the DualSense built-in pad speaker gain live in dB (`-24..=+6` dB).
pub fn set_dualsense_speaker_gain_db(db: f32) {
    haptics::set_speaker_gain_db(db);
}

/// Turns police radio routing to the DualSense speaker on or off live from F10.
pub fn set_dualsense_police_radio(mode: &str) {
    haptics::set_police_radio(mode);
}

/// Turns the PS5 R2 Adaptive Speed Limiter on or off live from F10.
pub fn set_dualsense_speed_limiter(mode: &str) {
    playstation::set_live_speed_limiter(mode);
}

/// Turns the 1.5 kHz USB actuator anti-aliasing low-pass filter on or off live.
pub fn set_dualsense_haptics_lowpass(mode: &str) {
    haptics::set_lowpass(mode);
}

/// Updates the DualSense LED light bar colour live from the F10 menu
/// (`None` or `"dynamic"` returns control to the title's live light bar).
pub fn set_dualsense_lightbar(spec: Option<&str>) {
    playstation::set_live_lightbar(spec);
}

/// Toggles USB PadHaptics live from the F10 menu when the mixer hook is active.
/// Returns `false` if haptics was disabled at startup and requires a restart.
pub fn set_dualsense_haptics(mode: &str) -> bool {
    #[cfg(windows)]
    {
        haptics::set_live_mode(mode)
    }
    #[cfg(not(windows))]
    {
        let _ = mode;
        false
    }
}

/// Whether the PadHaptics mixer hook is installed for live toggling.
pub fn dualsense_haptics_live() -> bool {
    #[cfg(windows)]
    {
        haptics::is_hooked()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Updates the USB PadHaptics actuator gain live in dB from the F10 menu.
pub fn set_dualsense_haptics_gain_db(db: f32) {
    haptics::set_gain_db(db);
}

/// Updates the DualSense adaptive trigger effect intensity live from the F10 menu
/// (`"strong"`, `"medium"`, `"weak"`, or `"off"`).
pub fn set_dualsense_trigger_intensity(spec: &str) {
    playstation::set_live_trigger_intensity(spec);
}

/// Releases the pads and gives the overlay worker a bounded time to finish
/// on orderly exit (LarpCity #205). Safe from unwinding/crash paths.
pub fn shutdown() {
    if std::thread::panicking() {
        return shutdown_on_crash();
    }
    release_pads();
    #[cfg(windows)]
    cinder_gpu::overlay::shutdown();
}

/// Signals the overlay worker without blocking on fatal paths.
pub(super) fn shutdown_on_crash() {
    #[cfg(windows)]
    cinder_gpu::overlay::request_stop();
    release_pads();}

/// Updates L2 (`right = false`) or R2 (`right = true`) DualSense trigger
/// strength live (`"same"`, `"strong"`, `"medium"`, `"weak"`, or `"off"`).
pub fn set_dualsense_trigger_side_intensity(right: bool, spec: &str) {
    playstation::set_live_side_intensity(right, spec);
}

/// Releases DualSense adaptive triggers (`0x05`), stops rumble motors on all
/// connected PlayStation and XInput pads, and stops USB PadHaptics streaming.
fn release_pads() {
    #[cfg(windows)]
    {
        haptics::stop();
        playstation::stop_rumble();
        host::stop_xinput_rumble();
    }
}

#[cfg(windows)]
fn install_console_ctrl_handler() {
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetConsoleCtrlHandler(
            handler: Option<unsafe extern "system" fn(u32) -> i32>,
            add: i32,
        ) -> i32;
    }
    unsafe extern "system" fn on_ctrl(ctrl_type: u32) -> i32 {
        // CTRL_C_EVENT (0), CTRL_BREAK_EVENT (1), CTRL_CLOSE_EVENT (2).
        if ctrl_type <= 2 {
            shutdown();
        }
        0 // FALSE: continue to default handler after pads are released.
    }
    INSTALLED.call_once(|| {
        // SAFETY: valid process-lifetime console control handler.
        unsafe {
            SetConsoleCtrlHandler(Some(on_ctrl), 1);
        }
    });
}

/// The documented errors.
pub const DEVICE_DISCONNECTED: HRESULT = 0x838A_0001_u32 as i32;
pub const DEVICE_NOT_FOUND: HRESULT = 0x838A_0002_u32 as i32;
pub const READING_NOT_FOUND: HRESULT = 0x838A_0003_u32 as i32;
pub const REFERENCE_TOO_OLD: HRESULT = 0x838A_0004_u32 as i32;
const E_NOINTERFACE: HRESULT = 0x8000_4002_u32 as i32;

/// Input kinds (bits) our devices have.
const KEYBOARD_KIND: u32 = 0x10;
const GAMEPAD_KIND: u32 = 0x4_0000;
/// Device status of a connected device: connected, input enabled.
const STATUS_CONNECTED: u32 = 0x3;
const ASYNC_ENUMERATION: u32 = 1;

/// Gamepad buttons; the title maps each bit to one of its pad buttons.
const MENU: u32 = 0x1;
const VIEW: u32 = 0x2;
const A: u32 = 0x4;
const B: u32 = 0x8;
const X: u32 = 0x10;
const Y: u32 = 0x20;
const UP: u32 = 0x40;
const DOWN: u32 = 0x80;
const LEFT: u32 = 0x100;
const RIGHT: u32 = 0x200;
const LEFT_SHOULDER: u32 = 0x400;
const RIGHT_SHOULDER: u32 = 0x800;
const LEFT_STICK: u32 = 0x1000;
const RIGHT_STICK: u32 = 0x2000;

/// Devices: host pad slots, the keyboard's stand-in pad, the keyboard.
const PADS: usize = 4;
const FALLBACK: usize = PADS;
const KEYBOARD: usize = PADS + 1;
const DEVICES: usize = PADS + 2;

/// Readings kept per device for next/previous lookups.
const HISTORY: usize = 32;
const POLL: Duration = Duration::from_millis(8);

/// The keyboard's stand-in gamepad (virtual key, button); README lists it.
/// Sticks: W/A/S/D left, I/J/K/L right; triggers Z and C.
const FALLBACK_BUTTONS: [(u8, u32); 14] = [
    (0x1B, MENU), // Esc
    (0x09, VIEW), // Tab
    (0x0D, A),    // Enter
    (0x08, B),    // Backspace
    (b'X', X),
    (b'Y', Y),
    (0x26, UP), // arrows
    (0x28, DOWN),
    (0x25, LEFT),
    (0x27, RIGHT),
    (b'Q', LEFT_SHOULDER),
    (b'E', RIGHT_SHOULDER),
    (b'F', LEFT_STICK),
    (b'H', RIGHT_STICK),
];

/// A gamepad reading: triggers 0 to 1, sticks -1 to 1 (up positive).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct PadState {
    buttons: u32,
    left_trigger: f32,
    right_trigger: f32,
    left_x: f32,
    left_y: f32,
    right_x: f32,
    right_y: f32,
}

impl PadState {
    /// Whether anything on the pad is pressed or held off its rest.
    fn pressed(&self) -> bool {
        self.buttons != 0
            || [self.left_trigger, self.right_trigger, self.left_x, self.left_y, self.right_x, self.right_y]
                .iter()
                .any(|v| v.abs() > 0.25)
    }
}

/// The kind of device the player used last, for prompts that follow it
/// (`CINDER_PROMPTS=auto`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LastInput {
    /// A key, a mouse button or a mouse movement.
    KeyboardMouse,
    /// A host pad read through XInput or SDL, which do not say what it is.
    Pad,
    /// A DualSense or DualShock 4 read over native HID.
    PlayStationPad,
}

/// [`LastInput`] as a number; 0 until anything is used.
static LAST_INPUT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

impl LastInput {
    const fn code(self) -> u8 {
        match self {
            Self::KeyboardMouse => 1,
            Self::Pad => 2,
            Self::PlayStationPad => 3,
        }
    }

    const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::KeyboardMouse),
            2 => Some(Self::Pad),
            3 => Some(Self::PlayStationPad),
            _ => None,
        }
    }
}

fn note_input(input: LastInput) {
    LAST_INPUT.store(input.code(), Ordering::Relaxed);
}

/// The kind of device the player used last; `None` until any is used.
pub fn last_input() -> Option<LastInput> {
    LastInput::from_code(LAST_INPUT.load(Ordering::Relaxed))
}

#[cfg(test)]
#[test]
fn each_last_device_kind_reads_back_and_nothing_used_reads_as_none() {
    for input in [LastInput::Pad, LastInput::KeyboardMouse, LastInput::PlayStationPad] {
        assert_eq!(LastInput::from_code(input.code()), Some(input));
    }
    assert_eq!(LastInput::from_code(0), None);
}

/// A pad of the host's (not the script, not the keyboard) has pressed
/// something since the start.
static HOST_PAD_USED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct PadActivity([AtomicU64; PADS]);

impl PadActivity {
    const fn new() -> Self { Self([const { AtomicU64::new(0) }; PADS]) }

    fn observe(&self, slot: usize, pad: &PadState, now: u64) {
        if pad.pressed() {
            self.0[slot].store(now.saturating_add(300_000), Ordering::Relaxed);
        }
    }

    fn gone(&self, slot: usize) { self.0[slot].store(0, Ordering::Relaxed); }

    fn maps_keys(&self, mode: mouse::ControlsMode, ever_used: bool, now: u64) -> bool {
        match mode {
            mouse::ControlsMode::Auto => !self.0.iter().any(|until| now < until.load(Ordering::Relaxed)),
            mouse::ControlsMode::Mnk => true,
            // Preserve the legacy keyboard stand-in in pad mode.
            mouse::ControlsMode::Pad => !ever_used,
        }
    }
}

static ACTIVITY: PadActivity = PadActivity::new();

fn observe_pad(slot: usize, pad: &PadState, kind: LastInput) {
    ACTIVITY.observe(slot, pad, now());
    if pad.pressed() {
        host::display_activity();
        note_input(kind);
        if !HOST_PAD_USED.load(Ordering::Relaxed) {
            HOST_PAD_USED.store(true, Ordering::Relaxed);
            tracing::debug!(slot, "input: first activity on a host pad");
        }
    }
}

fn maps_keys() -> bool {
    ACTIVITY.maps_keys(mouse::controls_mode(), HOST_PAD_USED.load(Ordering::Relaxed), now())
}

#[cfg(test)]
#[test]
fn idle_or_disconnected_pads_hand_mapped_input_back_without_stealing_it_from_another_pad() {
    use mouse::ControlsMode::{Auto, Mnk, Pad};
    let activity = PadActivity::new();
    let pressed = PadState { buttons: A, ..Default::default() };
    activity.observe(0, &PadState { left_x: 0.1, ..Default::default() }, 10);
    assert!(activity.maps_keys(Auto, false, 10));
    activity.observe(0, &pressed, 100);
    assert!(!activity.maps_keys(Auto, true, 101));
    assert!(activity.maps_keys(Mnk, true, 101));
    // Polling a held, unchanged packet renews its priority.
    activity.observe(0, &pressed, 290_100);
    activity.observe(1, &pressed, 300_000);
    activity.gone(0);
    assert!(!activity.maps_keys(Auto, true, 599_999));
    assert!(activity.maps_keys(Auto, true, 600_000));
    activity.observe(1, &pressed, 610_000);
    activity.gone(1);
    assert!(activity.maps_keys(Auto, true, 610_001));
    assert!(!activity.maps_keys(Pad, true, 610_001));
}
/// Per host slot: the times the host's state for it changed (its packet
/// number), since the last report.
static HOST_PACKETS: [AtomicU64; PADS] = [const { AtomicU64::new(0) }; PADS];
/// Per host slot: by how much its packet number rose, since the last
/// report (above [`HOST_PACKETS`]: the host's state changed more than once
/// between two polls).
static HOST_PACKET_STEPS: [AtomicU64; PADS] = [const { AtomicU64::new(0) }; PADS];

/// What a read of a host slot with a pad feeds besides its state, for
/// either host source: the counts of its packet number ([`HOST_PACKETS`],
/// [`HOST_PACKET_STEPS`]), a debug line per press and release, and
/// [`HOST_PAD_USED`].
#[derive(Default)]
struct Packets {
    /// The packet number last seen per slot.
    packet: [Option<u32>; PADS],
    /// Per slot, what was down when last read: XInput's button bits, and
    /// above them the two triggers past half way.
    down: [u32; PADS],
}

impl Packets {
    /// A read of `slot`: its packet number (a count of the host state's
    /// changes), what is down (in [`Packets::down`]'s layout), its state.
    fn read(&mut self, slot: usize, packet: u32, down: u32, pad: &PadState) {
        let steps = self.packet[slot].map_or(0, |before| packet.wrapping_sub(before));
        if self.packet[slot] != Some(packet) {
            self.packet[slot] = Some(packet);
            stats::host_packet(slot, steps);
        }
        // A line per press and release, with the log's own time: beside
        // the kernel's time for the same event (`evtest` on the pad) it
        // gives the delay below this read.
        if down != self.down[slot] {
            tracing::debug!(
                "input edge: host slot {slot} buttons {:#06x} -> {:#06x}, triggers down (left, right) {:?} -> {:?}, \
                 packet number up {steps}",
                self.down[slot] & 0xffff,
                down & 0xffff,
                (self.down[slot] >> 16 & 1, self.down[slot] >> 17 & 1),
                (down >> 16 & 1, down >> 17 & 1),
            );
            self.down[slot] = down;
        }
        observe_pad(slot, pad, LastInput::Pad);
    }

    /// `slot` was found empty: the next pad there starts a count of its own.
    fn gone(&mut self, slot: usize) {
        self.packet[slot] = None;
        self.down[slot] = 0;
        ACTIVITY.gone(slot);
    }
}

/// One key held down: scan code (0xE0xx when extended), character, key.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct KeyState {
    scan_code: u32,
    code_point: u32,
    virtual_key: u8,
    dead_key: bool,
}

const _: () = assert!(size_of::<KeyState>() == 12 && size_of::<PadState>() == 28);

/// The host's input.
trait Source: Send {
    fn identity(&self, slot:usize) -> routing::Id { routing::Id::Xinput(slot) }
    /// The pad in host slot `slot`, `None` when the slot is empty.
    fn pad(&mut self, slot: usize) -> Option<PadState>;
    /// Keys held down; none while the title's window lacks focus.
    fn keys(&mut self) -> Vec<KeyState>;
    /// What sets a pad's motor speeds on the host (slot; low frequency,
    /// left; high frequency, right). Apart from the source: the host's call
    /// can block, and must not hold up the readings.
    fn rumbler(&self) -> Rumbler;
}

type Rumbler = Box<dyn FnMut(usize, routing::Id, [Motors; 2]) + Send>;

fn fallback(keys: &[KeyState]) -> (PadState, mouse::PedalKeys, Option<u64>) {
    if mouse::mnk_enabled() {
        return mouse::mnk_pad(keys);
    }
    let on = |vk: u8| {
        let vk = letters::printed(vk);
        if keys.iter().any(|k| k.virtual_key == vk) {
            1.0
        } else {
            0.0
        }
    };
    let pad = PadState {
        buttons: FALLBACK_BUTTONS
            .iter()
            .filter(|(vk, _)| on(*vk) != 0.0)
            .fold(0, |all, (_, bit)| all | bit),
        left_trigger: on(b'Z'),
        right_trigger: on(b'C'),
        left_x: on(b'D') - on(b'A'),
        left_y: on(b'W') - on(b'S'),
        right_x: on(b'L') - on(b'J'),
        right_y: on(b'I') - on(b'K'),
    };
    (pad, mouse::PedalKeys::default(), None)
}

/// A pad with the keyboard's stand-in state on top: its buttons added, and
/// a trigger or stick the keys drive taking the keys' value while held.
fn with_keys(pad: PadState, keys: &PadState, gas: f32, brake: f32) -> PadState {
    let or = |pad: f32, key: f32| if key != 0.0 { key } else { pad };
    // Taps turns digital presses past half travel into 1.0. Merge analog
    // pedals afterwards, without reducing a physical trigger's travel.
    let trigger = |pad: f32, key: f32, pedal: f32| {
        let value = or(pad, key);
        if pedal > 0.0 { value.max(pedal) } else { value }
    };
    PadState {
        buttons: pad.buttons | keys.buttons,
        left_trigger: trigger(pad.left_trigger, keys.left_trigger, brake),
        right_trigger: trigger(pad.right_trigger, keys.right_trigger, gas),
        left_x: or(pad.left_x, keys.left_x),
        left_y: or(pad.left_y, keys.left_y),
        right_x: or(pad.right_x, keys.right_x),
        right_y: or(pad.right_y, keys.right_y),
    }
}

#[cfg(test)]
#[test]
fn key_pedals_bypass_tap_replay_and_preserve_native_travel() {
    let native = PadState { left_trigger: 0.8, right_trigger: 0.1, buttons: A, ..Default::default() };
    let mut taps = taps::Taps::default();
    let keys = taps.poll(PadState::default(), true, 1);
    let merged = with_keys(native, &keys, 0.6, 0.3);
    assert_eq!(merged, PadState { right_trigger: 0.6, ..native });
    taps.read(merged);
    let released = taps.poll(PadState::default(), true, 2);
    assert_eq!(with_keys(native, &released, 0.0, 0.0), native);
    assert_eq!(with_keys(native, &released, 0.0, 0.9).left_trigger, 0.9);
}

/// The performance panel's key, F9 (`cinder_gpu::overlay::perf`): each
/// press shows the next size or hides the panel.
/// The title is not given the key.
fn perf_key(mut keys: Vec<KeyState>) -> Vec<KeyState> {
    static MARK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let pressed = hitch_chord(&keys);
    if !MARK.swap(pressed, Ordering::Relaxed) && pressed {
        tracing::info!(input_us = now(), "frame marker: Ctrl+F1");
    }
    if pressed {
        keys.retain(|key| key.virtual_key != 0x70);
    }
    const F9: u8 = 0x78;
    // (The panel also reads the key itself now and then, for when the title does not poll.)
    cinder_gpu::overlay::perf::key(keys.iter().any(|k| k.virtual_key == F9));
    keys.retain(|k| k.virtual_key != F9);
    keys
}

fn hitch_chord(keys: &[KeyState]) -> bool {
    keys.iter().any(|k| k.virtual_key == 0x70)
        && keys.iter().any(|k| matches!(k.virtual_key, 0x11 | 0xa2 | 0xa3))
}

#[test]
fn frame_marker_needs_control_and_f1() {
    let key = |virtual_key| KeyState { virtual_key, ..Default::default() };
    for modifier in [0x11, 0xa2, 0xa3] {
        assert!(hitch_chord(&[key(0x70), key(modifier)]));
        assert!(!hitch_chord(&[key(0x71), key(modifier)]));
    }
    assert!(!hitch_chord(&[key(0x70)]));
}

/// The diagnostics keys: F7 (frame capture), F8 (pass recorder).
#[cfg(any(test, feature = "diagnostics"))]
const RECORD_KEYS: [u8; 2] = [0x76, 0x77];

/// The keys left once the diagnostics keys in use (`taken`, in the order
/// of [`RECORD_KEYS`]) are taken out.
#[cfg(any(test, feature = "diagnostics"))]
fn without_record_keys(mut keys: Vec<KeyState>, taken: [bool; 2]) -> Vec<KeyState> {
    keys.retain(|k| !RECORD_KEYS.iter().zip(taken).any(|(&key, taken)| taken && k.virtual_key == key));
    keys
}

/// Which diagnostics keys are in use, in the order of [`RECORD_KEYS`]:
/// F7 while frames are captured, F8 while the pass recorder is on.
#[cfg(any(test, feature = "diagnostics"))]
fn record_keys_taken() -> [bool; 2] {
    #[cfg(feature = "diagnostics")]
    let recorder = cinder_gpu::passrec::on();
    #[cfg(not(feature = "diagnostics"))]
    let recorder = false;
    [cinder_gpu::capture::on(), recorder]
}

/// Diagnostics: F7, while frames are captured (`CINDER_CAPTURE`,
/// `cinder_gpu::capture::on`), captures the next frame with its targets
/// (`cinder_gpu::capture::key`); F8, while the pass recorder is on
/// (`cinder_gpu::passrec`), starts or stops its continuous recording. The
/// title and the settings menu are not given a key taken here; a key not
/// in use stays theirs (F7 also switches the first-person view).
#[cfg(feature = "diagnostics")]
fn record_keys(keys: Vec<KeyState>) -> Vec<KeyState> {
    static HELD: [std::sync::atomic::AtomicBool; 2] = [const { std::sync::atomic::AtomicBool::new(false) }; 2];
    let mut taken = record_keys_taken();
    if mouse::user_bound(0x77) { taken[1]=false; }
    for (i, key) in RECORD_KEYS.into_iter().enumerate() {
        if !taken[i] {
            continue;
        }
        let held = keys.iter().any(|k| k.virtual_key == key);
        if HELD[i].swap(held, Ordering::Relaxed) != held && held {
            if i == 0 {
                cinder_gpu::capture::key();
            } else {
                cinder_gpu::passrec::key();
            }
        }
    }
    without_record_keys(keys, taken)
}

/// Extracts the settings-menu action bitmask, digital gamepad button bitmask
/// (excluding analog stick/trigger axes), and raw keyboard virtual keys for
/// a single poll.
fn menu_poll_state(pads: &[Option<PadState>; PADS], keys: &[KeyState]) -> (u32, u32, Vec<u8>) {
    use crate::settings as menu;
    // Virtual keys: F10, F7, the arrows, Enter, Escape, Tab, Page Up, Page Down,
    // Q and E (the tabs of the new look), Space and F (back to the default:
    // the row, the tab).
    const KEYS: [(u8, u32); 15] = [
        (0x79, menu::TOGGLE),
        (0x76, menu::FIRST_PERSON),
        (0x26, menu::UP),
        (0x28, menu::DOWN),
        (0x25, menu::LEFT),
        (0x27, menu::RIGHT),
        (0x0D, menu::CONFIRM),
        (0x1B, menu::BACK),
        (0x09, menu::NEXT_PAGE),
        (0x21, menu::PREV_PAGE),
        (0x22, menu::NEXT_PAGE),
        (0x51, menu::PREV_PAGE),
        (0x45, menu::NEXT_PAGE),
        (0x20, menu::RESET),
        (0x46, menu::RESET_ALL),
    ];
    const BUTTONS: [(u32, u32); 10] = [
        (UP, menu::UP),
        (DOWN, menu::DOWN),
        (LEFT, menu::LEFT),
        (RIGHT, menu::RIGHT),
        (A, menu::CONFIRM),
        (B, menu::BACK),
        (LEFT_SHOULDER, menu::PREV_PAGE),
        (RIGHT_SHOULDER, menu::NEXT_PAGE),
        (X, menu::RESET),
        (Y, menu::RESET_ALL),
    ];
    let mut held = KEYS
        .iter()
        .filter(|(vk, _)| keys.iter().any(|k| k.virtual_key == *vk))
        .fold(0, |all, (_, action)| all | action);
    for pad in pads.iter().flatten() {
        // Controller toggle for the F10 settings menu (Issue #32):
        // View + Menu (Back+Start / Create+Options) or LB + RB + View.
        const CHORD_VIEW_MENU: u32 = VIEW | MENU;
        const CHORD_BUMPERS_VIEW: u32 = LEFT_SHOULDER | RIGHT_SHOULDER | VIEW;
        if (pad.buttons & CHORD_VIEW_MENU) == CHORD_VIEW_MENU
            || (pad.buttons & CHORD_BUMPERS_VIEW) == CHORD_BUMPERS_VIEW
        {
            held |= menu::TOGGLE;
        }
        held |= BUTTONS.iter().filter(|(bit, _)| pad.buttons & bit != 0).fold(0, |all, (_, action)| all | action);
        // The left stick as a d-pad.
        for (on, action) in [(pad.left_y > 0.5, menu::UP), (pad.left_y < -0.5, menu::DOWN), (pad.left_x < -0.5, menu::LEFT), (pad.left_x > 0.5, menu::RIGHT)] {
            if on {
                held |= action;
            }
        }
    }
    let raw_vks: Vec<u8> = keys.iter().map(|k| k.virtual_key).collect();
    let pad_buttons = pads.iter().flatten().fold(0u32, |all, p| all | p.buttons);
    (held, pad_buttons, raw_vks)
}

/// The settings menu's share of a poll (`crate::settings`): the actions
/// held on the host's pads and keyboard. While the menu takes the input
/// the title gets pads at rest and no keys.
fn menu_input(pads: &[Option<PadState>; PADS], keys: &[KeyState]) -> bool {
    use crate::settings as menu;
    let (held, pad_buttons, raw_vks) = menu_poll_state(pads, keys);
    let pad_pressed = pads.iter().flatten().any(PadState::pressed);
    if pad_pressed || !keys.is_empty() {
        menu::from_pad(pad_pressed && keys.is_empty());
    }
    menu::input_with_state(held, pad_buttons, &raw_vks)
}

#[cfg(test)]
#[test]
fn menu_poll_state_boundary_between_analog_drift_and_digital_close_button() {
    use crate::settings as menu;
    use std::time::{Duration, Instant};

    let t0 = Instant::now();
    let t1 = t0 + Duration::from_millis(20);

    // Analog drift above the old 0.25 PadState::pressed() threshold (and up to
    // the 0.5 stick-to-direction boundary) must not hold title input after the
    // digital close button releases, while the held digital close button itself
    // remains swallowed until release (#1254).
    let drifting_close = PadState {
        buttons: B,
        left_x: 0.35,
        right_y: -0.35,
        left_trigger: 0.35,
        ..Default::default()
    };
    assert!(drifting_close.pressed());
    let pads_closing = [Some(drifting_close), None, None, None];
    let (held_close, btns_close, vks_close) = menu_poll_state(&pads_closing, &[]);
    assert_eq!(held_close, menu::BACK);
    assert_eq!(btns_close, B);
    let sw = menu::Swallow::start(held_close, btns_close, &vks_close, t0);
    // Digital close button still held: stays swallowed.
    assert!(sw.active(held_close, btns_close, &vks_close, t1));

    // Release B while keeping analog drift above 0.25: PadState::pressed() is
    // still true, but menu_poll_state emits no action or digital button, so
    // swallow ends immediately.
    let drifting_idle = PadState {
        buttons: 0,
        ..drifting_close
    };
    assert!(drifting_idle.pressed());
    let (held_drift, btns_drift, vks_drift) = menu_poll_state(&[Some(drifting_idle), None, None, None], &[]);
    assert_eq!((held_drift, btns_drift), (0, 0));
    assert!(!sw.active(held_drift, btns_drift, &vks_drift, t1));

    // Exact 0.5 boundary still emits no direction; above 0.5 maps to RIGHT
    // without setting pad_buttons, and does not keep a B-close swallow active.
    let at_half = PadState { left_x: 0.5, ..Default::default() };
    assert!(at_half.pressed());
    assert_eq!(menu_poll_state(&[Some(at_half), None, None, None], &[]).0, 0);

    let past_half = PadState { left_x: 0.55, ..Default::default() };
    let (held_past, btns_past, vks_past) = menu_poll_state(&[Some(past_half), None, None, None], &[]);
    assert_eq!((held_past, btns_past), (menu::RIGHT, 0));
    assert!(!sw.active(held_past, btns_past, &vks_past, t1));

    // The same stick direction on both sides of closing F10 must not extend
    // the block once the digital closer releases (#3646).
    let held_left = PadState { left_x: -0.55, ..Default::default() };
    let pads_left = [Some(held_left), None, None, None];
    let (left, buttons, keys) = menu_poll_state(&pads_left, &[]);
    assert_eq!((left, buttons), (menu::LEFT, 0));
    let closing = PadState { buttons: B, ..held_left };
    let (h, b, v) = menu_poll_state(&[Some(closing), None, None, None], &[]);
    let sw_deflected = menu::Swallow::start(h, b, &v, t0);
    assert!(sw_deflected.active(h, b, &v, t1));
    assert!(!sw_deflected.active(left, buttons, &keys, t1));

    // A real D-pad or keyboard Left still blocks until it releases, even
    // when the stick keeps producing that same menu action.
    let dpad = menu::Swallow::start(menu::LEFT, LEFT, &[], t0);
    assert!(dpad.active(left, LEFT, &[], t1));
    assert!(!dpad.active(left, 0, &[], t1));
    let arrow = menu::Swallow::start(menu::LEFT, 0, &[0x25], t0);
    assert!(arrow.active(left, 0, &[0x25], t1));
    assert!(!arrow.active(left, 0, &[], t1));

    // Controller close chord (View+Menu) with analog drift stays swallowed
    // across a slow (~1 s) hold while either chord button is held, then
    // releases despite ongoing drift (or at SWALLOW_MAX if held past the cap).
    let chord_close = PadState { buttons: VIEW | MENU, left_x: 0.35, ..Default::default() };
    let (ch, cb, cv) = menu_poll_state(&[Some(chord_close), None, None, None], &[]);
    assert_eq!((ch, cb), (menu::TOGGLE, VIEW | MENU));
    let sw_chord = menu::Swallow::start(ch, cb, &cv, t0);
    let at_1s = t0 + Duration::from_secs(1);
    assert!(sw_chord.active(ch, cb, &cv, at_1s));
    let view_only = PadState { buttons: VIEW, left_x: 0.35, ..Default::default() };
    let (vh, vb, vv) = menu_poll_state(&[Some(view_only), None, None, None], &[]);
    assert!(sw_chord.active(vh, vb, &vv, at_1s));
    let menu_only = PadState { buttons: MENU, left_x: 0.35, ..Default::default() };
    let (mh, mb, mv) = menu_poll_state(&[Some(menu_only), None, None, None], &[]);
    assert!(sw_chord.active(mh, mb, &mv, at_1s));
    assert!(!sw_chord.active(held_drift, btns_drift, &vks_drift, at_1s + Duration::from_millis(50)));
    assert!(!sw_chord.active(ch, cb, &cv, t0 + menu::SWALLOW_MAX));
}

#[cfg(test)]
#[test]
fn f7_switches_first_person_unless_frame_capture_is_on() {
    use crate::settings as menu;
    let key = |virtual_key| KeyState { virtual_key, ..Default::default() };
    let first_person = |keys: Vec<KeyState>| menu_poll_state(&[None; PADS], &keys).0 & menu::FIRST_PERSON;
    // No capture folder, recorder off: F7 and F8 are left alone, and F7
    // reaches the first-person switch.
    let kept = without_record_keys(vec![key(0x76), key(0x77), key(b'W')], [false, false]);
    assert_eq!(kept.iter().map(|k| k.virtual_key).collect::<Vec<_>>(), [0x76, 0x77, b'W']);
    assert_eq!(first_person(kept), menu::FIRST_PERSON);
    // Capturing: F7 is the capture key's alone.
    let kept = without_record_keys(vec![key(0x76), key(0x77), key(b'W')], [true, false]);
    assert_eq!(kept.iter().map(|k| k.virtual_key).collect::<Vec<_>>(), [0x77, b'W']);
    assert_eq!(first_person(kept), 0);
    // Recorder on: only F8 is taken.
    let kept = without_record_keys(vec![key(0x76), key(0x77)], [false, true]);
    assert_eq!(kept.iter().map(|k| k.virtual_key).collect::<Vec<_>>(), [0x76]);
    // What record_keys takes: F7 only with a capture folder, so with
    // CINDER_CAPTURE unset (as in CI) F7 reaches the first-person switch.
    let capturing = std::env::var_os("CINDER_CAPTURE").is_some();
    assert_eq!(record_keys_taken()[0], capturing);
    if !capturing {
        assert_eq!(first_person(without_record_keys(vec![key(0x76)], record_keys_taken())), menu::FIRST_PERSON);
    }
}

#[repr(C)]
struct Table<const N: usize>([*const (); N]);
// SAFETY: function addresses only.
unsafe impl<const N: usize> Sync for Table<N> {}

/// The input object; one per hub.
#[repr(C)]
pub struct Object {
    vtable: &'static Table<22>,
    hub: *const Hub,
}

#[repr(C)]
pub struct Device {
    vtable: &'static Table<21>,
    hub: *const Hub,
    index: usize,
    info: DeviceInfo,
}

/// What a device says about itself. The title reads `id` (+0x20); the rest
/// follows the public layout and is zero where we have nothing to say.
#[repr(C)]
#[derive(Default)]
#[allow(dead_code)] // read by title code
struct DeviceInfo {
    size: u32,
    vendor: u16,
    product: u16,
    revision: u16,
    interface: u8,
    collection: u8,
    usage: [u16; 2],
    versions: [u16; 8],
    id: [u8; 32],
    root_id: [u8; 32],
    family: i32,
    capabilities: u32,
    supported_input: u32,
    rumble_motors: u32,
    /// Counts and optional detail pointers.
    rest: [u64; 26],
}

const _: () = assert!(std::mem::offset_of!(DeviceInfo, id) == 0x20);

fn kind(index: usize) -> u32 {
    if index == KEYBOARD {
        KEYBOARD_KIND
    } else {
        GAMEPAD_KIND
    }
}

impl Device {
    fn new(index: usize) -> Device {
        let mut id = [0; 32];
        id[..6].copy_from_slice(b"cinder");
        id[31] = index as u8 + 1;
        let info = DeviceInfo {
            size: size_of::<DeviceInfo>() as u32,
            id,
            root_id: id,
            supported_input: kind(index),
            // Low and high frequency, plus trigger motors when DualSense
            // adaptive triggers are not explicitly disabled (allows late-connected
            // PlayStation pads to receive trigger rumble fallback too).
            rumble_motors: if index < PADS {
                if playstation::hooks_enabled() { 0xF } else { 0x3 }
            } else {
                0
            },
            ..Default::default()
        };
        Device {
            vtable: &DEVICE,
            hub: std::ptr::null(),
            index,
            info,
        }
    }

    fn hub(&self) -> &'static Hub {
        // SAFETY: set by `Hub::new`; hubs are never freed.
        unsafe { &*self.hub }
    }
}

#[derive(PartialEq)]
enum Value {
    Pad(PadState),
    Keys(Vec<KeyState>),
}

#[repr(C)]
pub struct Reading {
    vtable: &'static Table<25>,
    refs: AtomicU32,
    device: *const Device,
    sequence: u64,
    timestamp: u64,
    value: Value,
}

impl Reading {
    fn kind(&self) -> u32 {
        match self.value {
            Value::Pad(_) => GAMEPAD_KIND,
            Value::Keys(_) => KEYBOARD_KIND,
        }
    }
}

/// A counted reference to a reading.
struct Ref(NonNull<Reading>);

impl Ref {
    fn new(reading: Reading) -> Ref {
        Ref(NonNull::from(Box::leak(Box::new(reading))))
    }

    /// Another reference, for the title.
    fn share(&self) -> *const Reading {
        reading_add_ref(self.0.as_ptr());
        self.0.as_ptr()
    }
}

impl Deref for Ref {
    type Target = Reading;
    fn deref(&self) -> &Reading {
        // SAFETY: we hold a reference, so it is alive.
        unsafe { self.0.as_ref() }
    }
}

impl Drop for Ref {
    fn drop(&mut self) {
        reading_release(self.0.as_ptr());
    }
}

type DeviceCallback = extern "system" fn(u64, *mut c_void, *const Device, u64, u32, u32);

#[derive(Clone, Copy)]
struct Registration {
    token: u64,
    /// One device's address, or 0 for any.
    device: usize,
    kind: u32,
    status: u32,
    context: usize,
    callback: DeviceCallback,
}

impl Registration {
    fn matches(&self, devices: &[Device; DEVICES], index: usize) -> bool {
        kind(index) & self.kind != 0
            && (self.device == 0 || self.device == &devices[index] as *const Device as usize)
    }

    fn event(&self, device: usize, timestamp: u64, current: u32, previous: u32) -> Event {
        Event {
            registration: *self,
            device,
            timestamp,
            current,
            previous,
        }
    }
}

struct Event {
    registration: Registration,
    device: usize,
    timestamp: u64,
    current: u32,
    previous: u32,
}

#[derive(Default)]
struct Slot {
    connected: bool,
    sequence: u64,
    history: VecDeque<Ref>,
}

#[derive(Default)]
struct DropPause {
    connected: bool,
    lost: Option<u64>,
}

impl DropPause {
    // A brief absence can be a USB handoff. Emit one Menu press on
    // the existing keyboard stand-in only after losing the last pad.
    fn pulse(&mut self, now: u64, connected: bool, gameplay: impl FnOnce() -> bool) -> bool {
        let was = std::mem::replace(&mut self.connected, connected);
        if connected {
            self.lost = None;
            return false;
        }
        if was { self.lost = Some(now); }
        let Some(at) = self.lost else { return false; };
        let age = now.saturating_sub(at);
        if age > 300_000 || !gameplay() {
            self.lost = None;
            return false;
        }
        (150_000..230_000).contains(&age)
    }
}

#[test]
fn drop_pause_ignores_startup_reconnect_and_menu() {
    let mut guard = DropPause::default();
    assert!(!guard.pulse(0, false, || true));
    for time in [1_000_000, 2_000_000] {
        assert!(!guard.pulse(time, true, || true));
        assert!(!guard.pulse(time + 1, false, || true));
    }
    assert!(guard.pulse(2_160_000, false, || true));
    assert!(!guard.pulse(2_250_000, false, || true));
    assert!(!guard.pulse(3_000_000, true, || true));
    assert!(!guard.pulse(3_000_001, false, || false));
    assert!(!guard.pulse(3_160_000, false, || true));
}

struct State {
    drop_pause: DropPause,
    neutral: Option<usize>,
    mapped: bool,
    capture_epoch: u64,
    pedals: mouse::KeyPedals,
    taps: [taps::Taps; FALLBACK + 1],
    pad_taps: [taps::PadTaps; PADS],
    slots: [Slot; DEVICES],
    callbacks: Vec<Registration>,
    /// Asynchronous enumerations, delivered by the next poll.
    pending: Vec<Event>,
    /// Device callbacks running now: token and thread.
    running: Vec<(u64, ThreadId)>,
}

#[derive(Default)]
struct MotorMailbox {
    route: Option<(usize, routing::Id)>,
    wanted: Option<[Motors; 2]>,
}

impl MotorMailbox {
    fn bind(&mut self, route: Option<(usize, routing::Id)>) {
        self.route = route;
        self.wanted = None;
    }
}

#[test]
fn reconnect_discards_pending_motors_even_with_the_same_serial() {
    let mut mail = MotorMailbox::default();
    let serial = Some([1; 6]);
    mail.bind(Some((0, routing::Id::Hid(13, serial))));
    mail.wanted = Some(Default::default());
    mail.bind(Some((0, routing::Id::Hid(14, serial))));
    assert!(mail.wanted.is_none());
    assert_eq!(mail.route, Some((0, routing::Id::Hid(14, serial))));
}

pub struct Hub {
    object: Object,
    devices: [Device; DEVICES],
    /// Apart from the state: XInput can be slow, and the title reads
    /// readings every frame.
    source: Mutex<Box<dyn Source>>,
    /// Serializes output with the final stop on a routing change.
    rumbler: Mutex<Rumbler>,
    router: Mutex<routing::Router>,
    /// Main and trigger levels form one generation-tagged request. Never
    /// hold a mailbox while calling a backend or sending device I/O.
    rumble: [Mutex<MotorMailbox>; PADS],
    rumble_feedback: Mutex<Feedback>,
    state: Mutex<State>,
    /// A device callback returned.
    returned: Condvar,
}

fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// SAFETY: the back pointers are set before the hub is shared and never
// change; what changes sits behind the mutex or is atomic.
unsafe impl Send for Hub {}
// SAFETY: as above.
unsafe impl Sync for Hub {}

static START: LazyLock<Instant> = LazyLock::new(Instant::now);

/// Microseconds, the clock of every timestamp we hand out.
fn now() -> u64 {
    START.elapsed().as_micros() as u64
}

impl Hub {
    fn new(source: Box<dyn Source>) -> &'static Hub {
        let hub = Box::into_raw(Box::new(Hub {
            object: Object {
                vtable: &INPUT,
                hub: std::ptr::null(),
            },
            devices: std::array::from_fn(Device::new),
            rumbler: Mutex::new(source.rumbler()),
            router: Mutex::default(),
            rumble: std::array::from_fn(|_| Mutex::new(MotorMailbox::default())),
            rumble_feedback: Mutex::new(Feedback::current()),
            source: Mutex::new(source),
            state: Mutex::new(State {
                mapped: true,
                capture_epoch: mouse::capture_epoch(),
                pedals: Default::default(),
                drop_pause: Default::default(),
                neutral: None,
                taps: Default::default(),
                pad_taps: Default::default(),
                slots: Default::default(),
                callbacks: Vec::new(),
                pending: Vec::new(),
                running: Vec::new(),
            }),
            returned: Condvar::new(),
        }));
        // SAFETY: just allocated and never freed; nothing else sees it yet.
        unsafe {
            (*hub).object.hub = hub;
            for device in &mut (*hub).devices {
                device.hub = hub;
            }
            &*hub
        }
    }

    /// A hub over the host's input, polled from now on.
    fn start(source: Box<dyn Source>) -> &'static Hub {
        let hub = Hub::new(source);
        cinder_gpu::on_every_report(stats::report);
        cinder_gpu::queue::on_present(stats::presented);
        hub.poll();
        std::thread::spawn(move || {
            cinder_tracy::thread_name("gameinput: poll");
            super::placement::title_thread();
            #[cfg(windows)]
            raise_poll_priority();
            loop {
                std::thread::sleep(POLL);
                hub.poll();
            }
        });
        std::thread::spawn(move || {
            cinder_tracy::thread_name("gameinput: rumble");
            loop {
                std::thread::sleep(POLL);
                hub.rumble();
            }
        });
        hub
    }

    /// Sets on the host the motor levels the title asked for since the last
    /// time, the newest per pad.
    fn rumble(&self) {
        let now = Feedback::current();
        let mut last = lock(&self.rumble_feedback);
        let feedback_changed = *last != now;
        *last = now;
        drop(last);
        for mailbox in &self.rumble {
            let mut output = lock(&self.rumbler);
            let (route, motors) = {
                let mut mail = lock(mailbox);
                (mail.route, mail.wanted.take())
            };
            let Some((target, id)) = route else { continue };
            if motors.is_some() || feedback_changed {
                output(target, id, motors.unwrap_or_default());
            }
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// Reads the host once; device callbacks run on the calling thread.
    fn poll(&self) {
        stats::poll_begins();
        let (pads, keys, changed, neutral, connected, trainer) = {
            let asked = Instant::now();
            let mut source = lock(&self.source);
            let wait = asked.elapsed();
            let mut router = lock(&self.router);
            let raw: [_; PADS] = std::array::from_fn(|slot| source.pad(slot));
            let ids=std::array::from_fn(|slot|raw[slot].map(|_|source.identity(slot)));
            let auto = routing::automatic();
            let sample=router.sample(raw, ids, now(), routing::configured(), auto);
            playstation::set_primary(sample.primary);
            mouse::physical_stick(sample.pads.iter().take(if auto { 1 } else { PADS })
                .flatten().any(|p| p.right_x.hypot(p.right_y) > 0.20));
            for slot in 0..PADS {
                if sample.changed[slot] {
                    // Always order the last old write before its stop. The title
                    // only locks the mailbox and never waits for host I/O.
                    let mut output = lock(&self.rumbler);
                    lock(&self.rumble[slot]).bind(router.motor_target(slot));
                    if let Some(old)=sample.old[slot] {
                        // A HID index can already refer to a different pad.
                        // Release the actual previous connection, not its replacement.
                        if let Some(routing::Id::Hid(id,_))=sample.old_ids[old] {
                            hid_rumble(id, Default::default());
                        } else if let Some(id) = sample.old_ids[old]
                            && (ids[old] == Some(id) || ids[old].is_none()) {
                            output(old, id, Default::default());
                        }
                        if raw[old].is_none() {ACTIVITY.gone(old);}
                    }
                }
            }
            drop(router);
            let mut pads=sample.pads;
            // `CINDER_TRAINER=1`: publish host pad buttons to Z-ROX's shared page and hold menu buttons while open.
            let all_buttons = pads.iter().flatten().fold(0u32, |b, p| b | p.buttons);
            let held_by_trainer = menu_share::exchange(all_buttons);
            if held_by_trainer != 0 {
                for pad in pads.iter_mut().flatten() {
                    pad.buttons &= !held_by_trainer;
                }
            }
            let typed = Instant::now();
            let keys = source.keys();
            stats::poll_host(wait, typed.elapsed());
            (pads, keys, sample.changed, sample.neutral, raw.iter().any(Option::is_some), held_by_trainer != 0)
        };
        #[cfg(feature = "diagnostics")]
        let keys = record_keys(keys);
        let keys = perf_key(keys);
        // Neutralise mapped mouse buttons as well as host keys/pads while
        // the settings overlay or pipeline prewarm owns input.
        let mut menu_pads = pads;
        if routing::automatic() { menu_pads[1..].fill(None); }
        let blocked = menu_input(&menu_pads, &keys) || cinder_gpu::pipeline::holding_input();
        let events = {
            let mut state=self.state();
            for (slot, reset) in changed.into_iter().enumerate() {
                if reset || trainer {
                    state.pad_taps[slot] = Default::default();
                }
                if reset {
                    state.slots[slot].history.clear();
                    state.taps[slot]=Default::default();
                    state.pedals=Default::default();
                }
            }
            state.neutral=neutral;
            state.poll(&self.devices, pads, keys, blocked, connected)
        };
        stats::polled();
        self.deliver(events);
    }

    /// Runs callbacks, never under our lock: they call back into us. One
    /// unregistered since the event was taken does not run, and
    /// `UnregisterCallback` waits for one that runs.
    fn deliver(&self, events: Vec<Event>) {
        let me = std::thread::current().id();
        for e in events {
            let r = e.registration;
            {
                let mut state = self.state();
                if !state.callbacks.iter().any(|c| c.token == r.token) {
                    continue;
                }
                state.running.push((r.token, me));
            }
            (r.callback)(
                r.token,
                r.context as *mut c_void,
                &self.devices[e.device],
                e.timestamp,
                e.current,
                e.previous,
            );
            let mut state = self.state();
            if let Some(i) = state.running.iter().position(|&x| x == (r.token, me)) {
                state.running.swap_remove(i);
            }
            self.returned.notify_all();
        }
    }

    fn index(&self, device: *const Device) -> Option<usize> {
        self.devices.iter().position(|d| std::ptr::eq(d, device))
    }
}

impl State {
    fn poll(
        &mut self,
        devices: &[Device; DEVICES],
        mut pads: [Option<PadState>; PADS],
        mut keys: Vec<KeyState>,
        blocked: bool,
        physically_connected: bool,
    ) -> Vec<Event> {
        let now = now();
        let mut events = std::mem::take(&mut self.pending);
        if blocked {
            pads = pads.map(|p| p.map(|_| PadState::default()));
            keys.clear();
        }
        if !keys.is_empty() {
            note_input(LastInput::KeyboardMouse);
        }
        // A key newly down on the map yields the cursor back to the keyboard
        // until the mouse moves again (vodka-rdna #323).
        let held_before = match self.slots[KEYBOARD].history.back().map(|r| &r.value) {
            Some(Value::Keys(was)) => was.as_slice(),
            _ => &[],
        };
        let pressed: Vec<u8> = keys
            .iter()
            .map(|k| k.virtual_key)
            .filter(|&vk| !held_before.iter().any(|k| k.virtual_key == vk))
            .collect();
        if !pressed.is_empty() {
            crate::mapmouse::on_key_press(&pressed);
        }
        let any_pad = pads.iter().any(Option::is_some);
        let mapped = !blocked && (maps_keys() || (self.neutral.is_some()
            && mouse::controls_mode() != mouse::ControlsMode::Pad));
        if std::mem::replace(&mut self.mapped, mapped) != mapped {
            // Relative mouse packets received during the other device's turn
            // must not all become one turn of the camera on hand-off.
            mouse::discard_motion();
        }
        // A release and recapture can happen entirely between two polls.
        // Never replay a queued click or a pedal from the previous window.
        let epoch = mouse::capture_epoch();
        if self.capture_epoch != epoch {
            self.capture_epoch = epoch;
            self.taps = Default::default();
            self.pad_taps = Default::default();
            self.pedals = Default::default();
        }
        let capture = mapped && mouse::mouse_captured() && host::focused();
        let held_count = keys.len();
        let key_until = mouse::take_edges(&mut keys, capture, now);
        let (typed, held, mouse_until) = if mapped { fallback(&keys) } else { Default::default() };
        // Leaving a wheel, map, or pause context must also discard wheel
        // presses already handed to the short-press latch.
        if mouse::take_wheel_reset() {
            for taps in &mut self.taps { taps.clear_wheel(); }
        }
        // Synthetic short taps are for pad mapping only, never raw keyboard history.
        keys.truncate(held_count);
        let deadline = key_until.into_iter().chain(mouse_until).min();
        // An unmapped poll (F10, pad takeover) also releases both pedals.
        let (gas, brake) = self.pedals.sample(held, now);
        let pause = routing::configured()==routing::Mode::Pause
            && self.drop_pause.pulse(now, physically_connected, || {
                !blocked && keys.is_empty()
                    && matches!(last_input(), Some(LastInput::Pad | LastInput::PlayStationPad))
                    && host::focused() && crate::mousehook::verified_gameplay()
            });
        let no_primary = routing::automatic() && pads[0].is_none();
        let grace_keyboard = self.neutral.is_some()
            && (routing::automatic() || pads.iter().flatten().count() == 1);
        let fallback = (!any_pad || no_primary || grace_keyboard).then(|| PadState {
            buttons: if pause { MENU } else { 0 },
            ..Default::default()
        });
        for (slot, pad) in pads.into_iter().chain([fallback]).enumerate() {
            // The keyboard also presses every connected pad: hosts list
            // pads that press nothing (a keyboard's analog-joystick
            // interface, a virtual copy of a pad), and with one listed the
            // stand-in is gone, so a title waiting on "its" pad (at its
            // start screen) never heard the keyboard.
            // Routing changes reset the old identity before this poll. Keep
            // real presses separate from keyboard mapping and the pause pulse.
            let pad = if slot < PADS && taps::pads_kept() {
                if let Some(physical) = pad {
                    let active = !blocked && self.neutral != Some(slot);
                    Some(self.pad_taps[slot].poll(physical, Some(slot), active, now))
                } else {
                    self.pad_taps[slot] = Default::default();
                    None
                }
            } else {
                pad
            };
            let taps = &mut self.taps[slot];
            let active = capture && pad.is_some() && self.neutral!=Some(slot);
            let keys = match deadline {
                Some(until) => taps.poll_until(typed, active, now, until),
                None => taps.poll(typed, active, now),
            };
            let pad = if self.neutral==Some(slot) {pad} else {pad.map(|p| with_keys(p, &keys, gas, brake))};
            self.update(devices, slot, pad.map(Value::Pad), now, &mut events);
        }
        self.update(devices, KEYBOARD, Some(Value::Keys(keys)), now, &mut events);
        events
    }

    /// Records a device's state: a reading when it changed, callbacks when
    /// the device came or went.
    fn update(
        &mut self,
        devices: &[Device; DEVICES],
        index: usize,
        value: Option<Value>,
        now: u64,
        events: &mut Vec<Event>,
    ) {
        let slot = &mut self.slots[index];
        let was = slot.connected;
        slot.connected = value.is_some();
        if let Some(value) = value
            && (!was || slot.history.back().is_none_or(|r| r.value != value))
        {
            slot.sequence += 1;
            if let Value::Pad(pad) = &value {
                stats::changed(index, slot.sequence, now, pad);
            }
            if slot.history.len() == HISTORY {
                slot.history.pop_front();
            }
            slot.history.push_back(Ref::new(Reading {
                vtable: &READING,
                refs: AtomicU32::new(1),
                device: &devices[index],
                sequence: slot.sequence,
                timestamp: now,
                value,
            }));
        }
        if was != slot.connected {
            tracing::debug!(device = index, connected = !was, "input device: connection changed");
            let (current, previous) = if was {
                (0, STATUS_CONNECTED)
            } else {
                (STATUS_CONNECTED, 0)
            };
            events.extend(
                self.callbacks
                    .iter()
                    .filter(|r| r.matches(devices, index) && r.status & STATUS_CONNECTED != 0)
                    .map(|r| r.event(index, now, current, previous)),
            );
        }
    }
}

// launch.ps1 selects Xbox with HID off and no SDL folder. Do not let
// an adjacent SDL3.dll silently override this explicit XInput choice.
fn xinput_only(controls: mouse::ControlsMode, hid: playstation::Mode, sdl_path: bool) -> bool {
    controls == mouse::ControlsMode::Pad && hid == playstation::Mode::Off && !sdl_path
}

#[test]
fn explicit_sdl_and_xbox_both_disable_hid_but_only_xbox_bypasses_sdl() {
    use mouse::ControlsMode::{Auto, Pad};
    use playstation::Mode;

    assert!(xinput_only(Pad, Mode::Off, false));
    assert!(!xinput_only(Pad, Mode::Off, true));
    assert!(!xinput_only(Auto, Mode::Auto, true));
    assert!(!xinput_only(Auto, Mode::Auto, false));
    assert!(!xinput_only(Pad, Mode::Both, false));
}

/// The host's input: pads from SDL when it starts, else from XInput; the
/// keyboard either way.
fn host() -> Box<dyn Source> {
    if xinput_only(
        mouse::controls_mode(),
        playstation::mode(),
        cinder_core::config::env_path("CINDER_SDL_PATH").is_some(),
    ) {
        return Box::new(host::Host::default());
    }
    match sdl::start() {
        Ok(sdl) => sdl,
        Err(why) => {
            tracing::warn!("host pads: falling back to XInput: {why}");
            Box::new(host::Host::default())
        }
    }
}

static HUB: LazyLock<&'static Hub> = LazyLock::new(|| Hub::start(script::wrap(host())));

type This = *const Object;
type Out = *mut *const c_void;

/// The DLL's only export (ordinal 1): the input object, static and shared.
pub extern "system" fn GameInputCreate(out: *mut This) -> HRESULT {
    tracing::debug!("GameInputCreate: called");
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: checked non-null; the title passes room for a pointer.
    unsafe { out.write(&HUB.object) };
    S_OK
}

fn hub(this: This) -> &'static Hub {
    // SAFETY: `this` is a hub's object; hubs are never freed.
    unsafe { &*(*this).hub }
}

/// Clears a COM out pointer and returns `hr`.
fn fail(out: Out, hr: HRESULT) -> HRESULT {
    if !out.is_null() {
        // SAFETY: checked non-null; the title passes room for a pointer.
        unsafe { out.write(std::ptr::null()) };
    }
    hr
}

/// Gives the title a reference to `reading`, or fails as with none.
fn hand(out: Out, reading: Option<&Ref>) -> HRESULT {
    match reading {
        _ if out.is_null() => E_INVALIDARG,
        Some(reading) => {
            // SAFETY: checked non-null; the title passes room for a pointer.
            unsafe { out.write(reading.share().cast()) };
            S_OK
        }
        None => fail(out, READING_NOT_FOUND),
    }
}

extern "system" fn no_interface(_: *const c_void, _iid: *const c_void, out: Out) -> HRESULT {
    tracing::warn!("input: QueryInterface not implemented");
    fail(out, E_NOINTERFACE)
}
/// The input object and devices live as long as the process.
extern "system" fn add_ref(_: *const c_void) -> u32 {
    1
}

extern "system" fn timestamp(_: This) -> u64 {
    stats::timestamp();
    now()
}

extern "system" fn current_reading(
    this: This,
    kind: u32,
    device: *const Device,
    out: Out,
) -> HRESULT {
    let hub = hub(this);
    stats::call(stats::Call::Current, hub.index(device));
    let mut state = hub.state();
    let newest = |i: usize| {
        state.slots[i]
            .history
            .back()
            .filter(|r| r.kind() & kind != 0)
    };
    let found = if device.is_null() {
        (0..DEVICES)
            // A secondary's timestamp must not defeat the primary idle
            // threshold. Explicit per-device reads remain available.
            .filter(|&i| state.slots[i].connected && (i == 0 || i >= PADS || !routing::automatic()))
            .filter_map(newest)
            .max_by_key(|r| r.timestamp)
    } else {
        match hub.index(device) {
            None => return fail(out, E_INVALIDARG),
            Some(i) if !state.slots[i].connected => return fail(out, DEVICE_DISCONNECTED),
            Some(i) => newest(i),
        }
    };
    tracing::trace!(
        kind = format_args!("{kind:#x}"),
        device = ?hub.index(device),
        sequence = found.map(|r| r.sequence),
        "input: current reading"
    );
    counted(&state, hub.index(device), found, true);
    let seen = found.and_then(|r| match r.value {
        Value::Pad(p) => Some((hub.index(r.device)?, p)),
        _ => None,
    });
    let result = hand(out, found);
    if result == S_OK && let Some((slot, pad)) = seen {
        state.taps[slot].read(pad);
        if slot < PADS && taps::pads_kept() {
            state.pad_taps[slot].read(pad);
        }
    }
    result
}

/// Counts what a reading call on `device` answers (`stats`).
fn counted(state: &State, device: Option<usize>, found: Option<&Ref>, current: bool) {
    match found {
        Some(r) if matches!(r.value, Value::Pad(_)) => {
            // SAFETY: our readings name one of the hub's devices.
            let index = unsafe { (*r.device).index };
            let newest = state.slots[index].sequence;
            stats::pad_reading(index, r.sequence, r.timestamp, newest, current);
        }
        Some(_) => {}
        None => stats::failed(device, false),
    }
}

/// The reading after (`forward`) or before `reference` on its device.
fn relative(
    this: This,
    reference: *const Reading,
    kind: u32,
    device: *const Device,
    out: Out,
    forward: bool,
) -> HRESULT {
    if reference.is_null() {
        return fail(out, E_INVALIDARG);
    }
    let hub = hub(this);
    // SAFETY: a reading we handed out and the title still holds.
    let reference = unsafe { &*reference };
    let call = if forward {
        stats::Call::Next
    } else {
        stats::Call::Previous
    };
    stats::call(call, hub.index(reference.device));
    // shortcut: with no device given only the reference's device is walked,
    // not every device's readings in time order; the title walks
    // only keyboard readings (one device) and the current pad's previous one.
    let Some(index) = hub.index(reference.device) else {
        return fail(out, E_INVALIDARG);
    };
    if !device.is_null() && !std::ptr::eq(device, reference.device) {
        return fail(out, E_INVALIDARG);
    }
    let state = hub.state();
    let history = &state.slots[index].history;
    if history
        .front()
        .is_none_or(|oldest| reference.sequence < oldest.sequence)
    {
        stats::failed(Some(index), true);
        return fail(out, REFERENCE_TOO_OLD);
    }
    let wanted = |r: &&Ref| r.kind() & kind != 0;
    let found = if forward {
        history
            .iter()
            .filter(|r| r.sequence > reference.sequence)
            .find(wanted)
    } else {
        history
            .iter()
            .rev()
            .filter(|r| r.sequence < reference.sequence)
            .find(wanted)
    };
    counted(&state, Some(index), found, false);
    hand(out, found)
}
extern "system" fn next_reading(
    this: This,
    reference: *const Reading,
    kind: u32,
    device: *const Device,
    out: Out,
) -> HRESULT {
    relative(this, reference, kind, device, out, true)
}
extern "system" fn previous_reading(
    this: This,
    reference: *const Reading,
    kind: u32,
    device: *const Device,
    out: Out,
) -> HRESULT {
    relative(this, reference, kind, device, out, false)
}
/// The device's reading at `time`, among those still kept.
extern "system" fn temporal_reading(
    this: This,
    time: u64,
    device: *const Device,
    out: Out,
) -> HRESULT {
    let hub = hub(this);
    stats::call(stats::Call::Temporal, hub.index(device));
    let Some(index) = hub.index(device) else {
        return fail(out, E_INVALIDARG);
    };
    let state = hub.state();
    let history = &state.slots[index].history;
    let found = history.iter().rev().find(|r| r.timestamp <= time);
    counted(&state, Some(index), found, false);
    hand(out, found)
}

static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);

fn token(out: *mut u64) -> HRESULT {
    if !out.is_null() {
        // SAFETY: checked non-null.
        unsafe { out.write(NEXT_TOKEN.fetch_add(1, Ordering::Relaxed)) };
    }
    S_OK
}

// shortcut: reading callbacks never run; the title registers none
// (it polls).
extern "system" fn register_reading(
    _: This,
    _device: *const c_void,
    _kind: u32,
    _threshold: f32,
    _context: *mut c_void,
    _callback: *const c_void,
    out: *mut u64,
) -> HRESULT {
    tracing::warn!("input: reading callbacks are never called");
    token(out)
}

/// Device callbacks run on our poll thread when a device comes or goes.
/// Enumeration reports the devices already there: blocking on the caller's
/// thread before we return (the title registers holding a lock its callback
/// takes again), asynchronous on the next poll.
extern "system" fn register_device(
    this: This,
    device: *const Device,
    kind: u32,
    status: u32,
    enumeration: u32,
    context: *mut c_void,
    callback: Option<DeviceCallback>,
    out: *mut u64,
) -> HRESULT {
    let Some(callback) = callback else {
        return E_INVALIDARG;
    };
    let hub = hub(this);
    let registration = Registration {
        token: NEXT_TOKEN.fetch_add(1, Ordering::Relaxed),
        device: device as usize,
        kind,
        status,
        context: context as usize,
        callback,
    };
    let mut found = Vec::new();
    {
        let mut state = hub.state();
        if enumeration != 0 && status & STATUS_CONNECTED != 0 {
            let now = now();
            found = (0..DEVICES)
                .filter(|&i| state.slots[i].connected && registration.matches(&hub.devices, i))
                .map(|i| registration.event(i, now, STATUS_CONNECTED, 0))
                .collect();
        }
        tracing::debug!(
            kind = format_args!("{kind:#x}"),
            enumeration,
            devices = found.len(),
            "input: device callback registered"
        );
        state.callbacks.push(registration);
        if enumeration == ASYNC_ENUMERATION {
            state.pending.append(&mut found);
        }
    }
    if !out.is_null() {
        // SAFETY: checked non-null.
        unsafe { out.write(registration.token) };
    }
    hub.deliver(found);
    S_OK
}
/// Guide button and keyboard layout callbacks: neither ever changes here.
extern "system" fn register_other(
    _: This,
    _device: *const c_void,
    _context: *mut c_void,
    _callback: *const c_void,
    out: *mut u64,
) -> HRESULT {
    token(out)
}

fn forget(this: This, token: u64) {
    let mut state = hub(this).state();
    state.callbacks.retain(|r| r.token != token);
    state.pending.retain(|e| e.registration.token != token);
}
extern "system" fn stop_callback(this: This, token: u64) {
    forget(this, token);
}
/// Stops the callback, then waits up to `timeout` µs for a call of it that
/// is running; false on time-out, or from inside that callback (it cannot
/// wait for itself), as documented. Either way it is never called again.
extern "system" fn unregister_callback(this: This, token: u64, timeout: u64) -> bool {
    forget(this, token);
    let hub = hub(this);
    let me = std::thread::current().id();
    let deadline = Instant::now().checked_add(Duration::from_micros(timeout));
    let mut state = hub.state();
    loop {
        let running = state.running.iter().filter(|r| r.0 == token);
        if running.clone().any(|r| r.1 == me) {
            return false;
        }
        if running.count() == 0 {
            return true;
        }
        state = match deadline {
            None => hub.returned.wait(state).unwrap_or_else(PoisonError::into_inner),
            Some(deadline) => {
                let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                    return false;
                };
                let waited = hub.returned.wait_timeout(state, left);
                waited.unwrap_or_else(PoisonError::into_inner).0
            }
        };
    }
}

/// Dispatcher and aggregate device: no title of ours asks for them.
extern "system" fn create_dispatcher(_: This, out: Out) -> HRESULT {
    tracing::warn!("input: dispatcher not implemented");
    fail(out, E_NOTIMPL)
}
extern "system" fn create_aggregate(_: This, _kind: u32, out: Out) -> HRESULT {
    tracing::warn!("input: aggregate device not implemented");
    fail(out, E_NOTIMPL)
}
extern "system" fn find_by_id(this: This, id: *const [u8; 32], out: Out) -> HRESULT {
    if id.is_null() || out.is_null() {
        return fail(out, E_INVALIDARG);
    }
    // SAFETY: checked non-null; the title passes a device id.
    let id = unsafe { &*id };
    match hub(this).devices.iter().find(|d| d.info.id == *id) {
        Some(device) => {
            // SAFETY: checked non-null.
            unsafe { out.write((device as *const Device).cast()) };
            S_OK
        }
        None => fail(out, DEVICE_NOT_FOUND),
    }
}
/// Lookup by object, platform handle or platform string: our devices have
/// none of these.
extern "system" fn find_device(_: This, _value: *const c_void, out: Out) -> HRESULT {
    fail(out, DEVICE_NOT_FOUND)
}
extern "system" fn enable_oem_device(
    _: This,
    _vendor: u16,
    _product: u16,
    _interface: u8,
    _collection: u8,
) -> HRESULT {
    S_OK
}
extern "system" fn set_focus_policy(_: This, _policy: u32) {}

static INPUT: Table<22> = Table([
    no_interface as *const (),        // 0x00
    add_ref as *const (),             // 0x08 AddRef
    add_ref as *const (),             // 0x10 Release
    timestamp as *const (),           // 0x18
    current_reading as *const (),     // 0x20
    next_reading as *const (),        // 0x28
    previous_reading as *const (),    // 0x30
    temporal_reading as *const (),    // 0x38
    register_reading as *const (),    // 0x40
    register_device as *const (),     // 0x48
    register_other as *const (),      // 0x50 guide button
    register_other as *const (),      // 0x58 keyboard layout
    stop_callback as *const (),       // 0x60
    unregister_callback as *const (), // 0x68
    create_dispatcher as *const (),   // 0x70
    create_aggregate as *const (),    // 0x78
    find_by_id as *const (),          // 0x80
    find_device as *const (),         // 0x88 by object
    find_device as *const (),         // 0x90 by platform handle
    find_device as *const (),         // 0x98 by platform string
    enable_oem_device as *const (),   // 0xa0
    set_focus_policy as *const (),    // 0xa8
]);

extern "system" fn device_info(this: *const Device) -> *const DeviceInfo {
    // SAFETY: one of our devices.
    unsafe { &(*this).info }
}
extern "system" fn device_status(this: *const Device) -> u32 {
    // SAFETY: one of our devices.
    let device = unsafe { &*this };
    if device.hub().state().slots[device.index].connected {
        STATUS_CONNECTED
    } else {
        0
    }
}
fn motor_request(feedback: Feedback, levels: [f32; 4]) -> [Motors; 2] {
    let [low, high, left, right] = levels.map(|level| (level.clamp(0.0, 1.0) * f32::from(u16::MAX)) as u16);
    [feedback.motors(low, high), feedback.motors(left, right)]
}

fn motor_levels([main, triggers]: [Motors; 2]) -> [u16; 4] {
    let (low, high) = main.speeds();
    let (left, right) = triggers.speeds();
    [low, high, left, right]
}

fn hid_rumble(id: u64, [main, triggers]: [Motors; 2]) {
    if playstation::enabled() {
        let (left, right) = triggers.speeds();
        let level = |v| f32::from(v) / f32::from(u16::MAX);
        playstation::set_levels(Feedback::current(), level(left), level(right));
    }
    playstation::rumble(id, main);
}

#[cfg(test)]
#[test]
fn four_motor_request_preserves_trigger_only_and_clamps_levels() {
    let f = Feedback::current();
    let levels = motor_levels(motor_request(f, [-1.0, 0.0, 0.5, 2.0]));
    assert_eq!(levels, if f.enabled() { [0, 0, 32767, 65535] } else { [0; 4] });
    assert_eq!(motor_levels(motor_request(f, [0.0; 4])), [0; 4]);
}

extern "system" fn set_rumble(this: *const Device, params: *const [f32; 4]) {
    // SAFETY: one of our devices.
    let device = unsafe { &*this };
    if device.index >= PADS {
        return;
    }
    let [low, high, left_trigger, right_trigger] = if params.is_null() {
        [0.0; 4]
    } else {
        // SAFETY: checked non-null; four motor levels.
        unsafe { *params }
    };
    let asked = Instant::now();
    let wanted = motor_request(Feedback::current(), [low, high, left_trigger, right_trigger]);
    let hub = device.hub();
    {
        let mut mail = lock(&hub.rumble[device.index]);
        mail.wanted = mail.route.map(|_| wanted);
    }
    stats::rumble(asked.elapsed());
}

extern "system" fn unsupported<const SLOT: usize>(_: *const c_void) -> HRESULT {
    tracing::warn!(
        slot = format_args!("{SLOT:#x}"),
        "input device: method not implemented"
    );
    E_NOTIMPL
}

static DEVICE: Table<21> = Table([
    no_interface as *const (),        // 0x00
    add_ref as *const (),             // 0x08 AddRef
    add_ref as *const (),             // 0x10 Release
    device_info as *const (),         // 0x18
    device_status as *const (),       // 0x20
    unsupported::<0x28> as *const (), // battery
    unsupported::<0x30> as *const (), // force feedback
    unsupported::<0x38> as *const (), //
    unsupported::<0x40> as *const (), //
    unsupported::<0x48> as *const (), // haptics
    set_rumble as *const (),          // 0x50
    unsupported::<0x58> as *const (), // input synchronization
    unsupported::<0x60> as *const (), //
    unsupported::<0x68> as *const (), // power off
    unsupported::<0x70> as *const (), // raw device access
    unsupported::<0x78> as *const (), //
    unsupported::<0x80> as *const (), //
    unsupported::<0x88> as *const (), //
    unsupported::<0x90> as *const (), //
    unsupported::<0x98> as *const (), //
    unsupported::<0xa0> as *const (), //
]);

fn reading<'a>(this: *const Reading) -> &'a Reading {
    // SAFETY: a reading we handed out and the title still holds.
    unsafe { &*this }
}
extern "system" fn reading_add_ref(this: *const Reading) -> u32 {
    reading(this).refs.fetch_add(1, Ordering::Relaxed) + 1
}
extern "system" fn reading_release(this: *const Reading) -> u32 {
    let left = reading(this).refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        // SAFETY: the last reference is gone; `Ref::new` boxed it.
        drop(unsafe { Box::from_raw(this.cast_mut()) });
    }
    left
}
extern "system" fn input_kind(this: *const Reading) -> u32 {
    reading(this).kind()
}
extern "system" fn sequence_number(this: *const Reading, kind: u32) -> u64 {
    let reading = reading(this);
    if reading.kind() & kind != 0 {
        reading.sequence
    } else {
        0
    }
}
extern "system" fn reading_timestamp(this: *const Reading) -> u64 {
    reading(this).timestamp
}
extern "system" fn reading_device(this: *const Reading, out: *mut *const Device) {
    if !out.is_null() {
        // SAFETY: checked non-null; devices need no reference.
        unsafe { out.write(reading(this).device) };
    }
}
extern "system" fn key_count(this: *const Reading) -> u32 {
    match &reading(this).value {
        Value::Keys(keys) => keys.len() as u32,
        Value::Pad(_) => 0,
    }
}
extern "system" fn key_state(this: *const Reading, count: u32, out: *mut KeyState) -> u32 {
    let Value::Keys(keys) = &reading(this).value else {
        return 0;
    };
    if out.is_null() {
        return 0;
    }
    let n = keys.len().min(count as usize);
    // SAFETY: the title passes room for `count` keys.
    unsafe { std::ptr::copy_nonoverlapping(keys.as_ptr(), out, n) };
    n as u32
}
extern "system" fn gamepad_state(this: *const Reading, out: *mut PadState) -> bool {
    match &reading(this).value {
        Value::Pad(state) if !out.is_null() => {
            // SAFETY: checked non-null.
            unsafe { out.write(*state) };
            true
        }
        _ => false,
    }
}
/// Kinds our devices do not have: no count, no state.
extern "system" fn nothing(_: *const c_void) -> usize {
    0
}

static READING: Table<25> = Table([
    no_interface as *const (),      // 0x00
    reading_add_ref as *const (),   // 0x08
    reading_release as *const (),   // 0x10
    input_kind as *const (),        // 0x18
    sequence_number as *const (),   // 0x20
    reading_timestamp as *const (), // 0x28
    reading_device as *const (),    // 0x30
    nothing as *const (),           // 0x38 raw report
    nothing as *const (),           // 0x40 controller axes, buttons, switches
    nothing as *const (),           // 0x48
    nothing as *const (),           // 0x50
    nothing as *const (),           // 0x58
    nothing as *const (),           // 0x60
    nothing as *const (),           // 0x68
    key_count as *const (),         // 0x70
    key_state as *const (),         // 0x78
    nothing as *const (),           // 0x80 mouse
    nothing as *const (),           // 0x88 touch
    nothing as *const (),           // 0x90
    nothing as *const (),           // 0x98 motion
    nothing as *const (),           // 0xa0 arcade stick
    nothing as *const (),           // 0xa8 flight stick
    gamepad_state as *const (),     // 0xb0
    nothing as *const (),           // 0xb8 racing wheel
    nothing as *const (),           // 0xc0 UI navigation
]);

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "gameinput",
        dlls: &["gameinput.dll"],
        // Titles import it by ordinal only.
        exports: vec![HleExport {
            name: "#1",
            address: GameInputCreate as *const () as usize,
        }],
    }
}

/// Host input: XInput pads, the keyboard while our process has focus.
mod host {
    use std::time::{Duration, Instant};

    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, MAPVK_VK_TO_VSC_EX, MapVirtualKeyW,
    };
    use windows_sys::Win32::UI::Input::XboxController::{
        XINPUT_GAMEPAD, XINPUT_GAMEPAD_A, XINPUT_GAMEPAD_B, XINPUT_GAMEPAD_BACK,
        XINPUT_GAMEPAD_DPAD_DOWN, XINPUT_GAMEPAD_DPAD_LEFT, XINPUT_GAMEPAD_DPAD_RIGHT,
        XINPUT_GAMEPAD_DPAD_UP, XINPUT_GAMEPAD_LEFT_SHOULDER, XINPUT_GAMEPAD_LEFT_THUMB,
        XINPUT_GAMEPAD_RIGHT_SHOULDER, XINPUT_GAMEPAD_RIGHT_THUMB, XINPUT_GAMEPAD_START,
        XINPUT_GAMEPAD_X, XINPUT_GAMEPAD_Y, XINPUT_STATE, XINPUT_VIBRATION, XInputGetState,
        XInputSetState,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };

    use super::*;

    /// Asking XInput about an empty slot is slow (up to 67 ms),
    /// so a thread of its own does it, this often
    /// ([`empty_slots`]); the poll thread asks only about slots with a pad.
    const EMPTY_SLOT_RECHECK: Duration = Duration::from_secs(1);
    /// Per host slot: a pad was there when it was last asked about.
    static CONNECTED: [std::sync::atomic::AtomicBool; PADS] = [const { std::sync::atomic::AtomicBool::new(false) }; PADS];
    /// A trigger pressed past this counts as down in the edge lines.
    const TRIGGER_DOWN: u8 = 128;

    /// Asks XInput about every slot that had no pad when last asked.
    fn empty_slots() {
        for (slot, connected) in CONNECTED.iter().enumerate() {
            if connected.load(Ordering::Relaxed) {
                continue;
            }
            let mut state = XINPUT_STATE::default();
            let asked = Instant::now();
            // SAFETY: room for the state.
            let found = unsafe { XInputGetState(slot as u32, &mut state) } == 0;
            stats::get_state(asked.elapsed(), false);
            connected.store(found, Ordering::Relaxed);
        }
    }

    const BUTTONS: [(u16, u32); 14] = [
        (XINPUT_GAMEPAD_START, MENU),
        (XINPUT_GAMEPAD_BACK, VIEW),
        (XINPUT_GAMEPAD_A, A),
        (XINPUT_GAMEPAD_B, B),
        (XINPUT_GAMEPAD_X, X),
        (XINPUT_GAMEPAD_Y, Y),
        (XINPUT_GAMEPAD_DPAD_UP, UP),
        (XINPUT_GAMEPAD_DPAD_DOWN, DOWN),
        (XINPUT_GAMEPAD_DPAD_LEFT, LEFT),
        (XINPUT_GAMEPAD_DPAD_RIGHT, RIGHT),
        (XINPUT_GAMEPAD_LEFT_SHOULDER, LEFT_SHOULDER),
        (XINPUT_GAMEPAD_RIGHT_SHOULDER, RIGHT_SHOULDER),
        (XINPUT_GAMEPAD_LEFT_THUMB, LEFT_STICK),
        (XINPUT_GAMEPAD_RIGHT_THUMB, RIGHT_STICK),
    ];

    /// Raw values, no dead zone: titles apply their own.
    pub(super) fn convert(pad: &XINPUT_GAMEPAD) -> PadState {
        let stick = |v: i16| (f32::from(v) / 32767.0).max(-1.0);
        PadState {
            buttons: BUTTONS
                .iter()
                .filter(|(host, _)| pad.wButtons & host != 0)
                .fold(0, |all, (_, bit)| all | bit),
            left_trigger: f32::from(pad.bLeftTrigger) / 255.0,
            right_trigger: f32::from(pad.bRightTrigger) / 255.0,
            left_x: stick(pad.sThumbLX),
            left_y: stick(pad.sThumbLY),
            right_x: stick(pad.sThumbRX),
            right_y: stick(pad.sThumbRY),
        }
    }

    /// Our button bits as XInput's.
    pub(super) fn xinput_buttons(buttons: u32) -> u16 {
        BUTTONS.iter().filter(|(_, bit)| buttons & bit != 0).fold(0, |all, (host, _)| all | host)
    }

    /// Native PlayStation HID pad IDs currently assigned to each slot.
    static PS_SLOT_IDS: [AtomicU64; PADS] = [const { AtomicU64::new(u64::MAX) }; PADS];

    fn ps_slot(slot: usize, id: u64) {
        if PS_SLOT_IDS[slot].load(Ordering::Relaxed) != id {
            ACTIVITY.gone(slot);
            PS_SLOT_IDS[slot].store(id, Ordering::Relaxed);
        }
    }

    #[derive(Default)]
    pub(super) struct Host {
        packets: Packets,
        ps_cache: Vec<(u64, PadState)>,
    }

    impl Source for Host {
        fn identity(&self,slot:usize)->super::routing::Id {
            let id=PS_SLOT_IDS[slot].load(Ordering::Relaxed);
            if id==u64::MAX {super::routing::Id::Xinput(slot)}
            else {super::playstation::identity(id)}
        }
        fn pad(&mut self, slot: usize) -> Option<PadState> {
            // The slots are asked about once here, so that the first poll
            // sees the pads there are, then by a thread of their own.
            static EMPTY: std::sync::Once = std::sync::Once::new();
            EMPTY.call_once(|| {
                empty_slots();
                std::thread::spawn(|| {
                    cinder_tracy::thread_name("gameinput: empty slots");
                    loop {
                        std::thread::sleep(EMPTY_SLOT_RECHECK);
                        empty_slots();
                    }
                });
            });
            if slot == 0 {
                if super::playstation::mode() == super::playstation::Mode::Off {
                    self.ps_cache.clear();
                } else {
                    super::playstation::pads_into(&mut self.ps_cache);
                }
                let menu_candidate = if self.ps_cache.len() == 1
                    && !CONNECTED[0].load(Ordering::Relaxed)
                {
                    Some(self.ps_cache[0].0)
                } else {
                    None
                };
                super::haptics::observe_menu(menu_candidate);
            }
            if CONNECTED[slot].load(Ordering::Relaxed) {
                let mut state = XINPUT_STATE::default();
                let asked = Instant::now();
                // SAFETY: room for the state.
                let failed = unsafe { XInputGetState(slot as u32, &mut state) } != 0;
                stats::get_state(asked.elapsed(), !failed);
                if !failed {
                    ps_slot(slot, u64::MAX);
                    let down = u32::from(state.Gamepad.wButtons)
                        | (u32::from(state.Gamepad.bLeftTrigger >= TRIGGER_DOWN) << 16)
                        | (u32::from(state.Gamepad.bRightTrigger >= TRIGGER_DOWN) << 17);
                    let pad = convert(&state.Gamepad);
                    self.packets.read(slot, state.dwPacketNumber, down, &pad);
                    return Some(pad);
                }
                CONNECTED[slot].store(false, Ordering::Relaxed);
                self.packets.gone(slot);
            }
            // Fall back to native PlayStation HID pads (DualSense / DualShock 4) in empty slots.
            let empty_before = (0..slot)
                .filter(|&i| !CONNECTED[i].load(Ordering::Relaxed))
                .count();
            if let Some(&(ps_id, ps_pad)) = self.ps_cache.get(empty_before) {
                ps_slot(slot, ps_id);
                observe_pad(slot, &ps_pad, LastInput::PlayStationPad);
                return Some(ps_pad);
            }
            ps_slot(slot, u64::MAX);
            None
        }

        fn keys(&mut self) -> Vec<KeyState> {
            keys()
        }

        fn rumbler(&self) -> Rumbler {
            Box::new(|slot, owner, motors| {
                let ps_id = PS_SLOT_IDS[slot].load(Ordering::Relaxed);
                if let super::routing::Id::Hid(id, _) = owner {
                    if ps_id == id { super::hid_rumble(id, motors); }
                    return;
                }
                if ps_id != u64::MAX || owner != super::routing::Id::Xinput(slot) { return; }
                let (low, high) = motors[0].speeds();
                let speeds = XINPUT_VIBRATION {
                    wLeftMotorSpeed: low,
                    wRightMotorSpeed: high,
                };
                let asked = Instant::now();
                // SAFETY: a valid vibration; an empty slot just fails.
                unsafe { XInputSetState(slot as u32, &speeds) };
                stats::set_state(asked.elapsed());
            })
        }
    }

    /// Stops motors on any connected XInput pad on exit (idempotent; no-op when
    /// no XInput slot was marked connected).
    pub(super) fn stop_xinput_rumble() {
        let zero = XINPUT_VIBRATION {
            wLeftMotorSpeed: 0,
            wRightMotorSpeed: 0,
        };
        for (slot, connected) in CONNECTED.iter().enumerate() {
            if connected.swap(false, Ordering::AcqRel) {
                // SAFETY: plain struct; an empty slot just fails.
                unsafe { XInputSetState(slot as u32, &zero) };
            }
        }
    }

    // Navigation/gamepad virtual keys can be synthesized by controller
    // input. VK_PACKET is text injection, not a physical keyboard key.
    fn keyboard_vk(vk: u8) -> bool {
        !matches!(vk, 0x10..=0x12 | 0x88..=0x8f | 0xc3..=0xda | 0xe7)
    }

    #[test]
    fn controller_and_unicode_packets_do_not_report_keyboard_activity() {
        for vk in (0x88..=0x8f).chain(0xc3..=0xda).chain([0xe7, 0x10, 0x11, 0x12]) {
            assert!(!keyboard_vk(vk));
        }
        for vk in [b'A', 0x1b, 0x25, 0x78, 0x79, 0x90, 0xa0, 0xa5, 0xdb, 0xe2] {
            assert!(keyboard_vk(vk));
        }
    }

    /// Keys held down while our process has focus, none without it.
    pub(super) fn keys() -> Vec<KeyState> {
        if !focused() {
            return Vec::new();
        }
        // Left/right modifier keys only, as devices report them; no mouse buttons (below 0x08).
        let held = (0x08..=0xFE_u8)
            .filter(|&vk| keyboard_vk(vk))
            // SAFETY: plain queries.
            .filter(|&vk| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0);
        key_states(held)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn key_states_preserve_order_and_virtual_keys() {
            let keys = key_states([b'A', b'B', b'Z'].into_iter());

            assert_eq!(
                keys.iter().map(|key| key.virtual_key).collect::<Vec<_>>(),
                [b'A', b'B', b'Z']
            );
            assert!(keys.iter().all(|key| key.code_point == 0 && !key.dead_key));
        }
    }

    fn key_states(held: impl Iterator<Item = u8>) -> Vec<KeyState> {
        held.map(|vk| KeyState {
            // SAFETY: plain query.
            scan_code: unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC_EX) },
            virtual_key: vk,
            // shortcut: no characters (code point 0);
            // the title reads scan codes and virtual keys only.
            ..Default::default()
        })
        .collect()
    }

    pub(super) fn display_activity() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        static NEXT: AtomicU64 = AtomicU64::new(0);
        if !*ON.get_or_init(|| std::env::var("CINDER_PAD_AWAKE").as_deref() == Ok("1")) { return; }
        let now = super::now();
        let next = NEXT.load(Ordering::Relaxed);
        if now < next || NEXT.compare_exchange(next, now + 1_000_000, Ordering::Relaxed, Ordering::Relaxed).is_err() || !focused() {
            return;
        }
        #[link(name = "kernel32")]
        unsafe extern "system" { fn SetThreadExecutionState(flags: u32) -> u32; }
        // SAFETY: ES_DISPLAY_REQUIRED alone resets the idle timer once.
        // No persistent power request survives a disconnect or focus loss.
        if unsafe { SetThreadExecutionState(2) } != 0 {
            NEXT.store(now + 20_000_000, Ordering::Relaxed);
        }
    }

    /// The foreground window is one of ours (the title's or our fallback).
    pub(super) fn focused() -> bool {
        let mut process = 0;
        // SAFETY: plain queries; a null window gives process 0.
        unsafe {
            GetWindowThreadProcessId(GetForegroundWindow(), &mut process);
            process == GetCurrentProcessId()
        }
    }

}

/// `CINDER_TRAINER=1` (off by default): a page shared with a mod menu running inside the title
/// (the Z-ROX trainer). We publish the host pads' buttons there, and while the menu says it is
/// open, the buttons that drive it (D-pad, A, B, LB, RB) are held back from the title, so they
/// move the menu and not the game. The menu writes a heartbeat; one that stops (the menu gone)
/// ends the hold within a second. Without the switch no page is mapped and nothing changes.
///
/// Ported from Darner / Zettrox's `cgbj-controller-hold.patch` (Z-ROX), GPL-3.0.
mod menu_share {
    use super::{A, B, DOWN, LEFT, LEFT_SHOULDER, RIGHT, RIGHT_SHOULDER, UP};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{LazyLock, Mutex};
    use std::time::{Duration, Instant};

    /// "ZROX" in the address, 64 KiB aligned; the menu looks for the page here.
    pub const ADDRESS: usize = 0x5A52_4F58_0000;
    const MAGIC: u32 = 0x5A52_4F58;
    const MENU_BUTTONS: u32 = UP | DOWN | LEFT | RIGHT | A | B | LEFT_SHOULDER | RIGHT_SHOULDER;

    #[repr(C)]
    struct Page {
        magic: AtomicU32,
        version: AtomicU32,
        buttons: AtomicU32,
        menu_open: AtomicU32,
        heartbeat: AtomicU32,
    }

    static PAGE: LazyLock<Option<&'static Page>> =
        LazyLock::new(|| if super::super::trainer() { map() } else { None });
    static BEAT: Mutex<(u32, Option<Instant>)> = Mutex::new((0, None));

    #[cfg(windows)]
    fn map() -> Option<&'static Page> {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
        // SAFETY: a fresh committed page at a fixed address, or null if it is taken.
        let at = unsafe { VirtualAlloc(ADDRESS as *const _, 4096, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) };
        if at as usize != ADDRESS {
            tracing::info!("trainer menu page not mapped (address taken)");
            return None;
        }
        // SAFETY: committed, zeroed, ours for the process' life; only atomics live there.
        let page = unsafe { &*(at as *const Page) };
        page.version.store(1, Ordering::Relaxed);
        page.magic.store(MAGIC, Ordering::Release);
        tracing::info!("trainer menu page mapped (CINDER_TRAINER=1)");
        Some(page)
    }

    #[cfg(not(windows))]
    fn map() -> Option<&'static Page> {
        None
    }

    /// Publishes the host pads' `buttons`; returns the buttons to hold back from the title.
    pub fn exchange(buttons: u32) -> u32 {
        let Some(page) = *PAGE else { return 0 };
        page.buttons.store(buttons, Ordering::Release);
        if page.menu_open.load(Ordering::Acquire) != 1 {
            return 0;
        }
        let beat = page.heartbeat.load(Ordering::Acquire);
        let mut last = BEAT.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if last.0 != beat || last.1.is_none() {
            *last = (beat, Some(now));
        }
        if last.1.is_some_and(|t| now.duration_since(t) > Duration::from_secs(1)) {
            return 0;
        }
        MENU_BUTTONS
    }
}

#[cfg(test)]
mod device_tests {
    use super::*;

    #[test]
    fn device_new_builds_valid_cinder_device_id() {
        let pad = Device::new(0);
        assert_eq!(&pad.info.id[..6], b"cinder");
        assert_eq!(pad.info.id[31], 1);
        assert_eq!(pad.info.id, pad.info.root_id);

        let kb = Device::new(KEYBOARD);
        assert_eq!(&kb.info.id[..6], b"cinder");
        assert_eq!(kb.info.id[31], KEYBOARD as u8 + 1);
    }
}

/// Raises the dedicated `gameinput: poll` thread priority on Windows so heavy
/// title CPU load or shader/pipeline compilation does not starve 2 ms input polling.
#[cfg(windows)]
fn raise_poll_priority() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
    };
    // SAFETY: GetCurrentThread() returns a valid pseudo-handle for this thread.
    if unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) } == 0 {
        tracing::warn!("gameinput: could not raise poll thread priority to ABOVE_NORMAL");
    }
}

#[cfg(windows)]
#[test]
fn poll_thread_priority_raises_to_above_normal() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, GetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
    };
    let prio = std::thread::spawn(|| {
        raise_poll_priority();
        // SAFETY: queries priority of the current dedicated test thread.
        unsafe { GetThreadPriority(GetCurrentThread()) }
    })
    .join()
    .unwrap();
    assert_eq!(prio, THREAD_PRIORITY_ABOVE_NORMAL);
}

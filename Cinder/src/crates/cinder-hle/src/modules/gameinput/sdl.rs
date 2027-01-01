//! Host pads through SDL3's gamepad API: XInput's pads, and those XInput
//! does not see, the DualShock 4 and the DualSense over USB and Bluetooth.
//! `SDL3.dll` is loaded at run time from the folder `CINDER_SDL_PATH` names,
//! else from beside the executable; without it, or when SDL's gamepads do
//! not start, the pads come from XInput (`super::host`). The keyboard is
//! read as with XInput (`host::keys`).
//!
//! One thread owns SDL. It starts it, then every [`TICK`] updates the pads,
//! opens those that came and closes those that went, writes each slot's
//! state into a snapshot, and applies the motor speeds the title asked for.
//! [`Sdl::pad`] merges one snapshot with native HID per poll. While native
//! PlayStation reports are available, SDL releases supported Sony devices.
//! Other SDL pads and surviving HID connections keep their logical slots.
//!
//! SDL has no packet number: the thread counts the changes of each pad's
//! state it sees, and that count stands in for XInput's in the counters and
//! the edge lines ([`super::Packets`]): it rises by more than one between
//! two polls when the pad changed more than once between them.
//!
//! SDL's video subsystem is not started, so SDL makes no window to show;
//! its joystick code makes message-only windows, which no enumeration of
//! windows lists.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
};

use super::{
    A, B, DOWN, KeyState, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PADS, Packets, PadState, RIGHT,
    RIGHT_SHOULDER, RIGHT_STICK, Rumbler, Source, UP, VIEW, X, Y, haptics, host, lock, playstation,
};

/// The thread's period. XInput is read at each poll (`super::POLL`, 8 ms);
/// a snapshot is at most this much older than SDL's state when a poll
/// reads it.
const TICK: Duration = Duration::from_millis(1);
/// Clean-room idle backoff when no SDL gamepad is currently attached so empty
/// polling does not burn CPU wakeups at 1 kHz.
const IDLE_TICK: Duration = Duration::from_millis(250);
/// How long the hub's start waits for SDL to start before it gives up on it.
const START_WAIT: Duration = Duration::from_secs(10);
/// Bound stale output even if the title or worker stops sending.
const RUMBLE_HOLD_MS: u32 = 2000;
/// A trigger at least this far down (of 32767) counts as down in the edge
/// lines: half way, as XInput's 128 of 255.
const TRIGGER_DOWN: i16 = 16384;

const SDL_INIT_GAMEPAD: u32 = 0x2000;

/// `SDL_GamepadButton` by position (south: Xbox A, PlayStation cross), and
/// our bit for it. Touchpad click (20) maps to `VIEW` alongside Back (4),
/// matching native PlayStation HID (`super::playstation`). Not given to the
/// title: guide, paddles, misc.
const BUTTONS: [(c_int, u32); 15] = [
    (0, A), // south
    (1, B), // east
    (2, X), // west
    (3, Y), // north
    (4, VIEW),
    (6, MENU), // start
    (7, LEFT_STICK),
    (8, RIGHT_STICK),
    (9, LEFT_SHOULDER),
    (10, RIGHT_SHOULDER),
    (11, UP),
    (12, DOWN),
    (13, LEFT),
    (14, RIGHT),
    (20, VIEW), // touchpad click
];
/// `SDL_GamepadAxis`: left x and y, right x and y, left and right trigger.
const AXES: usize = 6;

/// SDL's hints for a process that is not SDL's app, set before it starts
/// (`SDL_hints.h`).
const HINTS: [(&CStr, &CStr); 3] = [
    // SDL would set the system timer to 1 ms for the process: the title's
    // timing would then differ with SDL3.dll there or not.
    (c"SDL_TIMER_RESOLUTION", c"0"),
    // SDL would turn SIGINT and SIGTERM into a quit event nobody here reads
    // (documented for POSIX; set wherever).
    (c"SDL_NO_SIGNAL_HANDLERS", c"1"),
    // The pads are read whatever window has focus, as XInput reads them;
    // focus is the layer's to judge (the keyboard's).
    (c"SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", c"1"),
];

type Gamepad = *mut c_void;
type Export = unsafe extern "system" fn() -> isize;

type RumbleFn = unsafe extern "C" fn(Gamepad, u16, u16, u32) -> bool;

/// The SDL functions used, with their signatures from SDL 3.4's headers.
macro_rules! api {
    ($($field:ident: $name:literal => $ty:ty,)*) => {
        struct Api {
            serial: Option<unsafe extern "C" fn(Gamepad)->*const c_char>,
            triggers: Option<RumbleFn>,
            $($field: $ty,)*
        }

        impl Api {
            fn bind(find: impl Fn(&CStr) -> Result<Export, String>) -> Result<Api, String> {
                Ok(Api {
                    serial: find(c"SDL_GetGamepadSerial").ok().map(|f| {
                        // SAFETY: optional SDL3 export, borrowed until close.
                        unsafe { std::mem::transmute::<Export,unsafe extern "C" fn(Gamepad)->*const c_char>(f) }
                    }),
                    triggers: find(c"SDL_RumbleGamepadTriggers").ok().map(|f| {
                        // SAFETY: optional SDL3 export with this exact ABI.
                        unsafe { std::mem::transmute::<Export, RumbleFn>(f) }
                    }),
                    $($field: {
                        let f = find($name)?;
                        // SAFETY: SDL's export of that name, of that signature.
                        unsafe { std::mem::transmute::<Export, $ty>(f) }
                    },)*
                })
            }
        }
    };
}

api! {
    get_version: c"SDL_GetVersion" => unsafe extern "C" fn() -> c_int,
    set_main_ready: c"SDL_SetMainReady" => unsafe extern "C" fn(),
    set_hint: c"SDL_SetHint" => unsafe extern "C" fn(*const c_char, *const c_char) -> bool,
    init: c"SDL_Init" => unsafe extern "C" fn(u32) -> bool,
    quit: c"SDL_Quit" => unsafe extern "C" fn(),
    get_error: c"SDL_GetError" => unsafe extern "C" fn() -> *const c_char,
    free: c"SDL_free" => unsafe extern "C" fn(*mut c_void),
    set_joystick_events_enabled: c"SDL_SetJoystickEventsEnabled" => unsafe extern "C" fn(bool),
    set_gamepad_events_enabled: c"SDL_SetGamepadEventsEnabled" => unsafe extern "C" fn(bool),
    update_gamepads: c"SDL_UpdateGamepads" => unsafe extern "C" fn(),
    get_gamepads: c"SDL_GetGamepads" => unsafe extern "C" fn(*mut c_int) -> *mut u32,
    vendor: c"SDL_GetGamepadVendorForID" => unsafe extern "C" fn(u32) -> u16,
    product: c"SDL_GetGamepadProductForID" => unsafe extern "C" fn(u32) -> u16,
    open_gamepad: c"SDL_OpenGamepad" => unsafe extern "C" fn(u32) -> Gamepad,
    close_gamepad: c"SDL_CloseGamepad" => unsafe extern "C" fn(Gamepad),
    gamepad_connected: c"SDL_GamepadConnected" => unsafe extern "C" fn(Gamepad) -> bool,
    get_gamepad_name: c"SDL_GetGamepadName" => unsafe extern "C" fn(Gamepad) -> *const c_char,
    get_gamepad_button: c"SDL_GetGamepadButton" => unsafe extern "C" fn(Gamepad, c_int) -> bool,
    get_gamepad_axis: c"SDL_GetGamepadAxis" => unsafe extern "C" fn(Gamepad, c_int) -> i16,
    rumble_gamepad: c"SDL_RumbleGamepad" => unsafe extern "C" fn(Gamepad, u16, u16, u32) -> bool,
}

impl Api {
    /// `SDL3.dll` from `CINDER_SDL_PATH`'s folder or the executable's, and its
    /// path.
    fn load() -> Result<(Api, PathBuf), String> {
        let folder = match cinder_core::config::env_path("CINDER_SDL_PATH") {
            Some(folder) => folder,
            None => std::env::current_exe()
                .map_err(|e| format!("no SDL3.dll: the executable's folder is not known ({e})"))?
                .parent()
                .map(PathBuf::from)
                .unwrap_or_default(),
        };
        let path = folder.join("SDL3.dll");
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: a terminated path.
        let module = unsafe { LoadLibraryW(wide.as_ptr()) };
        if module.is_null() {
            return Err(format!(
                "SDL3.dll not loaded from {} ({}; CINDER_SDL_PATH names its folder)",
                path.display(),
                std::io::Error::last_os_error()
            ));
        }
        let api = Api::bind(|name| {
            // SAFETY: a loaded module and a terminated name.
            unsafe { GetProcAddress(module, name.as_ptr().cast()) }
                .ok_or_else(|| format!("{} has no {}", path.display(), name.to_string_lossy()))
        })?;
        Ok((api, path))
    }

    /// SDL's message for the last error on this thread.
    fn error(&self) -> String {
        // SAFETY: SDL's own string, valid until its next call on this thread.
        unsafe { text((self.get_error)()) }
    }

    /// The pads SDL lists now, in the order they connected; `None` when SDL
    /// fails to say.
    fn gamepads(&self) -> Option<Vec<u32>> {
        let mut count = 0;
        // SAFETY: room for the count.
        let list = unsafe { (self.get_gamepads)(&mut count) };
        if list.is_null() {
            return None;
        }
        // SAFETY: SDL's array of `count` ids, freed with SDL_free.
        let ids = unsafe { std::slice::from_raw_parts(list, count.max(0) as usize) }.to_vec();
        // SAFETY: as above.
        unsafe { (self.free)(list.cast()) };
        Some(ids)
    }
}

/// A C string of SDL's, or "" for none.
///
/// # Safety
/// `s` is null or a terminated string.
unsafe fn text(s: *const c_char) -> String {
    if s.is_null() {
        String::new()
    } else {
        // SAFETY: the caller's.
        unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned()
    }
}

/// A slot's pad as the poll reads it.
#[derive(Clone, Copy)]
struct Snapshot {
    id: u32,
    serial: Option<[u8;16]>,
    sony: bool,
    state: PadState,
    /// What is down, in [`Packets`]' layout.
    down: u32,
    /// The changes of the slot's state the thread has seen.
    changes: u32,
}

/// SDL indices belong to the worker. The instance ID prevents a recycled
/// index from receiving the previous device's queued rumble.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Route {
    Sdl(usize, u32),
    Hid(u64),
}

type Routes = [Option<Route>; PADS];

fn assign(previous: Routes, sdl: &[Option<Snapshot>; PADS], hid: &[(u64, PadState)]) -> Routes {
    // HID exposes connection IDs, not SDL paths. Never pair pads by list
    // order. Exclude only VID/PIDs supported by the native reader, even
    // during the poll before the SDL thread has closed those handles.
    let available =
        hid.iter()
            .map(|&(id, _)| Route::Hid(id))
            .chain(sdl.iter().enumerate().filter_map(|(index, pad)| {
                let pad = pad.as_ref()?;
                (!pad.sony || hid.is_empty()).then_some(Route::Sdl(index, pad.id))
            }));
    let mut slots = previous.map(|old| old.filter(|&route| available.clone().any(|r| r == route)));
    for route in available {
        if slots.contains(&Some(route)) {
            continue;
        }
        let Some(empty) = slots.iter_mut().find(|slot| slot.is_none()) else {
            break;
        };
        *empty = Some(route);
    }
    slots
}

fn menu_candidate(routes: Routes, hid: &[(u64, PadState)]) -> Option<u64> {
    match (routes[0], hid) {
        (Some(Route::Hid(id)), [_]) => Some(id),
        _ => None,
    }
}

#[derive(Clone, Copy)]
struct Rumble {
    id: u32,
    speeds: [u16; 4],
}

impl Rumble {
    fn for_pad(self, id: u32) -> Option<[u16; 4]> {
        (self.id == id).then_some(self.speeds)
    }
}

// State belongs to the opened instance, never to a recycled slot. Only a
// stop is retried. A new nonzero command supersedes any old stop request.
#[derive(Default, Clone, Copy)]
struct MotorPair {
    active: Option<Instant>,
    refused: u8,
}

impl MotorPair {
    const MAX_STOPS: u8 = 4;

    fn output(&mut self, request: Option<[u16; 2]>, mute: bool, now: Instant,
        send: impl FnOnce(u16, u16, u32) -> bool) -> bool {
        if !mute && let Some([a, b]) = request && (a != 0 || b != 0) {
            self.refused = 0;
            if !send(a, b, RUMBLE_HOLD_MS) { return false; }
            self.active = Some(now);
            return true;
        }
        let Some(last) = self.active else { return true };
        if !mute && request.is_none() && self.refused == 0
            && now.saturating_duration_since(last) < Duration::from_millis(RUMBLE_HOLD_MS.into()) {
            return true;
        }
        if send(0, 0, 0) {
            *self = Self::default();
            true
        } else {
            self.refused += 1;
            if self.refused == Self::MAX_STOPS { *self = Self::default(); }
            false
        }
    }
}

impl Api {
    fn motors(&self, pad: Gamepad, state: &mut [MotorPair; 2], request: Option<[u16; 4]>,
        mute: bool, now: Instant) -> [bool; 2] {
        // SAFETY: only the SDL worker calls here, before closing this pad.
        let main = state[0].output(request.map(|[a,b,..]| [a,b]), mute, now,
            |a,b,ms| unsafe { (self.rumble_gamepad)(pad, a,b,ms) });
        let triggers = self.triggers.is_none_or(|send|
            state[1].output(request.map(|[_,_,a,b]| [a,b]), mute, now,
                |a,b,ms| unsafe { send(pad, a,b,ms) }));
        [main, triggers]
    }

    fn stop_motors(&self, pad: Gamepad, mut state: [MotorPair; 2]) {
        for _ in 0..MotorPair::MAX_STOPS {
            if self.motors(pad, &mut state, None, true, Instant::now()) == [true; 2] { break; }
        }
    }
}

/// Between the thread and the source.
struct Shared {
    pads: Mutex<[Option<Snapshot>; PADS]>,
    native_active: AtomicBool,
    routes: Mutex<Routes>,
    /// SDL instance ID and motor speeds (low, high, left trigger, right trigger) per worker index.
    rumble: Mutex<[Option<Rumble>; PADS]>,
}

pub(super) struct Sdl {
    shared: Arc<Shared>,
    packets: Packets,
    pads: [Option<Snapshot>; PADS],
    hid: Vec<(u64, PadState)>,
    routes: Routes,
}

impl Source for Sdl {
    fn identity(&self,slot:usize)->super::routing::Id{
        match self.routes[slot] {
            Some(Route::Hid(id))=>playstation::identity(id),
            Some(Route::Sdl(i,id))=>super::routing::Id::Sdl(id,self.pads[i].and_then(|p|p.serial)),
            None=>super::routing::Id::Xinput(slot),
        }
    }
    fn pad(&mut self, slot: usize) -> Option<PadState> {
        // Hub::poll reads 0..PADS in order. Freeze both sources for the
        // entire poll so a hotplug cannot duplicate or displace a reading.
        if slot == 0 {
            if playstation::mode() != playstation::Mode::Off {
                playstation::pads_into(&mut self.hid);
                self.shared
                    .native_active
                    .store(!self.hid.is_empty(), Ordering::Relaxed);
            }
            self.pads = *lock(&self.shared.pads);
            let routes = assign(self.routes, &self.pads, &self.hid);
            if routes != self.routes {
                for (i, route) in routes.iter().enumerate() {
                    if *route != self.routes[i] {
                        self.packets.gone(i);
                    }
                }
                self.routes = routes;
                *lock(&self.shared.routes) = routes;
            }
            haptics::observe_menu(menu_candidate(routes, &self.hid));
        }
        match self.routes[slot]? {
            Route::Sdl(index, _) => {
                let pad = self.pads[index]?;
                self.packets.read(slot, pad.changes, pad.down, &pad.state);
                Some(pad.state)
            }
            Route::Hid(id) => {
                let &(_, pad) = self.hid.iter().find(|&&(key, _)| key == id)?;
                super::observe_pad(slot, &pad, super::LastInput::PlayStationPad);
                Some(pad)
            }
        }
    }

    fn keys(&mut self) -> Vec<KeyState> {
        host::keys()
    }

    /// Keep native requests on the same menu / fused USB path as XInput.
    fn rumbler(&self) -> Rumbler {
        let shared = self.shared.clone();
        Box::new(move |slot, owner, motors| {
            let route = lock(&shared.routes)[slot];
            match (route, owner) {
                (Some(Route::Hid(id)), super::routing::Id::Hid(wanted, _)) if wanted == id => {
                    super::hid_rumble(id, motors);
                }
                (Some(Route::Sdl(index, id)), super::routing::Id::Sdl(wanted, _)) if wanted == id => {
                    lock(&shared.rumble)[index] = Some(Rumble {
                        id,
                        speeds: super::motor_levels(motors),
                    });
                }
                _ => {}
            }
        })
    }
}

/// Starts SDL on a thread of its own and, once its gamepads run and the pads
/// there are open, the source over them; why not, when it does not start.
pub(super) fn start() -> Result<Box<dyn Source>, String> {
    let mut hid = Vec::new();
    if playstation::mode() != playstation::Mode::Off {
        playstation::pads_into(&mut hid);
    }
    let shared = Arc::new(Shared {
        pads: Mutex::new([None; PADS]),
        native_active: AtomicBool::new(!hid.is_empty()),
        routes: Mutex::new([None; PADS]),
        rumble: Mutex::new([None; PADS]),
    });
    // Unbuffered: a thread that starts after the wait gave up finds no one
    // to tell, and stops SDL.
    let (ready, started) = std::sync::mpsc::sync_channel(0);
    let theirs = shared.clone();
    std::thread::spawn(move || {
        cinder_tracy::thread_name("gameinput: sdl");
        run(ready, &theirs);
    });
    match started.recv_timeout(START_WAIT) {
        Ok(Ok(what)) => {
            tracing::info!("host pads: from {what}");
            Ok(Box::new(Sdl {
                shared,
                packets: Packets::default(),
                pads: [None; PADS],
                hid,
                routes: [None; PADS],
            }))
        }
        Ok(Err(why)) => Err(why),
        Err(RecvTimeoutError::Timeout) => Err(format!(
            "SDL's gamepads did not start within {} s",
            START_WAIT.as_secs()
        )),
        Err(RecvTimeoutError::Disconnected) => Err("SDL's thread ended before SDL started".into()),
    }
}

/// SDL loaded, its hints set and its gamepads started.
fn sdl() -> Result<(Api, String), String> {
    let (api, path) = Api::load()?;
    // SAFETY: SDL's functions, called on the one thread that calls SDL, with
    // terminated strings.
    unsafe {
        // SDL_Init refuses a process whose entry point is not SDL's without it.
        (api.set_main_ready)();
        for (name, value) in HINTS {
            (api.set_hint)(name.as_ptr(), value.as_ptr());
        }
        if !(api.init)(SDL_INIT_GAMEPAD) {
            let why = api.error();
            (api.quit)();
            return Err(format!("SDL's gamepads did not start: {why}"));
        }
        // Nothing reads SDL's events here: the state is read from the pads.
        (api.set_joystick_events_enabled)(false);
        (api.set_gamepad_events_enabled)(false);
    }
    // SAFETY: as above.
    let version = unsafe { (api.get_version)() };
    let what = format!(
        "SDL {}.{}.{} ({})",
        version / 1_000_000,
        version / 1000 % 1000,
        version % 1000,
        path.display()
    );
    Ok((api, what))
}

/// A pad SDL opened, in a slot.
struct Pad {
    id: u32,
    serial: Option<[u8;16]>,
    sony: bool,
    gamepad: Gamepad,
    name: String,
    raw: Raw,
    /// Body and trigger motors, independent even on a partial refusal.
    rumble: [MotorPair; 2],
}

/// A pad's state as SDL gives it: our button bits, the axes.
#[derive(Clone, Copy, Default, PartialEq)]
struct Raw {
    buttons: u32,
    axes: [i16; AXES],
}

fn buttons_from(mut pressed: impl FnMut(c_int) -> bool) -> u32 {
    BUTTONS
        .iter()
        .filter(|&&(button, _)| pressed(button))
        .fold(0, |all, (_, bit)| all | bit)
}

impl Raw {
    fn read(api: &Api, gamepad: Gamepad) -> Raw {
        // SAFETY: an open gamepad and SDL's button and axis numbers.
        unsafe {
            Raw {
                buttons: buttons_from(|button| (api.get_gamepad_button)(gamepad, button)),
                axes: std::array::from_fn(|axis| (api.get_gamepad_axis)(gamepad, axis as c_int)),
            }
        }
    }

    /// Raw values, no dead zone, as XInput's (`host::convert`): sticks -1
    /// to 1 with up positive (SDL's y is positive down), triggers 0 to 1.
    fn state(&self) -> PadState {
        let [
            left_x,
            left_y,
            right_x,
            right_y,
            left_trigger,
            right_trigger,
        ] = self.axes.map(f32::from);
        let stick = |v: f32| (v / 32767.0).clamp(-1.0, 1.0);
        let trigger = |v: f32| (v / 32767.0).clamp(0.0, 1.0);
        PadState {
            buttons: self.buttons,
            left_trigger: trigger(left_trigger),
            right_trigger: trigger(right_trigger),
            left_x: stick(left_x),
            left_y: stick(-left_y),
            right_x: stick(right_x),
            right_y: stick(-right_y),
        }
    }

    /// What is down, in [`Packets`]' layout: XInput's button bits, the
    /// triggers past half way above them.
    fn down(&self) -> u32 {
        u32::from(host::xinput_buttons(self.buttons))
            | u32::from(self.axes[4] >= TRIGGER_DOWN) << 16
            | u32::from(self.axes[5] >= TRIGGER_DOWN) << 17
    }
}

/// What the thread keeps across ticks.
struct Thread<'a> {
    api: Api,
    shared: &'a Shared,
    pads: [Option<Pad>; PADS],
    /// Per slot, the changes of its state seen, a pad coming counting as
    /// one: it only rises, whichever pad is in the slot.
    changes: [u32; PADS],
    /// Pads SDL did not open, not tried again while it lists them.
    refused: Vec<u32>,
    /// Known Sony instance IDs deferred to HID until reports stop.
    deferred: Vec<u32>,
    /// SDL refused a rumble (said once).
    rumble_refused: bool,
}

/// The thread that owns SDL: starts it, tells `ready` how it went, then
/// ticks for as long as the process runs.
fn run(ready: SyncSender<Result<String, String>>, shared: &Shared) {
    let (api, what) = match sdl() {
        Ok(started) => started,
        Err(why) => {
            let _ = ready.send(Err(why));
            return;
        }
    };
    let mut thread = Thread {
        api,
        shared,
        pads: [const { None }; PADS],
        changes: [0; PADS],
        refused: Vec::new(),
        deferred: Vec::new(),
        rumble_refused: false,
    };
    // The first poll sees the pads there are.
    thread.tick();
    if ready.send(Ok(what)).is_err() {
        thread.stop();
        return;
    }
    loop {
        let interval = if thread.pads.iter().all(Option::is_none) {
            IDLE_TICK
        } else {
            TICK
        };
        std::thread::sleep(interval);
        thread.tick();
    }
}

impl Thread<'_> {
    fn tick(&mut self) {
        pump();
        // SAFETY: SDL's call, on its thread.
        unsafe { (self.api.update_gamepads)() };
        self.plug();
        self.read();
        self.rumble();
    }

    /// Closes the pads that went, opens those that came.
    fn plug(&mut self) {
        let Some(listed) = self.api.gamepads() else {
            return;
        };
        let native = self.shared.native_active.load(Ordering::Relaxed);
        self.deferred.retain(|id| native && listed.contains(id));
        for slot in 0..PADS {
            let Some(pad) = &self.pads[slot] else {
                continue;
            };
            // SAFETY: an open gamepad.
            if native && pad.sony {
                self.deferred.push(pad.id);
                tracing::info!(slot, "host pads: handing off to native HID: {}", pad.name);
            } else if listed.contains(&pad.id)
                && unsafe { (self.api.gamepad_connected)(pad.gamepad) }
            {
                continue;
            } else {
                tracing::info!(slot, "host pads: disconnected: {}", pad.name);
            }
            self.api.stop_motors(pad.gamepad, pad.rumble);
            // SAFETY: an open gamepad, closed once.
            unsafe { (self.api.close_gamepad)(pad.gamepad) };
            self.pads[slot] = None;
            lock(&self.shared.pads)[slot] = None;
        }
        self.refused.retain(|id| listed.contains(id));
        for id in listed {
            if self.refused.contains(&id)
                || self.deferred.contains(&id)
                || self.pads.iter().flatten().any(|p| p.id == id)
            {
                continue;
            }
            let Some(slot) = self.pads.iter().position(Option::is_none) else {
                return;
            };
            // SAFETY: SDL listed this instance. Unknown IDs return zero.
            let sony = unsafe {
                playstation::Sony::of((self.api.vendor)(id), (self.api.product)(id)).is_some()
            };
            if native && sony {
                self.deferred.push(id);
                continue;
            }
            // SAFETY: an id SDL listed.
            let gamepad = unsafe { (self.api.open_gamepad)(id) };
            if gamepad.is_null() {
                tracing::warn!(
                    id,
                    "host pads: SDL did not open a pad, it is left out: {}",
                    self.api.error()
                );
                self.refused.push(id);
                continue;
            }
            // SAFETY: an open gamepad; its name or null.
            let name = unsafe { text((self.api.get_gamepad_name)(gamepad)) };
            tracing::info!(slot, "host pads: connected: {name}");
            let raw = Raw::read(&self.api, gamepad);
            let serial=self.api.serial.and_then(|get| unsafe {
                let s=get(gamepad);
                if s.is_null(){return None;}
                let value=CStr::from_ptr(s).to_bytes();
                if value.is_empty() || value.iter().all(|&b|b==b'0'){return None;}
                let mut hasher=blake3::Hasher::new();
                hasher.update(&(self.api.vendor)(id).to_le_bytes());
                hasher.update(&(self.api.product)(id).to_le_bytes());
                hasher.update(value);
                Some(hasher.finalize().as_bytes()[..16].try_into().unwrap())
            });
            self.pads[slot] = Some(Pad {
                id,
                serial,
                sony,
                gamepad,
                name,
                raw,
                rumble: Default::default(),
            });
            self.changes[slot] = self.changes[slot].wrapping_add(1);
            lock(&self.shared.pads)[slot] = Some(Snapshot {
                id,
                serial,
                sony,
                state: raw.state(),
                down: raw.down(),
                changes: self.changes[slot],
            });
        }
    }

    /// The open pads' states into the snapshot.
    fn read(&mut self) {
        let mut changed = [None; PADS];
        for (slot, pad) in self.pads.iter_mut().enumerate() {
            let Some(pad) = pad else {
                continue;
            };
            let raw = Raw::read(&self.api, pad.gamepad);
            if raw != pad.raw {
                pad.raw = raw;
                self.changes[slot] = self.changes[slot].wrapping_add(1);
                changed[slot] = Some(Snapshot {
                    id: pad.id,
                    serial: pad.serial,
                    sony: pad.sony,
                    state: raw.state(),
                    down: raw.down(),
                    changes: self.changes[slot],
                });
            }
        }
        if changed.iter().any(Option::is_some) {
            let mut snapshot = lock(&self.shared.pads);
            for (slot, pad) in changed.into_iter().enumerate() {
                if pad.is_some() {
                    snapshot[slot] = pad;
                }
            }
        }
    }

    fn rumble(&mut self) {
        let asked = std::mem::take(&mut *lock(&self.shared.rumble));
        let menu = crate::settings::menu_open();
        let now = Instant::now();
        for (slot, pad) in self.pads.iter_mut().enumerate() {
            let Some(pad) = pad else { continue };
            let request = asked[slot].and_then(|r| r.for_pad(pad.id));
            let [body, triggers] = self.api.motors(pad.gamepad, &mut pad.rumble, request, menu, now);
            if !(body && triggers) && !self.rumble_refused {
                self.rumble_refused = true;
                tracing::warn!(slot, body, triggers, "host pads: SDL refused rumble output");
            }
        }
    }

    /// Closes the pads and stops SDL.
    fn stop(&mut self) {
        for pad in self.pads.iter_mut().filter_map(Option::take) {
            self.api.stop_motors(pad.gamepad, pad.rumble);
            // SAFETY: an open gamepad, closed once.
            unsafe { (self.api.close_gamepad)(pad.gamepad) };
        }
        // SAFETY: SDL's call, on the thread that started it.
        unsafe { (self.api.quit)() };
    }
}

/// The messages of this thread's windows: any window SDL made on it gets
/// them here, as an app's event loop would give them.
fn pump() {
    // SAFETY: room for a message; a message taken is handed on as is.
    unsafe {
        let mut message: MSG = std::mem::zeroed();
        while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(id: u32, sony: bool) -> Option<Snapshot> {
        Some(Snapshot {
            id,
            serial: None,
            sony,
            state: PadState::default(),
            down: 0,
            changes: 1,
        })
    }

    #[test]
    fn sony_stays_on_sdl_until_hid_reports_and_returns_when_hid_goes() {
        use Route::{Hid, Sdl};
        let pads = [snapshot(10, true), snapshot(11, false), None, None];
        let sdl = assign([None; PADS], &pads, &[]);
        assert_eq!(sdl, [Some(Sdl(0, 10)), Some(Sdl(1, 11)), None, None]);
        let hid = [(0, PadState::default())];
        let mixed = assign(sdl, &pads, &hid);
        assert_eq!(mixed, [Some(Hid(0)), Some(Sdl(1, 11)), None, None]);
        assert_eq!(menu_candidate(mixed, &hid), Some(0));
        assert_eq!(assign(mixed, &pads, &[]), sdl);
        assert_eq!(menu_candidate(sdl, &[]), None);
    }

    #[test]
    fn mixed_hotplug_keeps_survivors_and_never_assigns_two_routes_to_a_sony_pad() {
        use Route::{Hid, Sdl};
        let pads = [
            snapshot(1, false),
            snapshot(2, true),
            snapshot(3, true),
            None,
        ];
        let original = assign([None; PADS], &pads, &[]);
        let a = (42, PadState::default());
        let b = (43, PadState::default());
        let both = assign(original, &pads, &[a, b]);
        assert_eq!(both, [Some(Sdl(0, 1)), Some(Hid(42)), Some(Hid(43)), None]);
        assert_eq!(menu_candidate(both, &[a, b]), None);
        let remaining = assign(both, &pads, &[b]);
        assert_eq!(remaining, [Some(Sdl(0, 1)), None, Some(Hid(43)), None]);
        assert_eq!(menu_candidate(remaining, &[b]), None);
        assert_eq!(assign(remaining, &pads, &[b, a]), both);
    }

    #[test]
    fn full_slots_admit_waiting_pad_only_after_disconnect() {
        use Route::{Hid, Sdl};
        let mut pads = std::array::from_fn(|i| snapshot(i as u32 + 1, false));
        let full = assign([None; PADS], &pads, &[]);
        let hid = [(9, PadState::default())];
        assert_eq!(assign(full, &pads, &hid), full);
        pads[1] = None;
        let next = assign(full, &pads, &hid);
        let mut expected = full;
        expected[1] = Some(Hid(9));
        assert_eq!(next, expected);
        pads[1] = snapshot(99, false);
        assert_eq!(assign(next, &pads, &[])[1], Some(Sdl(1, 99)));
    }

    #[test]
    fn missing_trigger_export_preserves_the_required_sdl_api() {
        unsafe extern "system" fn unused() -> isize { 0 }
        // Bind only. The fixture must never call a placeholder export.
        let api = Api::bind(|name| {
            if name == c"SDL_RumbleGamepadTriggers" { Err("optional".into()) } else { Ok(unused) }
        }).unwrap();
        assert!(api.triggers.is_none());
        assert!(Api::bind(|name| {
            if name == c"SDL_RumbleGamepad" { Err("required".into()) } else { Ok(unused) }
        }).is_err());
    }

    #[test]
    fn trigger_failure_never_cancels_main_and_menu_or_expiry_stops_both() {
        let now = Instant::now();
        let mut body = MotorPair::default();
        let mut triggers = MotorPair::default();
        assert!(body.output(Some([1,2]), false, now, |a,b,ms| {
            assert_eq!((a,b,ms), (1,2,RUMBLE_HOLD_MS)); true
        }));
        assert!(!triggers.output(Some([3,4]), false, now, |a,b,ms| {
            assert_eq!((a,b,ms), (3,4,RUMBLE_HOLD_MS)); false
        }));
        assert!(body.active.is_some() && triggers.active.is_none());
        assert!(body.output(None, false, now, |_,_,_| panic!()));
        assert!(triggers.output(Some([3,4]), false, now, |_,_,_| true));
        let stop = |a,b,ms| { assert_eq!((a,b,ms), (0,0,0)); true };
        assert!(body.output(Some([1,2]), true, now, stop));
        assert!(!triggers.output(None, false, now + Duration::from_secs(2), |_,_,_| false));
        assert!(triggers.active.is_some());
        assert!(triggers.output(None, false, now, stop));
        assert!(body.active.is_none() && triggers.active.is_none());
    }

    #[test]
    fn stop_retries_are_bounded_and_superseded_by_new_output() {
        let mut pair = MotorPair::default();
        let now = Instant::now();
        assert!(pair.output(Some([1,2]), false, now, |_,_,_| true));
        assert!(!pair.output(Some([0;2]), false, now, |_,_,_| false));
        assert!(pair.output(Some([2,3]), false, now, |_,_,_| true));
        assert!(pair.output(None, false, now, |_,_,_| panic!()));
        for _ in 0..MotorPair::MAX_STOPS {
            assert!(!pair.output(Some([4,5]), true, now, |a,b,ms| { assert_eq!((a,b,ms),(0,0,0)); false }));
        }
        assert!(pair.output(None, true, now, |_,_,_| panic!()));
    }

    #[test]
    fn queued_rumble_cannot_follow_a_reused_sdl_index() {
        let request = Rumble {
            id: 10,
            speeds: [321, 456, 123, 654],
        };
        assert_eq!(request.for_pad(10), Some([321, 456, 123, 654]));
        assert_eq!(request.for_pad(11), None);
    }

    #[test]
    fn touchpad_click_and_back_both_map_to_view() {
        const SDL_GAMEPAD_BUTTON_BACK: c_int = 4;
        const SDL_GAMEPAD_BUTTON_TOUCHPAD: c_int = 20;

        assert_eq!(buttons_from(|b| b == SDL_GAMEPAD_BUTTON_TOUCHPAD), VIEW);
        assert_eq!(buttons_from(|b| b == SDL_GAMEPAD_BUTTON_BACK), VIEW);
        assert_eq!(
            buttons_from(|b| b == SDL_GAMEPAD_BUTTON_TOUCHPAD || b == SDL_GAMEPAD_BUTTON_BACK),
            VIEW
        );

        let raw = Raw {
            buttons: buttons_from(|b| b == SDL_GAMEPAD_BUTTON_TOUCHPAD),
            axes: [0; AXES],
        };
        assert_eq!(raw.state().buttons, VIEW);
        // XINPUT_GAMEPAD_BACK (0x0020) is reflected in edge-line `down()`.
        assert_eq!(raw.down(), 0x0020);
    }

    #[test]
    fn unmapped_sdl_buttons_do_not_leak_bits() {
        // Guide (5), Misc1 (15), Paddles (16..=19), Misc2+ (21..=25).
        assert_eq!(buttons_from(|b| matches!(b, 5 | 15..=19 | 21..=25)), 0);
        assert_eq!(buttons_from(|b| b == 0 || b == 6 || b == 20), A | MENU | VIEW);
    }
}

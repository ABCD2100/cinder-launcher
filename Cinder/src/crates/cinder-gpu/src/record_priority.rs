//! Windows recording-thread experiment, adapted from cinder/cinder #6004.
//! Only the thread resetting a title command list may change its own priority.
use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY,
    THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_HIGHEST,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Off,
    On,
    Ab,
}

fn mode(value: Option<&std::ffi::OsStr>) -> Mode {
    match cinder_core::switch::word_in("CINDER_OPT_RECORD_PRIORITY", value, &["0", "off", "1", "on", "ab"]) {
        Some("1" | "on") => Mode::On,
        Some("ab") => Mode::Ab,
        _ => Mode::Off,
    }
}

fn target_priority(value: Option<&std::ffi::OsStr>) -> i32 {
    match cinder_core::switch::word_in(
        "CINDER_RECORD_PRIORITY_LEVEL",
        value,
        &["1", "above_normal", "2", "highest"],
    ) {
        Some("1" | "above_normal") => THREAD_PRIORITY_ABOVE_NORMAL.0,
        _ => THREAD_PRIORITY_HIGHEST.0,
    }
}

static MODE: OnceLock<Mode> = OnceLock::new();
static TARGET_PRIORITY: OnceLock<i32> = OnceLock::new();
// Start the first AB window at the title's own priority.
static RAISE: AtomicBool = AtomicBool::new(false);
static FAILED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Native,
    Raised(i32),
    LeaveAlone,
}

thread_local! {
    static STATE: Cell<State> = const { Cell::new(State::Native) };
}

fn transition(state: State, raise: bool, current: i32, target_prio: i32) -> Option<(i32, State)> {
    match (state, raise) {
        (State::Native, true) if current < target_prio => Some((target_prio, State::Raised(current))),
        // An external change since the raise takes precedence.
        (State::Raised(old), false) if current == target_prio => Some((old, State::Native)),
        _ => None,
    }
}

fn apply(state: &Cell<State>, raise: bool, target_prio: i32) {
    let before = state.get();
    if !matches!((before, raise), (State::Native, true) | (State::Raised(_), false)) {
        return;
    }
    // SAFETY: only the current thread's pseudo-handle is queried and changed.
    unsafe {
        let handle = GetCurrentThread();
        let tid = GetCurrentThreadId();
        let current = GetThreadPriority(handle);
        if current == i32::MAX {
            FAILED.store(true, Ordering::Relaxed);
            tracing::warn!(tid, "record priority: query failed");
            state.set(State::LeaveAlone);
            return;
        }
        let Some((target, next)) = transition(before, raise, current, target_prio) else {
            if !raise {
                FAILED.store(true, Ordering::Relaxed);
            }
            tracing::info!(tid, current, "record priority: preserving existing priority");
            state.set(State::LeaveAlone);
            return;
        };
        if let Err(error) = SetThreadPriority(handle, THREAD_PRIORITY(target)) {
            FAILED.store(true, Ordering::Relaxed);
            tracing::warn!(tid, current, target, %error, "record priority: change failed");
            state.set(State::LeaveAlone);
            return;
        }
        state.set(next);
        let actual = GetThreadPriority(handle);
        if actual != target {
            FAILED.store(true, Ordering::Relaxed);
        }
        tracing::info!(tid, current, target, actual, "record priority: transition");
    }
}

#[inline]
pub(super) fn on_reset() {
    let target_prio = *TARGET_PRIORITY.get_or_init(|| {
        target_priority(std::env::var_os("CINDER_RECORD_PRIORITY_LEVEL").as_deref())
    });
    let setting = MODE.get_or_init(|| {
        let setting = mode(std::env::var_os("CINDER_OPT_RECORD_PRIORITY").as_deref());
        tracing::info!(?setting, target_priority = target_prio, "record priority: CINDER_OPT_RECORD_PRIORITY");
        setting
    });
    if *setting != Mode::Off {
        STATE.with(|state| apply(state, RAISE.load(Ordering::Relaxed), target_prio));
    }
}

// The pipeline hold ends before the loading screen. Require two consecutive
// gameplay-sized reports as well. A return to low draws disarms the experiment.
fn next_window(mode: Mode, previous: &mut bool, in_world: bool, draws: f64, raised: bool) -> (bool, bool) {
    let gameplay = in_world && draws >= 3000.0;
    let eligible = *previous && gameplay;
    *previous = gameplay;
    let next = eligible && (mode == Mode::On || (mode == Mode::Ab && !raised));
    (eligible, next)
}

// This label describes the completed interval. Each recording thread follows
// the next target on its next reset, so crossing a boundary is not instantaneous.
pub(super) fn report(previous: &mut bool, draws: f64) {
    let Some(&setting) = MODE.get() else { return };
    if setting == Mode::Off {
        return;
    }
    let raised = RAISE.load(Ordering::Relaxed);
    let failed = FAILED.load(Ordering::Relaxed);
    let in_world = crate::pipeline::render_phases_ready();
    let (eligible, next) = next_window(setting, previous, in_world, draws, raised);
    let next = next && !failed;
    RAISE.store(next, Ordering::Relaxed);
    tracing::info!(raised, failed, eligible, next, in_world, "record priority: previous window (requested)");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loading_and_first_play_window_never_raise() {
        for mode in [Mode::On, Mode::Ab] {
            let mut previous = false;
            for (world, draws) in [(false, 9000.0), (false, 9000.0), (true, 13.0), (true, 17.0), (true, 8777.0)] {
                assert_eq!(next_window(mode, &mut previous, world, draws, false), (false, false));
            }
            assert_eq!(next_window(mode, &mut previous, true, 3000.0, false), (true, true));
            assert_eq!(next_window(mode, &mut previous, true, 8700.0, true), (true, mode == Mode::On));
            assert_eq!(next_window(mode, &mut previous, true, 20.0, true), (false, false));
            assert_eq!(next_window(mode, &mut previous, true, 8700.0, false), (false, false));
            assert_eq!(next_window(mode, &mut previous, true, 9100.0, false), (true, true));
            assert_eq!(next_window(mode, &mut previous, false, 9000.0, true), (false, false));
        }
    }

    #[test]
    fn off_never_requests_a_raise() {
        let mut previous = true;
        assert_eq!(next_window(Mode::Off, &mut previous, true, 12000.0, false), (true, false));
    }

    #[test]
    fn opt_in_only() {
        assert_eq!(mode(None), Mode::Off);
        for s in ["", "0", "off", "true", "2", "abc"] {
            assert_eq!(mode(Some(s.as_ref())), Mode::Off);
        }
        assert_eq!(mode(Some(" ON ".as_ref())), Mode::On);
        assert_eq!(mode(Some("1".as_ref())), Mode::On);
        assert_eq!(mode(Some(" Ab ".as_ref())), Mode::Ab);
    }

    #[test]
    fn target_priority_defaults_to_highest_and_accepts_above_normal() {
        assert_eq!(target_priority(None), THREAD_PRIORITY_HIGHEST.0);
        assert_eq!(target_priority(Some("2".as_ref())), THREAD_PRIORITY_HIGHEST.0);
        assert_eq!(target_priority(Some("highest".as_ref())), THREAD_PRIORITY_HIGHEST.0);
        assert_eq!(target_priority(Some("unexpected".as_ref())), THREAD_PRIORITY_HIGHEST.0);
        assert_eq!(target_priority(Some("1".as_ref())), THREAD_PRIORITY_ABOVE_NORMAL.0);
        assert_eq!(target_priority(Some(" ABOVE_NORMAL ".as_ref())), THREAD_PRIORITY_ABOVE_NORMAL.0);
    }

    #[test]
    fn preserve_higher_and_external_changes() {
        assert_eq!(transition(State::Native, true, 2, 2), None);
        assert_eq!(transition(State::Native, true, 15, 2), None);
        assert_eq!(transition(State::Native, true, i32::MAX, 2), None);
        assert_eq!(transition(State::Raised(0), false, 15, 2), None);
        assert_eq!(transition(State::Raised(0), false, 1, 2), None);
        assert_eq!(transition(State::Native, true, -1, 2), Some((2, State::Raised(-1))));
        assert_eq!(transition(State::Raised(-1), false, 2, 2), Some((-1, State::Native)));

        assert_eq!(transition(State::Native, true, 1, 1), None);
        assert_eq!(transition(State::Native, true, 2, 1), None);
        assert_eq!(transition(State::Raised(0), false, 2, 1), None);
        assert_eq!(transition(State::Native, true, 0, 1), Some((1, State::Raised(0))));
        assert_eq!(transition(State::Raised(0), false, 1, 1), Some((0, State::Native)));
    }

    #[test]
    fn windows_thread_round_trip() {
        for target_prio in [THREAD_PRIORITY_HIGHEST.0, THREAD_PRIORITY_ABOVE_NORMAL.0] {
            std::thread::spawn(move || {
                // SAFETY: isolated test thread, no process priority changes.
                unsafe {
                    let thread = GetCurrentThread();
                    SetThreadPriority(thread, THREAD_PRIORITY(0)).unwrap();
                    let state = Cell::new(State::Native);
                    for raised in [false, true, true, false, true, false] {
                        apply(&state, raised, target_prio);
                        assert_eq!(GetThreadPriority(thread), if raised { target_prio } else { 0 });
                    }
                    assert_eq!(state.get(), State::Native);
                }
            }).join().unwrap();
        }
    }
}


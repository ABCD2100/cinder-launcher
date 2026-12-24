//! First-person request from F7, the settings file or the F10 menu.
//! The camera director samples it at its own view checks. The title keeps
//! ownership of the shared view mode used outside the camera director.

use std::sync::atomic::{AtomicBool, Ordering};

static ON: AtomicBool = AtomicBool::new(false);

/// The option's value (`crate::settings`).
pub fn set(on: bool) {
    ON.store(on, Ordering::Release);
}

pub fn on() -> bool {
    ON.load(Ordering::Acquire)
}

/// Apply the request at a camera director check once its view state exists.
pub fn camera_result(requested: bool, native: u8, has_view_state: impl FnOnce() -> bool) -> u8 {
    if requested && native == 0 && has_view_state() {
        1
    } else {
        native
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turning_off_uses_the_current_native_result_at_the_next_check() {
        assert_eq!(camera_result(true, 0, || true), 1);
        assert_eq!(camera_result(false, 0, || unreachable!()), 0);
        assert_eq!(camera_result(false, 1, || unreachable!()), 1);
        assert_eq!(camera_result(true, 0, || true), 1);
    }

    #[test]
    fn keeps_native_first_person_and_requires_a_live_view_state_to_force_it() {
        assert_eq!(camera_result(true, 1, || unreachable!()), 1);
        assert_eq!(camera_result(true, 0, || false), 0);
    }
}

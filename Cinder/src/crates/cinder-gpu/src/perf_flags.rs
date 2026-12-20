//! Environment-variable feature flags for GPU CPU-overhead optimizations.
//! Most flags default on. CINDER_OPT_DRAW_BIND is opt-in.

use std::sync::OnceLock;

#[inline]
pub(crate) fn env_bool(cell: &OnceLock<bool>, var: &str, label: &str) -> bool {
    *cell.get_or_init(|| {
        let on = flag_on(std::env::var_os(var).as_deref());
        tracing::info!(on, "perf: {label} ({var})");
        on
    })
}

/// Whether a flag's value leaves its optimization on: unset, or anything but
/// `0` / `off`. The value is trimmed first: `set CINDER_OPT_COPY_BATCH=0 ` in a
/// `.cmd` keeps the space, and the switch must still turn the path off.
fn flag_on(value: Option<&std::ffi::OsStr>) -> bool {
    value
        .and_then(|v| v.to_str())
        .map(str::trim)
        .is_none_or(|v| v != "0" && !v.eq_ignore_ascii_case("off"))
}

#[inline]
pub(crate) fn env_bool_off(cell: &OnceLock<bool>, var: &str, label: &str) -> bool {
    *cell.get_or_init(|| {
        let on = flag_off_default(std::env::var_os(var).as_deref());
        tracing::info!(on, "perf: {label} ({var})");
        on
    })
}

/// Whether a default-off experiment flag is enabled: unset/empty or anything
/// other than trimmed case-insensitive `1` / `on` / `true` leaves it off.
fn flag_off_default(value: Option<&std::ffi::OsStr>) -> bool {
    value
        .and_then(|v| v.to_str())
        .map(str::trim)
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("on") || v.eq_ignore_ascii_case("true"))
}

#[inline]
pub(crate) fn fast_heap_tables() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "CINDER_FAST_HEAP_TABLES", "fast heap table cache")
}

#[inline]
pub(crate) fn opt_copy_batch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "CINDER_OPT_COPY_BATCH", "copy-upload batching & coalescing")
}

#[inline]
pub(crate) fn opt_view_mirror() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "CINDER_OPT_VIEW_MIRROR", "descriptor view mirror fast path")
}

#[inline]
pub(crate) fn opt_list_reuse() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "CINDER_OPT_LIST_REUSE", "command-list reset/recycle fast path")
}

#[inline]
pub(crate) fn opt_release_held() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(
        &ON,
        "CINDER_OPT_RELEASE_HELD",
        "non-blocking release_held + bounded COM reaper",
    )
}

/// Whether to install the title's native fence wait detour on supported builds.
pub fn opt_fence_wait() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "CINDER_OPT_FENCE_WAIT", "title fence wait")
}

#[inline]
pub(crate) fn opt_skip_untouched_lists() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(
        &ON,
        "CINDER_OPT_SKIP_UNTOUCHED_LISTS",
        "skip submitting untouched title command lists",
    )
}

#[inline]
pub(crate) fn opt_sendprep() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool_off(
        &ON,
        "CINDER_OPT_SENDPREP",
        "split large submissions into independent groups",
    )
}

/// Holds every retired host object until every command list live when it was
/// let go has ended (`CINDER_RETIRE_HOLD=1`, default off).
#[inline]
pub(crate) fn retire_hold() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool_off(
        &ON,
        "CINDER_RETIRE_HOLD",
        "hold all retired objects until every live list has run",
    )
}

/// [`retire_hold`] for heap-backed objects whose early release caused AMD
/// page faults (`CINDER_RETIRE_HOLD_HEAPS`; `crate::host::Retiring`): placed
/// textures, alias-pool heaps, host copies of title memory, and ray-tracing
/// structures/slabs. On by default on AMD cards, off elsewhere; `1`/`on` turns
/// it on, `0`/`off` turns it off.
#[inline]
pub(crate) fn retire_hold_heaps() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    if let Some(on) = ON.get() {
        return *on;
    }
    let Some(host) = crate::host::host() else {
        return heaps_hold_asked(std::env::var_os("CINDER_RETIRE_HOLD_HEAPS").as_deref(), false);
    };
    *ON.get_or_init(|| {
        let amd = host.is_amd();
        let on = heaps_hold_asked(std::env::var_os("CINDER_RETIRE_HOLD_HEAPS").as_deref(), amd);
        tracing::info!(
            on,
            amd,
            "perf: placed textures, heaps, host copies and ray tracing structures let go wait for every list live \
             then to have run (CINDER_RETIRE_HOLD_HEAPS)"
        );
        on
    })
}

/// [`retire_hold_heaps`]'s value: `1`/`on` on, `0`/`off` off (trimmed, any
/// case); unset or another word, on for an AMD card.
fn heaps_hold_asked(value: Option<&std::ffi::OsStr>, amd: bool) -> bool {
    match value.and_then(|v| v.to_str()).map(str::trim) {
        Some(v) if v == "1" || v.eq_ignore_ascii_case("on") => true,
        Some(v) if v == "0" || v.eq_ignore_ascii_case("off") => false,
        _ => amd,
    }
}

#[cfg(test)]
mod tests {
    use super::{flag_off_default, flag_on};
    use std::ffi::OsStr;

    #[test]
    fn unset_or_other_values_leave_the_optimization_on() {
        assert!(flag_on(None));
        assert!(flag_on(Some(OsStr::new("1"))));
        assert!(flag_on(Some(OsStr::new("on"))));
        assert!(flag_on(Some(OsStr::new(""))));
    }

    #[test]
    fn zero_or_off_turn_it_off_even_with_spaces() {
        for v in ["0", "off", "OFF", "Off", "0 ", " 0", "off ", "\t0\r\n"] {
            assert!(
                !flag_on(Some(OsStr::new(v))),
                "{v:?} should turn the flag off"
            );
        }
    }

    #[test]
    fn default_off_flag_stays_off_unless_explicitly_enabled() {
        assert!(!flag_off_default(None));
        for v in ["", " ", "0", "off", "OFF", "false", "FALSE", "no", "invalid"] {
            assert!(
                !flag_off_default(Some(OsStr::new(v))),
                "{v:?} should leave default-off flag off"
            );
        }
        for v in ["1", " 1 ", "on", "ON", "On", "true", "TRUE", "\ton\r\n"] {
            assert!(
                flag_off_default(Some(OsStr::new(v))),
                "{v:?} should turn default-off flag on"
            );
        }
    }

    #[test]
    fn heaps_hold_follows_the_card_unless_asked() {
        use super::heaps_hold_asked;
        for amd in [false, true] {
            assert_eq!(heaps_hold_asked(None, amd), amd);
            for v in ["", "yes", "2", "default"] {
                assert_eq!(heaps_hold_asked(Some(OsStr::new(v)), amd), amd, "{v:?}");
            }
            for v in ["1", " on ", "ON", "1\r\n"] {
                assert!(heaps_hold_asked(Some(OsStr::new(v)), amd), "{v:?}");
            }
            for v in ["0", " off", "OFF", "0 "] {
                assert!(!heaps_hold_asked(Some(OsStr::new(v)), amd), "{v:?}");
            }
        }
    }
}

/// Enables draw/descriptor bind fast paths (`CINDER_OPT_DRAW_BIND`, default off).
/// Adapted from `Androtim--MiniVI` (`c021cd18`, GPL-3.0-or-later).
#[inline]
pub(crate) fn opt_draw_bind() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = opt_draw_bind_value(std::env::var_os("CINDER_OPT_DRAW_BIND").as_deref());
        tracing::info!(on, "perf: draw/descriptor bind fast paths (CINDER_OPT_DRAW_BIND)");
        on
    })
}

/// Parses `CINDER_OPT_DRAW_BIND` through the shared switch parser:
/// `1`/`on`/`true`/`yes` enables; `0`/`off`/`false`/`no`, unset, empty,
/// or an unrecognized value (with a warning) keeps it off.
fn opt_draw_bind_value(value: Option<&std::ffi::OsStr>) -> bool {
    let normalized = value
        .and_then(|value| value.to_str())
        .map(str::trim)
        .map(|value| {
            value
                .strip_prefix('"')
                .and_then(|value| value.strip_suffix('"'))
                .unwrap_or(value)
        });
    cinder_core::switch::asked_in(
        "CINDER_OPT_DRAW_BIND",
        normalized.map(std::ffi::OsStr::new),
    )
    .unwrap_or(false)
}


#[cfg(test)]
mod bind_flag_tests {
    use super::flag_on;
    use std::ffi::OsStr;

    #[test]
    fn opt_draw_bind_flag_defaults_off_and_parses_opt_in() {
        use super::opt_draw_bind_value;

        assert!(!opt_draw_bind_value(None));
        for off in ["", " ", "\"\"", "0", " 0 ", "off", "OFF", "false", "no", "\"0\"", "\t0\r\n"] {
            assert!(!opt_draw_bind_value(Some(OsStr::new(off))), "{off:?} should stay off");
        }
        for unknown in ["2", "garbage", "ab"] {
            assert!(
                !opt_draw_bind_value(Some(OsStr::new(unknown))),
                "{unknown:?} should keep default off"
            );
        }
        for on in ["1", " 1 ", "on", "ON", "true", "TRUE", "yes", "YES", "\"1\"", "1\r\n"] {
            assert!(opt_draw_bind_value(Some(OsStr::new(on))), "{on:?} should opt in");
        }
        assert!(flag_on(None));
    }
}

//! Opt-in 2 MiB OS large-page support (`CINDER_LARGE_PAGES=0|auto|1`, compat `LARP_LARGE_PAGES`).
//!
//! Uses pure Win32 FFI (`OpenProcessToken`, `LookupPrivilegeValueW`, `AdjustTokenPrivileges`,
//! `GetLargePageMinimum`, `VirtualAlloc`) with zero extra crate dependencies.
//!
//! Guardrails enforced mechanically:
//! - `MEM_LARGE_PAGES` requires `MEM_RESERVE | MEM_COMMIT` in a single `VirtualAlloc` call,
//!   rounded up to a multiple of `GetLargePageMinimum()` (2 MiB on x86_64).
//! - `MEM_LARGE_PAGES` cannot be combined with `MEM_WRITE_WATCH`, `MEM_RESERVE_PLACEHOLDER`,
//!   or partial `MEM_DECOMMIT`.
//! - `AdjustTokenPrivileges` returns `TRUE` even when the token lacks `SeLockMemoryPrivilege`
//!   and sets `GetLastError()` to `ERROR_NOT_ALL_ASSIGNED` (1300). Both `ok != 0` and
//!   `last_err == 0` are checked, and every allocation falls back seamlessly to 4 KiB pages.

use std::ffi::OsStr;
use std::sync::OnceLock;

/// Environment variable controlling 2 MiB large pages (`0|auto|1`, default `0`).
pub const ENV: &str = "CINDER_LARGE_PAGES";
/// Upstream compatibility alias.
pub const COMPAT_ENV: &str = "LARP_LARGE_PAGES";

/// Standard x86_64 Windows large-page size (2 MiB).
pub const DEFAULT_LARGE_PAGE_BYTES: usize = 2 << 20;

/// Win32 flags.
pub const MEM_COMMIT_FLAG: u32 = 0x0000_1000;
pub const MEM_RESERVE_FLAG: u32 = 0x0000_2000;
pub const MEM_RESERVE_PLACEHOLDER_FLAG: u32 = 0x0004_0000;
pub const MEM_WRITE_WATCH_FLAG: u32 = 0x0020_0000;
pub const MEM_LARGE_PAGES_FLAG: u32 = 0x2000_0000;
pub const ERROR_NOT_ALL_ASSIGNED_CODE: u32 = 1300;

const WORDS: [&str; 9] = ["0", "off", "false", "no", "auto", "1", "on", "true", "yes"];

/// Requested large-page policy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LargePageMode {
    /// Default (`0`): never request `SeLockMemoryPrivilege` or `MEM_LARGE_PAGES`.
    #[default]
    Off,
    /// `auto`: attempt `SeLockMemoryPrivilege` + 2 MiB pages, quietly falling back to 4 KiB.
    Auto,
    /// `1`/`on`: attempt `SeLockMemoryPrivilege` + 2 MiB pages, logging once on fallback to 4 KiB.
    On,
}

/// Parses `CINDER_LARGE_PAGES` (falling back to `LARP_LARGE_PAGES`).
pub fn parse_mode(env_val: Option<&OsStr>) -> LargePageMode {
    let has_non_empty = env_val.is_some_and(|v| !v.to_string_lossy().trim().is_empty());
    if !has_non_empty {
        return LargePageMode::Off;
    }
    match crate::switch::word_in(ENV, env_val, &WORDS) {
        Some("auto") => LargePageMode::Auto,
        Some("1" | "on" | "true" | "yes") => LargePageMode::On,
        Some("0" | "off" | "false" | "no") | None => LargePageMode::Off,
        Some(_) => LargePageMode::Off,
    }
}

/// Result of probing `GetLargePageMinimum()` and enabling `SeLockMemoryPrivilege`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrivilegeProbe {
    pub large_page_min_bytes: usize,
    pub privilege_granted: bool,
    pub last_error: u32,
}

/// Classifies the raw outcome of `AdjustTokenPrivileges` + `GetLastError()` + `GetLargePageMinimum()`.
#[inline]
pub const fn classify_privilege_outcome(
    adjust_ok: bool,
    last_err: u32,
    large_page_min_bytes: usize,
) -> PrivilegeProbe {
    let valid_page_size = large_page_min_bytes >= DEFAULT_LARGE_PAGE_BYTES
        && large_page_min_bytes.is_power_of_two();
    let privilege_granted = adjust_ok && last_err == 0 && valid_page_size;
    PrivilegeProbe {
        large_page_min_bytes,
        privilege_granted,
        last_error: last_err,
    }
}

/// Rounds `bytes` up to a multiple of `large_page_min_bytes`.
#[inline]
pub const fn round_up_large_page(bytes: usize, large_page_min_bytes: usize) -> Option<usize> {
    if bytes == 0
        || large_page_min_bytes < DEFAULT_LARGE_PAGE_BYTES
        || !large_page_min_bytes.is_power_of_two()
    {
        return None;
    }
    bytes.checked_next_multiple_of(large_page_min_bytes)
}

/// Hard Win32 guardrail: whether a `VirtualAlloc` call is legally eligible for `MEM_LARGE_PAGES`.
#[inline]
pub const fn can_use_large_pages_for_virtual_alloc(
    alloc_type: u32,
    partial_decommit: bool,
) -> bool {
    if partial_decommit {
        return false;
    }
    if alloc_type & (MEM_WRITE_WATCH_FLAG | MEM_RESERVE_PLACEHOLDER_FLAG) != 0 {
        return false;
    }
    const NEED: u32 = MEM_RESERVE_FLAG | MEM_COMMIT_FLAG;
    (alloc_type & NEED) == NEED
}

/// Process-wide large-page status initialized once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LargePagesStatus {
    pub mode: LargePageMode,
    pub large_page_min_bytes: usize,
    pub privilege_granted: bool,
    pub last_error: u32,
}

impl LargePagesStatus {
    /// Whether allocations may attempt `MEM_LARGE_PAGES`.
    #[inline]
    pub const fn active(&self) -> bool {
        !matches!(self.mode, LargePageMode::Off) && self.privilege_granted
    }
}

fn current_mode() -> LargePageMode {
    let raw = std::env::var_os(ENV)
        .filter(|v| !v.to_string_lossy().trim().is_empty())
        .or_else(|| {
            std::env::var_os(COMPAT_ENV).filter(|v| !v.to_string_lossy().trim().is_empty())
        });
    parse_mode(raw.as_deref())
}

#[cfg(windows)]
pub fn probe_privilege() -> PrivilegeProbe {
    use core::ffi::c_void;
    const TOKEN_ADJUST_PRIVILEGES: u32 = 0x0020;
    const TOKEN_QUERY: u32 = 0x0008;
    const SE_PRIVILEGE_ENABLED: u32 = 0x0000_0002;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Luid {
        low_part: u32,
        high_part: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct LuidAndAttributes {
        luid: Luid,
        attributes: u32,
    }

    #[repr(C)]
    struct TokenPrivileges {
        privilege_count: u32,
        privileges: [LuidAndAttributes; 1],
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn GetLastError() -> u32;
        fn GetLargePageMinimum() -> usize;
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn OpenProcessToken(
            process_handle: *mut c_void,
            desired_access: u32,
            token_handle: *mut *mut c_void,
        ) -> i32;
        fn LookupPrivilegeValueW(
            system_name: *const u16,
            name: *const u16,
            luid: *mut Luid,
        ) -> i32;
        fn AdjustTokenPrivileges(
            token_handle: *mut c_void,
            disable_all_privileges: i32,
            new_state: *const TokenPrivileges,
            buffer_length: u32,
            previous_state: *mut TokenPrivileges,
            return_length: *mut u32,
        ) -> i32;
    }

    // SAFETY: plain Win32 query with no pointer parameters.
    let min_bytes = unsafe { GetLargePageMinimum() };
    if min_bytes < DEFAULT_LARGE_PAGE_BYTES || !min_bytes.is_power_of_two() {
        return classify_privilege_outcome(false, 0, min_bytes);
    }

    let mut token: *mut c_void = core::ptr::null_mut();
    // SAFETY: current process pseudo-handle; output token closed before return.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token) } == 0
        || token.is_null()
    {
        let err = unsafe { GetLastError() };
        return classify_privilege_outcome(false, err, min_bytes);
    }

    const PRIV_NAME: &[u16] = &[
        b'S' as u16, b'e' as u16, b'L' as u16, b'o' as u16, b'c' as u16, b'k' as u16,
        b'M' as u16, b'e' as u16, b'm' as u16, b'o' as u16, b'r' as u16, b'y' as u16,
        b'P' as u16, b'r' as u16, b'i' as u16, b'v' as u16, b'i' as u16, b'l' as u16,
        b'e' as u16, b'g' as u16, b'e' as u16, 0,
    ];
    let mut luid = Luid { low_part: 0, high_part: 0 };
    // SAFETY: valid token, null-terminated UTF-16 privilege name, writable LUID.
    let lookup_ok = unsafe { LookupPrivilegeValueW(core::ptr::null(), PRIV_NAME.as_ptr(), &mut luid) } != 0;
    let probe = if !lookup_ok {
        let err = unsafe { GetLastError() };
        classify_privilege_outcome(false, err, min_bytes)
    } else {
        let tp = TokenPrivileges {
            privilege_count: 1,
            privileges: [LuidAndAttributes {
                luid,
                attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        // SAFETY: valid token and initialized single-entry TOKEN_PRIVILEGES.
        let adjust_ok = unsafe {
            AdjustTokenPrivileges(
                token,
                0,
                &tp,
                core::mem::size_of::<TokenPrivileges>() as u32,
                core::ptr::null_mut(),
                core::ptr::null_mut(),
            )
        } != 0;
        let err = unsafe { GetLastError() };
        classify_privilege_outcome(adjust_ok, err, min_bytes)
    };
    // SAFETY: opened above.
    unsafe { CloseHandle(token) };
    probe
}

#[cfg(not(windows))]
pub fn probe_privilege() -> PrivilegeProbe {
    PrivilegeProbe {
        large_page_min_bytes: 0,
        privilege_granted: false,
        last_error: 0,
    }
}

/// Initializes and returns the process-wide large-page status.
pub fn status() -> LargePagesStatus {
    static STATUS: OnceLock<LargePagesStatus> = OnceLock::new();
    *STATUS.get_or_init(|| {
        let mode = current_mode();
        if mode == LargePageMode::Off {
            return LargePagesStatus {
                mode,
                large_page_min_bytes: 0,
                privilege_granted: false,
                last_error: 0,
            };
        }
        let probe = probe_privilege();
        if probe.privilege_granted {
            tracing::info!(
                ?mode,
                page_bytes = probe.large_page_min_bytes,
                "large pages: SeLockMemoryPrivilege enabled (2 MiB pages ready)"
            );
        } else if mode == LargePageMode::On {
            tracing::warn!(
                ?mode,
                last_error = probe.last_error,
                page_bytes = probe.large_page_min_bytes,
                "large pages: SeLockMemoryPrivilege unavailable (run Cinder/tools/enable-large-pages.ps1 as Admin and sign out/reboot); falling back to 4 KiB pages"
            );
        } else {
            tracing::info!(
                ?mode,
                last_error = probe.last_error,
                page_bytes = probe.large_page_min_bytes,
                "large pages: auto mode falling back quietly to 4 KiB pages"
            );
        }
        LargePagesStatus {
            mode,
            large_page_min_bytes: probe.large_page_min_bytes,
            privilege_granted: probe.privilege_granted,
            last_error: probe.last_error,
        }
    })
}

/// Convenience check: whether the process has active 2 MiB large pages enabled.
#[inline]
pub fn enabled() -> bool {
    status().active()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_modes_safely() {
        assert_eq!(parse_mode(None), LargePageMode::Off);
        assert_eq!(parse_mode(Some(OsStr::new(""))), LargePageMode::Off);
        assert_eq!(parse_mode(Some(OsStr::new("0"))), LargePageMode::Off);
        assert_eq!(parse_mode(Some(OsStr::new("off"))), LargePageMode::Off);
        assert_eq!(parse_mode(Some(OsStr::new("auto"))), LargePageMode::Auto);
        assert_eq!(parse_mode(Some(OsStr::new("1"))), LargePageMode::On);
        assert_eq!(parse_mode(Some(OsStr::new("on"))), LargePageMode::On);
        assert_eq!(parse_mode(Some(OsStr::new("bogus"))), LargePageMode::Off);
    }

    #[test]
    fn error_not_all_assigned_is_not_granted() {
        let p = classify_privilege_outcome(true, ERROR_NOT_ALL_ASSIGNED_CODE, DEFAULT_LARGE_PAGE_BYTES);
        assert!(!p.privilege_granted);
        let ok = classify_privilege_outcome(true, 0, DEFAULT_LARGE_PAGE_BYTES);
        assert!(ok.privilege_granted);
        let bad_size = classify_privilege_outcome(true, 0, 4096);
        assert!(!bad_size.privilege_granted);
    }

    #[test]
    fn rejects_incompatible_virtual_alloc_flags() {
        let rc = MEM_RESERVE_FLAG | MEM_COMMIT_FLAG;
        assert!(can_use_large_pages_for_virtual_alloc(rc, false));
        assert!(!can_use_large_pages_for_virtual_alloc(rc, true));
        assert!(!can_use_large_pages_for_virtual_alloc(rc | MEM_WRITE_WATCH_FLAG, false));
        assert!(!can_use_large_pages_for_virtual_alloc(rc | MEM_RESERVE_PLACEHOLDER_FLAG, false));
        assert!(!can_use_large_pages_for_virtual_alloc(MEM_RESERVE_FLAG, false));
    }

    #[test]
    fn rounds_up_to_two_mib() {
        assert_eq!(round_up_large_page(0, DEFAULT_LARGE_PAGE_BYTES), None);
        assert_eq!(round_up_large_page(1, DEFAULT_LARGE_PAGE_BYTES), Some(DEFAULT_LARGE_PAGE_BYTES));
        assert_eq!(
            round_up_large_page(DEFAULT_LARGE_PAGE_BYTES, DEFAULT_LARGE_PAGE_BYTES),
            Some(DEFAULT_LARGE_PAGE_BYTES)
        );
        assert_eq!(
            round_up_large_page(DEFAULT_LARGE_PAGE_BYTES + 1, DEFAULT_LARGE_PAGE_BYTES),
            Some(DEFAULT_LARGE_PAGE_BYTES * 2)
        );
    }
}

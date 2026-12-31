//! Logical processor count helpers for scheduling defaults.

use std::sync::OnceLock;

/// Logical processors available to the process (defaults to 8 if the host
/// does not report one).
pub fn logical() -> usize {
    static COUNT: OnceLock<usize> = OnceLock::new();
    *COUNT.get_or_init(|| available(8))
}

/// Whether this machine has 12 logical processors or fewer (6-core SMT and
/// smaller), where background workers and extra recording threads contend
/// directly with the title's own threads.
pub fn small() -> bool {
    logical() <= 12
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_count_is_positive() {
        assert!(logical() >= 1);
    }
}

/// A Windows job may narrow affinity even when available_parallelism
/// reports the whole group. A mask cannot describe multiple groups.
fn capped(n: usize, groups: u16, process: usize, system: usize) -> usize {
    if groups == 1 && process != 0 && process != system && process & !system == 0 {
        n.min(process.count_ones() as usize)
    } else {
        n
    }
}

pub fn available(fallback: usize) -> usize {
    let n = std::thread::available_parallelism().map_or(fallback, |v| v.get());
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetActiveProcessorGroupCount() -> u16;
            fn GetCurrentProcess() -> *mut std::ffi::c_void;
            fn GetProcessAffinityMask(process: *mut std::ffi::c_void, mask: *mut usize, system: *mut usize) -> i32;
        }
        let (mut mask, mut system) = (0, 0);
        // SAFETY: current process pseudo-handle, two writable pointer-sized masks.
        unsafe {
            if GetActiveProcessorGroupCount() == 1 && GetProcessAffinityMask(GetCurrentProcess(), &mut mask, &mut system) != 0 {
                return capped(n, 1, mask, system);
            }
        }
    }
    n
}

#[test]
fn only_explicit_single_group_limits_apply() {
    assert_eq!(capped(12, 1, 0x555, 0xfff), 6);
    assert_eq!(capped(4, 1, 0x555, 0xfff), 4);
    for (groups, mask) in [(2, 3), (1, 0), (1, 0xfff), (1, 0x1000)] {
        assert_eq!(capped(12, groups, mask, 0xfff), 12);
    }
}

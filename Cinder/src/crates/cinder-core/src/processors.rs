//! Logical processor count helpers for scheduling defaults.

use std::sync::OnceLock;

/// Logical processors available to the process (defaults to 8 if the host
/// does not report one).
pub fn logical() -> usize {
    static COUNT: OnceLock<usize> = OnceLock::new();
    *COUNT.get_or_init(|| std::thread::available_parallelism().map_or(8, |n| n.get()))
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

//! Expiry of idle mappings. Only keys and charges live here. The registry owns
//! the actual tiles until it queues a NULL mapping and retires them.

use std::collections::{BTreeMap, VecDeque};

const IDLE_US: u64 = 2_000_000;
const MAX_IDLE_US: u64 = 8_000_000;
// At most 2,048 entries even for single-tile structure chunks.
const MAX_BYTES: u64 = 128 << 20;

pub(super) fn has_room(budget: u64, used: u64, target: u64) -> bool {
    used < target && budget.saturating_sub(used) >= 2 << 30
}

/// Last release time, unique buffer id, chunk index. The time is never
/// refreshed by a submission, only by a real use and subsequent release.
type Key = (u64, u64, u32);

pub(super) struct Idle {
    normal: VecDeque<Key>,
    extended: BTreeMap<Key, u64>,
    bytes: u64,
}

impl Idle {
    pub(super) const fn new() -> Self {
        Self {
            normal: VecDeque::new(),
            extended: BTreeMap::new(),
            bytes: 0,
        }
    }

    pub(super) fn push(&mut self, key: Key) {
        self.normal.push_back(key);
    }

    pub(super) fn is_empty(&self) -> bool {
        self.normal.is_empty() && self.extended.is_empty()
    }

    /// Reacquisition or destruction refunds any extension immediately.
    /// Normal FIFO records are validated lazily against Chunk::idle_at as before.
    pub(super) fn cancel(&mut self, key: Key) {
        if let Some(bytes) = self.extended.remove(&key) {
            self.bytes -= bytes;
        }
    }

    /// Drain expired extensions first. Under pressure drain all extensions,
    /// preserving the original two-second grace for newer idle mappings.
    #[cfg(test)]
    pub(super) fn next_due(&mut self, now: u64, retain: bool) -> Option<Key> {
        self.due(now, retain, false)
    }

    pub(super) fn due(&mut self, now: u64, retain: bool, over_budget: bool) -> Option<Key> {
        if let Some((&key, _)) = self.extended.first_key_value()
            && (!retain || now.saturating_sub(key.0) >= MAX_IDLE_US)
        {
            self.cancel(key);
            return Some(key);
        }
        let &(at, ..) = self.normal.front()?;
        let grace = if over_budget { 500_000 } else { IDLE_US };
        if now.saturating_sub(at) < grace {
            return None;
        }
        self.normal.pop_front()
    }

    /// Called only after the registry rechecks the mapping, users and idle stamp.
    pub(super) fn extend(&mut self, key: Key, now: u64, bytes: u64) -> bool {
        if now.saturating_sub(key.0) >= MAX_IDLE_US {
            return false;
        }
        // A release, reacquisition and second release can share a microsecond.
        if self.extended.contains_key(&key) {
            return true;
        }
        if bytes > MAX_BYTES - self.bytes {
            return false;
        }
        self.extended.insert(key, bytes);
        self.bytes += bytes;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sustained_local_pressure_only_shortens_the_idle_grace() {
        let mut idle = Idle::new();
        idle.push((100, 1, 1));
        assert_eq!(idle.due(500099, false, true), None);
        assert_eq!(idle.due(500100, false, false), None);
        assert_eq!(idle.due(500100, false, true), Some((100, 1, 1)));
    }

    #[test]
    fn requires_two_gib_of_effective_headroom_and_no_target_pressure() {
        let gib = 1 << 30;
        assert!(has_room(8 * gib, 6 * gib, 7 * gib));
        assert!(!has_room(8 * gib, 6 * gib + 1, 7 * gib));
        assert!(!has_room(8 * gib, 6 * gib, 6 * gib));
        assert!(!has_room(0, 0, 0));
        assert!(!has_room(1, u64::MAX, 1));
    }

    #[test]
    fn default_and_pressure_preserve_normal_grace_but_flush_extensions() {
        let mut idle = Idle::new();
        let old = (0, 1, 2);
        let new = (IDLE_US, 1, 3);
        idle.push(old);
        idle.push(new);
        assert_eq!(idle.next_due(IDLE_US - 1, false), None);
        assert_eq!(idle.next_due(IDLE_US, true), Some(old));
        assert!(idle.extend(old, IDLE_US, 4 << 20));
        assert_eq!(idle.next_due(IDLE_US, true), None);
        assert_eq!(idle.next_due(IDLE_US, false), Some(old));
        assert_eq!(idle.bytes, 0);
        assert_eq!(idle.next_due(IDLE_US, false), None);
        assert_eq!(idle.next_due(2 * IDLE_US, false), Some(new));
        assert!(idle.is_empty());
    }

    #[test]
    fn deadline_runs_from_release_even_after_a_submission_gap() {
        let mut idle = Idle::new();
        let key = (10, 2, 4);
        let end = key.0 + MAX_IDLE_US;
        assert!(idle.extend(key, end - 1, 1 << 20));
        assert!(!idle.is_empty());
        assert_eq!(idle.next_due(end - 1, true), None);
        assert_eq!(idle.next_due(end, true), Some(key));
        assert!(!idle.extend(key, end, 1 << 20));
        assert!(idle.is_empty());
    }

    #[test]
    fn cap_and_cancellation_are_exact_across_buffers_chunks_and_reuse() {
        let mut idle = Idle::new();
        let key = (0, 1, 2);
        let other = (0, 2, 2);
        let tile = 64 << 10;
        assert!(idle.extend(key, IDLE_US, MAX_BYTES - tile));
        assert!(idle.extend(other, IDLE_US, tile));
        assert!(idle.extend(other, IDLE_US, tile));
        idle.cancel((0, 1, 3));
        idle.cancel((1, 1, 2));
        assert!(!idle.extend((0, 1, 3), IDLE_US, tile));
        idle.cancel(key);
        idle.cancel(key);
        assert_eq!(idle.bytes, tile);
        let reused = (IDLE_US, 1, 2);
        assert!(idle.extend(reused, 2 * IDLE_US, MAX_BYTES - tile));
        assert_eq!(idle.next_due(MAX_IDLE_US, true), Some(other));
        assert_eq!(idle.next_due(MAX_IDLE_US, true), None);
        idle.cancel(reused);
        assert!(idle.is_empty());
        assert_eq!(idle.bytes, 0);
    }
}

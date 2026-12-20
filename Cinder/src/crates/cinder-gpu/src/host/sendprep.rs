//! Group-wise submission pipelining (`sendprep`, PR #3326, gated behind
//! default-off `CINDER_OPT_SENDPREP`): splits a large late submission's command
//! lists at safe closed prefix boundaries so an independent first group reaches
//! the host GPU queue while the CPU prepares the next group in parallel.
//!
//! Planning and all groups execute under a single `host.submitted` lock hold so
//! no other submission path (`drain_held`, `execute_own`, `watch_values`, or the
//! other queue) can interleave between groups or invalidate the `LINE` snapshot.
//!
//! A cut between `lists[..j]` and `lists[j..]` fails closed unless both prefix
//! and suffix are proven independent:
//! - No `at_close`, `Step::Run`, address arithmetic overflow, or duplicate list
//!   pointers in either side;
//! - No title buffer copy (`Step::Copy`) in the suffix overlapping any
//!   `watch::PAGE`-aligned range read by the prefix;
//! - No read in the suffix (`Fill`, `HostRead`, `Copy`, `Exact`, `open_uses`,
//!   or widened `Refresh` envelopes) overlapping any `watch::PAGE`-aligned write
//!   (`GpuWrite`, title `backs`, `readbacks`, BOP `writes`, or in-flight card
//!   copies) produced by the prefix, with same-copy `Refresh` distinguished via
//!   `touches_other` unless widened across a prefix `GpuWrite`;
//! - No non-carded `Shadow` refreshed/exact-read in both the prefix and suffix.

use crate::object::This;

/// Number of target groups for a large submission (2 groups -> single cut at 50%
/// weight, balancing CPU/GPU overlap against per-group pre-submission overhead).
const PARTS: usize = 2;
/// Minimum total submission weight before splitting is worthwhile.
const MIN_WEIGHT: u64 = 96;
/// Host lists in flight from which a submission is sent whole: the card has
/// that much to run before it gets here, so handing it the first group early
/// cannot keep it busy, and planning the cut is work on top.
const SPLIT_IN_FLIGHT_MAX: usize = 32;
/// Maximum failed cut checks before sending the remainder as one group.
const MAX_TRIES: usize = 4;

const K_REFRESH: u8 = 0;
const K_COPY: u8 = 1;
const K_FILL: u8 = 2;
const K_HOST: u8 = 3;

/// Aligns `[from, to)` outward to `crate::watch::PAGE` (64 KiB) boundaries,
/// returning `None` on overflow or inverted bounds.
#[inline]
fn page_align(from: usize, to: usize) -> Option<(usize, usize)> {
    if from > to {
        return None;
    }
    let page = crate::watch::PAGE;
    let mask = page - 1;
    let a = from & !mask;
    let b = to.checked_add(mask)? & !mask;
    Some((a, b.max(a)))
}

#[inline]
fn span_page_align(addr: usize, len: usize) -> Option<(usize, usize)> {
    let end = addr.checked_add(len)?;
    page_align(addr, end)
}

#[derive(Default)]
struct Summary {
    weight: u64,
    /// Present if this list cannot safely participate in a split submission.
    unsafe_list: bool,
    /// What its steps read: `(copy_ptr for Refresh/Exact else 0, from, to, kind)` (page-aligned).
    reads: Vec<(usize, usize, usize, u8)>,
    /// What it writes for later preparation to see: `(owner_copy_ptr else 0, from, to)` (page-aligned).
    writes: Vec<(usize, usize, usize)>,
    /// Title memory ranges its buffer copies write: `(from, to)` (page-aligned).
    title_writes: Vec<(usize, usize)>,
    /// Non-carded `Shadow` pointers refreshed/read in this list.
    non_carded_refreshes: Vec<usize>,
}

fn summary(
    hosts: &[&super::HostList],
    line: Option<(&[(usize, usize)], &[(usize, usize, usize)])>,
) -> Summary {
    use super::Step;
    let mut s = Summary::default();
    for h in hosts {
        let d = h.deferred();
        s.weight = s.weight.saturating_add(1);
        if !d.at_close.is_empty() {
            s.unsafe_list = true;
            return s;
        }
        for step in &d.copies {
            s.weight = s.weight.saturating_add(1);
            match step {
                &Step::Copy(dst, src, len, _) => {
                    s.weight = s.weight.saturating_add((len >> 16) as u64);
                    let Some((sa, sb)) = span_page_align(src, len) else {
                        s.unsafe_list = true;
                        return s;
                    };
                    let Some((da, db)) = span_page_align(dst, len) else {
                        s.unsafe_list = true;
                        return s;
                    };
                    s.reads.push((0, sa, sb, K_COPY));
                    s.reads.push((0, da, db, K_COPY));
                    s.title_writes.push((da, db));
                    let src_end = src + len;
                    let dst_end = dst + len;
                    if let Some((w, _)) = line
                        && (super::touches(w, src, src_end) || super::touches(w, dst, dst_end))
                    {
                        s.writes.push((0, da, db));
                    }
                }
                &Step::Fill(_, src, len, _) => {
                    s.weight = s.weight.saturating_add((len >> 16) as u64);
                    let Some((sa, sb)) = span_page_align(src, len) else {
                        s.unsafe_list = true;
                        return s;
                    };
                    s.reads.push((0, sa, sb, K_FILL));
                }
                &Step::HostRead(src, len, _) => {
                    let Some((sa, sb)) = span_page_align(src, len) else {
                        s.unsafe_list = true;
                        return s;
                    };
                    s.reads.push((0, sa, sb, K_HOST));
                }
                Step::Refresh(copy, address, len, _) | Step::Exact(copy, address, len, _) => {
                    let Some((pa, pb)) = span_page_align(*address, *len) else {
                        s.unsafe_list = true;
                        return s;
                    };
                    let (from, to) = (*address, *address + *len);
                    let mine = std::sync::Arc::as_ptr(copy) as usize;
                    let exact = matches!(step, Step::Exact(..));
                    s.reads.push((mine, pa, pb, if exact { K_HOST } else { K_REFRESH }));
                    if !copy.carded() && !s.non_carded_refreshes.contains(&mine) {
                        s.non_carded_refreshes.push(mine);
                    }
                    if !exact
                        && let Some((w, by)) = line
                        && super::touches_other(w, by, mine, from, to)
                    {
                        for &(o, a, b) in by.iter().filter(|&&(o, a, b)| o != mine && a < to && from < b) {
                            let Some((oa, ob)) = page_align(a.max(from), b.min(to)) else {
                                s.unsafe_list = true;
                                return s;
                            };
                            s.writes.push((o, oa, ob));
                        }
                    }
                }
                Step::GpuWrite(copy, address, len) => {
                    let Some((wa, wb)) = span_page_align(*address, *len) else {
                        s.unsafe_list = true;
                        return s;
                    };
                    s.writes.push((std::sync::Arc::as_ptr(copy) as usize, wa, wb));
                }
                Step::Run(_) => {
                    s.unsafe_list = true;
                    return s;
                }
                Step::Host(_) => {}
            }
        }
        for &(_, at, [row, rows, pitch]) in &d.backs {
            if row > 0 && rows > 0 {
                let Some(span) = rows
                    .checked_sub(1)
                    .and_then(|r| r.checked_mul(pitch))
                    .and_then(|v| v.checked_add(row))
                else {
                    s.unsafe_list = true;
                    return s;
                };
                let Some((ba, bb)) = span_page_align(at, span) else {
                    s.unsafe_list = true;
                    return s;
                };
                s.writes.push((0, ba, bb));
            }
        }
        for rb in &d.readbacks {
            for &(from, to) in &rb.ranges {
                let Some((ra, rb_end)) = page_align(from, to) else {
                    s.unsafe_list = true;
                    return s;
                };
                s.writes.push((0, ra, rb_end));
            }
        }
        for &(at, _, bytes) in &d.writes {
            let Some((wa, wb)) = span_page_align(at, bytes) else {
                s.unsafe_list = true;
                return s;
            };
            s.writes.push((0, wa, wb));
        }
        for obj in &d.open_uses {
            let Some((ua, ub)) = span_page_align(obj.start, obj.len) else {
                s.unsafe_list = true;
                return s;
            };
            s.reads.push((0, ua, ub, K_HOST));
        }
    }
    s
}

#[derive(Default)]
struct Prefix {
    written: Vec<(usize, usize)>,
    by_copy: Vec<(usize, usize, usize)>,
    read: Vec<(usize, usize)>,
    non_carded_refreshes: Vec<usize>,
}

impl Prefix {
    fn take(&mut self, s: &Summary) {
        super::join_ranges(&mut self.written, s.writes.iter().map(|&(_, a, b)| (a, b)));
        super::join_copy_ranges(&mut self.by_copy, s.writes.iter().copied());
        super::join_ranges(&mut self.read, s.reads.iter().map(|&(_, a, b, _)| (a, b)));
        for &copy in &s.non_carded_refreshes {
            if !self.non_carded_refreshes.contains(&copy) {
                self.non_carded_refreshes.push(copy);
            }
        }
    }
}

/// Whether `[from, to)` of `copy` overlaps a prefix write belonging to `copy`
/// itself.
fn touches_same(by_copy: &[(usize, usize, usize)], copy: usize, from: usize, to: usize) -> bool {
    copy != 0
        && from < to
        && by_copy
            .iter()
            .any(|&(owner, a, b)| owner == copy && a < to && b > from)
}

/// Returns `true` if `rest` is closed against `p` (safe to cut before `rest`).
fn is_cut_safe(p: &Prefix, rest: &[Summary]) -> bool {
    if rest.iter().any(|s| s.unsafe_list) {
        return false;
    }
    if !p.non_carded_refreshes.is_empty()
        && rest
            .iter()
            .flat_map(|s| s.non_carded_refreshes.iter())
            .any(|copy| p.non_carded_refreshes.contains(copy))
    {
        return false;
    }
    if rest
        .iter()
        .flat_map(|s| s.title_writes.iter())
        .any(|&(a, b)| super::touches(&p.read, a, b))
    {
        return false;
    }
    if p.written.is_empty() {
        return true;
    }
    // Page-aligned per-shadow refresh envelopes across the suffix (`(copy, min, max, count)`),
    // matching `Batch::add`'s `[min(from), max(to)]` widening.
    let mut envelopes: Vec<(usize, usize, usize, usize)> = Vec::new();
    for s in rest {
        for &(copy, a, b, kind) in &s.reads {
            if kind == K_REFRESH {
                if let Some(entry) = envelopes.iter_mut().find(|e| e.0 == copy) {
                    entry.1 = entry.1.min(a);
                    entry.2 = entry.2.max(b);
                    entry.3 += 1;
                } else {
                    envelopes.push((copy, a, b, 1));
                }
            }
        }
    }
    for &(copy, ea, eb, count) in &envelopes {
        if super::touches_other(&p.written, &p.by_copy, copy, ea, eb) {
            return false;
        }
        if count > 1 && touches_same(&p.by_copy, copy, ea, eb) {
            return false;
        }
    }
    for s in rest {
        for &(_, a, b, kind) in &s.reads {
            if kind != K_REFRESH && super::touches(&p.written, a, b) {
                return false;
            }
        }
    }
    true
}

/// Computes group boundaries `[0, ..., sums.len()]` for `sums`.
fn plan_bounds(sums: &[Summary]) -> Vec<usize> {
    let n = sums.len();
    if n < 2 || sums.iter().any(|s| s.unsafe_list) {
        return vec![0, n];
    }
    let total: u64 = sums.iter().fold(0u64, |acc, s| acc.saturating_add(s.weight));
    if total < MIN_WEIGHT {
        return vec![0, n];
    }
    let targets: [u64; PARTS - 1] = [total >> 1];
    let mut bounds = vec![0];
    let mut t = 0;
    let mut weight = 0u64;
    let mut prefix = Prefix::default();
    let mut tries = 0;
    for j in 1..n {
        weight = weight.saturating_add(sums[j - 1].weight);
        prefix.take(&sums[j - 1]);
        if t >= targets.len() {
            break;
        }
        if weight < targets[t] {
            continue;
        }
        if is_cut_safe(&prefix, &sums[j..]) {
            bounds.push(j);
            while t < targets.len() && weight >= targets[t] {
                t += 1;
            }
        } else {
            tries += 1;
            if tries >= MAX_TRIES {
                break;
            }
        }
    }
    bounds.push(n);
    bounds
}

/// Diagnostic-only count of submissions sent whole for [`SPLIT_IN_FLIGHT_MAX`],
/// since the last report.
#[cfg(feature = "diagnostics")]
static SENT_WHOLE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// [`SENT_WHOLE`], taken for the report.
#[cfg(feature = "diagnostics")]
pub(super) fn take_sent_whole() -> u64 {
    SENT_WHOLE.swap(0, std::sync::atomic::Ordering::Relaxed)
}

#[cfg(not(feature = "diagnostics"))]
pub(super) fn take_sent_whole() -> u64 {
    0
}

/// Whether planning a cut is worth it with `in_flight` host lists ahead of
/// the submission: not asked when the card has plenty to run.
fn worth_planning(in_flight: usize) -> bool {
    if in_flight >= SPLIT_IN_FLIGHT_MAX {
        #[cfg(feature = "diagnostics")]
        SENT_WHOLE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        return false;
    }
    true
}

/// Whether the host lists `hosts` together reach `MIN_WEIGHT`: no further
/// list is asked for once they do. The collected views are reused for the
/// summary pass, avoiding a second allocation and traversal.
fn reaches_min_weight(hosts: &[Vec<&super::HostList>]) -> bool {
    let mut weight = 0u64;
    for group in hosts {
        for h in group {
            let d = h.deferred();
            if !d.at_close.is_empty() {
                return false;
            }
            weight = weight.saturating_add(1).saturating_add(d.copies.len() as u64);
            if weight >= MIN_WEIGHT {
                return true;
            }
            for step in &d.copies {
                match step {
                    &super::Step::Copy(_, _, len, _) | &super::Step::Fill(_, _, len, _) => {
                        weight = weight.saturating_add((len >> 16) as u64);
                        if weight >= MIN_WEIGHT {
                            return true;
                        }
                    }
                    super::Step::Run(_) => return false,
                    _ => {}
                }
            }
        }
    }
    false
}

/// Splits `lists` into safe closed groups when worthwhile and sends each group
/// atomically under a single `host.submitted` lock hold via `execute_late_locked`.
pub(crate) fn execute(host: &super::Host, lists: &[This], queue: usize) {
    host.send_late(|submitted, called, locked| {
        execute_locked(host, submitted, lists, queue, called, locked)
    });
}

fn execute_locked(
    host: &super::Host,
    submitted: &mut [u64; 2],
    lists: &[This],
    queue: usize,
    called: std::time::Instant,
    locked: std::time::Instant,
) -> Vec<super::LateAccounting> {
    let n = lists.len();
    if n < 2
        || (1..n).any(|i| !lists[i].is_null() && lists[..i].contains(&lists[i]))
        || !worth_planning(super::in_flight_lists())
    {
        let (taken, order) = crate::list::detach(lists);
        return host
            .execute_late_locked(submitted, taken, order, queue, [0; 2], locked - called, locked)
            .into_iter()
            .collect();
    }
    let hosts: Vec<Vec<&super::HostList>> = lists.iter().map(|&l| crate::list::host_lists_of(l)).collect();
    if !reaches_min_weight(&hosts) {
        drop(hosts);
        let (taken, order) = crate::list::detach(lists);
        return host
            .execute_late_locked(submitted, taken, order, queue, [0; 2], locked - called, locked)
            .into_iter()
            .collect();
    }
    let (written, by_copy) = {
        let line = super::line();
        (line.written.clone(), line.by_copy.clone())
    };
    let sums: Vec<Summary> = hosts
        .iter()
        .map(|h| summary(h, Some((&written, &by_copy))))
        .collect();
    // End shared borrows of guest command lists before `detach` takes `&mut List`.
    drop(hosts);
    let bounds = plan_bounds(&sums);
    let mut accounts = Vec::with_capacity(bounds.len().saturating_sub(1));
    for (idx, pair) in bounds.windows(2).enumerate() {
        let (wait, acquired) = if idx == 0 {
            (locked - called, locked)
        } else {
            (std::time::Duration::ZERO, std::time::Instant::now())
        };
        let (taken, order) = crate::list::detach(&lists[pair[0]..pair[1]]);
        if let Some(acc) =
            host.execute_late_locked(submitted, taken, order, queue, [0; 2], wait, acquired)
        {
            accounts.push(acc);
        }
    }
    accounts
}

#[cfg(test)]
mod tests {
    use super::{
        K_COPY, K_HOST, K_REFRESH, SPLIT_IN_FLIGHT_MAX, Summary, page_align, plan_bounds, span_page_align, worth_planning,
    };

    #[test]
    fn a_card_with_enough_to_run_gets_the_submission_whole_without_planning() {
        for in_flight in [SPLIT_IN_FLIGHT_MAX, SPLIT_IN_FLIGHT_MAX + 1, usize::MAX] {
            assert!(!worth_planning(in_flight));
        }
    }

    #[test]
    fn below_the_limit_planning_remains_worthwhile() {
        for in_flight in [0, SPLIT_IN_FLIGHT_MAX - 1] {
            assert!(worth_planning(in_flight));
        }
    }

    #[test]
    fn splits_independent_heavy_lists_into_groups() {
        let sums: Vec<Summary> = (0..8)
            .map(|_| Summary {
                weight: 20,
                ..Default::default()
            })
            .collect();
        assert_eq!(plan_bounds(&sums), vec![0, 4, 8]);
    }

    #[test]
    fn refuses_cut_when_prefix_or_suffix_is_unsafe_or_aliases() {
        for bad_idx in [0usize, 7usize] {
            let mut sums: Vec<Summary> = (0..8)
                .map(|_| Summary {
                    weight: 20,
                    ..Default::default()
                })
                .collect();
            sums[bad_idx].unsafe_list = true;
            assert_eq!(plan_bounds(&sums), vec![0, 8]);
        }

        // Suffix title write overlapping prefix read on same 64 KiB page blocks cut.
        let mut sums2: Vec<Summary> = (0..4)
            .map(|_| Summary {
                weight: 32,
                ..Default::default()
            })
            .collect();
        let (ra, rb) = page_align(0x10_0000, 0x10_0100).unwrap();
        let (wa, wb) = page_align(0x10_8000, 0x10_8100).unwrap();
        sums2[0].reads.push((0, ra, rb, K_COPY));
        sums2[3].title_writes.push((wa, wb));
        assert_eq!(plan_bounds(&sums2), vec![0, 4]);

        // Suffix refresh of another copy overlapping prefix GPU write blocks cut;
        // same-copy refresh allows cut; Exact (K_HOST) overlapping prefix write blocks cut.
        let mut sums3: Vec<Summary> = (0..4)
            .map(|_| Summary {
                weight: 32,
                ..Default::default()
            })
            .collect();
        sums3[0].writes.push((0xAAA, 0x40000, 0x50000));
        sums3[3].reads.push((0xBBB, 0x40000, 0x50000, K_REFRESH));
        assert_eq!(plan_bounds(&sums3), vec![0, 4]);

        sums3[3].reads[0].0 = 0xAAA;
        assert_eq!(plan_bounds(&sums3), vec![0, 2, 4]);

        sums3[3].reads[0].3 = K_HOST;
        assert_eq!(plan_bounds(&sums3), vec![0, 4]);

        // Non-carded shadow refreshed in both prefix and suffix blocks cut (WAR).
        let mut sums4: Vec<Summary> = (0..4)
            .map(|_| Summary {
                weight: 32,
                ..Default::default()
            })
            .collect();
        sums4[0].non_carded_refreshes.push(0xCCC);
        sums4[3].non_carded_refreshes.push(0xCCC);
        assert_eq!(plan_bounds(&sums4), vec![0, 4]);
    }

    #[test]
    fn refuses_cut_when_disjoint_suffix_refreshes_envelope_covers_prefix_write() {
        let mut sums: Vec<Summary> = (0..3)
            .map(|_| Summary {
                weight: 32,
                ..Default::default()
            })
            .collect();
        sums[0].writes.push((0xAAA, 0x40000, 0x50000));
        sums[1].reads.push((0xAAA, 0x30000, 0x31000, K_REFRESH));
        sums[2].reads.push((0xAAA, 0x30000, 0x31000, K_REFRESH));
        sums[2].reads.push((0xAAA, 0x60000, 0x61000, K_REFRESH));

        let mut p1 = super::Prefix::default();
        p1.take(&sums[0]);
        assert!(!super::is_cut_safe(&p1, &sums[1..]));
        p1.take(&sums[1]);
        assert!(!super::is_cut_safe(&p1, &sums[2..]));
        assert_eq!(plan_bounds(&sums), vec![0, 3]);

        // Cross-copy envelope case
        let mut cross: Vec<Summary> = (0..2)
            .map(|_| Summary {
                weight: 64,
                ..Default::default()
            })
            .collect();
        cross[0].writes.push((0xAAA, 0x40000, 0x50000));
        cross[1].reads.push((0xBBB, 0x30000, 0x31000, K_REFRESH));
        cross[1].reads.push((0xBBB, 0x60000, 0x61000, K_REFRESH));
        assert_eq!(plan_bounds(&cross), vec![0, 2]);
    }

    #[test]
    fn overflow_and_empty_fail_closed() {
        assert_eq!(plan_bounds(&[]), vec![0, 0]);
        assert_eq!(
            plan_bounds(&[Summary {
                weight: 200,
                ..Default::default()
            }]),
            vec![0, 1]
        );
        assert_eq!(span_page_align(usize::MAX - 8, 64), None);
        assert_eq!(page_align(20, 10), None);
    }
}

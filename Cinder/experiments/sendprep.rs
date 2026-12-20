//! Offline-only submission-split decider mirroring `queue::submit_cut`,
//! `host::execute_late`, and `host::submit` invariants (#3326).
//! Never touches the live queue or `Larp/src`.

use std::collections::HashSet;

const PAGE: usize = 65536; // crate::watch::PAGE (64 KiB)
const PARTS: usize = 2;
const MIN_WEIGHT: u64 = 96;
const MAX_TRIES: usize = 4;

const K_REFRESH: u8 = 0;
const K_COPY: u8 = 1;
const K_FILL: u8 = 2;
const K_HOST: u8 = 3;

#[derive(Clone, Debug)]
pub enum StepKind {
    Copy { dst: usize, src: usize, len: usize },
    Fill { src: usize, len: usize },
    HostRead { src: usize, len: usize },
    Refresh { copy: usize, address: usize, len: usize, carded: bool },
    Exact { copy: usize, address: usize, len: usize, carded: bool },
    GpuWrite { copy: usize, address: usize, len: usize },
    Run,
    Host,
    Unknown,
}

#[derive(Clone, Debug, Default)]
pub struct ListRecord {
    pub id: usize,
    pub repeated_or_released: bool,
    pub has_at_close: bool,
    pub unknown: bool,
    pub steps: Vec<StepKind>,
    /// Texture readbacks `(target_address, row_bytes, rows, pitch)`.
    pub backs: Vec<(usize, usize, usize, usize)>,
    /// Readback object writes `(address, bytes)`.
    pub readbacks: Vec<(usize, usize)>,
    /// Bottom-of-pipe writes `(address, bytes)`.
    pub bop_writes: Vec<(usize, usize)>,
    /// Open write-lock buffer object reads `(address, bytes)`.
    pub open_uses: Vec<(usize, usize)>,
}

#[derive(Clone, Debug, Default)]
pub struct LineSnapshot {
    pub written: Vec<(usize, usize)>,
    pub by_copy: Vec<(usize, usize, usize)>,
}

fn page_align(from: usize, to: usize) -> Option<(usize, usize)> {
    if from > to {
        return None;
    }
    let mask = PAGE - 1;
    let a = from & !mask;
    let b = to.checked_add(mask)? & !mask;
    Some((a, b.max(a)))
}

fn span_page_align(addr: usize, len: usize) -> Option<(usize, usize)> {
    let end = addr.checked_add(len)?;
    page_align(addr, end)
}

fn join_ranges(to: &mut Vec<(usize, usize)>, ranges: impl IntoIterator<Item = (usize, usize)>) {
    to.extend(ranges.into_iter().filter(|&(a, b)| a < b));
    if to.len() < 2 {
        return;
    }
    to.sort_unstable_by_key(|&(a, b)| (a, b));
    let mut write = 0usize;
    for read in 1..to.len() {
        let (a, b) = to[read];
        if a <= to[write].1 {
            to[write].1 = to[write].1.max(b);
        } else {
            write += 1;
            to[write] = (a, b);
        }
    }
    to.truncate(write + 1);
}

fn join_copy_ranges(to: &mut Vec<(usize, usize, usize)>, ranges: impl IntoIterator<Item = (usize, usize, usize)>) {
    to.extend(ranges.into_iter().filter(|&(_, a, b)| a < b));
    if to.len() < 2 {
        return;
    }
    to.sort_unstable_by_key(|&(owner, a, b)| (owner, a, b));
    let mut write = 0usize;
    for read in 1..to.len() {
        let (owner, a, b) = to[read];
        if owner == to[write].0 && a <= to[write].2 {
            to[write].2 = to[write].2.max(b);
        } else {
            write += 1;
            to[write] = (owner, a, b);
        }
    }
    to.truncate(write + 1);
}

fn touches(written: &[(usize, usize)], from: usize, to: usize) -> bool {
    if from >= to || written.is_empty() {
        return false;
    }
    let at = written.partition_point(|&(a, _)| a < to);
    at > 0 && written[at - 1].1 > from
}

fn touches_other(written: &[(usize, usize)], by_copy: &[(usize, usize, usize)], copy: usize, from: usize, to: usize) -> bool {
    if copy == 0 {
        return touches(written, from, to);
    }
    from < to && by_copy.iter().any(|&(owner, a, b)| owner != copy && a < to && b > from)
}

fn touches_same(by_copy: &[(usize, usize, usize)], copy: usize, from: usize, to: usize) -> bool {
    copy != 0 && from < to && by_copy.iter().any(|&(owner, a, b)| owner == copy && a < to && b > from)
}

#[derive(Default)]
struct Summary {
    weight: u64,
    unsafe_list: bool,
    reads: Vec<(usize, usize, usize, u8)>,
    writes: Vec<(usize, usize, usize)>,
    title_writes: Vec<(usize, usize)>,
    non_carded_refreshes: Vec<usize>,
}

fn summarize(list: &ListRecord, line: &LineSnapshot) -> Summary {
    let mut s = Summary {
        weight: 1,
        unsafe_list: list.repeated_or_released || list.has_at_close || list.unknown,
        ..Default::default()
    };
    if s.unsafe_list {
        return s;
    }
    for step in &list.steps {
        s.weight = s.weight.saturating_add(1);
        match step {
            StepKind::Copy { dst, src, len } => {
                s.weight = s.weight.saturating_add((*len >> 16) as u64);
                let Some((sa, sb)) = span_page_align(*src, *len) else {
                    s.unsafe_list = true;
                    return s;
                };
                let Some((da, db)) = span_page_align(*dst, *len) else {
                    s.unsafe_list = true;
                    return s;
                };
                s.reads.push((0, sa, sb, K_COPY));
                s.reads.push((0, da, db, K_COPY));
                s.title_writes.push((da, db));
                let src_end = src + len;
                let dst_end = dst + len;
                if touches(&line.written, *src, src_end) || touches(&line.written, *dst, dst_end) {
                    s.writes.push((0, da, db));
                }
            }
            StepKind::Fill { src, len } => {
                s.weight = s.weight.saturating_add((*len >> 16) as u64);
                let Some((sa, sb)) = span_page_align(*src, *len) else {
                    s.unsafe_list = true;
                    return s;
                };
                s.reads.push((0, sa, sb, K_FILL));
            }
            StepKind::HostRead { src, len } => {
                let Some((sa, sb)) = span_page_align(*src, *len) else {
                    s.unsafe_list = true;
                    return s;
                };
                s.reads.push((0, sa, sb, K_HOST));
            }
            StepKind::Refresh { copy, address, len, carded }
            | StepKind::Exact { copy, address, len, carded } => {
                if *copy == 0 {
                    s.unsafe_list = true;
                    return s;
                }
                let Some((pa, pb)) = span_page_align(*address, *len) else {
                    s.unsafe_list = true;
                    return s;
                };
                let (from, to) = (*address, *address + *len);
                let exact = matches!(step, StepKind::Exact { .. });
                s.reads.push((*copy, pa, pb, if exact { K_HOST } else { K_REFRESH }));
                if !*carded && !s.non_carded_refreshes.contains(copy) {
                    s.non_carded_refreshes.push(*copy);
                }
                if !exact && touches_other(&line.written, &line.by_copy, *copy, from, to) {
                    for &(o, a, b) in line.by_copy.iter().filter(|&&(o, a, b)| o != *copy && a < to && from < b) {
                        if let Some((oa, ob)) = page_align(a.max(from), b.min(to)) {
                            s.writes.push((o, oa, ob));
                        } else {
                            s.unsafe_list = true;
                            return s;
                        }
                    }
                }
            }
            StepKind::GpuWrite { copy, address, len } => {
                if *copy == 0 {
                    s.unsafe_list = true;
                    return s;
                }
                let Some((wa, wb)) = span_page_align(*address, *len) else {
                    s.unsafe_list = true;
                    return s;
                };
                s.writes.push((*copy, wa, wb));
            }
            StepKind::Run | StepKind::Unknown => {
                s.unsafe_list = true;
                return s;
            }
            StepKind::Host => {}
        }
    }
    for &(at, row, rows, pitch) in &list.backs {
        if row > 0 && rows > 0 {
            let Some(span) = rows.checked_sub(1).and_then(|r| r.checked_mul(pitch)).and_then(|v| v.checked_add(row)) else {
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
    for &(at, len) in &list.readbacks {
        let Some((ra, rb)) = span_page_align(at, len) else {
            s.unsafe_list = true;
            return s;
        };
        s.writes.push((0, ra, rb));
    }
    for &(at, len) in &list.bop_writes {
        let Some((wa, wb)) = span_page_align(at, len) else {
            s.unsafe_list = true;
            return s;
        };
        s.writes.push((0, wa, wb));
    }
    for &(at, len) in &list.open_uses {
        let Some((ua, ub)) = span_page_align(at, len) else {
            s.unsafe_list = true;
            return s;
        };
        s.reads.push((0, ua, ub, K_HOST));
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
        join_ranges(&mut self.written, s.writes.iter().map(|&(_, a, b)| (a, b)));
        join_copy_ranges(&mut self.by_copy, s.writes.iter().copied());
        join_ranges(&mut self.read, s.reads.iter().map(|&(_, a, b, _)| (a, b)));
        for &copy in &s.non_carded_refreshes {
            if !self.non_carded_refreshes.contains(&copy) {
                self.non_carded_refreshes.push(copy);
            }
        }
    }
}

fn is_cut_safe(p: &Prefix, rest: &[Summary]) -> bool {
    if rest.iter().any(|s| s.unsafe_list) {
        return false;
    }
    if !p.non_carded_refreshes.is_empty()
        && rest.iter().flat_map(|s| s.non_carded_refreshes.iter()).any(|c| p.non_carded_refreshes.contains(c))
    {
        return false;
    }
    if rest.iter().flat_map(|s| s.title_writes.iter()).any(|&(a, b)| touches(&p.read, a, b)) {
        return false;
    }
    if p.written.is_empty() {
        return true;
    }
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
        if touches_other(&p.written, &p.by_copy, copy, ea, eb) {
            return false;
        }
        if count > 1 && touches_same(&p.by_copy, copy, ea, eb) {
            return false;
        }
    }
    for s in rest {
        for &(_, a, b, kind) in &s.reads {
            if kind != K_REFRESH && touches(&p.written, a, b) {
                return false;
            }
        }
    }
    true
}

/// Offline-only split boundary decider. Returns group bounds `[0, ..., lists.len()]`
/// (empty vec if `lists` is empty). Fails closed to a single whole batch `[0, n]`
/// whenever independence across the cut cannot be proven.
pub fn plan_cuts(lists: &[ListRecord], line: &LineSnapshot) -> Vec<usize> {
    let n = lists.len();
    if n == 0 {
        return Vec::new();
    }
    if n < 2 {
        return vec![0, n];
    }
    let mut seen_ids = HashSet::with_capacity(n);
    for l in lists {
        if l.id == 0 || !seen_ids.insert(l.id) {
            return vec![0, n];
        }
    }
    let sums: Vec<Summary> = lists.iter().map(|l| summarize(l, line)).collect();
    if sums.iter().any(|s| s.unsafe_list) {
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
        if t >= targets.len() || weight < targets[t] {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn heavy_list(id: usize, extra_steps: usize) -> ListRecord {
        ListRecord {
            id,
            steps: vec![StepKind::Host; extra_steps],
            ..Default::default()
        }
    }

    #[test]
    fn independent_heavy_lists_split_at_half_weight() {
        let lists: Vec<_> = (1..=8).map(|i| heavy_list(i, 19)).collect();
        assert_eq!(plan_cuts(&lists, &LineSnapshot::default()), vec![0, 4, 8]);
    }

    #[test]
    fn cross_group_reads_writes_and_same_page_aliasing_refuse_cut() {
        // Suffix title copy writes inside same 64 KiB watch::PAGE as prefix read.
        let mut lists = vec![
            ListRecord {
                id: 1,
                steps: vec![StepKind::Fill { src: 0x10_0000, len: 0x100 }],
                ..Default::default()
            },
            heavy_list(2, 48),
            heavy_list(3, 48),
            ListRecord {
                id: 4,
                steps: vec![StepKind::Copy { dst: 0x10_8000, src: 0x20_0000, len: 0x100 }],
                ..Default::default()
            },
        ];
        assert_eq!(plan_cuts(&lists, &LineSnapshot::default()), vec![0, 4]);

        // Disjoint bytes in suffix Refresh envelope spanning prefix GpuWrite must refuse cut.
        lists[0] = ListRecord {
            id: 1,
            steps: vec![StepKind::GpuWrite { copy: 0xAAA, address: 0x40000, len: 0x10000 }],
            ..Default::default()
        };
        lists[3] = ListRecord {
            id: 4,
            steps: vec![
                StepKind::Refresh { copy: 0xAAA, address: 0x30000, len: 0x1000, carded: true },
                StepKind::Refresh { copy: 0xAAA, address: 0x60000, len: 0x1000, carded: true },
            ],
            ..Default::default()
        };
        assert_eq!(plan_cuts(&lists, &LineSnapshot::default()), vec![0, 4]);

        // Suffix Exact refresh touching prefix GpuWrite must refuse cut.
        lists[3].steps = vec![StepKind::Exact { copy: 0xAAA, address: 0x41000, len: 0x100, carded: true }];
        assert_eq!(plan_cuts(&lists, &LineSnapshot::default()), vec![0, 4]);

        // Suffix Fill reading prefix GpuWrite must refuse cut.
        lists[3].steps = vec![StepKind::Fill { src: 0x41000, len: 0x100 }];
        assert_eq!(plan_cuts(&lists, &LineSnapshot::default()), vec![0, 4]);
    }

    #[test]
    fn other_copy_writes_and_non_carded_war_refuse_cut() {
        let mut lists = vec![
            ListRecord {
                id: 1,
                steps: vec![StepKind::GpuWrite { copy: 0xAAA, address: 0x40000, len: 0x10000 }],
                ..Default::default()
            },
            heavy_list(2, 48),
            heavy_list(3, 48),
            ListRecord {
                id: 4,
                steps: vec![StepKind::Refresh { copy: 0xBBB, address: 0x42000, len: 0x1000, carded: true }],
                ..Default::default()
            },
        ];
        assert_eq!(plan_cuts(&lists, &LineSnapshot::default()), vec![0, 4]);

        // Same carded copy allows cut.
        lists[3].steps = vec![StepKind::Refresh { copy: 0xAAA, address: 0x42000, len: 0x1000, carded: true }];
        assert_eq!(plan_cuts(&lists, &LineSnapshot::default()), vec![0, 2, 4]);

        // Non-carded shadow refreshed in both prefix and suffix blocks cut (WAR).
        lists[0].steps = vec![StepKind::Refresh { copy: 0xCCC, address: 0x80000, len: 0x1000, carded: false }];
        lists[3].steps = vec![StepKind::Refresh { copy: 0xCCC, address: 0x90000, len: 0x1000, carded: false }];
        assert_eq!(plan_cuts(&lists, &LineSnapshot::default()), vec![0, 4]);
    }

    #[test]
    fn run_readbacks_and_bop_writes_refuse_cut() {
        // Step::Run in either prefix or suffix keeps whole batch.
        for run_idx in [0usize, 3usize] {
            let mut lists = vec![heavy_list(1, 48), heavy_list(2, 48), heavy_list(3, 48), heavy_list(4, 48)];
            lists[run_idx].steps.push(StepKind::Run);
            assert_eq!(plan_cuts(&lists, &LineSnapshot::default()), vec![0, 4]);
        }

        // Texture readback (backs) in prefix vs HostRead in suffix.
        let mut lists = vec![
            ListRecord { id: 1, backs: vec![(0x50_0000, 256, 4, 256)], ..Default::default() },
            heavy_list(2, 48),
            heavy_list(3, 48),
            ListRecord { id: 4, steps: vec![StepKind::HostRead { src: 0x50_0200, len: 64 }], ..Default::default() },
        ];
        assert_eq!(plan_cuts(&lists, &LineSnapshot::default()), vec![0, 4]);

        // Buffer readback in prefix vs Fill in suffix.
        lists[0] = ListRecord { id: 1, readbacks: vec![(0x60_0000, 512)], ..Default::default() };
        lists[3] = ListRecord { id: 4, steps: vec![StepKind::Fill { src: 0x60_0100, len: 64 }], ..Default::default() };
        assert_eq!(plan_cuts(&lists, &LineSnapshot::default()), vec![0, 4]);

        // BOP write in prefix vs open_uses in suffix.
        lists[0] = ListRecord { id: 1, bop_writes: vec![(0x70_0000, 8)], ..Default::default() };
        lists[3] = ListRecord { id: 4, open_uses: vec![(0x70_0000, 64)], ..Default::default() };
        assert_eq!(plan_cuts(&lists, &LineSnapshot::default()), vec![0, 4]);
    }

    #[test]
    fn unknown_ranges_overflow_at_close_and_empty_lists() {
        assert!(plan_cuts(&[], &LineSnapshot::default()).is_empty());
        assert_eq!(plan_cuts(&[heavy_list(1, 200)], &LineSnapshot::default()), vec![0, 1]);

        let base = vec![heavy_list(1, 48), heavy_list(2, 48), heavy_list(3, 48), heavy_list(4, 48)];

        // Unknown step / unknown flag / at_close / zero copy ptr / overflow all fail closed.
        for mutate in [
            Box::new(|l: &mut ListRecord| l.unknown = true) as Box<dyn Fn(&mut ListRecord)>,
            Box::new(|l: &mut ListRecord| l.has_at_close = true),
            Box::new(|l: &mut ListRecord| l.steps.push(StepKind::Unknown)),
            Box::new(|l: &mut ListRecord| l.steps.push(StepKind::HostRead { src: usize::MAX - 8, len: 64 })),
            Box::new(|l: &mut ListRecord| l.backs.push((0x1000, 64, usize::MAX, 64))),
        ] {
            let mut bad = base.clone();
            mutate(&mut bad[2]);
            assert_eq!(plan_cuts(&bad, &LineSnapshot::default()), vec![0, 4]);
        }

        // Empty-step lists mixed with heavy lists remain safe to group.
        let mut mixed = vec![
            heavy_list(1, 0),
            heavy_list(2, 50),
            heavy_list(3, 50),
            heavy_list(4, 0),
        ];
        assert_eq!(plan_cuts(&mixed, &LineSnapshot::default()), vec![0, 2, 4]);
        mixed[3].steps.push(StepKind::Copy { dst: 0x1000, src: 0x2000, len: 64 });
        assert_eq!(plan_cuts(&mixed, &LineSnapshot::default()), vec![0, 2, 4]);
    }

    #[test]
    fn resource_recycling_invariant_across_split_groups() {
        // Duplicate IDs or repeated/released lists must refuse split so detach/recycle stays single-group.
        let dup = vec![heavy_list(1, 48), heavy_list(2, 48), heavy_list(1, 48), heavy_list(4, 48)];
        assert_eq!(plan_cuts(&dup, &LineSnapshot::default()), vec![0, 4]);

        let mut rel = vec![heavy_list(1, 48), heavy_list(2, 48), heavy_list(3, 48), heavy_list(4, 48)];
        rel[1].repeated_or_released = true;
        assert_eq!(plan_cuts(&rel, &LineSnapshot::default()), vec![0, 4]);

        // Across any valid split, simulating detach -> submit -> recycle touches each list once and only once.
        let lists: Vec<_> = (10..=17).map(|i| heavy_list(i, 20)).collect();
        let bounds = plan_cuts(&lists, &LineSnapshot::default());
        assert_eq!(bounds, vec![0, 4, 8]);

        let mut live: HashMap<usize, bool> = lists.iter().map(|l| (l.id, true)).collect();
        let mut recycled = HashMap::new();
        for pair in bounds.windows(2) {
            let slice = &lists[pair[0]..pair[1]];
            for l in slice {
                assert_eq!(live.get(&l.id), Some(&true), "use after recycle or missing list {}", l.id);
                *recycled.entry(l.id).or_insert(0usize) += 1;
                live.insert(l.id, false);
            }
        }
        assert_eq!(recycled.len(), lists.len());
        assert!(recycled.values().all(|&c| c == 1));
        assert!(live.values().all(|&alive| !alive));
    }
}

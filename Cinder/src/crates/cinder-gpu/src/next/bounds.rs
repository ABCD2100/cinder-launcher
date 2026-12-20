//! CARD-only shadow decisions. Never reject, clip, alter or reorder a command.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

#[derive(Clone, Copy)]
pub(crate) enum Check {
    SameResource,
    SameRegion,
    EmptyClear,
    Resolve,
    Arguments,
    Count,
    RtGrant,
    RtSpan,
    RtFallback,
}

const LABELS: [&str; 9] = [
    "self_copy", "same_region", "empty_clear", "resolve", "arguments", "count", "rt_grant", "rt_span", "rt_fallback",
];
static SEEN: [AtomicU64; LABELS.len()] = [const { AtomicU64::new(0) }; LABELS.len()];
static FLAGGED: [AtomicU64; LABELS.len()] = [const { AtomicU64::new(0) }; LABELS.len()];

pub(crate) fn enabled() -> bool {
    super::capture() && crate::cardzones::times()
}

pub(crate) fn observe(check: Check, suspect: bool) {
    let k = check as usize;
    SEEN[k].fetch_add(1, Relaxed);
    if suspect {
        FLAGGED[k].fetch_add(1, Relaxed);
    }
}

// Cumulative, so an update concurrent with the report can only slip by a
// sample. Load the numerator before its denominator.
pub(crate) fn report(frames: f64) {
    if !enabled() { return; }
    let pairs = LABELS.iter().enumerate().map(|(i, key)| {
        let n = FLAGGED[i].load(Relaxed);
        let calls = SEEN[i].load(Relaxed);
        format!("{key}={n}/{calls}")
    }).collect::<Vec<_>>().join(" ");
    tracing::info!("next boundaries: frames={frames:.0} {pairs}");
}

pub(crate) fn overlaps(src: Option<[u32;6]>, at: [u32;3]) -> bool {
    let Some(b) = src else { return true };
    (0..3).any(|i| b[i]>=b[3+i]) ||
        (0..3).all(|i| {
            let length = b[i+3]-b[i];
            u64::from(at[i])+u64::from(length)>u64::from(b[i]) && at[i]<b[i+3]
        })
}

pub(crate) fn fits(base: u64, size: u64, offset: u64, count: u64, stride: u64, align: u64) -> bool {
    offset.is_multiple_of(align) && count.checked_mul(stride).and_then(|n| offset.checked_add(n))
        .is_some_and(|end| end<=size && base.checked_add(end).is_some())
}

pub(crate) fn arguments(kind: u32, stride: u32, count: u32, base: u64, width: u64, offset: u64) -> bool {
    let min = match kind {
        0 => 16,
        1 => 20,
        2 | 10 | 105 => 12,
        _ => return false,
    };
    count>0 && stride>=min && stride.is_multiple_of(4) &&
        fits(base,width,offset,u64::from(count),u64::from(stride),4)
}

pub(crate) fn writes(updating: bool, standing: Option<u64>, full: u64) -> u64 {
    if updating { standing.unwrap_or(full) } else { full }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_box_adjacent_different_plane_and_degenerate_cases() {
        let src=Some([5,5,5,10,10,10]);
        assert!(overlaps(None,[100;3]));
        assert!(overlaps(src,[9;3]));
        assert!(!overlaps(src,[5,10,5]));
        assert!(!overlaps(src,[5,5,0]));
        assert!(!overlaps(src,[u32::MAX,5,5]));
        assert!(overlaps(Some([1,2,3,1,4,5]),[9;3]));
    }
    #[test]
    fn exact_last_record_and_padding_do_not_wrap() {
        for (kind,n) in [(0,16),(1,20),(2,12),(10,12),(105,12)] {
            assert!(arguments(kind,n,2,0,64,4));
            assert!(!arguments(kind,n-4,1,0,64,0));
            assert!(!arguments(kind,n+1,1,0,64,0));
            assert!(!arguments(kind,n,0,0,64,0));
            assert!(arguments(kind,32,2,16,68,4));
            assert!(!arguments(kind,32,2,16,67,4));
            assert!(!arguments(kind,32,2,u64::MAX-60,68,4));
        }
        assert!(!arguments(9,32,1,0,64,0));
        assert!(fits(0,96,8,1,88,8));
        assert!(!fits(0,96,9,1,8,8));
        assert!(!fits(0,u64::MAX,0,u64::MAX,88,8));
        assert!(!fits(0,u64::MAX,u64::MAX-7,1,8,8));
        assert!(fits(0,8,4,1,4,4));
        assert!(!fits(0,7,4,1,4,4));
    }
    #[test]
    fn incompatible_rebuild_can_outgrow_a_compacted_grant_without_outgrowing_a_tile() {
        let (grant,span,full)=(42112,65536,64896);
        assert_eq!(writes(true,Some(grant),full),grant);
        assert_eq!(writes(true,None,full),full);
        let size=writes(false,Some(grant),full);
        assert!(size>grant && size<=span);
        assert!(size>grant.min(span));
    }
}

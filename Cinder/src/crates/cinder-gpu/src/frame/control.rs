//! Optional policy for the existing clock. Only frame::wait sleeps.
use super::{FLIP, ORIGIN};
use crate::outputrate::{self, Refresh};
use std::sync::{
    LazyLock, Mutex,
    atomic::{AtomicU64, Ordering},
};
use std::time::{Duration, Instant};
static VRR: LazyLock<bool> = LazyLock::new(|| enabled("CINDER_AUTO_VRR"));
static EARLY: LazyLock<bool> = LazyLock::new(|| enabled("CINDER_FG_CAP_LOW_LATENCY"));
static EXTERNAL: LazyLock<bool> = LazyLock::new(|| enabled("CINDER_EXTERNAL_PACING"));
static HOOK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn external() -> bool {
    *EXTERNAL || HOOK.load(Ordering::Acquire)
}
pub(crate) fn note_rtss() {
    HOOK.store(true, Ordering::Release);
}
fn enabled(k: &str) -> bool {
    cinder_core::switch::asked(k) == Some(true)
}
static PERIOD: AtomicU64 = AtomicU64::new(0);
static SCREEN: AtomicU64 = AtomicU64::new(u64::MAX);

fn ceiling(rate: Option<Refresh>) -> Option<u64> {
    let r = rate?;
    let hz = r.num as f64 / r.den as f64;
    if !(24.0..=1000.0).contains(&hz) {
        return None;
    }
    // 2% headroom, at least 2 Hz. Round the interval up.
    Some((1e9 / (hz - (hz * 0.02).max(2.0))).ceil() as u64)
}
#[derive(Default)]
struct Stable(Option<(usize, u64, u64)>);
impl Stable {
    fn sample(&mut self, window: usize, rev: u64, rate: Option<Refresh>) -> u64 {
        let next = ceiling(rate).map(|ns| (window, rev, ns));
        if std::mem::replace(&mut self.0, next) == next {
            next.map_or(0, |v| v.2)
        } else {
            0
        }
    }
}
pub(crate) fn observe(hwnd: usize) {
    if !*VRR {
        return;
    }
    static LAST: Mutex<Stable> = Mutex::new(Stable(None));
    let rev = outputrate::revision();
    let rate = if hwnd != 0 && !external() {
        outputrate::exact_refresh(hwnd)
    } else {
        None
    };
    let ns = LAST
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .sample(hwnd, rev, rate);
    PERIOD.store(ns, Ordering::Release);
    SCREEN.store(rev, Ordering::Release);
}
fn floor(cap: u32, ns: u64, ratio: Option<u32>, external: bool) -> Duration {
    if cap == 0 || external {
        return Duration::ZERO;
    }
    Duration::from_nanos(ns.saturating_mul(u64::from(ratio.unwrap_or(0))))
}
pub(super) fn refresh_clock() -> bool {
    *VRR
}
pub(super) fn period(cap: u32) -> Duration {
    if !refresh_clock() || external() || SCREEN.load(Ordering::Acquire) != outputrate::revision() {
        return Duration::ZERO;
    }
    floor(
        cap,
        PERIOD.load(Ordering::Acquire),
        crate::dlssfg::manual_ratio(),
        false,
    )
}
pub(crate) fn engaged() -> bool {
    let cap = super::CAP.load(Ordering::Relaxed);
    cap > 0 && period(cap) > super::paced(Duration::ZERO, cap)
}

#[derive(Default)]
struct Handoff(Option<(u64, u32, Instant, Duration)>, u64, bool);
impl Handoff {
    fn schedule(
        &mut self,
        kind: u32,
        generation: u64,
        ratio: Option<u32>,
        now: Instant,
        interval: Duration,
        delay: Duration,
        advance: bool,
    ) -> Duration {
        let Some(ratio) = ratio.filter(|&r| r >= 2) else {
            self.0 = None;
            return delay;
        };
        if !advance {
            return delay;
        }
        if kind == FLIP {
            if self.0.take().is_some() || delay > interval {
                return delay;
            }
            self.0 = Some((generation, ratio, now, delay));
            return Duration::ZERO;
        }
        // Merge with the origin deadline, never add a second sleep. Only
        // credit useful work up to half a period between the events.
        if kind == ORIGIN
            && let Some((generation0, ratio0, start, due)) = self.0.take()
        {
            let age = now.saturating_duration_since(start);
            if (generation, ratio) == (generation0, ratio0) && age < interval {
                return delay.max(due.saturating_sub(age.min(interval / 2)));
            }
        }
        delay
    }
}
pub(super) fn handoff(
    kind: u32,
    generation: u64,
    now: Instant,
    interval: Duration,
    delay: Duration,
    advance: bool,
    blocking: bool,
) -> Duration {
    if !*EARLY {
        return delay;
    }
    static STATE: Mutex<Handoff> = Mutex::new(Handoff(None, 0, false));
    // Do not move a cap into a nonblocking token poll. Wait for evidence
    // of a blocking origin in this mode before transferring the first flip.
    let eligible =
        super::CAP.load(Ordering::Relaxed) > 0 && !external() && !crate::reflex::owns_pacing();
    let ratio = eligible.then(crate::dlssfg::manual_ratio).flatten();
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let epoch = crate::dlssfg::manual_epoch();
    if epoch != state.1 {
        *state = Handoff(None, epoch, false);
    }
    if ratio.unwrap_or(0) < 2 {
        state.2 = false;
    } else if kind == ORIGIN && advance {
        state.2 = blocking;
    }
    if !state.2 {
        state.0 = None;
        return delay;
    }
    state.schedule(kind, generation, ratio, now, interval, delay, advance)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_refresh_fixed_ratio_and_lower_cap() {
        let mut s = Stable::default();
        for (num, den) in [(60000, 1001), (60, 1), (120000, 1001), (144, 1), (165, 1)] {
            let r = Some(Refresh { num, den });
            assert_eq!(s.sample(1, 1, r), 0);
            let ns = s.sample(1, 1, r);
            let hz = num as f64 / den as f64;
            assert!((hz - (hz * 0.02).max(2.0) - 1e9 / ns as f64).abs() < 0.001);
            assert_eq!(floor(90, ns, Some(3), false).as_nanos(), 3 * ns as u128);
            assert_eq!(floor(0, ns, Some(1), false), Duration::ZERO);
            assert_eq!(floor(60, ns, None, false), Duration::ZERO);
            assert_eq!(floor(60, ns, Some(2), true), Duration::ZERO);
            assert_eq!(
                super::super::paced(Duration::ZERO, 20).max(floor(20, ns, Some(1), false)),
                Duration::from_millis(50)
            );
            assert_eq!(s.sample(1, 2, r), 0);
            assert_eq!(s.sample(2, 2, r), 0);
            assert_eq!(s.sample(2, 2, None), 0);
        }
        assert_eq!(ceiling(Some(Refresh { num: 60, den: 0 })), None);
    }
    #[test]
    fn one_wait_no_stale_credit() {
        let mut s = Handoff::default();
        let t = Instant::now();
        let ms = Duration::from_millis;
        for (age, delay, expected) in [(0, 0, 18), (15, 0, 8), (2, 17, 17), (21, 0, 0)] {
            assert_eq!(s.schedule(FLIP, 1, Some(3), t, ms(20), ms(18), true), ms(0));
            assert_eq!(
                s.schedule(ORIGIN, 1, Some(3), t + ms(age), ms(20), ms(delay), true),
                ms(expected)
            );
            assert_eq!(
                s.schedule(ORIGIN, 1, Some(3), t, ms(20), ms(0), true),
                ms(0)
            );
        }
        for (generation, ratio) in [(1, None), (2, Some(3)), (1, Some(2)), (1, Some(1))] {
            s.schedule(FLIP, 1, Some(3), t, ms(20), ms(18), true);
            assert_eq!(
                s.schedule(ORIGIN, generation, ratio, t, ms(20), ms(1), true),
                ms(1)
            );
        }
    }
}

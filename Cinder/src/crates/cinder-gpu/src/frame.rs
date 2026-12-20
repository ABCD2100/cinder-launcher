//! Frame pacing: the title sets a frame interval and waits for each frame
//! to begin. Event clocks start together and share an interval, but a missed
//! blocking wait can shift one clock. The token is the frame number. Each kind
//! (origin, vblank, flip) happens once per tick, so two waits for the same
//! kind never end on the same tick: the title polls the origin
//! with "token on time-out" (starting its next frame at once) and is paced
//! by a blocking wait for the flip before each present.
//!
//! shortcut: event offsets are ignored (every event is at the tick); tie
//! the clock to presentation if a title paces by them.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::object::{HRESULT, S_FALSE, S_OK, This};

/// What a wait returns when its time is up first.
const TIMEOUT: HRESULT = S_FALSE;
/// The frame-origin event: the one that starts frames and makes tokens.
const ORIGIN: u32 = 0;
/// Make the frame's token even if the wait times out (the title starts the
/// frame early).
const TOKEN_ON_TIMEOUT: u32 = 2;
const SIXTIETH: Duration = Duration::from_micros(16_667);
/// Final spin-wait margin before a frame-wait deadline (`1.5 ms`), absorbing
/// Windows `sleep()` timer overshoot (~0.5–1.5 ms) for smooth 30/40/60 FPS cap
/// frame pacing.
const SPIN_MARGIN: Duration = Duration::from_micros(1500);

/// Splits a wait duration into `(coarse_sleep, spin_tail)`: sleeps up to
/// [`SPIN_MARGIN`] before the deadline and spins the remaining tail.
fn sleep_spin_split(wait: Duration) -> (Duration, Duration) {
    if wait.is_zero() {
        return (Duration::ZERO, Duration::ZERO);
    }
    if wait > SPIN_MARGIN {
        (wait - SPIN_MARGIN, SPIN_MARGIN)
    } else {
        (Duration::ZERO, wait)
    }
}

// Absolute deadlines and event phases from VODKA 0e53bc94fb / d6d5bbf942 / 218c354300.
/// Measure actual blocking against the original target, including coarse overshoot.
fn wait_until(
    deadline: Instant,
    mut now: impl FnMut() -> Instant,
    sleep: impl FnOnce(Duration),
) -> (Duration, Duration) {
    let began = now();
    let (coarse, _) = sleep_spin_split(deadline.saturating_duration_since(began));
    if !coarse.is_zero() {
        sleep(coarse);
    }
    let mut end = began;
    if end < deadline {
        end = now();
        while end < deadline {
            std::hint::spin_loop();
            end = now();
        }
    }
    (
        end.saturating_duration_since(began),
        end.saturating_duration_since(deadline),
    )
}

#[cfg(test)]
fn sleep_then_spin_until(deadline: Instant) {
    wait_until(deadline, Instant::now, std::thread::sleep);
}

/// Hybrid sleep + `SPIN_MARGIN` spin tail wait; returns immediately when
/// `wait` is zero.
#[cfg(test)]
fn sleep_then_spin(wait: Duration) {
    if wait.is_zero() {
        return;
    }
    if let Some(deadline) = Instant::now().checked_add(wait) {
        sleep_then_spin_until(deadline);
    }
}

#[derive(Clone, Copy)]
struct Clock {
    start: Instant,
    /// The tick number at `start` (ticks go on across interval changes).
    first: u64,
}

/// All events share the effective cap. Each event tracks its own phase.
struct Timer {
    interval: Duration,
    clocks: [Clock; LAST.len()],
}

impl Timer {
    fn new(start: Instant, interval: Duration, first: u64) -> Self {
        Self {
            interval,
            clocks: [Clock { start, first }; LAST.len()],
        }
    }
}

static CLOCK: Mutex<Option<Timer>> = Mutex::new(None);
static FRAME: AtomicU64 = AtomicU64::new(0);
/// When the last frame began, for even pacing ([`even_pacing`]).
static LAST_BEGIN: Mutex<Option<Instant>> = Mutex::new(None);

/// `CINDER_EVEN_PACING=1`: frames begin at least one interval apart, never
/// sooner to catch up (see [`wait`]). Off unless set. (Zelbrad/VIda-LARP 6426a77.)
fn even_pacing() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("CINDER_EVEN_PACING").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("frame pacing: even (a frame begins at least one interval after the last, never sooner to catch up)");
        }
        on
    })
}

fn clock() -> std::sync::MutexGuard<'static, Option<Timer>> {
    CLOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// The title's frame-rate cap as its settings last had it, in frames a
/// second (0: none seen, or no cap), and the interval the title last asked
/// for. Both are read and written only with the clock locked, so that a
/// change of one is never overwritten by what was computed before it.
static CAP: AtomicU32 = AtomicU32::new(0);
static ASKED_NS: AtomicU64 = AtomicU64::new(SIXTIETH.as_nanos() as u64);

/// The interval to pace by: the cap's where there is one, else `asked`.
/// After a change of the cap in a run, the title goes on asking for the
/// interval it had (#3556).
fn paced(asked: Duration, cap: u32) -> Duration {
    match cap {
        0 => asked,
        fps => Duration::from_nanos(1_000_000_000 / u64::from(fps)),
    }
}

/// [`paced`] with what is kept; the caller holds the clock's lock.
fn current_interval() -> Duration {
    let asked = Duration::from_nanos(ASKED_NS.load(Ordering::Relaxed));
    paced(asked, CAP.load(Ordering::Relaxed))
}

/// The title's settings are about to be applied with this cap.
pub fn set_cap(fps: u32) {
    let mut clock = clock();
    if CAP.swap(fps, Ordering::Relaxed) == fps {
        return;
    }
    if let Some(c) = clock.as_mut() {
        let interval = current_interval();
        tracing::info!(?interval, "frame interval: the title's new cap");
        restart(c, interval);
    }
}

/// Repeated title requests (including stale requests under a user cap)
/// must not move the phase of any event.
fn restart(timer: &mut Timer, interval: Duration) {
    if timer.interval != interval {
        let first = LAST
            .iter()
            .map(|t| t.load(Ordering::Relaxed))
            .max()
            .unwrap_or(0);
        *timer = Timer::new(Instant::now(), interval, first);
    }
}

fn timer_at(clock: &mut Option<Timer>, now: Instant) -> &mut Timer {
    clock.get_or_insert_with(|| Timer::new(now, current_interval(), 0))
}

/// Device method: a frame every `length` microseconds. The period is how
/// many intervals a frame may take to reach the display (pipeline depth),
/// not part of the rate.
pub(crate) extern "system" fn set_interval(
    _: This,
    _output: This,
    length: u32,
    _period: u32,
    _flags: u32,
) -> HRESULT {
    let interval = match length {
        0 => SIXTIETH,
        us => Duration::from_micros(u64::from(us)),
    };
    tracing::info!(?interval, "frame interval: asked by the title");
    let mut clock = clock();
    ASKED_NS.store(interval.as_nanos() as u64, Ordering::Relaxed);
    let interval = current_interval();
    restart(timer_at(&mut clock, Instant::now()), interval);
    S_OK
}

/// Device method: events are scheduled at every tick.
pub(crate) extern "system" fn schedule(
    _: This,
    _kind: u32,
    _offset: u32,
    _list: *const u8,
    _flags: u32,
) -> HRESULT {
    S_OK
}

/// Frames begun so far (frame waits that ended).
pub fn current() -> u64 {
    FRAME.load(Ordering::Relaxed)
}

/// Per event kind (origin, vblank, flip and later kinds): the last tick a
/// wait for it ended on.
static LAST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn parse_flip_rebase(value: Option<&str>) -> bool {
    !value.is_some_and(|v| {
        let v = v.trim();
        v == "0"
            || v.eq_ignore_ascii_case("off")
            || v.eq_ignore_ascii_case("false")
            || v.eq_ignore_ascii_case("no")
    })
}

fn flip_rebase() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| parse_flip_rebase(std::env::var("CINDER_FLIP_REBASE").ok().as_deref()))
}

fn parse_catch_up(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

fn catch_up() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        let enabled = parse_catch_up(std::env::var("CINDER_FRAME_CATCH_UP").ok().as_deref());
        if enabled {
            tracing::info!(
                "frame pacing: CINDER_FRAME_CATCH_UP=1, short waits can take the latest missed tick"
            );
        }
        enabled
    })
}

#[derive(Clone, Copy)]
struct Pacing {
    replay: bool,
    rebase: bool,
    catch_up: bool,
}

#[derive(Debug)]
struct Plan {
    tick: u64,
    poll: bool,
    hr: HRESULT,
    target: Duration,
    planned: Duration,
}

fn next_tick(elapsed: Duration, interval: Duration, first: u64, last: u64) -> Option<u64> {
    let elapsed_ticks = u64::try_from(elapsed.as_nanos() / interval.as_nanos().max(1)).ok()?;
    Some(
        first
            .checked_add(elapsed_ticks)?
            .checked_add(1)?
            .max(last.checked_add(1)?),
    )
}

fn plan(
    elapsed: Duration,
    interval: Duration,
    first: u64,
    last: u64,
    limit: Duration,
    pacing: Pacing,
) -> Option<Plan> {
    let period = interval.as_nanos().max(1);
    let poll = limit < interval;
    let after = last.checked_add(1)?;
    let next = next_tick(elapsed, interval, first, last)?;
    let at = u128::from(next - first).checked_mul(period)?;
    let remaining = at.saturating_sub(elapsed.as_nanos());
    // By default even a missed tick requires enough time to reach the next one.
    // Opted-in polls can take the latest passed tick once, skipping any backlog.
    let (tick, hr, planned) = if next > after && (pacing.catch_up || limit.as_nanos() >= remaining)
    {
        (next - 1, S_OK, Duration::ZERO)
    } else if pacing.replay && !poll {
        (next, S_OK, Duration::ZERO)
    } else if remaining > limit.as_nanos() {
        (next, TIMEOUT, limit)
    } else {
        (
            next,
            S_OK,
            Duration::from_nanos(u64::try_from(remaining).ok()?),
        )
    };
    Some(Plan {
        tick,
        poll,
        hr,
        target: elapsed.checked_add(planned)?,
        planned,
    })
}

impl Clock {
    fn plan_even(
        &self,
        now: Instant,
        interval: Duration,
        last: u64,
        limit: Duration,
        begun: Option<Instant>,
    ) -> Plan {
        let elapsed = now.saturating_duration_since(self.start);
        let Some(tick) = next_tick(elapsed, interval, self.first, last) else {
            return Plan {
                tick: last,
                poll: false,
                hr: TIMEOUT,
                target: Duration::ZERO,
                planned: Duration::ZERO,
            };
        };
        let wait = begun.map_or(Duration::ZERO, |b| {
            (b + interval).saturating_duration_since(now)
        });
        let planned = wait.min(limit);
        Plan {
            tick,
            poll: false,
            hr: if wait > limit { TIMEOUT } else { S_OK },
            target: planned,
            planned,
        }
    }

    /// Adapted from `recompdev/tequila` cbae3eddce (GPL-3.0). A late frame
    /// returns immediately, then the next tick is a full interval away.
    fn plan_with_rebase(
        &mut self,
        now: Instant,
        interval: Duration,
        last: u64,
        limit: Duration,
        pacing: Pacing,
    ) -> Plan {
        let elapsed = now.saturating_duration_since(self.start);
        let Some(p) = plan(elapsed, interval, self.first, last, limit, pacing) else {
            return Plan {
                tick: last,
                poll: limit < interval,
                hr: TIMEOUT,
                target: elapsed,
                planned: Duration::ZERO,
            };
        };
        // Outside unpaced replay, only the missed-tick branch succeeds with zero wait.
        if pacing.rebase && !pacing.replay && !p.poll && p.hr == S_OK && p.planned.is_zero() {
            self.start = now;
            self.first = p.tick;
        }
        p
    }
}

fn issues_token(kind: u32, hr: HRESULT, flags: u32) -> bool {
    kind == ORIGIN && (hr == S_OK || flags & TOKEN_ON_TIMEOUT != 0)
}

/// Device method: blocks until the next tick (or the time-out); an origin
/// wait then hands out the new frame's token. Other events keep the token
/// the title passes. Each kind keeps its phase between missed blocking waits.
pub(crate) extern "system" fn wait(
    _: This,
    kind: u32,
    timeout_ms: u32,
    _list: *const u8,
    flags: u32,
    token: *mut u64,
) -> HRESULT {
    cinder_tracy::title_thread_name("title: waits for frame events");
    let _zones = crate::submitzones::enter(crate::submitzones::Place::FrameWait);
    let limit = Duration::from_millis(u64::from(timeout_ms));
    // Cinder has no unpaced replay mode. Even pacing keeps its own origin
    // deadline and takes precedence over the grid for blocking waits only.
    let pacing = Pacing {
        replay: false,
        rebase: flip_rebase(),
        catch_up: catch_up(),
    };
    let even_origin = kind == ORIGIN && even_pacing();
    let index = (kind as usize).min(LAST.len() - 1);
    let (start, interval, even, plan) = {
        let mut clock = clock();
        let now = Instant::now();
        let timer = timer_at(&mut clock, now);
        let interval = timer.interval;
        let c = &mut timer.clocks[index];
        let previous = LAST[index].load(Ordering::Relaxed);
        if even_origin && limit >= interval {
            let begun = *LAST_BEGIN.lock().unwrap_or_else(|e| e.into_inner());
            (
                now,
                interval,
                true,
                c.plan_even(now, interval, previous, limit, begun),
            )
        } else {
            (
                c.start,
                interval,
                false,
                c.plan_with_rebase(now, interval, previous, limit, pacing),
            )
        }
    };
    let Plan {
        tick,
        poll,
        mut hr,
        target,
        planned,
    } = plan;
    let _timed = crate::framewaits::call(if poll {
        crate::framewaits::Call::EventPoll
    } else {
        crate::framewaits::Call::EventWait
    });
    let (blocked, _late) = if planned.is_zero() {
        (Duration::ZERO, Duration::ZERO)
    } else if let Some(deadline) = start.checked_add(target) {
        wait_until(deadline, Instant::now, std::thread::sleep)
    } else {
        hr = TIMEOUT;
        (Duration::ZERO, Duration::ZERO)
    };
    if hr == S_OK {
        LAST[index].fetch_max(tick, Ordering::Relaxed);
        if even {
            // The begin kept on the even schedule when on time (the sleep's few hundred
            // microseconds over do not add up), moved to now when late.
            let now = Instant::now();
            let mut begun = LAST_BEGIN.lock().unwrap_or_else(|e| e.into_inner());
            let target = begun.map_or(now, |b| b + interval);
            *begun = Some(
                if now.saturating_duration_since(target) < Duration::from_millis(2) {
                    target
                } else {
                    now
                },
            );
        }
    }
    let wait_us = blocked.as_micros() as u64;
    crate::framewaits::slept(wait_us);
    #[cfg(feature = "diagnostics")]
    {
        use crate::copystat::{C, add};
        add(C::PaceWaits, 1);
        add(C::PaceUs, wait_us);
    }
    // A frame begun on a time-out takes no tick: its flip still does.
    if issues_token(kind, hr, flags) {
        // Tokens count frames (consecutive), not ticks.
        let frame = FRAME.fetch_add(1, Ordering::Relaxed) + 1;
        // The title's frame as it begins one: the origin event's new token.
        cinder_tracy::frame_mark_named!("title frame (origin event)");
        crate::host::tick();
        crate::stall::start();
        crate::reflex::submit_begin();
        if !token.is_null() {
            // SAFETY: checked non-null; the title passes its token.
            unsafe { token.write(frame) };
        }
    }
    #[cfg(feature = "diagnostics")]
    tracing::trace!(
        kind,
        timeout_ms,
        flags,
        hr,
        tick,
        wait_us,
        planned_us = planned.as_micros() as u64,
        blocked_us = wait_us,
        late_us = _late.as_micros() as u64,
        frame = current(),
        "frame wait: returned"
    );
    hr
}

/// Device method: no statistics are kept, so none are returned.
pub(crate) extern "system" fn statistics(
    _: This,
    _token: u64,
    _kinds: u32,
    count: *mut u32,
    _out: *mut u8,
) -> HRESULT {
    if !count.is_null() {
        // SAFETY: checked non-null.
        unsafe { count.write(0) };
    }
    S_OK
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACED: Pacing = Pacing {
        replay: false,
        rebase: true,
        catch_up: false,
    };

    #[test]
    fn the_cap_paces_in_place_of_a_stale_interval() {
        let sixtieth = SIXTIETH;
        assert_eq!(paced(sixtieth, 30), Duration::from_nanos(33_333_333));
        assert_eq!(paced(sixtieth, 40), Duration::from_millis(25));
        // No cap seen: the title's own.
        assert_eq!(paced(sixtieth, 0), sixtieth);
    }

    #[test]
    fn the_clock_keeps_to_the_cap_and_to_the_title_without_one() {
        let interval = || clock().as_ref().map(|c| c.interval);
        // A cap seen before the clock is made by a wait.
        set_cap(40);
        timer_at(&mut clock(), Instant::now());
        assert_eq!(interval(), Some(Duration::from_millis(25)));
        // The title asking for another interval does not undo it.
        set_interval(std::ptr::null_mut(), std::ptr::null_mut(), 33_333, 0, 0);
        assert_eq!(interval(), Some(Duration::from_millis(25)));
        // The cap taken away: the title's last interval again.
        set_cap(0);
        assert_eq!(interval(), Some(Duration::from_micros(33_333)));
        *clock() = None;
    }

    #[test]
    fn repeated_title_requests_keep_the_effective_interval_anchored() {
        let start = Instant::now() - Duration::from_secs(1);
        let interval = paced(SIXTIETH, 40);
        let mut timer = Timer::new(start, interval, 12);
        for asked in [SIXTIETH, interval, Duration::from_micros(33_333)] {
            restart(&mut timer, paced(asked, 40));
            for event in timer.clocks {
                assert_eq!((event.start, event.first), (start, 12));
            }
        }
        restart(&mut timer, paced(SIXTIETH, 0));
        assert_eq!(timer.interval, SIXTIETH);
        let origin = timer.clocks[ORIGIN as usize];
        assert!(origin.start > start);
        for event in timer.clocks {
            assert_eq!((event.start, event.first), (origin.start, origin.first));
        }
    }

    #[test]
    fn even_origin_uses_last_begin_instead_of_catching_up() {
        let start = Instant::now();
        let ms = Duration::from_millis;
        let c = Clock { start, first: 0 };
        let now = start + ms(97);
        let p = c.plan_even(now, ms(10), 2, ms(10), Some(start + ms(93)));
        assert_eq!((p.tick, p.hr, p.target), (10, S_OK, ms(6)));
        for begun in [None, Some(start + ms(80))] {
            let p = c.plan_even(now, ms(10), 2, ms(10), begun);
            assert_eq!((p.tick, p.hr, p.planned), (10, S_OK, ms(0)));
        }
    }

    #[test]
    fn deadlines_survive_preemption_and_coarse_overshoot() {
        let epoch = Instant::now();
        let us = Duration::from_micros;
        for (limit, delay, blocked, hr) in [
            (16000, 0, 8000, S_OK),
            (16000, 2000, 6000, S_OK),
            (16000, 6900, 1100, S_OK),
            (16000, 10000, 0, S_OK),
            (3000, 1000, 2000, TIMEOUT),
            (3000, 9000, 0, TIMEOUT),
            (8000, 0, 8000, S_OK),
        ] {
            let p = plan(us(8000), us(16000), 0, 0, us(limit), PACED).unwrap();
            assert_eq!(p.hr, hr);
            let now = std::cell::Cell::new(epoch + us(8000 + delay));
            let (actual, late) = wait_until(
                epoch + p.target,
                || {
                    let t = now.get();
                    now.set(t + us(1));
                    t
                },
                |d| now.set(now.get() + d),
            );
            assert_eq!(actual, us(blocked));
            assert_eq!(late, us(delay).saturating_sub(p.planned));
        }
        let time = std::cell::Cell::new(epoch);
        assert_eq!(
            wait_until(
                epoch + us(8000),
                || time.get(),
                |d| time.set(epoch + d + us(2000))
            ),
            (us(8500), us(500))
        );
    }

    #[test]
    fn polls_catch_up_replay_and_tokens() {
        let ms = Duration::from_millis;
        let check = |t, last, limit, replay| {
            let p = plan(
                ms(t),
                ms(10),
                0,
                last,
                ms(limit),
                Pacing { replay, ..PACED },
            )
            .unwrap();
            (p.tick, p.hr, p.poll, p.planned)
        };
        assert_eq!(check(19, 0, 0, true), (2, TIMEOUT, true, ms(0)));
        assert_eq!(check(19, 0, 1, false), (1, S_OK, true, ms(0)));
        assert_eq!(check(97, 0, 10, true), (9, S_OK, false, ms(0)));
        assert_eq!(check(1, 2, 10, false), (3, TIMEOUT, false, ms(10)));
        assert_eq!(check(1, 2, 10, true), (3, S_OK, false, ms(0)));
        assert_eq!(check(1, 2, 29, false), (3, S_OK, false, ms(29)));
        assert!(issues_token(ORIGIN, S_OK, 0));
        assert!(!issues_token(ORIGIN, TIMEOUT, 0));
        assert!(issues_token(ORIGIN, TIMEOUT, TOKEN_ON_TIMEOUT));
        assert!(!issues_token(1, S_OK, TOKEN_ON_TIMEOUT));
        assert!(plan(ms(1), ms(1), u64::MAX, 0, ms(1), PACED).is_none());
        assert!(plan(ms(1), ms(1), 0, u64::MAX, ms(1), PACED).is_none());
    }

    #[test]
    fn missed_ticks_with_short_timeouts_require_explicit_opt_in() {
        let ms = Duration::from_millis;
        for (value, enabled) in [
            (None, false),
            (Some("0"), false),
            (Some("true"), false),
            (Some(""), false),
            (Some("1"), true),
            (Some(" 1 "), true),
        ] {
            let pacing = Pacing {
                catch_up: parse_catch_up(value),
                ..PACED
            };
            for (t, limit, replay) in [(19, 0, false), (19, 0, true), (12, 5, false)] {
                let p = plan(ms(t), ms(10), 0, 0, ms(limit), Pacing { replay, ..pacing }).unwrap();
                assert!(p.poll);
                if enabled {
                    assert_eq!((p.tick, p.hr, p.planned, p.target), (1, S_OK, ms(0), ms(t)));
                } else {
                    assert_eq!(
                        (p.tick, p.hr, p.planned, p.target),
                        (2, TIMEOUT, ms(limit), ms(t + limit))
                    );
                }
            }
        }
    }

    #[test]
    fn catch_up_skips_backlog_once_and_keeps_flip_rebase_independent() {
        let ms = Duration::from_millis;
        let start = Instant::now();
        let late = start + ms(97);
        let pacing = Pacing {
            catch_up: true,
            ..PACED
        };
        let mut timer = Timer::new(start, ms(10), 12);
        let origin = &mut timer.clocks[ORIGIN as usize];
        let p = origin.plan_with_rebase(late, ms(10), 15, ms(0), pacing);
        assert_eq!((p.tick, p.hr, p.planned), (21, S_OK, ms(0)));
        assert_eq!((origin.start, origin.first), (start, 12));
        let poll = origin.plan_with_rebase(late, ms(10), p.tick, ms(0), pacing);
        assert_eq!(poll.hr, TIMEOUT);
        let next = origin.plan_with_rebase(late, ms(10), p.tick, ms(10), pacing);
        assert_eq!((next.tick, next.hr, next.planned), (22, S_OK, ms(3)));

        let flip = &mut timer.clocks[2];
        let p = flip.plan_with_rebase(late, ms(10), 15, ms(10), pacing);
        assert_eq!((p.tick, p.hr, p.planned), (21, S_OK, ms(0)));
        assert_eq!((flip.start, flip.first), (late, 21));
        let next = flip.plan_with_rebase(late, ms(10), p.tick, ms(10), pacing);
        assert_eq!((next.tick, next.hr, next.planned), (22, S_OK, ms(10)));
    }

    #[test]
    fn parse_flip_rebase_defaults_on_except_explicit_opt_out() {
        assert!(parse_flip_rebase(None));
        for value in ["1", "on", "true", "", "unknown"] {
            assert!(parse_flip_rebase(Some(value)), "{value:?}");
        }
        for value in ["0", "off", "OFF", "false", "FALSE", " off "] {
            assert!(!parse_flip_rebase(Some(value)), "{value:?}");
        }
    }

    #[test]
    fn missed_blocking_wait_rebases_clock_without_short_catchup_frame() {
        let start = Instant::now();
        let interval = paced(SIXTIETH, 30);
        let mut c = Clock { start, first: 0 };
        let late = start + Duration::from_millis(77);
        let p = c.plan_with_rebase(late, interval, 0, interval, PACED);
        assert_eq!((p.tick, p.hr, p.planned), (2, S_OK, Duration::ZERO));
        assert_eq!((c.start, c.first), (late, 2));
        let p = c.plan_with_rebase(
            late + Duration::from_millis(10),
            interval,
            p.tick,
            interval,
            PACED,
        );
        assert_eq!(
            (p.tick, p.hr, p.planned),
            (3, S_OK, Duration::from_nanos(23_333_333))
        );
        assert_eq!(c.start + p.target, late + interval);
    }

    #[test]
    fn below_cap_every_late_frame_still_returns_immediately() {
        let start = Instant::now();
        let interval = paced(SIXTIETH, 30);
        let mut c = Clock { start, first: 0 };
        for tick in 1..=100 {
            let now = start + Duration::from_millis(40 * tick);
            let p = c.plan_with_rebase(now, interval, tick - 1, interval, PACED);
            assert_eq!((p.tick, p.hr, p.planned), (tick, S_OK, Duration::ZERO));
            assert_eq!((c.start, c.first), (now, tick));
        }
    }

    #[test]
    fn poll_and_timeout_never_rebase_clock() {
        let start = Instant::now();
        let ms = Duration::from_millis;
        let mut c = Clock { start, first: 5 };
        for (elapsed, last, limit, replay, expected) in [
            (19, 5, 1, false, (6, S_OK, true, ms(0))),
            (19, 5, 0, false, (7, TIMEOUT, true, ms(0))),
            (1, 7, 10, false, (8, TIMEOUT, false, ms(10))),
            // Unpaced replay can take either the catch-up or bypass branch.
            (19, 5, 10, true, (6, S_OK, false, ms(0))),
            (1, 7, 10, true, (8, S_OK, false, ms(0))),
        ] {
            let p = c.plan_with_rebase(
                start + ms(elapsed),
                ms(10),
                last,
                ms(limit),
                Pacing { replay, ..PACED },
            );
            assert_eq!((p.tick, p.hr, p.poll, p.planned), expected);
            assert_eq!((c.start, c.first), (start, 5));
        }
    }

    #[test]
    fn rebase_disabled_preserves_fixed_grid_catchup() {
        let start = Instant::now();
        let interval = paced(SIXTIETH, 30);
        let mut c = Clock { start, first: 0 };
        let pacing = Pacing {
            rebase: false,
            ..PACED
        };
        let p = c.plan_with_rebase(
            start + Duration::from_millis(77),
            interval,
            0,
            interval,
            pacing,
        );
        assert_eq!((p.tick, p.hr, p.planned), (2, S_OK, Duration::ZERO));
        let p = c.plan_with_rebase(
            start + Duration::from_millis(87),
            interval,
            p.tick,
            interval,
            pacing,
        );
        assert_eq!(
            (p.tick, p.hr, p.planned),
            (3, S_OK, Duration::from_nanos(12_999_999))
        );
        assert_eq!(p.target, interval * 3);
        assert_eq!((c.start, c.first), (start, 0));
    }

    #[test]
    fn rebasing_flip_does_not_shift_origin_clock() {
        let start = Instant::now();
        let mut clock = Some(Timer::new(start, SIXTIETH, 0));
        let late = start + Duration::from_millis(20);
        let flip = &mut timer_at(&mut clock, start).clocks[2];
        let p = flip.plan_with_rebase(late, SIXTIETH, 0, SIXTIETH, PACED);
        assert_eq!((p.tick, flip.start, flip.first), (1, late, 1));
        restart(timer_at(&mut clock, late), SIXTIETH);
        for kind in [ORIGIN as usize, 1] {
            let other = &mut timer_at(&mut clock, late).clocks[kind];
            assert_eq!((other.start, other.first), (start, 0));
            let p = other.plan_with_rebase(late, SIXTIETH, 1, SIXTIETH, PACED);
            assert_eq!(other.start + p.target, start + SIXTIETH * 2);
        }
        assert_eq!(timer_at(&mut clock, late).clocks[2].start, late);
    }

    #[test]
    fn caps_stay_on_the_original_phase() {
        for hz in [30, 40, 60, 120, 240] {
            let interval = paced(SIXTIETH, hz);
            for i in 0..500 {
                let p = plan(
                    interval * i + Duration::from_micros(300),
                    interval,
                    12,
                    12 + u64::from(i),
                    interval,
                    PACED,
                )
                .unwrap();
                assert_eq!(
                    (p.hr, p.target, p.tick),
                    (S_OK, interval * (i + 1), 13 + u64::from(i))
                );
            }
        }
    }

    #[test]
    fn sleep_spin_split_keeps_zero_overhead_and_caps_spin_tail_at_1500us() {
        assert_eq!(
            sleep_spin_split(Duration::ZERO),
            (Duration::ZERO, Duration::ZERO)
        );
        assert_eq!(
            sleep_spin_split(Duration::from_micros(500)),
            (Duration::ZERO, Duration::from_micros(500))
        );
        assert_eq!(
            sleep_spin_split(Duration::from_micros(1500)),
            (Duration::ZERO, Duration::from_micros(1500))
        );
        assert_eq!(
            sleep_spin_split(Duration::from_micros(1501)),
            (Duration::from_micros(1), Duration::from_micros(1500))
        );
        assert_eq!(
            sleep_spin_split(SIXTIETH),
            (
                Duration::from_micros(16_667 - 1500),
                Duration::from_micros(1500)
            )
        );

        let t0 = Instant::now();
        sleep_then_spin(Duration::ZERO);
        sleep_then_spin_until(t0);
        assert!(t0.elapsed() < Duration::from_millis(5));

        sleep_then_spin(Duration::MAX);
    }
}

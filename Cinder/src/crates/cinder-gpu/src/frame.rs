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
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::object::{HRESULT, S_FALSE, S_OK, This};

mod framepace;
pub(crate) mod control;

/// What a wait returns when its time is up first.
const TIMEOUT: HRESULT = S_FALSE;
/// The frame-origin event: the one that starts frames and makes tokens.
const ORIGIN: u32 = 0;
/// Only this event is the blocking flip before Present.
const FLIP: u32 = 2;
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

struct CoarseTimer(windows::Win32::Foundation::HANDLE);

impl CoarseTimer {
    fn create() -> Option<Self> {
        use windows::Win32::System::Threading::*;
        // SAFETY: private unnamed auto-reset timer, owned by this thread.
        unsafe { CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0) }
            .ok().map(Self)
    }

    fn wait(&self, duration: Duration) -> bool {
        use windows::Win32::System::Threading::*;
        let Ok(ticks) = i64::try_from(duration.as_nanos().div_ceil(100)) else { return false };
        let due = -ticks;
        // SAFETY: live TLS handle, relative 100 ns deadline, no APC or period.
        unsafe {
            SetWaitableTimer(self.0, &due, 0, None, None, false).is_ok()
                && WaitForSingleObject(self.0, INFINITE) == windows::Win32::Foundation::WAIT_OBJECT_0
        }
    }
}

impl Drop for CoarseTimer {
    fn drop(&mut self) {
        // SAFETY: the only owner, after the last synchronous wait.
        unsafe { let _ = windows::Win32::Foundation::CloseHandle(self.0); }
    }
}

fn coarse_wait(duration: Duration, timer: impl FnOnce(Duration) -> bool, fallback: impl FnOnce(Duration)) {
    if !duration.is_zero() && !timer(duration) { fallback(duration); }
}

fn coarse_sleep(duration: Duration) {
    thread_local! { static TIMER: Option<CoarseTimer> = CoarseTimer::create(); }
    coarse_wait(duration, |d| TIMER.try_with(|t| t.as_ref().is_some_and(|t| t.wait(d))).unwrap_or(false),
        std::thread::sleep);
}

#[cfg(test)]
#[test]
fn timer_and_fallback_preserve_the_absolute_deadline() {
    for available in [false, true] {
        let start = Instant::now();
        let end = start + Duration::from_millis(10);
        let clock = std::cell::Cell::new(start);
        let (elapsed, late) = wait_until(end, || clock.get(), |d| {
            assert_eq!(d + SPIN_MARGIN, Duration::from_millis(10));
            coarse_wait(d, |_| {
                if available { clock.set(end); }
                available
            }, |wait| {
                assert!(!available);
                assert_eq!(d, wait);
                clock.set(end + Duration::from_micros(15));
            });
        });
        assert_eq!(late, Duration::from_micros(if available { 0 } else { 15 }));
        assert_eq!(elapsed, Duration::from_millis(10) + late);
    }
    coarse_wait(Duration::ZERO, |_| panic!(), |_| panic!());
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
    wait_until(deadline, Instant::now, coarse_sleep);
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

/// All events share the effective cap. Each event tracks its own phase,
/// generation (isolating in-flight waits across cap restarts), and adaptive
/// blocking-flip controller (`framepace`).
struct Timer {
    interval: Duration,
    generation: u64,
    clocks: [Clock; LAST.len()],
    pacer: Option<Arc<Mutex<framepace::Pacer>>>,
}

impl Timer {
    fn new(start: Instant, interval: Duration, first: u64) -> Self {
        Self {
            interval,
            generation: 0,
            clocks: [Clock { start, first }; LAST.len()],
            pacer: None,
        }
    }

    fn event_interval(&mut self, kind: u32, last: u64, hold_ns: u64) -> Duration {
        if kind != FLIP || hold_ns == 0 || hold_ns == u64::MAX {
            return self.interval;
        }
        let held = Duration::from_nanos(hold_ns);
        let clock = &mut self.clocks[FLIP as usize];
        if last > clock.first {
            let step = held.saturating_mul((last - clock.first).min(u32::MAX as u64) as u32);
            clock.start = clock.start.checked_add(step).unwrap_or(clock.start);
            clock.first = last;
        }
        held
    }

    fn flip_pacer(&mut self, kind: u32, plan: &Plan, pacing: Pacing, generating: bool) -> Option<Arc<Mutex<framepace::Pacer>>> {
        if kind != FLIP || plan.poll {
            // Origin waits and polls are interleaved with blocking flips.
            return None;
        }
        if !pacing.adaptive || generating {
            self.pacer = None;
            return None;
        }
        Some(self.pacer.get_or_insert_with(|| Arc::new(Mutex::new(framepace::Pacer::default()))).clone())
    }
}

static CLOCK: Mutex<Option<Timer>> = Mutex::new(None);
static FRAME: AtomicU64 = AtomicU64::new(0);
static INTERVAL_US: AtomicU32 = AtomicU32::new(SIXTIETH.as_micros() as u32);
static VBLANK_HOLD_NS: AtomicU64 = AtomicU64::new(0);
/// When the last frame began, for even pacing ([`even_pacing`]).
static LAST_BEGIN: Mutex<Option<Instant>> = Mutex::new(None);

/// Active frame interval in microseconds for VSync divisor queries.
pub(crate) fn interval_us() -> u32 {
    INTERVAL_US.load(Ordering::Relaxed).max(1)
}

/// Whether the live adaptive blocking-flip controller is currently holding frames.
pub(crate) fn adaptive_holding() -> bool {
    framepace::ADAPTIVE_HOLDING.load(Ordering::Relaxed)
}

/// Record the VSync divisor hold duration for the flip clock (None clears it).
pub(crate) fn hold_to_vblanks(held: Option<Duration>) {
    let ns = held.and_then(|d| u64::try_from(d.as_nanos()).ok()).unwrap_or(0);
    VBLANK_HOLD_NS.store(ns, Ordering::Relaxed);
}

/// Set adaptive pacing mode at runtime (`adaptive` / `even` / `off`).
#[allow(dead_code)]
pub(crate) fn set_adaptive_pacing(on: bool) {
    framepace::set(on);
}

/// `CINDER_FRAME_PACING=even` (or legacy `CINDER_EVEN_PACING=1` when
/// `CINDER_FRAME_PACING` is unset): frames begin at least one interval apart,
/// never sooner to catch up. (Zelbrad/VIda-LARP 6426a77.)
fn even_pacing() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let fp = std::env::var("CINDER_FRAME_PACING")
            .or_else(|_| std::env::var("LARP_FRAME_PACING"))
            .ok();
        let on = match fp.as_deref().map(str::trim) {
            Some(v) if v.eq_ignore_ascii_case("even") => true,
            Some(v) if !v.is_empty() => false,
            _ => std::env::var("CINDER_EVEN_PACING").is_ok_and(|v| v.trim() == "1"),
        };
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
    let cap = CAP.load(Ordering::Relaxed);
    let normal = paced(asked, cap).max(control::period(cap));
    let background = background_limit();
    if background == 0 { return normal; }
    background_interval(normal, background, crate::overlay::perf::in_front())
}

fn background_limit() -> u32 {
    static LIMIT: OnceLock<u32> = OnceLock::new();
    *LIMIT.get_or_init(|| match cinder_core::switch::word("CINDER_BACKGROUND_FPS", &["0", "30", "60"]) {
        Some("30") => 30,
        Some("60") => 60,
        _ => 0,
    })
}

fn background_interval(normal: Duration, limit: u32, foreground: bool) -> Duration {
    if foreground { normal } else { normal.max(paced(normal, limit)) }
}

#[test]
fn background_limit_never_accelerates_or_changes_foreground() {
    for fps in [0, 30, 60] {
        let slow = Duration::from_millis(50);
        let fast = Duration::from_millis(5);
        assert_eq!(background_interval(slow, fps, false), slow);
        assert_eq!(background_interval(fast, fps, true), fast);
        assert_eq!(background_interval(fast, fps, false), paced(fast, fps));
    }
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
        let next_gen = timer.generation.wrapping_add(1);
        let mut fresh = Timer::new(Instant::now(), interval, first);
        fresh.generation = next_gen;
        *timer = fresh;
        framepace::ADAPTIVE_HOLDING.store(false, Ordering::Relaxed);
        hold_to_vblanks(None);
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
    adaptive: bool,
}

#[derive(Debug)]
struct Plan {
    tick: u64,
    poll: bool,
    hr: HRESULT,
    target: Duration,
    planned: Duration,
    extra: Duration,
}

impl Plan {
    /// Extend a successful wait up to the caller's original deadline while
    /// keeping `target` relative to the clock start captured before rebase.
    fn hold(&mut self, requested: Duration, limit: Duration) {
        if self.poll || self.hr != S_OK {
            return;
        }
        let extra = requested.min(limit).saturating_sub(self.planned);
        if let Some(target) = self.target.checked_add(extra) {
            self.target = target;
            self.planned += extra;
            self.extra += extra;
        }
    }

    // Only the part of the measured sleep/spin beyond the original
    // deadline belongs to an adaptive extension. Include actual overshoot.
    fn held_wait(&self, blocked: Duration, late: Duration) -> Duration {
        if self.extra.is_zero() { Duration::ZERO } else { blocked.min(self.extra.saturating_add(late)) }
    }

    fn cap_wait_us(&self, blocked: Duration, late: Duration) -> u64 {
        let native = if self.extra.is_zero() {
            blocked
        } else {
            blocked.saturating_sub(late).saturating_sub(self.extra)
        };
        native.as_micros() as u64
    }

    // Keep the arrival/release pair private to this flip. Never wait on
    // another caller or hold CLOCK over a sleep or log.
    fn sample<'a>(
        &mut self,
        pacer: Option<&'a Mutex<framepace::Pacer>>,
        now: Instant,
        interval_us: u32,
        limit: Duration,
    ) -> Option<std::sync::MutexGuard<'a, framepace::Pacer>> {
        let mut pacer = pacer?.try_lock().ok()?;
        if let Some(hold) = pacer.arrived(now, interval_us) {
            self.hold(hold, limit);
        }
        Some(pacer)
    }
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
        extra: Duration::ZERO,
    })
}

impl Clock {
    fn finish_hold(&mut self, plan: &Plan, arrival: Instant) {
        if !plan.extra.is_zero()
            && self.first == plan.tick
            && self.start == arrival
            && let Some(release) = arrival.checked_add(plan.extra)
        {
            self.start = release;
        }
    }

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
                extra: Duration::ZERO,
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
            extra: Duration::ZERO,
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
                extra: Duration::ZERO,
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
    let even_origin = kind == ORIGIN && even_pacing();
    let pacing = Pacing {
        replay: false,
        rebase: flip_rebase(),
        catch_up: catch_up(),
        adaptive: kind == FLIP && framepace::enabled() && !even_pacing() && !control::engaged(),
    };
    let index = (kind as usize).min(LAST.len() - 1);
    let (start, interval, generation, even, mut plan, now, pacer) = {
        let mut clock = clock();
        let now = Instant::now();
        let timer = timer_at(&mut clock, now);
        if control::refresh_clock() || background_limit() != 0 { restart(timer, current_interval()); }
        let interval = timer.interval;
        let previous = LAST[index].load(Ordering::Relaxed);
        let generating = kind == FLIP && crate::dlssfg::pacing_active(limit >= interval);
        let hold_ns = if kind == FLIP && !generating && !adaptive_holding() && !control::engaged() {
            VBLANK_HOLD_NS.load(Ordering::Relaxed)
        } else {
            0
        };
        let period = timer.event_interval(kind, previous, hold_ns);
        let c = &mut timer.clocks[index];
        let start = c.start;
        if even_origin && limit >= interval {
            let begun = *LAST_BEGIN.lock().unwrap_or_else(|e| e.into_inner());
            (
                now,
                interval,
                timer.generation,
                true,
                c.plan_even(now, interval, previous, limit, begun),
                now,
                None,
            )
        } else {
            let plan = c.plan_with_rebase(now, period, previous, limit, pacing);
            let pacer = timer.flip_pacer(kind, &plan, pacing, generating);
            if kind == FLIP && timer.pacer.is_none() {
                framepace::ADAPTIVE_HOLDING.store(false, Ordering::Relaxed);
            }
            (start, interval, timer.generation, false, plan, now, pacer)
        }
    };
    let interval_us = interval.as_micros().min(u128::from(u32::MAX)) as u32;
    INTERVAL_US.store(interval_us, Ordering::Relaxed);
    let sample = plan.sample(pacer.as_deref(), now, interval_us, limit);
    if let (Some(sample), Some(owner)) = (&sample, &pacer)
        && sample.holding() != adaptive_holding()
    {
        let clock = clock();
        if let Some(current) = clock.as_ref().and_then(|t| t.pacer.as_ref())
            && Arc::ptr_eq(current, owner)
        {
            framepace::ADAPTIVE_HOLDING.store(sample.holding(), Ordering::Relaxed);
        }
    }
    let Plan {
        tick,
        poll,
        mut hr,
        target,
        planned,
        ..
    } = plan;
    let _timed = crate::framewaits::call(if poll {
        crate::framewaits::Call::EventPoll
    } else {
        crate::framewaits::Call::EventWait
    });
    let advancing = (kind == FLIP && !poll && hr == S_OK) || issues_token(kind, hr, flags);
    let delay = control::handoff(kind, generation, now, interval, planned, advancing, !poll).min(limit);
    let deadline = if delay == planned { start.checked_add(target) } else { now.checked_add(delay) };
    let (blocked, _late) = if delay.is_zero() {
        (Duration::ZERO, Duration::ZERO)
    } else if let Some(deadline) = deadline {
        wait_until(deadline, Instant::now, coarse_sleep)
    } else {
        hr = TIMEOUT;
        (Duration::ZERO, Duration::ZERO)
    };
    if hr == S_OK {
        if let Some(mut pacer) = sample {
            pacer.note_wait(blocked, plan.held_wait(blocked, _late));
            pacer.released(Instant::now());
        }
        let mut clock = clock();
        if let Some(timer) = clock.as_mut()
            && timer.generation == generation
        {
            timer.clocks[index].finish_hold(&plan, now);
            LAST[index].fetch_max(tick, Ordering::Relaxed);
        }
        if even {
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
    let _cap_wait_us = plan.cap_wait_us(blocked, _late);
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
        crate::pipeline::guard_frame(frame);
        // The title's frame as it begins one: the origin event's new token.
        cinder_tracy::frame_mark_named!("title frame (origin event)");
        crate::host::tick();
        crate::cardmem::pressure_tick(frame);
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
        adaptive: false,
    };

    #[test]
    fn adaptive_history_survives_origin_and_poll_but_resets_for_generation() {
        let mut timer = Timer::new(Instant::now(), SIXTIETH, 0);
        let pacing = Pacing { adaptive: true, ..PACED };
        let wait = plan(Duration::ZERO, SIXTIETH, 0, 0, SIXTIETH, pacing).unwrap();
        let poll = plan(Duration::ZERO, SIXTIETH, 0, 0, Duration::ZERO, pacing).unwrap();
        let first = timer.flip_pacer(FLIP, &wait, pacing, false).unwrap();
        assert!(timer.flip_pacer(ORIGIN, &wait, PACED, false).is_none());
        assert!(timer.flip_pacer(FLIP, &poll, pacing, false).is_none());
        assert!(Arc::ptr_eq(&first, &timer.flip_pacer(FLIP, &wait, pacing, false).unwrap()));
        assert!(timer.flip_pacer(FLIP, &wait, pacing, true).is_none());
        assert!(timer.pacer.is_none());
    }

    #[test]
    fn the_cap_paces_in_place_of_a_stale_interval() {
        let sixtieth = SIXTIETH;
        assert_eq!(paced(sixtieth, 30), Duration::from_nanos(33_333_333));
        assert_eq!(paced(sixtieth, 40), Duration::from_millis(25));
        // No cap seen: the title's own.
        assert_eq!(paced(sixtieth, 0), sixtieth);
    }

    #[test]
    fn adaptive_wait_excludes_title_time_and_counts_measured_overshoot() {
        let us = Duration::from_micros;
        let mut plan = Plan { tick: 1, poll: false, hr: S_OK, target: us(40), planned: us(40), extra: us(0) };
        assert_eq!(plan.held_wait(us(45), us(5)), us(0));
        plan.hold(us(120), us(100));
        assert_eq!(plan.held_wait(us(104), us(4)), us(64));
        assert_eq!(plan.held_wait(us(12), us(0)), us(12));
        assert_eq!(plan.held_wait(us(0), us(100)), us(0));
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

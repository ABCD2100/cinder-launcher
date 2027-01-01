//! The performance panel, in a corner of the output: the title's frame rate and frame time over
//! the last second (with the rate frame generation presents at, while it runs, in brackets after
//! the title's) and a graph of the last frames' times, the same pair for the slowest hundredth and
//! thousandth of the last minute's frames and for its longest frame, how busy the card is and what
//! a frame copies, the process's and the card's memory (the card's as use / the limit of the kept
//! textures / budget), what of the card's memory each of the layer's pools holds
//! (`crate::hostmem`), and the host pipelines made and being made. F9 (`cinder_hle`'s gameinput)
//! goes through its sizes: small (one line painted by [`super::painted`]: the rate, the frame time
//! and the 1 % low), medium (this panel, as text) and off. Shown from the start with
//! `CINDER_PERF_OVERLAY` (`mini`, or `1` or `medium`). The settings menu, in the middle, shows
//! beside it.
//!
//! Hidden, a present reads one atomic here (and, at most every 50 ms, F9: [`poll_key`]). Shown, each of the title's frames at the host's present
//! notes its time ([`frame`]), and twice a second the panel is made anew from counts kept
//! elsewhere: atomics, the frame line's per-second figures ([`second`]) and the system's memory
//! queries; no lock of the submission path is taken.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

// Cadence adapted from sousanamain/larp (f1febe15), GPL-3.0-or-later.
// Both F9 modes sample every frame and refresh the picture twice a second.
const REFRESH: std::time::Duration = std::time::Duration::from_millis(500);

pub(super) fn refresh_due(last: Option<std::time::Instant>, now: std::time::Instant) -> bool {
    last.is_none_or(|at| now.duration_since(at) >= REFRESH)
}

/// The panel's size: off, small or medium.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Size {
    Off = 0,
    Small = 1,
    Medium = 2,
}

impl Size {
    pub fn of(n: u32) -> Size {
        match n % 3 {
            1 => Size::Small,
            2 => Size::Medium,
            _ => Size::Off,
        }
    }
}

/// Presses of F9 so far (the size is this modulo 3, [`Size::of`]), with the environment's start
/// size; [`UNREAD`] until the environment was read.
static TOGGLES: AtomicU32 = AtomicU32::new(UNREAD);
const UNREAD: u32 = u32::MAX;

/// [`TOGGLES`], read from the environment the first time.
pub(super) fn toggles() -> u32 {
    let t = TOGGLES.load(Ordering::Acquire);
    if t != UNREAD {
        return t;
    }
    let start = match std::env::var("CINDER_PERF_OVERLAY").unwrap_or_default().trim().to_ascii_lowercase().as_str() {
        "" | "0" | "off" => Size::Off,
        "mini" | "small" => Size::Small,
        _ => Size::Medium,
    };
    let _ = TOGGLES.compare_exchange(UNREAD, start as u32, Ordering::AcqRel, Ordering::Acquire);
    TOGGLES.load(Ordering::Acquire)
}

/// The panel's size now.
pub fn size() -> Size {
    Size::of(toggles())
}

/// Whether F9 is held, as last seen.
static HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// F9 seen held or not (by the title's input or by [`poll_key`]): a press shows the next size.
pub fn key(held: bool) {
    if HELD.swap(held, Ordering::AcqRel) != held && held {
        toggle();
    }
}

/// F9 read while the game's window has the focus, at most every [`POLL_EVERY_MS`]: the title does not
/// poll its input at every moment (at the start, while it loads), and a press then was lost. (A
/// press is held for longer than that, and the queries are system calls: not made at each present.)
fn poll_key() {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64 + 1;
    let last = LAST.load(Ordering::Relaxed);
    if last != 0 && now - last < POLL_EVERY_MS {
        return;
    }
    LAST.store(now, Ordering::Relaxed);
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    if in_front() {
        // SAFETY: a plain query of the key's state.
        key(unsafe { GetAsyncKeyState(0x78) } as u16 & 0x8000 != 0);
    }
}

/// Whether the foreground window is one of ours.
pub(crate) fn in_front() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut pid = 0u32;
    // SAFETY: plain queries of the foreground window.
    unsafe {
        let window = GetForegroundWindow();
        !window.is_invalid() && GetWindowThreadProcessId(window, Some(&mut pid)) != 0 && pid == std::process::id()
    }
}

/// The time between two readings of F9 by [`poll_key`].
const POLL_EVERY_MS: u64 = 50;

/// The next size: small, medium, off, and small again.
pub fn toggle() {
    toggles();
    // Under the sampler's lock, so that a panel being made as it is hidden
    // is not shown after.
    let _sampler = sampler::lock();
    let now = Size::of(TOGGLES.fetch_add(1, Ordering::AcqRel).wrapping_add(1));
    super::painted::sized(now);
}

/// Shows the panel at `size` from now on (the settings menu): as F9 would after enough presses.
pub fn set_size(size: Size) {
    let _sampler = sampler::lock();
    let t = toggles();
    let ahead = (size as u32 + 3 - t % 3) % 3;
    if ahead == 0 {
        return;
    }
    TOGGLES.store(t + ahead, Ordering::Release);
    super::painted::sized(size);
}

/// Sessions of the panel so far: one more each time it shows after being off, so that its history
/// starts anew then but not from size to size.
fn session(t: u32) -> u32 {
    // Each round of three presses is one session; the start size counts as the first round's.
    t / 3
}

/// Frame generation now: frames shown for each of the title's (0: off), its name, whether it is
/// AMD's (one added to each), and whether Streamline presents the generated frames (our presents
/// then count only the title's).
pub(super) fn generation() -> (u32, &'static str, bool, bool) {
    if crate::slfg::live() {
        let n = crate::slfg::shown_per_frame();
        return if n > 1 { (n, "DLSS", false, true) } else { (0, "", false, true) };
    }
    match crate::dlssfg::running() {
        Some(g @ crate::dlssfg::Generator::Xess) => (crate::dlssfg::xe_shown(), g.name(), false, false),
        Some(g) => (
            crate::dlssfg::generated_each() + 1,
            g.name(),
            matches!(g, crate::dlssfg::Generator::Fsr | crate::dlssfg::Generator::Ditto),
            false,
        ),
        None => (0, "", false, false),
    }
}

/// Swap chain presents so far, on either path (the title's frames, and
/// frame generation's own with them).
static PRESENTS: AtomicU64 = AtomicU64::new(0);
static XE_EXTRAS: AtomicU64 = AtomicU64::new(0);

/// A swap chain present was made.
pub(crate) fn presented() {
    PRESENTS.fetch_add(1, Ordering::Relaxed);
}

/// Only SDK-confirmed extra frames. The base Present was already counted.
pub(crate) fn generated(extra: u32) {
    PRESENTS.fetch_add(u64::from(extra), Ordering::Relaxed);
    XE_EXTRAS.fetch_add(u64::from(extra), Ordering::Relaxed);
}

#[test]
fn xe_counter_adds_only_extra_frames() {
    let before = PRESENTS.load(Ordering::Relaxed);
    for extra in [0, 1, 2, 3, 5] {
        presented();
        generated(extra);
    }
    assert_eq!(PRESENTS.load(Ordering::Relaxed) - before, 1 + 2 + 3 + 4 + 6);
}

/// The frame line's figures of its last second, as f32 bits (NaN before
/// the first): the card's busy share in percent (NaN too while it is not
/// known), and the megabytes of title memory a frame copied.
static BUSY: AtomicU32 = AtomicU32::new(u32::MAX);
static COPIED: AtomicU32 = AtomicU32::new(u32::MAX);

/// The frame line's figures of the second just counted (`host`'s meter).
pub(crate) fn second(busy_percent: Option<f64>, copied_mb: f64) {
    BUSY.store(
        (busy_percent.unwrap_or(f64::NAN) as f32).to_bits(),
        Ordering::Relaxed,
    );
    COPIED.store((copied_mb as f32).to_bits(), Ordering::Relaxed);
}

pub(crate) use sampler::frame;
pub(super) use sampler::PresentCount;
#[cfg(test)]
pub(super) use sampler::sample_card;

/// Frame times (ms) for the 1% low, 0.1% low, and longest frame. Both F9
/// panels use the mean duration of the slowest fraction of title frames.
pub(super) fn frame_lows(times: impl ExactSizeIterator<Item = f32>) -> Option<[f32; 3]> {
    let count = times.len();
    if count < 100 {
        return None;
    }
    let mut samples: Vec<_> = times.collect();
    let one = count.div_ceil(100);
    let tenth = count.div_ceil(1000);
    let descending = |a: &f32, b: &f32| b.total_cmp(a);
    samples.select_nth_unstable_by(one - 1, descending);
    let tail = &mut samples[..one];
    tail.sort_unstable_by(descending);
    Some([tail.iter().sum::<f32>() / one as f32, tail[..tenth].iter().sum::<f32>() / tenth as f32, tail[0]])
}

#[cfg(test)]
#[test]
fn frame_lows_match_the_sorted_tail_across_cutoffs_and_ties() {
    for n in [0usize, 99, 100, 101, 200, 999, 1000, 1001, 3600] {
        let mut times: Vec<_> = (0..n).map(|i| (i * 37 % 53 + 5) as f32).collect();
        let got = frame_lows(times.iter().copied());
        if n < 100 {
            assert_eq!(got, None);
            continue;
        }
        times.sort_by(|a, b| b.total_cmp(a));
        let mean = |k: usize| times[..k].iter().sum::<f32>() / k as f32;
        assert_eq!(got, Some([mean(n.div_ceil(100)), mean(n.div_ceil(1000)), times[0]]));
    }
}

mod sampler {
    use std::collections::VecDeque;
    use std::sync::{Mutex, MutexGuard};
    use std::time::Instant;

    use super::super::{Band, Panel, Row, Span, Tone};
    use crate::hostmem::{Place, Pool};
    use super::{BUSY, COPIED, Ordering, PRESENTS, Size, TOGGLES, refresh_due, session, toggles};
    use windows::Win32::Graphics::Dxgi::IDXGISwapChain3;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(in super::super) enum PresentCount {
        Layer(u64),
        Xe { chain: u32, total: u64, extras: u64 },
        Proxy(u32),
    }

    impl PresentCount {
        pub(in super::super) fn sample(proxy_chain: Option<&IDXGISwapChain3>) -> Self {
            // FidelityFX forwards this to the underlying DXGI swap chain,
            // whose count includes the proxy's internally paced presents.
            if let Some(chain) = proxy_chain {
                // SAFETY: the presenter holds the live swap chain.
                if let Ok(count) = unsafe { chain.GetLastPresentCount() } {
                    return Self::Proxy(count);
                }
            }
            let total = PRESENTS.load(Ordering::Relaxed);
            match crate::xefg::chain() {
                0 => Self::Layer(total),
                chain => Self::Xe { chain, total, extras: super::XE_EXTRAS.load(Ordering::Relaxed) },
            }
        }

        pub(in super::super) fn xe_generated_since(self, previous: Self) -> bool {
            matches!((self, previous),
                (Self::Xe { chain, extras, .. }, Self::Xe { chain: old, extras: before, .. })
                    if chain == old && extras > before)
        }

        pub(in super::super) fn since(self, previous: Self) -> Option<u64> {
            match (self, previous) {
                (Self::Xe { chain, total, .. }, Self::Xe { chain: old, total: before, .. })
                    if chain == old => total.checked_sub(before),
                (Self::Layer(now), Self::Layer(before)) => now.checked_sub(before),
                (Self::Proxy(now), Self::Proxy(before)) => {
                    let delta = now.wrapping_sub(before);
                    // Accept a counter wrap, and discard samples across a reset.
                    (delta <= i32::MAX as u32).then_some(u64::from(delta))
                }
                _ => None,
            }
        }
    }

    /// The panel's width in characters with English labels: its values are
    /// laid against it, and [`Panel::fit`] widens the panel when a
    /// translated label needs more. The graph has four bars per
    /// column before scaling ([`graph`] frames).
    const COLUMNS: u16 = 32;
    /// The frames the graph has bars for at a panel `columns` wide.
    fn graph(columns: u16) -> usize {
        usize::from(columns) * 4
    }
    /// The frames the rate and the time are of: the last second's.
    const RATE_OVER_MS: f32 = 1000.0;
    /// The frames the lows and the longest frame are of: the last minute's.
    const LOWS_OVER_MS: f32 = 60_000.0;
    /// The samples of the presents' count the presented rate is over (the
    /// last second's, at [`super::REFRESH`]).
    const PRESENT_SAMPLES: usize = 3;

    /// What the panel is made from, kept while it shows.
    pub(super) struct Sampler {
        /// The [`session`] it was started in: shown again, it starts anew.
        session: u32,
        last: Instant,
        /// The last frames' times, milliseconds, oldest first.
        times: VecDeque<f32>,
        /// The times of the last [`LOWS_OVER_MS`] of frames, oldest first,
        /// and their sum.
        minute: VecDeque<f32>,
        minute_ms: f32,
        refreshed: Option<Instant>,
        /// The presents' count at the last refreshes, oldest first.
        presents: VecDeque<(Instant, PresentCount, u64)>,
        frames: u64,
        cpu: Option<(u64, u64)>,
        /// The widest the panel was made while it shows: it does not
        /// narrow again as a row comes and goes or a figure loses a digit,
        /// which would move every value at the refresh.
        columns: u16,
    }

    static SAMPLER: Mutex<Option<Sampler>> = Mutex::new(None);

    pub(super) fn lock() -> MutexGuard<'static, Option<Sampler>> {
        SAMPLER.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// One of the title's frames reached the host's present (on either
    /// path).
    pub(crate) fn frame(proxy_chain: Option<&IDXGISwapChain3>) {
        super::poll_key();
        let size = Size::of(toggles());
        if size == Size::Off {
            return;
        }
        if size == Size::Small {
            // (The small panel is painted: its record is `painted`'s.)
            super::super::painted::frame(|| PresentCount::sample(proxy_chain));
            return;
        }
        let mut held = lock();
        let t = TOGGLES.load(Ordering::Acquire);
        if Size::of(t) != Size::Medium {
            return;
        }
        let now = Instant::now();
        if held.as_ref().is_none_or(|s| s.session != session(t)) {
            *held = Some(Sampler {
                session: session(t),
                last: now,
                times: VecDeque::with_capacity(graph(COLUMNS) + 1),
                minute: VecDeque::new(),
                minute_ms: 0.0,
                refreshed: None,
                presents: VecDeque::with_capacity(PRESENT_SAMPLES + 1),
                frames: 0,
                cpu: None,
                columns: COLUMNS,
            });
        }
        let s = held.as_mut().expect("made above");
        if s.refreshed.is_some() {
            let ms = now.duration_since(s.last).as_secs_f32() * 1000.0;
            s.times.push_back(ms);
            while s.times.len() > graph(s.columns) {
                s.times.pop_front();
            }
            s.minute.push_back(ms);
            s.minute_ms += ms;
            while s.minute.len() > 1 && s.minute_ms - s.minute[0] >= LOWS_OVER_MS {
                s.minute_ms -= s.minute.pop_front().unwrap_or(0.0);
            }
        }
        s.last = now;
        s.frames += 1;
        if !refresh_due(s.refreshed, now) {
            return;
        }
        s.refreshed = Some(now);
        let count = PresentCount::sample(proxy_chain);
        // Start a new measurement when AMD's proxy takes or releases presentation.
        if s.presents.back().is_some_and(|&(_, last, _)| count.since(last).is_none()) {
            s.presents.clear();
        }
        s.presents.push_back((now, count, s.frames));
        if s.presents.len() > PRESENT_SAMPLES {
            s.presents.pop_front();
        }
        let cpu = cpu_times();
        let busy = s.cpu.zip(cpu).and_then(|(old, new)| cpu_load(old, new));
        s.cpu = cpu;
        let panel = s.panel(busy).fit(s.columns);
        s.columns = panel.columns;
        super::super::show_in_corner(panel);
    }

    fn span(column: u16, text: impl Into<String>, tone: Tone) -> Span {
        Span {
            column,
            text: text.into(),
            tone,
        }
    }

    /// A span that ends at the panel's right edge.
    fn right(text: impl Into<String>, tone: Tone) -> Span {
        let text = text.into();
        span(COLUMNS.saturating_sub(cinder_core::i18n::display_width(&text) as u16), text, tone)
    }

    /// A row of a label at the left and its value at the right.
    fn line(label: &str, value: impl Into<String>, tone: Tone) -> Row {
        Row {
            band: Band::Plain,
            spans: vec![span(0, label, Tone::Dim), right(value, tone)],
        }
    }

    /// A frame time as the rate it makes and itself, in the columns every
    /// such row shares: "<rate> fps  <time> ms", the time with a decimal
    /// under 100 ms.
    fn rate_and_time(ms: f32) -> String {
        let time = if ms < 99.95 { format!("{ms:.1}") } else { format!("{ms:.0}") };
        format!("{:>3.0} fps {time:>6} ms", 1000.0 / ms.max(0.001))
    }

    fn gb(bytes: u64) -> f64 {
        bytes as f64 / f64::from(1u32 << 30)
    }

    /// A size as the pools' rows give it: GB with a decimal from 1 GB on,
    /// else MB.
    fn size(bytes: u64) -> String {
        if bytes >= 1 << 30 { format!("{:.1} GB", gb(bytes)) } else { format!("{} MB", bytes >> 20) }
    }

    /// A pool's colour, distinct from the others' on the panel's dark
    /// ground.
    fn colour(pool: Pool) -> [u8; 3] {
        match pool {
            Pool::Streamed => [86, 156, 255],
            Pool::Textures => [255, 146, 72],
            Pool::Copies => [96, 206, 124],
            Pool::FedHeap => [236, 206, 76],
            Pool::Geometry => [184, 124, 255],
            Pool::RayTracing => [255, 98, 124],
            Pool::Bind => [80, 214, 214],
            Pool::FrameGen => [244, 124, 206],
            Pool::Sharpen => [140, 232, 176],
            Pool::Upload => [168, 196, 92],
            Pool::ReadBack => [204, 164, 126],
            Pool::Diagnostics => [164, 164, 196],
            Pool::AliasPool => [226, 232, 120],
        }
    }

    /// The rate frame generation presents at, in the head.
    const GENERATED: [u8; 3] = [132, 204, 148];

    /// The free space of the layer's heaps, what is under [`ROW_LEAST`]
    /// together, and the card's memory no pool names.
    const FREE: [u8; 3] = [112, 132, 162];
    const OTHER: [u8; 3] = [136, 140, 150];
    const UNNAMED: [u8; 3] = [84, 92, 110];

    /// A pool with less than this on the card has no row of its own.
    const ROW_LEAST: u64 = 64 << 20;

    /// The card's memory by the layer's pools, under the `VRAM` row: a bar
    /// of the pools and the free space of the layer's heaps stacked,
    /// largest first, and the memory no pool names after them, on a scale
    /// whose whole width is the larger of `budget` and `used` (or of what
    /// the pools hold), with a mark at the budget; then, largest first, a
    /// row for each of these of [`ROW_LEAST`] or more, its name in its
    /// colour and its size, with a bar of its share of the same scale
    /// under it; the smaller ones, whatever they are, in one row.
    fn memory(rows: &mut Vec<Row>, budget: u64, used: u64) {
        let a = crate::hostmem::now();
        let mut parts: Vec<(&str, u64, [u8; 3])> =
            a.largest(Place::Card).into_iter().map(|(p, bytes)| (p.name(), bytes, colour(p))).collect();
        if a.free[Place::Card as usize] > 0 {
            parts.push((cinder_core::i18n::text("perf.heaps_free"), a.free[Place::Card as usize], FREE));
        }
        parts.sort_by_key(|&(_, bytes, _)| std::cmp::Reverse(bytes));
        let named = a.total(Place::Card);
        let unnamed = used.saturating_sub(named);
        let scale = budget.max(used).max(named).max(1);
        let share = |bytes: u64| (u128::from(bytes) * u128::from(u16::MAX) / u128::from(scale)) as u16;
        let meter = |parts: Vec<(u16, [u8; 3])>, mark: Option<u16>, thick: u8| Row {
            band: Band::Meter { parts, mark, thick },
            spans: Vec::new(),
        };
        let stacked = parts.iter().map(|&(_, bytes, c)| (share(bytes), c)).chain([(share(unnamed), UNNAMED)]).collect();
        rows.push(meter(stacked, Some(share(budget)), 4));
        if unnamed > 0 {
            let at = parts.iter().position(|p| p.1 < unnamed).unwrap_or(parts.len());
            parts.insert(at, (cinder_core::i18n::text("perf.unnamed_vram"), unnamed, UNNAMED));
        }
        // Keep every pool in the stacked bar, but only label the four largest.
        let keep = parts.iter().take(4).take_while(|p| p.1 >= ROW_LEAST).count();
        let small: u64 = parts.drain(keep..).map(|p| p.1).sum();
        if small > 0 {
            parts.push((cinder_core::i18n::text("perf.smaller_pools"), small, OTHER));
        }
        for (name, bytes, c) in parts {
            // The remainder's name in the panel's dim tone: its colour is
            // dimmer, as its bar's place is.
            let tone = if c == UNNAMED { Tone::Dim } else { Tone::Rgb(c) };
            let spans = vec![span(0, name, tone), right(size(bytes), Tone::Text)];
            rows.push(Row { band: Band::Plain, spans });
            rows.push(meter(vec![(share(bytes), c)], None, 2));
        }
    }

    fn cpu_times() -> Option<(u64, u64)> {
        use windows_sys::Win32::{Foundation::FILETIME, System::Threading::GetSystemTimes};
        let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut idle, mut kernel, mut user) = (zero, zero, zero);
        // SAFETY: three writable FILETIMEs. Kernel time includes idle time.
        if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
            return None;
        }
        let ticks = |v: FILETIME| u64::from(v.dwHighDateTime) << 32 | u64::from(v.dwLowDateTime);
        Some((ticks(idle), ticks(kernel) + ticks(user)))
    }

    fn cpu_load((idle, total): (u64, u64), (next_idle, next_total): (u64, u64)) -> Option<u64> {
        let elapsed = next_total.checked_sub(total)?;
        let busy = elapsed.checked_sub(next_idle.checked_sub(idle)?)?;
        (elapsed > 0).then(|| (100.0 * busy as f64 / elapsed as f64).round() as u64)
    }

    // Only count additional presents in the same window as the base frames.
    // Streamline has no independent count and its estimate must never imply 100% efficiency.
    fn efficiency(first: PresentCount, last: PresentCount, base: u64, each: u32) -> Option<u64> {
        if base == 0 || each < 2 {
            return None;
        }
        let total = last.since(first)?;
        let extra = match (first, last) {
            (PresentCount::Xe { extras: a, .. }, PresentCount::Xe { extras: b, .. }) => b.checked_sub(a)?,
            _ => total.saturating_sub(base),
        };
        let expected = base.checked_mul(u64::from(each - 1))?;
        Some((100.0 * extra.min(expected) as f64 / expected as f64).round() as u64)
    }

    fn output_label(rate: f64, estimated: bool, ratio: Option<u64>) -> String {
        let prefix = if estimated { "~" } else { "" };
        let detail = ratio.map_or_else(String::new, |p| format!("  {p}%"));
        format!("{prefix}{rate:.1} FPS{detail}")
    }

    impl Sampler {
        fn panel(&self, cpu: Option<u64>) -> Panel {
            use cinder_core::i18n::text as t;
            // The title's frames: the last second's rate, large, and its
            // frame time; after the rate, in brackets, what the swap chain
            // was given while frame generation runs.
            let (mut n, mut sum) = (0u32, 0.0f32);
            for &ms in self.times.iter().rev() {
                if sum >= RATE_OVER_MS {
                    break;
                }
                (n, sum) = (n + 1, sum + ms);
            }
            let (each, name, _, streamline) = super::generation();
            let window = self.presents.front().zip(self.presents.back());
            let mut ratio = None;
            let xe_recent = window.is_some_and(|(&(_, a, _), &(_, b, _))| b.xe_generated_since(a));
            let shown = if streamline {
                (each > 1 && sum > 0.0).then(|| f64::from(n) * 1000.0 / f64::from(sum) * f64::from(each))
            } else if let Some((&(t0, c0, f0), &(t1, c1, f1))) = window
                && t1 > t0 && (each > 1 || xe_recent)
            {
                ratio = efficiency(c0, c1, f1 - f0, each);
                c1.since(c0).map(|count| count as f64 / t1.duration_since(t0).as_secs_f64())
            } else {
                None
            };
            let longest = self.times.iter().copied().fold(0.0f32, f32::max);
            let generator = if each > 1 {
                format!("{name} {each}×")
            } else if xe_recent {
                "XeSS-FG".to_owned()
            } else if !name.is_empty() {
                name.to_owned()
            } else {
                t("menu.choice.off").to_owned()
            };
            let mut title = line("CINDER  /  F9", generator, Tone::Value);
            title.band = Band::Title;
            let (rate, ms) = if n > 0 && sum > 0.0 {
                (format!("{:.1}", n as f32 * 1000.0 / sum), format!("{:.1} ms", sum / n as f32))
            } else {
                ("--".to_owned(), "-- ms".to_owned())
            };
            let head = vec![
                span(0, &rate, Tone::Heading),
                span(rate.len() as u16 * 2 + 1, t("perf.native"), Tone::Dim),
                right(ms, Tone::Value),
            ];
            let mut rows = vec![title, Row { band: Band::Head, spans: head }];
            if let Some(rate) = shown {
                let label = if ratio.is_some() { "perf.output_eff" } else { "perf.output" };
                rows.push(line(t(label), output_label(rate, streamline, ratio), Tone::Rgb(GENERATED)));
            }
            // The frames' times, a bar each, the top of the graph the
            // longest (at least 33.3 ms, a frame at 30 fps); one more than
            // half again as long as the median is a hitch.
            let mut sorted: Vec<f32> = self.times.iter().copied().collect();
            sorted.sort_by(f32::total_cmp);
            let median = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);
            let top = longest.max(1000.0 / 30.0);
            let bars = self
                .times
                .iter()
                .map(|&ms| {
                    let tone = if ms > 1.5 * median { Tone::Fixed } else { Tone::Value };
                    ((ms / top * 255.0).clamp(0.0, 255.0) as u8, tone)
                })
                .collect();
            rows.push(Row {
                band: Band::Bars(bars),
                spans: Vec::new(),
            });
            // The last minute's frames: the slowest hundredth and the
            // slowest thousandth of them, each as the mean of those
            // frames' times (at least one frame), and the longest.
            if let Some([one, tenth, longest]) = super::frame_lows(self.minute.iter().copied()) {
                rows.push(line(cinder_core::i18n::text("perf.1pct_low"), rate_and_time(one), Tone::Value));
                rows.push(line(cinder_core::i18n::text("perf.01pct_low"), rate_and_time(tenth), Tone::Value));
                rows.push(line(cinder_core::i18n::text("perf.longest"), rate_and_time(longest), Tone::Dim));
            } else {
                for key in ["perf.1pct_low", "perf.01pct_low", "perf.longest"] {
                    rows.push(line(cinder_core::i18n::text(key), "-", Tone::Dim));
                }
            }
            // The card's last second, from the frame line.
            let [busy, copied] =
                [&BUSY, &COPIED].map(|v| f32::from_bits(v.load(Ordering::Relaxed)));
            rows.push(Row { band: Band::Rule, spans: vec![] });
            let busy = if busy.is_finite() { format!("{busy:.0}%") } else { "--".into() };
            let cpu = cpu.map_or_else(|| "--".into(), |p| format!("{p}%"));
            rows.push(line("GPU  /  CPU", format!("{busy}  /  {cpu}"), Tone::Value));
            if copied.is_finite() {
                rows.push(line(t("perf.copy"), format!("{copied:.1} MB"), Tone::Text));
            }
            // Memory: the process's committed private memory, labelled
            // Commit, not RAM: it counts pages committed whether in the PC's
            // physical memory or not, so it reads above the resident figure
            // (`crate::host::private_bytes`: one counter, no walk of the
            // working set on the present thread); the card's own memory in
            // use, the target the layer aims to stay under
            // (`crate::cardmem`) and the budget, then that memory by the
            // layer's pools ([`memory`]); and the PC's memory shared with
            // the card once it is used.
            rows.push(line(t("perf.process"), format!("{:.1} GB", gb(crate::host::private_bytes())), Tone::Text));
            if let Some((used, limit)) = crate::host::system_commit() {
                let tone = if used as f64 >= limit as f64 * 0.90 { Tone::Fixed } else { Tone::Text };
                rows.push(line(t("perf.system"), format!("{:.1} / {:.1} GB", gb(used), gb(limit)), tone));
            }
            if let Some(g) = crate::host::host().and_then(|h| h.video_memory_groups()) {
                let over = |group: [u64; 4]| if group[1] > group[0] { Tone::Fixed } else { Tone::Value };
                let target = crate::cardmem::figures().map_or(g[0][0], |f| f.target());
                rows.push(line(t("perf.vram"), format!("{:.1} / {:.1} GB", gb(g[0][1]), gb(g[0][0])), over(g[0])));
                rows.push(line(t("perf.target"), size(target), Tone::Dim));
                memory(&mut rows, g[0][0], g[0][1]);
                if g[1][1] >= 1 << 29 {
                    rows.push(line(
                        cinder_core::i18n::text("perf.shared"),
                        format!("{:.1} / {:.1} GB", gb(g[1][1]), gb(g[1][0])),
                        over(g[1]),
                    ));
                }
            }
            rows.push(Row { band: Band::Rule, spans: vec![] });
            let scaler = match crate::dlss::upscaler() {
                crate::dlss::DLSS => "DLSS",
                crate::dlss::FSR => "FSR",
                crate::dlss::XESS => "XeSS",
                crate::dlss::DITTO => "DittoSR",
                _ => t("menu.choice.off"),
            };
            rows.push(line(t("setting.upscaler.label"), scaler, Tone::Value));
            let latency = if crate::xefg::active() {
                "XeLL"
            } else if crate::reflex::owns_pacing() {
                "Reflex"
            } else if crate::antilag::panel_status().is_some_and(|(on, _)| on) {
                "Anti-Lag 2"
            } else {
                t("menu.choice.off")
            };
            rows.push(line(t("look.section.latency"), latency, Tone::Text));
            let holding = if crate::frame::adaptive_holding() { "menu.choice.on" } else { "menu.choice.off" };
            rows.push(line(t("perf.hold"), t(holding), Tone::Text));
            // Host pipelines made and loaded so far; and, while any is being
            // made, those being made now and those queued behind them (the
            // queue's count holds both).
            let [made, loaded, making, waiting] = crate::pipeline::host_counts();
            rows.push(line(cinder_core::i18n::text("perf.pipelines"), format!("{}", made + loaded), Tone::Value));
            if waiting > 0 {
                let queued = waiting.saturating_sub(making);
                rows.push(line(
                    cinder_core::i18n::text("perf.compiling"),
                    cinder_core::i18n::format("perf.compiling_detail", &[&making, &queued]),
                    Tone::Fixed,
                ));
            }
            Panel { columns: COLUMNS, rows }
        }
    }

    #[cfg(test)]
    pub(in super::super) fn sample_card() -> Panel {
        use cinder_core::i18n::text as t;
        let mut title = line("CINDER  /  F9", "XeSS-FG 2×", Tone::Value);
        title.band = Band::Title;
        let mut rows = vec![
            title,
            Row { band: Band::Head, spans: vec![span(0, "60.0", Tone::Heading),
                span(9, t("perf.native"), Tone::Dim), right("16.7 ms", Tone::Value)] },
            line(t("perf.output_eff"), output_label(119.0, false, Some(98)), Tone::Rgb(GENERATED)),
            Row { band: Band::Bars((0..128).map(|i| if i == 70 { (225, Tone::Fixed) }
                else { (100 + i % 23, Tone::Value) }).collect()), spans: vec![] },
            line(t("perf.1pct_low"), rate_and_time(20.0), Tone::Value),
            line(t("perf.01pct_low"), rate_and_time(32.0), Tone::Value),
            line(t("perf.longest"), rate_and_time(39.2), Tone::Dim),
            Row { band: Band::Rule, spans: vec![] },
            line("GPU  /  CPU", "95%  /  42%", Tone::Value),
            line(t("perf.copy"), "123.4 MB", Tone::Text),
            line(t("perf.process"), "27.5 GB", Tone::Text),
            line(t("perf.system"), "32.1 / 63.0 GB", Tone::Text),
            line(t("perf.vram"), "12.3 / 15.6 GB", Tone::Value),
            line(t("perf.target"), "14.1 GB", Tone::Dim),
            Row { band: Band::Meter { parts: vec![(52000, GENERATED)], mark: Some(60000), thick: 4 }, spans: vec![] },
        ];
        for (i, key) in ["pool.streamed", "pool.textures", "pool.geometry", "perf.unnamed_vram", "perf.smaller_pools"].iter().enumerate() {
            let share = 26000 >> i;
            rows.push(line(t(key), size(u64::from(share) << 18), Tone::Text));
            rows.push(Row { band: Band::Meter { parts: vec![(share, FREE)], mark: None, thick: 2 }, spans: vec![] });
        }
        rows.extend([
            line(t("perf.shared"), "1.1 / 15.2 GB", Tone::Text),
            Row { band: Band::Rule, spans: vec![] },
            line(t("setting.upscaler.label"), "FSR", Tone::Value),
            line(t("look.section.latency"), "XeLL", Tone::Text),
            line(t("perf.hold"), t("menu.choice.off"), Tone::Text),
            line(t("perf.pipelines"), "94431", Tone::Value),
            line(t("perf.compiling"), cinder_core::i18n::format("perf.compiling_detail", &[&3, &12]), Tone::Fixed),
        ]);
        Panel { columns: COLUMNS, rows }.fit(COLUMNS)
    }

    #[cfg(test)]
    #[test]
    fn cinder_perf_counts_and_formats_measured_output() {
        let start = PresentCount::Xe { chain: 2, total: 22, extras: 10 };
        let end = PresentCount::Xe { chain: 2, total: 29, extras: 13 };
        assert_eq!(efficiency(start, end, 4, 2), Some(75));
        assert_eq!(efficiency(start, end, 0, 2), None);
        assert_eq!(efficiency(start, PresentCount::Layer(9), 4, 2), None);
        assert_eq!(efficiency(PresentCount::Proxy(2), PresentCount::Proxy(10), 4, 2), Some(100));
        assert_eq!(output_label(58.4, false, Some(75)), "58.4 FPS  75%");
        assert_eq!(output_label(60.0, true, None), "~60.0 FPS");
        assert_eq!(cpu_load((10, 25), (15, 45)), Some(75));
        assert_eq!(cpu_load((10, 25), (11, 25)), None);
    }

    #[test]
    fn two_refreshes_span_one_second_of_present_counts() {
        let start = std::time::Instant::now();
        let at = |ms| start + std::time::Duration::from_millis(ms);
        assert!(super::refresh_due(None, start));
        for ms in [0, 250, 499] {
            assert!(!super::refresh_due(Some(start), at(ms)));
        }
        assert!(super::refresh_due(Some(start), at(500)));
        assert!(!super::refresh_due(Some(at(500)), at(999)));
        assert!(super::refresh_due(Some(at(500)), at(1000)));
        assert_eq!(PRESENT_SAMPLES, 3);
    }

    #[cfg(test)]
    #[test]
    fn present_count_handles_wrap_and_source_switch() {
        let start = PresentCount::Xe { chain: 5, total: 12, extras: 4 };
        // 2x, 2x, 2x, then a single frame. Keep the total despite a zero latest multiplier.
        let end = PresentCount::Xe { chain: 5, total: 19, extras: 7 };
        let next = PresentCount::Xe { chain: 6, total: 21, extras: 8 };
        assert_eq!(end.since(start), Some(7));
        assert!(end.xe_generated_since(start));
        assert_eq!(next.since(end), None);
        assert!(!next.xe_generated_since(end));
        assert_eq!(end.since(PresentCount::Layer(12)), None);
        assert_eq!(PresentCount::Layer(10).since(PresentCount::Layer(4)), Some(6));
        assert_eq!(PresentCount::Layer(4).since(PresentCount::Layer(10)), None);
        assert_eq!(PresentCount::Proxy(2).since(PresentCount::Proxy(u32::MAX - 1)), Some(4));
        assert_eq!(PresentCount::Proxy(5).since(PresentCount::Proxy(10)), None);
        assert_eq!(PresentCount::Proxy(5).since(PresentCount::Layer(5)), None);
        assert_eq!(PresentCount::Layer(5).since(PresentCount::Proxy(5)), None);
    }
}

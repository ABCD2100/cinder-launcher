//! Opt-in diagnostics only. Capture an interval of presents, not CPU title
//! frames. Samples are raw storage, not decoded counts or proof of visibility.
use super::*;
use windows::core::Interface;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Window { Manual, Auto }

const AUTO_CROP: [f32; 4] = [0.10, 0.24, 0.62, 0.56];
static AUTO_FIRST: AtomicU64 = AtomicU64::new(0);
static AUTO_ERROR: AtomicBool = AtomicBool::new(false);

fn scheduled(first: u64, frame: u64) -> bool {
    first != 0 && frame >= first && (frame - first) % 6 < 2
}

pub(super) fn write_failed() {
    AUTO_ERROR.store(true, Relaxed);
}

pub(super) fn auto_stop(c: &Config, written: u64) -> Option<&'static str> {
    if c.probe != Some(Window::Auto) { return None; }
    if AUTO_ERROR.load(Relaxed) { return Some("error"); }
    // Leave space for the entire readback pool and the text indexes.
    (written >= c.session_cap - c.pool - (64 << 20)).then_some("limit")
}

const TREE: u64 = 60;
const CAR: u64 = 16;
const LIMIT: [u32; 2] = [4, 2];
const CAR_CROP: [f32; 4] = [0.05, 0.45, 0.60, 0.35];
static LAST: AtomicU64 = AtomicU64::new(0);
static UPSCALED: AtomicBool = AtomicBool::new(false);
static CAR_MODE: AtomicBool = AtomicBool::new(false);
static RELEASED: AtomicBool = AtomicBool::new(true);
static TAKEN: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];

fn usage() -> [u32; 2] {
    std::array::from_fn(|i| TAKEN[i].load(Relaxed))
}

pub(crate) fn upscaled() {
    UPSCALED.store(true, Relaxed);
}

fn window(s: &str) -> Option<Window> {
    if s == "AUTO2/6" { return Some(Window::Auto); }
    (s == format!("F3+{TREE},F4+{CAR}")).then_some(Window::Manual)
}

// The present thread alone starts windows. A held key never repeats, including
// across a change of foreground window. Separate adjacent sessions so delayed
// submissions cannot be mistaken for the next burst.
fn trigger(frame: u64, last: u64, taken: [u32; 2], released: bool, keys: [bool; 2]) -> Option<(bool, u64)> {
    let i = usize::from(keys[1]);
    if !released || taken[i] >= LIMIT[i] || keys[0] == keys[1] || (last != 0 && frame < last.saturating_add(12)) {
        return None;
    }
    Some((keys[1], frame.checked_add(if keys[1] { CAR } else { TREE })?))
}

pub(crate) fn label() -> Option<String> {
    if config()?.probe? == Window::Auto {
        return Some(String::from(if AUTO_ERROR.load(Relaxed) { "AUTO ERROR" }
            else if TOGGLE.load(Relaxed) { "AUTO REC" }
            else if AUTO_FIRST.load(Relaxed) == 0 { "AUTO WAIT" }
            else { "AUTO LIMIT" }));
    }
    let taken = usage();
    Some(if TOGGLE.load(Relaxed) {
        String::from(if CAR_MODE.load(Relaxed) { "REC CAR" } else { "REC TREE" })
    } else if taken == LIMIT {
        "PROBE LIMIT".into()
    } else if taken != [0, 0] && crate::queue::presented() < LAST.load(Relaxed).saturating_add(12) {
        "PROBE WAIT".into()
    } else {
        format!("F3 TREE {}  F4 CAR {}", LIMIT[0]-taken[0], LIMIT[1]-taken[1])
    })
}

pub(super) fn start(c: &Config, frame: u64) {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    if !UPSCALED.swap(false, Relaxed) || usage() == LIMIT {
        return;
    }
    if c.probe == Some(Window::Auto) {
        let first = frame + 1;
        // One session only. A capacity or I/O stop must never re-arm.
        if AUTO_FIRST.compare_exchange(0, first, Relaxed, Relaxed).is_err() { return; }
        LAST.store(u64::MAX, Relaxed);
        if !base().join(format!("record-toggle-{first}")).exists() {
            toggle_on(c, frame);
        }
        if TOGGLE.load(Relaxed) {
            tracing::info!("r4 auto: first={first}");
        } else {
            write_failed();
            tracing::warn!("r4 auto: stop=error frame={frame}");
        }
        return;
    }
    let mut pid = 0;
    // SAFETY: only use hotkeys when this process owns the foreground.
    let keys = unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_invalid() || GetWindowThreadProcessId(hwnd, Some(&mut pid)) == 0
            || pid != std::process::id() || GetAsyncKeyState(0x12) < 0
        {
            RELEASED.store(false, Relaxed);
            return;
        }
        [GetAsyncKeyState(0x72) < 0, GetAsyncKeyState(0x73) < 0]
    };
    let released = RELEASED.swap(keys == [false, false], Relaxed);
    let Some((car, end)) = trigger(frame, LAST.load(Relaxed), usage(), released, keys) else { return };
    let first = frame + 1;
    if base().join(format!("record-toggle-{first}")).exists() {
        return;
    }
    let previous = LAST.swap(end, Relaxed);
    CAR_MODE.store(car, Relaxed);
    toggle_on(c, frame);
    if !TOGGLE.load(Relaxed) {
        LAST.store(previous, Relaxed);
        return;
    }
    TAKEN[usize::from(car)].fetch_add(1, Relaxed);
    let key = if car { "F4" } else { "F3" };
    tracing::info!("r4 probe: presents {first}..={end} key={key}");
}

pub(super) fn crop(c: &Config) -> Option<[f32; 4]> {
    if c.probe.is_some() && CAR_MODE.load(Relaxed) { Some(CAR_CROP) } else { c.crop }
}

pub(super) fn finished(frame: u64) -> bool {
    frame >= LAST.load(Relaxed)
}

pub(super) fn config_from_env() -> Option<Config> {
    let probe = window(&std::env::var("NEXT_VISUAL_PROBE").ok()?)?;
    let folder = crate::capture::folder()?;
    if !folder.is_absolute() {
        return None;
    }
    // Crop is relative to each backing texture. Record both its size and
    // the active render size to avoid treating padding as part of the view.
    let crop = match std::env::var_os("NEXT_VISUAL_CROP") {
        None if probe == Window::Auto => AUTO_CROP,
        Some(_) if probe == Window::Auto => return None,
        None => [0.36, 0.24, 0.28, 0.30],
        Some(s) => parse_crop(s.to_str()?)?,
    };
    if probe == Window::Auto {
        tracing::info!("r4 auto: armed 2/6 cap=64GiB crop={crop:?}");
    } else {
        tracing::info!("r4 probe: armed key=F3 count={TREE} F4={CAR} crop={crop:?} car={CAR_CROP:?}");
    }
    Some(Config {
        probe: Some(probe),
        watch: ["55679a0547649d0b", "89d08e561897d4e5", "c1488f485ad606fb", "4fb416369fc50b6e"].map(|h| Watch {
            prefix: h.to_owned(),
            textures: false,
        }).into(),
        first: 4, copies: 144, consts: 0, ring: 0, flash: false, crop: Some(crop),
        depth: true, pool: 256 << 20, chunk: 32 << 20, backlog: 256 << 20,
        session_cap: if probe == Window::Auto { 64 << 30 } else { 1 << 30 },
    })
}

fn parse_crop(s: &str) -> Option<[f32; 4]> {
    let f: [f32; 4] = s.split(',').map(|x| x.parse::<f32>().ok()).collect::<Option<Vec<_>>>()?.try_into().ok()?;
    let [x, y, w, h] = f;
    (x >= 0. && y >= 0. && w > 0. && h > 0. && x + w <= 1. && y + h <= 1. && w*h <= 0.4).then_some(f)
}

pub(super) fn tree_active(c: &Config) -> bool {
    active(c) && !CAR_MODE.load(Relaxed)
}

pub(super) fn active(c: &Config) -> bool {
    if c.probe.is_none() || !TOGGLE.load(Relaxed) { return false; }
    let now = crate::queue::presented();
    if c.probe == Some(Window::Auto) {
        scheduled(AUTO_FIRST.load(Relaxed), now + 1)
    } else {
        !finished(now)
    }
}

// Descriptor table entries (32 bytes each), not UAV register numbers.
// Capture only the tree batch outputs and the pack/meshlet argument views.
pub(super) fn buffer_uav(program: usize, n: &Named) -> bool {
    let wanted = match program {
        0 | 1 => n.slot == 1 && (1..=4).contains(&n.entry),
        2 => n.slot == 0 && matches!(n.entry, 1 | 2),
        3 => n.slot == 0 && matches!(n.entry, 4 | 5),
        _ => false,
    };
    if !wanted { return false; }
    matches!(&n.view, View::Unordered(_, _, Some(d)) if d[1] == 1)
        || matches!(&n.view, View::Placed(true, r, _) if r[0] == 1)
}

fn sample_len(bytes: u64, left: u64, width: u64, offset: u64) -> Option<u32> {
    let len = bytes.min(4096);
    (len > 0 && len <= left && len <= width.checked_sub(offset)?).then_some(len as u32)
}

fn buffer_sample(
    list: &HostList, (id, record_frame, copies): (u64, u64, &mut Vec<TexCopy>), place: String, shadow: &Arc<crate::shadow::Shadow>,
    address: u64, bytes: u64, waited: &mut bool,
) {
    let mut copy = TexCopy {
        role: if place.starts_with("uav-") { "out" } else { "in" }, place,
        resource: address as usize, host: Arc::as_ptr(shadow) as usize, format: 0, footprint: 0,
        size: [bytes.min(u64::from(u32::MAX)) as u32, 1, 1], boxed: [0, 0, 0, 1],
        pitch: 0, rows: 1, state: 0, outcome: Outcome::Refused("unheld or out of range"),
    };
    if list.holds_copy(shadow)
        && let Some(offset) = shadow.offset_in(address)
        && let Some(len) = sample_len(bytes, shadow.left(address), shadow.host_shape().0, offset)
    {
        copy.boxed[2] = len;
        copy.pitch = len;
        let dest = with_alloc(|a| {
            frame_turn(a, record_frame);
            alloc(a, u64::from(len), record_frame, copy.tail(id), Some(copy.header()))
        });
        copy.outcome = match dest {
            Err(reason) => Outcome::Refused(reason),
            Ok((into, at, dest)) => {
                if !*waited {
                    crate::barriers::wait(list, crate::barriers::Wait::Dump);
                    *waited = true;
                }
                // SAFETY: held source; ranges bounded by the view, actual host buffer and pool chunk.
                unsafe { list.list.CopyBufferRegion(&into, at, &shadow.buffer, offset, u64::from(len)) };
                Outcome::Copied(dest)
            }
        };
    }
    copies.push(copy);
}

pub(super) fn sample_buffers(list: &HostList, token: &Token, copies: &mut Vec<TexCopy>) {
    let mut waited = false;
    for n in &token.buffers {
        let place = format!("uav-{}-{}-{}", n.stage, n.slot, n.entry);
        if let Some((found, address, bytes)) = crate::descriptor::host::buffer_copy(&n.view) {
            buffer_sample(list, (token.id, token.record_frame, copies), place, &found.shared(), address, bytes, &mut waited);
        } else {
            copies.push(TexCopy {
                role: "out", place, resource: 0, host: 0, format: 0, footprint: 0, size: [0, 1, 1],
                boxed: [0, 0, 0, 1], pitch: 0, rows: 1, state: 0, outcome: Outcome::Refused("no buffer mapping"),
            });
        }
    }
    if waited { crate::barriers::wait(list, crate::barriers::Wait::CopyAfter); }
}

fn execution(list: &HostList, program: String, what: String) -> Exec {
    Exec {
        id: NEXT.fetch_add(1, Relaxed), program, what, list: list.id(), pos: 0,
        record_frame: crate::queue::presented()+1, toggle: true, submission: 0, in_submission: 0,
        frame: 0, full: true, copies: Vec::new(), consts: Vec::new(),
    }
}

fn enqueue(mut e: Exec) {
    let mut pending = lock(&PENDING);
    let execs = pending.get_or_insert_with(HashMap::new).entry(e.list).or_default();
    e.pos = execs.len() as u32;
    execs.push(e);
}

const FOLIAGE: [&str; 5] = [
    "d9b6b0349db3f236", "dd815378fda6ddf6", "1e1cb1f01cf77868", "0ab4bb8fa081cbb1", "ec6e4c363cf9ef2b",
];

// Only non-split graphics commands. The source is the actual buffer and
// offset about to be consumed, never a guessed record in an earlier UAV.
#[allow(clippy::too_many_arguments)]
pub(crate) fn indirect(
    list: &HostList, p: &HostPipeline, kind: u32, max: u32, stride: u32, address: u64,
    args: &Arc<crate::shadow::Shadow>, counter: Option<&(Arc<crate::shadow::Shadow>, u64)>,
) {
    if max == 0 || !TOGGLE.load(Relaxed) || !matches!(kind, 0 | 1 | 10) || !config().is_some_and(tree_active) { return; }
    let Some(i) = FOLIAGE.iter().position(|&hash| p.stages.iter().any(|s| s.shader.hash == hash)) else { return };
    static SEEN: Mutex<[(u64, u32); 5]> = Mutex::new([(0, 0); 5]);
    let mut e = execution(list, format!("foliage:{}", FOLIAGE[i]),
        format!("kind={kind} max={max} stride={stride} at={address:#x} counted={}", u8::from(counter.is_some())));
    {
        let mut counts = lock(&SEEN);
        let count = &mut counts[i];
        if count.0 < e.record_frame { *count = (e.record_frame, 0); }
        if count.1 >= 4 { return; }
        count.1 += 1;
    }
    let mut waited = false;
    let len = u64::from(stride) * u64::from(max.max(1));
    buffer_sample(list, (e.id, e.record_frame, &mut e.copies), "args".into(), args, address, len, &mut waited);
    if let Some((s, addr)) = counter {
        buffer_sample(list, (e.id, e.record_frame, &mut e.copies), "count".into(), s, *addr, 4, &mut waited);
    }
    if waited { crate::barriers::wait(list, crate::barriers::Wait::CopyAfter); }
    enqueue(e);
}

pub(crate) struct Pair(Exec);

fn exact(resource: This, raw: *mut std::ffi::c_void) -> Option<Arc<crate::resource::HostTexture>> {
    let tex = crate::resource::host_copy_made(resource)?;
    (tex.texture.as_raw() == raw).then_some(tex)
}

pub(crate) fn before_fsr(
    list: &HostList, named: &[This; 7], resources: &[crate::ffx::Resource; 7], render: [u32; 2], jitter: [f32; 2],
) -> Option<Pair> {
    let c = config()?;
    if !active(c) { return None; }
    let mut e = execution(list, "amd-fsr".into(),
        format!("render={}x{} jitter={},{}", render[0], render[1], jitter[0], jitter[1]));
    let (id, record_frame) = (e.id, e.record_frame);
    // Match the final dispatch bindings after transitions and alias resolution.
    // Title shader reads have copy access added by barriers::side.
    // Let texture() use the actual DXGI footprint, not the FFX format number.
    const FFX_COPY_SOURCE: u32 = 1 << 4;
    for (slot, place) in [(0, "color"), (2, "mv"), (1, "depth")] {
        if slot != 0 && c.probe != Some(Window::Auto) && !CAR_MODE.load(Relaxed) { continue; }
        let resource = named[slot];
        let input = &resources[slot];
        if matches!(input.state & !FFX_COPY_SOURCE, crate::ffx::STATE_COMPUTE_READ | crate::ffx::STATE_PIXEL_COMPUTE_READ)
            && input.description.kind == 2
            && input.description.depth == 1
            && let Some(tex) = exact(resource, input.resource)
            && tex.rest().is_none()
            && list.last_use(&tex) == Some(crate::host::TEXTURE_READ)
        {
            e.copies.push(texture(list, c, &tex, "in", place.into(), resource as usize, id, record_frame));
        } else {
            tracing::warn!(id, place, state = input.state, desc = ?input.description, "r4 probe: skipped unverified FSR input");
        }
    }
    Some(Pair(e))
}

impl Pair {
    pub(crate) fn finish(self, list: &HostList, resource: This, raw: *mut std::ffi::c_void, seq: u64, status: u32) {
        let mut e = self.0;
        e.what.push_str(&format!(" seq={seq} status={status}"));
        if status == crate::ffx::OK && seq > 0
            && let Some(c) = config()
            && let Some(tex) = exact(resource, raw)
        {
            e.copies.push(texture(list, c, &tex, "out", "color".into(), resource as usize, e.id, e.record_frame));
        }
        enqueue(e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_present_window() {
        assert_eq!(window("F3+60,F4+16"), Some(Window::Manual));
        assert_eq!(window("AUTO2/6"), Some(Window::Auto));
        assert_eq!(window("AUTO2/5"), None);
        for s in ["", "F3+60", "F3+60,F4+17", "F3+12", "F3+60,F4+16,"] {
            assert!(window(s).is_none());
        }
    }

    #[test]
    fn automatic_adjacent_pairs() {
        assert!(!scheduled(0, 6));
        let picked: Vec<_> = (99..119).filter(|&n| scheduled(101, n)).collect();
        assert_eq!(picked, [101, 102, 107, 108, 113, 114]);
        let [x, y, w, h] = AUTO_CROP;
        assert!(x + w <= 1. && y + h <= 1. && w * h <= 0.4);
        assert!(((3840. * w).ceil() as u32 * 8).next_multiple_of(256) * ((2160. * h).ceil() as u32) < (32 << 20));
    }

    #[test]
    fn separate_bursts_require_release_and_a_gap() {
        let tree = [true, false];
        let car = [false, true];
        assert_eq!(trigger(1, 0, [0, 0], true, tree), Some((false, 61)));
        assert_eq!(trigger(70, 61, [1, 0], true, car), None);
        assert_eq!(trigger(74, 61, [1, 0], false, tree), None);
        assert_eq!(trigger(74, 61, [1, 0], true, car), Some((true, 90)));
        assert_eq!(trigger(74, 61, [1, 0], true, [true, true]), None);
        assert_eq!(trigger(74, 61, LIMIT, true, car), None);
        assert_eq!(trigger(u64::MAX, 61, [1, 0], true, tree), None);
    }

    #[test]
    fn tree_window_covers_two_seconds_at_cap() {
        assert!(TREE >= 2 * 30);
        assert!(CAR_CROP[0] + CAR_CROP[2] <= 1.0);
        assert!(CAR_CROP[1] + CAR_CROP[3] <= 1.0);
        // Worst-case 8-byte output fits a single chunk, as does D32 at render resolution.
        assert!(3840 * 2160 * 8 * 21 / 100 < 32 << 20);
        assert!(2224 * 1248 * 4 < 32 << 20);
    }

    #[test]
    fn separate_budgets() {
        let (tree, car) = ([true, false], [false, true]);
        assert_eq!(trigger(100, 80, [4, 0], true, car), Some((true, 116)));
        assert_eq!(trigger(100, 80, [4, 1], true, tree), None);
        assert_eq!(trigger(100, 80, [0, 2], true, tree), Some((false, 160)));
        assert_eq!(trigger(100, 80, [1, 2], true, car), None);
    }

    #[test]
    fn strict_crop() {
        assert!(parse_crop("0.5,0,0.5,0.5").is_some());
        for s in ["0,0,1,1", "0,0,NaN,1", "0,0,1,0", "0,0.6,0.1,0.5", "0,0,0.1,0.2,0"] {
            assert!(parse_crop(s).is_none());
        }
    }

    #[test]
    fn bounded_buffer_prefix() {
        assert_eq!(sample_len(65536, 65536, 65536, 0), Some(4096));
        assert_eq!(sample_len(32, 32, 64, 32), Some(32));
        assert_eq!(sample_len(0, 32, 64, 32), None);
        assert_eq!(sample_len(32, 31, 64, 32), None);
        assert_eq!(sample_len(32, 32, 64, 33), None);
        assert_eq!(sample_len(1, 32, 64, u64::MAX), None);
    }
}

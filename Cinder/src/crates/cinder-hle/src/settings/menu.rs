//! The settings menu over the game: toggled with F10, driven by a pad's
//! d-pad or left stick, A and B and the shoulders, or by the keyboard's
//! arrows, Enter, Escape, Tab and the page keys (`crate::modules::gameinput`
//! gives the buttons held at each of its polls). While it is open, and
//! until everything is let go after it closes, the title is given no pad
//! or keyboard input. Drawn by `cinder_gpu::overlay`.

use std::time::{Duration, Instant};

use cinder_game::settings::{Page, Target, When};
use cinder_gpu::overlay::{self, Band, Panel, Row, Span, Tone};

use crate::modules::gameinput::mouse;

use super::zh::{self, word};
use super::{Pick, QUEUED, State, file, save, share, state};

/// The menu's actions, as bits of what is held.
pub const UP: u32 = 1;
pub const DOWN: u32 = 2;
pub const LEFT: u32 = 4;
pub const RIGHT: u32 = 8;
pub const CONFIRM: u32 = 0x10;
pub const BACK: u32 = 0x20;
pub const PREV_PAGE: u32 = 0x40;
pub const NEXT_PAGE: u32 = 0x80;
pub const TOGGLE: u32 = 0x100;
/// Not the menu's: F7 switches the `first_person` option, menu open or not.
pub const FIRST_PERSON: u32 = 0x200;
/// The row picked back to its default (X on a pad, Space).
pub const RESET: u32 = 0x400;
/// Every option of the tab back to its default, asked first (Y on a pad, F).
pub const RESET_ALL: u32 = 0x800;

// The title's UI thread must not lock settings or run the overlay itself.
static OPEN_REQUEST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn request_open() {
    OPEN_REQUEST.store(true, std::sync::atomic::Ordering::Release);
}

pub(super) fn take_open_request() -> bool {
    use std::sync::atomic::Ordering;
    OPEN_REQUEST.load(Ordering::Acquire) && OPEN_REQUEST.swap(false, Ordering::AcqRel)
}

/// Whether the last press came from a pad (the new look shows its buttons).
pub fn from_pad(pad: bool) {
    if let Some(s) = state().as_mut() {
        s.menu.look.pad = pad;
    }
}

const DIRECTIONS: u32 = UP | DOWN | LEFT | RIGHT;
/// A direction held repeats after this, then this often.
const REPEAT_AFTER: Duration = Duration::from_millis(350);
const REPEAT_EVERY: Duration = Duration::from_millis(90);
/// Upper bound on post-close / post-rebind input swallowing: long enough for
/// a slow controller close chord (e.g. holding View+Menu for ~1 s so View does
/// not leak into the title and open the map), yet short enough that a genuinely
/// stuck key or button cannot permanently lock out input devices (#1254).
pub(crate) const SWALLOW_MAX: Duration = Duration::from_secs(2);

/// Tracks every digital input held when closing the F10 menu (or finishing a
/// key rebind) so held keys/buttons are swallowed until released or
/// [`SWALLOW_MAX`] elapses. Analog stick/trigger drift or unrelated inputs
/// pressed after close cannot hold input blocked (#1254).
#[derive(Clone, Debug)]
pub(crate) struct Swallow {
    actions: u32,
    pad_buttons: u32,
    vks: Vec<u8>,
    deadline: Instant,
}

impl Swallow {
    pub(crate) fn start(actions: u32, pad_buttons: u32, raw_vks: &[u8], now: Instant) -> Self {
        Self {
            actions,
            pad_buttons,
            vks: raw_vks.to_vec(),
            deadline: now + SWALLOW_MAX,
        }
    }

    fn any_held(&self, held: u32, pad_buttons: u32, raw_vks: &[u8]) -> bool {
        // Directions also come from the analog stick. Physical D-pad buttons
        // and arrow keys are already tracked by their own bits and key codes.
        (held & self.actions & !DIRECTIONS) != 0
            || (pad_buttons & self.pad_buttons) != 0
            || self.vks.iter().any(|vk| raw_vks.contains(vk))
    }

    pub(crate) fn active(&self, held: u32, pad_buttons: u32, raw_vks: &[u8], now: Instant) -> bool {
        if now >= self.deadline {
            return false;
        }
        self.any_held(held, pad_buttons, raw_vks)
    }
}

const COLUMNS: u16 = 76;
/// Options shown at once; the list scrolls past them.
const VISIBLE: usize = 14;
const LABEL_AT: u16 = 2;
const VALUE_AT: u16 = 34;
const WHEN_AT: u16 = 60;
/// Rows of the selected option's description.
const ABOUT_ROWS: usize = 2;
/// Rows of when its change takes effect.
const EFFECT_ROWS: usize = 2;

const PAGE_COUNT: usize = 5;
const TAB_SAVES: usize = 4;
const TAB_PICTURE: usize = 0;
const TAB_CONTROLS: usize = 1;
const TAB_UNTESTED: usize = 2;
const TAB_TRIGGERS: usize = 3;

/// Look sensitivity multiplier presets offered in `F10 -> Controls`.
const SENS_STEPS: &[f32] = &[
    0.20, 0.35, 0.50, 0.75, 1.00, 1.25, 1.50, 2.00, 2.50, 3.00, 4.00, 5.00,
];

/// Rows of the `Controls` tab: MnK options, rebindable actions, and Reset.
#[derive(Clone, Copy, Debug)]
enum ControlRow {
    Profile,
    Enabled,
    Sensitivity,
    InvertY,
    WheelInvert,
    VehicleAutoCenter,
    KeyboardDriving,
    Bind(usize),
    ResetDefaults,
}

fn control_rows() -> Vec<ControlRow> {
    let mut rows = vec![
        ControlRow::Profile,
        ControlRow::Enabled,
        ControlRow::Sensitivity,
        ControlRow::InvertY,
        ControlRow::WheelInvert,
        ControlRow::VehicleAutoCenter,
        ControlRow::KeyboardDriving,
    ];
    for i in 0..mouse::CONTROLS.len() {
        rows.push(ControlRow::Bind(i));
    }
    rows.push(ControlRow::ResetDefaults);
    rows
}

#[derive(Clone, Copy, Debug)]
struct Rebind {
    control_idx: usize,
    /// Wait for the Enter/A press that started rebinding to be released first.
    wait_release: bool,
}

#[derive(Default)]
pub(super) struct Menu {
    /// Persists across menu close/reopen, never across settings loads.
    switches: Switches,
    pending_upscaler: Option<(usize, Pick, Instant)>,
    open: bool,
    page: usize,
    /// Per page: the option the cursor is on and the first one shown.
    cursor: [usize; PAGE_COUNT],
    top: [usize; PAGE_COUNT],
    /// While a value is being chosen: its index in the option's picks
    /// (0 the default on settings pages).
    edit: Option<usize>,
    /// While waiting for the user to press a key to rebind.
    rebind: Option<Rebind>,
    /// Ignore navigation keys until the bound key is released after a rebind finishes.
    rebind_swallow: Option<Swallow>,
    /// After the import's file dialog closed: `(started, until)` — the menu and
    /// title get no input until every key has been up for `DIALOG_RELEASE`,
    /// bounded by `started + SWALLOW_MAX` so a stuck key cannot wedge input.
    dialog_release: Option<(Instant, Instant)>,
    /// What was held at the last poll.
    held: u32,
    /// Digital gamepad button bitmask from the current poll (for targeted close swallow).
    last_pad_buttons: u32,
    /// Raw keyboard virtual keys from the current poll (for targeted close swallow).
    last_vks: Vec<u8>,
    /// The direction repeating and when it repeats next.
    repeat: Option<(u32, Instant)>,
    /// Closed, and the title ignores everything held at close until released (bounded by `SWALLOW_MAX`).
    swallow: Option<Swallow>,
    /// A line for the next panel (a confirmation or refused change).
    pub(super) note: Option<String>,
    /// The menu's own file (style, console, see-through and the start
    /// options), as key and value; `None` until read.
    values: Option<std::collections::BTreeMap<String, String>>,
    /// Where the cursor is in the new look.
    pub(super) look: super::look::Place,
    /// The recommended settings for this PC, asked about (`super::recommend`):
    /// while it is there the menu shows it and it takes every press.
    pub(super) review: Option<super::recommend::Review>,
    /// The first start's question waits for the title's first poll of its input.
    pub(super) prompt_due: bool,
    save_rows: Vec<String>,
    scanning: Option<std::sync::mpsc::Receiver<Vec<String>>>,
}

/// The menu's own file as it stands: read once, then as changed.
fn values(s: &State) -> std::collections::BTreeMap<String, String> {
    s.menu.values.clone().unwrap_or_else(|| super::menu_values(&s.path))
}

/// A value of the menu's own file.
pub(super) fn value(s: &State, key: &str) -> Option<String> {
    match &s.menu.values {
        Some(v) => v.get(key).cloned(),
        None => super::menu_values(&s.path).remove(key),
    }
}

/// A value of the menu's own file set (`None`: taken out) and the file written.
pub(super) fn set_value(s: &mut State, key: &str, to: Option<&str>) {
    let mut v = values(s);
    match to {
        Some(to) => v.insert(key.to_owned(), to.to_owned()),
        None => v.remove(key),
    };
    let text: String = v.iter().map(|(k, x)| format!("{k} = {x}\n")).collect();
    s.menu.values = Some(v);
    if let Err(e) = save(&super::menu_path(&s.path), &text) {
        println!("settings       menu: menu file not written ({e})");
    }
}

/// Whether the classic panel is shown: it is unless the menu file asks for the new look.
pub(super) fn classic(s: &State) -> bool {
    value(s, "style").as_deref() != Some("new")
}

/// The console chosen for the next start (true: Series S).
pub(super) fn series_s(s: &State) -> bool {
    match value(s, "console").as_deref() {
        Some("series-s") => true,
        Some("series-x") => false,
        _ => crate::console::current() == crate::console::Console::SeriesS,
    }
}

/// Whether the command line fixed the console.
pub(super) fn console_fixed() -> bool {
    super::CONSOLE_FROM_COMMAND_LINE.load(std::sync::atomic::Ordering::Relaxed)
}

/// The see-through choices of the new look's background, in percent.
pub(super) const SEES: [u8; 9] = [0, 10, 20, 30, 40, 50, 60, 70, 80];
/// Darner's: a fifth of the game shows through.
pub(super) const SEE_DEFAULT: u8 = 20;

/// How much of the game shows through the new look, in percent.
pub(super) fn see(s: &State) -> u8 {
    value(s, "see").and_then(|v| v.parse().ok()).filter(|v| SEES.contains(v)).unwrap_or(SEE_DEFAULT)
}

/// The see-through set to `to` and kept in the menu's file.
pub(super) fn set_see(s: &mut State, to: u8) {
    set_value(s, "see", Some(&to.to_string()));
}

/// The other console for the next start.
pub(super) fn switch_console(s: &mut State) {
    let to = !series_s(s);
    set_value(s, "console", Some(if to { "series-s" } else { "series-x" }));
    println!("settings       menu: console at the next start -> {}", if to { "Series S" } else { "Series X" });
}

/// The other style, kept in its file.
pub(super) fn switch_style(s: &mut State) {
    let to = !classic(s);
    set_value(s, "style", Some(if to { "classic" } else { "new" }));
}

/// The options of a settings page (`TAB_PICTURE` or `TAB_UNTESTED`), by index.
fn on_page(s: &State, page: usize) -> Vec<usize> {
    let target = match page {
        TAB_PICTURE => Page::Picture,
        TAB_UNTESTED => Page::Untested,
        TAB_TRIGGERS => Page::Triggers,
        _ => return Vec::new(),
    };
    let amd = cinder_gpu::dlss::defer_upscaler_changes();
    let mut list: Vec<usize> = (0..s.opts.len())
        .filter(|&i| s.opts[i].def.page == target && s.opts[i].visible_for(amd))
        .collect();
    list.sort_by_cached_key(|&i| super::look::catalog_order(s.opts[i].def.key));
    // The first page ends with the menu's style (the way to the new look) and
    // the export and import of the settings.
    if page == TAB_PICTURE {
        list.extend([STYLE_ROW, EXPORT_ROW, IMPORT_ROW, RECOMMEND_ROW]);
    }
    list
}

/// The menu's style as a row of the classic panel (not one of the options).
const STYLE_ROW: usize = usize::MAX;
/// The settings export and import, rows of the classic panel after the style.
const EXPORT_ROW: usize = usize::MAX - 1;
const IMPORT_ROW: usize = usize::MAX - 2;
/// The recommended settings for this PC, reviewed before anything changes.
const RECOMMEND_ROW: usize = usize::MAX - 3;

/// Whether a row of a page is one of these and no option.
fn special(o: usize) -> bool {
    o >= RECOMMEND_ROW
}

/// Whether the menu is shown (the map's mouse stays out of the way while it is).
pub fn is_open() -> bool {
    super::menu_open()
}

fn nearest_sens_idx(sens: f32) -> usize {
    SENS_STEPS
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            ((*a - sens).abs())
                .partial_cmp(&((*b - sens).abs()))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map_or(4, |(i, _)| i)
}

/// How long every key must be up after the import's file dialog closed.
const DIALOG_RELEASE: Duration = Duration::from_millis(300);

/// One poll while the menu waits for the keys to come up after the file
/// dialog: the deadline to keep waiting for, or `None` when it is over. A key
/// down (the dialog's Enter, Esc, a click) puts the deadline off again.
fn release_step(until: Instant, now: Instant, anything: bool) -> Option<Instant> {
    if anything {
        Some(now + DIALOG_RELEASE)
    } else if now >= until {
        None
    } else {
        Some(until)
    }
}

/// Bounded variant of [`release_step`]: caps the post-dialog wait at
/// `started + SWALLOW_MAX` so a stuck key cannot wedge input indefinitely.
fn release_step_bounded(started: Instant, until: Instant, now: Instant, anything: bool) -> Option<Instant> {
    let cap = started + SWALLOW_MAX;
    if now >= cap {
        return None;
    }
    release_step(until.min(cap), now, anything).map(|next| next.min(cap))
}

/// Advances the post-close swallow state when the menu is closed.
/// Returns `(block_title, expired_while_held)` and clears `swallow` once
/// released or past [`SWALLOW_MAX`].
fn post_close_step(
    swallow: &mut Option<Swallow>,
    held: u32,
    pad_buttons: u32,
    raw_vks: &[u8],
    now: Instant,
) -> (bool, bool) {
    let Some(sw) = swallow.as_ref() else {
        return (false, false);
    };
    if sw.active(held, pad_buttons, raw_vks, now) {
        return (true, false);
    }
    let expired_while_held = sw.any_held(held, pad_buttons, raw_vks);
    *swallow = None;
    (false, expired_while_held)
}

/// The menu's share of a poll of the input: `held` menu actions, `pad_buttons`
/// (OR of digital button bitmasks across connected pads, excluding analog
/// stick/trigger drift), and `raw_vks` (currently held keyboard virtual keys).
/// Returns true if the title is to get no input from this poll.
pub fn input_with_state(held: u32, pad_buttons: u32, raw_vks: &[u8]) -> bool {
    let mut guard = state();
    let Some(s) = guard.as_mut() else {
        return false;
    };
    let now = Instant::now();
    if let Some(rx)=&s.menu.scanning {
        use std::sync::mpsc::TryRecvError;
        let result=match rx.try_recv() {
            Ok(rows)=>Some(rows),
            Err(TryRecvError::Disconnected)=>Some(vec![cinder_core::i18n::text("saves.error").to_owned()]),
            Err(TryRecvError::Empty)=>None,
        };
        if let Some(rows)=result {
            s.menu.scanning=None;
            s.menu.save_rows=rows;
            s.menu.cursor[TAB_SAVES]=0;
            s.menu.top[TAB_SAVES]=0;
            if s.menu.open {show(s);}
        }
    }
    s.menu.last_pad_buttons = pad_buttons;
    s.menu.last_vks.clear();
    s.menu.last_vks.extend_from_slice(raw_vks);
    // The settings import's file dialog ran on a thread of its own: take its
    // result, and give the title and the menu nothing while it is open.
    if let Some(result) = share::take_picked() {
        s.menu.pending_upscaler = None;
        let note = share::finish_pick(s, result);
        s.menu.note = Some(note);
        s.menu.held = held;
        s.menu.dialog_release = Some((now, now + DIALOG_RELEASE));
        if s.menu.open {
            show(s);
        }
        return true;
    }
    if share::picking() {
        s.menu.held = held;
        return true;
    }
    if let Some((started, until)) = s.menu.dialog_release {
        let dialog_held = held != 0 || pad_buttons != 0 || !raw_vks.is_empty();
        s.menu.dialog_release = release_step_bounded(started, until, now, dialog_held).map(|next| (started, next));
        // The wait can end by the cap with a key still down: remember it as
        // held, so the next poll does not take it for a fresh press.
        s.menu.held = held;
        return true;
    }
    // While listening for a keybind press, capture the next keyboard key.
    if s.menu.open
        && let Some(mut rb) = s.menu.rebind
    {
        if rb.wait_release {
            let _ = mouse::take_rebind_mouse_vk();
            if (held & CONFIRM) == 0 && raw_vks.is_empty() {
                rb.wait_release = false;
                s.menu.rebind = Some(rb);
            }
            s.menu.held = held;
            return true;
        }
        // Prefer a side/middle mouse button click or non-modifier keyboard key
        // if multiple keys are held at once, while still allowing standalone
        // Shift / Ctrl / Alt bindings.
        let is_modifier = |vk: u8| matches!(vk, 0x10..=0x12 | 0xA0..=0xA5);
        let key_vk = mouse::take_rebind_mouse_vk()
            .or_else(|| {
                raw_vks
                    .iter()
                    .copied()
                    .find(|&vk| vk != 0x79 && !is_modifier(vk))
            })
            .or_else(|| raw_vks.iter().copied().find(|&vk| vk != 0x79));
        if let Some(vk) = key_vk {
            s.menu.rebind = None;
            mouse::set_capturing_rebind(false);
            s.menu.rebind_swallow = Some(Swallow::start(held, pad_buttons, raw_vks, now));
            s.menu.held = held;
            let meta = mouse::CONTROLS[rb.control_idx];
            if vk == 0x1B {
                s.menu.note = Some(word("Rebind cancelled.", "已取消重新绑定。").to_owned());
            } else if vk == 0x2E {
                match mouse::clear_control(meta.key) {
                    Ok(_) if zh::active() => {
                        s.menu.note = Some(format!("已清除并保存「{}」的绑定。", binding_label(&meta).0));
                    }
                    Ok(path) => {
                        s.menu.note = Some(format!(
                            "Cleared {} (saved to {}).",
                            meta.label,
                            path.file_name().unwrap_or_default().to_string_lossy()
                        ));
                    }
                    Err(_) if zh::active() => {
                        s.menu.note = Some(format!("已清除「{}」的绑定，但保存失败。", binding_label(&meta).0));
                    }
                    Err(e) => {
                        s.menu.note = Some(format!("Cleared {} (save failed: {e}).", meta.label));
                    }
                }
            } else if meta.key == "nitro" && matches!(vk, 1 | 2 | 4..=6) {
                s.menu.note = Some(word("Nitro needs a keyboard key.", "氮气加速需绑定键盘按键。").into());
            } else {
                match mouse::rebind_control(meta.key, vk) {
                    Ok((name, path)) => {
                        println!(
                            "controls       rebound {} -> {} (written to {})",
                            meta.key,
                            name,
                            path.display()
                        );
                        s.menu.note = if zh::active() {
                            Some(format!("已将「{}」绑定到 {} 并保存。", binding_label(&meta).0, key_name(&name)))
                        } else { Some(format!(
                            "Bound {} -> {name} (saved to {}).",
                            meta.label,
                            path.file_name().unwrap_or_default().to_string_lossy()
                        )) };
                    }
                    Err(_) if zh::active() => {
                        s.menu.note = Some(format!("「{}」的新绑定已生效，但保存失败。", binding_label(&meta).0));
                    }
                    Err(e) => {
                        s.menu.note = Some(format!(
                            "Bound {} live, but could not save controls.ini ({e}).",
                            meta.label
                        ));
                    }
                }
            }
            show(s);
        }
        return true;
    }

    if s.menu.open
        && let Some(ref sw) = s.menu.rebind_swallow
    {
        if !sw.active(held, pad_buttons, raw_vks, now) {
            s.menu.rebind_swallow = None;
            s.menu.held = held;
        } else {
            s.menu.held = held;
            return true;
        }
    }

    // The first start's question (`super::recommend::offer`): shown once the
    // title polls its input, what is held now not taken as a press.
    if s.menu.prompt_due && !s.menu.open {
        s.menu.prompt_due = false;
        if super::recommend::open(s, true) {
            s.menu.open = true;
            super::set_menu_open(true);
            s.menu.swallow = None;
            s.menu.held = held;
            show(s);
            return true;
        }
    }

    let pressed = held & !s.menu.held;
    s.menu.held = held;
    if take_open_request() && !s.menu.open && pressed & TOGGLE == 0 {
        // The Accept which opened the pause row is already in menu.held.
        s.menu.open = true;
        super::set_menu_open(true);
        s.menu.swallow = None;
        show(s);
        return true;
    }
    if pressed & FIRST_PERSON != 0
        && let Some(o) = s.opts.iter().position(|o| o.def.target == Target::FirstPerson)
    {
        // Its choices are off, on.
        change(s, o, Some(usize::from(!crate::firstperson::on())));
        if s.menu.open {
            show(s);
        }
    }
    if pressed & TOGGLE != 0 {
        if s.menu.open {
            close(s);
        } else {
            s.menu.open = true;
            super::set_menu_open(true);
            s.menu.swallow = None;
            show(s);
        }
        return true;
    }
    if !s.menu.open {
        let snapshot = s.menu.swallow.as_ref().map(|sw| (sw.actions, sw.pad_buttons));
        let (block, expired_while_held) = post_close_step(&mut s.menu.swallow, held, pad_buttons, raw_vks, now);
        if expired_while_held && let Some((actions, sw_pad)) = snapshot {
            tracing::warn!(
                actions = held & actions,
                pad_buttons = pad_buttons & sw_pad,
                "settings menu: post-close input swallow expired after {} ms with closing input still held",
                SWALLOW_MAX.as_millis()
            );
        }
        return block;
    }
    // Use fresh presses, never a held direction's auto-repeat.
    if s.menu.pending_upscaler.is_some() {
        if finish_confirmation(s, pressed, now) { show(s); }
        return true;
    }
    let mut act = pressed;
    match s.menu.repeat {
        _ if pressed & DIRECTIONS != 0 => {
            let d = pressed & DIRECTIONS;
            s.menu.repeat = Some((d & d.wrapping_neg(), now + REPEAT_AFTER));
        }
        Some((d, _)) if held & d == 0 => s.menu.repeat = None,
        Some((d, at)) if now >= at => {
            act |= d;
            s.menu.repeat = Some((d, now + REPEAT_EVERY));
        }
        _ => {}
    }
    if act != 0 {
        act_on(s, act);
        if s.menu.open {
            show(s);
        }
    }
    true
}

pub(super) fn close(s: &mut State) {
    s.menu.open = false;
    s.menu.save_rows.clear();
    s.menu.scanning = None;
    s.menu.pending_upscaler = None;
    s.menu.review = None;
    s.menu.look.choosing = None;
    super::set_menu_open(false);
    s.menu.edit = None;
    s.menu.rebind = None;
    s.menu.rebind_swallow = None;
    s.menu.dialog_release = None;
    mouse::set_capturing_rebind(false);
    s.menu.repeat = None;
    s.menu.note = None;
    s.menu.swallow = Some(Swallow::start(
        s.menu.held,
        s.menu.last_pad_buttons,
        &s.menu.last_vks,
        Instant::now(),
    ));
    overlay::hide();
}

fn keep_cursor_in_view(s: &mut State) {
    let page = s.menu.page;
    let at = s.menu.cursor[page];
    let top = &mut s.menu.top[page];
    if at < *top {
        *top = at;
    } else if at >= *top + VISIBLE {
        *top = at + 1 - VISIBLE;
    }
}

fn act_on(s: &mut State, act: u32) {
    if s.menu.review.is_some() {
        super::recommend::act_on(s, act);
        return;
    }
    if !classic(s) {
        super::look::act_on(s, act);
        return;
    }
    let page = s.menu.page;
    if page == TAB_SAVES {
        if act & (LEFT | PREV_PAGE)!=0 { s.menu.page=TAB_TRIGGERS; }
        else if act & (RIGHT | NEXT_PAGE)!=0 {s.menu.page=TAB_PICTURE;}
        else {save_action(s,act);}
        return;
    }
    if page == TAB_CONTROLS {
        act_on_controls(s, act);
        return;
    }
    let list = on_page(s, page);
    let at = s.menu.cursor[page].min(list.len().saturating_sub(1));
    let Some(&o) = list.get(at) else { return };
    s.menu.note = None;
    if o == STYLE_ROW && act & CONFIRM != 0 {
        switch_style(s);
        return;
    }
    if o == EXPORT_ROW && act & CONFIRM != 0 {
        s.menu.note = Some(share::export(s));
        return;
    }
    if o == IMPORT_ROW && act & CONFIRM != 0 {
        s.menu.note = Some(share::start_import(s));
        return;
    }
    if o == RECOMMEND_ROW && act & CONFIRM != 0 {
        super::recommend::open(s, false);
        return;
    }
    if let Some(e) = s.menu.edit.filter(|_| !special(o)) {
        let n = s.opts[o].menu_picks().count();
        if act & (UP | LEFT) != 0 {
            s.menu.edit = Some((e + n - 1) % n);
        } else if act & (DOWN | RIGHT) != 0 {
            s.menu.edit = Some((e + 1) % n);
        } else if act & CONFIRM != 0 {
            s.menu.edit = None;
            let pick = s.opts[o].menu_picks().nth(e);
            if let Some(to) = pick { interactive_change(s, o, to); }
        } else if act & BACK != 0 {
            s.menu.edit = None;
        }
        return;
    }
    if act & UP != 0 {
        s.menu.cursor[page] = (at + list.len() - 1) % list.len();
    } else if act & DOWN != 0 {
        s.menu.cursor[page] = (at + 1) % list.len();
    } else if act & (LEFT | PREV_PAGE) != 0 {
        s.menu.page = (page + PAGE_COUNT - 1) % PAGE_COUNT;
    } else if act & (RIGHT | NEXT_PAGE) != 0 {
        s.menu.page = (page + 1) % PAGE_COUNT;
    } else if act & CONFIRM != 0 && !special(o) {
        if s.opts[o].unavailable() {
            s.menu.note = Some(cinder_core::i18n::text("menu.status.no_hooks").to_owned());
            return;
        }
        match s.opts[o].def.env.filter(|_| s.opts[o].env.is_some()) {
            Some(var) => {
                s.menu.note = Some(cinder_core::i18n::format("menu.note.fixed_by_env", &[&var]));
            }
            None => s.menu.edit = Some(s.opts[o].menu_position().1),
        }
    } else if act & BACK != 0 {
        close(s);
        return;
    }
    keep_cursor_in_view(s);
}

fn control_choice_count(row: ControlRow) -> usize {
    match row {
        ControlRow::Enabled
        | ControlRow::InvertY
        | ControlRow::WheelInvert
        | ControlRow::KeyboardDriving
        | ControlRow::ResetDefaults => 2,
        ControlRow::VehicleAutoCenter | ControlRow::Profile => 3,
        ControlRow::Sensitivity => SENS_STEPS.len(),
        ControlRow::Bind(_) => 0,
    }
}

fn control_current_edit_idx(row: ControlRow) -> usize {
    match row {
        ControlRow::Profile => mouse::Profile::ALL
            .iter()
            .position(|&p| p == mouse::profile())
            .unwrap_or(0),
        ControlRow::Enabled => usize::from(mouse::live_enabled()),
        ControlRow::Sensitivity => nearest_sens_idx(mouse::look_sensitivity()),
        ControlRow::InvertY => usize::from(mouse::look_invert_y()),
        ControlRow::WheelInvert => usize::from(mouse::wheel_invert()),
        ControlRow::VehicleAutoCenter => match mouse::vehicle_auto_center_mode() {
            mouse::AutoCenterMode::Off => 0,
            mouse::AutoCenterMode::Auto => 1,
            mouse::AutoCenterMode::On => 2,
        },
        ControlRow::KeyboardDriving => usize::from(mouse::keyboard_driving_wanted()),
        ControlRow::ResetDefaults => 0,
        ControlRow::Bind(_) => 0,
    }
}

fn profile_label(profile: mouse::Profile) -> &'static str {
    word(profile.label(), match profile {
        mouse::Profile::Classic => "经典键鼠（默认）",
        mouse::Profile::Modern => "现代键鼠",
        mouse::Profile::Custom => "自定义",
    })
}

fn binding_label(meta: &mouse::ControlMeta) -> (&'static str, &'static str) {
    if zh::active() && let Some(pair) = zh::control(meta.key) {
        return pair;
    }
    (meta.label, meta.about)
}

fn key_name(name: &str) -> &str {
    if !zh::active() { return name; }
    match name {
        "none" | "(unbound)" | "unbound" => "未绑定",
        "(unknown)" => "未知",
        "Mouse3" => "鼠标中键",
        "Mouse4" => "鼠标侧键 4",
        "Mouse5" => "鼠标侧键 5",
        _ => name,
    }
}

pub(super) fn binding(key: &str) -> String {
    mouse::format_binding(key).split(", ").map(key_name).collect::<Vec<_>>().join(", ")
}

fn control_edit_choice_text(row: ControlRow, idx: usize) -> String {
    match row {
        ControlRow::Profile => profile_label(mouse::Profile::ALL[idx.min(mouse::Profile::ALL.len() - 1)]).to_owned(),
        ControlRow::Enabled
        | ControlRow::InvertY
        | ControlRow::WheelInvert => {
            if idx == 0 {
                word("off", "关").to_owned()
            } else {
                word("on", "开").to_owned()
            }
        }
        ControlRow::KeyboardDriving => cinder_core::i18n::text(if idx == 0 {
            "menu.choice.off"
        } else {
            "menu.choice.on"
        })
        .to_owned(),
        ControlRow::VehicleAutoCenter => match idx {
            0 => word("off", "关").to_owned(),
            1 => word("auto (1.5s)", "自动（1.5 秒）").to_owned(),
            _ => word("on", "开").to_owned(),
        },
        ControlRow::Sensitivity => format!("{:.2}", SENS_STEPS[idx.min(SENS_STEPS.len() - 1)]),
        ControlRow::ResetDefaults => match idx {
            1 => word("Classic PC", "经典键鼠").to_owned(),
            _ => word("cancel", "取消").to_owned(),
        },
        ControlRow::Bind(_) => String::new(),
    }
}

fn apply_control_edit(s: &mut State, row: ControlRow, idx: usize) {
    let res = match row {
        ControlRow::Profile => {
            let p = mouse::Profile::ALL[idx.min(mouse::Profile::ALL.len() - 1)];
            if p == mouse::profile() {
                return;
            }
            mouse::set_profile(p).map(|path| {
                format!(
                    "Controls profile -> {} ({}){}",
                    p.label(),
                    path.file_name().unwrap_or_default().to_string_lossy(),
                    if p == mouse::Profile::Custom {
                        ": bindings kept."
                    } else {
                        ": all bindings replaced."
                    }
                )
            })
        }
        ControlRow::Enabled => {
            let on = idx != 0;
            mouse::set_live_enabled(on).map(|p| {
                format!(
                    "Mouse & keyboard -> {} ({})",
                    if on { "on" } else { "off" },
                    p.file_name().unwrap_or_default().to_string_lossy()
                )
            })
        }
        ControlRow::Sensitivity => {
            let sens = SENS_STEPS[idx.min(SENS_STEPS.len() - 1)];
            mouse::set_sensitivity(sens).map(|p| {
                format!(
                    "Mouse sensitivity -> {sens:.2} ({})",
                    p.file_name().unwrap_or_default().to_string_lossy()
                )
            })
        }
        ControlRow::InvertY => {
            let on = idx != 0;
            mouse::set_invert_y(on).map(|p| {
                format!(
                    "Invert mouse Y -> {} ({})",
                    if on { "on" } else { "off" },
                    p.file_name().unwrap_or_default().to_string_lossy()
                )
            })
        }
        ControlRow::WheelInvert => {
            let on = idx != 0;
            mouse::set_wheel_invert(on).map(|p| {
                format!(
                    "Invert wheel scroll -> {} ({})",
                    if on { "on" } else { "off" },
                    p.file_name().unwrap_or_default().to_string_lossy()
                )
            })
        }
        ControlRow::VehicleAutoCenter => {
            let mode = match idx {
                0 => mouse::AutoCenterMode::Off,
                1 => mouse::AutoCenterMode::Auto,
                _ => mouse::AutoCenterMode::On,
            };
            mouse::set_vehicle_auto_center_mode(mode).map(|p| {
                format!(
                    "Vehicle auto-center -> {} ({})",
                    mode.as_str(),
                    p.file_name().unwrap_or_default().to_string_lossy()
                )
            })
        }
        ControlRow::KeyboardDriving => {
            let on = idx != 0;
            mouse::set_keyboard_driving(on).map(|p| {
                let value = cinder_core::i18n::text(if on { "menu.choice.on" } else { "menu.choice.off" });
                let file = p.file_name().unwrap_or_default().to_string_lossy();
                cinder_core::i18n::format(
                    "controls.saved.keyboard_driving",
                    &[&value, &file],
                )
            })
        }
        ControlRow::ResetDefaults => match idx {
            1 => mouse::reset_defaults().map(|p| {
                format!(
                    "Reset all controls to Classic PC defaults ({}).",
                    p.file_name().unwrap_or_default().to_string_lossy()
                )
            }),
            _ => return,
        },
        ControlRow::Bind(_) => return,
    };
    match res {
        Ok(msg) => {
            println!("controls       menu: {msg}");
            s.menu.note = Some(if zh::active() {
                let (label, value, _, _) = control_row_info(row);
                match row {
                    ControlRow::Profile if mouse::profile() == mouse::Profile::Custom => format!("已切换为{value}，保留当前绑定。"),
                    ControlRow::Profile => format!("已切换为{value}，已替换全部绑定。"),
                    ControlRow::ResetDefaults => "已恢复经典键鼠布局和默认鼠标设置。".to_owned(),
                    _ => format!("{label}：{value}（已保存）"),
                }
            } else { msg });
        }
        Err(_) if zh::active() => {
            s.menu.note = Some("设置已生效，但未能保存到 controls.ini。".to_owned());
        }
        Err(e) => {
            s.menu.note = Some(format!(
                "Applied live, but failed to save controls.ini ({e})."
            ));
        }
    }
}

/// Changes keyboard driving from either menu style. It applies at once.
pub(super) fn set_keyboard_driving(s: &mut State, on: bool) {
    apply_control_edit(s, ControlRow::KeyboardDriving, usize::from(on));
}

pub(super) fn start_rebind(s: &mut State, control_idx: usize) {
    mouse::set_capturing_rebind(true);
    s.menu.rebind = Some(Rebind { control_idx, wait_release: true });
    let hint = if mouse::CONTROLS[control_idx].key == "nitro" {
        cinder_core::i18n::text("controls.nitro.about")
    } else {
        word("Press any keyboard key or Mouse3/4/5 (Esc cancels, Del clears).", "按键盘键、鼠标中键或侧键绑定，Esc 取消，Del 清除。")
    };
    s.menu.note = Some(hint.to_owned());
}

fn act_on_controls(s: &mut State, act: u32) {
    let rows = control_rows();
    let at = s.menu.cursor[TAB_CONTROLS].min(rows.len().saturating_sub(1));
    let Some(&cur) = rows.get(at) else { return };
    s.menu.note = None;

    if let Some(e) = s.menu.edit {
        let n = control_choice_count(cur);
        if act & (UP | LEFT) != 0 {
            s.menu.edit = Some((e + n - 1) % n);
        } else if act & (DOWN | RIGHT) != 0 {
            s.menu.edit = Some((e + 1) % n);
        } else if act & CONFIRM != 0 {
            s.menu.edit = None;
            apply_control_edit(s, cur, e);
        } else if act & BACK != 0 {
            s.menu.edit = None;
        }
        return;
    }

    if act & UP != 0 {
        s.menu.cursor[TAB_CONTROLS] = (at + rows.len() - 1) % rows.len();
    } else if act & DOWN != 0 {
        s.menu.cursor[TAB_CONTROLS] = (at + 1) % rows.len();
    } else if act & (LEFT | PREV_PAGE) != 0 {
        s.menu.page = (TAB_CONTROLS + PAGE_COUNT - 1) % PAGE_COUNT;
    } else if act & (RIGHT | NEXT_PAGE) != 0 {
        s.menu.page = (TAB_CONTROLS + 1) % PAGE_COUNT;
    } else if act & CONFIRM != 0 {
        match cur {
            ControlRow::Enabled if mouse::controls_mode() == mouse::ControlsMode::Pad => {
                s.menu.note = Some(
                    word("Fixed by CINDER_CONTROLS=pad in the environment: not changed here.", "环境变量 CINDER_CONTROLS=pad 已锁定此项。").to_owned(),
                );
            }
            ControlRow::Bind(control_idx) => {
                start_rebind(s, control_idx);
            }
            _ => {
                s.menu.edit = Some(control_current_edit_idx(cur));
            }
        }
    } else if act & BACK != 0 {
        close(s);
        return;
    }
    keep_cursor_in_view(s);
}

#[derive(Default)]
struct Switches {
    ready: Vec<u32>,
    last: Option<Instant>,
}

/// Called once for each successful prepare, before title threads start.
pub fn upscaler_ready(id: u32) {
    if let Some(s) = state().as_mut() {
        s.menu.switches.ready.push(id);
    }
}

impl Switches {
    // Mirror dlss::asked_upscaler. A different spelling of the same request
    // (including automatic selection or fallback to the title) needs no reset.
    fn backend(&self, value: Option<f64>) -> u32 {
        use cinder_gpu::dlss::{DLSS, FSR, OWN};
        match value {
            Some(v) => self.ready.iter().copied().find(|&id| id == v as u32),
            None => [DLSS, FSR].into_iter().find(|id| self.ready.contains(id)),
        }
        .unwrap_or(OWN)
    }

    fn active(&self, opts: &[super::Opt]) -> bool {
        opts.iter()
            .find(|o| o.def.target == Target::Upscaler)
            .is_some_and(|o| self.backend(o.written()) != cinder_gpu::dlss::OWN)
    }

    fn live_change(&self, opts: &[super::Opt], o: usize, to: Pick, when: When) -> bool {
        let opt = &opts[o];
        if when != When::Reset || opt.env.is_some() || opt.wanted == to {
            return false;
        }
        let value = to.map(|i| opt.def.choices[i].value);
        match opt.def.target {
            Target::Upscaler => self.backend(opt.written()) != self.backend(value),
            Target::UpscalerScale => {
                self.active(opts) && opt.written().unwrap_or(0.5) as f32 != value.unwrap_or(0.5) as f32
            }
            _ => false,
        }
    }
}

pub(super) fn live_upscaler_active(s: &State) -> bool {
    s.menu.switches.active(&s.opts)
}

/// An import or tab reset can set both backend and scale in one action.
#[derive(Default)]
pub(super) struct Batch {
    allowed: Option<bool>,
}

impl Batch {
    fn admit(&mut self, switches: &mut Switches, now: Instant) -> bool {
        let allowed = *self.allowed.get_or_insert_with(|| {
            switches.last.is_none_or(|last| now.saturating_duration_since(last) >= Duration::from_millis(1200))
        });
        if allowed {
            switches.last = Some(now);
        }
        allowed
    }
}

/// Stages one option change into `s.file` and live/queued state without yet
/// persisting to disk, returning the log fields `(key, was, now, when)`.
fn apply_one(s: &mut State, o: usize, to: Pick, timing: When) -> Option<(&'static str, String, String, String)> {
    let scale_idle = s.opts[o].def.target == Target::UpscalerScale && !s.menu.switches.active(&s.opts);
    let opt = &mut s.opts[o];
    if opt.wanted == to || opt.unavailable() {
        return None;
    }
    let (was, def) = (opt.text(opt.wanted).to_owned(), opt.def);
    opt.wanted = to;
    let text = to.map_or("default", |i| def.choices[i].text);
    s.file.set(def.key, text, def.page);
    let now = opt.text(to).to_owned();
    let when = match timing {
        w @ (When::Now | When::Reset) if !def.target.in_block() => {
            opt.running = to;
            // Even an unused scale would raise a GPU reset. Keep it for
            // the next external upscaler, submitting both requests together.
            if !scale_idle {
                if def.target == Target::Upscaler
                    && s.menu.switches.backend(opt.written()) != cinder_gpu::dlss::OWN
                    && let Some(scale) = s.opts.iter().find(|o| o.def.target == Target::UpscalerScale)
                {
                    super::ours(Target::UpscalerScale, scale.written());
                }
                super::ours(def.target, to.map(|i| def.choices[i].value));
            }
            if scale_idle {
                "when an external upscaler is enabled"
            } else if w == When::Now {
                "at once, by the layer"
            } else {
                "at the title's frame reset, which the layer asks for"
            }
            .to_owned()
        }
        w @ (When::Now | When::Reset) => {
            opt.queued = Some(to);
            QUEUED.store(true, std::sync::atomic::Ordering::Release);
            if w == When::Now {
                "at once"
            } else {
                "at once, by the title's frame reset"
            }
            .to_owned()
        }
        When::Start(why) => format!("at the next start ({why})"),
    };
    Some((def.key, was, now, when))
}

const CONFIRM_FOR: Duration = Duration::from_secs(5);

/// Only individual F10 choices need another press. Imports, recommendations
/// and tab resets have their own acceptance step.
pub(super) fn interactive_change(s: &mut State, o: usize, to: Pick) {
    let opt = &s.opts[o];
    if !matches!(opt.def.target, Target::Upscaler | Target::UpscalerScale) {
        change(s, o, to);
        return;
    }
    if opt.wanted == to || opt.env.is_some() || opt.unavailable() { return; }
    let (when, _) = when_text(opt.when(s.live));
    s.menu.note = Some(cinder_core::i18n::format("menu.note.upscaler_confirm", &[&opt.display_text(to), &when]));
    s.menu.repeat = None;
    s.menu.pending_upscaler = Some((o, to, Instant::now() + CONFIRM_FOR));
}

/// Returns whether the overlay needs refreshing. Expiration wins over a
/// simultaneous confirmation. Recheck the policy and environment on commit.
fn finish_confirmation(s: &mut State, pressed: u32, now: Instant) -> bool {
    let Some((o, to, until)) = s.menu.pending_upscaler else { return false };
    if pressed == 0 && now < until { return false; }
    s.menu.pending_upscaler = None;
    s.menu.note = None;
    if pressed == CONFIRM && now < until { change(s, o, to); }
    true
}

/// The file's value of option `o` becomes `to`, written to the file once and
/// given to the title at once or at the next start.
pub(super) fn change(s: &mut State, o: usize, to: Pick) -> bool {
    change_in(s, o, to, &mut Batch::default())
}

pub(super) fn change_in(s: &mut State, o: usize, to: Pick, batch: &mut Batch) -> bool {
    let timing = s.opts[o].when(s.live);
    change_at(s, o, to, batch, timing, Instant::now())
}

// Keep the packaged launcher's independent XeFG selector in step with a
// saved F10 edit. Do not touch custom data roots or grant patch permission.
fn xe_options(text: &str, mult: u32) -> std::io::Result<String> {
    if !matches!(mult, 2 | 3 | 4 | 6) {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "unsupported xefg_mult"));
    }
    let mut out = String::new();
    let mut found = false;
    for line in text.split_inclusive('\n') {
        let body = line.split([';', '#']).next().unwrap_or_default();
        if let Some((key, value)) = body.split_once('=')
            && key.trim_start_matches('\u{feff}').trim().eq_ignore_ascii_case("xefg_mult")
        {
            if found || !matches!(value.trim(), "2" | "3" | "4" | "6") {
                return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "ambiguous xefg_mult"));
            }
            found = true;
            let start = key.len() + 1 + value.len() - value.trim_start().len();
            out.push_str(&line[..start]);
            out.push_str(&mult.to_string());
            out.push_str(&line[start + value.trim().len()..]);
        } else {
            out.push_str(line);
        }
    }
    if !found && mult != 2 {
        let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
        if !out.is_empty() && !out.ends_with('\n') { out.push_str(newline); }
        out.push_str(&format!("xefg_mult = {mult}{newline}"));
    }
    Ok(out)
}

// Validate the sibling before changing the live choice or either file.
fn xe_edit(s: &State, o: usize, to: Pick, exe: &std::path::Path) -> std::io::Result<Option<(std::path::PathBuf, String)>> {
    let choice = |target| {
        let (index, opt) = s.opts.iter().enumerate().find(|(_, opt)| opt.def.target == target)?;
        if opt.env.is_some() { return None; }
        if index == o { to.map(|i| opt.def.choices[i].value) } else { opt.written() }
    };
    if choice(Target::FrameGenerator) != Some(5.0) { return Ok(None); }
    let count = choice(Target::FrameGeneration).unwrap_or_default() as u32;
    if count == 0 { return Ok(None); }
    xe_pair(exe, &s.path, count)
}

fn xe_pair(exe: &std::path::Path, settings: &std::path::Path, count: u32) -> std::io::Result<Option<(std::path::PathBuf, String)>> {
    let Some(root) = exe.parent().and_then(|p| p.parent()) else { return Ok(None) };
    let path = root.join("options.ini");
    if !path.is_file() || !exe.parent().is_some_and(|p| p.ends_with("bin")) { return Ok(None); }
    let expected = root.join("data/7952987A/settings.ini");
    if !expected.is_file() || settings.canonicalize()? != expected.canonicalize()? { return Ok(None); }
    let before = std::fs::read_to_string(&path)?;
    let after = xe_options(&before, cinder_gpu::dlssfg::xe_multiplier(count))?;
    Ok((after != before).then_some((path, after)))
}

#[test]
fn xe_packaged_pair_preserves_permissions_and_ignores_custom_roots() {
    let root = std::env::temp_dir().join(format!("cinder-xepair-{}-{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    let exe = root.join("bin/test.exe");
    let settings = root.join("data/7952987A/settings.ini");
    let options = root.join("options.ini");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    let old = "\u{feff}xefg_mult = 2 # note\r\nxefg_unlock=off\r\nxefg_pacing=on";
    std::fs::write(&options, old).unwrap();
    std::fs::write(&settings, "frame_generator=xess\nframe_generation=4x").unwrap();
    assert!(xe_pair(&exe, &options, 3).unwrap().is_none());
    assert_eq!(std::fs::read_to_string(&options).unwrap(), old);
    let (path, text) = xe_pair(&exe, &settings, 3).unwrap().unwrap();
    save(&path, &text).unwrap();
    assert_eq!(std::fs::read_to_string(&options).unwrap(), old.replacen('2', "4", 1));
    let invalid = "xefg_mult=2 # note\nxefg_mult=3";
    std::fs::write(&options, invalid).unwrap();
    assert!(xe_pair(&exe, &settings, 1).is_err());
    assert_eq!(std::fs::read_to_string(&options).unwrap(), invalid);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn xe_options_preserve_unrelated_bytes_and_never_authorize_unlock() {
    let old = "\u{feff}XeFg_Mult = 2  ; test\r\nxefg_unlock = off\r\n";
    assert_eq!(xe_options(old, 6).unwrap(), old.replacen('2', "6", 1));
    let old = "\u{feff}\tXeFg_Mult \t= 2\t # 注释 ; xefg_mult=3\r\nxefg_unlock = on\r\nxefg_pacing=off";
    assert_eq!(xe_options(old, 4).unwrap(), old.replacen('2', "4", 1));
    assert_eq!(xe_options("x=1", 2).unwrap(), "x=1");
    assert_eq!(xe_options("# xefg_mult=2\r\nx=1", 6).unwrap(), "# xefg_mult=2\r\nx=1\r\nxefg_mult = 6\r\n");
    for bad in ["", "  # empty", "2a", "02", "4 3", "2=3", "2# ok\n XeFG_MULT=4; duplicate"] {
        assert!(xe_options(&format!("xefg_mult={bad}"), 3).is_err(), "{bad}");
    }
    assert_eq!(xe_options("x=1", 3).unwrap(), "x=1\nxefg_mult = 3\n");
    assert!(xe_options("xefg_mult=5", 3).is_err());
    assert!(xe_options("xefg_mult=2", 5).is_err());
    assert!(xe_options("xefg_mult=2\nxefg_mult=6", 3).is_err());
}

fn change_at(s: &mut State, o: usize, to: Pick, batch: &mut Batch, timing: When, now: Instant) -> bool {
    change_from(s, o, to, batch, timing, now, std::env::current_exe)
}

fn change_from(
    s: &mut State, o: usize, to: Pick, batch: &mut Batch, timing: When, now: Instant,
    executable: impl FnOnce() -> std::io::Result<std::path::PathBuf>,
) -> bool {
    if matches!(s.opts[o].def.target, Target::FrameGeneration | Target::FrameGenerator)
        && (to.is_some_and(|i| i >= s.opts[o].def.choices.len()) || s.opts[o].env.is_some())
    {
        return false;
    }
    if s.opts[o].env.is_some()
        && matches!(s.opts[o].def.target, Target::Upscaler | Target::UpscalerScale | Target::HeatHaze | Target::Density(_))
    {
        return false;
    }
    if s.menu.switches.live_change(&s.opts, o, to, timing)
        && !batch.admit(&mut s.menu.switches, now)
    {
        s.menu.note = Some(cinder_core::i18n::text("menu.note.upscaler_wait").to_owned());
        return false;
    }
    let sibling = if matches!(s.opts[o].def.target, Target::FrameGeneration | Target::FrameGenerator)
        && s.opts[o].wanted != to && !s.opts[o].unavailable()
    {
        match executable().and_then(|exe| xe_edit(s, o, to, &exe)) {
            Ok(edit) => edit,
            Err(e) => {
                tracing::warn!("XeSS-FG: options.ini sync failed ({e})");
                s.menu.note = Some(cinder_core::i18n::format("menu.note.sync_failed", &[&"options.ini"]));
                return false;
            }
        }
    } else { None };
    let Some(primary) = apply_one(s, o, to, timing) else {
        return true;
    };
    let saved = match save(&s.path, &s.file.text()) {
        Ok(()) => {
            if let Some((path, text)) = sibling && let Err(e) = save(&path, &text) {
                let note = format!("XeSS-FG: options.ini sync failed ({e})");
                s.menu.note = Some(cinder_core::i18n::format("menu.note.sync_failed", &[&"options.ini"]));
                note
            } else {
                format!("written to {}", s.path.display())
            }
        }
        Err(e) => {
            s.menu.note = Some(cinder_core::i18n::format("menu.note.sync_failed", &[&"settings.ini"]));
            format!("not written to {} ({e})", s.path.display())
        }
    };
    let (key, was, now, when) = primary;
    println!("settings       menu: {key} {was} -> {now}, {when}; {saved}");
    true
}

/// Words / characters of `text` in lines of at most `width` display columns.
pub(super) fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    let mut col = 0usize;
    let mut is_first_word = true;
    for word in text.split_whitespace() {
        let word_w = cinder_core::i18n::display_width(word);
        let need_space = usize::from(!is_first_word && col > 0);
        if col > 0 && col + need_space + word_w <= width {
            let line = lines.last_mut().expect("one line at least");
            if need_space > 0 {
                line.push(' ');
                col += 1;
            }
            line.push_str(word);
            col += word_w;
        } else if word_w <= width {
            if col > 0 {
                lines.push(String::new());
            }
            let line = lines.last_mut().expect("one line at least");
            line.push_str(word);
            col = word_w;
        } else {
            // Long CJK run or unspaced token: break on char boundaries by display width.
            if col > 0 && need_space > 0 {
                let first_cw = word.chars().next().map_or(1, cinder_core::i18n::char_width);
                if col + 1 + first_cw <= width {
                    lines.last_mut().expect("one line at least").push(' ');
                    col += 1;
                } else {
                    lines.push(String::new());
                    col = 0;
                }
            }
            for ch in word.chars() {
                let cw = cinder_core::i18n::char_width(ch);
                if col > 0 && col + cw > width {
                    lines.push(String::new());
                    col = 0;
                }
                lines.last_mut().expect("one line at least").push(ch);
                col += cw;
            }
        }
        is_first_word = false;
    }
    lines
}

fn span(column: u16, text: impl Into<String>, tone: Tone) -> Span {
    Span {
        column,
        text: text.into(),
        tone,
    }
}

fn row(band: Band, mut spans: Vec<Span>) -> Row {
    // Keep classic rows aligned where possible. Long descriptions can use
    // the gap after the label and move the timing tag towards the right edge.
    if spans.first().is_some_and(|s| s.column == LABEL_AT)
        && spans.get(1).is_some_and(|s| s.column == VALUE_AT)
    {
        let width = |span: &Span| cinder_core::i18n::display_width(&span.text) as u16;
        let value_width = width(&spans[1]);
        let min = LABEL_AT + width(&spans[0]) + 1;
        let reserved = spans.get(2).map_or(0, |tag| width(tag) + 1);
        let limit = (COLUMNS - 1).saturating_sub(reserved + value_width);
        spans[1].column = VALUE_AT.min(limit).max(min);
        let tag_start = spans[1].column + value_width + 1;
        if let Some(tag) = spans.get_mut(2) {
            tag.column = WHEN_AT.max(tag_start);
        }
    }
    Row { band, spans }
}

fn rule() -> Row {
    row(Band::Rule, Vec::new())
}

fn when_text(when: When) -> (&'static str, Tone) {
    match when {
        When::Now => (cinder_core::i18n::text("menu.when.now"), Tone::Now),
        When::Reset => (cinder_core::i18n::text("menu.when.reset"), Tone::Now),
        When::Start(_) => (cinder_core::i18n::text("menu.when.start"), Tone::Later),
    }
}

pub(super) fn setting_label(def: &cinder_game::settings::Setting) -> &str {
    let key = format!("setting.{}.label", def.key);
    cinder_core::i18n::lookup(&key).unwrap_or(def.label)
}

pub(super) fn setting_about(def: &cinder_game::settings::Setting) -> &str {
    let key = format!("setting.{}.about", def.key);
    cinder_core::i18n::lookup(&key).unwrap_or(def.about)
}

/// The tabs' names, as message keys. The Controls tab shares its name with
/// the new look's (`look.tab.controls`), which every locale translates.
const PAGE_NAMES: [&str; PAGE_COUNT] = [
    "menu.page.picture",
    "look.tab.controls",
    "menu.page.untested",
    "menu.page.triggers",
    "menu.page.saves",
];

fn title_row(page: usize) -> Row {
    let mut title = vec![span(1, cinder_core::i18n::text("menu.title"), Tone::Heading)];
    let page_names = PAGE_NAMES.map(cinder_core::i18n::text);
    let tabs_width: u16 = page_names
        .iter()
        .map(|name| cinder_core::i18n::display_width(name) as u16 + 4)
        .sum();
    // Five tabs still fit in all locales, but some translations leave
    // no room for the redundant heading at the left.
    let mut column = (COLUMNS - 2).saturating_sub(tabs_width);
    if column < 2 + cinder_core::i18n::display_width(&title[0].text) as u16 {
        title.clear();
    }
    for (i, name) in page_names.iter().enumerate() {
        let tone = if i == page { Tone::Value } else { Tone::Dim };
        let text = if i == page {
            format!("[{name}]")
        } else {
            format!(" {name} ")
        };
        let width = cinder_core::i18n::display_width(&text) as u16 + 2;
        title.push(span(column, text, tone));
        column += width;
    }
    row(Band::Title, title)
}

fn control_row_info(item: ControlRow) -> (&'static str, String, &'static str, &'static str) {
    let on_off = |v: bool| if v { word("on", "开").to_owned() } else { word("off", "关").to_owned() };
    match item {
        ControlRow::Profile => (
            word("Controls profile", "键鼠预设"),
            profile_label(mouse::profile()).to_owned(),
            "preset",
            word("Classic PC is the default. Shift runs, Ctrl crouches, and middle click switches panels while Tab is held. Picking a preset replaces every binding.", "默认使用经典键鼠。Shift 奔跑，Ctrl 蹲下，按住 Tab 时单击中键切换面板。更换预设会替换全部绑定。"),
        ),
        ControlRow::Enabled => (
            word("Mouse & keyboard", "键盘和鼠标"),
            on_off(mouse::live_enabled()),
            if mouse::controls_mode() == mouse::ControlsMode::Pad {
                "env"
            } else {
                "now"
            },
            word("Enable PC mouse & keyboard input (controllers still work; CINDER_CONTROLS=pad locks off).", "启用键鼠输入，手柄仍可使用。若 CINDER_CONTROLS=pad 则强制关闭。"),
        ),
        ControlRow::Sensitivity => (
            word("Mouse sensitivity", "鼠标灵敏度"),
            format!("{:.2}", mouse::look_sensitivity()),
            "now",
            word("Mouse look speed multiplier (works for both stick and direct camera; [ and ] adjust live).", "调整鼠标控制镜头的速度，适用于摇杆和直接控制模式。按 [ 或 ] 实时调节。"),
        ),
        ControlRow::InvertY => (
            word("Invert mouse Y", "反转鼠标纵轴"),
            on_off(mouse::look_invert_y()),
            "now",
            word("Invert vertical mouse camera look.", "反转鼠标控制镜头的上下方向。"),
        ),
        ControlRow::WheelInvert => (
            word("Invert wheel scroll", "反转滚轮方向"),
            on_off(mouse::wheel_invert()),
            "now",
            word("Reverse scroll wheel direction for weapon/radio cycling.", "反转使用滚轮切换武器或电台的方向。"),
        ),
        ControlRow::VehicleAutoCenter => (
            word("Vehicle auto-center", "驾驶镜头自动回正"),
            match mouse::vehicle_auto_center_mode() {
                mouse::AutoCenterMode::Off => word("off", "关").to_owned(),
                mouse::AutoCenterMode::Auto => word("auto (1.5s)", "自动（1.5 秒）").to_owned(),
                mouse::AutoCenterMode::On => word("on", "开").to_owned(),
            },
            if crate::vehicle::auto_center_hook_active() {
                "now"
            } else {
                "restart"
            },
            word("Vehicle camera auto-center: on (stock), auto (1.5s mouse hold), or off.", "开启时沿用原版设置，自动模式下移动鼠标后保持 1.5 秒再回正，也可关闭。"),
        ),
        ControlRow::KeyboardDriving => (
            cinder_core::i18n::text("controls.keyboard_driving.label"),
            cinder_core::i18n::text(if mouse::keyboard_driving_wanted() { "menu.choice.on" } else { "menu.choice.off" }).to_owned(),
            // (Never "restart": it applies at once, or this build of the title does not have it.)
            "now",
            cinder_core::i18n::text("controls.about.keyboard_driving"),
        ),
        ControlRow::Bind(i) => {
            let m = mouse::CONTROLS[i];
            let (label, about) = binding_label(&m);
            (label, binding(m.key), "rebind", about)
        }
        ControlRow::ResetDefaults => (
            word("Reset / Preset", "重置键鼠预设"),
            word("choose...", "选择…").to_owned(),
            "action",
            word("Reset to the Classic PC layout and default mouse settings.", "恢复经典键鼠布局和默认鼠标设置。"),
        ),
    }
}

fn start_scan(s:&mut State) {
    if s.menu.scanning.is_some() || !s.menu.save_rows.is_empty(){return;}
    let (tx,rx)=std::sync::mpsc::sync_channel(1);
    s.menu.scanning=Some(rx);
    let _=std::thread::Builder::new().name("save inspection".into()).spawn(move|| {
        use cinder_core::i18n::text as t;
        use crate::modules::xgamesave::audit;
        let root=crate::runtime::title().saves();
        let mut lines=vec![format!("{}  {}",t("saves.root"),root.display())];
        match audit::local(){
            Err(_)=>lines.push(t("saves.error").to_owned()),
            Ok(rows) if rows.is_empty()=>lines.push(t("saves.empty").to_owned()),
            Ok(rows)=>for r in rows {
                let name=r.container.strip_prefix(&root).unwrap_or(&r.container).to_string_lossy();
                let name:String=name.chars().filter(|c|!c.is_control()).collect();
                let version=r.version.map_or_else(||"-".to_owned(),|v|format!("v{v}"));
                let mut status=Vec::new();
                for (yes,key) in [(r.busy,"saves.busy"),(r.conflict,"saves.conflict"),(r.invalid,"saves.invalid"),
                    (r.interrupted,"saves.interrupted"),(r.legacy,"saves.legacy")]{
                    if yes {status.push(t(key));}
                }
                if status.is_empty(){status.push(t(if r.version.is_some(){"saves.complete"}else{"saves.empty"}));}
                lines.push(name);
                lines.push(format!("{}  {version}   {}",t("saves.version"),status.join(" / ")));
            }
        }
        let _=tx.send(lines.into_iter().flat_map(|line|{
            line.chars().collect::<Vec<_>>().chunks(35).map(|part|part.iter().collect::<String>()).collect::<Vec<_>>()
        }).collect());
    });
}

pub(super) fn save_action(s:&mut State,act:u32) {
    if act & BACK!=0 {close(s);return;}
    let n=s.menu.save_rows.len().max(1);
    let at=&mut s.menu.cursor[TAB_SAVES];
    if act & UP!=0 {*at=(*at+n-1)%n;}
    if act & DOWN!=0 {*at=(*at+1)%n;}
    if act & CONFIRM!=0 {s.menu.save_rows.clear();*at=0;}
    s.menu.top[TAB_SAVES]=at.saturating_sub(VISIBLE-1);
}

pub(super) fn show_saves(s:&State) {
    overlay::show(saves_panel(s));
}

fn saves_panel(s: &State) -> Panel {
    use cinder_core::i18n::text as t;
    let mut rows=vec![title_row(TAB_SAVES),rule()];
    if s.menu.scanning.is_some(){
        rows.push(row(Band::Plain,vec![span(1,t("saves.scanning"),Tone::Dim)]));
    }
    for (index,line) in s.menu.save_rows.iter().enumerate().skip(s.menu.top[TAB_SAVES]).take(VISIBLE){
        let tone=if index==s.menu.cursor[TAB_SAVES]{Tone::Value}else{Tone::Dim};
        rows.push(row(Band::Plain,vec![span(1,line.clone(),tone)]));
    }
    rows.push(rule());
    rows.push(row(Band::Plain,vec![span(1,t("saves.help"),Tone::Heading)]));
    Panel {columns:COLUMNS,rows}
}

fn controls_panel(s: &State) -> Panel {
    let list = control_rows();
    let at = s.menu.cursor[TAB_CONTROLS].min(list.len().saturating_sub(1));
    let top = s.menu.top[TAB_CONTROLS];
    let mut rows = Vec::new();
    rows.push(title_row(TAB_CONTROLS));
    rows.push(row(
        Band::Plain,
        vec![
            span(
                1,
                word("Live Mouse & Keyboard settings (saved to controls.ini).", "键鼠设置实时生效，保存到 controls.ini。"),
                Tone::Dim,
            ),
            span(WHEN_AT + 6, format!("{}/{}", at + 1, list.len()), Tone::Dim),
        ],
    ));
    rows.push(rule());

    for slot in 0..VISIBLE {
        let Some(&item) = list.get(top + slot) else {
            rows.push(row(Band::Plain, Vec::new()));
            continue;
        };
        let selected = top + slot == at;
        let (label, value, tag, _) = control_row_info(item);
        let label_tone = if selected { Tone::Heading } else { Tone::Text };
        let mut spans = vec![span(LABEL_AT, label, label_tone)];
        let tag_tone = match tag {
            "env" => Tone::Fixed,
            "restart" => Tone::Later,
            _ => Tone::Now,
        };
        let tag = word(tag, match tag {
            "preset" => "预设",
            "env" => "环境变量",
            "restart" => "重启生效",
            "rebind" => "重新绑定",
            "action" => "操作",
            _ => "立即生效",
        });
        if selected && s.menu.rebind.is_some() {
            spans.push(span(VALUE_AT, word("[ Press key... ]", "[ 请按键… ]"), Tone::Later));
            spans.push(span(WHEN_AT, word("listening", "等待输入"), Tone::Later));
        } else if selected && let Some(e) = s.menu.edit {
            spans.push(span(
                VALUE_AT,
                format!("< {} >", control_edit_choice_text(item, e)),
                Tone::Value,
            ));
            spans.push(span(WHEN_AT, tag, tag_tone));
        } else {
            spans.push(span(VALUE_AT, value, Tone::Value));
            spans.push(span(WHEN_AT, tag, tag_tone));
        }
        rows.push(row(
            if selected {
                Band::Selected
            } else {
                Band::Plain
            },
            spans,
        ));
    }

    rows.push(rule());
    let selected_about = list
        .get(at)
        .map(|&item| control_row_info(item).3)
        .unwrap_or("");
    let mut about = wrap(selected_about, (COLUMNS - 2) as usize);
    about.resize(about.len().max(ABOUT_ROWS), String::new());
    for line in about {
        rows.push(row(Band::Plain, vec![span(1, line, Tone::Text)]));
    }

    let effect_text = if s.menu.rebind.is_some() {
        word("Press any keyboard key or Mouse3/4/5 to bind. Esc cancels; Delete clears the binding.", "按键盘键、鼠标中键或侧键绑定。Esc 取消，Delete 清除。").to_owned()
    } else if let Some(ControlRow::Bind(i)) = list.get(at).copied() {
        let key = key_name(mouse::CONTROLS[i].default_text);
        if zh::active() {
            format!("默认：{key}。立即生效并更新 controls.ini，按键图标将在重启后更新。")
        } else {
            format!("Default: {key}. Applies immediately and updates controls.ini (keycap prompts update on restart).")
        }
    } else {
        word("Applies immediately and updates controls.ini. Hotkeys while captured: [ / ] adjust sensitivity.", "立即生效并更新 controls.ini。捕获鼠标后可按 [ 或 ] 调节灵敏度。")
            .to_owned()
    };
    let mut effect = wrap(&effect_text, (COLUMNS - 2) as usize);
    effect.resize(effect.len().max(EFFECT_ROWS), String::new());
    for line in effect {
        rows.push(row(
            Band::Plain,
            vec![span(
                1,
                line,
                if s.menu.rebind.is_some() {
                    Tone::Later
                } else {
                    Tone::Now
                },
            )],
        ));
    }

    let max_status = (COLUMNS - 2) as usize;
    let status = s.menu.note.clone().unwrap_or_else(|| {
        format!("{} {}", word("File:", "文件："), mouse::controls_path().display())
    });
    let status = share::shorten_tail(&status, max_status);
    rows.push(row(Band::Plain, vec![span(1, status, Tone::Later)]));
    rows.push(rule());
    let hints = if s.menu.rebind.is_some() {
        word("Press new key/Mouse3-5   Esc cancel   Delete clear", "按新键或鼠标中键、侧键绑定   Esc 取消   Delete 清除")
    } else if s.menu.edit.is_some() {
        word("Left/Right choose   A/Enter set   B/Esc cancel", "左右 选择   A/Enter 确认   B/Esc 取消")
    } else {
        word("Up/Down move  Left/Right tab  Enter edit/rebind  Esc close  F10 hide", "上下 移动   左右 切页   Enter 编辑或绑定   Esc 关闭   F10 隐藏")
    };
    rows.push(row(Band::Plain, vec![span(1, hints, Tone::Dim)]));
    Panel { columns: COLUMNS, rows }
}

/// The menu as it stands, shown from the next present: the new look, or
/// the classic panel if it is chosen or the new look cannot be painted.
fn show(s: &mut State) {
    if s.menu.open && (if classic(s) {s.menu.page==TAB_SAVES} else {super::look::on_saves(s)}) {
        start_scan(s);
    }
    if s.menu.review.is_some() {
        super::recommend::show(s);
        return;
    }
    if !classic(s) && super::look::show(s) {
        return;
    }
    show_classic(s);
}

/// The classic panel for the menu as it stands.
fn show_classic(s: &State) {
    let page = s.menu.page;
    if page == TAB_SAVES {
        show_saves(s);
        return;
    }
    overlay::show(if page == TAB_CONTROLS { controls_panel(s) } else { settings_panel(s) });
}

fn settings_panel(s: &State) -> Panel {
    let page = s.menu.page;
    let list = on_page(s, page);
    let at = s.menu.cursor[page].min(list.len().saturating_sub(1));
    let top = s.menu.top[page];
    let mut rows = Vec::new();
    rows.push(title_row(page));
    let about_page = match page {
        TAB_PICTURE => cinder_core::i18n::text("menu.page_about.picture"),
        TAB_TRIGGERS => cinder_core::i18n::text("menu.page_about.triggers"),
        _ => cinder_core::i18n::text("menu.page_about.untested"),
    };
    rows.push(row(
        Band::Plain,
        vec![
            span(1, about_page, Tone::Dim),
            span(WHEN_AT + 6, format!("{}/{}", at + 1, list.len()), Tone::Dim),
        ],
    ));
    rows.push(rule());
    for slot in 0..VISIBLE {
        let Some(&o) = list.get(top + slot) else {
            rows.push(row(Band::Plain, Vec::new()));
            continue;
        };
        let selected = top + slot == at;
        if special(o) {
            let tone = if selected { Tone::Heading } else { Tone::Text };
            let (label, value, when) = match o {
                STYLE_ROW => ("look.menu_style.label", "look.menu_style.classic", "menu.when.now"),
                EXPORT_ROW => ("look.share.export.label", "look.share.export.value", "menu.when.now"),
                RECOMMEND_ROW => ("recommend.row.label", "recommend.row.value", "menu.when.now"),
                _ => ("look.share.import.label", "look.share.import.value", "menu.when.now"),
            };
            rows.push(row(
                if selected { Band::Selected } else { Band::Plain },
                vec![
                    span(LABEL_AT, cinder_core::i18n::text(label), tone),
                    span(VALUE_AT, cinder_core::i18n::text(value), Tone::Value),
                    span(WHEN_AT, cinder_core::i18n::text(when), Tone::Now),
                ],
            ));
            continue;
        }
        let opt = &s.opts[o];
        let label_tone = if selected { Tone::Heading } else { Tone::Text };
        let mut spans = vec![span(LABEL_AT, setting_label(opt.def), label_tone)];
        match (&opt.env, s.menu.edit.filter(|_| selected)) {
            _ if opt.unavailable() => {
                spans.push(span(VALUE_AT, cinder_core::i18n::text("menu.value.unavailable"), Tone::Fixed));
            }
            (Some((text, _)), _) => {
                spans.push(span(VALUE_AT, opt.fixed_text(text), Tone::Fixed));
                spans.push(span(
                    WHEN_AT,
                    cinder_core::i18n::text("menu.when.env"),
                    Tone::Fixed,
                ));
            }
            (None, Some(e)) => {
                spans.push(span(
                    VALUE_AT,
                    format!("< {} >", opt.display_text(opt.menu_picks().nth(e).unwrap_or(opt.wanted))),
                    Tone::Value,
                ));
                let (w, t) = when_text(opt.when(s.live));
                spans.push(span(WHEN_AT, w, t));
            }
            (None, None) => {
                spans.push(span(VALUE_AT, opt.display_text(opt.wanted), Tone::Value));
                let (w, t) = when_text(opt.when(s.live));
                spans.push(span(WHEN_AT, w, t));
            }
        }
        rows.push(row(
            if selected {
                Band::Selected
            } else {
                Band::Plain
            },
            spans,
        ));
    }
    rows.push(rule());
    let special_row = list.get(at).copied().filter(|&o| special(o));
    let selected = list.get(at).filter(|&&o| !special(o)).map(|&o| &s.opts[o]);
    let mut about = match (selected, special_row) {
        (Some(o), _) => wrap(setting_about(o.def), (COLUMNS - 2) as usize),
        (None, Some(STYLE_ROW)) => wrap(cinder_core::i18n::text("look.menu_style.about"), (COLUMNS - 2) as usize),
        (None, Some(EXPORT_ROW)) => wrap(&cinder_core::i18n::format("look.share.export.about", &[&share::FILE_NAME]), (COLUMNS - 2) as usize),
        (None, Some(RECOMMEND_ROW)) => wrap(cinder_core::i18n::text("recommend.row.about"), (COLUMNS - 2) as usize),
        (None, Some(_)) => wrap(cinder_core::i18n::text("look.share.import.about"), (COLUMNS - 2) as usize),
        (None, None) => Vec::new(),
    };
    about.resize(about.len().max(ABOUT_ROWS), String::new());
    for line in about {
        rows.push(row(Band::Plain, vec![span(1, line, Tone::Text)]));
    }
    let (effect, effect_tone, state_line) = match selected {
        Some(o) => match (&o.env, o.def.env) {
            _ if o.unavailable() => (
                cinder_core::i18n::text("menu.status.no_hooks").to_owned(),
                Tone::Fixed,
                String::new(),
            ),
            (Some((text, _)), Some(var)) => (
                cinder_core::i18n::format("menu.effect.env", &[&var, &o.fixed_text(text)]),
                Tone::Fixed,
                String::new(),
            ),
            _ => {
                let when = o.when(s.live);
                let tone = if matches!(when, When::Now | When::Reset) {
                    Tone::Now
                } else {
                    Tone::Later
                };
                let running = if o.wanted != o.running && !matches!(when, When::Now | When::Reset) {
                    cinder_core::i18n::format("menu.status.this_run", &[&o.display_text(o.running)])
                } else {
                    super::ours_status(o.def.target)
                };
                (file::when_localized(when), tone, running)
            }
        },
        None => (String::new(), Tone::Dim, String::new()),
    };
    let mut effect = wrap(&effect, (COLUMNS - 2) as usize);
    effect.resize(effect.len().max(EFFECT_ROWS), String::new());
    for line in effect {
        rows.push(row(Band::Plain, vec![span(1, line, effect_tone)]));
    }
    let line = s.menu.note.clone().unwrap_or(state_line);
    for part in wrap(&line, (COLUMNS - 2) as usize) {
        rows.push(row(Band::Plain, vec![span(1, part, Tone::Later)]));
    }
    if s.manager.is_none() && selected.is_some_and(|o| o.def.target.in_block()) {
        let last = rows.len() - 1;
        rows[last] = row(
            Band::Plain,
            vec![span(
                1,
                cinder_core::i18n::text("menu.status.no_hooks"),
                Tone::Fixed,
            )],
        );
    }
    rows.push(rule());
    let hints = if s.menu.edit.is_some() {
        cinder_core::i18n::text("menu.hints.edit")
    } else {
        cinder_core::i18n::text("menu.hints.browse")
    };
    rows.push(row(Band::Plain, vec![span(1, hints, Tone::Dim)]));
    Panel { columns: COLUMNS, rows }
}

#[cfg(test)]
mod switch_tests {
    use super::*;
    use crate::settings::{Opt, SETTINGS, parse};
    use cinder_gpu::dlss::{DLSS, FSR};

    fn options() -> Vec<Opt> {
        ["upscaler", "upscaler_mode", "upscaler_sharpening", "scaling_mode"]
            .into_iter()
            .map(|key| Opt {
                def: SETTINGS.iter().find(|d| d.key == key).unwrap(),
                wanted: None,
                running: None,
                queued: None,
                title: None,
                env: None,
            })
            .collect()
    }

    #[test]
    fn amd_import_and_reset_only_change_the_saved_backend_and_scale() {
        use crate::settings::{external_upscaler_active, upscaler_timing};
        assert!(matches!(upscaler_timing(false, true), When::Reset));
        assert!(matches!(upscaler_timing(false, false), When::Start(_)));
        for hooked in [true, false] {
            let timing = upscaler_timing(true, hooked);
            assert!(matches!(timing, When::Start(_)));
            let mut s = State {
                path: Default::default(),
                file: file::File::parse("upscaler = off\nupscaler_mode = default\n"),
                opts: options(), menu: Menu::default(), manager: None, live: true, applied: true,
            };
            let off = parse(s.opts[0].def, "off").unwrap();
            s.opts[0].running = off;
            s.opts[0].wanted = off;
            let fsr = parse(s.opts[0].def, "fsr").unwrap();
            let quality = parse(s.opts[1].def, "quality").unwrap();
            s.opts[0].env = Some(("off".into(), 0.));
            assert!(!change_at(&mut s, 0, fsr, &mut Batch::default(), timing, Instant::now()));
            assert_eq!(s.opts[0].wanted, off);
            s.opts[0].env = None;
            let root = std::env::temp_dir().join(format!("cinder-amd-{}-{hooked}", std::process::id()));
            std::fs::create_dir(&root).unwrap();
            s.path = root.join("settings.ini");
            for pair in [[fsr, quality], [None, None]] {
                let mut batch = Batch::default();
                for (o, to) in pair.into_iter().enumerate() {
                    assert!(change_at(&mut s, o, to, &mut batch, timing, Instant::now()));
                    assert!(s.menu.pending_upscaler.is_none());
                    assert_eq!(std::fs::read_to_string(&s.path).unwrap(), s.file.text());
                    assert_eq!((s.opts[o].wanted, s.opts[o].queued), (to, None));
                }
                assert_eq!((s.opts[0].running, s.opts[1].running), (off, None));
                assert!(!external_upscaler_active(&s.opts));
                assert_eq!(s.menu.switches.last, None);
                assert!(s.file.text().contains(if pair[0].is_some() { "upscaler = fsr" } else { "upscaler = default" }));
            }
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn interactive_upscaling_requires_a_fresh_confirm_before_expiry() {
        let root = std::env::temp_dir().join(format!("cinder-confirm-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let mut s = State {
            path: root.join("settings.ini"),
            file: file::File::parse("upscaler = default\nupscaler_mode = default\n"),
            opts: options(), menu: Menu::default(), manager: None, live: false, applied: true,
        };
        for (o, text) in [(0, "fsr"), (1, "quality")] {
            let pick = parse(s.opts[o].def, text).unwrap();
            let before = s.file.text();
            for action in [BACK, UP, CONFIRM] {
                interactive_change(&mut s, o, pick);
                let (_, _, end) = s.menu.pending_upscaler.unwrap();
                assert!(!finish_confirmation(&mut s, 0, end - Duration::from_millis(1)));
                let now = if action == CONFIRM { end } else { end - Duration::from_secs(1) };
                assert!(finish_confirmation(&mut s, action, now));
                assert!(s.menu.pending_upscaler.is_none() && s.menu.note.is_none());
                assert_eq!(s.file.text(), before);
            }
            interactive_change(&mut s, o, pick);
            assert_eq!(s.opts[o].wanted, None);
            assert!(finish_confirmation(&mut s, CONFIRM, Instant::now()));
            assert_eq!(s.opts[o].wanted, pick);
            assert!(!finish_confirmation(&mut s, CONFIRM, Instant::now()));
            assert_eq!(std::fs::read_to_string(&s.path).unwrap(), s.file.text());
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cooldown_is_shared_by_live_backend_and_scale_changes_only() {
        let mut opts = options();
        let switches = Switches { ready: vec![FSR, DLSS], last: None };
        let fsr = parse(opts[0].def, "fsr").unwrap();
        let dlss = parse(opts[0].def, "dlss").unwrap();
        let quality = parse(opts[1].def, "quality").unwrap();
        let perf = parse(opts[1].def, "performance").unwrap();
        assert!(switches.live_change(&opts, 0, fsr, When::Reset));
        assert!(switches.live_change(&opts, 1, quality, When::Reset));
        assert!(!switches.live_change(&opts, 0, fsr, When::Start("offline")));
        assert!(!switches.live_change(&opts, 0, dlss, When::Reset));
        assert!(!switches.live_change(&opts, 1, perf, When::Reset));
        assert!(!switches.live_change(&opts, 2, Some(0), When::Now));
        assert!(!switches.live_change(&opts, 3, Some(0), When::Reset));
        opts[0].env = Some(("off".into(), 0.0));
        assert!(!switches.live_change(&opts, 0, fsr, When::Reset));
        assert!(!switches.live_change(&opts, 1, quality, When::Reset));
        opts[0].env = None;
        opts[0].running = parse(opts[0].def, "off").unwrap();
        opts[0].wanted = opts[0].running;
        assert!(!switches.live_change(&opts, 0, parse(opts[0].def, "xess").unwrap(), When::Reset));
        assert!(!switches.live_change(&opts, 1, quality, When::Reset));
    }

    #[test]
    fn refused_switch_preserves_file_ui_and_runtime_until_1200_ms() {
        let start = Instant::now();
        let mut s = State {
            path: Default::default(),
            file: file::File::parse("upscaler = default\nupscaler_mode = default\n"),
            opts: options(),
            menu: Menu::default(),
            manager: None,
            live: true,
            applied: true,
        };
        let before = s.file.text();
        s.menu.switches.ready = vec![FSR, DLSS];
        let mut batch = Batch::default();
        assert!(batch.admit(&mut s.menu.switches, start));
        assert!(batch.admit(&mut s.menu.switches, start));
        for (o, text, ms) in [(0, "fsr", 90), (1, "quality", 1199)] {
            let to = parse(s.opts[o].def, text).unwrap();
            let now = start + Duration::from_millis(ms);
            assert!(!change_at(&mut s, o, to, &mut Batch::default(), When::Reset, now));
            assert_eq!(s.file.text(), before);
            assert_eq!((s.opts[o].wanted, s.opts[o].running, s.opts[o].queued), (None, None, None));
            assert_eq!(s.menu.switches.last, Some(start));
            assert_eq!(s.menu.note.as_deref(), Some(cinder_core::i18n::text("menu.note.upscaler_wait")));
        }
        assert!(Batch::default().admit(&mut s.menu.switches, start + Duration::from_millis(1200)));
    }
}

#[cfg(test)]
mod page_name_tests {
    use super::PAGE_NAMES;

    #[test]
    fn every_tab_name_is_a_message_the_locales_have() {
        for key in PAGE_NAMES {
            assert!(
                cinder_core::i18n::lookup(key).is_some(),
                "{key} is in no locale"
            );
        }
    }
}

#[cfg(test)]
mod release_tests {
    use super::*;

    #[test]
    fn keys_still_down_after_the_dialog_keep_the_menu_waiting() {
        let t0 = Instant::now();
        let until = t0 + DIALOG_RELEASE;
        // Enter still down: the wait starts over from now.
        let later = t0 + DIALOG_RELEASE * 2;
        assert_eq!(release_step(until, later, true), Some(later + DIALOG_RELEASE));
        // Nothing down but the time is not up (focus may not be back yet).
        assert_eq!(release_step(until, t0 + Duration::from_millis(10), false), Some(until));
        // Up for the whole time: over.
        assert_eq!(release_step(until, until, false), None);
        // Bounded variant stops extending once SWALLOW_MAX elapses even if a key stays stuck.
        assert_eq!(
            release_step_bounded(t0, until, t0 + SWALLOW_MAX - Duration::from_millis(50), true),
            Some(t0 + SWALLOW_MAX)
        );
        assert_eq!(release_step_bounded(t0, until, t0 + SWALLOW_MAX, true), None);
    }
}

#[cfg(test)]
mod swallow_tests {
    use super::*;

    #[test]
    fn post_close_step_clears_swallow_on_release_and_reports_expiry_when_stuck() {
        let t0 = Instant::now();
        let mut sw = Some(Swallow::start(TOGGLE, 0x3, &[0x79], t0));
        // Held immediately after close: blocks title and keeps swallow armed.
        assert_eq!(post_close_step(&mut sw, TOGGLE, 0x3, &[0x79], t0 + Duration::from_millis(50)), (true, false));
        assert!(sw.is_some());
        // Released cleanly: unblocks title, clears swallow, no expiry warning.
        assert_eq!(post_close_step(&mut sw, 0, 0, &[], t0 + Duration::from_millis(80)), (false, false));
        assert!(sw.is_none());
        // Subsequent polls with no swallow stay unblocked.
        assert_eq!(post_close_step(&mut sw, 0, 0, &[b'W'], t0 + Duration::from_millis(100)), (false, false));

        // Stuck key hitting SWALLOW_MAX: unblocks title, clears swallow, signals expiry.
        let mut stuck = Some(Swallow::start(TOGGLE, 0, &[0x79], t0));
        assert_eq!(post_close_step(&mut stuck, TOGGLE, 0, &[0x79], t0 + SWALLOW_MAX), (false, true));
        assert!(stuck.is_none());
    }

    #[test]
    fn closing_swallow_ignores_unrelated_keys_and_analog_drift() {
        let t0 = Instant::now();
        let t1 = t0 + Duration::from_millis(20);
        // Closed via Esc (0x1B) or gamepad B (bit 0x8):
        let sw = Swallow::start(BACK, 0x8, &[0x1B], t0);
        assert!(sw.active(BACK, 0x8, &[0x1B], t1));
        assert!(sw.active(0, 0x8, &[], t1));
        assert!(sw.active(0, 0, &[0x1B], t1));
        // Once closing inputs are released, unrelated movement keys, other
        // buttons, or analog stick drift (which does not set pad_buttons)
        // must not keep input blocked (#1254).
        assert!(!sw.active(0, 0, &[b'W'], t1));
        assert!(!sw.active(0, 0x4, &[], t1));
        assert!(!sw.active(0, 0, &[], t1));
    }

    #[test]
    fn closing_swallow_holds_controller_chord_until_both_buttons_release() {
        const VIEW: u32 = 0x2;
        const MENU: u32 = 0x1;
        let t0 = Instant::now();
        let t1 = t0 + Duration::from_millis(20);
        let sw = Swallow::start(TOGGLE, VIEW | MENU, &[], t0);
        // Releasing View while Menu is still held keeps swallowing Menu so Pause does not leak.
        assert!(sw.active(0, MENU, &[], t1));
        // Once both buttons release, input resumes immediately.
        assert!(!sw.active(0, 0, &[], t1));
    }

    #[test]
    fn closing_swallow_keeps_slow_one_second_chord_swallowed_until_release_or_cap() {
        const VIEW: u32 = 0x2;
        const MENU: u32 = 0x1;
        let t0 = Instant::now();
        let sw = Swallow::start(TOGGLE, VIEW | MENU, &[], t0);
        let at_1s = t0 + Duration::from_secs(1);
        // Holding View+Menu for ~1 s (or releasing Menu first while View is
        // still held) must remain swallowed so View does not leak and open the
        // world map right after closing F10.
        assert!(sw.active(TOGGLE, VIEW | MENU, &[], at_1s));
        assert!(sw.active(0, VIEW, &[], at_1s));
        // Releasing the chord resumes title input immediately.
        assert!(!sw.active(0, 0, &[], at_1s + Duration::from_millis(50)));
        // If the chord stays held through the 2 s safety cap, input resumes at the cap.
        assert!(!sw.active(TOGGLE, VIEW | MENU, &[], t0 + SWALLOW_MAX));
    }

    #[test]
    fn closing_swallow_expires_at_deadline_even_if_key_stays_stuck() {
        let t0 = Instant::now();
        let sw = Swallow::start(TOGGLE, 0, &[0x79], t0);
        assert!(sw.active(TOGGLE, 0, &[0x79], t0 + Duration::from_secs(1)));
        assert!(!sw.active(TOGGLE, 0, &[0x79], t0 + SWALLOW_MAX));
    }
}

#[cfg(test)]
mod dialog_cap_tests {
    use super::*;

    fn install(menu: Menu) {
        *super::super::state() = Some(super::super::State {
            path: std::path::PathBuf::new(),
            file: super::super::file::File::parse(""),
            opts: vec![],
            menu,
            manager: None,
            live: false,
            applied: false,
        });
    }

    fn take_state() -> super::super::State {
        let s = super::super::state().take().expect("the installed state");
        super::super::set_menu_open(false);
        s
    }

    #[test]
    fn saves_tab_scrolls_wraps_and_refreshes_without_writing() {
        let _held = super::super::test_globals();
        install(Menu {
            open: true, page: TAB_SAVES, save_rows: vec!["read-only".into(); VISIBLE+2],
            ..Menu::default()
        });
        let mut s = take_state();
        act_on(&mut s, UP);
        assert_eq!(s.menu.cursor[TAB_SAVES], VISIBLE+1);
        assert_eq!(s.menu.top[TAB_SAVES], 2);
        act_on(&mut s, DOWN);
        assert_eq!(s.menu.cursor[TAB_SAVES], 0);
        act_on(&mut s, CONFIRM);
        assert!(s.menu.save_rows.is_empty() && s.opts.is_empty());
        act_on(&mut s, PREV_PAGE);
        assert_eq!(s.menu.page, TAB_TRIGGERS);
        s.menu.page = TAB_SAVES;
        act_on(&mut s, NEXT_PAGE);
        assert_eq!(s.menu.page, TAB_PICTURE);
    }

    #[test]
    fn closing_f10_discards_an_unconfirmed_change_and_held_accept_never_commits() {
        let _held = super::super::test_globals();
        install(Menu {
            open: true, held: CONFIRM, note: Some("confirm".into()),
            pending_upscaler: Some((0, Some(0), Instant::now() + CONFIRM_FOR)),
            ..Menu::default()
        });
        assert!(input_with_state(CONFIRM, 0, &[0x0D]));
        assert!(super::super::state().as_ref().unwrap().menu.pending_upscaler.is_some());
        assert!(input_with_state(TOGGLE, 0, &[0x79]));
        let menu = take_state().menu;
        assert!(!menu.open && menu.pending_upscaler.is_none() && menu.note.is_none());
    }

    #[test]
    fn pause_menu_request_opens_once_and_does_not_replay_accept() {
        let _held = super::super::test_globals();
        install(Menu { values: Some(Default::default()), ..Menu::default() });
        request_open();
        assert!(input_with_state(CONFIRM, 0, &[0x0D]));
        assert!(is_open());
        assert!(input_with_state(CONFIRM, 0, &[0x0D]));
        {
            let guard = super::super::state();
            let menu = &guard.as_ref().unwrap().menu;
            assert_eq!(menu.held, CONFIRM);
            assert!(menu.edit.is_none() && menu.note.is_none());
        }
        assert!(input_with_state(TOGGLE, 0, &[0x79]));
        assert!(!is_open());
        assert!(!input_with_state(0, 0, &[]));
        assert!(!take_state().menu.open);
    }

    /// The wait after the dialog ends at its cap while a key is still down:
    /// that key was never released, so the polls after it must not read it as
    /// a new press.
    #[test]
    fn a_key_still_held_when_the_dialog_wait_hits_its_cap_does_not_fire() {
        let _held = super::super::test_globals();
        for (action, vks) in [(TOGGLE, &[0x79u8][..]), (CONFIRM, &[0x0Du8][..])] {
            let mut menu = Menu::default();
            let now = Instant::now();
            let started = now - SWALLOW_MAX - Duration::from_millis(1);
            menu.dialog_release = Some((started, now));
            menu.held = action;
            install(menu);
            // Past the cap on the first poll, the key down through both.
            input_with_state(action, 0, vks);
            input_with_state(action, 0, vks);
            let s = take_state();
            assert_eq!(s.menu.held, action, "a held key was forgotten");
            assert!(!s.menu.open, "a held key opened the menu: {action:#x}");
            assert!(s.menu.dialog_release.is_none());
        }
    }

    #[test]
    fn xe_packaged_live_edit_validates_both_files_before_applying() {
        let _held = super::super::test_globals();
        let root = std::env::temp_dir().join(format!("cinder-xe-change-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let path = root.join("data/7952987A/settings.ini");
        let sibling = root.join("options.ini");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let initial = "[picture]\nframe_generator = default\nframe_generation = default\n";
        std::fs::write(&path, initial).unwrap();
        let opts = ["frame_generator", "frame_generation"].map(|key| super::super::Opt {
            def: cinder_game::settings::SETTINGS.iter().find(|d| d.key == key).unwrap(),
            wanted: None, running: None, queued: None, title: None, env: None,
        });
        let mut s = State {
            path, file: file::File::parse(initial), opts: opts.into(),
            menu: Menu::default(), manager: None, live: true, applied: true,
        };
        let choose = |s: &mut State, row: usize, text: &str| {
            let opt = &s.opts[row];
            let pick = opt.def.choices.iter().position(|v| v.text == text).unwrap();
            let timing = opt.when(s.live);
            change_from(s, row, Some(pick), &mut Batch::default(), timing, Instant::now(), || Ok(root.join("bin/test.exe")))
        };
        assert!(choose(&mut s, 0, "xess"));
        let saved = std::fs::read(&s.path).unwrap();
        for invalid in ["xefg_mult=2\nxefg_mult=3", "xefg_mult=5 # error"] {
            std::fs::write(&sibling, invalid).unwrap();
            assert!(!choose(&mut s, 1, "4x"));
            assert_eq!(s.opts[1].running, None);
            assert_eq!(std::fs::read(&s.path).unwrap(), saved);
            assert_eq!(std::fs::read_to_string(&sibling).unwrap(), invalid);
        }
        let old = "xefg_mult = 2 # comment\r\nxefg_unlock = off\r\n";
        std::fs::write(&sibling, old).unwrap();
        assert!(choose(&mut s, 1, "4x"));
        assert_eq!(std::fs::read_to_string(&sibling).unwrap(), old.replacen('2', "4", 1));
        assert!(std::fs::read_to_string(&s.path).unwrap().contains("frame_generation = 4x"));
        assert!(choose(&mut s, 1, "2x"));
        assert_eq!(std::fs::read_to_string(&sibling).unwrap(), old);
        assert!(change(&mut s, 1, None));
        assert!(change(&mut s, 0, None));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn xe_live_changes_preserve_off_and_reject_invalid_indices() {
        let _held = super::super::test_globals();
        let path = std::env::temp_dir().join(format!("cinder-xe-f10-{}.ini", std::process::id()));
        let opts = ["frame_generator", "frame_generation"].map(|key| super::super::Opt {
            def: cinder_game::settings::SETTINGS.iter().find(|d| d.key == key).unwrap(),
            wanted: None, running: None, queued: None, title: None, env: None,
        });
        let mut s = State {
            path: path.clone(),
            file: file::File::parse("[picture]\nframe_generator = default\nframe_generation = default\n"),
            opts: opts.into(), menu: Menu::default(), manager: None, live: true, applied: true,
        };
        assert!(!change(&mut s, 1, Some(usize::MAX)));
        for (row, text) in [(0, "xess"), (1, "2x"), (1, "4x"), (1, "off"), (1, "3x"), (0, "mvfg"), (0, "xess")] {
            let opt = &s.opts[row];
            let pick = opt.def.choices.iter().position(|v| v.text == text).unwrap();
            assert!(change(&mut s, row, Some(pick)));
            assert_eq!(s.opts[row].running, Some(pick));
            let disk = std::fs::read_to_string(&path).unwrap();
            assert!(disk.contains(&format!("{} = {text}", s.opts[row].def.key)));
        }
        assert!(change(&mut s, 1, None));
        assert!(change(&mut s, 0, None));
        let _ = std::fs::remove_file(path.with_extension("ini.bak"));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn tree_quality_and_imposter_quality_are_independent_in_live_f10() {
        let _held = super::super::test_globals();
        let tree_def = cinder_game::settings::SETTINGS
            .iter()
            .find(|d| d.key == "tree_quality")
            .expect("tree_quality def");
        let imp_def = cinder_game::settings::SETTINGS
            .iter()
            .find(|d| d.key == "imposter_quality")
            .expect("imposter_quality def");
        let tmp = std::env::temp_dir().join(format!(
            "cinder-tree-link-f10-{}.ini",
            std::process::id()
        ));
        let mut s = super::super::State {
            path: tmp.clone(),
            file: super::super::file::File::parse("[untested]\ntree_quality = default\nimposter_quality = default\n"),
            opts: vec![
                super::super::Opt {
                    def: tree_def,
                    wanted: None,
                    running: None,
                    queued: None,
                    title: None,
                    env: None,
                },
                super::super::Opt {
                    def: imp_def,
                    wanted: None,
                    running: None,
                    queued: None,
                    title: None,
                    env: None,
                },
            ],
            menu: Menu::default(),
            manager: None,
            live: true,
            applied: true,
        };
        let high = tree_def.choices.iter().position(|c| c.text == "high").unwrap();
        let medium = imp_def.choices.iter().position(|c| c.text == "medium").unwrap();

        // Changing tree_quality leaves imposter_quality untouched.
        change(&mut s, 0, Some(high));
        assert_eq!(s.opts[0].wanted, Some(high));
        assert_eq!(s.opts[1].wanted, None);
        assert_eq!(s.opts[0].queued, Some(Some(high)));
        assert_eq!(s.opts[1].queued, None);
        let disk = std::fs::read_to_string(&tmp).expect("settings written");
        assert!(disk.contains("tree_quality = high"));
        assert!(disk.contains("imposter_quality = default"));

        // Changing imposter_quality leaves tree_quality at high.
        change(&mut s, 1, Some(medium));
        assert_eq!(s.opts[0].wanted, Some(high));
        assert_eq!(s.opts[1].wanted, Some(medium));
        assert_eq!(s.opts[0].queued, Some(Some(high)));
        assert_eq!(s.opts[1].queued, Some(Some(medium)));
        let disk = std::fs::read_to_string(&tmp).expect("settings written");
        assert!(disk.contains("tree_quality = high"));
        assert!(disk.contains("imposter_quality = medium"));

        // Resetting tree_quality leaves imposter_quality at medium.
        change(&mut s, 0, None);
        assert_eq!(s.opts[0].wanted, None);
        assert_eq!(s.opts[1].wanted, Some(medium));
        assert_eq!(s.opts[0].queued, Some(None));
        assert_eq!(s.opts[1].queued, Some(Some(medium)));
        let disk = std::fs::read_to_string(&tmp).expect("settings written");
        assert!(disk.contains("tree_quality = default"));
        assert!(disk.contains("imposter_quality = medium"));

        let _ = std::fs::remove_file(tmp.with_extension("ini.bak"));
        let _ = std::fs::remove_file(&tmp);
    }
}

#[cfg(test)]
pub(super) fn check_chinese_controls() {
    use cinder_core::i18n::display_width;
    for item in control_rows() {
        if let ControlRow::Bind(i) = item {
            assert!(zh::control(mouse::CONTROLS[i].key).is_some());
        }
        let (label, value, _, about) = control_row_info(item);
        assert!(!label.is_ascii() && !about.is_ascii(), "{label} / {about}");
        assert!(display_width(label) < usize::from(VALUE_AT - LABEL_AT), "{label}");
        assert!(display_width(&value) < usize::from(WHEN_AT - VALUE_AT), "{value}");
        for idx in 0..control_choice_count(item) {
            let choice = control_edit_choice_text(item, idx);
            assert!(!choice.is_ascii() || choice.parse::<f32>().is_ok(), "{choice}");
            assert!(display_width(&choice) + 4 < usize::from(WHEN_AT - VALUE_AT));
        }
    }
}

#[cfg(test)]
pub(super) fn check_classic_layout(s: &mut State) {
    s.menu.save_rows = ["saves.root", "saves.version", "saves.complete", "saves.invalid",
        "saves.conflict", "saves.interrupted", "saves.legacy", "saves.busy", "saves.empty",
        "saves.error", "saves.scanning"].map(|key| cinder_core::i18n::text(key).to_owned()).to_vec();
    for page in [TAB_PICTURE, TAB_CONTROLS, TAB_UNTESTED, TAB_TRIGGERS, TAB_SAVES] {
        s.menu.page = page;
        let len = match page {
            TAB_SAVES => s.menu.save_rows.len(),
            TAB_CONTROLS => control_rows().len(),
            _ => on_page(s, page).len(),
        };
        for at in 0..len {
            s.menu.cursor[page] = at;
            s.menu.top[page] = at.saturating_sub(VISIBLE - 1);
            for editing in [None, Some(0)] {
                s.menu.edit = editing;
                let panel = match page {
                    TAB_CONTROLS => controls_panel(s),
                    TAB_SAVES => saves_panel(s),
                    _ => settings_panel(s),
                };
                let mut height = 1 + 20;
                for row in &panel.rows {
                    height += match row.band { Band::Title => 34, Band::Rule => 12, _ => 26 };
                    let mut end = 0;
                    for span in &row.spans {
                        if zh::active() {
                            for ch in span.text.chars().filter(|c| !c.is_ascii()) {
                                assert!(overlay::ZH_GLYPHS.contains(ch), "{ch} in {}", span.text);
                            }
                        }
                        assert!(usize::from(span.column) >= end, "overlap {page}/{at}: {row:?}");
                        end = usize::from(span.column) + cinder_core::i18n::display_width(&span.text);
                        assert!(end <= usize::from(panel.columns), "clipped {page}/{at}: {row:?}");
                    }
                }
                assert!(height <= 800, "height {height} page {page} row {at}");
            }
        }
    }
    s.menu.edit = None;
}

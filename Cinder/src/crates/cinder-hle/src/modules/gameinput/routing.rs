//! Physical input and logical title slots must remain separate. Routing takes
//! one frozen host sample; keyboard stand-ins and menu presses come later.
use super::{PADS, PadState};
#[derive(Default, Copy, Clone, PartialEq, Eq, Debug)]
pub(super) enum Mode {
    #[default]
    Normal,
    Pause,
    Grace,
}
pub(super) fn mode(new: Option<&str>, old: Option<&str>) -> Mode {
    let old = match old.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("on" | "1") => Mode::Pause,
        None | Some("" | "0" | "off") => Mode::Normal,
        _ => {
            tracing::warn!("invalid legacy drop_pause; using normal");
            Mode::Normal
        }
    };
    let Some(new) = new else { return old };
    let mode = match new.trim().to_ascii_lowercase().as_str() {
        "normal" => Mode::Normal,
        "pause" => Mode::Pause,
        "grace" => Mode::Grace,
        _ => {
            tracing::warn!("invalid CINDER_PAD_DISCONNECT; using normal");
            Mode::Normal
        }
    };
    if old == Mode::Pause && mode != old {
        tracing::warn!("legacy drop_pause superseded by pad_disconnect");
    }
    mode
}
pub(super) fn automatic() -> bool {
    static AUTO: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *AUTO.get_or_init(|| cinder_core::switch::asked("CINDER_PAD_AUTO_SWITCH") == Some(true))
}

pub(super) fn configured() -> Mode {
    static MODE: std::sync::OnceLock<Mode> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| {
        mode(
            std::env::var("CINDER_PAD_DISCONNECT").ok().as_deref(),
            std::env::var("CINDER_DROP_PAUSE").ok().as_deref(),
        )
    })
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Id {
    Hid(u64, Option<[u8; 6]>),
    Sdl(u32, Option<[u8; 16]>),
    Xinput(usize),
}
impl Id {
    fn same(self, b: Self) -> bool {
        match (self, b) {
            (Self::Hid(_, Some(a)), Self::Hid(_, Some(b))) => a == b,
            (Self::Sdl(_, Some(a)), Self::Sdl(_, Some(b))) => a == b,
            // XInput indices have no serial and can be reused after a loss.
            (Self::Xinput(_), _) => false,
            _ => self == b,
        }
    }
}
type Ids = [Option<Id>; PADS];
type Pads = [Option<PadState>; PADS];
#[derive(Default)]
pub(super) struct Router {
    pub routes: [Option<usize>; PADS],
    ids: Ids,
    primary: Option<usize>,
    grace: Option<(usize, Id, u64)>,
    used: u64,
    waiting: bool,
}
pub(super) struct Output {
    pub pads: Pads,
    pub changed: [bool; PADS],
    pub old: [Option<usize>; PADS],
    pub old_ids: Ids,
    pub primary: Option<Id>,
    pub neutral: Option<usize>,
}

fn reconnect_us(value: Option<&str>) -> u64 {
    value.and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(20_000).saturating_mul(1000)
}

fn grace_us() -> u64 {
    static US: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *US.get_or_init(|| reconnect_us(std::env::var("CINDER_PAD_RECONNECT_GRACE_MS").ok().as_deref()))
}

#[test]
fn reconnect_override_uses_milliseconds_and_rejects_invalid_input() {
    for raw in [None, Some(""), Some("-1"), Some("fast")] {
        assert_eq!(reconnect_us(raw), 20_000_000);
    }
    assert_eq!(reconnect_us(Some("0")), 0);
    assert_eq!(reconnect_us(Some(" 123 ")), 123_000);
    assert_eq!(reconnect_us(Some("18446744073709551615")), u64::MAX);
}

impl Router {
    // Output stays tied to the exact sampled connection, even during grace
    // where a serial can reconnect a logical slot on a new connection.
    pub fn motor_target(&self, slot: usize) -> Option<(usize, Id)> {
        let physical = self.routes[slot]?;
        Some((physical, self.ids[physical]?))
    }

    pub fn sample(&mut self, pads: Pads, ids: Ids, now: u64, mode: Mode, auto: bool) -> Output {
        self.sample_with_grace(pads, ids, now, mode, auto, grace_us())
    }

    fn sample_with_grace(&mut self, pads: Pads, ids: Ids, now: u64, mode: Mode, auto: bool, grace: u64) -> Output {
        let old = self.routes;
        let old_ids = self.ids;
        let mut routes = std::array::from_fn(|i| ids[i].map(|_| i));
        let logical = if auto {
            0
        } else {
            self.grace
                .map(|g| g.0)
                .or_else(|| {
                    self.primary
                        .and_then(|p| old.iter().position(|&r| r == Some(p)))
                })
                .unwrap_or(0)
        };
        let retaining = self.grace.is_some() || self.primary.is_some();
        let mut primary = self
            .primary
            .and_then(|i| self.ids[i])
            .and_then(|id| ids.iter().position(|&v| v == Some(id)));
        if mode == Mode::Grace
            && self.grace.is_none()
            && primary.is_none()
            && let Some(id) = self.primary.and_then(|i| self.ids[i])
        {
            self.grace = Some((logical, id, now));
        }
        let mut expired = None;
        if let Some((slot, id, lost)) = self.grace {
            if now.saturating_sub(lost) >= grace {
                self.grace = None;
                expired = Some(slot);
            } else if let Some(i) = ids.iter().position(|v| v.is_some_and(|x| id.same(x)))
                && ids.iter().filter(|v| v.is_some_and(|x| id.same(x))).count() == 1
            {
                primary = Some(i);
                self.grace = None;
                self.used = now;
            }
        }
        // Losing a primary must not promote a resting secondary simply
        // because it happens to be the first device on the next poll.
        self.waiting = auto
            && mode != Mode::Grace
            && primary.is_none()
            && (self.waiting || self.primary.is_some())
            && ids.iter().any(Option::is_some);
        if primary.is_none() && self.grace.is_none() && expired.is_none() && !self.waiting {
            primary = ids.iter().position(Option::is_some);
            self.used = now;
        }
        // With automatic routing off, physical slots remain untouched.
        // Remember which real pad was in use for grace and the PS shortcut.
        if !auto
            && self.grace.is_none()
            && expired.is_none()
            && let Some(i) = pads.iter().position(|p| p.is_some_and(|v| v.pressed()))
            && !primary.is_some_and(|p| pads[p].is_some_and(|v| v.pressed()))
        {
            primary = Some(i);
        }
        if primary.is_some_and(|i| pads[i].is_some_and(|v| v.pressed())) {
            self.used = now;
        } else if auto
            && expired.is_none()
            && now.saturating_sub(self.used) >= 1_000_000
            && let Some(i) = pads.iter().position(|p| p.is_some_and(|v| v.pressed()))
        {
            primary = Some(i);
            self.grace = None;
            self.waiting = false;
            self.used = now;
        }
        let neutral = self.grace.map(|(slot, _, _)| slot);
        if let Some(slot) = neutral.or(expired).or(self.waiting.then_some(0)) {
            // Reserve the old logical slot even if the backend recycled its index.
            // Keep surviving secondaries in their old logical slots. A
            // recycled index with no matching identity must not appear as
            // a "new" pad in an empty secondary slot during the grace.
            routes = std::array::from_fn(|logical| {
                if logical == slot {
                    return None;
                }
                let id = old[logical].and_then(|p| self.ids[p])?;
                ids.iter()
                    .position(|&candidate| candidate == Some(id))
                    .or_else(|| {
                        let mut matches = ids
                            .iter()
                            .enumerate()
                            .filter(|(_, v)| v.is_some_and(|x| id.same(x)));
                        let first = matches.next()?.0;
                        matches.next().is_none().then_some(first)
                    })
            });
            for p in 0..PADS {
                if p != slot
                    && ids[p].is_some()
                    && routes[p].is_none()
                    && !routes.contains(&Some(p))
                {
                    routes[p] = Some(p);
                }
            }
        } else if let Some(i) = primary {
            if auto {
                routes.swap(0, i);
            } else if mode == Mode::Grace && retaining {
                if self.grace.is_none() && self.primary.is_none() {
                    routes.swap(logical, i);
                } else if let Some(p) = self.primary
                    && let Some(id) = self.ids[p]
                    && let Some(at) = ids.iter().position(|&x| x == Some(id))
                {
                    routes.swap(logical, at);
                }
            }
        }
        let changed = std::array::from_fn(|i| {
            old[i] != routes[i]
                || old[i].and_then(|p| self.ids[p]) != routes[i].and_then(|p| ids[p])
                || expired == Some(i)
        });
        self.primary = primary;
        self.ids = ids;
        self.routes = routes;
        Output {
            pads: std::array::from_fn(|i| {
                if neutral == Some(i) {
                    Some(PadState::default())
                } else {
                    routes[i].and_then(|p| pads[p])
                }
            }),
            changed,
            old,
            old_ids,
            primary: primary.and_then(|p| ids[p]),
            neutral,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn poll(r: &mut Router, now: u64, which: [u8; 2], press: [f32; 2], auto: bool) -> Output {
        let ids = std::array::from_fn(|i| {
            which
                .get(i)
                .filter(|&&x| x != 0)
                .map(|&x| Id::Hid(i as u64, Some([x; 6])))
        });
        let pads = std::array::from_fn(|i| {
            ids[i].map(|_| PadState {
                left_x: press[i],
                ..Default::default()
            })
        });
        r.sample_with_grace(pads, ids, now, Mode::Grace, auto, 20_000_000)
    }
    #[test]
    fn motor_target_tracks_connection_even_if_serial_is_reused() {
        let mut r = Router::default();
        assert_eq!(r.motor_target(0), None);
        r.routes[0] = Some(1);
        for (a,b) in [(Id::Sdl(7,Some([1;16])),Id::Sdl(8,Some([1;16]))),
                      (Id::Hid(7,Some([1;6])),Id::Hid(8,Some([1;6])))] {
            r.ids[1] = Some(a);
            let queued = r.motor_target(0);
            r.ids[1] = Some(b);
            assert!(a.same(b));
            assert_ne!(queued,r.motor_target(0));
            r.ids[1] = None;
            assert_eq!(r.motor_target(0),None);
        }
    }

    #[test]
    fn modes_and_pause_boundaries() {
        assert_eq!(mode(None, Some("on")), Mode::Pause);
        assert_eq!(mode(None, Some(" ON ")), Mode::Pause);
        assert_eq!(mode(None, Some("")), Mode::Normal);
        assert_eq!(mode(Some("grace"), Some("1")), Mode::Grace);
        assert_eq!(mode(Some("bad"), Some("1")), Mode::Normal);
        let mut p = super::super::DropPause::default();
        assert!(!p.pulse(0, true, || true));
        for (t, want) in [
            (0, false),
            (149000, false),
            (150000, true),
            (229999, true),
            (230000, false),
        ] {
            assert_eq!(p.pulse(t, false, || true), want);
        }
    }
    #[test]
    fn grace_has_no_startup_pad_and_expires_once() {
        let mut r = Router::default();
        let mut p = |now, ids| poll(&mut r, now, ids, [1.0, 0.0], false);
        assert!(p(0, [0, 0]).pads[0].is_none());
        assert!(p(1, [1, 0]).pads[0].unwrap().pressed());
        assert_eq!(p(2, [0, 0]).pads[0], Some(PadState::default()));
        assert_eq!(p(20_000_001, [2, 0]).neutral, Some(0));
        assert!(p(20_000_002, [1, 0]).pads[0].is_none());
        assert!(p(20_000_003, [1, 0]).pads[0].unwrap().pressed());
        assert_eq!(p(20_000_004, [0, 0]).neutral, Some(0));
        assert_eq!(p(20_000_005, [1, 0]).neutral, None);
    }
    #[test]
    fn recycled_xinput_index_cannot_reconnect_a_grace_slot() {
        let mut r = Router::default();
        let mut sample = |now: u64, connected: bool| {
            let pads =
                std::array::from_fn(|i| (connected && i == 0).then_some(PadState::default()));
            let ids = std::array::from_fn(|i| pads[i].map(|_| Id::Xinput(i)));
            r.sample_with_grace(pads, ids, now, Mode::Grace, false, 20_000_000)
        };
        sample(0, true);
        sample(1, false);
        let during = sample(2, true);
        assert_eq!(during.neutral, Some(0));
        assert_eq!(during.pads.iter().flatten().count(), 1);
        assert!(sample(20_000_001, true).pads.iter().all(Option::is_none));
        assert!(sample(20_000_002, true).pads[0].is_some());
    }
    #[test]
    fn serial_recovers_at_another_physical_index_without_swapping_survivors() {
        let mut r = Router::default();
        poll(&mut r, 0, [1, 2], [1., 0.], false);
        assert_eq!(poll(&mut r, 1, [2, 0], [0., 0.], false).neutral, Some(0));
        assert_eq!(r.routes[1], Some(0));
        let p = poll(&mut r, 19_999_999, [2, 1], [0., 1.], false);
        assert!(p.neutral.is_none() && p.pads[0].unwrap().pressed());
        assert_eq!(r.routes[0], Some(1));
        assert_eq!(r.routes[1], Some(0));
        assert!(Id::Sdl(1, Some([1; 16])).same(Id::Sdl(4, Some([1; 16]))));
        assert!(!Id::Sdl(1, None).same(Id::Sdl(4, None)));
    }
    #[test]
    fn grace_tracks_in_use_secondary_without_reassigning_normal_slots() {
        let mut r = Router::default();
        poll(&mut r, 0, [1, 2], [0., 0.], false);
        poll(&mut r, 1, [1, 2], [0., 1.], false);
        assert_eq!(r.routes[0], Some(0));
        assert_eq!(r.routes[1], Some(1));
        assert_eq!(poll(&mut r, 2, [1, 0], [0., 0.], false).neutral, Some(1));
    }
    #[test]
    fn automatic_pause_mode_never_promotes_drift_after_a_disconnect() {
        let mut r = Router::default();
        let mut sample = |now: u64, first: bool, x: f32| {
            let ids =
                std::array::from_fn(|i| (i == 1 || (first && i == 0)).then_some(Id::Xinput(i)));
            let pads = std::array::from_fn(|i| {
                ids[i].map(|_| PadState {
                    left_x: if i == 0 { 1.0 } else { x },
                    ..Default::default()
                })
            });
            r.sample(pads, ids, now, Mode::Pause, true)
        };
        assert!(sample(0, true, 0.0).pads[0].is_some());
        assert!(sample(999999, false, 1.0).pads[0].is_none());
        assert!(sample(1000000, false, 0.1).pads[0].is_none());
        assert!(sample(1000001, false, 1.0).pads[0].unwrap().pressed());
    }
    #[test]
    fn switches_only_after_idle_and_real_input() {
        let mut r = Router::default();
        poll(&mut r, 0, [1, 2], [1., 0.], true);
        poll(&mut r, 999999, [1, 2], [0., 1.], true);
        assert_eq!(r.routes[0], Some(0));
        poll(&mut r, 1000000, [1, 2], [0., 0.18], true);
        assert_eq!(r.routes[0], Some(0));
        let out = poll(&mut r, 1000000, [1, 2], [0., 1.], true);
        assert!(out.changed[0] && out.changed[1]);
        assert_eq!(r.routes[0], Some(1));
        assert_eq!(
            poll(&mut r, 1000010, [1, 0], [1., 0.], true).neutral,
            Some(0)
        );
        assert_eq!(poll(&mut r, 2000000, [1, 0], [1., 0.], true).neutral, None);
        assert_eq!(r.routes[0], Some(0));
    }
}

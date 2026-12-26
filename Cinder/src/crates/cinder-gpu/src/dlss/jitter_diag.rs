//! Read-only observations. The culling projection may be a separate view,
//! so a match is evidence, never permission to change a camera or TAA.
use std::sync::{LazyLock, Mutex};
static ENABLED: LazyLock<bool> =
    LazyLock::new(|| cinder_core::switch::asked("CINDER_JITTER_DIAG") == Some(true));
#[derive(Default)]
struct Queries {
    frame: u64,
    count: u32,
    phase: Option<(i32, i32)>,
}
impl Queries {
    fn note(&mut self, frame: u64, index: i32, count: i32, ok: bool) {
        if self.frame != frame {
            *self = Self {
                frame,
                ..Default::default()
            };
        }
        self.count += 1;
        self.phase = if ok && count > 0 {
            Some((index.rem_euclid(count), count))
        } else {
            None
        };
    }
    fn sample(&self, frame: u64) -> (u32, Option<(i32, i32)>) {
        if self.frame == frame {
            (self.count, self.phase)
        } else {
            (0, None)
        }
    }
}
static QUERIES: LazyLock<Mutex<Queries>> = LazyLock::new(Default::default);
static CULL: Mutex<Option<(u64, [f32; 2])>> = Mutex::new(None);

fn center(p: &[f32; 16], v: &[f32; 16]) -> Option<[f32; 2]> {
    if p[11].abs() != 1.0 || p[15] != 0.0 || v[0] <= 0.0 || v[5] >= 0.0 {
        return None;
    }
    let d = [p[8] * v[0] / p[11], p[9] * v[5] / p[11]];
    d.iter().all(|x| x.is_finite()).then_some(d)
}

/// Existing verified retail cull hook, not an additional camera hook.
pub fn cull_projection(p: &[f32; 16], v: &[f32; 16]) {
    if !*ENABLED {
        return;
    }
    let frame = crate::frame::current();
    let mut entry = CULL.lock().unwrap_or_else(|e| e.into_inner());
    *entry = center(p, v).map(|d| (frame, d));
}

fn projection(frame: u64, obs: Option<(u64, [f32; 2])>, submitted: [f32; 2]) -> &'static str {
    match obs {
        Some((f, d)) if f == frame && d == [0.; 2] => "centered",
        Some((f, d)) if f == frame && (0..2).all(|i| (d[i] - submitted[i]).abs() < 0.0001) => {
            "matches-submission"
        }
        Some((f, _)) if f == frame => "different-view-or-offset",
        _ => "unobserved",
    }
}

pub(super) fn query(desc: *const u8, code: u32) {
    if !*ENABLED {
        return;
    }
    let frame = crate::frame::current();
    let index: i32 = super::read(desc, 0x10);
    let count: i32 = super::read(desc, 0x14);
    QUERIES.lock().unwrap_or_else(|e| e.into_inner()).note(
        frame,
        index,
        count,
        code == super::FFX_OK,
    );
    let returned = if code == super::FFX_OK {
        let x: *const f32 = super::read(desc, 0x18);
        let y: *const f32 = super::read(desc, 0x20);
        // SAFETY: successful query just wrote both title result slots.
        if x.is_null() || y.is_null() {
            None
        } else {
            Some(unsafe { [x.read_unaligned(), y.read_unaligned()] })
        }
    } else {
        None
    };
    tracing::info!(frame, index, count, code, ?returned, "jitter query");
}
pub(crate) fn submit(provider: &str, offset: [f32; 2], mv_jittered: bool, reset: bool) {
    if !*ENABLED {
        return;
    }
    let frame = crate::frame::current();
    let (queries, phase) = QUERIES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .sample(frame);
    // A non-zero submission does not prove which matrix the title rendered with.
    let obs = *CULL.lock().unwrap_or_else(|e| e.into_inner());
    let cull_projection = projection(frame, obs, offset);
    tracing::info!(
        frame,
        provider,
        queries,
        ?phase,
        ?offset,
        mv_jittered,
        reset,
        cull_projection,
        "jitter submission"
    );
}
#[test]
fn no_stale_phase_or_synthetic_offset() {
    let mut q = Queries::default();
    q.note(1, -1, 8, true);
    assert_eq!(q.sample(1), (1, Some((7, 8))));
    assert_eq!(q.sample(2), (0, None));
    q.note(2, 0, 0, false);
    assert_eq!(q.sample(2), (1, None));
}

#[test]
fn projection_observation_requires_current_frame_and_valid_matrix() {
    let mut p = [0.; 16];
    let mut v = [0.; 16];
    assert_eq!(center(&p, &v), None);
    p[11] = -1.;
    v[0] = 512.;
    v[5] = -256.;
    assert_eq!(
        projection(4, Some((4, center(&p, &v).unwrap())), [1., 1.]),
        "centered"
    );
    p[8] = -0.5 / 512.;
    p[9] = 0.25 / 256.;
    let obs = Some((4, center(&p, &v).unwrap()));
    assert_eq!(projection(4, obs, [0.5, 0.25]), "matches-submission");
    assert_eq!(projection(5, obs, [0.5, 0.25]), "unobserved");
    p[8] = f32::NAN;
    assert!(center(&p, &v).is_none());
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted from PengVIn contributors, unstable 1fce0e4197be672b726489cf843772180e146ce9
// crates/pengvin-loader/src/cull_area.rs.
// Cinder: retail-image signature guards before patching any call site,
// CINDER_CULL_AREA_F64 switch (default ON), Windows loader integration.
//! Keeps the title's high-detail near-cull area steady while the camera is still
//! by recomputing its four far-plane corners in double precision (`f64`).
//!
//! What the title does (retail build `1.0.2.1`, image offsets): each frame the
//! cull-view builder (`+0xa1c600`, reading a view slot's camera at `+0x40`,
//! projection at `+0x80`, and viewport at `+0x200` as row-vector 4x4 `f32`
//! matrices) calls `+0x55ca220` eight times to unproject the four viewport
//! corners at depth 0 (near) and depth 1 (far). The title multiplies and inverts
//! the three matrices in `f32` using reciprocal estimates; with near = 0.05 and
//! far ~= 10,000 the product is ill-conditioned (`w ~= 1e-4` at depth 1), so
//! rounding swings the far corners by a median of 200 units (up to 850) between
//! frames on a stationary camera. Objects on the edge of the high-detail area
//! (flowers, foliage, props beside the player) drop out for single frames.
//!
//! All eight call sites are redirected to [`corner`], which calls the title's
//! function and then overwrites only the far point using `f64` Gauss-Jordan
//! elimination with partial pivoting. Every site and the callee's 108-byte
//! prologue/loads are verified before a single byte is patched.

use std::sync::OnceLock;

const RETAIL: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// `+0x55ca220` prologue and camera/projection loads from `rcx`.
const CORNER_FN_RVA: usize = 0x55c_a220;
const CORNER_FN_BYTES: [u8; 104] = [
    0x48, 0x81, 0xec, 0x88, 0x00, 0x00, 0x00, 0xc5, 0x78, 0x29, 0x6c, 0x24, 0x70, 0xc5, 0x78, 0x29,
    0x64, 0x24, 0x60, 0xc5, 0x78, 0x29, 0x5c, 0x24, 0x50, 0xc5, 0x78, 0x29, 0x54, 0x24, 0x40, 0xc5,
    0x78, 0x29, 0x4c, 0x24, 0x30, 0xc5, 0x78, 0x29, 0x44, 0x24, 0x20, 0xc5, 0xf8, 0x29, 0x7c, 0x24,
    0x10, 0xc5, 0xf8, 0x29, 0x34, 0x24, 0xc5, 0xf8, 0x28, 0xa9, 0x90, 0x00, 0x00, 0x00, 0xc4, 0xe2,
    0x79, 0x18, 0x41, 0x44, 0xc5, 0x78, 0x28, 0x81, 0xb0, 0x00, 0x00, 0x00, 0xc4, 0x62, 0x79, 0x18,
    0x49, 0x4c, 0xc5, 0xf8, 0x28, 0xb1, 0x80, 0x00, 0x00, 0x00, 0xc4, 0xe2, 0x79, 0x18, 0x59, 0x40,
    0xc5, 0xf8, 0x28, 0xb9, 0xa0, 0x00, 0x00, 0x00,
];

/// The cull-view builder's 8 direct `call rel32` sites targeting `+0x55ca220`:
/// four for the 5-point area, four for the 8-point area.
const CALLS: [(usize, [u8; 5]); 8] = [
    (0xa1_c6c9, [0xe8, 0x52, 0xdb, 0xba, 0x04]),
    (0xa1_c6e6, [0xe8, 0x35, 0xdb, 0xba, 0x04]),
    (0xa1_c703, [0xe8, 0x18, 0xdb, 0xba, 0x04]),
    (0xa1_c720, [0xe8, 0xfb, 0xda, 0xba, 0x04]),
    (0xa1_c8ab, [0xe8, 0x70, 0xd9, 0xba, 0x04]),
    (0xa1_c8cd, [0xe8, 0x4e, 0xd9, 0xba, 0x04]),
    (0xa1_c8ef, [0xe8, 0x2c, 0xd9, 0xba, 0x04]),
    (0xa1_c914, [0xe8, 0x07, 0xd9, 0xba, 0x04]),
];

/// Matrix offsets inside the title's view slot.
const CAMERA: usize = 0x40;
const PROJECTION: usize = 0x80;
const VIEWPORT: usize = 0x200;

/// `(slot, viewport_x, viewport_y, out_near_depth0, out_far_depth1)`.
type CornerFn = unsafe extern "win64" fn(*const u8, f32, f32, *mut [f32; 4], *mut [f32; 4]);

static BASE: OnceLock<usize> = OnceLock::new();

type Matrix = [[f64; 4]; 4];

fn widened(m: &[f32; 16]) -> Matrix {
    std::array::from_fn(|r| std::array::from_fn(|c| f64::from(m[r * 4 + c])))
}

fn product(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..4).map(|k| a[r][k] * b[k][c]).sum()))
}

/// Gauss-Jordan elimination with partial pivoting; returns `None` for singular or
/// non-finite matrices.
fn inverse(m: &Matrix) -> Option<Matrix> {
    let mut a = *m;
    let mut inv: Matrix =
        std::array::from_fn(|r| std::array::from_fn(|c| if r == c { 1.0 } else { 0.0 }));
    for col in 0..4 {
        let pivot = (col..4).max_by(|&x, &y| a[x][col].abs().total_cmp(&a[y][col].abs()))?;
        a.swap(pivot, col);
        inv.swap(pivot, col);
        let d = a[col][col];
        if d == 0.0 || !d.is_finite() {
            return None;
        }
        for c in 0..4 {
            a[col][c] /= d;
            inv[col][c] /= d;
        }
        for r in (0..4).filter(|&r| r != col) {
            let k = a[r][col];
            for c in 0..4 {
                a[r][c] -= k * a[col][c];
                inv[r][c] -= k * inv[col][c];
            }
        }
    }
    Some(inv)
}

/// World-space point that `camera * projection * viewport` maps to `(x, y)` at
/// depth 1, solved in `f64` with `w = 1.0`.
fn far_point(
    camera: &[f32; 16],
    projection: &[f32; 16],
    viewport: &[f32; 16],
    x: f32,
    y: f32,
) -> Option<[f32; 4]> {
    let to_viewport = product(
        &product(&widened(camera), &widened(projection)),
        &widened(viewport),
    );
    let from_viewport = inverse(&to_viewport)?;
    let at = [f64::from(x), f64::from(y), 1.0, 1.0];
    let h: [f64; 4] = std::array::from_fn(|c| (0..4).map(|k| at[k] * from_viewport[k][c]).sum());
    if h[3] == 0.0 || !h.iter().all(|v| v.is_finite()) {
        return None;
    }
    Some([
        (h[0] / h[3]) as f32,
        (h[1] / h[3]) as f32,
        (h[2] / h[3]) as f32,
        1.0,
    ])
}

unsafe extern "win64" fn corner(
    slot: *const u8,
    x: f32,
    y: f32,
    near: *mut [f32; 4],
    far: *mut [f32; 4],
) {
    let Some(&base) = BASE.get() else {
        return;
    };
    // SAFETY: verified retail callee at `base + CORNER_FN_RVA`, invoked with
    // the exact arguments forwarded from the title's call site.
    let title = unsafe { std::mem::transmute::<usize, CornerFn>(base + CORNER_FN_RVA) };
    // SAFETY: as above.
    unsafe { title(slot, x, y, near, far) };
    if slot.is_null() || far.is_null() {
        return;
    }
    // SAFETY: `title` just read the three 4x4 f32 matrices from `slot`.
    let matrix = |at: usize| unsafe { std::ptr::read_unaligned(slot.add(at).cast::<[f32; 16]>()) };
    let projection = matrix(PROJECTION);
    let viewport = matrix(VIEWPORT);
    cinder_gpu::dlss::jitter_diag::cull_projection(&projection, &viewport);
    if let Some(point) = far_point(&matrix(CAMERA), &projection, &viewport, x, y) {
        // SAFETY: `title` just wrote the far point to `far`.
        unsafe { std::ptr::write_unaligned(far, point) };
    }
}

fn enabled() -> bool {
    cinder_core::switch::asked("CINDER_CULL_AREA_F64").unwrap_or(true)
}

fn bytes_match(base: usize, size: usize, rva: usize, expected: &[u8]) -> bool {
    if rva.checked_add(expected.len()).is_none_or(|end| end > size) {
        return false;
    }
    // SAFETY: `[rva, rva + expected.len())` is verified within the mapped image of `size` bytes.
    unsafe { std::slice::from_raw_parts((base + rva) as *const u8, expected.len()) == expected }
}

/// Redirects the cull-view builder's 8 far-corner calls to [`corner`], unless
/// disabled via `CINDER_CULL_AREA_F64=0` or any byte signature fails to match.
///
/// Call while loading the mapped title image, before any title thread runs.
pub(crate) fn install(hash: &str, base: usize, size: usize) {
    if !enabled() {
        tracing::info!("cull area: stock f32 far corners (CINDER_CULL_AREA_F64=0)");
        return;
    }
    if !hash.eq_ignore_ascii_case(RETAIL) {
        return;
    }
    if !bytes_match(base, size, CORNER_FN_RVA, &CORNER_FN_BYTES)
        || CALLS
            .iter()
            .any(|&(rva, bytes)| !bytes_match(base, size, rva, &bytes))
    {
        tracing::warn!(
            "cull area: signature mismatch, leaving all 8 far-corner call sites untouched"
        );
        return;
    }
    let _ = BASE.set(base);
    let mut patched = 0usize;
    for (rva, call) in CALLS {
        // SAFETY: all 8 call sites and the callee prologue were verified above;
        // no title thread is running yet.
        match unsafe { cinder_loader::call_site(base + rva, &call, corner as *const () as usize) } {
            Ok(()) => patched += 1,
            Err(error) => {
                tracing::warn!(
                    %error,
                    rva = %format_args!("+{rva:#x}"),
                    patched,
                    "cull area: failed to patch call site"
                );
                return;
            }
        }
    }
    tracing::info!(
        sites = patched,
        "cull area: far-plane frustum corners solved in f64 (CINDER_CULL_AREA_F64=0 to disable)"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn title_like(c: [f32; 3]) -> ([f32; 16], [f32; 16], [f32; 16]) {
        let camera = [
            0.0, 1.0, 0.0, 0.0, //
            -1.0, 0.0, 0.0, 0.0, //
            0.0, 0.0, 1.0, 0.0, //
            c[1], -c[0], -c[2], 1.0,
        ];
        let projection = [
            1.218_750_1, 0.0, 0.0, 0.0, //
            0.0, 2.166_667, 0.0, 0.0, //
            0.0, 0.0, -1.000_005, -1.0, //
            0.0, 0.0, -0.050_000_25, 0.0,
        ];
        let viewport = [
            208.0, 0.0, 0.0, 0.0, //
            0.0, -120.0, 0.0, 0.0, //
            0.0, 0.0, 1.0, 0.0, //
            208.0, 120.0, 0.0, 1.0,
        ];
        (camera, projection, viewport)
    }

    #[test]
    fn far_corners_lie_on_the_far_plane_through_the_viewport_corners() {
        let c = [-3805.496_f32, -6096.4756, 2592.5566];
        let (camera, projection, viewport) = title_like(c);
        let p = |i: usize| f64::from(projection[i]);
        let z = p(14) / (p(11) - p(10));
        let cases = [
            ("top left", 0.0, 0.0, -1.0, 1.0),
            ("top right", 416.0, 0.0, 1.0, 1.0),
            ("bottom right", 416.0, 240.0, 1.0, -1.0),
            ("bottom left", 0.0, 240.0, -1.0, -1.0),
        ];
        for (name, x, y, ndc_x, ndc_y) in cases {
            let seen = [ndc_x * -z / p(0), ndc_y * -z / p(5), z];
            let want = [
                f64::from(c[0]) + seen[1],
                f64::from(c[1]) - seen[0],
                f64::from(c[2]) + seen[2],
            ];
            let got = far_point(&camera, &projection, &viewport, x, y).expect("invertible view");
            for k in 0..3 {
                assert!(
                    (f64::from(got[k]) - want[k]).abs() < 0.01,
                    "case {name}: {got:?} against {want:?}"
                );
            }
            assert_eq!(got[3], 1.0, "case {name}");
        }
    }

    #[test]
    fn singular_view_returns_none() {
        let (camera, mut projection, viewport) = title_like([0.0, 0.0, 0.0]);
        projection[0] = 0.0;
        assert_eq!(far_point(&camera, &projection, &viewport, 0.0, 0.0), None);
    }

    #[test]
    fn all_eight_call_sites_target_corner_fn() {
        for (rva, bytes) in CALLS {
            assert_eq!(bytes[0], 0xe8);
            let rel = i32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]) as isize;
            assert_eq!((rva + 5).wrapping_add_signed(rel), CORNER_FN_RVA);
        }
    }

    #[test]
    fn inverse_multiplies_to_identity() {
        let m: Matrix = [
            [2.0, 1.0, 0.0, 3.0],
            [0.0, 4.0, -1.0, 2.0],
            [1.0, 0.0, 3.0, -1.0],
            [0.0, 2.0, 1.0, 5.0],
        ];
        let inv = inverse(&m).expect("invertible");
        let id = product(&m, &inv);
        for r in 0..4 {
            for c in 0..4 {
                let want = if r == c { 1.0 } else { 0.0 };
                assert!((id[r][c] - want).abs() < 1e-12, "id[{r}][{c}] = {}", id[r][c]);
            }
        }
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted from PengVIn Open Patch 4afad2b633f319ed8600880d0606054cb0f7ea71
// (oid 43c09175905d22aef60e2076eee6d9944393977d, JohnRockstar):
// crates/pengvin-loader/src/population.rs and crates/pengvin-loader/src/script_hook.rs.
//! Ambient population density scaling via the title's own per-frame natives:
//! - `SET_PED_DENSITY_MULTIPLIER_THIS_FRAME` (`CINDER_PED_DENSITY`)
//! - `SET_RANDOM_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME` (`CINDER_TRAFFIC_DENSITY`)
//! - `SET_PARKED_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME` (`CINDER_PARKED_DENSITY`)
//!
//! All three default to `1.0` (unset). When all three remain at `1.0`, NO hook
//! is placed and NO native is called. Values `< 1.0` are clamped to `0.0..1.0`
//! and submitted once per world frame; values `>= 1.0` leave the title's own
//! density untouched so mission scripts that temporarily raise density above
//! `1.0` are never capped (and for vehicles, the title keeps the lower of the
//! frame's values, so missions that empty streets still do).
//!
//! Hook-site safety vs `cinder-loader/src/script_vm.rs`:
//! Cinder's null-object script fault handler validates the prologue of
//! `SCRIPT_CALL` (`+0x3DE1F10`). We therefore hook `SCRIPT_INTERPRET`
//! (`+0x3DE2550`, 19-byte position-independent prologue, outside `script::BODY`
//! `0x3DE256C..0x3DE9BAB` and unchecked by `script_vm.rs`) using
//! `cinder_loader::callhook::hook_entry`, which preserves every register,
//! leaves zero stack frame of ours during interpreter execution, and verifies
//! all 19 entry bytes and all three native handlers before writing anything.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// `script_interpret` entry in retail 1.0.2.1 (NOT `0x3DE1F10`, which
/// `cinder-loader/src/script_vm.rs` hashes/compares on null-object faults).
const SCRIPT_INTERPRET: usize = 0x3DE_2550;
const SCRIPT_INTERPRET_HEAD: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xD8,
    0x04, 0x00, 0x00,
];

const FRAME_NUMBER: usize = 0xA94_37AC;
const PLAYER_PED: usize = 0xAB5_6E38;

const TLS_SCRIPT_THREAD: usize = 0x1478;
const TLS_SCRIPT_ID: usize = 0x0F38;
const TLS_VM_READY: usize = 0x0F48;
const THREAD_INSTANCE: usize = 0x08;
const THREAD_CALLS: usize = 0x60;
const INSTANCE_ID: usize = 0x348;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Density {
    /// `SET_PED_DENSITY_MULTIPLIER_THIS_FRAME`.
    Ped = 0,
    /// `SET_RANDOM_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME` (ambient traffic).
    Vehicle = 1,
    /// `SET_PARKED_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME`.
    ParkedVehicle = 2,
}

struct NativeSpec {
    density: Density,
    name: &'static str,
    env: &'static str,
    id: u64,
    rva: usize,
}

const NATIVES: [NativeSpec; 3] = [
    NativeSpec {
        density: Density::Ped,
        name: "SET_PED_DENSITY_MULTIPLIER_THIS_FRAME",
        env: "CINDER_PED_DENSITY",
        id: 0x20E1_0293_D13A_DD21,
        rva: 0x4BD_8960,
    },
    NativeSpec {
        density: Density::Vehicle,
        name: "SET_RANDOM_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME",
        env: "CINDER_TRAFFIC_DENSITY",
        id: 0x6F1E_15F3_E06E_2BBB,
        rva: 0x4A9_0FD0,
    },
    NativeSpec {
        density: Density::ParkedVehicle,
        name: "SET_PARKED_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME",
        env: "CINDER_PARKED_DENSITY",
        id: 0xC729_E2B5_0120_5689,
        rva: 0x4A9_08C0,
    },
];

impl Density {
    pub const ALL: [Density; 3] = [Density::Ped, Density::Vehicle, Density::ParkedVehicle];

    fn cell(self) -> &'static AtomicU32 {
        static CELLS: [AtomicU32; 3] = [const { AtomicU32::new(UNSET) }; 3];
        &CELLS[self as usize]
    }
}

/// Sentinel NaN meaning "leave the title's own density untouched".
const UNSET: u32 = 0x7FC0_DEAD;

/// Sets a density multiplier. `None`, non-finite, or `>= 1.0` clears the
/// override so the native is not called; values `< 1.0` are clamped to `>= 0.0`.
pub fn set(density: Density, value: Option<f32>) {
    let bits = clamp_density(value).map_or(UNSET, f32::to_bits);
    density.cell().store(bits, Ordering::Relaxed);
}

pub fn get(density: Density) -> Option<f32> {
    let bits = density.cell().load(Ordering::Relaxed);
    (bits != UNSET).then(|| f32::from_bits(bits))
}

/// Whether at least one density multiplier is active (`< 1.0`).
pub fn any() -> bool {
    Density::ALL.into_iter().any(|d| get(d).is_some())
}

fn clamp_density(value: Option<f32>) -> Option<f32> {
    value
        .filter(|v| v.is_finite() && *v < 1.0)
        .map(|v| v.max(0.0))
}

fn parse_env_density(var: &str, raw: Option<&str>) -> Option<f32> {
    let text = raw?.trim();
    if text.is_empty() {
        return None;
    }
    match text.parse::<f32>() {
        Ok(v) if v.is_finite() => clamp_density(Some(v)),
        _ => {
            tracing::warn!(var, value = text, "population: invalid float, using default 1.0");
            None
        }
    }
}

fn load_env_settings() {
    for spec in &NATIVES {
        let raw = std::env::var(spec.env).ok();
        if let Some(value) = parse_env_density(spec.env, raw.as_deref()) {
            set(spec.density, Some(value));
        }
    }
}

/// Verifies a native handler function at `rva` inside `image` has the title's
/// standard native handler shape (`cmp dword ptr [rcx+0x10], 0; [mov r, rcx];
/// js target`) and that `target` begins with `mov rax, [r]` (`48 8B`) followed
/// at `target + 3` by `mov rcx, expected_id` (`48 B9 <id_le8>`).
fn verify_handler_bytes(image: &[u8], rva: usize, expected_id: u64) -> bool {
    let Some(head) = image.get(rva..rva + 40) else {
        return false;
    };
    (0..24).any(|k| {
        if head[k..k + 4] != [0x83, 0x79, 0x10, 0x00] {
            return false;
        }
        let j = if head[k + 4] == 0x48 && head[k + 5] == 0x89 && head[k + 6] & 0xF8 == 0xC8 {
            k + 7
        } else {
            k + 4
        };
        let target = match head[j] {
            0x78 => (rva + j + 2).wrapping_add_signed(isize::from(head[j + 1] as i8)),
            0x0F if head[j + 1] == 0x88 => {
                let rel = i32::from_le_bytes(head[j + 2..j + 6].try_into().unwrap_or_default());
                (rva + j + 6).wrapping_add_signed(rel as isize)
            }
            _ => return false,
        };
        let Some(thunk) = image.get(target..target + 13) else {
            return false;
        };
        thunk[0..2] == [0x48, 0x8B]
            && thunk[3..5] == [0x48, 0xB9]
            && u64::from_le_bytes(thunk[5..13].try_into().unwrap_or_default()) == expected_id
    })
}

struct State {
    base: usize,
    handlers: [usize; 3],
}

static STATE: OnceLock<State> = OnceLock::new();
static LAST_FRAME: AtomicU32 = AtomicU32::new(u32::MAX);
static BUSY: AtomicBool = AtomicBool::new(false);

#[repr(C)]
struct NativeContext {
    args: *mut u64,
    ret: *mut u64,
    argc: i32,
    retc: u32,
}

#[repr(C, align(16))]
struct Cells([u64; 16]);

struct BusyGuard;
impl Drop for BusyGuard {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::Release);
    }
}

struct ScriptContextGuard {
    current: *mut usize,
    was: usize,
    id: *mut u32,
    id_was: u32,
}

impl Drop for ScriptContextGuard {
    fn drop(&mut self) {
        // SAFETY: pointers into this thread's live title static TLS block.
        unsafe {
            self.id.write(self.id_was);
            self.current.write(self.was);
        }
    }
}

#[cfg(target_arch = "x86_64")]
unsafe extern "C" fn on_script_interpret(regs: *mut cinder_loader::callhook::Regs) {
    let Some(state) = STATE.get() else { return };
    if !any() {
        return;
    }
    // SAFETY: `FRAME_NUMBER` is a u32 in the mapped title's `.data` section.
    let frame = unsafe { ((state.base + FRAME_NUMBER) as *const u32).read_volatile() };
    if frame == LAST_FRAME.load(Ordering::Relaxed) {
        return;
    }
    if BUSY.swap(true, Ordering::Acquire) {
        return;
    }
    let _busy = BusyGuard;

    // SAFETY: `regs` is the callhook thunk's saved register block.
    let thread = unsafe { (*regs).rcx as usize };
    if thread == 0 {
        return;
    }
    let tls = crate::hooks::title_tls_block();
    if tls == 0 {
        return;
    }

    // SAFETY: reads of the title's live TLS block, script thread, and `.data` globals.
    unsafe {
        if ((tls + TLS_VM_READY) as *const u8).read() == 0 {
            return;
        }
        let current = (tls + TLS_SCRIPT_THREAD) as *mut usize;
        let was = current.read();
        // Run only on outermost interpreter calls (never on recursive calls).
        if was != thread || ((thread + THREAD_CALLS) as *const u32).read() != 1 {
            return;
        }
        let instance = ((thread + THREAD_INSTANCE) as *const usize).read();
        if instance == 0 {
            return;
        }
        let ped = ((state.base + PLAYER_PED) as *const usize).read_volatile();
        if ped == 0 {
            return;
        }
        let thread_id = ((instance + INSTANCE_ID) as *const u32).read();
        let id = (tls + TLS_SCRIPT_ID) as *mut u32;
        let id_was = id.read();
        let _ctx = ScriptContextGuard {
            current,
            was,
            id,
            id_was,
        };
        current.write(thread);
        id.write(thread_id);
        LAST_FRAME.store(frame, Ordering::Relaxed);

        for density in Density::ALL {
            if let Some(multiplier) = get(density) {
                let handler = state.handlers[density as usize];
                if handler == 0 {
                    continue;
                }
                let mut args = Cells([0; 16]);
                args.0[0] = u64::from(multiplier.to_bits());
                let mut ctx = NativeContext {
                    args: args.0.as_mut_ptr(),
                    ret: std::ptr::null_mut(),
                    argc: 1,
                    retc: 0,
                };
                let f: extern "win64" fn(*mut NativeContext) = std::mem::transmute(handler);
                f(&mut ctx);
            }
        }
    }
}

/// Reads `CINDER_PED_DENSITY`, `CINDER_TRAFFIC_DENSITY`, and
/// `CINDER_PARKED_DENSITY`, and installs the per-frame density hook ONLY if at
/// least one value is `< 1.0`. Call before any title thread starts.
pub fn install(blake3_hex: &str, base: usize, image_size: usize) {
    load_env_settings();
    if !any() {
        return;
    }
    if !blake3_hex.eq_ignore_ascii_case(RETAIL_BUILD) {
        tracing::warn!("population: unsupported build, density multipliers ignored");
        return;
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let _ = (base, image_size);
        return;
    }
    #[cfg(target_arch = "x86_64")]
    {
        let needed = [
            SCRIPT_INTERPRET + SCRIPT_INTERPRET_HEAD.len(),
            FRAME_NUMBER + 4,
            PLAYER_PED + 8,
            NATIVES[0].rva + 40,
            NATIVES[1].rva + 40,
            NATIVES[2].rva + 40,
        ]
        .into_iter()
        .max()
        .unwrap_or(0);
        if image_size < needed {
            tracing::warn!("population: mapped image too small, density multipliers disabled");
            return;
        }
        // SAFETY: `base..base + image_size` is the mapped retail image, read-only check.
        let image = unsafe { std::slice::from_raw_parts(base as *const u8, image_size) };
        if image[SCRIPT_INTERPRET..SCRIPT_INTERPRET + SCRIPT_INTERPRET_HEAD.len()]
            != SCRIPT_INTERPRET_HEAD
        {
            tracing::warn!(
                "population: script_interpret prologue at +0x3de2550 does not match; disabled"
            );
            return;
        }
        let mut handlers = [0usize; 3];
        for spec in &NATIVES {
            if !verify_handler_bytes(image, spec.rva, spec.id) {
                tracing::warn!(
                    native = spec.name,
                    rva = format_args!("{:#x}", spec.rva),
                    "population: native handler signature mismatch; disabled"
                );
                return;
            }
            handlers[spec.density as usize] = base + spec.rva;
        }
        if STATE.set(State { base, handlers }).is_err() {
            return;
        }
        // SAFETY: verified retail image and all 19 prologue bytes above; no
        // title thread is running yet.
        match unsafe {
            cinder_loader::callhook::hook_entry(
                base + SCRIPT_INTERPRET,
                &SCRIPT_INTERPRET_HEAD,
                on_script_interpret,
            )
        } {
            Ok(()) => tracing::info!(
                ped = ?get(Density::Ped),
                traffic = ?get(Density::Vehicle),
                parked = ?get(Density::ParkedVehicle),
                "population: per-frame density scaling installed at +0x3de2550"
            ),
            Err(error) => tracing::warn!(
                %error,
                "population: could not hook script_interpret at +0x3de2550; disabled"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn density_clamps_below_one_and_leaves_one_or_above_unset() {
        assert_eq!(clamp_density(None), None);
        assert_eq!(clamp_density(Some(1.0)), None);
        assert_eq!(clamp_density(Some(2.5)), None);
        assert_eq!(clamp_density(Some(f32::NAN)), None);
        assert_eq!(clamp_density(Some(f32::INFINITY)), None);
        assert_eq!(clamp_density(Some(0.65)), Some(0.65));
        assert_eq!(clamp_density(Some(0.0)), Some(0.0));
        assert_eq!(clamp_density(Some(-0.5)), Some(0.0));
    }

    #[test]
    fn env_parser_handles_whitespace_default_and_invalid_values() {
        assert_eq!(parse_env_density("TEST", None), None);
        assert_eq!(parse_env_density("TEST", Some("")), None);
        assert_eq!(parse_env_density("TEST", Some(" 1.0 ")), None);
        assert_eq!(parse_env_density("TEST", Some(" 0.5 ")), Some(0.5));
        assert_eq!(parse_env_density("TEST", Some("-1")), Some(0.0));
        assert_eq!(parse_env_density("TEST", Some("abc")), None);
        assert_eq!(parse_env_density("TEST", Some("NaN")), None);
    }

    #[test]
    fn set_get_and_any_track_active_overrides() {
        for d in Density::ALL {
            set(d, None);
        }
        assert!(!any());
        set(Density::Ped, Some(0.25));
        assert!(any());
        assert_eq!(get(Density::Ped), Some(0.25));
        set(Density::Vehicle, Some(4.0));
        assert_eq!(get(Density::Vehicle), None);
        set(Density::Vehicle, Some(-1.0));
        assert_eq!(get(Density::Vehicle), Some(0.0));
        set(Density::ParkedVehicle, Some(0.75));
        assert_eq!(get(Density::ParkedVehicle), Some(0.75));
        for d in Density::ALL {
            set(d, None);
        }
        assert!(!any());
    }

    #[test]
    fn verify_handler_recognizes_rel8_and_rel32_native_shapes() {
        let id = NATIVES[0].id;
        // Shape 1: `cmp dword [rcx+0x10], 0; mov rax, rcx; js +0x10; ... mov rax, [rax]; mov rcx, id`
        let mut img = vec![0x90u8; 0x100];
        let start = 0x20usize;
        img[start..start + 4].copy_from_slice(&[0x83, 0x79, 0x10, 0x00]);
        img[start + 4..start + 7].copy_from_slice(&[0x48, 0x89, 0xC8]);
        // `js` at start+7 (next = start+9), target = start+0x20 => rel8 = 0x17.
        img[start + 7..start + 9].copy_from_slice(&[0x78, 0x17]);
        let target = start + 0x20;
        img[target..target + 3].copy_from_slice(&[0x48, 0x8B, 0x00]);
        img[target + 3..target + 5].copy_from_slice(&[0x48, 0xB9]);
        img[target + 5..target + 13].copy_from_slice(&id.to_le_bytes());

        assert!(verify_handler_bytes(&img, start, id));
        assert!(!verify_handler_bytes(&img, start, id ^ 1));

        // Shape 2: without `mov r, rcx`, using `js rel32`.
        let mut img2 = vec![0x90u8; 0x200];
        let start2 = 0x10usize;
        img2[start2..start2 + 4].copy_from_slice(&[0x83, 0x79, 0x10, 0x00]);
        // `js rel32` at start2+4 (next = start2+10), target = start2+0x90 => rel32 = 0x86.
        img2[start2 + 4..start2 + 6].copy_from_slice(&[0x0F, 0x88]);
        img2[start2 + 6..start2 + 10].copy_from_slice(&(0x86i32).to_le_bytes());
        let target2 = start2 + 0x90;
        img2[target2..target2 + 3].copy_from_slice(&[0x48, 0x8B, 0x09]);
        img2[target2 + 3..target2 + 5].copy_from_slice(&[0x48, 0xB9]);
        img2[target2 + 5..target2 + 13].copy_from_slice(&NATIVES[1].id.to_le_bytes());

        assert!(verify_handler_bytes(&img2, start2, NATIVES[1].id));
        img2[target2] = 0x90;
        assert!(!verify_handler_bytes(&img2, start2, NATIVES[1].id));
    }
}

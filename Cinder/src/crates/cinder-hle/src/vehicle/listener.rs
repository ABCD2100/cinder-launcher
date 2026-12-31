//! First-person car listener, after oQualy's source on Darner #1437.
//! Keep the title's orientation, height and fore/aft offset. Only the
//! position along the car's local right axis changes.
use super::*;
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

const CALL: usize = 0xb4_28a7;
const ORIGINAL: usize = 0xb4_3240;
const SITES: &[(usize, &[u8])] = &[
    (
        0x934bf5,
        &[0xc5, 0xf8, 0x28, 0x40, 0x70, 0x48, 0x8d, 0x5c, 0x24, 0x50],
    ),
    (
        0xc49b5d,
        &[0xc5, 0xf8, 0x28, 0x70, 0x50, 0xc5, 0xc0, 0x57, 0xff],
    ),
    (
        0xb43240,
        &[
            0x56, 0x57, 0x53, 0x48, 0x81, 0xec, 0x80, 0x00, 0x00, 0x00, 0x48, 0x8b, 0x9c, 0x24,
            0xc0, 0x00, 0x00, 0x00, 0x48, 0x89, 0xd6, 0x85, 0xc9, 0x75, 0x69,
        ],
    ),
    (
        0x520bd90,
        &[
            0xc5, 0xf9, 0x6f, 0x15, 0xd8, 0x11, 0xe2, 0x04, 0xc5, 0xfc, 0x10, 0x05, 0xb0, 0x11,
            0xe2, 0x04,
        ],
    ),
    (
        0x4daf0b0,
        &[
            0x83, 0xb9, 0x50, 0x01, 0x00, 0x00, 0x00, 0x74, 0x0a, 0xc5, 0xf8, 0x28, 0x41, 0x50,
            0xc5, 0xf8, 0x29, 0x02, 0xc3,
        ],
    ),
    (
        0x4dd7510,
        &[
            0x48, 0x83, 0xec, 0x28, 0xe8, 0x27, 0x00, 0x00, 0x00, 0x48, 0x85, 0xc0, 0x74, 0x0f,
            0xf6, 0x40, 0x10, 0x20, 0x74, 0x09, 0x48, 0x8b, 0x80, 0x98, 0x08, 0x00, 0x00,
        ],
    ),
    (
        0xb4289f,
        &[
            0x48, 0x89, 0x44, 0x24, 0x20, 0xc5, 0xf8, 0x77, 0xe8, 0x94, 0x09, 0x00, 0x00, 0x8b,
            0x15, 0xf6, 0x34,
        ],
    ),
];
static IMAGE: AtomicUsize = AtomicUsize::new(0);

fn bytes<const N: usize>(at: usize) -> Option<[u8; N]> {
    let mut data = [0; N];
    let mut got = 0;
    // SAFETY: the kernel checks each source, including volatile pool entries.
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            at as *const _,
            data.as_mut_ptr().cast(),
            N,
            &mut got,
        )
    };
    (ok != 0 && got == N).then_some(data)
}

fn word(at: usize) -> Option<usize> {
    Some(usize::from_le_bytes(bytes(at)?))
}

fn pointer(at: usize) -> Option<usize> {
    word(at).filter(|&p| ptr_ok(p as u64))
}

fn byte(at: usize) -> Option<u8> {
    Some(bytes::<1>(at)?[0])
}

fn dword(at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes(at)?))
}

fn car(base: usize) -> Option<usize> {
    let player = pointer(base + LOCAL_PLAYER)?;
    let handle = dword(player + 0x9c)?;
    let index = (handle & INVALID_HANDLE_IDX) as usize;
    let stride = dword(base + PED_COMP_STRIDE)? as usize;
    if byte(player + 0x30)? != ENTITY_TYPE_PED
        || handle & 0x003e_0000 != 0x60000
        || index >= 0x10000
        || !(0x48..=0x400).contains(&stride)
    {
        return None;
    }
    let map = word(base + PED_COMP_MAP).filter(|&p| ptr_ok_u16(p as u64))?;
    let pools = pointer(base + PED_COMP_POOLS)?;
    let find = |(id, flags, mask, offset): (usize, usize, u8, usize)| {
        let slot = u16::from_le_bytes(bytes(map + 2 * (index * stride + id))?);
        let pool = pointer(pools + 16 * id)?;
        let size = word(pools + 16 * id + 8)?;
        if slot == u16::MAX || !(offset + 8..=0x40000).contains(&size) {
            return None;
        }
        let component = pool + usize::from(slot) * size;
        if byte(component + flags)? & mask == 0 {
            return None;
        }
        let v = word(component + offset)? & !0xf;
        if !ptr_ok(v as u64) || byte(v + 0x30)? != ENTITY_TYPE_VEHICLE {
            return None;
        }
        let model = pointer(v + 0x20)?;
        (byte(model + 0x99)? & MODEL_TYPE_MASK == MODEL_TYPE_VEHICLE
            && dword(model + VEH_MODEL_TYPE_OFF as usize)? == 0)
            .then_some(v)
    };
    [
        (PED_COMP_VEHICLE, 0x10, 0x20, 0x898),
        (PED_COMP_VEH_ALT, 0xdb2, 1, 0xda0),
    ]
    .into_iter()
    .find_map(find)
}

fn centered(listener: &[f32; 16], car: &[f32; 16]) -> Option<[f32; 3]> {
    let dot = |a: &[f32], b: &[f32]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    for pose in [listener, car] {
        for i in [0, 4, 8] {
            for j in [0, 4, 8] {
                let error = dot(&pose[i..], &pose[j..]) - if i == j { 1.0 } else { 0.0 };
                if !error.is_finite() || error.abs() >= 0.06 {
                    return None;
                }
            }
        }
    }
    let cells = car[15].to_bits();
    let center = [
        car[12] + 32.0 * f32::from(cells as i16),
        car[13] + 32.0 * f32::from((cells >> 16) as i16),
        car[14],
    ];
    let delta: [f32; 3] = std::array::from_fn(|i| listener[12 + i] - center[i]);
    let side = dot(&delta, car) / dot(car, car);
    if !(0.02..=1.5).contains(&side.abs()) || dot(&delta, &delta) > 36.0 {
        return None;
    }
    Some(std::array::from_fn(|i| listener[12 + i] - side * car[i]))
}

fn correction(base: usize, listener: &[f32; 16]) -> Option<[f32; 3]> {
    let director = pointer(base + CAM_GAMEPLAY_DIRECTOR)?;
    if director != pointer(base + CAM_DOMINANT_DIRECTOR)?
        || byte(director + 0xbec)? != 1
        || !in_play(base)
    {
        return None;
    }
    let vehicle = car(base)?;
    let data = bytes::<64>(vehicle + 0x40)?;
    let pose =
        std::array::from_fn(|i| f32::from_le_bytes(data[4 * i..4 * i + 4].try_into().unwrap()));
    if car(base)? != vehicle {
        return None;
    }
    centered(listener, &pose)
}

type Listener = unsafe extern "system" fn(u32, *const [f32; 4], u32, u32, *mut [f32; 16]);

unsafe extern "system" fn hook(
    which: u32,
    offset: *const [f32; 4],
    opt: u32,
    extra: u32,
    out: *mut [f32; 16],
) {
    let base = IMAGE.load(Ordering::Acquire);
    // SAFETY: verified call site passes a stack vector and a separate,
    // writable 4x4 pose. The original routine initializes it for selector 0.
    unsafe {
        let target = std::mem::transmute::<usize, Listener>(base + ORIGINAL);
        let wanted = which == 0 && !offset.is_null() && (*offset) == [-1.0; 4];
        target(which, offset, opt, extra, out);
        if wanted
            && !out.is_null()
            && let Some(position) = correction(base, &*out)
        {
            (&mut *out)[12..15].copy_from_slice(&position);
        }
    }
}

/// # Safety
/// Complete retail BLAKE3 and mapped extent verified. Install before any
/// title thread runs. The image is retained for the life of the process.
pub unsafe fn install(base: usize) -> Result<(), cinder_loader::DetourError> {
    for &(at, expected) in SITES {
        // SAFETY: all sites are within the verified idle mapping.
        if unsafe { std::slice::from_raw_parts((base + at) as *const u8, expected.len()) }
            != expected
        {
            tracing::warn!(
                at,
                "car listener: unexpected instructions, leaving the original call"
            );
            return Ok(());
        }
    }
    IMAGE.store(base, Ordering::Release);
    // SAFETY: same ABI as the verified direct call.
    unsafe {
        cinder_loader::call_site(
            base + CALL,
            &[0xe8, 0x94, 9, 0, 0],
            hook as *const () as usize,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs CINDER_RETAIL_IMAGE"]
    fn car_listener_matches_retail_image() {
        let file = std::fs::read(std::env::var_os("CINDER_RETAIL_IMAGE").unwrap()).unwrap();
        assert_eq!(
            blake3::hash(&file).to_hex().as_str(),
            "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93"
        );
        let image = cinder_pe::ImageInfo::parse(&file).unwrap();
        assert_eq!(image.size_of_image, 0xb06_d000);
        for &(at, code) in SITES {
            let off = image.rva_to_file_offset(at as u32).unwrap() as usize;
            assert_eq!(&file[off..off + code.len()], code);
        }
        assert_eq!(CALL + 5 + 0x994, ORIGINAL);
    }

    #[test]
    fn lateral_only_with_signed_cells_and_rotated_car() {
        let mut car = [0.0; 16];
        car[1] = 1.0;
        car[4] = -1.0;
        car[10] = 1.0;
        car[15] = f32::from_bits(0x0001_ffff);
        let mut listener = car;
        listener[12..15].copy_from_slice(&[-31.0, 32.5, 1.25]);
        assert_eq!(centered(&listener, &car), Some([-31.0, 32.0, 1.25]));
        for y in [32.0, 32.01, 34.0, f32::NAN, f32::INFINITY] {
            listener[13] = y;
            assert_eq!(centered(&listener, &car), None);
        }
        listener[13] = 32.5;
        listener[12] = -20.0;
        assert_eq!(centered(&listener, &car), None);
        listener[12] = -31.0;
        car[1] = 0.5;
        assert_eq!(centered(&listener, &car), None);
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted from https://github.com/JaxeMaster/Jaxe/pull/648
// linux/crates/jaxe-game/src/vehicle_lod_distances.rs (GPLv3).
//! Retail 1.0.2.1 keeps appending vehicle points while the LOD consumer
//! can be paused. Bound the writer so both distance passes fit the consumer's
//! 256-float stack array. Reserve one point for the vehicle itself and room
//! for the primary camera plus all six secondaries even if cameras change.

use std::mem::MaybeUninit;

const IMAGE_SIZE: usize = 0xB06_D000;
const MAX_EXTRA: usize = 256 / (1 + 6) - 1;
const KEEP: usize = MAX_EXTRA - 1;

const APPEND_CONTEXT_RVA: usize = 0x314_BC8F;
const APPEND_CONTEXT_BYTES: [u8; 23] = [
    0x48, 0x8B, 0x54, 0x24, 0x40, 0x8B, 0x85, 0xCC, 0x04, 0x00, 0x00, 0x3B, 0x85, 0xC8, 0x04, 0x00,
    0x00, 0x0F, 0x85, 0xB1, 0x02, 0x00, 0x00,
];
const APPEND_GUARD_RVA: usize = 0x314_BC94;
const APPEND_GUARD_BYTES: [u8; 12] = [
    0x8B, 0x85, 0xCC, 0x04, 0x00, 0x00, 0x3B, 0x85, 0xC8, 0x04, 0x00, 0x00,
];
const APPEND_STORE_RVA: usize = 0x314_BF57;
const APPEND_STORE_BYTES: [u8; 45] = [
    0x48, 0x8B, 0xBD, 0xD0, 0x04, 0x00, 0x00, 0x8D, 0x48, 0x01, 0x89, 0xC0, 0x89, 0x8D, 0xCC, 0x04,
    0x00, 0x00, 0x48, 0x8B, 0x8C, 0x24, 0xC8, 0x00, 0x00, 0x00, 0x48, 0xC1, 0xE0, 0x05, 0xC5, 0xF8,
    0x29, 0x3C, 0x07, 0xC5, 0xFA, 0x11, 0x74, 0x07, 0x10, 0x88, 0x4C, 0x07, 0x14,
];
const STACK_ARRAY_INIT_RVA: usize = 0x3D4_3CE7;
const STACK_ARRAY_INIT_BYTES: [u8; 12] = [
    0x48, 0xC7, 0x84, 0x24, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
];
const EXTRA_COUNT_LOAD_RVA: usize = 0x3D4_3E00;
const EXTRA_COUNT_LOAD_BYTES: [u8; 7] = [0x44, 0x8B, 0xA6, 0xCC, 0x04, 0x00, 0x00];
const EXTRA_PTR_LOAD_RVA: usize = 0x3D4_3E15;
const EXTRA_PTR_LOAD_BYTES: [u8; 7] = [0x4C, 0x8B, 0xAE, 0xD0, 0x04, 0x00, 0x00];
const CAM_COUNT_CMP_RVA: usize = 0x3D4_4284;
const CAM_COUNT_CMP_BYTES: [u8; 7] = [0x83, 0x3D, 0x19, 0x2D, 0xE1, 0x06, 0x00];
const EXTRA_RESET_RVA: usize = 0x3D4_4BD4;
const EXTRA_RESET_BYTES: [u8; 10] = [0xC7, 0x86, 0xCC, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
const APPEND_PUSH1_RVA: usize = 0x51E_CE45;
const APPEND_PUSH1_BYTES: [u8; 18] = [
    0x41, 0x8B, 0x4E, 0x04, 0x8D, 0x41, 0x01, 0x41, 0x89, 0x46, 0x04, 0xC4, 0xC1, 0x7A, 0x11, 0x44,
    0x8E, 0x08,
];
const APPEND_PUSH2_RVA: usize = 0x51E_CF70;
const APPEND_PUSH2_BYTES: [u8; 16] = [
    0x41, 0x89, 0xC1, 0xFF, 0xC0, 0x41, 0x89, 0x46, 0x04, 0xC4, 0x81, 0x7A, 0x11, 0x6C, 0x8E, 0x08,
];

const ANCHORS: [(usize, &[u8]); 10] = [
    (APPEND_CONTEXT_RVA, &APPEND_CONTEXT_BYTES),
    (APPEND_STORE_RVA, &APPEND_STORE_BYTES),
    (STACK_ARRAY_INIT_RVA, &STACK_ARRAY_INIT_BYTES),
    (EXTRA_COUNT_LOAD_RVA, &EXTRA_COUNT_LOAD_BYTES),
    (EXTRA_PTR_LOAD_RVA, &EXTRA_PTR_LOAD_BYTES),
    (CAM_COUNT_CMP_RVA, &CAM_COUNT_CMP_BYTES),
    (EXTRA_RESET_RVA, &EXTRA_RESET_BYTES),
    (APPEND_PUSH1_RVA, &APPEND_PUSH1_BYTES),
    (APPEND_PUSH2_RVA, &APPEND_PUSH2_BYTES),
    // Retail initializer sets the fixed table capacity at +0xAB56FA0 to six.
    (
        0x5EB_ACBE,
        &[0xC7, 0x05, 0xD8, 0xC2, 0xC9, 0x04, 0x06, 0, 0, 0],
    ),
];

// Only the position, scale and flag are initialized by the retail store.
// Do not read the trailing eleven bytes as initialized Rust values.
#[derive(Clone, Copy)]
#[repr(C)]
struct Point {
    key: [u8; 21],
    padding: [MaybeUninit<u8>; 11],
}

#[repr(C)]
struct ExtraPoints {
    capacity: u32,
    count: u32,
    data: *mut Point,
}

fn compact(points: &mut [Point]) -> usize {
    if points.len() <= KEEP {
        return points.len();
    }
    // Build the retained suffix backwards. Each write is at or after the
    // current index, so no unread point is overwritten.
    let mut first = points.len();
    for i in (0..points.len()).rev() {
        if !points[first..].iter().any(|p| p.key == points[i].key) {
            first -= 1;
            points[first] = points[i];
            if points.len() - first == KEEP {
                break;
            }
        }
    }
    points.copy_within(first.., 0);
    points.len() - first
}

// RCX points directly to the vector header. Return the new count in EAX
// to avoid reloading it in the Windows loader's 48-byte stub slot.
unsafe extern "win64" fn compact_for_append(header: *mut ExtraPoints) -> u32 {
    // SAFETY: the retail writer holds the live component in RBP and owns this vector.
    let list = unsafe { &mut *header };
    if list.count <= list.capacity && !list.data.is_null() {
        // SAFETY: the initialized prefix contains count entries of 32 bytes each.
        // Padding may remain uninitialized. The writer has exclusive access here.
        let points = unsafe { std::slice::from_raw_parts_mut(list.data, list.count as usize) };
        list.count = compact(points) as u32;
    }
    list.count
}

fn append_guard() -> Vec<u8> {
    let mut stub = Vec::with_capacity(48);
    stub.extend_from_slice(&APPEND_GUARD_BYTES[..6]); // mov eax,[rbp+4cc]
    stub.extend_from_slice(&[0x83, 0xF8, MAX_EXTRA as u8, 0x72, 0]); // cmp eax,35; jb compare
    let after_branch = stub.len();
    // The writer has RSP aligned to 16 before CALL. Save live RDX, realign
    // and reserve Win64 shadow space. XMM6/7 are callee-saved on Windows.
    stub.extend_from_slice(&[0x52, 0x48, 0x83, 0xEC, 0x20]); // push rdx; sub rsp,32
    stub.extend_from_slice(&[0x48, 0x8D, 0x8D, 0xC8, 0x04, 0, 0]); // lea rcx,[rbp+4c8]
    stub.extend_from_slice(&[0x48, 0xB8]); // mov rax,imm64
    stub.extend_from_slice(&(compact_for_append as *const () as usize).to_le_bytes());
    stub.extend_from_slice(&[0xFF, 0xD0, 0x48, 0x83, 0xC4, 0x20, 0x5A]); // call rax; add rsp,32; pop rdx
    stub[after_branch - 1] = (stub.len() - after_branch) as u8;
    stub.extend_from_slice(&APPEND_GUARD_BYTES[6..]); // cmp eax,[rbp+4c8] for retail JNE
    stub.push(0xC3);
    stub
}

/// # Safety
/// The caller has verified the retail hash and mapped the image. Install
/// before any title thread runs, with the writer and consumer still intact.
pub(super) unsafe fn install(base: usize, size: usize) {
    if base == 0 || size != IMAGE_SIZE || base.checked_add(size).is_none() {
        tracing::warn!("vehicle LOD distances: unexpected retail image layout");
        return;
    }
    for (rva, expected) in ANCHORS {
        // SAFETY: bounded code range within the caller's mapped image.
        if rva + expected.len() > size
            || unsafe { std::slice::from_raw_parts((base + rva) as *const u8, expected.len()) }
                != expected
        {
            tracing::warn!(
                rva,
                "vehicle LOD distances: retail signature mismatch, skipping guard"
            );
            return;
        }
    }
    // SAFETY: two complete instructions with no interior branch targets.
    // Both paths reproduce EAX and the flags consumed by the following JNE.
    match unsafe {
        cinder_loader::call_stub(
            base + APPEND_GUARD_RVA,
            &APPEND_GUARD_BYTES,
            &append_guard(),
        )
    } {
        Ok(()) => tracing::info!(
            limit = MAX_EXTRA,
            "vehicle LOD distances: append guard installed"
        ),
        Err(error) => tracing::warn!(%error, "vehicle LOD distances: append guard error"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs CINDER_RETAIL_IMAGE"]
    fn every_site_checks_out_on_the_title() {
        let (file, info) = super::super::retail_image();
        assert_eq!(info.size_of_image as usize, IMAGE_SIZE);
        for (rva, expected) in ANCHORS {
            let at = info.rva_to_file_offset(rva as u32).unwrap() as usize;
            assert_eq!(&file[at..at + expected.len()], expected, "{rva:#x}");
        }
    }

    fn point(id: u8) -> Point {
        Point {
            key: [id; 21],
            padding: [MaybeUninit::uninit(); 11],
        }
    }

    #[test]
    fn stub_fits_windows_slot_and_preserves_retail_branch() {
        let stub = append_guard();
        assert!(stub.len() <= 48);
        assert_eq!(&stub[..6], &APPEND_GUARD_BYTES[..6]);
        assert_eq!(&stub[6..10], &[0x83, 0xF8, 35, 0x72]);
        let compare = 11 + stub[10] as usize;
        assert_eq!(&stub[compare..stub.len() - 1], &APPEND_GUARD_BYTES[6..]);
        assert_eq!(stub.last(), Some(&0xC3));
        assert_eq!(APPEND_CONTEXT_RVA + 5, APPEND_GUARD_RVA);
        assert_eq!(&APPEND_CONTEXT_BYTES[5..17], &APPEND_GUARD_BYTES);
        let disp = i32::from_le_bytes(APPEND_CONTEXT_BYTES[19..].try_into().unwrap());
        assert_eq!(
            (APPEND_CONTEXT_RVA + 23).wrapping_add_signed(disp as isize),
            APPEND_STORE_RVA
        );
        assert_eq!(size_of::<Point>(), 32);
        assert_eq!(std::mem::offset_of!(ExtraPoints, count), 4);
        assert_eq!(std::mem::offset_of!(ExtraPoints, data), 8);
    }

    #[test]
    fn keeps_latest_distinct_payloads_in_order_ignoring_padding() {
        let mut points = [point(1); MAX_EXTRA];
        points[30] = point(2);
        points[31] = point(1);
        points[31].padding[0].write(42);
        points[32] = point(3);
        points[33] = point(2);
        points[34].key[20] = 9;
        assert_eq!(compact(&mut points), 4);
        assert_eq!(points[0].key, point(1).key);
        assert_eq!(points[1].key, point(3).key);
        assert_eq!(points[2].key, point(2).key);
        assert_eq!(points[3].key[20], 9);
    }

    #[test]
    fn bounds_repeated_appends_and_reserves_the_vehicle_point() {
        let mut points = [point(0); MAX_EXTRA];
        let mut list = ExtraPoints {
            capacity: MAX_EXTRA as u32,
            count: 0,
            data: points.as_mut_ptr(),
        };
        for i in 0..1024 {
            // SAFETY: list owns this initialized array for the duration of the call.
            let n = unsafe { compact_for_append(&mut list) } as usize;
            assert_eq!(n, i.min(34));
            assert_eq!(n, list.count as usize);
            points[n] = point(i as u8);
            list.count += 1;
            assert!((list.count + 1) * 7 <= 256);
        }
        for (i, entry) in points.iter().enumerate() {
            assert_eq!(entry.key, point((1024 - MAX_EXTRA + i) as u8).key);
        }
    }
}

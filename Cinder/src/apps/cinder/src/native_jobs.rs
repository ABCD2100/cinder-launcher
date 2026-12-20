// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted from PengVIn contributors, bd66bedcb0c35edd55cee7e90a3a0a9e207dce47
// (identical in unstable 1fce0e4197be672b726489cf843772180e146ce9),
// apps/pengvin/src/title/native_jobs.rs and crates/pengvin-game/src/hooks/table.rs.
//! Native Rust AVX2/FMA/POPCNT replacements for four hot CPU engine functions
//! in retail build 1.0.2.1 (`CINDER_NATIVE_JOBS`, on by default):
//!
//! 1. `index_lookup` (`+0x47DC0`) — open-addressing hash / fast direct lookup.
//! 2. `sphere_select` (`+0x54C03E0`) — 8-wide AVX2+FMA+POPCNT sphere culling
//!    and branchless permutation compaction.
//! 3. `recycle_buckets` (`+0x55AE100`) — AVX2 16-slot sparse bucket scanning
//!    and intrusive free-list recycling.
//! 4. `release_dependencies` (`+0x4E53AD0`) — 256-bit AVX2 bit-sliced 7-bit
//!    task-graph dependency decrement across stride `0x220`.
//!
//! Each replacement verifies the exact build BLAKE3 digest, runtime CPUID
//! feature support, and entry prologue bytes via `cinder_loader::replace`
//! before writing a jump; any mismatch leaves the title's original function
//! untouched.

#[cfg(target_arch = "x86_64")]
use std::arch::x86_64::*;

const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

struct JobSite {
    name: &'static str,
    rva: usize,
    entry: &'static [u8],
}

const INDEX_LOOKUP: JobSite = JobSite {
    name: "index_lookup",
    rva: 0x4_7DC0,
    entry: &[0x56, 0x83, 0x79, 0x1C, 0x00],
};

const RELEASE_DEPENDENCIES: JobSite = JobSite {
    name: "release_dependencies",
    rva: 0x4E5_3AD0,
    entry: &[
        0x48, 0x0F, 0xBF, 0xC2, 0x48, 0xC7, 0xC2, 0xE0, 0xFD, 0xFF, 0xFF,
    ],
};

const RECYCLE_BUCKETS: JobSite = JobSite {
    name: "recycle_buckets",
    rva: 0x55A_E100,
    entry: &[0x56, 0x48, 0x8B, 0x81, 0x10, 0x00, 0x0F, 0x00],
};

const SPHERE_SELECT: JobSite = JobSite {
    name: "sphere_select",
    rva: 0x54C_03E0,
    entry: &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x48],
};

fn enabled_from(asked: Option<bool>) -> bool {
    asked != Some(false)
}

fn enabled() -> bool {
    enabled_from(cinder_core::switch::asked("CINDER_NATIVE_JOBS"))
}

/// Installs native CPU replacements in the mapped retail image at `base`.
/// Call before any title thread starts.
pub fn install(blake3_hex: &str, base: usize) {
    if !enabled() {
        tracing::info!("native jobs: disabled (CINDER_NATIVE_JOBS=0)");
        return;
    }
    if !blake3_hex.eq_ignore_ascii_case(RETAIL_BUILD) {
        tracing::debug!("native jobs: unsupported build, keeping title originals");
        return;
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let _ = base;
        return;
    }
    #[cfg(target_arch = "x86_64")]
    {
        let mut installed = Vec::with_capacity(4);
        let mut place = |site: &JobSite, replacement: usize| {
            // SAFETY: verified retail build mapped at `base`, no title thread is
            // running yet, and `cinder_loader::replace` compares `site.entry`
            // before writing the jump.
            match unsafe { cinder_loader::replace(base + site.rva, site.entry, replacement) } {
                Ok(()) => installed.push(site.name),
                Err(error) => {
                    tracing::warn!(
                        %error,
                        name = site.name,
                        rva = format_args!("{:#x}", site.rva),
                        "native jobs: keeping title's original function"
                    );
                }
            }
        };

        place(&INDEX_LOOKUP, lookup as *const () as usize);

        let has_avx2 = std::arch::is_x86_feature_detected!("avx2");
        let has_fma = std::arch::is_x86_feature_detected!("fma");
        let has_popcnt = std::arch::is_x86_feature_detected!("popcnt");

        if has_avx2 && has_fma && has_popcnt {
            place(&SPHERE_SELECT, select as *const () as usize);
        } else {
            tracing::info!(
                avx2 = has_avx2,
                fma = has_fma,
                popcnt = has_popcnt,
                "native jobs: skipping sphere_select (requires AVX2+FMA+POPCNT)"
            );
        }

        if has_avx2 {
            place(&RECYCLE_BUCKETS, recycle as *const () as usize);
            place(
                &RELEASE_DEPENDENCIES,
                release_dependencies as *const () as usize,
            );
        } else {
            tracing::info!("native jobs: skipping AVX2 kernels (CPU lacks AVX2)");
        }

        if !installed.is_empty() {
            tracing::info!(
                count = installed.len(),
                jobs = installed.join(", "),
                "native jobs: installed native CPU replacements (CINDER_NATIVE_JOBS)"
            );
        }
    }
}

#[derive(Clone, Copy)]
#[repr(C)]
struct Spheres {
    count: i32,
    x: *const f32,
    y: *const f32,
    z: *const f32,
    radius_squared: *const f32,
}

#[repr(align(64))]
struct Lookup([[u8; 8]; 256]);

static PACK: Lookup = {
    let mut rows = [[0; 8]; 256];
    let mut mask = 0usize;
    while mask < 256 {
        let mut bits = mask;
        let mut row = [mask.trailing_ones() as u8; 8];
        let mut i = 0;
        while bits != 0 {
            row[i] = bits.trailing_zeros() as u8;
            bits &= bits - 1;
            i += 1;
        }
        rows[mask] = row;
        mask += 1;
    }
    Lookup(rows)
};

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma,popcnt")]
unsafe extern "win64" fn select(
    indices: *mut u32,
    distances: *mut f32,
    written: u32,
    spheres: *const Spheres,
    first: u32,
    end: u32,
    center: *const f32,
) -> u32 {
    match end.checked_sub(first) {
        None | Some(0) => written,
        Some(1) => unsafe {
            compact::<1>(indices, distances, written, spheres, first, end, center)
        },
        Some(2) => unsafe {
            select_batches::<2>(indices, distances, written, spheres, first, end, center)
        },
        _ => unsafe {
            select_batches::<0>(indices, distances, written, spheres, first, end, center)
        },
    }
}

#[cfg(target_arch = "x86_64")]
#[inline(never)]
#[target_feature(enable = "avx2,fma,popcnt")]
unsafe extern "win64" fn select_batches<const N: u32>(
    indices: *mut u32,
    distances: *mut f32,
    written: u32,
    spheres: *const Spheres,
    first: u32,
    end: u32,
    center: *const f32,
) -> u32 {
    unsafe { compact::<N>(indices, distances, written, spheres, first, end, center) }
}

#[cfg(target_arch = "x86_64")]
#[inline(always)]
unsafe fn compact<const N: u32>(
    indices: *mut u32,
    distances: *mut f32,
    mut written: u32,
    spheres: *const Spheres,
    first: u32,
    end: u32,
    center: *const f32,
) -> u32 {
    unsafe {
        let spheres = *spheres;
        let count = _mm256_set1_epi32(spheres.count);
        let x = _mm256_set1_ps(*center);
        let y = _mm256_set1_ps(*center.add(1));
        let z = _mm256_set1_ps(*center.add(2));
        let lanes = _mm256_setr_epi32(0, 1, 2, 3, 4, 5, 6, 7);
        let mut ids = _mm256_or_si256(_mm256_set1_epi32((first << 3) as i32), lanes);
        let blocks = if N == 0 { end - first } else { N };
        for i in 0..blocks {
            let block = first + i;
            let start = block as usize * 8;
            let dx = _mm256_sub_ps(_mm256_loadu_ps(spheres.x.add(start)), x);
            let dy = _mm256_sub_ps(_mm256_loadu_ps(spheres.y.add(start)), y);
            let dz = _mm256_sub_ps(_mm256_loadu_ps(spheres.z.add(start)), z);
            let xy = _mm256_fmadd_ps(dy, dy, _mm256_mul_ps(dx, dx));
            let d2 = _mm256_fmadd_ps(dz, dz, xy);
            let radius = _mm256_loadu_ps(spheres.radius_squared.add(start));
            let inside = _mm256_cmp_ps::<_CMP_LE_OS>(d2, radius);
            let valid = _mm256_and_ps(
                inside,
                _mm256_castsi256_ps(_mm256_cmpgt_epi32(count, ids)),
            );
            let mask = _mm256_movemask_ps(valid) as u8;
            if mask != 0 {
                let order = _mm256_cvtepu8_epi32(_mm_loadl_epi64(
                    PACK.0[usize::from(mask)].as_ptr().cast(),
                ));
                let positions = _mm256_and_si256(ids, _mm256_castps_si256(valid));
                let values = _mm256_and_ps(d2, valid);
                _mm256_storeu_si256(
                    indices.add(written as usize).cast(),
                    _mm256_permutevar8x32_epi32(positions, order),
                );
                _mm256_storeu_ps(
                    distances.add(written as usize),
                    _mm256_permutevar8x32_ps(values, order),
                );
                written = written.wrapping_add(mask.count_ones());
            }
            ids = _mm256_add_epi32(ids, _mm256_set1_epi32(8));
        }
    }
    written
}

#[repr(C)]
struct Buckets {
    slots: *mut *mut Node,
    capacity: u32,
    _reserved: u32,
    count: u32,
    _storage: [u8; 20],
    free: *mut Node,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Node {
    free_next: *mut Node,
    _payload: [u8; 24],
    next: *mut Node,
}

const _: () = {
    assert!(std::mem::offset_of!(Buckets, count) == 0x10);
    assert!(std::mem::offset_of!(Buckets, free) == 0x28);
    assert!(std::mem::offset_of!(Node, next) == 0x20);
};

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe extern "win64" fn recycle(owner: *mut u8) -> *mut Buckets {
    unsafe {
        let table = owner.add(0xf0010).cast::<*mut Buckets>().read();
        let capacity = (*table).capacity as usize;
        let mut left = (*table).count;
        if left != 0 && capacity != 0 {
            let slots = (*table).slots;
            let mut head = (*table).free;
            let mut i = 0;
            while left != 0 && capacity - i >= 16 {
                let mut used = 0u32;
                for j in (0..16).step_by(4) {
                    let row = _mm256_loadu_si256(slots.add(i + j).cast());
                    let empty = _mm256_cmpeq_epi64(row, _mm256_setzero_si256());
                    used |= (!(_mm256_movemask_pd(_mm256_castsi256_pd(empty)) as u32) & 15) << j;
                }
                while used != 0 && left != 0 {
                    let at = i + used.trailing_zeros() as usize;
                    used &= used - 1;
                    release_chain(slots.add(at), &mut head, &mut left);
                }
                i += 16;
            }
            while left != 0 && i < capacity {
                if !slots.add(i).read().is_null() {
                    release_chain(slots.add(i), &mut head, &mut left);
                }
                i += 1;
            }
            (*table).free = head;
        }
        (*table).count = 0;
        owner.add(0xf001c).cast::<u32>().write(0x3000);
        table
    }
}

#[cfg(target_arch = "x86_64")]
#[inline(always)]
unsafe fn release_chain(slot: *mut *mut Node, head: &mut *mut Node, left: &mut u32) {
    unsafe {
        let mut node = slot.read();
        while !node.is_null() {
            let next = (*node).next;
            (*node).free_next = *head;
            *head = node;
            *left = left.wrapping_sub(1);
            node = next;
        }
        slot.write(std::ptr::null_mut());
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Pair {
    key: u32,
    value: u32,
}

#[repr(C)]
struct Indices {
    _header: [u8; 24],
    capacity: u32,
    entries: u32,
    slots: *const Pair,
    single: *const u8,
    _rest: [u8; 60],
    count: u16,
}

const _: () = {
    assert!(std::mem::offset_of!(Indices, capacity) == 0x18);
    assert!(std::mem::offset_of!(Indices, entries) == 0x1c);
    assert!(std::mem::offset_of!(Indices, slots) == 0x20);
    assert!(std::mem::offset_of!(Indices, single) == 0x28);
    assert!(std::mem::offset_of!(Indices, count) == 0x6c);
};

#[cfg(target_arch = "x86_64")]
unsafe extern "win64" fn lookup(map: *const Indices, key: u32, result: *mut u32) -> bool {
    unsafe {
        if (*map).entries == 0 {
            let count = (*map).count as u32;
            if key < count {
                result.write_unaligned(key);
                return true;
            }
            if count == 1 && (*map).single.add(0x1c).cast::<u32>().read() == key {
                result.write_unaligned(0);
                return true;
            }
            return false;
        }
        let capacity = (*map).capacity;
        if key == u32::MAX || capacity == 0 {
            return false;
        }
        let mask = capacity - 1;
        let mut index = key & mask;
        let slots = (*map).slots;
        loop {
            let pair = slots.add(index as usize);
            let found = (*pair).key;
            if found == key {
                result.write_unaligned((*pair).value);
                return true;
            }
            if found == u32::MAX {
                return false;
            }
            index = (index + 1) & mask;
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe extern "win64" fn release_dependencies(graph: *mut u8, job: i16) {
    const STRIDE: usize = 0x220;
    unsafe {
        let rows = graph.add(0x1aa0).cast::<*const u8>().read();
        let row = rows.add(job as u32 as usize * STRIDE);
        let counts = graph.add(0x310);
        let update = |offset: usize, half: bool| {
            let load = |p: *const u8| {
                if half {
                    _mm256_zextsi128_si256(_mm_loadu_si128(p.cast()))
                } else {
                    _mm256_loadu_si256(p.cast())
                }
            };
            let store = |p: *mut u8, value| {
                if half {
                    _mm_storeu_si128(p.cast(), _mm256_castsi256_si128(value));
                } else {
                    _mm256_storeu_si256(p.cast(), value);
                }
            };
            let mut borrow = load(row.add(offset));
            let mut pending = _mm256_setzero_si256();
            for bit in 0..7 {
                let plane = counts.add(bit * STRIDE + offset);
                let old = load(plane);
                let next = _mm256_xor_si256(old, borrow);
                borrow = _mm256_andnot_si256(old, borrow);
                pending = _mm256_or_si256(pending, next);
                store(plane, next);
            }
            store(counts.add(7 * STRIDE + offset), pending);
        };
        let head = counts.addr() & 16;
        if head != 0 {
            update(0, true);
        }
        for offset in (head..STRIDE - head).step_by(32) {
            update(offset, false);
        }
        if head != 0 {
            update(STRIDE - 16, true);
        }
        graph.add(0x1850).write(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_defaults_on_and_respects_off() {
        assert!(enabled_from(None));
        assert!(enabled_from(Some(true)));
        assert!(!enabled_from(Some(false)));
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn sphere_select_matches_scalar_reference() {
        if !(std::arch::is_x86_feature_detected!("avx2")
            && std::arch::is_x86_feature_detected!("fma")
            && std::arch::is_x86_feature_detected!("popcnt"))
        {
            return;
        }
        let count = 53usize;
        let padded = count.next_multiple_of(8);
        let mut xs = vec![0.0f32; padded];
        let mut ys = vec![0.0f32; padded];
        let mut zs = vec![0.0f32; padded];
        let mut r2 = vec![0.0f32; padded];
        for i in 0..padded {
            let f = i as f32;
            xs[i] = (f * 1.37).sin() * 20.0;
            ys[i] = (f * 2.11).cos() * 20.0;
            zs[i] = ((i % 7) as f32 - 3.0) * 4.0;
            r2[i] = if i % 5 == 0 { 150.0 } else { 400.0 };
        }
        // Exercise exact equality and NaN rejection.
        let center = [1.5f32, -2.25, 0.75];
        xs[0] = center[0] + 3.0;
        ys[0] = center[1] + 4.0;
        zs[0] = center[2];
        r2[0] = 25.0;
        r2[1] = f32::NAN;

        let spheres = Spheres {
            count: count as i32,
            x: xs.as_ptr(),
            y: ys.as_ptr(),
            z: zs.as_ptr(),
            radius_squared: r2.as_ptr(),
        };

        for (first, end, initial) in [(0, 0, 3), (0, 1, 0), (1, 3, 2), (0, 7, 1), (4, 2, 5)] {
            let mut ref_idx = vec![u32::MAX; padded + 16];
            let mut ref_dist = vec![-1.0f32; padded + 16];
            let mut ref_written = initial;
            if end > first {
                for block in first..end {
                    for lane in 0..8 {
                        let id = block * 8 + lane;
                        if (id as i32) >= spheres.count {
                            continue;
                        }
                        let dx = xs[id as usize] - center[0];
                        let dy = ys[id as usize] - center[1];
                        let dz = zs[id as usize] - center[2];
                        let d2 = dz.mul_add(dz, dy.mul_add(dy, dx * dx));
                        if d2 <= r2[id as usize] {
                            ref_idx[ref_written as usize] = id;
                            ref_dist[ref_written as usize] = d2;
                            ref_written += 1;
                        }
                    }
                }
            }

            let mut simd_idx = vec![u32::MAX; padded + 16];
            let mut simd_dist = vec![-1.0f32; padded + 16];
            // SAFETY: CPU features verified above; buffers hold `padded + 16` elements
            // (covering the 8-lane unaligned store past the last written slot).
            let simd_written = unsafe {
                select(
                    simd_idx.as_mut_ptr(),
                    simd_dist.as_mut_ptr(),
                    initial,
                    &spheres,
                    first,
                    end,
                    center.as_ptr(),
                )
            };

            assert_eq!(simd_written, ref_written, "range {first}..{end}");
            assert_eq!(
                &simd_idx[initial as usize..simd_written as usize],
                &ref_idx[initial as usize..ref_written as usize],
                "indices for range {first}..{end}"
            );
            for k in initial as usize..simd_written as usize {
                assert_eq!(
                    simd_dist[k].to_bits(),
                    ref_dist[k].to_bits(),
                    "distance bit mismatch at {k} for range {first}..{end}"
                );
            }
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn recycle_buckets_matches_scalar_reference() {
        if !std::arch::is_x86_feature_detected!("avx2") {
            return;
        }
        let mut nodes = vec![
            Node {
                free_next: std::ptr::null_mut(),
                _payload: [0; 24],
                next: std::ptr::null_mut(),
            };
            10
        ];
        // Build chains across slots 0, 5, 16, 33, 36 (capacity 37 exercises AVX2 + tail).
        nodes[0].next = &raw mut nodes[1];
        nodes[1].next = &raw mut nodes[2];
        nodes[4].next = &raw mut nodes[5];
        nodes[7].next = &raw mut nodes[8];
        let mut pre_free = Node {
            free_next: std::ptr::null_mut(),
            _payload: [0xAB; 24],
            next: std::ptr::null_mut(),
        };

        let mut slots = vec![std::ptr::null_mut::<Node>(); 37];
        slots[0] = &raw mut nodes[0];
        slots[5] = &raw mut nodes[3];
        slots[16] = &raw mut nodes[4];
        slots[33] = &raw mut nodes[6];
        slots[36] = &raw mut nodes[7];
        let expected_nodes = 9u32;

        let mut buckets = Buckets {
            slots: slots.as_mut_ptr(),
            capacity: slots.len() as u32,
            _reserved: 0,
            count: expected_nodes,
            _storage: [0; 20],
            free: &raw mut pre_free,
        };
        let mut owner = vec![0u8; 0xf0030];
        // SAFETY: `owner` has room for offsets `0xf0010` and `0xf001c`.
        let returned = unsafe {
            owner
                .as_mut_ptr()
                .add(0xf0010)
                .cast::<*mut Buckets>()
                .write(&raw mut buckets);
            recycle(owner.as_mut_ptr())
        };
        assert_eq!(returned, &raw mut buckets);
        assert_eq!(buckets.count, 0);
        // SAFETY: offset `0xf001c` is inside `owner`.
        assert_eq!(
            unsafe { owner.as_ptr().add(0xf001c).cast::<u32>().read() },
            0x3000
        );
        assert!(slots.iter().all(|p| p.is_null()));

        // Walk recycled free list and verify all 9 nodes precede `pre_free`.
        let mut seen = Vec::new();
        let mut cur = buckets.free;
        while !cur.is_null() && cur != &raw mut pre_free {
            seen.push(cur as usize);
            // SAFETY: every node in `nodes` lives for the test.
            cur = unsafe { (*cur).free_next };
        }
        assert_eq!(cur, &raw mut pre_free);
        seen.sort_unstable();
        let mut expected: Vec<usize> = (0..9).map(|i| (&raw mut nodes[i]) as usize).collect();
        expected.sort_unstable();
        assert_eq!(seen, expected);
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn release_dependencies_matches_scalar_reference_for_both_alignments() {
        if !std::arch::is_x86_feature_detected!("avx2") {
            return;
        }
        const STRIDE: usize = 0x220;
        let job: i16 = 3;
        let mut rows_buf = vec![0u8; (job as usize + 1) * STRIDE];
        for b in 0..STRIDE {
            rows_buf[job as usize * STRIDE + b] = ((b.wrapping_mul(37) ^ 0x5A) & 0xFF) as u8;
        }

        // Test both 32-byte aligned (`head == 0`) and 16-byte offset (`head == 16`)
        // addresses for `counts = graph + 0x310`.
        for extra_shift in [0usize, 16usize] {
            let mut backing = vec![0u8; 0x2000 + 64];
            let base_ptr = backing.as_mut_ptr();
            let align_fix = (32 - (base_ptr.addr() & 31)) & 31;
            let graph = unsafe { base_ptr.add(align_fix + extra_shift) };
            let counts_init: Vec<u8> = (0..8 * STRIDE)
                .map(|i| ((i.wrapping_mul(19) + 7) & 0xFF) as u8)
                .collect();

            // Scalar reference across all 544 * 8 = 4352 7-bit counters.
            let mut expected = counts_init.clone();
            let row = &rows_buf[job as usize * STRIDE..(job as usize + 1) * STRIDE];
            for byte_idx in 0..STRIDE {
                let mut borrow = row[byte_idx];
                let mut pending = 0u8;
                for bit in 0..7 {
                    let at = bit * STRIDE + byte_idx;
                    let old = expected[at];
                    let next = old ^ borrow;
                    borrow = (!old) & borrow;
                    pending |= next;
                    expected[at] = next;
                }
                expected[7 * STRIDE + byte_idx] = pending;
            }

            // SAFETY: `graph` has at least `0x1b00` bytes available.
            unsafe {
                std::ptr::copy_nonoverlapping(
                    counts_init.as_ptr(),
                    graph.add(0x310),
                    counts_init.len(),
                );
                graph
                    .add(0x1aa0)
                    .cast::<*const u8>()
                    .write(rows_buf.as_ptr());
                graph.add(0x1850).write(0);
                release_dependencies(graph, job);
                let actual = std::slice::from_raw_parts(graph.add(0x310), counts_init.len());
                assert_eq!(actual, expected.as_slice(), "shift={extra_shift}");
                assert_eq!(graph.add(0x1850).read(), 1);
            }
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn index_lookup_handles_direct_single_and_hash_modes() {
        let mut single_obj = [0u8; 0x24];
        single_obj[0x1c..0x20].copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes());

        // Direct / empty-table mode (`entries == 0`).
        let mut direct = Indices {
            _header: [0; 24],
            capacity: 0,
            entries: 0,
            slots: std::ptr::null(),
            single: single_obj.as_ptr(),
            _rest: [0; 60],
            count: 4,
        };
        let mut out = 99u32;
        assert!(unsafe { lookup(&direct, 2, &mut out) });
        assert_eq!(out, 2);
        assert!(!unsafe { lookup(&direct, 4, &mut out) });

        // Single-entry fallback (`count == 1`, key at `single + 0x1c`).
        direct.count = 1;
        out = 99;
        assert!(unsafe { lookup(&direct, 0xDEAD_BEEF, &mut out) });
        assert_eq!(out, 0);
        assert!(!unsafe { lookup(&direct, 0xCAFE_BABE, &mut out) });

        // Open-addressing hash table with collision and wraparound.
        let mut table = [Pair {
            key: u32::MAX,
            value: 0,
        }; 8];
        table[7] = Pair { key: 15, value: 101 };
        table[0] = Pair { key: 23, value: 202 };
        table[1] = Pair { key: 31, value: 303 };
        let hashed = Indices {
            _header: [0; 24],
            capacity: 8,
            entries: 3,
            slots: table.as_ptr(),
            single: std::ptr::null(),
            _rest: [0; 60],
            count: 3,
        };
        assert!(unsafe { lookup(&hashed, 31, &mut out) });
        assert_eq!(out, 303);
        assert!(unsafe { lookup(&hashed, 15, &mut out) });
        assert_eq!(out, 101);
        assert!(!unsafe { lookup(&hashed, 39, &mut out) });
        assert!(!unsafe { lookup(&hashed, u32::MAX, &mut out) });
    }
}

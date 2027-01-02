//! Optional, build-specific patches for the retail executable.
mod task_delete_sync;
mod world_clear_sync;
mod vehicle_lod_distances;
mod event_pool;
mod file_pieces;
mod entity_lookup;
mod leg_ik_bound;
mod water_clock;
mod wheelguard;
mod node_wait;
mod script_objects;
mod workers;
mod drawn_beside;
mod contacts;
pub(crate) mod job_cap;
mod sound;

#[cfg(test)]
fn check_retail_sites(sites: &[(usize, &[u8])]) {
    let (file, image) = retail_image();
    assert!(known_image(&blake3::hash(&file).to_hex(), image.size_of_image as usize));
    for &(rva, bytes) in sites {
        let off = image.rva_to_file_offset(rva as u32).unwrap() as usize;
        assert_eq!(&file[off..off + bytes.len()], bytes, "RVA {rva:#x}");
    }
}

const RETAIL: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

pub(super) fn known_image(hash: &str, size: usize) -> bool {
    size == 0xB06_D000 && hash == RETAIL
}

fn requested(hash: &str, value: Option<&str>) -> bool {
    value == Some("1") && hash == RETAIL
}

pub(super) fn install(hash: &str, base: usize, size: usize) -> anyhow::Result<()> {
    if known_image(hash, size) && base != 0 && base.checked_add(size).is_some()
        && cinder_core::switch::asked("CINDER_RETAIL_GUARDS") != Some(false)
    {
        // SAFETY: the exact idle image stays mapped until process exit.
        unsafe {
            if cinder_core::switch::asked("CINDER_WATER_CLOCK") != Some(false) {
                water_clock::install(base)?;
            }
            if cinder_core::switch::asked("CINDER_WHEEL_GUARD") != Some(false) {
                wheelguard::install(base)?;
            }
            cinder_loader::enable_retail_faults(base);
            node_wait::install(base)?;
            script_objects::install(base)?;
            workers::install(base)?;
            drawn_beside::install(base)?;
            contacts::install(base)?;
            sound::install(base)?;
            if std::env::var("CINDER_CAR_LISTENER").as_deref() == Ok("1") {
                cinder_hle::vehicle::listener::install(base)?;
            }
        }
    }
    if let Some(site) = fog_site(hash, base, size, std::env::var("CINDER_REDUCED_FOG_RESOLUTION").ok().as_deref()) {
        // SAFETY: run::run owns the mapped retail image before title threads
        // start. patch compares the entire sequence before making it writable.
        match unsafe { cinder_loader::patch(site, &FOG_ORIGINAL, &FOG_QUARTER) } {
            Ok(()) => tracing::info!("volumetrics: reduced the 3/8 ray march size to 1/4"),
            Err(cinder_loader::DetourError::OtherCode(_)) => {
                tracing::warn!("volumetrics: unexpected instructions, keeping the original size");
            }
            Err(e) => return Err(e.into()),
        }
    }
    if !requested(hash, std::env::var("CINDER_RETAIL_GUARDS").ok().as_deref()) { return Ok(()); }
    if let Some(site) = pool_marks_site(hash, base, size, std::env::var("CINDER_POOL_MARKS").ok().as_deref()) {
        // SAFETY: this is the idle retail mapping. The loader checks the
        // complete original sequence again before writing any byte.
        match unsafe { cinder_loader::patch(site, &POOL_MARKS_ORIGINAL, &POOL_MARKS_BY_INDEX) } {
            Ok(()) => tracing::info!("pool marks: marking by index during relocation"),
            Err(cinder_loader::DetourError::OtherCode(_)) => {
                tracing::warn!("pool marks: unexpected instructions, keeping the original call");
            }
            Err(e) => return Err(e.into()),
        }
    }
    if let Some(site) = job_wake_site(hash, base, size, std::env::var("CINDER_JOB_WAKE_REPAIR").ok().as_deref()) {
        // SAFETY: the known image is mapped, no title thread is running,
        // and patch checks every byte before changing this one sequence.
        match unsafe { cinder_loader::patch(site, &JOB_WAKE_ORIGINAL, &JOB_WAKE_REORDERED) } {
            Ok(()) => tracing::info!("jobs: marked the worker asleep before checking both queues"),
            Err(cinder_loader::DetourError::OtherCode(_)) => {
                tracing::warn!("jobs: unexpected worker instructions, keeping the original order");
            }
            Err(e) => return Err(e.into()),
        }
    }
    // SAFETY: run::run passes the mapped retail image before starting the
    // title. Each guard verifies its own sites. Propagate grouped write
    // failures to prevent launch with a partially installed group.
    unsafe {
        task_delete_sync::install(base, size)?;
        world_clear_sync::install(base, size)?;
        vehicle_lod_distances::install(base, size);
        event_pool::install(base, size)?;
        if cinder_core::switch::asked("CINDER_ENGINE_POOLS") != Some(false) {
            file_pieces::install(hash, base, size)?;
        }
        entity_lookup::install(base, size);
        leg_ik_bound::install(base, size);
    }
    Ok(())
}

// LarpCity #1641 (2094185ad3, GPL-3.0-or-later). Keep this opt-in
// inside the existing retail guard group so safe launches bypass it.
const JOB_WAKE_RVA: usize = 0x221_C381;
const JOB_WAKE_ORIGINAL: [u8; 51] = [
    0x48, 0x8B, 0x4F, 0x30, 0x48, 0x85, 0xC9, 0x74, 0x0E, 0xE8, 0x61, 0x16, 0xB8, 0x02, 0x48, 0x85, 0xC0, 0x0F,
    0x85, 0xD2, 0xFE, 0xFF, 0xFF, 0x31, 0xC0, 0x87, 0x46, 0x10, 0x48, 0x89, 0xF9, 0xE8, 0x4B, 0x16, 0xB8, 0x02,
    0x48, 0x85, 0xC0, 0x74, 0x0F, 0x48, 0x89, 0xC3, 0xC7, 0x46, 0x10, 0x01, 0x00, 0x00, 0x00,
];
const JOB_WAKE_REORDERED: [u8; JOB_WAKE_ORIGINAL.len()] = {
    let mut code = JOB_WAKE_ORIGINAL;
    // Move the five-byte sleep mark in front of the helped-pool lookup.
    // A producer arriving after either lookup can now wake the worker.
    let mut i = 0;
    while i < 28 {
        code[i] = JOB_WAKE_ORIGINAL[(i + 23) % 28];
        i += 1;
    }
    code[15] -= 5; // relative call moved five bytes forward, same target
    // A successful lookup now rejoins the own-pool wake path at +41.
    code[24] = 13;
    code[25] = 0;
    code[26] = 0;
    code[27] = 0;
    code
};

fn job_wake_site(hash: &str, base: usize, size: usize, enabled: Option<&str>) -> Option<usize> {
    if !known_image(hash, size) || enabled != Some("1") || base == 0 {
        return None;
    }
    base.checked_add(size)?;
    base.checked_add(JOB_WAKE_RVA)
}

#[test]
fn job_wake_requires_the_exact_mapping_and_explicit_opt_in() {
    let size = 0xB06_D000;
    for value in [None, Some("0"), Some("yes")] {
        assert_eq!(job_wake_site(RETAIL, 1, size, value), None);
    }
    for (hash, base, bytes) in [("", 1, size), (RETAIL, 0, size), (RETAIL, 1, size - 1), (RETAIL, usize::MAX, size)] {
        assert_eq!(job_wake_site(hash, base, bytes, Some("1")), None);
    }
}

#[test]
fn job_wake_preserves_both_call_targets_and_rejoins_the_awake_path() {
    let old = JOB_WAKE_ORIGINAL;
    let new = JOB_WAKE_REORDERED;
    let target = |end: usize| {
        let delta = i32::from_le_bytes(new[end - 4..end].try_into().unwrap());
        (JOB_WAKE_RVA + end).checked_add_signed(delta as isize).unwrap()
    };
    assert_eq!(&new[..5], &old[23..28]);
    assert_eq!(&new[5..15], &old[..10]);
    assert_eq!(&new[19..24], &old[14..19]);
    assert_eq!(target(19), 0x4D9_D9F0);
    assert_eq!(target(36), target(19));
    assert_eq!(14 + new[13] as usize, 28);
    assert_eq!(target(28), JOB_WAKE_RVA + 41);
    assert_eq!(&new[28..], &old[28..]);
    assert_eq!(&new[41..], &[0x48, 0x89, 0xC3, 0xC7, 0x46, 0x10, 1, 0, 0, 0]);
}

#[test]
#[ignore = "needs CINDER_RETAIL_IMAGE"]
fn job_wake_matches_the_retail_image() {
    let (file, info) = retail_image();
    let hash = blake3::hash(&file).to_hex();
    assert_eq!(job_wake_site(&hash, 1, info.size_of_image as usize, Some("1")), Some(1 + JOB_WAKE_RVA));
    let offset = info.rva_to_file_offset(JOB_WAKE_RVA as u32).unwrap() as usize;
    assert_eq!(&file[offset..offset + JOB_WAKE_ORIGINAL.len()], &JOB_WAKE_ORIGINAL);
}

#[cfg(test)]
fn retail_image() -> (Vec<u8>, cinder_pe::ImageInfo) {
    let file = std::fs::read(std::env::var_os("CINDER_RETAIL_IMAGE").unwrap()).unwrap();
    let info = cinder_pe::ImageInfo::parse(&file).unwrap();
    (file, info)
}

#[test]
fn guards_require_opt_in_and_exact_build() {
    let retail = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
    assert!(known_image(retail, 0xB06_D000));
    assert!(!known_image(retail, 0xB06_D001));
    assert!(!known_image(&retail[..63], 0xB06_D000));
    assert!(!requested(retail, None));
    assert!(!requested(retail, Some("on")));
    assert!(!requested("unknown", Some("1")));
    assert!(requested(retail, Some("1")));
}

// Retail site identified by PengVIn patch 4a9a805f3e. Full-resolution
// volumetrics takes a different branch. Preserve the signed divide and
// rounding here: double each dimension instead of adding its double (2/8).
const FOG_RVA: usize = 0x1ee_d9c9;
const FOG_ORIGINAL: [u8; 27] = [
    0xc5, 0xf9, 0xfe, 0xc8, // vpaddd xmm1, xmm0, xmm0
    0xc5, 0xf9, 0xfe, 0xc1, // vpaddd xmm0, xmm0, xmm1
    0xc5, 0xf1, 0x72, 0xe0, 0x1f,
    0xc5, 0xf1, 0x72, 0xd1, 0x1d,
    0xc5, 0xf9, 0xfe, 0xc1,
    0xc5, 0xf9, 0x72, 0xe0, 0x03,
];
const FOG_QUARTER: [u8; FOG_ORIGINAL.len()] = {
    let mut code = FOG_ORIGINAL;
    code[7] = 0xc0; // vpaddd xmm0, xmm0, xmm0
    code
};

fn fog_site(hash: &str, base: usize, size: usize, value: Option<&str>) -> Option<usize> {
    if !requested(hash, value) || !known_image(hash, size) || base == 0 || FOG_RVA + FOG_ORIGINAL.len() > size {
        return None;
    }
    base.checked_add(size)?;
    base.checked_add(FOG_RVA)
}

#[test]
fn fog_requires_explicit_opt_in_and_a_complete_retail_mapping() {
    let size = 0xb06_d000;
    for value in [None, Some("0"), Some("true"), Some("1 ")] {
        assert_eq!(fog_site(RETAIL, 1, size, value), None);
    }
    for (hash, base, len) in [("unknown", 1, size), (RETAIL, 0, size), (RETAIL, usize::MAX, size), (RETAIL, 1, size - 1)] {
        assert_eq!(fog_site(hash, base, len, Some("1")), None);
    }
    assert_eq!(fog_site(RETAIL, 1, size, Some("1")), Some(1 + FOG_RVA));
}

#[test]
fn fog_changes_only_the_second_add_and_rejects_any_site_drift() {
    assert_eq!(&FOG_QUARTER[4..8], &[0xc5, 0xf9, 0xfe, 0xc0]);
    for i in 0..FOG_ORIGINAL.len() {
        assert_eq!(FOG_ORIGINAL[i] != FOG_QUARTER[i], i == 7);
        let mut changed = FOG_ORIGINAL;
        changed[i] ^= 1;
        let before = changed;
        // SAFETY: the complete test buffer is readable, and a mismatching
        // signature is rejected before any page protection or write.
        let result = unsafe { cinder_loader::patch(changed.as_mut_ptr() as usize, &FOG_ORIGINAL, &FOG_QUARTER) };
        assert!(matches!(result, Err(cinder_loader::DetourError::OtherCode(_))));
        assert_eq!(changed, before);
    }
}

#[test]
#[ignore = "needs CINDER_RETAIL_IMAGE"]
fn fog_matches_the_retail_file_and_build() {
    let (file, info) = retail_image();
    let hash = blake3::hash(&file).to_hex();
    assert!(fog_site(&hash, 1, info.size_of_image as usize, Some("1")).is_some());
    let offset = info.rva_to_file_offset(FOG_RVA as u32).unwrap() as usize;
    assert_eq!(&file[offset..offset + FOG_ORIGINAL.len()], &FOG_ORIGINAL);
}

// VODKA Continued #508. The in-use flag can precede the object's
// pointer. EBX is the pool index. Ask the title to mark it directly
// instead of following the not-yet-initialized pointer at +0xc38.
const POOL_MARKS_RVA: usize = 0x158_11f3;
const POOL_MARKS_ORIGINAL: [u8; 13] = [0x48, 0x8b, 0x8c, 0x08, 0x38, 0x0c, 0, 0, 0xe8, 0x50, 0xa5, 0xeb, 0xfe];
const POOL_MARKS_BY_INDEX: [u8; 13] = [0x89, 0xd9, 0xe8, 0x26, 0xb8, 0x67, 0xff, 0x0f, 0x1f, 0x44, 0, 0, 0x90];

fn pool_marks_site(hash: &str, base: usize, size: usize, enabled: Option<&str>) -> Option<usize> {
    if !known_image(hash, size) || enabled != Some("1") || base == 0 {
        return None;
    }
    base.checked_add(size)?;
    base.checked_add(POOL_MARKS_RVA)
}

#[test]
fn pool_marks_requires_an_exact_mapping_and_calls_the_index_setter() {
    let site = pool_marks_site;
    let size = 0xb06_d000;
    assert_eq!(site(RETAIL, 1, size, Some("1")), Some(1 + POOL_MARKS_RVA));
    for value in [None, Some("0"), Some("yes")] {
        assert_eq!(site(RETAIL, 1, size, value), None);
    }
    for (hash, base, len) in [("other", 1, size), (RETAIL, 1, size - 1), (RETAIL, 0, size), (RETAIL, usize::MAX, size)] {
        assert_eq!(site(hash, base, len, Some("1")), None);
    }
    for (code, at, target) in [(POOL_MARKS_ORIGINAL, 8, 0x43_b750), (POOL_MARKS_BY_INDEX, 2, 0xbf_ca20)] {
        assert_eq!(code[at], 0xe8);
        let disp = i32::from_le_bytes(code[at + 1..at + 5].try_into().unwrap());
        assert_eq!((POOL_MARKS_RVA + at + 5).wrapping_add_signed(disp as isize), target);
    }
    assert_eq!(&POOL_MARKS_BY_INDEX[..2], &[0x89, 0xd9]);
}

#[test]
#[ignore = "needs CINDER_RETAIL_IMAGE"]
fn pool_marks_matches_the_retail_loop_and_both_setters() {
    let (file, info) = retail_image();
    let hash = blake3::hash(&file).to_hex();
    assert!(known_image(&hash, info.size_of_image as usize));
    let check = |rva, expected: &[u8]| {
        let at = info.rva_to_file_offset(rva).unwrap() as usize;
        assert_eq!(&file[at..at + expected.len()], expected);
    };
    check(POOL_MARKS_RVA as u32, &POOL_MARKS_ORIGINAL);
    check(0x158_11e8, &[0x8b, 0x4e, 8, 0x48, 0x8b, 6, 0xb2, 1, 0x0f, 0xaf, 0xcb]);
    check(0x43_b750, &[0x88, 0x11, 0xc3]);
    check(0xbf_ca20, &[0x48, 0x8b, 5, 0x99, 0xd8, 0x55, 9, 0x89, 0xc9, 0xc6, 4, 8, 1, 0xc3]);
}

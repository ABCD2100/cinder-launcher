//! Optional, build-specific stability guards for the retail executable.
mod task_delete_sync;
mod world_clear_sync;
mod vehicle_lod_distances;
mod event_pool;
mod entity_lookup;
mod leg_ik_bound;

fn requested(hash: &str, value: Option<&str>) -> bool {
    value == Some("1") && hash == "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93"
}

pub(super) fn install(hash: &str, base: usize, size: usize) -> anyhow::Result<()> {
    if !requested(hash, std::env::var("CINDER_RETAIL_GUARDS").ok().as_deref()) { return Ok(()); }
    // SAFETY: run::run passes the mapped retail image before starting the
    // title. Each guard verifies its own sites. Propagate grouped write
    // failures to prevent launch with a partially installed group.
    unsafe {
        task_delete_sync::install(base, size)?;
        world_clear_sync::install(base, size)?;
        vehicle_lod_distances::install(base, size);
        event_pool::install(base, size)?;
        entity_lookup::install(base, size);
        leg_ik_bound::install(base, size);
    }
    Ok(())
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
    assert!(!requested(retail, None));
    assert!(!requested(retail, Some("on")));
    assert!(!requested("unknown", Some("1")));
    assert!(requested(retail, Some("1")));
}

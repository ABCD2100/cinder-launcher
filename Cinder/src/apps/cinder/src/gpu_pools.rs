// SPDX-License-Identifier: GPL-3.0-or-later
//! Opt-in startup sizing of memtype 2 (WC) and the transient alias pool.
//! Adapted from PengVIn rad:z2K8fticzSEZb5PF9YDFk2GHY3V3b
//! 789ee140fe5e85ee299466309e2036eb356c01b4, crates/pengvin-game/src/
//! {pool_sizes,graphics_settings,transient_pages,resolution}.rs.
//!
//! Install after settings and the preset selector, before hooks::capacities.
//! Both paths share the WC demand hooks. Windows reserves uncommitted alias pages
//! by count, so use one allocation and one HLE registration. PengVIn's Linux
//! dynamic page appends, page mapper and 64-bit slot allocator don't apply.

mod sizing;
#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Context, Result, ensure};
use cinder_game::{console_preset, hooks::Capacities};
use cinder_hle::settings::recommend::{self, Place};
use clap::Parser;
use sizing::{Boot, Plan};

const RETAIL: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const IMAGE_SIZE: usize = 0xb06_d000;
const PAGE_LOAD: usize = 0x1d4_88ac;
// mov eax, S; mov esi, X; cmovne rsi, rax; mov ecx, esi; shl ecx, 16; call
const PAGE_INIT: [u8; 24] = [
    0xb8, 0x90, 0x12, 0, 0, 0xbe, 0x60, 0x2c, 0, 0, 0x48, 0x0f, 0x45, 0xf0, 0x89, 0xf1, 0xc1, 0xe1,
    0x10, 0xe8, 0xbc, 0x9e, 0x16, 0x04,
];
static INSTALLED: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn installed(base: usize) -> bool {
    base != 0 && INSTALLED.load(Ordering::Acquire) == base
}

fn requested(hash: &str, mode: Option<&str>) -> bool {
    hash == RETAIL && mode.is_some_and(|m| m.trim().eq_ignore_ascii_case("auto"))
}

fn value(key: &str, file: &str, env: Option<&str>) -> Option<f64> {
    let def = cinder_game::settings::SETTINGS
        .iter()
        .find(|s| s.key == key)?;
    let parse = |text: &str| {
        let n = text.parse::<f64>().ok();
        def.choices
            .iter()
            .find(|c| {
                c.text.eq_ignore_ascii_case(text) || n.is_some_and(|n| (n - c.value).abs() < 1e-4)
            })
            .map(|c| c.value)
    };
    if let Some(raw) = env {
        let raw = raw.trim();
        if key == "upscaler_mode"
            && let Ok(n) = raw.parse::<f64>()
            && (0.33..=1.).contains(&n)
        {
            return Some(n);
        }
        if let Some(v) = parse(raw) {
            return Some(v);
        }
    }
    parse(file)
}

// Mirror sun_atlas::install's physical memory gate. It runs after us, so
// reserve for the request even if the later sizing calls stay native.
fn atlas_requested(mode: Option<&str>, vram_mb: u64, ram_gb: u64) -> bool {
    mode == Some("1") && crate::sun_atlas::supported(vram_mb, ram_gb)
}

fn boot() -> (Boot, u64, u64) {
    use cinder_hle::{console, settings};
    let series_s = console::current() == console::Console::SeriesS;
    let output = settings::requested_resolution().unwrap_or(if series_s {
        (1920, 1080)
    } else {
        (3840, 2160)
    });
    let path = cinder_hle::runtime::title().settings_file();
    let get = recommend::current_in_files(&path);
    let setting = |key: &str| {
        let env = cinder_game::settings::SETTINGS
            .iter()
            .find(|s| s.key == key)?
            .env
            .and_then(|e| std::env::var(e).ok());
        value(key, &get(Place::Settings, key), env.as_deref())
    };
    let preset = std::env::var("CINDER_CONSOLE_PRESET")
        .ok()
        .and_then(|s| console_preset::parse_key(&s))
        .map(|(_, key)| key);
    let quality = sizing::quality(preset, setting);
    let scale = (setting("upscaler") != Some(0.)).then(|| setting("upscaler_mode").unwrap_or(0.5));
    let hw = recommend::hardware();
    // cardmem::ask has no getter. Use the runner's parser, including its
    // boundary before trailing title arguments, and the same menu fallback.
    let budget = match crate::Cli::try_parse().map(|cli| cli.command) {
        Ok(crate::Command::Run { card_budget, .. }) => card_budget,
        _ => None,
    }
    .or_else(|| crate::parse_budget_mb(&get(Place::Menu, "card_budget")).ok());
    let sun_atlas = atlas_requested(
        std::env::var("CINDER_SUN_ATLAS").ok().as_deref(),
        hw.vram_mb,
        hw.ram_gb,
    );
    (
        Boot {
            series_s,
            output,
            quality,
            scale,
            sun_atlas,
        },
        hw.vram_mb.min(budget.unwrap_or(u64::MAX)),
        hw.ram_gb,
    )
}

fn lea(at: usize, prefix: [u8; 3], table: usize) -> Result<[u8; 7]> {
    let rel = i32::try_from(table as i128 - at as i128 - 7)
        .context("GPU page table out of rel32 reach")?;
    let mut code = [0; 7];
    code[..3].copy_from_slice(&prefix);
    code[3..].copy_from_slice(&rel.to_le_bytes());
    Ok(code)
}

fn verify(c: &Capacities, mut matches: impl FnMut(usize, &[u8]) -> bool) -> Result<()> {
    for (at, bytes) in c.wc_heap {
        ensure!(
            matches(at, &bytes.to_le_bytes()),
            "GPU pool 2 size differs at +{at:#x}"
        );
    }
    for f in [c.wc_heap_alloc, c.wc_heap_free] {
        ensure!(
            matches(f.rva, f.entry),
            "GPU pool 2 allocator differs at +{:#x}",
            f.rva
        );
    }
    for (at, head) in c.alias_page_table_uses {
        ensure!(
            matches(at, &lea(at, head, c.alias_page_table)?),
            "GPU page table reference differs at +{at:#x}"
        );
    }
    ensure!(
        matches(PAGE_LOAD, &PAGE_INIT),
        "GPU transient page initialization differs"
    );
    Ok(())
}

struct Write {
    at: usize,
    old: Vec<u8>,
    new: Vec<u8>,
}

fn writes(c: &Capacities, base: usize, table: usize, plan: &Plan) -> Result<Vec<Write>> {
    ensure!(
        (2200..=4094).contains(&plan.heap_mb) && plan.heap_mb.is_multiple_of(2),
        "invalid GPU heap size"
    );
    ensure!(
        (0x2c60..=0xffff).contains(&plan.pages),
        "invalid transient page count"
    );
    let mut writes = Vec::with_capacity(7);
    // All four consumers must reach the same new table before publishing
    // either page count. The original array has only 0x4000 u64 slots.
    for (at, head) in c.alias_page_table_uses {
        writes.push(Write {
            at: base + at,
            old: lea(at, head, c.alias_page_table)?.to_vec(),
            new: lea(base + at, head, table)?.to_vec(),
        });
    }
    for (at, old) in c.wc_heap {
        writes.push(Write {
            at: base + at,
            old: old.to_le_bytes().to_vec(),
            new: (plan.heap_mb << 20).to_le_bytes().to_vec(),
        });
    }
    let old = PAGE_INIT[..10].to_vec();
    let mut new = old.clone();
    for offset in [1, 6] {
        new[offset..offset + 4].copy_from_slice(&plan.pages.to_le_bytes());
    }
    writes.push(Write {
        at: base + PAGE_LOAD,
        old,
        new,
    });
    Ok(writes)
}

fn commit(
    group: &[Write],
    mut patch: impl FnMut(usize, &[u8], &[u8]) -> Result<(), cinder_loader::DetourError>,
) -> Result<()> {
    for (i, w) in group.iter().enumerate() {
        if let Err(e) = patch(w.at, &w.old, &w.new) {
            // Finalize means bytes changed but protection or cache flush failed.
            // Propagate even after rollback: never run a partially patched image.
            let changed = i + usize::from(matches!(e, cinder_loader::DetourError::Finalize { .. }));
            for undo in group[..changed].iter().rev() {
                if let Err(error) = patch(undo.at, &undo.new, &undo.old) {
                    tracing::error!(%error, "GPU pools: rollback failed");
                }
            }
            return Err(e).context("GPU pool installation failed");
        }
    }
    Ok(())
}

pub(crate) fn install(hash: &str, base: usize, size: usize) -> anyhow::Result<()> {
    if !requested(hash, std::env::var("CINDER_GPU_POOLS").ok().as_deref()) || installed(base) {
        return Ok(());
    }
    ensure!(
        base != 0 && size == IMAGE_SIZE && base.checked_add(size).is_some(),
        "GPU pools: invalid retail image bounds"
    );
    let c = cinder_game::hooks::hooks(hash)
        .and_then(|h| h.capacities.as_ref())
        .context("GPU pools: missing retail sites")?;
    verify(c, |at, bytes| {
        at.checked_add(bytes.len()).is_some_and(|end| end <= size)
            // SAFETY: run passes the mapped image before starting title threads.
            && unsafe { std::slice::from_raw_parts((base + at) as *const u8, bytes.len()) == bytes }
    })?;
    let (boot, vram, ram) = boot();
    let Some(plan) = boot.windows_plan(vram, ram) else {
        tracing::debug!(?boot, vram, ram, "GPU pools: using Cinder defaults");
        return Ok(());
    };
    ensure!(
        crate::hooks::arm_wc_heap(c, base),
        "GPU pools: WC demand hooks unavailable"
    );
    // Like hooks::capacities, the table must remain live for the title's lifetime.
    let table = cinder_loader::near_data(base + c.alias_page_table, plan.pages as usize * 8)?;
    let group = writes(c, base, table, &plan)?;
    // SAFETY: complete instructions or aligned u64s within the verified idle
    // image. patch compares each again and restores protection and cache.
    commit(&group, |at, old, new| unsafe {
        cinder_loader::patch(at, old, new)
    })?;
    cinder_hle::alias_pool_pages(plan.pages as usize);
    INSTALLED.store(base, Ordering::Release);
    tracing::info!(?boot, ?plan, vram, ram, "GPU pools: auto");
    if plan.limited {
        tracing::warn!(
            ?plan,
            "GPU pools: reservation capped by Windows allocator or hardware limits; requested quality may not fit"
        );
    }
    Ok(())
}

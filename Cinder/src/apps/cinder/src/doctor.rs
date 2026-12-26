//! Standalone read-only diagnostics & save maintenance commands:
//! `cinder doctor`, `cinder gpu-report`, and `cinder saves`.

use std::ffi::OsStr;
use std::io::{ErrorKind, Read};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result};

// Never echo input lines or paths: logs may come from other machines.
fn storage_summary(bytes: &[u8]) -> std::collections::BTreeMap<(String, u64, String), u32> {
    let mut counts = std::collections::BTreeMap::new();
    for line in bytes.split(|b| *b == b'\n') {
        let Ok(line) = std::str::from_utf8(line) else { continue };
        let Some((_, fields)) = line.split_once("dstorage-failure ") else { continue };
        let mut fields = fields.split_ascii_whitespace();
        let (Some(id), Some(offset), Some(size), Some(kind), Some(n), Some(hr)) =
            (fields.next(), fields.next(), fields.next(), fields.next(), fields.next(), fields.next())
        else { continue };
        let hex = |s: &str| u64::from_str_radix(s.strip_prefix("0x")?, 16).ok();
        let Some(offset) = hex(offset) else { continue };
        let named = id.strip_prefix("rpf-").or_else(|| id.strip_prefix("file-"))
            .is_some_and(|s| s.len() == 24 && s.bytes().all(|b| b.is_ascii_hexdigit()));
        if !(named || matches!(id, "memory" | "unknown"))
            || !matches!(kind, "denied" | "busy" | "missing" | "device" | "eof" | "decode" | "other")
            || hex(size).is_none() || hex(hr).is_none() || n.parse::<u32>().is_err() {
            continue;
        }
        // Recount observations instead of trusting a claimed repeat count.
        let count = counts.entry((id.to_owned(), offset, kind.to_owned())).or_insert(0u32);
        *count = count.saturating_add(1);
    }
    counts
}

pub fn dstorage_log(path: &Path) -> Result<()> {
    const LIMIT: u64 = 64 << 20;
    let mut file = std::fs::File::open(path)?;
    // Read only the tail of a long session and drop a possibly partial first line.
    let skip = file.metadata()?.len().saturating_sub(LIMIT);
    std::io::Seek::seek(&mut file, std::io::SeekFrom::Start(skip))?;
    let mut bytes = Vec::new();
    file.take(LIMIT).read_to_end(&mut bytes)?;
    let start = if skip == 0 { 0 } else {
        println!("Showing only the last 64 MiB.");
        bytes.iter().position(|&b| b == b'\n').map_or(bytes.len(), |i| i + 1)
    };
    println!("DirectStorage observations only. Archive integrity is unverified.");
    for ((id, offset, kind), n) in storage_summary(&bytes[start..]) {
        let hint = if n >= 2 && id.starts_with("rpf-") && matches!(kind.as_str(), "decode" | "eof") {
            " (consider verifying game files)"
        } else { "" };
        println!("{id} {offset:#x} {kind} x{n}{hint}");
    }
    Ok(())
}

#[test]
fn storage_summary_recounts_only_valid_anonymous_records() {
    let line = "WARN dstorage-failure rpf-1234567890abcdef12345678 0x23 0x80 decode 99 0x8007000d zlib\n";
    let log = format!("{line}{line}{}{}", line.replace("rpf-", "C:\\user\\"), line.replace("decode", "evil"));
    let counts = storage_summary(log.as_bytes());
    assert_eq!(counts.len(), 1);
    assert_eq!(counts.values().next(), Some(&2));
    assert!(storage_summary(b"\xff\nnothing").is_empty());
}

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(Path::to_path_buf)
}

fn check_file(label: &str, path: &Path, required: bool) -> bool {
    let ok = path.is_file();
    let tag = if ok {
        "OK  "
    } else if required {
        "MISS"
    } else {
        "OPT "
    };
    let size = if ok {
        path.metadata()
            .map(|m| format!(" ({} KiB)", m.len() / 1024))
            .unwrap_or_default()
    } else {
        String::new()
    };
    println!("  [{tag}] {label}: {}{size}", path.display());
    ok || !required
}

fn doctor_exit_result(all_required: bool) -> Result<()> {
    if all_required {
        Ok(())
    } else {
        anyhow::bail!("doctor found missing required runtime prerequisites")
    }
}

fn shader_replace_off_value(value: &str) -> bool {
    let value = value.trim().trim_matches('"').trim();
    ["0", "off", "none"].iter().any(|off| value.eq_ignore_ascii_case(off))
}

/// Candidate `shader-replace` directories matching `cinder_gpu::shader_replace`.
fn shader_replace_candidates(bin: &Path) -> Vec<PathBuf> {
    let up = bin
        .parent()
        .filter(|d| d.file_name().is_some_and(|n| n.eq_ignore_ascii_case("target")));
    [Some(bin), up, bin.parent().and_then(Path::parent)]
        .into_iter()
        .flatten()
        .map(|d| d.join("shader-replace"))
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
enum ShaderReplaceStatus {
    Disabled,
    Found(PathBuf),
    MissingEnv(PathBuf),
    MissingCandidates(Vec<PathBuf>),
}

fn shader_replace_status(bin: &Path, env_val: Option<&OsStr>) -> ShaderReplaceStatus {
    if let Some(raw) = env_val {
        if raw.to_str().is_some_and(shader_replace_off_value) {
            return ShaderReplaceStatus::Disabled;
        }
        if let Some(dir) = cinder_core::config::env_path_value(raw) {
            return if dir.is_dir() {
                ShaderReplaceStatus::Found(dir)
            } else {
                ShaderReplaceStatus::MissingEnv(dir)
            };
        }
    }
    let looked = shader_replace_candidates(bin);
    if let Some(found) = looked.iter().find(|p| p.is_dir()).cloned() {
        ShaderReplaceStatus::Found(found)
    } else {
        ShaderReplaceStatus::MissingCandidates(looked)
    }
}

#[cfg(test)]
fn shader_replace_available(bin: &Path, env_val: Option<&OsStr>) -> bool {
    matches!(
        shader_replace_status(bin, env_val),
        ShaderReplaceStatus::Disabled | ShaderReplaceStatus::Found(_)
    )
}

fn sdl3_candidates(bin: &Path, env_val: Option<&OsStr>) -> Vec<PathBuf> {
    let mut out = Vec::with_capacity(3);
    if let Some(dir) = env_val.and_then(cinder_core::config::env_path_value) {
        out.push(dir.join("SDL3.dll"));
    }
    out.push(bin.join("sdl").join("SDL3.dll"));
    out.push(bin.join("SDL3.dll"));
    out
}

/// `cinder doctor`: checks runtime folders, DLLs, CPU features, Large Pages, and config.
pub fn doctor() -> Result<()> {
    println!("Cinder Doctor");
    println!("=============");

    let mut all_required = true;
    let bin = exe_dir().unwrap_or_else(|| PathBuf::from("."));
    let root = bin.parent().unwrap_or(&bin);

    println!("\n[CPU & Memory]");
    #[cfg(target_arch = "x86_64")]
    {
        let avx2 = std::arch::is_x86_feature_detected!("avx2");
        let fma = std::arch::is_x86_feature_detected!("fma");
        let avx512 = std::arch::is_x86_feature_detected!("avx512f");
        println!(
            "  [{}] AVX2: {avx2}, FMA: {fma}, AVX-512F: {avx512}",
            if avx2 && fma { "OK  " } else { "MISS" }
        );
        if !(avx2 && fma) {
            all_required = false;
        }
    }
    let lp = cinder_core::large_pages::probe_privilege();
    println!(
        "  [{}] 2 MiB Large Pages (SeLockMemoryPrivilege): {} (min={} bytes, err={})",
        if lp.privilege_granted { "OK  " } else { "OPT " },
        if lp.privilege_granted { "enabled" } else { "not enabled" },
        lp.large_page_min_bytes,
        lp.last_error
    );

    println!("\n[Core Runtime & Agility SDK]");
    match shader_replace_status(&bin, std::env::var_os("CINDER_SHADER_REPLACE").as_deref()) {
        ShaderReplaceStatus::Disabled => {
            println!("  [OPT ] shader-replace directory: disabled (CINDER_SHADER_REPLACE=0/off/none)");
        }
        ShaderReplaceStatus::Found(dir) => {
            match cinder_gpu::shader_replace::usable_count(&dir) {
                Ok(n) if n > 0 => println!("  [OK  ] shader-replace: {n} usable in {}", dir.display()),
                result => {
                    all_required = false;
                    println!("  [MISS] {}: {}", dir.display(), result.err().unwrap_or_else(|| "no usable compiled replacements".into()));
                }
            }
        }
        ShaderReplaceStatus::MissingEnv(dir) => {
            println!("  [MISS] shader-replace directory: {} (from CINDER_SHADER_REPLACE)", dir.display());
            all_required = false;
        }
        ShaderReplaceStatus::MissingCandidates(looked) => {
            let list: Vec<String> = looked.iter().map(|p| p.display().to_string()).collect();
            println!("  [MISS] shader-replace directory: none found in {}", list.join(", "));
            all_required = false;
        }
    }
    check_file("D3D12Core.dll", &bin.join("D3D12").join("D3D12Core.dll"), false);
    check_file("d3d12SDKLayers.dll", &bin.join("D3D12").join("d3d12SDKLayers.dll"), false);
    check_file("options.ini", &root.join("options.ini"), false);
    check_file("BUILD.txt", &root.join("BUILD.txt"), false);

    println!("\n[Optional Upscalers, Frame Generation & Neural Rendering]");
    for (label, resolved) in [
        ("AMD FidelityFX Loader (selected)", cinder_gpu::ffx::library_path(cinder_gpu::ffx::Library::Amd)),
        ("DittoSR Runtime", cinder_gpu::ffx::library_path(cinder_gpu::ffx::Library::Ditto)),
        ("Intel XeSS-SR", cinder_gpu::xess::library_path()),
    ] {
        match resolved {
            Ok(path) => { check_file(label, Path::new(&path), false); }
            Err(why) => println!("  [OPT ] {label}: {why}"),
        }
    }
    check_file("Stock AMD FidelityFX Upscaler", &bin.join("fsr").join("amd_fidelityfx_upscaler_dx12.dll"), false);
    check_file("Intel XeSS-FG (libxess_fg.dll)", &bin.join("libxess_fg.dll"), false);
    check_file("NVIDIA DLSS (nvngx_dlss.dll)", &bin.join("dlss").join("nvngx_dlss.dll"), false);
    check_file("NVIDIA DLSS-G (nvngx_dlssg.dll)", &bin.join("dlss").join("nvngx_dlssg.dll"), false);
    check_file("AMD Neural Rendering (vodka_nr.dll)", &bin.join("nr").join("vodka_nr.dll"), false);
    check_file("MFG Unlocker", &bin.join("mfg").join("MFGUnlocker.dll"), false);
    let sdl_candidates = sdl3_candidates(&bin, std::env::var_os("CINDER_SDL_PATH").as_deref());
    let sdl_path = sdl_candidates
        .iter()
        .find(|p| p.is_file())
        .unwrap_or(&sdl_candidates[0]);
    check_file("SDL3.dll", sdl_path, false);

    println!("\n[Paths]");
    for key in [
        "CINDER_GAME_DIR",
        "CINDER_CACHE_DIR",
        "CINDER_DATA_DIR",
        "CINDER_SHADER_REPLACE",
        "CINDER_SDL_PATH",
        "CINDER_FSR_CUSTOM_PATH",
        "CINDER_XESS_PATH",
        "CINDER_NR_PATH",
    ] {
        match std::env::var(key) {
            Ok(v) if !v.trim().is_empty() => println!("  {key} = {v}"),
            _ => println!("  {key} = (unset)"),
        }
    }

    if let Ok(cfg) = cinder_core::Config::load()
        && let Some(dir) = cfg.game_dir
    {
        println!(
            "  [{}] Game executable: {}",
            if dir.join("game_scarlett_master.exe").is_file() { "OK  " } else { "OPT " },
            dir.join("game_scarlett_master.exe").display()
        );
    }

    println!(
        "\nResult: {}",
        if all_required { "PASS (all required checks OK)" } else { "ISSUES FOUND" }
    );
    doctor_exit_result(all_required)
}

/// `cinder gpu-report`: prints detected GPU hardware, VRAM, and D3D12 capabilities.
pub fn gpu_report() -> Result<()> {
    println!("Cinder GPU Capability Report");
    println!("============================");
    let hw = cinder_gpu::hwinfo::detect();
    println!("  Inventory GPU: {}", if hw.gpu.is_empty() { "(unknown)" } else { &hw.gpu });
    println!("  Inventory ID : {:?}", hw.vendor);
    println!("  Inventory RAM: {} MiB ({:.1} GiB)", hw.vram_mb, hw.vram_mb as f64 / 1024.0);
    println!("  System RAM   : {} GiB", hw.ram_gb);
    println!("  CPU Threads  : {}", hw.threads);
    match hw.display {
        Some(d) => println!("  Display      : {}x{} @ {} Hz{}", d.width, d.height, d.refresh_hz, if d.hdr { " (HDR)" } else { "" }),
        None => println!("  Display      : (unknown)"),
    }
    #[cfg(windows)]
    {
        match cinder_gpu::probe_capabilities_summary() {
            Ok(summary) => println!("  D3D12        : {summary}"),
            Err(err) => println!("  D3D12        : probe failed ({err})"),
        }
    }
    Ok(())
}

fn resolve_data_root() -> Result<PathBuf> {
    if let Some(dir) = cinder_core::config::env_path("CINDER_DATA_DIR") {
        return Ok(dir);
    }
    let cfg_data = cinder_core::Config::load()?.data_dir;
    if !cfg_data.exists()
        && let Some(beside) = exe_dir().and_then(|b| b.parent().map(|r| r.join("data")))
        && beside.is_dir()
        && cinder_core::ensure_outside_repo(&beside).is_ok()
    {
        return Ok(beside);
    }
    Ok(cfg_data)
}

fn is_reparse_or_symlink(meta: &std::fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn read_file_to_eof(path: &Path) -> std::io::Result<()> {
    let mut file = std::fs::File::open(path)?;
    let mut buf = [0u8; 8192];
    loop {
        match file.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
}

fn normalize_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                }
            }
            c => out.push(c),
        }
    }
    out
}

fn resolve_path(path: &Path) -> Result<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .context("getting current working directory")?
            .join(path)
    };
    let mut existing = absolute.as_path();
    let mut rest = Vec::new();
    loop {
        match std::fs::canonicalize(existing) {
            Ok(canon) => {
                let mut out = canon;
                for component in rest.iter().rev() {
                    out.push(component);
                }
                return Ok(normalize_path(&out));
            }
            Err(source) => {
                let mut components = existing.components();
                match components.next_back() {
                    Some(c @ (Component::Normal(_) | Component::ParentDir | Component::CurDir)) => {
                        rest.push(c.as_os_str().to_os_string());
                        existing = components.as_path();
                    }
                    _ => {
                        return Err(source)
                            .with_context(|| format!("resolving {}", path.display()));
                    }
                }
            }
        }
    }
}

fn comparable_components(path: &Path) -> Vec<String> {
    path.components()
        .map(|c| {
            let s = c.as_os_str().to_string_lossy();
            #[cfg(windows)]
            {
                s.to_lowercase()
            }
            #[cfg(not(windows))]
            {
                s.into_owned()
            }
        })
        .collect()
}

fn paths_overlap(a: &Path, b: &Path) -> bool {
    let ca = comparable_components(a);
    let cb = comparable_components(b);
    ca == cb || ca.starts_with(&cb) || cb.starts_with(&ca)
}

fn validate_backup_destination(src_resolved: &Path, dest_resolved: &Path) -> Result<()> {
    if paths_overlap(src_resolved, dest_resolved) {
        anyhow::bail!(
            "refusing to back up {} to {}: backup destination must not equal, be inside, or contain the data root",
            src_resolved.display(),
            dest_resolved.display()
        );
    }
    Ok(())
}

fn stage_backup(dest_base: &Path, ts: u64) -> Result<(PathBuf, PathBuf)> {
    std::fs::create_dir_all(dest_base)
        .with_context(|| format!("creating backup base directory {}", dest_base.display()))?;
    for attempt in 0u32..=10_000 {
        let name = if attempt == 0 {
            format!("cinder-saves-backup-{ts}")
        } else {
            format!("cinder-saves-backup-{ts}-{attempt}")
        };
        let candidate = dest_base.join(name);
        let pending = candidate.with_extension("partial");
        if candidate.try_exists()? { continue; }
        match std::fs::create_dir(&pending) {
            Ok(()) => return Ok((pending, candidate)),
            Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(err)
                    .with_context(|| format!("creating backup directory {}", candidate.display()));
            }
        }
    }
    anyhow::bail!(
        "could not create a unique backup directory under {} for timestamp {ts}",
        dest_base.display()
    )
}

#[derive(Default)]
struct SaveScan {
    files: Vec<PathBuf>,
    skipped_reparse: Vec<PathBuf>,
    errors: Vec<(PathBuf, String)>,
}

/// `cinder saves`: locates title saves, verifies non-empty readable files, and optionally backs them up.
pub fn saves(verify: bool, backup_dir: Option<PathBuf>) -> Result<()> {
    println!("Cinder Saves Utility");
    println!("====================");
    let data_root = resolve_data_root()?;
    saves_in_dir(&data_root, verify, backup_dir.as_deref())
}

fn saves_in_dir(data_root: &Path, verify: bool, backup_dir: Option<&Path>) -> Result<()> {
    println!("  Data root: {}", data_root.display());
    let root_meta = match std::fs::symlink_metadata(data_root) {
        Ok(m) => m,
        Err(err) if err.kind() == ErrorKind::NotFound => {
            if backup_dir.is_some() { anyhow::bail!("no data directory to back up"); }
            println!("  (no data directory exists yet)");
            return Ok(());
        }
        Err(err) => {
            return Err(err)
                .with_context(|| format!("reading data root metadata {}", data_root.display()));
        }
    };
    if is_reparse_or_symlink(&root_meta) {
        anyhow::bail!("refusing reparse point at data root {}", data_root.display());
    }
    if !root_meta.is_dir() {
        anyhow::bail!("data root {} is not a directory", data_root.display());
    }

    let scan = collect_save_files(data_root)?;
    println!("  Files found: {}", scan.files.len());
    let mut bad = 0usize;
    let mut total_bytes = 0u64;
    let mut copy_files = Vec::with_capacity(scan.files.len());

    for path in &scan.skipped_reparse {
        let rel = path.strip_prefix(data_root).with_context(|| {
            format!("path {} is not under data root {}", path.display(), data_root.display())
        })?;
        println!("  [WARN] skipped reparse point: {}", rel.display());
        if verify {
            bad += 1;
        }
    }
    for (path, msg) in &scan.errors {
        let label = if path == data_root {
            Path::new(".")
        } else {
            path.strip_prefix(data_root).unwrap_or(path)
        };
        println!("  [ERR ] {}: {msg}", label.display());
        bad += 1;
    }

    for path in &scan.files {
        let rel = path.strip_prefix(data_root).with_context(|| {
            format!("path {} is not under data root {}", path.display(), data_root.display())
        })?;
        let meta = match std::fs::symlink_metadata(path) {
            Ok(m) => m,
            Err(err) => {
                bad += 1;
                println!("  [ERR ] metadata error: {} ({err})", rel.display());
                continue;
            }
        };
        if is_reparse_or_symlink(&meta) {
            println!("  [WARN] skipped reparse point: {}", rel.display());
            if verify {
                bad += 1;
            }
            continue;
        }
        let len = meta.len();
        total_bytes = total_bytes.saturating_add(len);
        if verify {
            if len == 0 {
                bad += 1;
                println!("  [WARN] empty: {}", rel.display());
                continue;
            }
            if let Err(err) = read_file_to_eof(path) {
                bad += 1;
                println!("  [ERR ] unreadable: {} ({err})", rel.display());
                continue;
            }
        }
        copy_files.push(path);
        println!("  [OK  ] {} ({len} bytes)", rel.display());
    }
    println!("  Total size: {total_bytes} bytes; issues/warn: {bad}");

    if verify && bad > 0 {
        anyhow::bail!("save verification found {bad} issue(s)");
    }

    if let Some(dest_base) = backup_dir {
        if copy_files.is_empty() { anyhow::bail!("no save or storage files to back up"); }
        if bad != 0 {
            anyhow::bail!("incomplete save scan: {bad} issue(s), no backup created");
        }
        cinder_core::ensure_outside_repo(dest_base)?;
        let src_resolved = std::fs::canonicalize(data_root)
            .with_context(|| format!("resolving data root {}", data_root.display()))?;
        let dest_resolved = resolve_path(dest_base)
            .with_context(|| format!("resolving backup destination {}", dest_base.display()))?;
        validate_backup_destination(&src_resolved, &dest_resolved)?;

        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let (pending, dest) = stage_backup(dest_base, ts)?;
        // An interrupted run can only leave a visibly incomplete .partial directory.
        for path in copy_files {
            let rel = path.strip_prefix(data_root).with_context(|| {
                format!("path {} is not under data root {}", path.display(), data_root.display())
            })?;
            let target = pending.join(rel);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            copy_save_file(data_root, rel, &target)
                .with_context(|| format!("backing up {} -> {}", path.display(), target.display()))?;
        }
        check_snapshot(data_root, &scan, &pending)?;
        if dest.try_exists()? { anyhow::bail!("backup destination appeared during copy"); }
        std::fs::rename(&pending, &dest)
            .with_context(|| format!("publishing verified backup {}", dest.display()))?;
        println!("  Backup written to: {}", dest.display());
    }
    Ok(())
}

fn check_snapshot(root: &Path, initial: &SaveScan, pending: &Path) -> Result<()> {
    let mut a = vec![0u8; 65536];
    let mut b = vec![0u8; a.len()];
    for path in &initial.files {
        let rel = path.strip_prefix(root)?;
        let mut source = open_save(root, rel)?;
        let mut copy = open_save(pending, rel)?;
        loop {
            let n = source.read(&mut a)?;
            if n == 0 { break; }
            copy.read_exact(&mut b[..n])?;
            if a[..n] != b[..n] { anyhow::bail!("save bytes changed during backup"); }
        }
        if copy.read(&mut b)? != 0 { anyhow::bail!("save length changed during backup"); }
    }
    let after = collect_save_files(root)?;
    if initial.files != after.files || initial.skipped_reparse != after.skipped_reparse || !after.errors.is_empty() {
        anyhow::bail!("save directory changed during backup");
    }
    Ok(())
}

// Recheck the source chain after verification. Never follow a
// last-component Windows reparse point on reopen.
fn open_save(root: &Path, rel: &Path) -> Result<std::fs::File> {
    let mut source = root.to_owned();
    for part in rel.components() {
        let Component::Normal(name) = part else { anyhow::bail!("invalid save path") };
        let meta = std::fs::symlink_metadata(&source)?;
        if !meta.is_dir() || is_reparse_or_symlink(&meta) {
            anyhow::bail!("save directory changed during backup");
        }
        source.push(name);
    }
    let meta = std::fs::symlink_metadata(&source)?;
    if !meta.is_file() || is_reparse_or_symlink(&meta) {
        anyhow::bail!("save file changed during backup");
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000).share_mode(1); // OPEN_REPARSE_POINT, FILE_SHARE_READ
    }
    let input = options.open(source)?;
    let opened = input.metadata()?;
    if !opened.is_file() || is_reparse_or_symlink(&opened) || opened.len() != meta.len() {
        anyhow::bail!("save changed while opening");
    }
    Ok(input)
}

fn copy_save_file(root: &Path, rel: &Path, target: &Path) -> Result<()> {
    let mut input = open_save(root, rel)?;
    let opened = input.metadata()?;
    let mut out = std::fs::File::create_new(target)?;
    if std::io::copy(&mut input, &mut out)? != opened.len() {
        anyhow::bail!("save size changed while copying");
    }
    out.sync_all()?;
    Ok(())
}

fn collect_save_files(data_root: &Path) -> Result<SaveScan> {
    let mut scan = SaveScan::default();
    for entry in std::fs::read_dir(data_root)
        .with_context(|| format!("reading data root {}", data_root.display()))?
    {
        let entry = match entry {
            Ok(e) => e,
            Err(err) => {
                scan.errors
                    .push((data_root.to_path_buf(), format!("directory entry error: {err}")));
                continue;
            }
        };
        if !entry.file_name().to_str().is_some_and(|s| s.len() == 8 && s.bytes().all(|b| b.is_ascii_hexdigit())) {
            continue;
        }
        let title_dir = entry.path();
        let meta = match std::fs::symlink_metadata(&title_dir) {
            Ok(m) => m,
            Err(err) => {
                scan.errors
                    .push((title_dir, format!("symlink_metadata failed: {err}")));
                continue;
            }
        };
        if is_reparse_or_symlink(&meta) {
            scan.skipped_reparse.push(title_dir);
            continue;
        }
        if !meta.is_dir() {
            continue;
        }
        for sub in ["saves", "storage"] {
            let sub_dir = title_dir.join(sub);
            let sub_meta = match std::fs::symlink_metadata(&sub_dir) {
                Ok(m) => m,
                Err(err) if err.kind() == ErrorKind::NotFound => continue,
                Err(err) => {
                    scan.errors
                        .push((sub_dir, format!("symlink_metadata failed: {err}")));
                    continue;
                }
            };
            if is_reparse_or_symlink(&sub_meta) {
                scan.skipped_reparse.push(sub_dir);
                continue;
            }
            if !sub_meta.is_dir() {
                continue;
            }
            collect_files(&sub_dir, &mut scan);
        }
    }
    scan.files.sort();
    scan.skipped_reparse.sort();
    Ok(scan)
}

fn collect_files(dir: &Path, scan: &mut SaveScan) {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(err) => {
            scan.errors
                .push((dir.to_path_buf(), format!("cannot read directory: {err}")));
            return;
        }
    };
    for entry in entries {
        let entry = match entry {
            Ok(e) => e,
            Err(err) => {
                scan.errors
                    .push((dir.to_path_buf(), format!("directory entry error: {err}")));
                continue;
            }
        };
        let p = entry.path();
        let meta = match std::fs::symlink_metadata(&p) {
            Ok(m) => m,
            Err(err) => {
                scan.errors
                    .push((p, format!("symlink_metadata failed: {err}")));
                continue;
            }
        };
        if is_reparse_or_symlink(&meta) {
            scan.skipped_reparse.push(p);
            continue;
        }
        if meta.is_dir() {
            collect_files(&p, scan);
        } else if meta.is_file() {
            scan.files.push(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(name: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let path = std::env::temp_dir().join(format!(
                "cinder-doctor-test-{name}-{}-{id}-{nanos}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create temp test dir");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn write_file(path: &Path, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent dirs");
        }
        std::fs::write(path, bytes).expect("write test file");
    }

    fn single_backup_dir(backup_root: &Path) -> PathBuf {
        let dirs: Vec<PathBuf> = std::fs::read_dir(backup_root)
            .expect("read backup root")
            .map(|e| e.expect("dir entry").path())
            .filter(|p| p.is_dir())
            .collect();
        assert_eq!(dirs.len(), 1, "expected exactly 1 backup dir, got {dirs:?}");
        dirs.into_iter().next().unwrap()
    }

    #[test]
    fn saves_verifies_and_backs_up_only_saves_and_storage() {
        let root = TempDir::new("normal");
        let data = root.path().join("data");
        let backup = root.path().join("backup");

        write_file(&data.join("01234567").join("saves").join("slot0.sav"), b"save-bytes");
        write_file(&data.join("01234567").join("storage").join("nested").join("cfg.bin"), b"cfg");
        // Must be ignored:
        write_file(&data.join("stalls.log"), b"stall");
        write_file(&data.join("crashes.log"), b"crash");
        write_file(&data.join("01234567").join("temp").join("telemetrycache.dat"), b"temp");
        write_file(&data.join("notes").join("saves").join("other.dat"), b"unrelated");
        write_file(&data.join("1234567Z").join("storage").join("other.dat"), b"unrelated");

        saves_in_dir(&data, true, Some(&backup)).expect("verify and backup should succeed");

        let dest = single_backup_dir(&backup);
        assert_eq!(
            std::fs::read(dest.join("01234567").join("saves").join("slot0.sav")).unwrap(),
            b"save-bytes"
        );
        assert_eq!(
            std::fs::read(dest.join("01234567").join("storage").join("nested").join("cfg.bin")).unwrap(),
            b"cfg"
        );
        assert!(!dest.join("stalls.log").exists());
        assert!(!dest.join("crashes.log").exists());
        assert!(!dest.join("01234567").join("temp").join("telemetrycache.dat").exists());
        assert!(!dest.join("notes").exists());
        assert!(!dest.join("1234567Z").exists());
        assert!(copy_save_file(&data, Path::new("../notes"), &dest.join("unsafe")).is_err());
    }

    #[test]
    fn saves_verify_fails_on_empty_file_without_creating_backup() {
        let root = TempDir::new("empty");
        let data = root.path().join("data");
        let backup = root.path().join("backup");

        write_file(&data.join("ABCDEF01").join("saves").join("good.sav"), b"ok");
        write_file(&data.join("ABCDEF01").join("saves").join("empty.sav"), b"");

        let err = saves_in_dir(&data, true, Some(&backup)).expect_err("empty file must fail verify");
        assert!(err.to_string().contains("save verification found 1 issue(s)"), "{err}");
        assert!(!backup.exists(), "backup dir must not be created when verify fails");
    }

    #[test]
    fn saves_handles_missing_and_empty_data_root() {
        let root = TempDir::new("missing");
        let missing = root.path().join("does-not-exist");
        assert!(saves_in_dir(&missing, true, None).is_ok());

        let empty = root.path().join("empty-data");
        std::fs::create_dir_all(&empty).unwrap();
        assert!(saves_in_dir(&empty, true, None).is_ok());
    }

    #[test]
    fn saves_collects_and_backs_up_multiple_titles() {
        let root = TempDir::new("multi-title");
        let data = root.path().join("data");
        let backup = root.path().join("backup");

        write_file(&data.join("11111111").join("saves").join("a.sav"), b"alpha");
        write_file(&data.join("22222222").join("storage").join("b.dat"), b"beta");

        saves_in_dir(&data, true, Some(&backup)).expect("multi-title backup should succeed");

        let dest = single_backup_dir(&backup);
        assert_eq!(std::fs::read(dest.join("11111111").join("saves").join("a.sav")).unwrap(), b"alpha");
        assert_eq!(std::fs::read(dest.join("22222222").join("storage").join("b.dat")).unwrap(), b"beta");
    }

    #[test]
    fn saves_rejects_overlapping_backup_destinations() {
        let root = TempDir::new("overlap");
        let data = root.path().join("data");
        write_file(&data.join("11111111").join("saves").join("a.sav"), b"alpha");

        // Equal to data_root
        assert!(saves_in_dir(&data, false, Some(&data)).is_err());
        // Inside data_root (existing and non-existing)
        assert!(saves_in_dir(&data, false, Some(&data.join("backups"))).is_err());
        assert!(saves_in_dir(&data, false, Some(&data.join("a").join("b"))).is_err());
        // Parent containing data_root
        assert!(saves_in_dir(&data, false, Some(root.path())).is_err());
        // Non-existing tail resolving back to data_root via `..`
        assert!(saves_in_dir(&data, false, Some(&data.join("sub").join(".."))).is_err());
    }

    #[test]
    fn saves_creates_distinct_backup_dirs_for_same_second() {
        let root = TempDir::new("collision");
        let backup = root.path().join("backups");
        let ts = 1_700_000_000u64;

        let create_unique_backup_dir = |base: &Path, ts| -> Result<PathBuf> {
            let (stage, dest) = stage_backup(base, ts)?;
            assert!(!dest.exists());
            std::fs::rename(stage, &dest)?;
            Ok(dest)
        };
        let first = create_unique_backup_dir(&backup, ts).expect("first backup dir");
        let second = create_unique_backup_dir(&backup, ts).expect("second backup dir");
        let third = create_unique_backup_dir(&backup, ts).expect("third backup dir");

        assert_eq!(first.file_name().unwrap(), "cinder-saves-backup-1700000000");
        assert_eq!(second.file_name().unwrap(), "cinder-saves-backup-1700000000-1");
        assert_eq!(third.file_name().unwrap(), "cinder-saves-backup-1700000000-2");
        assert!(first.is_dir() && second.is_dir() && third.is_dir());
    }

    #[test]
    fn save_snapshot_rejects_changed_data_and_keeps_it_unpublished() {
        let root = TempDir::new("snapshot");
        let data = root.path().join("data");
        let base = root.path().join("backups");
        assert!(saves_in_dir(&data, true, Some(&base)).is_err());
        let file = data.join("12345678/saves/0");
        write_file(&file, b"one");
        let initial = collect_save_files(&data).unwrap();
        let (pending, final_path) = stage_backup(&base, 100).unwrap();
        write_file(&pending.join("12345678/saves/0"), b"two");
        assert!(check_snapshot(&data, &initial, &pending).is_err());
        write_file(&file, b"two");
        check_snapshot(&data, &initial, &pending).unwrap();
        write_file(&data.join("12345678/saves/1"), b"new");
        assert!(check_snapshot(&data, &initial, &pending).is_err());
        assert!(!final_path.exists());
        assert_ne!(stage_backup(&base, 100).unwrap().1, final_path);
    }

    #[test]
    fn saves_skips_reparse_point_loop_safely() {
        let root = TempDir::new("reparse");
        let data = root.path().join("data");
        let saves_dir = data.join("11111111").join("saves");
        let backup_copy = root.path().join("backup-copy");
        let backup_verify = root.path().join("backup-verify");
        write_file(&saves_dir.join("real.sav"), b"real");

        let link_path = saves_dir.join("loop_to_parent");
        let created_link = {
            #[cfg(windows)]
            {
                let status = std::process::Command::new("cmd")
                    .args(["/C", "mklink", "/J"])
                    .arg(&link_path)
                    .arg(&data)
                    .output();
                match status {
                    Ok(out) if out.status.success() => true,
                    _ => std::os::windows::fs::symlink_dir(&data, &link_path).is_ok(),
                }
            }
            #[cfg(unix)]
            {
                std::os::unix::fs::symlink(&data, &link_path).is_ok()
            }
        };
        assert!(created_link, "link creation denied: cannot verify reparse protection");

        let meta = std::fs::symlink_metadata(&link_path).expect("link metadata");
        assert!(is_reparse_or_symlink(&meta), "expected link to be detected as reparse/symlink");

        // Non-verify backup skips the loop without recursing or copying the target.
        let copy_res = saves_in_dir(&data, false, Some(&backup_copy));
        let root_res = saves_in_dir(&link_path, false, Some(&backup_verify));
        let changed = copy_save_file(&data, Path::new("11111111/saves/loop_to_parent/11111111/saves/real.sav"), &root.path().join("unexpected"));
        // Verify fails cleanly on the skipped reparse point without looping or creating backup.
        let verify_res = saves_in_dir(&data, true, Some(&backup_verify));

        // Always unlink before asserting so TempDir never encounters the loop.
        let _ = std::fs::remove_dir(&link_path);
        #[cfg(unix)]
        let _ = std::fs::remove_file(&link_path);

        assert!(root_res.is_err());
        assert!(changed.is_err());
        copy_res.expect("backup without verify should succeed while skipping reparse point");
        let dest = single_backup_dir(&backup_copy);
        assert_eq!(std::fs::read(dest.join("11111111").join("saves").join("real.sav")).unwrap(), b"real");
        assert!(!dest.join("11111111").join("saves").join("loop_to_parent").exists());

        assert!(verify_res.is_err(), "verify should flag skipped reparse point");
        assert!(!backup_verify.exists(), "verify failure must not create backup dir");
    }

    #[test]
    fn doctor_exit_result_reflects_required_status() {
        assert!(doctor_exit_result(true).is_ok());
        assert!(doctor_exit_result(false).is_err());
    }

    #[test]
    fn shader_replace_available_checks_candidates_and_disable_switch() {
        let root = TempDir::new("shader-replace");
        let bin = root.path().join("target").join("release");
        std::fs::create_dir_all(&bin).unwrap();

        // Missing everywhere.
        assert!(!shader_replace_available(&bin, None));
        // Disabled bypass.
        assert!(shader_replace_available(&bin, Some(OsStr::new("0"))));
        assert!(shader_replace_available(&bin, Some(OsStr::new("off"))));
        assert!(shader_replace_available(&bin, Some(OsStr::new(" \"NONE\" "))));
        // Explicit env dir: missing vs present.
        let custom = root.path().join("custom-sr");
        assert!(!shader_replace_available(&bin, Some(custom.as_os_str())));
        std::fs::create_dir_all(&custom).unwrap();
        assert!(shader_replace_available(&bin, Some(custom.as_os_str())));
        assert_eq!(cinder_gpu::shader_replace::usable_count(&custom).unwrap(), 0);
        write_file(&custom.join("0000000000000000.compute.dxil"), b"invalid");
        assert_eq!(cinder_gpu::shader_replace::usable_count(&custom).unwrap(), 0);

        // Empty env falls through to candidate resolution.
        let target_sr = root.path().join("target").join("shader-replace");
        std::fs::create_dir_all(&target_sr).unwrap();
        assert!(shader_replace_available(&bin, Some(OsStr::new(""))));

        // Non-target parent directory does not falsely match one level up.
        let dist_bin = root.path().join("pkg").join("bin");
        std::fs::create_dir_all(&dist_bin).unwrap();
        std::fs::create_dir_all(root.path().join("pkg").join("shader-replace")).unwrap();
        assert!(!shader_replace_available(&dist_bin, None));
        std::fs::create_dir_all(dist_bin.join("shader-replace")).unwrap();
        assert!(shader_replace_available(&dist_bin, None));
    }
}

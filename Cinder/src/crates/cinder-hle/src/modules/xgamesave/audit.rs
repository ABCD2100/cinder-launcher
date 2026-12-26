//! Read-only container inspection, shared by the settings UI and save writer.
//! Never use current(), containers(), or migration for an inspection.
use super::{BLOB_COUNT, MANIFEST, container_dir, parse_manifest, valid_container, version_number};
use std::collections::HashSet;
use std::io::Read;
use std::{
    fs, io,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub container: PathBuf,
    pub version: Option<u64>,
    pub invalid: bool,
    pub conflict: bool,
    pub busy: bool,
    pub interrupted: bool,
    pub legacy: bool,
}

fn bad() -> io::Error {
    io::Error::from(io::ErrorKind::InvalidData)
}
fn plain(p: &Path, dir: bool) -> io::Result<fs::Metadata> {
    let m = fs::symlink_metadata(p)?;
    if m.file_attributes() & 0x400 != 0 || (if dir { !m.is_dir() } else { !m.is_file() }) {
        return Err(bad());
    }
    Ok(m)
}
fn list(dir: &Path) -> io::Result<Vec<PathBuf>> {
    plain(dir, true)?;
    let mut items = fs::read_dir(dir)?
        .map(|e| e.map(|e| e.path()))
        .collect::<io::Result<Vec<_>>>()?;
    items.sort();
    Ok(items)
}

pub(super) fn valid_names(names: &[String]) -> bool {
    let mut seen = HashSet::new();
    names.len() >= 2
        && valid_container(&names[0])
        && !names[1].contains('\0')
        && names[2..]
            .iter()
            .all(|s| !s.is_empty() && !s.contains('\0') && seen.insert(s))
}

fn version(dir: &Path, path: &Path) -> io::Result<bool> {
    plain(path, true)?;
    let manifest = path.join(MANIFEST);
    if plain(&manifest, false)?.len() > 16 * 1024 * 1024 {
        return Err(bad());
    }
    let names = parse_manifest(&fs::read(manifest)?)
        .filter(|n| valid_names(n))
        .ok_or_else(bad)?;
    if !dir
        .file_name()
        .zip(container_dir(Path::new(""), &names[0]).file_name())
        .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
    {
        return Err(bad());
    }
    let count = names.len() - 2;
    let legacy = match plain(&path.join(BLOB_COUNT), false) {
        Ok(m)
            if m.len() == 4 && fs::read(path.join(BLOB_COUNT))? == (count as u32).to_le_bytes() =>
        {
            false
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => true,
        _ => return Err(bad()),
    };
    for i in 0..count {
        let blob = path.join(i.to_string());
        plain(&blob, false)?;
        fs::File::open(blob)?;
    }
    for file in list(path)? {
        let key = file.file_name().unwrap().to_string_lossy();
        if key.bytes().all(|b| b.is_ascii_digit())
            && !key
                .parse::<usize>()
                .is_ok_and(|n| n < count && n.to_string() == key)
        {
            return Err(bad());
        }
    }
    Ok(legacy)
}

fn busy(e: &io::Error) -> bool {
    matches!(e.raw_os_error(), Some(32 | 33 | 5))
}
pub(super) fn inspect(dir: &Path) -> io::Result<Snapshot> {
    let mut s = Snapshot {
        container: dir.to_owned(),
        ..Default::default()
    };
    for path in list(dir)? {
        let key = path.file_name().unwrap().to_string_lossy();
        if let Some(n) = version_number(&key) {
            match version(dir, &path) {
                Ok(legacy) if s.version.is_none_or(|v| n > v) => {
                    s.version = Some(n);
                    s.legacy = legacy;
                }
                Ok(_) => {}
                Err(e) if busy(&e) => s.busy = true,
                Err(_) => s.invalid = true,
            }
        } else if key.strip_suffix(".new").and_then(version_number).is_some() {
            let probe = || -> io::Result<()> {
                plain(&path, true)?;
                let _dir = fs::OpenOptions::new()
                    .read(true)
                    .custom_flags(0x02000000)
                    .open(&path)?;
                for f in list(&path)? {
                    plain(&f, false)?;
                    fs::File::open(f)?;
                }
                Ok(())
            };
            match probe() {
                Err(e) if busy(&e) => s.busy = true,
                _ => s.interrupted = true,
            }
        } else if key.starts_with("conflict-") {
            s.conflict = true;
        } else if key.starts_with('v') && key[1..].bytes().all(|b| b.is_ascii_digit()) {
            s.invalid = true;
        }
    }
    Ok(s)
}

/// Only descend through the named user's service folders. Never create the root.
pub fn scan(root: &Path, user: u64) -> io::Result<Vec<Snapshot>> {
    let mut rows = Vec::new();
    let user = root.join(format!("{user:016X}"));
    for p in [root, user.as_path()] {
        match plain(p, true) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(rows),
            other => {
                other?;
            }
        }
    }
    for config in list(&user)? {
        if fs::symlink_metadata(&config)?.is_file() {
            continue;
        }
        for dir in list(&config)? {
            let key = dir.file_name().unwrap().to_string_lossy();
            if !key.contains('~') || key.ends_with(".gone") || key.ends_with(".lock") {
                continue;
            }
            // Opening an existing sidecar for reading never creates one.
            // An active writer owns even a temporarily idle .new directory.
            let active = fs::File::open(sidecar(&dir)).is_err_and(|e| busy(&e));
            let mut row = inspect(&dir).unwrap_or_else(|e| Snapshot {
                container: dir,
                busy: busy(&e),
                invalid: !busy(&e),
                ..Default::default()
            });
            if active {
                row.busy = true;
                row.interrupted = false;
            }
            rows.push(row);
        }
    }
    Ok(rows)
}

pub fn local() -> io::Result<Vec<Snapshot>> {
    scan(&crate::runtime::title().saves(), super::xuser::XUID)
}

fn sidecar(dir: &Path) -> PathBuf {
    let mut file = dir.as_os_str().to_owned();
    file.push(".lock");
    file.into()
}

/// Share-none, released by the OS even on process death. The sidecar is
/// outside the container, so the same lock also protects deletion by rename.
pub(super) fn writer(dir: &Path) -> io::Result<fs::File> {
    if let Some(p) = dir.parent() {
        fs::create_dir_all(p)?;
        plain(p, true)?;
    }
    if dir.try_exists()? {
        plain(dir, true)?;
    }
    fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .custom_flags(0x00200000)
        .open(sidecar(dir))
}

fn hash_file(path: &Path, hash: &mut blake3::Hasher) -> io::Result<()> {
    let len = plain(path, false)?.len();
    hash.update(&len.to_le_bytes());
    let mut f = fs::File::open(path)?;
    let mut buf = [0; 32 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(())
}

/// Digest files, not just mtimes. This detects same-length in-place edits
/// and changes through hard links as well as a concurrently added version.
pub(super) fn baseline(dir: &Path) -> io::Result<blake3::Hash> {
    let mut h = blake3::Hasher::new();
    if dir.try_exists()? {
        for path in list(dir)? {
            let key = path.file_name().unwrap().to_string_lossy();
            if key.starts_with("conflict-") {
                return Err(bad());
            }
            if version_number(&key).is_none() {
                continue;
            }
            h.update(key.as_bytes()).update(&[0]);
            for file in list(&path)? {
                h.update(file.file_name().unwrap().as_encoded_bytes())
                    .update(&[0]);
                hash_file(&file, &mut h)?;
            }
        }
    }
    Ok(h.finalize())
}

pub(super) fn publish(
    dir: &Path,
    before: blake3::Hash,
    stage: &Path,
    target: &Path,
) -> io::Result<()> {
    if version(dir, stage).is_err() {
        return Err(bad());
    }
    // If the baseline became unreadable we no longer have proof of
    // exclusivity either. Keep the complete candidate, including on a
    // failed final rename after an out-of-band writer won that race.
    let unchanged = baseline(dir).is_ok_and(|digest| digest == before);
    if unchanged && target.try_exists().is_ok_and(|yes| !yes) {
        match fs::rename(stage, target) {
            Ok(()) => return Ok(()),
            Err(e) if target.try_exists().is_ok_and(|yes| !yes) => return Err(e),
            Err(_) => {}
        }
    }
    {
        let conflict = dir.join(format!(
            "conflict-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::rename(stage, conflict).map_err(io::Error::other)?;
        Err(io::Error::other(
            "external save change; both snapshots retained",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Source, commit, manifest};
    use super::*;
    #[test]
    fn read_only_audit_and_conflict_preserve_both_versions() -> io::Result<()> {
        let base = std::env::temp_dir().join(format!(
            "cinder-audit-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let dir = container_dir(&base.join("0000000000000001/default"), "slot");
        let blob = [("a", Source::Data(b"one"))];
        commit(&dir, 1, "slot", "", &blob)?;
        let guard = writer(&dir)?;
        assert!(writer(&dir).is_err());
        assert!(scan(&base, 2)?.is_empty());
        fs::remove_file(dir.join("v1/blobs"))?;
        assert!(scan(&base, 1)?[0].legacy);
        let stage = dir.join("v2.new");
        fs::create_dir(&stage)?;
        fs::write(stage.join("manifest"), manifest("slot", "", &["a"]))?;
        fs::write(stage.join("0"), b"two")?;
        drop(guard);
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(stage.join("0"))?;
        let row = &scan(&base, 1)?[0];
        assert!(row.busy && !row.conflict);
        drop(lock);
        let guard = writer(&dir)?;
        assert!(!scan(&base, 1)?[0].interrupted);
        drop(guard);
        assert!(scan(&base, 1)?[0].interrupted);
        let guard = writer(&dir)?;
        let before = baseline(&dir)?;
        let alias = base.join("link");
        fs::hard_link(dir.join("v1/0"), &alias)?;
        fs::write(alias, b"new")?;
        assert!(publish(&dir, before, &stage, &dir.join("v2")).is_err());
        assert_eq!(fs::read(dir.join("v1/0"))?, b"new");
        let other = list(&dir)?
            .into_iter()
            .find(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("conflict-")
            })
            .unwrap();
        assert_eq!(fs::read(other.join("0"))?, b"two");
        assert!(scan(&base, 1)?[0].conflict);
        fs::create_dir(dir.join("v3"))?;
        for bytes in [
            vec![1],
            manifest("slot", "", &["a", "a"]),
            manifest("slot", "", &["a"]),
        ] {
            fs::write(dir.join("v3/manifest"), bytes)?;
            fs::write(dir.join("v3/blobs"), 3u32.to_le_bytes())?;
            let row = &scan(&base, 1)?[0];
            assert!(row.invalid && row.version == Some(1));
        }
        drop(guard);
        fs::remove_dir_all(base)
    }
}

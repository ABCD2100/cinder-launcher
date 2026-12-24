//! Read-only observations. None of these values authorizes a skip: only the
//! manifest and blob lookup, in the selected device scope, can do that.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::Ordering::Relaxed;

use super::super::blobs;
use super::{HEADER, MANIFEST, MISMATCHED, RECORD, SKIPPED, header_identity};

/// Physical records, including duplicate keys. Neither this count nor a
/// matching header proves that any particular PSO is on disk or usable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ManifestFile {
    pub identity: [u8; 32],
    pub records: u64,
    pub trailing_bytes: u64,
}

/// Inspect an explicit warm-manifest-v1.bin without opening a cache,
/// enumerating adapters, loading replacements or creating directories.
pub fn inspect_manifest(path: &Path) -> io::Result<ManifestFile> {
    let mut file = File::open(path)?;
    let mut header = [0; HEADER];
    file.read_exact(&mut header)?;
    describe_header(&header, file.metadata()?.len())
}

fn describe_header(header: &[u8], len: u64) -> io::Result<ManifestFile> {
    let identity = header_identity(header).ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "invalid warm manifest header")
    })?;
    let size = len
        .checked_sub(HEADER as u64)
        .ok_or(io::ErrorKind::UnexpectedEof)?;
    Ok(ManifestFile {
        identity,
        records: size / RECORD as u64,
        trailing_bytes: size % RECORD as u64,
    })
}

/// Identities captured when the warm pass selected its scoped directory.
/// A mismatch requires re-description, not necessarily a shader or PSO miss.
#[derive(Clone, Copy, Debug)]
pub struct WarmManifest {
    pub identity: [u8; 32],
    pub executable: [u8; 32],
    /// Manifest settings digest, not a per-container translation key.
    pub translation_settings: [u8; 32],
    pub replacements: [u8; 32],
    pub nvidia_driver: Option<u32>,
    pub verify: bool,
    pub loaded_entries: usize,
    /// matched, missing, incompatible (including invalid header), or unreadable.
    pub status: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub struct CacheSummary {
    /// Host family and capacity for display only. No extra partition by VRAM.
    pub gpu_family: &'static str,
    pub vram_bytes: Option<u64>,
    pub wave32: Option<bool>,
    pub view_heap_limit: Option<u32>,
    /// Native Windows identity only. Missing fields never enable disk reuse.
    pub adapter: Option<[u8; 32]>,
    pub driver: Option<u64>,
    pub pix: Option<bool>,
    /// Source prefix of the DXIL key, excluding settings and scoped rules.
    pub translator_sources: [u8; 32],
    pub replacement_folder: Option<[u8; 32]>,
    pub replacement_count: Option<usize>,
    pub manifest: Option<WarmManifest>,
    pub shader_hits: u64,
    pub shader_misses: u64,
    pub blob_loaded: u64,
    pub made_without_blob: u64,
    pub blob_skipped: u64,
    /// Subset of blob_skipped.
    pub manifest_skipped: u64,
    pub manifest_mismatched: u64,
    pub blob_absent: u64,
    pub blob_damaged: u64,
    pub blob_refused: u64,
}

fn translator_sources() -> [u8; 32] {
    static SOURCES: OnceLock<[u8; 32]> = OnceLock::new();
    *SOURCES.get_or_init(|| {
        let mut hash = blake3::Hasher::new();
        for src in cinder_shader::sources()
            .iter()
            .copied()
            .chain([include_str!("../../shader_cache.rs")])
        {
            hash.update(&(src.len() as u64).to_le_bytes());
            hash.update(src.as_bytes());
        }
        *hash.finalize().as_bytes()
    })
}

/// Process counters are sampled independently. Safe before device creation:
/// unknown identities stay absent, and no cache or host is initialized.
pub fn snapshot() -> CacheSummary {
    use cinder_shader::emit;
    let host = crate::host::host_if_initialized();
    let gpu_family = match host {
        None => "unknown",
        Some(h) if h.is_nvidia_blackwell() => "nvidia-blackwell",
        Some(_) if emit::host_nvidia() => "nvidia",
        Some(h) if h.is_rdna2() => "amd-rdna2",
        Some(h) if h.is_rdna3() => "amd-rdna3",
        Some(h) if h.is_rdna4() => "amd-rdna4",
        Some(_) if emit::host_is_amd() => "amd",
        Some(_) => "other",
    };
    let native = blobs::windows_identity();
    let (replacement_folder, replacement_count) = crate::shader_replace::pack_summary();
    let (shader_hits, shader_misses) = crate::shader_cache::counts();
    let misses = blobs::cache_summary();
    CacheSummary {
        gpu_family,
        vram_bytes: host.map(|h| h.adapter_memory()).filter(|&bytes| bytes != 0),
        wave32: host.map(|_| emit::host_uses_wave32()),
        view_heap_limit: host.map(|_| emit::view_heap_limit()),
        adapter: native.map(|id| id.adapter),
        driver: native.map(|id| id.driver),
        pix: native.map(|id| id.pix),
        translator_sources: translator_sources(),
        replacement_folder,
        replacement_count,
        manifest: MANIFEST.get().map(|loaded| loaded.summary),
        shader_hits,
        shader_misses,
        blob_loaded: blobs::LOADED.load(Relaxed),
        made_without_blob: blobs::MADE.load(Relaxed),
        blob_skipped: blobs::PASSED_OVER.load(Relaxed),
        manifest_skipped: SKIPPED.load(Relaxed),
        manifest_mismatched: MISMATCHED.load(Relaxed),
        blob_absent: misses.no_entry,
        blob_damaged: misses.damaged,
        blob_refused: misses.refused,
    }
}

pub(super) fn log_identity(warm: &WarmManifest) {
    let s = snapshot();
    let hex = blake3::Hash::from_bytes;
    tracing::info!(
        gpu_family = s.gpu_family,
        vram_bytes = ?s.vram_bytes,
        wave32 = ?s.wave32,
        view_heap_limit = ?s.view_heap_limit,
        adapter = ?s.adapter.map(hex),
        driver = ?s.driver,
        pix = ?s.pix,
        translator_sources = %hex(s.translator_sources),
        translation_settings = %hex(warm.translation_settings),
        replacements = %hex(warm.replacements),
        manifest = %hex(warm.identity),
        status = warm.status,
        entries = warm.loaded_entries,
        "shader cache identity"
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shader_replace::cache_summary;

    #[test]
    fn inspection_only_reports_physical_records_and_does_not_repair_the_file() {
        let path =
            std::env::temp_dir().join(format!("cinder-manifest-inspect-{}", std::process::id()));
        let mut file = File::create_new(&path).unwrap();
        use std::io::Write;
        let mut bytes =
            super::super::encode(&[7; 32], vec![([1; 16], [2; 16]), ([1; 16], [3; 16])]);
        bytes.extend_from_slice(&[9; 11]);
        file.write_all(&bytes).unwrap();
        drop(file);
        let observed = cache_summary::inspect_manifest(&path);
        let after = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            observed.unwrap(),
            ManifestFile {
                identity: [7; 32],
                records: 2,
                trailing_bytes: 11
            }
        );
        assert_eq!(after, bytes);
        assert_eq!(super::super::decode(&bytes, &[7; 32]).unwrap().len(), 1);
        assert!(super::super::decode(&bytes, &[8; 32]).is_none());
        assert_eq!(
            inspect_manifest(&path).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert!(!path.exists());
    }

    #[test]
    fn bad_magic_or_short_header_is_never_a_valid_identity() {
        let mut header = super::super::encode(&[0; 32], vec![]);
        assert_eq!(describe_header(&header, HEADER as u64).unwrap().records, 0);
        assert!(describe_header(&header[..HEADER - 1], HEADER as u64).is_err());
        assert!(describe_header(&header, 0).is_err());
        header[0] ^= 1;
        assert!(describe_header(&header, u64::MAX).is_err());
    }

    #[test]
    fn snapshots_share_the_embedded_source_digest() {
        let first = cache_summary::snapshot();
        assert_ne!(first.translator_sources, [0; 32]);
        assert_eq!(
            first.translator_sources,
            cache_summary::snapshot().translator_sources
        );
        assert_eq!(first.adapter.is_some(), first.driver.is_some());
        assert_eq!(first.adapter.is_some(), first.pix.is_some());
    }
}

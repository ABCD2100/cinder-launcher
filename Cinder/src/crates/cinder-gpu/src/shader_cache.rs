//! Translated shaders kept on disk (decision 0003): under the configured
//! cache folder, keyed by the container's content, by the translator
//! that translated it (the BLAKE3 of its sources and settings, [`build`]),
//! and by the rules by hash that apply to the container's program
//! (`cinder_shader::emit::rules_for`), so a changed translator never serves
//! an old translation, one that did not change keeps its translations
//! through a rebuild, and a rule by hash edited, added or removed translates
//! again only the programs it applies to. Entries go through
//! `cinder-pipeline`'s content-addressed cache, which writes them
//! atomically; an entry that does not read back is translated again.
//!
//! The entry is our own encoding of [`HostShader`]: a field added to it
//! must be added to `encode` and `decode` too (entries of older builds
//! are ignored anyway).

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use cinder_pipeline::{Cache, Converter};
use cinder_shader::emit::{HostShader, StaticSampler, UserData};
use cinder_shader::resource::RootIndexedView;
use cinder_shader::{HwStage, RootType};

static CACHE: OnceLock<Cache> = OnceLock::new();
static HITS: AtomicU64 = AtomicU64::new(0);
static MISSES: AtomicU64 = AtomicU64::new(0);

/// Keeps translated shaders in `dir` from now on.
pub fn use_shader_cache(dir: PathBuf) {
    match Cache::open(dir) {
        Ok(cache) => {
            let _ = CACHE.set(cache);
        }
        Err(e) => tracing::warn!(error = %e, "shader cache: cannot be opened, every shader is translated afresh"),
    }
}

/// Shaders found in the cache and translated since the start.
pub(crate) fn counts() -> (u64, u64) {
    (HITS.load(Ordering::Relaxed), MISSES.load(Ordering::Relaxed))
}

/// What identifies this translator: the BLAKE3 of its sources
/// (`cinder_shader::sources`: the rules by hash are not among them, each
/// program's key takes its own, [`cached`]), of this file (the entries' encoding), of
/// and of the translation settings it runs with (the loop limit, the view heap's null slot and the
/// end of the title's slots there, the clean-up passes, and every
/// `CINDER_` switch a translation reads, `cinder_shader::SWITCHES`).
/// Hash every effective translation setting and switch into `hash`, shared by
/// [`build`] and `pipeline::manifest::translation_settings_for` so both keys
/// stay byte-for-byte identical.
pub(crate) fn hash_translation_settings(hash: &mut blake3::Hasher, float_bits: u32) {
    hash.update(&cinder_shader::emit::loop_limit().to_le_bytes());
    // So are the view heap's null slot (it differs by host GPU) and the
    // null slot that ends the title's slots there (it follows from the
    // host's own regions, `descriptor/host.rs`): a translation cached
    // with another clamp must not be served.
    crate::descriptor::host::probe_view_limit();
    hash.update(&cinder_shader::emit::view_heap_limit().to_le_bytes());
    hash.update(&cinder_shader::emit::view_title_limit().to_le_bytes());
    // And whether the host runs waves of 32 (wave64 programs are made
    // for them then), whether AMD BVH atomic fences are active, and the
    // switches whose default differs under Wine (`CINDER_LOOP_EXIT`,
    // `CINDER_JOIN_EDGES`): their names in `SWITCHES` below see only what
    // the environment says. And the NVIDIA float forms (`CINDER_HOST_FLOAT`),
    // which are 0 on any other host.
    hash.update(&[
        u8::from(cinder_shader::emit::host_uses_wave32()),
        u8::from(cinder_shader::emit::host_is_amd()),
        u8::from(cinder_shader::emit::host_is_rdna2()),
        u8::from(cinder_shader::emit::host_is_rdna3()),
        u8::from(cinder_shader::emit::mesh_outputs_once()),
        u8::from(cinder_shader::emit::row_groups()),
        u8::from(cinder_shader::emit::coalesce_raw_stores()),
        u8::from(cinder_shader::emit::amd_plain_branches()),
        cinder_shader::emit::amd_fast_fp_mode(),
        u8::from(cinder_shader::emit::bare_high_halves()),
        u8::from(cinder_shader::emit::rdna3_rez_depth()),
        u8::from(cinder_shader::emit::bound_cbv_rows()),
        u8::from(cinder_shader::emit::native_f16()),
        u8::from(cinder_shader::emit::host_f32tof16()),
        u8::from(cinder_shader::emit::bvh_fences_enabled()),
        u8::from(cinder_shader::emit::heap_first_lane_enabled()),
        u8::from(cinder_shader::emit::coherent_views_enabled()),
        u8::from(cinder_shader::emit::loop_exit()),
        u8::from(cinder_shader::emit::join_edges()),
        u8::from(cinder_shader::emit::early_depth_recover()),
        u8::from(cinder_shader::emit::wave_uniform_opt()),
    ]);
    hash.update(&float_bits.to_le_bytes());
    // And whether the host is NVIDIA's, whose graphics stages read user
    // data at rows the driver cannot know (`cinder_shader::emit::USER_ZERO`).
    hash.update(&[u8::from(cinder_shader::emit::host_nvidia())]);
    // So are the switches a translation reads: without them here a
    // run with a translator switch set is served the translations an
    // earlier run of the same executable cached with the switch unset.
    hash_translation_switches(hash, cinder_shader::emit::user_data_layout(), |name| {
        std::env::var_os(name)
    });
    // And `CINDER_NO_LIVE_QUADS` as it comes out on this host, an AMD card's default
    // included (the host device is made by now, as for the fences above): nothing when
    // it takes no program, so the keys of other hosts stay as they were.
    if let Some(value) = cinder_shader::emit::no_live_quads_key() {
        hash.update(b"CINDER_NO_LIVE_QUADS=");
        hash.update(value.as_bytes());
        hash.update(&[0]);
    }
    // Prefix-tag `CINDER_HOST_MAX_WAVE` so `None` vs `Some` never collide.
    hash.update(b"CINDER_HOST_MAX_WAVE=");
    match std::env::var_os("CINDER_HOST_MAX_WAVE") {
        Some(value) => {
            let bytes = value.as_encoded_bytes();
            hash.update(&[1]);
            hash.update(&(bytes.len() as u64).to_le_bytes());
            hash.update(bytes);
        }
        None => {
            hash.update(&[0]);
        }
    }
    // And which clean-up passes ran over the translated code.
    hash.update(&cinder_shader::emit::shader_opt().to_le_bytes());
}

#[cfg(test)]
pub(crate) fn test_build_identity() -> [u8; 32] {
    *build()
}

fn build() -> &'static [u8; 32] {
    static BUILD: OnceLock<[u8; 32]> = OnceLock::new();
    BUILD.get_or_init(|| {
        let limit = cinder_shader::emit::loop_limit();
        if limit != cinder_shader::emit::DEFAULT_LOOP_LIMIT {
            tracing::info!(
                limit,
                "CINDER_SHADER_LOOP_LIMIT: translated loops stop sooner"
            );
        }
        let mut hash = blake3::Hasher::new();
        for source in cinder_shader::sources().iter().copied().chain([include_str!("shader_cache.rs")]) {
            hash.update(&(source.len() as u64).to_le_bytes());
            hash.update(source.as_bytes());
        }
        hash_translation_settings(&mut hash, cinder_shader::emit::host_float_bits());
        *hash.finalize().as_bytes()
    })
}

// Hash the process layout, even when a replacement is the first translation.
// The layout switches are keyed by their effective values, never by spelling.
fn hash_translation_switches(
    hash: &mut blake3::Hasher,
    (dense, words): (bool, bool),
    mut read: impl FnMut(&str) -> Option<std::ffi::OsString>,
) {
    for &name in cinder_shader::SWITCHES {
        // These are already keyed by their effective decisions.
        if matches!(name, "CINDER_USER_DATA_DENSE" | "CINDER_USER_TABLE_WORDS" | "CINDER_BARE_HIGH_HALVES"
            | "CINDER_RDNA3_REZ_DEPTH") {
            continue;
        }
        if matches!(name, "CINDER_MESH_ONCE" | "CINDER_ROW_GROUPS" | "CINDER_COALESCE_RAW_STORES") {
            if cinder_core::switch::asked_in(name, read(name).as_deref()) == Some(true) {
                hash.update(name.as_bytes());
                hash.update(b"=1\0");
            }
            continue;
        }
        if matches!(name, "CINDER_GATHER_ADDRESS" | "CINDER_CHROMATIC_ABERRATION") {
            if !cinder_shader::emit::default_on_translation(name, read(name).as_deref()) {
                hash.update(name.as_bytes());
                hash.update(b"=0\0");
            }
            continue;
        }
        if name == "CINDER_PLACE_VALUES" {
            if cinder_shader::emit::placement_requested(read(name).as_deref()) {
                hash.update(b"CINDER_PLACE_VALUES=1\0");
            }
            continue;
        }
        hash.update(name.as_bytes());
        hash.update(b"=");
        if let Some(value) = read(name) {
            hash.update(value.as_encoded_bytes());
        }
        hash.update(&[0]);
    }
    if dense {
        hash.update(b"CINDER_USER_DATA_DENSE=1\0");
        if words {
            hash.update(b"CINDER_USER_TABLE_WORDS=1\0");
        }
    }
}

/// The translation of a console shader container, from the cache when
/// there is one.
pub(crate) fn host_shader(container: &[u8]) -> Result<HostShader, String> {
    let translate = |c: &[u8]| cinder_shader::emit::translate(c).map_err(|e| e.to_string());
    translation(container, "shader.dxil", translate)
}

/// The quad mask variant of a pixel program's translation
/// (`cinder_shader::emit::translate_quad_masked`), from the cache when there
/// is one: an entry of its own, beside the program's translation.
pub(crate) fn host_shader_quad_masked(container: &[u8]) -> Result<HostShader, String> {
    let translate = |c: &[u8]| cinder_shader::emit::translate_quad_masked(c).map_err(|e| e.to_string());
    translation(container, "shader-quad-mask.dxil", translate)
}

/// The translation of a program whose code is replaced by our own
/// (`crate::shader_replace`), with its user data at the console layout's
/// places (`cinder_shader::emit::with_console_layout`), from the cache when
/// there is one: an entry of its own, so the dense translation of the same
/// container is never taken for it. Needed only while the dense layout is on
/// (`CINDER_USER_DATA_DENSE`); otherwise this is the program's translation.
pub(crate) fn host_shader_console_layout(container: &[u8]) -> Result<HostShader, String> {
    use cinder_shader::emit;
    if !emit::user_data_dense() {
        return host_shader(container);
    }
    emit::with_console_layout(|| {
        translation(container, "shader-console-layout.dxil", |c| {
            emit::translate(c).map_err(|e| e.to_string())
        })
    })
}

fn translation(
    container: &[u8],
    id: &'static str,
    translate: impl Fn(&[u8]) -> Result<HostShader, String> + Send + Sync,
) -> Result<HostShader, String> {
    match CACHE.get() {
        Some(cache) => cached(
            cache,
            id,
            build(),
            cinder_shader::emit::host_uses_wave32(),
            cinder_shader::emit::differs_by_diagnostics(container),
            &cinder_shader::emit::rules_for(container),
            container,
            translate,
        ),
        None => translate(container),
    }
}

/// The cache entry's converter: the build, host wave mode, diagnostics mark,
/// rules and container in ([`KEYED`] bytes before the container), the encoded
/// translation out. `ran` tells a miss from a hit.
struct Translate<F> {
    /// The converter's name: the translation or its quad mask variant.
    id: &'static str,
    translate: F,
    ran: AtomicBool,
}

impl<F: Fn(&[u8]) -> Result<HostShader, String> + Send + Sync> Converter for Translate<F> {
    fn id(&self) -> &'static str {
        self.id
    }
    fn version(&self) -> u32 {
        // Version 1 did not distinguish translations made for 32-lane hosts.
        2
    }
    fn convert(&self, input: &[u8]) -> anyhow::Result<Vec<u8>> {
        self.ran.store(true, Ordering::Relaxed);
        let shader = (self.translate)(&input[KEYED..]).map_err(anyhow::Error::msg)?;
        let _zone = cinder_tracy::zone!("shader cache: encode");
        Ok(encode(&shader))
    }
}

/// The key's bytes before the container: the build, the host wave mode, the
/// diagnostics mark and the rules.
const KEYED: usize = 32 + 1 + 1 + 32;

/// `diagnostics`: whether this build's translation of the container is one a
/// build without the diagnostics feature does not make
/// (`cinder_shader::emit::differs_by_diagnostics`). Only those entries are
/// kept apart: every other translation is the same in both builds, which
/// share them. `rules`: the digest of the rules by hash that apply to the
/// container's program (`cinder_shader::emit::rules_for`).
fn cached(
    cache: &Cache,
    id: &'static str,
    build: &[u8; 32],
    wave32: bool,
    diagnostics: bool,
    rules: &[u8; 32],
    container: &[u8],
    translate: impl Fn(&[u8]) -> Result<HostShader, String> + Send + Sync,
) -> Result<HostShader, String> {
    let input = [&build[..], &[u8::from(wave32)], &[u8::from(diagnostics)], &rules[..], container].concat();
    debug_assert_eq!(input.len(), KEYED + container.len());
    let converter = Translate {
        id,
        translate,
        ran: AtomicBool::new(false),
    };
    for _ in 0..2 {
        let (path, bytes) = cache
            .checked_bytes(&converter, &input)
            .map_err(|e| format!("{e:#}"))?;
        let read = {
            let _zone = cinder_tracy::zone!("shader cache: read");
            bytes.and_then(|b| decode(&b))
        };
        if let Some(shader) = read {
            let (counter, what) = if converter.ran.load(Ordering::Relaxed) {
                (&MISSES, "translated and cached")
            } else {
                (&HITS, "from the cache")
            };
            counter.fetch_add(1, Ordering::Relaxed);
            tracing::trace!(path = %path.display(), "shader cache: {what}");
            return Ok(shader);
        }
        tracing::debug!(path = %path.display(), "shader cache: entry unreadable, translated again");
        let _ = std::fs::remove_file(&path);
    }
    MISSES.fetch_add(1, Ordering::Relaxed);
    (converter.translate)(container)
}

const MAGIC: &[u8; 4] = b"VSH1";
const STAGES: [HwStage; 8] = [
    HwStage::Ls,
    HwStage::Hs,
    HwStage::Es,
    HwStage::Gs,
    HwStage::Vs,
    HwStage::Ps,
    HwStage::Ms,
    HwStage::Cs,
];

fn root_code(r: RootType) -> u32 {
    match r {
        RootType::Constants => 0,
        RootType::Descriptor => 1,
        RootType::Table => 2,
        RootType::ImmediateSampler => 3,
        RootType::ResourceHeap => 4,
        RootType::SamplerHeap => 5,
        RootType::Other(x) => 6 + x,
    }
}

fn root_type(code: u32) -> RootType {
    match code {
        0 => RootType::Constants,
        1 => RootType::Descriptor,
        2 => RootType::Table,
        3 => RootType::ImmediateSampler,
        4 => RootType::ResourceHeap,
        5 => RootType::SamplerHeap,
        x => RootType::Other(x - 6),
    }
}

/// Little-endian words and length-prefixed lists.
fn encode(s: &HostShader) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    let word = |out: &mut Vec<u8>, v: u32| out.extend(v.to_le_bytes());
    let stage = STAGES.iter().position(|&x| x == s.stage).unwrap_or(0) as u32;
    word(&mut out, stage);
    word(&mut out, s.dxil.len() as u32);
    out.extend(&s.dxil);
    word(&mut out, s.user_data.len() as u32);
    for u in &s.user_data {
        for v in [u.index, u32::from(u.slot), root_code(u.root), u.dword] {
            word(&mut out, v);
        }
    }
    word(&mut out, s.samplers.len() as u32);
    for sampler in &s.samplers {
        for &v in sampler {
            word(&mut out, v);
        }
    }
    word(&mut out, s.static_samplers.len() as u32);
    for t in &s.static_samplers {
        let [u, v, w] = t.address;
        let words = [
            t.filter,
            u,
            v,
            w,
            t.mip_lod_bias.to_bits(),
            t.max_anisotropy,
            t.comparison,
            t.border,
            t.min_lod.to_bits(),
            t.max_lod.to_bits(),
        ];
        for v in words {
            word(&mut out, v);
        }
    }
    for slots in [&s.root_cbvs, &s.root_srvs, &s.root_uavs] {
        word(&mut out, slots.len() as u32);
        out.extend(slots);
    }
    word(&mut out, s.root_indexed_views.len() as u32);
    for view in &s.root_indexed_views {
        for value in [
            u32::from(view.table_slot),
            u32::from(view.constant_slot),
            view.constant_dword,
            view.byte_offset,
            u32::from(view.shift),
        ] {
            word(&mut out, value);
        }
    }
    word(&mut out, s.half_views.len() as u32);
    for &(slot, dword) in &s.half_views {
        word(&mut out, u32::from(slot));
        word(&mut out, dword);
    }
    word(&mut out, s.half_accesses);
    for n in s.lds_meetings {
        word(&mut out, n);
    }
    word(&mut out, s.constant_reads.len() as u32);
    for &(slot, dword, end, computed) in &s.constant_reads {
        for value in [u32::from(slot), dword, end, computed] {
            word(&mut out, value);
        }
    }
    word(&mut out, s.slot_views.len() as u32);
    for &(slot, entry) in &s.slot_views {
        word(&mut out, u32::from(slot));
        word(&mut out, entry);
    }
    out
}

fn decode(bytes: &[u8]) -> Option<HostShader> {
    struct Reader<'a>(&'a [u8]);
    impl<'a> Reader<'a> {
        fn take(&mut self, n: usize) -> Option<&'a [u8]> {
            let (head, rest) = self.0.split_at_checked(n)?;
            self.0 = rest;
            Some(head)
        }
        fn word(&mut self) -> Option<u32> {
            Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
        }
        fn list(&mut self) -> Option<Vec<u8>> {
            let n = self.word()? as usize;
            Some(self.take(n)?.to_vec())
        }
    }
    let mut r = Reader(bytes);
    if r.take(4)? != MAGIC {
        return None;
    }
    let stage = *STAGES.get(r.word()? as usize)?;
    let dxil = r.list()?;
    let n = r.word()? as usize;
    let mut user_data = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        user_data.push(UserData {
            index: r.word()?,
            slot: u8::try_from(r.word()?).ok()?,
            root: root_type(r.word()?),
            dword: r.word()?,
        });
    }
    let n = r.word()? as usize;
    let mut samplers = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        samplers.push([r.word()?, r.word()?, r.word()?, r.word()?]);
    }
    let n = r.word()? as usize;
    let mut static_samplers = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        static_samplers.push(StaticSampler {
            filter: r.word()?,
            address: [r.word()?, r.word()?, r.word()?],
            mip_lod_bias: f32::from_bits(r.word()?),
            max_anisotropy: r.word()?,
            comparison: r.word()?,
            border: r.word()?,
            min_lod: f32::from_bits(r.word()?),
            max_lod: f32::from_bits(r.word()?),
        });
    }
    let root_cbvs = r.list()?;
    let root_srvs = r.list()?;
    let root_uavs = r.list()?;
    let n = r.word()? as usize;
    let mut root_indexed_views = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        root_indexed_views.push(RootIndexedView {
            table_slot: u8::try_from(r.word()?).ok()?,
            constant_slot: u8::try_from(r.word()?).ok()?,
            constant_dword: r.word()?,
            byte_offset: r.word()?,
            shift: u8::try_from(r.word()?).ok().filter(|&s| s < 32)?,
        });
    }
    let n = r.word()? as usize;
    let mut half_views = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        half_views.push((u8::try_from(r.word()?).ok()?, r.word()?));
    }
    let half_accesses = r.word()?;
    let lds_meetings = [r.word()?, r.word()?];
    let n = r.word()? as usize;
    let mut constant_reads = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        constant_reads.push((u8::try_from(r.word()?).ok()?, r.word()?, r.word()?, r.word()?));
    }
    let n = r.word()? as usize;
    let mut slot_views = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        slot_views.push((u8::try_from(r.word()?).ok()?, r.word()?));
    }
    r.0.is_empty().then_some(HostShader {
        stage,
        dxil,
        user_data,
        samplers,
        static_samplers,
        root_cbvs,
        root_srvs,
        root_uavs,
        root_indexed_views,
        half_views,
        half_accesses,
        lds_meetings,
        constant_reads,
        slot_views,
    })
}

#[cfg(test)]
#[path = "../../cinder-shader/tests/page_boundaries/dispatch.rs"]
mod page_boundary;

#[cfg(test)]
#[test]
#[ignore = "requires D3D12 with shader model 6.6"]
fn page_boundary_shader_cache_replays_dispatch() {
    use cinder_shader::emit::{self, host::Host};

    let host = Host::new().expect("D3D12 host");
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("cinder-shader-boundary-{}-{unique}", std::process::id()));
    let cache = Cache::open(&dir).expect("create empty shader cache");
    let lookup = |cache: &Cache, container: &[u8], translate: fn(&[u8]) -> Result<HostShader, String>| {
        let build = build();
        cached(
            cache,
            "shader.dxil",
            build,
            emit::host_uses_wave32(),
            emit::differs_by_diagnostics(container),
            &emit::rules_for(container),
            container,
            translate,
        )
        .expect("load shader translation")
    };

    let before = counts();
    page_boundary::resident_boundary_load(&host, |container| {
        lookup(&cache, container, |bytes| emit::translate(bytes).map_err(|e| e.to_string()))
    });
    assert_eq!(counts(), (before.0, before.1 + 1), "cold dispatch must translate");

    let cache = Cache::open(&dir).expect("reopen populated shader cache");
    page_boundary::resident_boundary_load(&host, |container| {
        lookup(&cache, container, |_| panic!("disk cache did not serve the translation"))
    });
    assert_eq!(counts(), (before.0 + 1, before.1 + 1), "warm dispatch must load from disk");
    std::fs::remove_dir_all(dir).expect("remove test shader cache");
}

#[cfg(test)]
#[test]
fn scoped_rules_invalidation_preserves_unaffected_cache_entries() {
    use std::sync::atomic::AtomicUsize;

    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("cinder-shader-scoped-{}-{unique}", std::process::id()));
    let cache = Cache::open(&dir).expect("open scoped cache");

    let stub = |tag: u8| -> HostShader {
        HostShader {
            stage: HwStage::Cs,
            dxil: vec![0x44, 0x58, 0x42, 0x43, tag],
            user_data: Vec::new(),
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: Vec::new(),
            root_srvs: Vec::new(),
            root_uavs: Vec::new(),
            root_indexed_views: Vec::new(),
            half_views: Vec::new(),
            half_accesses: 0,
            lds_meetings: [0, 0],
            constant_reads: Vec::new(),
            slot_views: Vec::new(),
        }
    };

    let build_digest = [0xAAu8; 32];
    let containers: [&[u8]; 4] = [
        b"bucket-rayquery",
        b"bucket-alike",
        b"bucket-own-bits",
        b"bucket-plain",
    ];
    let base_rules: [[u8; 32]; 4] = [[1u8; 32], [2u8; 32], [3u8; 32], [0u8; 32]];

    let run_pass = |rules: &[[u8; 32]; 4]| -> usize {
        let misses = AtomicUsize::new(0);
        for (i, &c) in containers.iter().enumerate() {
            let tag = i as u8;
            let got = cached(&cache, "shader.dxil", &build_digest, true, false, &rules[i], c, |_| {
                misses.fetch_add(1, Ordering::Relaxed);
                Ok(stub(tag))
            })
            .expect("cached lookup");
            assert_eq!(got.dxil, vec![0x44, 0x58, 0x42, 0x43, tag]);
        }
        misses.load(Ordering::Relaxed)
    };

    // Cold pass: all 4 entries miss.
    assert_eq!(run_pass(&base_rules), 4);
    // Warm pass: all 4 hit on disk.
    assert_eq!(run_pass(&base_rules), 0);

    // Independent change in each scoped bucket invalidates only that 1 entry; 3 remain warm.
    for bucket in 0..3 {
        let mut mutated = base_rules;
        mutated[bucket][0] ^= 0xFF;
        assert_eq!(run_pass(&mutated), 1, "bucket {bucket} flip must miss exactly 1 entry");
        // Immediate replay with the mutated rules is 100% warm again.
        assert_eq!(run_pass(&mutated), 0);
    }

    // Aux-only edit leaves both `build_digest` and `rules` unchanged: 0 misses.
    assert_eq!(run_pass(&base_rules), 0);
    std::fs::remove_dir_all(dir).expect("remove test scoped cache");
}

#[cfg(test)]
mod layout_tests {
    use super::hash_translation_switches;
    use cinder_shader::emit;
    use std::ffi::OsStr;

    fn digest(layout: (bool, bool)) -> blake3::Hash {
        let mut hash = blake3::Hasher::new();
        hash_translation_switches(&mut hash, layout, |name| {
            assert!(!matches!(name, "CINDER_USER_DATA_DENSE" | "CINDER_USER_TABLE_WORDS"));
            None
        });
        hash.finalize()
    }

    #[test]
    fn place_values_key_normalizes_requested_switch_and_ignores_foreign_alias() {
        let key = |setting: Option<&str>, alias: Option<&str>| {
            let mut hash = blake3::Hasher::new();
            hash_translation_switches(&mut hash, (false, false), |name| match name {
                "CINDER_PLACE_VALUES" => setting.map(Into::into),
                "LARP_PLACE_VALUES" => alias.map(Into::into),
                _ => None,
            });
            hash.finalize()
        };
        let a = key(None, None);
        let b = key(Some("1"), None);
        assert_ne!(a, b);
        for off in ["0", "off", " false ", "", "invalid"] {
            assert_eq!(key(Some(off), Some("1")), a);
        }
        assert_eq!(key(None, Some("1")), a);
        assert_eq!(key(Some(" YES "), Some("0")), b);
        assert_eq!(key(Some("0"), None), a);
    }

    #[cfg(windows)]
    #[test]
    fn high_half_policy_changes_build_and_shared_warm_settings_on_radeon() {
        const CHILD: &str = "TEST_CINDER_HIGH_HALF_KEY";
        const SWITCH: &str = "CINDER_BARE_HIGH_HALVES";
        if let Ok(amd) = std::env::var(CHILD) {
            emit::set_host_amd(amd == "1");
            let mut hash = blake3::Hasher::new();
            super::hash_translation_settings(&mut hash, emit::host_float_bits());
            println!("high-half {} {} {}", emit::bare_high_halves(), hash.finalize(),
                blake3::Hash::from_bytes(super::test_build_identity()));
            return;
        }
        assert!(cinder_shader::SWITCHES.contains(&SWITCH));
        let run = |amd: bool, value: Option<&str>| {
            let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
            cmd.args(["high_half_policy_changes_build", "--nocapture"]).env(CHILD, if amd { "1" } else { "0" });
            cmd.env_remove(SWITCH);
            if let Some(value) = value { cmd.env(SWITCH, value); }
            let output = cmd.output().unwrap();
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            let log = String::from_utf8(output.stdout).unwrap();
            let line = log.lines().find_map(|l| l.strip_prefix("high-half ")).unwrap();
            line.split_whitespace().map(str::to_owned).collect::<Vec<_>>()
        };
        let default = run(true, None);
        assert_eq!(default, run(true, Some("on")));
        let off = run(true, Some("0"));
        assert_eq!(off[0], "false");
        assert_eq!(off, run(true, Some("off")));
        assert_eq!(default[0], (!crate::host::on_wine()).to_string());
        if default[0] == "true" {
            assert_ne!(default[1], off[1]);
            assert_ne!(default[2], off[2]);
        } else {
            assert_eq!(default, off); // Wine
        }
        assert_eq!(run(false, None), run(false, Some("1")));
    }

    #[test]
    fn opt_in_translation_passes_key_on_their_decision() {
        let key = |switch: &str, setting: &str| {
            let mut hash = blake3::Hasher::new();
            hash_translation_switches(&mut hash, (false, false), |name| {
                (name == switch).then(|| setting.into())
            });
            hash.finalize()
        };
        let default = digest((false, false));
        let mut enabled = std::collections::HashSet::new();
        for name in ["CINDER_MESH_ONCE", "CINDER_ROW_GROUPS", "CINDER_COALESCE_RAW_STORES"] {
            assert_eq!(default, key(name, "off"));
            assert_eq!(default, key(name, "invalid"));
            assert_ne!(default, key(name, "1"));
            assert_eq!(key(name, "1"), key(name, " YES "));
            assert!(enabled.insert(key(name, "1")));
        }
    }

    fn user_data_layout_digest(dense: Option<&str>, words: Option<&str>) -> blake3::Hash {
        digest(emit::user_data_layout_in(dense.map(OsStr::new), words.map(OsStr::new)))
    }

    #[test]
    fn user_data_layout_switches_key_by_their_answer_not_their_text() {
        let off = user_data_layout_digest(None, None);
        let default = digest((false, false));
        assert_eq!(off, default, "unset keeps the default key");
        // Off however it is spelled, and list words without the dense layout (which make
        // none), keep the default key: the same translations as with both unset.
        for (dense, words) in [
            (Some("0"), None),
            (Some(""), None),
            (None, Some("0")),
            (Some(" OFF "), Some("no")),
            (None, Some("1")),
            (Some("false"), Some("on")),
        ] {
            assert_eq!(user_data_layout_digest(dense, words), off, "{dense:?}, {words:?}");
        }
        // One key for the dense layout alone, however it is spelled.
        let dense = user_data_layout_digest(Some("1"), None);
        assert_ne!(dense, off);
        for (d, w) in [
            (Some("on"), None),
            (Some(" Yes "), Some("0")),
            (Some("TRUE"), Some("")),
            (Some("\"1\""), Some("off")),
            // Cinder's switch parser treats quoted words as unknown (on).
            (Some("\"0\""), Some("false")),
            // Not a switch word: read as on (with a warning), and keyed as on.
            (Some("2"), None),
        ] {
            assert_eq!(user_data_layout_digest(d, w), dense, "{d:?}, {w:?}");
        }
        // And one for the dense layout with list words.
        let words = user_data_layout_digest(Some("1"), Some("1"));
        for other in [off, dense] {
            assert_ne!(words, other);
        }
        for (d, w) in [
            (Some("on"), Some("yes")),
            (Some(" 1"), Some("TRUE ")),
            (Some("\"on\""), Some("\"1\"")),
        ] {
            assert_eq!(user_data_layout_digest(d, w), words, "{d:?}, {w:?}");
        }
    }

    #[test]
    fn list_word_tag_survives_the_cache_codec() {
        let root = cinder_shader::RootType::Other(emit::USER_TABLE_WORD);
        assert_eq!(super::root_type(super::root_code(root)), root);
        assert_ne!(root, cinder_shader::RootType::Other(emit::USER_ZERO));
    }

    #[test]
    fn the_key_records_the_process_layout_inside_a_console_layout_translation() {
        let outside = digest(emit::user_data_layout());
        emit::with_console_layout(|| {
            assert!(!emit::user_data_dense());
            assert_eq!(digest(emit::user_data_layout()), outside);
        });
        assert_eq!(digest((false, true)), digest((false, false)));
    }
}

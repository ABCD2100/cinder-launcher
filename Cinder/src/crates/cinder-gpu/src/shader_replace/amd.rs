//! Optional replacements adapted from VGLALALA/vodka-rdna v1.5.0-pre.4.1,
//! commits 3ee21c2b and 360a5841 (GPL-3.0-or-later). Never insert them
//! into the external pack: a rejected built-in must not mask a disk file.
use super::{File, Path};
use std::sync::{LazyLock, OnceLock};

static WAVES: OnceLock<(u32, u32)> = OnceLock::new();
pub(crate) fn set_wave_range(min: u32, max: u32) {
    let _ = WAVES.set((min, max));
}

#[derive(Clone, Copy, PartialEq)]
enum Family {
    Strand,
    Rdna,
}
struct Program {
    hash: &'static str,
    stage: &'static str,
    family: Family,
    wave: u32,
    divisor: u32,
    code: [&'static [u8]; 2],
    parsed: [OnceLock<Option<File>>; 2],
}

macro_rules! shader {
    ($key:literal,$stage:literal,$family:ident,$wave:literal,$divisor:literal) => {
        Program {
            hash: $key,
            stage: $stage,
            family: Family::$family,
            wave: $wave,
            divisor: $divisor,
            code: [
                include_bytes!(concat!(
                    env!("OUT_DIR"),
                    "/amd-1000000-",
                    $key,
                    ".",
                    $stage,
                    ".dxil"
                )),
                include_bytes!(concat!(
                    env!("OUT_DIR"),
                    "/amd-2097152-",
                    $key,
                    ".",
                    $stage,
                    ".dxil"
                )),
            ],
            parsed: [OnceLock::new(), OnceLock::new()],
        }
    };
}

static PROGRAMS: [Program; 14] = [
    shader!("4115dd63f99a09d7", "compute", Strand, 64, 1),
    shader!("1ea7e2dbf731c8dc", "compute", Strand, 32, 32),
    shader!("4a05640ec16718ad", "compute", Strand, 64, 1),
    shader!("889d32cc4e668148", "compute", Strand, 32, 4),
    shader!("2dc364df5d3278b8", "compute", Rdna, 32, 1),
    shader!("f0c91b4d2578f5bf", "compute", Rdna, 32, 1),
    shader!("940c2635dc1312f4", "compute", Rdna, 32, 1),
    shader!("456f02b52910aabc", "pixel", Rdna, 0, 1),
    shader!("2d0cace65bc05bb2", "pixel", Rdna, 0, 1),
    shader!("e732a8b4bea4c0dd", "vertex", Rdna, 0, 1),
    shader!("25ebc92075b62822", "vertex", Rdna, 0, 1),
    shader!("1d7b30217b395cd8", "vertex", Rdna, 0, 1),
    shader!("23f70fe3863757dc", "vertex", Rdna, 0, 1),
    shader!("72c739b61097456d", "vertex", Rdna, 0, 1),
];

#[derive(Default, Clone, Copy)]
struct Config {
    strand: bool,
    rdna: bool,
    raw: bool,
}

static CONFIG: LazyLock<Config> = LazyLock::new(|| {
    let on = |name| cinder_core::switch::asked(name) == Some(true);
    if super::switched_off() {
        return Config::default();
    }
    Config {
        strand: on("CINDER_SMH_OPT"),
        rdna: on("CINDER_RDNA_OPT"),
        // This checkout has no rr_raw_on API. Respect both spellings of
        // the external raw-reflection request without enabling any RR code.
        raw: on("CINDER_RR_RAW") || on("LARP_RR_RAW"),
    }
});
static NATIVE: LazyLock<String> =
    LazyLock::new(|| std::env::var("CINDER_NATIVE_SHADERS").unwrap_or_default());

#[derive(Clone, Copy)]
struct Device {
    amd: bool,
    wine: bool,
    waves: (u32, u32),
    layout: (u32, u32, u32),
}
impl Device {
    fn current() -> Self {
        use cinder_shader::emit;
        Self {
            amd: cfg!(windows) && emit::host_is_amd(),
            wine: crate::host::on_wine(),
            waves: WAVES.get().copied().unwrap_or_default(),
            layout: (
                emit::view_heap_limit(),
                emit::view_title_limit(),
                emit::heap_view_slot(),
            ),
        }
    }
}

impl Program {
    fn index(&self, cfg: Config, device: Device, native: &str) -> Option<usize> {
        let enabled = match self.family {
            Family::Strand => cfg.strand,
            Family::Rdna => cfg.rdna,
        };
        if !enabled
            || !device.amd
            || device.wine
            || (cfg.raw && self.hash == "f0c91b4d2578f5bf")
            || native.split_ascii_whitespace().any(|s| s == self.hash)
        {
            return None;
        }
        let (min, max) = device.waves;
        if min == 0 || min > max || (self.wave != 0 && !(min..=max).contains(&self.wave)) {
            return None;
        }
        match device.layout {
            (999_999, 606_782, 606_783) => Some(0),
            (2_097_151, 1_703_934, 1_703_935) => Some(1),
            _ => None,
        }
    }
    fn file(&'static self, index: usize) -> Option<&'static File> {
        self.parsed[index]
            .get_or_init(|| {
                let path = format!(
                    "builtin-amd/{}/{}.{}.dxil",
                    ["1000000", "2097152"][index],
                    self.hash,
                    self.stage
                );
                let kind = super::STAGES
                    .iter()
                    .find(|(name, _)| *name == self.stage)?
                    .1;
                super::parse_file(
                    Path::new(&path),
                    self.code[index].to_vec(),
                    self.stage,
                    kind,
                )
                .map_err(|e| tracing::warn!(path,%e,"AMD candidate rejected"))
                .ok()
            })
            .as_ref()
    }
}

// PSV0 covers register declarations but cannot tell whether a particular
// b0 dword contains a descriptor table, a constant, or the dispatch base.
// Reject other layouts before replacing any of the translation's code.
pub(super) fn compatible(hash: &str, host: &super::HostShader) -> bool {
    use super::RootType::{Constants as C, Other, Table as T};
    const BASE: super::RootType = Other(super::USER_GROUP_BASE);
    let required: &[(u32, super::RootType)] = match hash {
        "4115dd63f99a09d7" => &[(4, T), (8, C), (10, BASE)],
        "1ea7e2dbf731c8dc" | "4a05640ec16718ad" | "889d32cc4e668148" => {
            &[(4, T), (5, C), (8, C), (10, BASE)]
        }
        "2dc364df5d3278b8" | "940c2635dc1312f4" => &[(4, T), (5, T), (6, BASE)],
        "f0c91b4d2578f5bf" => &[(4, T), (5, T), (6, C)],
        "456f02b52910aabc" => &[(8, T), (9, T)],
        "2d0cace65bc05bb2" => &[(8, T), (10, C), (13, C)],
        "e732a8b4bea4c0dd" => &[(9, T)],
        "25ebc92075b62822" | "1d7b30217b395cd8" | "23f70fe3863757dc" | "72c739b61097456d" => {
            &[(8, T), (9, T), (10, C), (11, C)]
        }
        _ => return false,
    };
    required.iter().all(|&(index, root)| {
        host.user_data
            .iter()
            .any(|u| u.index == index && u.root == root)
    })
}

pub(super) fn candidate(hash: &str, stage: &str) -> Option<(&'static File, u32)> {
    if !CONFIG.strand && !CONFIG.rdna {
        return None;
    }
    let s = PROGRAMS
        .iter()
        .find(|s| s.hash == hash && s.stage == stage)?;
    let index = s.index(*CONFIG, Device::current(), &NATIVE)?;
    Some((s.file(index)?, s.divisor))
}

pub(super) fn identity(out: &mut blake3::Hasher) {
    // Add nothing whatsoever when disabled. The pack hash and the global
    // translation identity are independent of the private embedded files.
    for program in &PROGRAMS {
        if let Some((file, divisor)) = candidate(program.hash, program.stage) {
            out.update(b"amd-replacement-v1");
            out.update(program.hash.as_bytes());
            out.update(&divisor.to_le_bytes());
            out.update(blake3::hash(&file.bytes).as_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const HOST: Device = Device {
        amd: true,
        wine: false,
        waves: (32, 64),
        layout: (999_999, 606_782, 606_783),
    };
    const ON: Config = Config {
        rdna: true,
        strand: true,
        raw: false,
    };
    #[test]
    fn both_layouts_are_valid_and_only_the_repacked_compute_programs_scale() {
        let mut keys = std::collections::HashSet::new();
        for program in &PROGRAMS {
            assert!(keys.insert(program.hash));
            assert_ne!(program.hash, "34fb51b8a0312e82");
            for i in 0..2 {
                let file = program.file(i).unwrap();
                assert_eq!(file.bytes.get(0..4), Some(b"DXBC".as_slice()));
                assert!(file.views.is_empty() && !file.heap && file.interface.is_none());
                assert!(!file.bindings.is_empty());
            }
            assert_eq!(
                program.divisor,
                match (program.hash, program.stage) {
                    ("1ea7e2dbf731c8dc", "compute") => 32,
                    ("889d32cc4e668148", "compute") => 4,
                    _ => 1,
                }
            );
        }
    }
    #[test]
    fn rejected_candidates_leave_the_same_disk_key_and_unscaled_dispatch_available() {
        use super::super::{HostShader, HwStage, RootType, UserData, apply_sources};
        let s = &PROGRAMS[1];
        let disk = s.file(0).unwrap();
        let mut host = HostShader {
            stage: HwStage::Cs,
            dxil: Vec::new(),
            user_data: [
                (4, RootType::Table),
                (5, RootType::Constants),
                (8, RootType::Constants),
                (10, RootType::Other(super::super::USER_GROUP_BASE)),
            ]
            .into_iter()
            .map(|(index, root)| UserData {
                index,
                slot: 0,
                root,
                dword: 0,
            })
            .collect(),
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: Vec::new(),
            root_srvs: vec![252, 253, 255],
            root_uavs: Vec::new(),
            root_indexed_views: Vec::new(),
            half_views: Vec::new(),
            half_accesses: 0,
            lds_meetings: [0; 2],
            constant_reads: Vec::new(),
            slot_views: Vec::new(),
        };
        assert!(compatible(s.hash, &host));
        host.user_data[3].index = 11;
        assert!(!compatible(s.hash, &host));
        host.user_data[3].index = 10;
        // No static samplers in this synthetic host. Reject an incompatible
        // candidate, then install the regular file under the very same key.
        let refused = PROGRAMS[4].file(0).unwrap();
        let mut preferred = Some((refused, 32));
        for _ in 0..2 {
            assert_eq!(
                apply_sources(s.hash, s.stage, &mut host, true, preferred, Some(disk)),
                Some((disk.path.as_path(), 1))
            );
            assert_eq!(host.dxil, disk.bytes);
            preferred = None;
        }
        assert_eq!(
            apply_sources(s.hash, s.stage, &mut host, true, Some((disk, 32)), None),
            Some((disk.path.as_path(), 32))
        );
    }

    #[test]
    fn rectangle_stages_link_to_cinders_three_vertex_geometry_path() {
        for layout in 0..2 {
            let dof = PROGRAMS
                .iter()
                .find(|p| p.hash == "456f02b52910aabc")
                .unwrap()
                .file(layout)
                .unwrap();
            for vs in PROGRAMS.iter().filter(|p| p.stage == "vertex") {
                let ps = (vs.hash == "e732a8b4bea4c0dd").then_some(dof.bytes.as_slice());
                let gs = cinder_shader::emit::rect_list_gs(&vs.file(layout).unwrap().bytes, ps)
                    .unwrap_or_else(|e| panic!("{}: {e}", vs.hash));
                assert!(gs.starts_with(b"DXBC"));
            }
        }
    }

    #[test]
    fn reject_unknown_abi_wrong_device_raw_and_exclusions() {
        for s in &PROGRAMS {
            assert_eq!(s.index(ON, HOST, ""), Some(0));
            assert_eq!(
                s.index(
                    ON,
                    Device {
                        layout: (2_097_151, 1_703_934, 1_703_935),
                        ..HOST
                    },
                    ""
                ),
                Some(1)
            );
            for host in [
                Device { amd: false, ..HOST },
                Device { wine: true, ..HOST },
                Device {
                    waves: (0, 0),
                    ..HOST
                },
                Device {
                    layout: (999_999, 606_782, 1_703_935),
                    ..HOST
                },
                Device {
                    layout: (2_097_151, 606_782, 606_783),
                    ..HOST
                },
            ] {
                assert_eq!(s.index(ON, host, ""), None);
            }
            assert_eq!(s.index(Config::default(), HOST, ""), None);
            assert_eq!(s.index(ON, HOST, s.hash), None);
            assert_eq!(
                s.index(Config { raw: true, ..ON }, HOST, "").is_none(),
                s.hash == "f0c91b4d2578f5bf"
            );
            assert_eq!(
                s.index(
                    Config {
                        strand: true,
                        ..Default::default()
                    },
                    HOST,
                    ""
                )
                .is_some(),
                s.family == Family::Strand
            );
            assert_eq!(
                s.index(
                    ON,
                    Device {
                        waves: (64, 64),
                        ..HOST
                    },
                    ""
                )
                .is_some(),
                s.wave != 32
            );
            assert_eq!(
                s.index(
                    ON,
                    Device {
                        waves: (32, 32),
                        ..HOST
                    },
                    ""
                )
                .is_some(),
                s.wave != 64
            );
        }
    }
}

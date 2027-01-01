//! Optional regression on the user's local, unmodified Classic captures.
#![cfg(windows)]

use cinder_shader::emit;
use std::fs::File;
use std::io::{BufReader, Read};

#[test]
#[ignore = "requires CINDER_CAPTURED_SHADERS, default optimizer passes and the DXIL validator"]
fn targeted_captures_validate_and_only_the_velocity_search_depends_on_rdna3() {
    let mut file = BufReader::new(File::open(std::env::var_os("CINDER_CAPTURED_SHADERS").unwrap()).unwrap());
    let mut magic = [0; 8];
    file.read_exact(&mut magic).unwrap();
    assert_eq!(&magic, b"VICPSHD1");
    let path = emit::validator::Validator::default_path();
    let mut validator = emit::validator::Validator::load(path.as_deref()).unwrap();
    const VELOCITY: u64 = 0xdd24_ff46_af3a_e6ee;
    let mut missing = vec![
        VELOCITY,
        0x6298_cb5b_feb3_8e94, // CS_DepthProcessing without HBO
        0x7eef_b872_d56b_b1d8, // cable sun cascades (container hashes, not code FNV)
        0x926e_9592_2941_5c17,
        0x86d0_6db8_8ef2_7ba7,
        0x29be_03cc_aa4e_353a, // packed half widening
        0x8bb2_72e7_63f7_6148,
        0x91ca_f91c_fd11_d512,
        0x9932_994f_a054_f8b4,
        0x7a69_d5e6_70f6_a4a8,
        0xe29d_8cdb_39de_3711,
    ];
    // This integration test has its own process. Keep wave size and vendor
    // fixed to isolate the generation check from all other host decisions.
    emit::set_host_amd(true);
    emit::set_host_max_wave(64);
    let mut raw = Vec::new();
    while !missing.is_empty() {
        let mut len = [0; 4];
        if file.read_exact(&mut len).is_err() {
            break;
        }
        let n = u32::from_le_bytes(len) as usize;
        assert!((1..=64 << 20).contains(&n));
        raw.resize(n, 0);
        file.read_exact(&mut raw).unwrap();
        let hash = u64::from_be_bytes(blake3::hash(&raw).as_bytes()[..8].try_into().unwrap());
        if !missing.contains(&hash) {
            continue;
        }
        let [(before, key), (after, rdna_key)] = [false, true].map(|rdna3| {
            emit::set_host_rdna3(rdna3);
            let shader = emit::translate(&raw).unwrap_or_else(|e| panic!("{hash:016x}: {e}"));
            let mut signed = shader.dxil.clone();
            validator.validate(&mut signed).unwrap_or_else(|e| panic!("{hash:016x}: {e}"));
            assert!(signed == shader.dxil, "signature changed for {hash:016x}");
            (shader, emit::rules_for(&raw))
        });
        assert!(before.same_abi(&after), "ABI changed for {hash:016x}");
        assert_eq!(before.dxil != after.dxil, hash == VELOCITY, "shader {hash:016x}");
        assert_eq!(key != rdna_key, hash == VELOCITY, "rule {hash:016x}");
        missing.retain(|&h| h != hash);
    }
    assert!(missing.is_empty(), "missing captures: {missing:016x?}");
}

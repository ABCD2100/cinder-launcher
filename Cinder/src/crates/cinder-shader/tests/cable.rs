//! Optional local validation on previously captured shader containers.
use cinder_shader::{emit, native::RootType};
use std::{fs::File, io::{BufReader, Read}};

#[test]
#[ignore = "requires CINDER_CAPTURED_SHADERS pointing to created-shaders.bin and DXIL validator"]
fn captured_cables_bind_coverage_and_validate() {
    let file = File::open(std::env::var_os("CINDER_CAPTURED_SHADERS").unwrap()).unwrap();
    let mut reader = BufReader::new(file);
    let mut magic = [0u8; 8];
    reader.read_exact(&mut magic).unwrap();
    assert_eq!(&magic, b"VICPSHD1");
    let enabled = std::env::var("CINDER_CABLE_AA").as_deref() == Ok("1");
    let dll = emit::validator::Validator::default_path();
    let mut validator = emit::validator::Validator::load(dll.as_deref()).unwrap();
    let mut missing = vec![0xec396a1835040cda, 0x38ad582f523fd7cf, 0xf973921e76cf2587, 0x29fd13ee162eb134];
    let mut bytes = Vec::new();
    while !missing.is_empty() {
        let mut len = [0u8; 4];
        if reader.read_exact(&mut len).is_err() { break; }
        let size = u32::from_le_bytes(len) as usize;
        assert!((1..=64 << 20).contains(&size));
        bytes.resize(size, 0);
        reader.read_exact(&mut bytes).unwrap();
        let hash = u64::from_be_bytes(blake3::hash(&bytes).as_bytes()[..8].try_into().unwrap());
        if !missing.contains(&hash) { continue; }
        let mut shader = emit::translate(&bytes).unwrap_or_else(|e| panic!("{hash:016x}: {e}"));
        let matches = shader.user_data.iter().filter(|d| d.root == RootType::Other(emit::USER_CABLE_AA_SCALE)).count();
        eprintln!("cable {hash:016x}: {matches} coverage words");
        assert_eq!(matches, usize::from(enabled));
        validator.validate(&mut shader.dxil).unwrap_or_else(|e| panic!("{hash:016x}: {e}"));
        missing.retain(|h| *h != hash);
    }
    assert!(missing.is_empty(), "missing captures: {missing:016x?}");
}

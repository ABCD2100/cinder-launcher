//! Retail file-wait lists use 18-bit indices for their 48-byte pieces.
//! After clancy v3.1.20. Leave the separate 16-bit list pool untouched.

const AT: usize = 0x1D4_B890;
const PLACES: u32 = 200_000;
const _: () = assert!(PLACES > 104_000 && PLACES < 0x3_FFFE);
// call title+0x50cef40; mov ecx, 56; mov esi, eax; call title+0x4f97130
const ORIGINAL: [u8; 17] = [
    0xe8, 0xab, 0x36, 0x38, 0x03, 0xb9, 0x38, 0, 0, 0, 0x89, 0xc6, 0xe8, 0x8f, 0xb8, 0x24, 0x03,
];

fn expanded() -> [u8; ORIGINAL.len()] {
    let mut code = ORIGINAL;
    code[0] = 0xb8; // mov eax, PLACES
    code[1..5].copy_from_slice(&PLACES.to_le_bytes());
    code
}

fn site(hash: &str, base: usize, size: usize) -> Option<usize> {
    if !super::known_image(hash, size) || base == 0 || AT + ORIGINAL.len() > size {
        return None;
    }
    base.checked_add(size)?;
    Some(base + AT)
}

/// SAFETY: the caller supplies the idle title mapping and its measured hash.
pub(super) unsafe fn install(hash: &str, base: usize, size: usize) -> Result<(), cinder_loader::DetourError> {
    let Some(at) = site(hash, base, size) else { return Ok(()) };
    // SAFETY: patch checks the entire instruction sequence before writing.
    match unsafe { cinder_loader::patch(at, &ORIGINAL, &expanded()) } {
        Err(cinder_loader::DetourError::OtherCode(_)) => {
            tracing::warn!("file lists: unexpected pool initializer, keeping the original capacity");
            Ok(())
        }
        result => result,
    }
}

#[test]
#[ignore = "needs CINDER_RETAIL_IMAGE"]
fn retail_file_list_pool_initializer_and_exhaustion_site_match() {
    super::check_retail_sites(&[(AT, &ORIGINAL), (0x3E4_2D40, &[0xcc, 0x45, 0x31, 0xf6, 0x4d, 0x89, 0xf4])]);
}

#[test]
fn only_the_file_piece_count_call_changes() {
    let size = 0xB06_D000;
    assert_eq!(site(super::RETAIL, 1, size), Some(1 + AT));
    assert_eq!(site("unknown", 1, size), None);
    assert_eq!(site(super::RETAIL, 0, size), None);
    assert_eq!(site(super::RETAIL, usize::MAX, size), None);
    assert_eq!(site(super::RETAIL, 1, size - 1), None);
    let target = AT + 5 + i32::from_le_bytes(ORIGINAL[1..5].try_into().unwrap()) as usize;
    assert_eq!(target, 0x50C_EF40);
    assert_eq!(&expanded()[..5], &[0xb8, 0x40, 0x0d, 0x03, 0]);
    assert_eq!(&expanded()[5..], &ORIGINAL[5..]);
    let mut code = ORIGINAL;
    code[16] ^= 1;
    let before = code;
    // SAFETY: this deliberately mismatched, writable test buffer is the whole site.
    let result = unsafe { cinder_loader::patch(code.as_mut_ptr() as usize, &ORIGINAL, &expanded()) };
    assert!(matches!(result, Err(cinder_loader::DetourError::OtherCode(_))));
    assert_eq!(code, before);
}

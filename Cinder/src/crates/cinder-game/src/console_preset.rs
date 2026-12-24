//! Native `presets.zmt` console graphics preset selector (`CINDER_CONSOLE_PRESET`).
//!
//! `CSystemSettings_SelectConsolePreset` (+0x5b56bc0 in retail build 1.0.2.1) selects
//! `0xBEEFBABE` (Xbox Series X) or `0xDEADBEEF` (Series S) at `+0x5b56bd1` before loading
//! the named preset from `presets.zmt`. Rewriting both immediates forces the title to load
//! any preset contained in `presets.zmt`, including native `PS5` (`0xCAFED00D`) and
//! `PS5 Pro` (`0xCAFEBABE`).
//!
//! Fail-closed: verifies the exact 28-byte signature before writing and only acts on the
//! known retail 1.0.2.1 executable hash.

/// Retail 1.0.2.1 preset keys inside `presets.zmt`.
pub const SERIES_S: u32 = 0xDEAD_BEEF;
pub const SERIES_X: u32 = 0xBEEF_BABE;
pub const PS5: u32 = 0xCAFE_D00D;
pub const PS5_PRO: u32 = 0xCAFE_BABE;

/// RVA of `cmp eax, 2; mov eax, 0xbeefbabe; mov edx, 0xdeadbeef; mov rcx, rdi; mov r8, rsi;
/// cmove edx, eax; mov [rsi+0x6f0], edx`.
pub const SELECT_RVA: usize = 0x5b5_6bd1;

pub const SELECT_BYTES: [u8; 28] = [
    0x83, 0xf8, 0x02,
    0xb8, 0xbe, 0xba, 0xef, 0xbe,
    0xba, 0xef, 0xbe, 0xad, 0xde,
    0x48, 0x89, 0xf9,
    0x49, 0x89, 0xf0,
    0x0f, 0x44, 0xd0,
    0x89, 0x96, 0xf0, 0x06, 0x00, 0x00,
];

/// Parses `CINDER_CONSOLE_PRESET` into a named label and `presets.zmt` key.
/// Returns `None` for unset / `default` / empty / unknown values.
pub fn parse_key(raw: &str) -> Option<(&'static str, u32)> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "default" | "auto" | "off" => None,
        "series-s" | "series_s" | "seriess" => Some(("series-s", SERIES_S)),
        "series-x" | "series_x" | "seriesx" => Some(("series-x", SERIES_X)),
        "ps5" => Some(("ps5", PS5)),
        "ps5-pro" | "ps5_pro" | "ps5pro" => Some(("ps5-pro", PS5_PRO)),
        _ => None,
    }
}

/// Builds the patched 28-byte sequence selecting `key` on both branches.
pub fn patched_bytes(key: u32) -> [u8; 28] {
    let mut out = SELECT_BYTES;
    out[4..8].copy_from_slice(&key.to_le_bytes());
    out[9..13].copy_from_slice(&key.to_le_bytes());
    out
}

/// Applies the native `presets.zmt` preset override if `blake3_hex` matches the known build
/// and the 28-byte instruction signature at `SELECT_RVA` matches verbatim.
///
/// # Safety
/// `base..base + size` must be the title's mapped image before title threads start.
pub unsafe fn apply(blake3_hex: &str, base: usize, size: usize, key: u32) -> bool {
    // SAFETY: forwarded from `apply`.
    unsafe { apply_at(blake3_hex, base, size, SELECT_RVA, key) }
}

/// # Safety
/// `base..base + size` must be mapped before title threads start.
unsafe fn apply_at(blake3_hex: &str, base: usize, size: usize, rva: usize, key: u32) -> bool {
    if crate::identify(blake3_hex).is_none() {
        tracing::warn!("console preset: skipped (unknown executable build)");
        return false;
    }
    let Some(end) = rva.checked_add(SELECT_BYTES.len()) else {
        return false;
    };
    if end > size {
        tracing::warn!("console preset: skipped (image smaller than {end:#x})");
        return false;
    }
    let target = (base + rva) as *const u8;
    // SAFETY: checked within mapped image bounds.
    let current = unsafe { std::slice::from_raw_parts(target, SELECT_BYTES.len()) };
    if current != SELECT_BYTES {
        tracing::warn!(
            rva = format_args!("{rva:#x}"),
            "console preset: NOT changed (bytes differ from retail 1.0.2.1 signature)"
        );
        return false;
    }
    let replacement = patched_bytes(key);
    #[cfg(windows)]
    {
        // SAFETY: signature checked above and caller guarantees `base..base + size`
        // is mapped before title threads start. `cinder_loader::patch` handles
        // VirtualProtect restore checking and FlushInstructionCache.
        match unsafe { cinder_loader::patch(base + rva, &SELECT_BYTES, &replacement) } {
            Ok(()) => {
                tracing::info!(
                    key = format_args!("{key:#x}"),
                    rva = format_args!("{rva:#x}"),
                    "console preset: patched presets.zmt selector"
                );
                true
            }
            Err(err) => {
                tracing::warn!(
                    rva = format_args!("{rva:#x}"),
                    err = %err,
                    "console preset: patch installation incomplete; see error for write status"
                );
                false
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = replacement;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patches_both_mov_immediates_cleanly() {
        let out = patched_bytes(PS5_PRO);
        assert_eq!(&out[0..4], &[0x83, 0xf8, 0x02, 0xb8]);
        assert_eq!(u32::from_le_bytes(out[4..8].try_into().unwrap()), PS5_PRO);
        assert_eq!(out[8], 0xba);
        assert_eq!(u32::from_le_bytes(out[9..13].try_into().unwrap()), PS5_PRO);
        assert_eq!(&out[13..], &SELECT_BYTES[13..]);
    }

    #[test]
    fn parses_known_preset_names() {
        assert_eq!(parse_key("default"), None);
        assert_eq!(parse_key(""), None);
        assert_eq!(parse_key("series-s"), Some(("series-s", SERIES_S)));
        assert_eq!(parse_key("series-x"), Some(("series-x", SERIES_X)));
        assert_eq!(parse_key("ps5"), Some(("ps5", PS5)));
        assert_eq!(parse_key("ps5-pro"), Some(("ps5-pro", PS5_PRO)));
        assert_eq!(parse_key("ps5_pro"), Some(("ps5-pro", PS5_PRO)));
        assert_eq!(parse_key("invalid"), None);
    }

    #[test]
    fn apply_fails_closed_on_unknown_build_short_image_and_mismatched_bytes() {
        let known = crate::KNOWN_BUILDS[0].blake3;
        let mut buf = SELECT_BYTES;
        let base = buf.as_mut_ptr() as usize;

        // Unknown executable build must be rejected without modifying memory.
        assert!(!unsafe { apply_at("0000", base, buf.len(), 0, PS5_PRO) });
        assert_eq!(buf, SELECT_BYTES);

        // Short image must be rejected without modifying memory.
        assert!(!unsafe { apply_at(known, base, buf.len() - 1, 0, PS5_PRO) });
        assert_eq!(buf, SELECT_BYTES);

        // Mismatched signature byte must be rejected without overwriting anything.
        buf[0] ^= 0xff;
        let before = buf;
        assert!(!unsafe { apply_at(known, base, buf.len(), 0, PS5_PRO) });
        assert_eq!(buf, before);
    }
}

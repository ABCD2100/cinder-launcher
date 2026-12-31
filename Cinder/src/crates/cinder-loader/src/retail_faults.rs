//! clancy-larp 3bac0c7509 and #2382. Only the four verified retail reads.
//! No allocation, logging or locks during exception dispatch.
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::EXCEPTION_ACCESS_VIOLATION;
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, EXCEPTION_RECORD, ReadProcessMemory,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

struct Guards {
    base: usize,
    dirt: bool,
    helper: bool,
}
static GUARDS: OnceLock<Guards> = OnceLock::new();
static ZEROS: [u64; 4] = [0; 4];

type Site = (usize, &'static [u8]);
const DIRT: [Site; 3] = [
    (
        0x96_79b4,
        &[
            0xe8, 0x47, 0x82, 0xac, 4, 0x8b, 0x50, 0x1c, 0x4c, 0x8d, 0x74, 0x24, 0x20, 0x4c, 0x89,
            0xf1, 0xe8, 0x17, 0xaa, 0x4e, 4,
        ],
    ),
    (
        0x96_7aee,
        &[
            0xe8, 0x0d, 0x81, 0xac, 4, 0x48, 0x83, 0x78, 0x10, 0, 0x74, 0x3b,
        ],
    ),
    (
        0x96_7c49,
        &[
            0xe8, 0xb2, 0x7f, 0xac, 4, 0x48, 0x83, 0x78, 0x10, 0, 0x74, 0x67,
        ],
    ),
];
const HELPER: Site = (
    0x4e9_b54a,
    &[
        0x8b, 0x41, 0x0c, 0x48, 0x89, 0xce, 0x89, 0xd1, 0x89, 0xd3, 0x29, 0xc1, 0x85, 0xc9, 0x0f,
        0x8e,
    ],
);
const RETURN: Site = (
    0x4e9_b5fc,
    &[
        0x48, 0x83, 0xc4, 0x20, 0x5b, 0x5f, 0x5e, 0x41, 0x5e, 0x41, 0x5f, 0xc3,
    ],
);

/// # Safety
/// The caller verified the complete retail BLAKE3 and image size. The
/// mapping stays in place until process exit.
pub unsafe fn enable_retail_faults(base: usize) {
    let on = |name| cinder_core::switch::asked(name) != Some(false);
    let _ = GUARDS.set(Guards {
        base,
        dirt: on("CINDER_DIRT_GUARD"),
        helper: on("CINDER_NULL_RCX_GUARD"),
    });
    if on("CINDER_D3D12_BIT35_GUARD") {
        crate::d3d12_bit35_guard::enable();
    }
}

pub(super) fn read<const N: usize>(at: usize) -> Option<[u8; N]> {
    let mut bytes = [0u8; N];
    let mut got = 0;
    // SAFETY: the kernel checks the source; the destination holds N bytes.
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            at as *const _,
            bytes.as_mut_ptr().cast(),
            N,
            &mut got,
        )
    };
    (ok != 0 && got == N).then_some(bytes)
}

pub(super) fn answer(record: &EXCEPTION_RECORD, ctx: &mut CONTEXT) -> bool {
    let Some(g) = GUARDS.get() else { return false };
    g.recover(record, ctx, |(rva, expected)| {
        let mut bytes = [0u8; 32];
        let mut got = 0;
        let Some(buf) = bytes.get_mut(..expected.len()) else {
            return false;
        };
        // SAFETY: the kernel validates the range without faulting in the VEH.
        let ok = unsafe {
            ReadProcessMemory(
                GetCurrentProcess(),
                (g.base + rva) as *const _,
                buf.as_mut_ptr().cast(),
                buf.len(),
                &mut got,
            )
        };
        ok != 0 && got == buf.len() && buf == expected
    })
}

impl Guards {
    fn recover(
        &self,
        record: &EXCEPTION_RECORD,
        ctx: &mut CONTEXT,
        intact: impl Fn(Site) -> bool,
    ) -> bool {
        if record.ExceptionCode != EXCEPTION_ACCESS_VIOLATION
            || record.NumberParameters < 2
            || record.ExceptionInformation[0] != 0
            || record.ExceptionAddress as u64 != ctx.Rip
        {
            return false;
        }
        let at = (ctx.Rip as usize).wrapping_sub(self.base);
        let fault = record.ExceptionInformation[1];
        if self.helper
            && at == HELPER.0
            && ctx.Rcx == 0
            && fault == 0xc
            && intact(HELPER)
            && intact(RETURN)
        {
            ctx.Rip = (self.base + RETURN.0) as u64;
            return true;
        }
        if self.dirt && ctx.Rax == 0x10 {
            for (i, site) in DIRT.iter().enumerate() {
                if at == site.0 + 5 && fault == (if i == 0 { 0x2c } else { 0x20 }) && intact(*site)
                {
                    // Replay the original load or comparison, including flags.
                    ctx.Rax = ZEROS.as_ptr() as u64;
                    return true;
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_reads_only_and_both_switches_are_independent() {
        let base = 0x1_4000_0000;
        for (at, fault) in [
            (0x96_79b9, 0x2c),
            (0x96_7af3, 0x20),
            (0x96_7c4e, 0x20),
            (HELPER.0, 12),
        ] {
            let helper = at == HELPER.0;
            for bad in 0..8 {
                let g = Guards {
                    base,
                    dirt: !helper && bad != 1,
                    helper: helper && bad != 1,
                };
                let mut r = EXCEPTION_RECORD::default();
                let mut c = CONTEXT::default();
                r.ExceptionCode = EXCEPTION_ACCESS_VIOLATION;
                r.NumberParameters = if bad == 6 { 1 } else { 2 };
                r.ExceptionInformation[0] = usize::from(bad == 2);
                r.ExceptionInformation[1] = fault + usize::from(bad == 3);
                r.ExceptionAddress = (base + at) as *mut _;
                c.Rip = (base + at + usize::from(bad == 7)) as u64;
                c.Rax = if bad == 4 { 0 } else { 0x10 };
                c.Rcx = u64::from(bad == 4);
                let before = (c.Rax, c.Rip);
                assert_eq!(
                    g.recover(&r, &mut c, |site| bad != 5 || (helper && site == HELPER)),
                    bad == 0
                );
                if bad != 0 {
                    assert_eq!((c.Rax, c.Rip), before);
                } else if helper {
                    assert_eq!(c.Rip, (base + RETURN.0) as u64);
                } else {
                    assert_eq!((c.Rax, c.Rip), (ZEROS.as_ptr() as u64, before.1));
                }
            }
        }
    }

    #[test]
    #[ignore = "needs CINDER_RETAIL_IMAGE"]
    fn dirt_and_null_rcx_match_retail_instructions_and_epilogue() {
        let file = std::fs::read(std::env::var_os("CINDER_RETAIL_IMAGE").unwrap()).unwrap();
        assert_eq!(
            blake3::hash(&file).to_hex().as_str(),
            "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93"
        );
        let image = cinder_pe::ImageInfo::parse(&file).unwrap();
        assert_eq!(image.size_of_image, 0xb06_d000);
        for (rva, code) in DIRT.into_iter().chain([HELPER, RETURN]) {
            let off = image.rva_to_file_offset(rva as u32).unwrap() as usize;
            assert_eq!(&file[off..off + code.len()], code);
        }
    }
}

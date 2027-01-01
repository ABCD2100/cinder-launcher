//! clancy 11a2ac6820 (GPL-3.0-or-later). Compare the same drawable across frames.
/// `vmovdqa xmm0, [rbx+70h]`: the object's place now. (`rdi`: the drawable.)
const PLACE: (usize, &[u8]) = (0x8_FAA3, &[0xC5, 0xF9, 0x6F, 0x43, 0x70]);
/// What follows: it writes `rax`, `rcx` and the flags before anything reads them.
const BEHIND: (usize, &[u8]) = (
    0x8_FAA8,
    &[
        0xC5, 0xFB, 0x10, 0x3D, 0xE0, 0xA1, 0x0C, 0x06, 0x48, 0x8B, 0x07, 0x48, 0x8D, 0x74, 0x24,
        0x50, 0x48, 0x89, 0xF9, 0x48, 0x89, 0xF2,
    ],
);
/// `call [rax+0B8h]`: the drawable's matrix in the last frame.
const ASKS: (usize, &[u8]) = (0x8_FAD5, &[0xFF, 0x90, 0xB8, 0x00, 0x00, 0x00]);
/// What answers that for the kind with a matrix of its own: the last frame's from +1E0h on. (This frame's is from +160h on, its place at +190h.)
const OWN: (usize, &[u8]) = (
    0x55B_F750,
    &[
        0xC5, 0xF8, 0x28, 0x81, 0xF0, 0x01, 0x00, 0x00, 0xC5, 0xF8, 0x28, 0x89, 0x00, 0x02, 0x00,
        0x00,
    ],
);

/// What stands in for [`PLACE`], called in its place, where `own` is the address of [`OWN`].
#[rustfmt::skip]
fn stub(own: usize) -> Vec<u8> {
    [
        &[0xC5, 0xF9, 0x6F, 0x43, 0x70][..],                 // vmovdqa xmm0, [rbx+70h]
        &[0x48, 0x8B, 0x07],                                 // mov rax, [rdi]
        &[0x48, 0xB9], &own.to_le_bytes(),                   // mov rcx, own
        &[0x48, 0x39, 0x88, 0xB8, 0x00, 0x00, 0x00],         // cmp [rax+0B8h], rcx
        &[0x75, 0x08],                                       // jne its object's
        &[0xC5, 0xF9, 0x6F, 0x87, 0x90, 0x01, 0x00, 0x00],   // vmovdqa xmm0, [rdi+190h]
        &[0xC3],                                             // its object's: ret
    ].concat()
}

pub(super) unsafe fn install(base: usize) -> Result<(), cinder_loader::DetourError> {
    for (at, bytes) in [PLACE, BEHIND, ASKS, OWN] {
        // SAFETY: the caller verified the entire idle retail mapping.
        if unsafe { std::slice::from_raw_parts((base + at) as *const u8, bytes.len()) } != bytes {
            tracing::warn!(
                "drawn beside: changed instructions at {at:#x}, leaving the title alone"
            );
            return Ok(());
        }
    }
    // SAFETY: the verified instruction is replaced before any title thread starts.
    unsafe { cinder_loader::call_stub(base + PLACE.0, PLACE.1, &stub(base + OWN.0)) }
}

#[test]
#[ignore = "needs CINDER_RETAIL_IMAGE"]
fn retail_drawable_positions() {
    super::check_retail_sites(&[PLACE, BEHIND, ASKS, OWN]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[repr(C, align(16))]
    struct Object([u8; 0x200]);

    /// Whose place the title goes on with, by the first byte of it: 1 the drawable's own, 2 its object's. `answers`: what gives the drawable's last matrix.
    fn taken(own: usize, answers: usize) -> u8 {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc,
        };
        #[rustfmt::skip]
        let caller = [
            0x57, 0x53,                         // push rdi; push rbx
            0x48, 0x89, 0xCF,                   // mov rdi, rcx
            0x48, 0x89, 0xD3,                   // mov rbx, rdx
            0xE8, 0x07, 0x00, 0x00, 0x00,       // call the stub
            0x66, 0x0F, 0x7E, 0xC0,             // movd eax, xmm0
            0x5B, 0x5F, 0xC3,                   // pop rbx; pop rdi; ret
        ];
        let code = [&caller[..], &stub(own)].concat();
        let mut table = [0usize; 0x20];
        table[0xB8 / 8] = answers;
        let (mut drawable, mut object) = (Object([0; 0x200]), Object([0; 0x200]));
        drawable.0[..8].copy_from_slice(&(table.as_ptr() as usize).to_le_bytes());
        (drawable.0[0x190], object.0[0x70]) = (1, 2);
        // SAFETY: a page of the test's own, longer than the code, which reads the two objects and the table and returns.
        unsafe {
            let page = VirtualAlloc(
                std::ptr::null(),
                0x1000,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_EXECUTE_READWRITE,
            );
            assert!(!page.is_null());
            std::ptr::copy_nonoverlapping(code.as_ptr(), page.cast(), code.len());
            let run: extern "system" fn(*const Object, *const Object) -> u32 =
                std::mem::transmute(page);
            let result = run(&drawable, &object) as u8;
            use windows_sys::Win32::System::Memory::{MEM_RELEASE, VirtualFree};
            VirtualFree(page, 0, MEM_RELEASE);
            result
        }
    }

    #[test]
    fn a_drawable_with_a_matrix_of_its_own_goes_by_its_own_place() {
        if !is_x86_feature_detected!("avx") {
            return;
        }
        let own = 0x1_455B_F750;
        assert_eq!(
            [taken(own, own), taken(own, own + 0x10), taken(own, 0)],
            [1, 2, 2]
        );
    }
}

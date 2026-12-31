//! Per-build addresses in known title builds.
//!
//! Only per-build offsets live here (nothing of the title
//! itself). Every lookup checks the build's hash first.

/// First 16 hex digits of the BLAKE3 of the Series X 1.0.2.1 executable.
const BUILD_1_0_2_1: &str = "b99f876b74d4a77f";

/// The watchdog's heartbeat (title+0x71b6338): a time three of the title's
/// functions store there as it advances. The watchdog thread looks at it
/// once a second and ends the process when it has not changed for 30 looks
/// in a row, or when a section the title marked as GPU work has been open
/// for 300 s (the loop's first form only). The handler it calls decodes
/// "GPU Loc Sig" and writes 0x4d8bd421 to address 0: the kill the crash
/// reports show. Only the watchdog reads the heartbeat, and only to see
/// whether it changed, so a value written to it from outside counts as
/// the title advancing.
const HEARTBEAT: usize = 0x71b6338;

/// The address of the title's watchdog heartbeat ([`HEARTBEAT`]) in the
/// image at `base` whose original BLAKE3 is `hash`; `None` for another build.
pub fn watchdog_heartbeat(base: usize, hash: &blake3::Hash) -> Option<usize> {
    hash.to_hex().starts_with(BUILD_1_0_2_1).then_some(base + HEARTBEAT)
}

/// The watchdog's quit flag (bit 0 of the byte at title+0x71b6340): set,
/// its thread leaves before it counts (found in VIctory-NVIDIA #1428).
const WATCHDOG_QUIT: usize = 0x71b6340;

/// Where the watchdog kills the process (title+0x23cf683):
/// `mov dword ptr [0], 0x4d8bd421`.
const WATCHDOG_TRAP: usize = 0x23cf683;
const WATCHDOG_TRAP_BYTES: [u8; 11] = [0xc7, 0x04, 0x25, 0x00, 0x00, 0x00, 0x00, 0x21, 0xd4, 0x8b, 0x4d];

/// The address of the title's watchdog quit flag ([`WATCHDOG_QUIT`]) in the
/// image at `base` whose original BLAKE3 is `hash`, when the watchdog's trap
/// is where it was found; `None` for another build.
pub fn watchdog_quit_flag(base: usize, hash: &blake3::Hash) -> Option<usize> {
    if !hash.to_hex().starts_with(BUILD_1_0_2_1) {
        return None;
    }
    // SAFETY: inside the mapped image of the build the offsets were read
    // from; code is readable.
    let found = unsafe {
        std::slice::from_raw_parts((base + WATCHDOG_TRAP) as *const u8, WATCHDOG_TRAP_BYTES.len())
    };
    (found == WATCHDOG_TRAP_BYTES).then_some(base + WATCHDOG_QUIT)
}

/// A place where the title ends itself, with what is known of why and what
/// the user can do about it.
pub(crate) struct KnownEnd {
    /// Where in the title: `title+rva`, as the crash report's first line
    /// has it.
    pub rvas: &'static [usize],
    pub cause: &'static str,
    pub what_helps: &'static str,
}

/// Shared allocation-failure trap. Only the documented size and alignment
/// identify the DLAA case. The FXDB arena has a different allocator.
pub(crate) const ALLOCATION_TRAP: usize = 0x2219650;
pub(crate) const FXDB_ARENA: usize = 0x75ddba0;
pub(crate) const FXDB_VTABLE: usize = 0x61ecb50;

/// The ends of 1.0.2.1 whose cause is known: the table of
/// `docs/troubleshooting-and-crashes.md` (section 3), one entry per heading
/// there, so the crash report can say it where the user reads the address.
/// A test holds the two to the same addresses.
const KNOWN_ENDS: &[KnownEnd] = &[
    KnownEnd {
        rvas: &[0x3e42541],
        cause: "the game folder has no data\\ttdb\\graphics\\ttdb_graphics.ttpf (34,411,776 bytes), so the title's lookup in the graphics texture database fails as it enters the world",
        what_helps: "restore that file from a complete game package, and check that game-dir.txt names the complete game folder",
    },
    KnownEnd {
        rvas: &[0x247af2d],
        cause: "the title's check of its UI render-target pool, after `resolution` was set to an output size this build has no pool for",
        what_helps: "delete the `resolution` line from data\\7952987A\\settings.ini, or pick one of the sizes F10 lists under Picture, Resolution",
    },
    KnownEnd {
        rvas: &[0x2473e88],
        cause: "the title's render-target alias pool is full: the render targets it needs at one step (rax) are more than the pool holds (rcx)",
        what_helps: "lower the render size (`upscaler_mode = quality` or `balanced`), or set the [untested] quality options in settings.ini back to `default`",
    },
    KnownEnd {
        rvas: &[ALLOCATION_TRAP],
        cause: "the request matches the Series S native 1920x1080 DLAA allocation failure (`upscaler_mode = native`)",
        what_helps: "set `upscaler_mode` to `quality` or `performance` in data\\7952987A\\settings.ini, or select Series X in the launcher",
    },
    KnownEnd {
        rvas: &[0x2237178, 0x2237320],
        cause: "the title could not mount its packages: appdata0.rpf is missing, damaged or renamed, or game_scarlett_master.exe is not in the folder of the .rpf files",
        what_helps: "keep game_scarlett_master.exe in the same folder as appdata0.rpf and the other .rpf files, then run configure.cmd again",
    },
    KnownEnd {
        rvas: &[0x1ce6e13, 0x29defb1],
        cause: "an .rpf file of the game is cut short or filled with zeros (an interrupted copy or extraction can leave one at its full size)",
        what_helps: "check the game's files again and copy the damaged .rpf files anew from your backup",
    },
    KnownEnd {
        rvas: &[0x4dcbc9d],
        cause: "the title could not set up the default playback device, went on without an audio output, and one of its audio command buffers filled",
        what_helps: "set Spatial sound on the playback device once (Windows Settings, System, Sound, the device), then start again; say so in a report if play.log has `hook: audio mix lock not patched`",
    },
    KnownEnd {
        rvas: &[0x2279daa],
        cause: "the title's own streaming deadlock check: it was paused for a scripted prestream while its stream pool was full, which happens when the pool's budget is far below what the title is sized for (6 GB and 8 GB cards, or a low `stream_budget`)",
        what_helps: "set `stream_budget = default` in options.ini (never below the automatic value); on 6 GB and 8 GB cards start with series-s.cmd and lower Texture Detail in F10 instead",
    },
    KnownEnd {
        rvas: &[0x2215c35, WATCHDOG_TRAP],
        cause: "the title's 30-second watchdog ended the run because its main loop stood still (usually pipelines compiling for the first time, or a slow disk)",
        what_helps: "start again: the pipelines compiled so far are kept. CINDER_STACKS_AT_KILL=1 shows what stood still; CINDER_TITLE_WATCHDOG=0 tells the watchdog to quit",
    },
];

/// What is known of an end at `rva` in the image named `image` (the name
/// `PreparedImage::file_name` gives the title's copy, which carries its
/// build); `None` for another module, another build, or a place not in
/// [`KNOWN_ENDS`].
pub(crate) fn is_1_0_2_1(image: &str) -> bool {
    image
        .to_ascii_lowercase()
        .strip_prefix("cinder-image-")
        .and_then(|s| s.strip_suffix(".dll"))
        == Some(BUILD_1_0_2_1)
}

/// The title's script interpreter in 1.0.2.1 (`crate::script_vm`).
pub(crate) mod script {
    use std::ops::Range;

    pub(crate) const BODY: Range<usize> = 0x3de256c..0x3de9bab;
    pub(crate) const THREAD_SLOT: usize = 0x58;
    pub(crate) const STACK_SLOT: usize = 0x70;
    pub(crate) const R15_SLOT: usize = 0x510;
    pub(crate) const RETURN_SLOT: usize = 0x518;
    pub(crate) const CALLED_FROM: usize = 0x3de2054;
    pub(crate) const WRAPPER_SLOT: usize = 0x588;
    pub(crate) const WRAPPER_RETURN: usize = 0x5188f;
    pub(crate) const STATE: usize = 0x10;
    pub(crate) const RUNNING: u8 = 1;
    pub(crate) const RETURNED: u8 = 2;
    pub(crate) const FRAME: usize = 0x48;
    pub(crate) const BASE_FRAME: usize = 0x50;
    pub(crate) const LOCALS: usize = 0x70;
    pub(crate) const STACK: usize = 0x90;
    pub(crate) const FRAME_SIZE: usize = 0x38;
    pub(crate) const FRAME_ARGUMENTS: usize = 0x10;
    pub(crate) const FRAME_LOCALS: usize = 0x20;
    pub(crate) const TLS_CALLS: usize = 0xb28;
    pub(crate) const TLS_DEPTH: usize = 0xf30;
    pub(crate) const TLS_OVERFLOW: usize = 0xf34;
    pub(crate) const TLS_MAX_DEPTH: i32 = 0x80;
    pub(crate) const EXIT: usize = 0x3de7d66;
    pub(crate) const CODE: &[(usize, &[u8])] = &[
        (0x3de256c, &[0x80, 0x79, 0x10, 0x01]),
        (0x3de25d0, &[0x4c, 0x8d, 0xad, 0x90, 0x00, 0x00, 0x00]),
        (0x3de25e1, &[0x48, 0x89, 0x6c, 0x24, 0x58, 0x4c, 0x89, 0x6c, 0x24, 0x70]),
        (0x3de6d1e, &[0x48, 0x8b, 0x45, 0x48, 0x48, 0x8b, 0x8d, 0x90, 0x00, 0x00, 0x00, 0x48, 0x8b, 0x40, 0x10, 0x48, 0x8b, 0x49, 0xf8, 0x48, 0x89, 0x08, 0x48, 0x8b, 0x45, 0x48, 0x48, 0x8b, 0x48, 0x10]),
        (0x3de6d3c, &[0x48, 0x83, 0xc1, 0x08, 0x48, 0x89, 0x8d, 0x90, 0x00, 0x00, 0x00, 0x48, 0x8b, 0x48, 0x20, 0x48, 0x89, 0x4d, 0x70, 0x48, 0x8d, 0x48, 0xc8, 0x48, 0x3b, 0x45, 0x50, 0x48, 0x89, 0x4d, 0x48]),
        (0x3de7c5e, &[0x65, 0x48, 0x8b, 0x04, 0x25, 0x58, 0x00, 0x00, 0x00, 0x48, 0x8b, 0x00, 0x48, 0x63, 0x80, 0x30, 0x0f, 0x00, 0x00]),
        (0x3de7ca2, &[0x48, 0xc7, 0x84, 0xc1, 0x28, 0x0b, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]),
        (0x3de7cfd, &[0x8b, 0x80, 0x34, 0x0f, 0x00, 0x00]),
        (0x3de7d5e, &[0xff, 0xc8, 0x89, 0x01, 0xc6, 0x45, 0x10, 0x02, 0xc5, 0xf8, 0x77, 0xe8, 0x92, 0x9d, 0x88, 0xfc]),
        (0x3de7d6e, &[0xc5, 0xf8, 0x28, 0xb4, 0x24, 0xc0, 0x04, 0x00, 0x00, 0x48, 0x81, 0xc4, 0xd8, 0x04, 0x00, 0x00, 0x5b, 0x5d, 0x5f, 0x5e, 0x41, 0x5c, 0x41, 0x5d, 0x41, 0x5e, 0x41, 0x5f, 0xc3]),
        (0x3de9bab, &[0xcc]),
        (0x3de1f10, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x30]),
        (0x3de2021, &[0xe8, 0x6a, 0x03, 0x00, 0x00, 0x48, 0x8b, 0x46, 0x48, 0x48, 0x8b, 0x5e, 0x50, 0x48, 0x89, 0xf1, 0x48, 0x89, 0x46, 0x50]),
        (0x3de204f, &[0xe8, 0xec, 0x04, 0x00, 0x00]),
        (0x3de205f, &[0x48, 0x8b, 0x86, 0x90, 0x00, 0x00, 0x00, 0x4c, 0x29, 0xf8, 0x74, 0x35, 0x80, 0x7e, 0x10, 0x02, 0x75, 0x2f]),
        (0x3de23c9, &[0x48, 0x8b, 0x83, 0x90, 0x00, 0x00, 0x00, 0x48, 0x89, 0x41, 0x10, 0x48, 0x8b, 0x43, 0x70, 0x48, 0x89, 0x41, 0x18, 0x48, 0x89, 0x41, 0x20]),
        (0x3de23ec, &[0x48, 0x83, 0x43, 0x70, 0x20]),
        (0x3de24a8, &[0x65, 0x48, 0x8b, 0x14, 0x25, 0x58, 0x00, 0x00, 0x00, 0x8d, 0x48, 0x01, 0x48, 0x8b, 0x12, 0x89, 0x8a, 0x30, 0x0f, 0x00, 0x00]),
        (0x51872, &[0x8a, 0x5e, 0x10, 0xc6, 0x46, 0x10, 0x01]),
        (0x51888, &[0x41, 0xff, 0x92, 0x88, 0x00, 0x00, 0x00, 0x88, 0x5e, 0x10]),
    ];
}

/// The title's test of one entity in a search of entities near a place in 1.0.2.1 (`crate::entity_test`).
pub(crate) mod entity {
    pub(crate) const MODEL_READ: usize = 0x4aad563;
    pub(crate) const MODEL_FIELD: usize = 0x8;
    pub(crate) const NO_MATCH: usize = 0x4aad5e9;
    pub(crate) const CODE: &[(usize, &[u8])] = &[
        (0x4aad3a0, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x78]),
        (0x4aad519, &[0xe8, 0x62, 0x62, 0x40, 0x00, 0x49, 0x89, 0xc7, 0x49, 0x89, 0xc6]),
        (0x4aad563, &[0x49, 0x8b, 0x4e, 0x08, 0xe8, 0x14, 0x8d, 0x30, 0x00]),
        (0x4aad5c6, &[0xff, 0xc3, 0xeb, 0x99]),
        (
            0x4aad5e9,
            &[0x31, 0xed, 0x89, 0xe8, 0x48, 0x83, 0xc4, 0x78, 0x5b, 0x5d, 0x5f, 0x5e, 0x41, 0x5c, 0x41, 0x5d, 0x41, 0x5e, 0x41, 0x5f, 0xc3],
        ),
        (0x4ab3863, &[0xe8, 0x38, 0x9b, 0xff, 0xff, 0x84, 0xc0, 0x74, 0x15]),
    ];
}

pub(crate) fn known_end(image: &str, rva: usize) -> Option<&'static KnownEnd> {
    if !is_1_0_2_1(image) {
        return None;
    }
    KNOWN_ENDS.iter().find(|end| end.rvas.contains(&rva))
}

#[cfg(test)]
mod tests {
    use super::*;

    const IMAGE: &str = "cinder-image-b99f876b74d4a77f.dll";

    #[test]
    #[ignore = "needs CINDER_RETAIL_IMAGE"]
    fn allocation_trap_and_fxdb_frames_match_retail_image() {
        let file = std::fs::read(std::env::var_os("CINDER_RETAIL_IMAGE").unwrap()).unwrap();
        assert_eq!(
            blake3::hash(&file).to_hex().as_str(),
            "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93"
        );
        let image = cinder_pe::ImageInfo::parse(&file).unwrap();
        let offset = |rva: usize| image.rva_to_file_offset(rva as u32).unwrap() as usize;
        let target = |next: usize| {
            let at = offset(next);
            let rel = i32::from_le_bytes(file[at - 4..at].try_into().unwrap());
            next.checked_add_signed(rel as isize).unwrap()
        };
        assert_eq!(file[offset(ALLOCATION_TRAP)], 0xcc);
        assert_eq!(target(0x2470d0b), FXDB_VTABLE);
        assert_eq!(target(0x2470d19), FXDB_ARENA);
        assert_eq!(target(0x247fc31), FXDB_ARENA);
        for (next, callee) in [
            (0x4fac413, 0x2219620),
            (0x247f669, 0x247fc20),
            (0x2499f0d, 0x247f590),
            (0x249981c, 0x2499e50),
            (0x374f28b, 0x2499630),
            (0x3750bad, 0x374f160),
            (0x43a4931, 0x374f390),
            (0x224070b, 0x43a4900),
        ] {
            assert_eq!(file[offset(next) - 5], 0xe8);
            assert_eq!(target(next), callee, "frame +{next:#x}");
        }
    }

    #[test]
    fn a_known_end_is_found_by_the_title_image_and_address() {
        let end = known_end(IMAGE, 0x2279daa).expect("the streaming deadlock check");
        assert!(end.cause.contains("streaming deadlock check"));
        assert!(end.what_helps.contains("stream_budget"));
        // Both addresses of one heading give the same entry.
        let boot = known_end(IMAGE, 0x1ce6e13).unwrap();
        assert!(std::ptr::eq(boot, known_end(IMAGE, 0x29defb1).unwrap()));
        // Windows hands the file name back as the disk has it.
        assert!(known_end("CINDER-IMAGE-B99F876B74D4A77F.DLL", WATCHDOG_TRAP).is_some());
    }

    #[test]
    fn another_module_build_or_address_is_not_known() {
        // The same number in a module of ours, or in the host's, is not the title's.
        assert!(known_end("cinder.exe", 0x2279daa).is_none());
        assert!(known_end("ntdll.dll", 0x2279daa).is_none());
        // Another build of the title has other code there.
        assert!(known_end("cinder-image-0000000000000000.dll", 0x2279daa).is_none());
        assert!(known_end("cinder-image-b99f876b74d4a77f.dll.bak", 0x2279daa).is_none());
        // An address beside a known one.
        assert!(known_end(IMAGE, 0x2279dab).is_none());
        assert!(known_end(IMAGE, 0).is_none());
    }

    #[test]
    fn every_entry_says_a_cause_and_what_helps_once_per_address() {
        let mut seen = Vec::new();
        for end in KNOWN_ENDS {
            assert!(!end.rvas.is_empty());
            assert!(!end.cause.is_empty() && !end.what_helps.is_empty());
            for rva in end.rvas {
                assert!(!seen.contains(rva), "{rva:#x} is listed twice");
                seen.push(*rva);
            }
        }
    }

    /// The addresses in the headings of section 3 of the troubleshooting
    /// page (`### `+0x3e42541` — ...`, with `or` between two).
    fn documented() -> Vec<usize> {
        let page = include_str!("../../../docs/troubleshooting-and-crashes.md");
        let mut rvas = Vec::new();
        for heading in page.lines().filter(|l| l.starts_with("### `+0x")) {
            let title = heading.split('\u{2014}').next().unwrap();
            for part in title.split('`').filter_map(|p| p.strip_prefix("+0x")) {
                rvas.push(usize::from_str_radix(part, 16).expect(heading));
            }
        }
        rvas
    }

    #[test]
    fn the_table_and_the_troubleshooting_page_name_the_same_addresses() {
        let mut documented = documented();
        let mut known: Vec<usize> = KNOWN_ENDS
            .iter()
            .flat_map(|end| end.rvas.iter().copied())
            .collect();
        documented.sort_unstable();
        known.sort_unstable();
        assert!(
            documented.len() >= 12,
            "the page's headings were not read: {documented:x?}"
        );
        assert_eq!(
            known, documented,
            "an address is in KNOWN_ENDS or in docs/troubleshooting-and-crashes.md (section 3) but not in both"
        );
    }
}

//! Bindings use US position names. Only the pad translation and its labels
//! change; GameInput's raw keyboard device and F10 shortcuts keep their VKs.
use std::sync::LazyLock;

const US: [u8; 26] = *b"ABCDEFGHIJKLMNOPQRSTUVWXYZ";

fn layout(enabled: bool, scan_to_vk: impl Fn(u32) -> u32) -> [u8; 26] {
    if !enabled {
        return US;
    }
    let letters = US.map(|key| cinder_core::pad::letter_in_layout(key, &scan_to_vk));
    // A partial mapping (e.g. onto a letter outside LETTER_POSITIONS)
    // must never turn two distinct bindings into the same key.
    let mut sorted = letters;
    sorted.sort_unstable();
    if sorted == US { letters } else { US }
}

static PRINTED: LazyLock<[u8; 26]> = LazyLock::new(|| {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyboardLayout, MAPVK_VSC_TO_VK_EX, MapVirtualKeyExW,
    };
    let enabled = cinder_core::switch::asked("CINDER_PHYSICAL_KEYS") == Some(true);
    // Use one layout snapshot for input, F10 and the title's key caps.
    // SAFETY: read-only queries for the calling thread's keyboard layout.
    let hkl = unsafe { GetKeyboardLayout(0) };
    layout(enabled, |scan| unsafe {
        MapVirtualKeyExW(scan, MAPVK_VSC_TO_VK_EX, hkl)
    })
});

/// For cinder_game::prompts::use_printed_letters, before installing prompts.
pub fn printed_letters() -> [u8; 26] {
    *PRINTED
}

pub(super) fn printed(vk: u8) -> u8 {
    if vk.is_ascii_uppercase() {
        PRINTED[usize::from(vk - b'A')]
    } else {
        vk
    }
}

pub(super) fn captured(vk: u8, letters: &[u8; 26]) -> u8 {
    letters
        .iter()
        .position(|&key| key == vk)
        .map_or(vk, |i| US[i])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_keys_azerty_display_capture_and_conflicts() {
        let azerty = |scan| match scan {
            0x10 => 0x41,
            0x11 => 0x5A,
            0x1E => 0x51,
            0x2C => 0x57,
            _ => 0,
        };
        assert_eq!(layout(false, azerty), US);
        let letters = layout(true, azerty);
        assert_eq!(
            b"WASDQZM".map(|vk| letters[usize::from(vk - b'A')]),
            *b"ZQSDAWM"
        );
        assert_eq!(b"ZQSDAWM".map(|vk| captured(vk, &letters)), *b"WASDQZM");
        for key in [1, 5, 0x1B, 0x79, 0xBC, 0xFF] {
            assert_eq!(captured(key, &letters), key);
        }
        assert_eq!(layout(true, |_| 0xBC), US);
        assert_eq!(layout(true, |_| 0x41), US);
    }
}

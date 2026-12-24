//! Resolve the two functions of one physical USB composite device. A display
//! name (even "DualSense") and a four-channel mix format prove no identity.

use super::super::playstation::{Sony, wired_dualsense_paths};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::IMMDevice;
use windows::Win32::System::Com::{CoTaskMemFree, STGM_READ, StructuredStorage::PropVariantClear};
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::core::GUID;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_Device_IDW, CM_Get_Parent, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CR_SUCCESS,
    MAX_DEVICE_ID_LEN,
};

// The workspace's windows-sys features omit Devices_Properties. These two
// cfgmgr32 calls use the same GUID + DWORD layout for DEVPROPKEY as PROPERTYKEY.
#[link(name = "cfgmgr32")]
unsafe extern "system" {
    fn CM_Get_Device_Interface_PropertyW(
        path: *const u16,
        key: *const PROPERTYKEY,
        kind: *mut u32,
        data: *mut u8,
        bytes: *mut u32,
        flags: u32,
    ) -> u32;
    fn CM_Get_DevNode_PropertyW(
        node: u32,
        key: *const PROPERTYKEY,
        kind: *mut u32,
        data: *mut u8,
        bytes: *mut u32,
        flags: u32,
    ) -> u32;
}

const INSTANCE_ID: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x78c34fc8_104a_4aca_9ea4_524d52996e57),
    pid: 256,
};
const CONTAINER_ID: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x8c7ed206_3f8a_4827_b3ab_ae9e1faefc6c),
    pid: 2,
};
const DEVPROP_TYPE_GUID: u32 = 13;
const DEVPROP_TYPE_STRING: u32 = 18;
const SYSTEM_CONTAINER: GUID = GUID::from_u128(0x00000000_0000_0000_ffff_ffffffffffff);

fn container(node: u32) -> Option<GUID> {
    let mut id = GUID::zeroed();
    let mut kind = 0;
    let mut bytes = size_of::<GUID>() as u32;
    // SAFETY: only accept exactly one GUID in the supplied GUID-sized buffer.
    let result = unsafe {
        CM_Get_DevNode_PropertyW(
            node,
            &CONTAINER_ID,
            &mut kind,
            (&raw mut id).cast(),
            &mut bytes,
            0,
        )
    };
    if result != CR_SUCCESS {
        return None;
    }
    checked_container(kind, bytes, id)
}

fn checked_container(kind: u32, bytes: u32, id: GUID) -> Option<GUID> {
    (kind == DEVPROP_TYPE_GUID
        && bytes == size_of::<GUID>() as u32
        && id != GUID::zeroed()
        && id != SYSTEM_CONTAINER)
        .then_some(id)
}

fn parent(node: u32) -> Option<u32> {
    let mut up = 0;
    (unsafe { CM_Get_Parent(&mut up, node, 0) } == CR_SUCCESS).then_some(up)
}

fn usb_dualsense(instance: &str) -> bool {
    let upper = instance.to_ascii_uppercase();
    let Some((model, serial)) = upper
        .strip_prefix("USB\\VID_")
        .and_then(|s| s.split_once('\\'))
    else {
        return false;
    };
    let Some((vid, pid)) = model.split_once("&PID_") else {
        return false;
    };
    !serial.is_empty()
        && !serial.contains('\\')
        && vid.len() == 4
        && pid.len() == 4
        && matches!((u16::from_str_radix(vid, 16), u16::from_str_radix(pid, 16)),
            (Ok(v), Ok(p)) if Sony::of(v, p) == Some(Sony::DualSense))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Controller {
    composite: u32,
    container: GUID,
}

/// HID collection -> USB HID interface -> physical Sony USB composite.
pub(super) fn active() -> Option<Controller> {
    let Ok([path]) = <[_; 1]>::try_from(wired_dualsense_paths()) else {
        return None;
    };
    from_hid_path(path)
}

pub(super) fn from_hid_path(mut path: Vec<u16>) -> Option<Controller> {
    if path.is_empty() || path.contains(&0) {
        return None;
    }
    path.push(0);
    let mut id = [0u16; MAX_DEVICE_ID_LEN as usize];
    let mut kind = 0;
    let mut bytes = size_of_val(&id) as u32;
    let mut hid = 0;
    // SAFETY: NUL-terminated interface path, byte count for a UTF-16 buffer.
    // Only locate present devices and never pass a null/empty ID (the root).
    unsafe {
        if CM_Get_Device_Interface_PropertyW(
            path.as_ptr(),
            &INSTANCE_ID,
            &mut kind,
            id.as_mut_ptr().cast(),
            &mut bytes,
            0,
        ) != CR_SUCCESS
            || kind != DEVPROP_TYPE_STRING
            || id[0] == 0
            || !id.contains(&0)
            || CM_Locate_DevNodeW(&mut hid, id.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS
        {
            return None;
        }
    }
    let composite = parent(parent(hid)?)?;
    let mut usb = [0u16; MAX_DEVICE_ID_LEN as usize];
    if unsafe { CM_Get_Device_IDW(composite, usb.as_mut_ptr(), MAX_DEVICE_ID_LEN, 0) } != CR_SUCCESS
    {
        return None;
    }
    let end = usb.iter().position(|&c| c == 0)?;
    let id = container(hid)?;
    (usb_dualsense(&String::from_utf16(&usb[..end]).ok()?) && container(composite)? == id)
        .then_some(Controller {
            composite,
            container: id,
        })
}

/// MMDevice endpoint -> USB audio interface -> the same physical composite.
/// Read ContainerId from the endpoint's own PnP devnode, not its friendly name.
pub(super) fn identity(device: &IMMDevice) -> Option<Controller> {
    let node = endpoint_node(device).or_else(|| property_node(device))?;
    let interface = parent(node)?;
    let composite = parent(interface)?;
    let id = container(node)?;
    // The endpoint must be backed by the same physical USB composite as
    // the open HID collection. Never accept a name or a container alone.
    (container(interface)? == id && container(composite)? == id).then_some(Controller {
        composite,
        container: id,
    })
}

// Windows may expose VT_EMPTY for PKEY_Device_InstanceId on every render
// endpoint. The software devnode uses the complete opaque MMDevice ID.
fn endpoint_instance(id: &[u16]) -> Option<Vec<u16>> {
    if id.is_empty() || id.contains(&0) || id.contains(&(b'\\' as u16)) {
        return None;
    }
    let prefix = "SWD\\MMDEVAPI\\";
    if id.len() >= MAX_DEVICE_ID_LEN as usize - prefix.len() {
        return None;
    }
    Some(
        prefix
            .encode_utf16()
            .chain(id.iter().copied())
            .chain([0])
            .collect(),
    )
}

fn endpoint_node(device: &IMMDevice) -> Option<u32> {
    // SAFETY: GetId transfers a CoTaskMem-allocated NUL-terminated string.
    // Copy it before freeing, including on malformed/oversize IDs.
    let instance = unsafe {
        let id = device.GetId().ok()?;
        if id.is_null() {
            return None;
        }
        let instance = endpoint_instance(id.as_wide());
        CoTaskMemFree(Some(id.0.cast()));
        instance?
    };
    let mut node = 0;
    (unsafe { CM_Locate_DevNodeW(&mut node, instance.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) }
        == CR_SUCCESS)
        .then_some(node)
}

fn property_node(device: &IMMDevice) -> Option<u32> {
    let mut node = 0;
    // SAFETY: the typed string stays owned by the PROPVARIANT until cleared.
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let mut value = store.GetValue(&INSTANCE_ID).ok()?;
        let inner = &value.Anonymous.Anonymous;
        let located = inner.vt == VT_LPWSTR
            && !inner.Anonymous.pwszVal.is_null()
            && *inner.Anonymous.pwszVal.0 != 0
            && CM_Locate_DevNodeW(
                &mut node,
                inner.Anonymous.pwszVal.0,
                CM_LOCATE_DEVNODE_NORMAL,
            ) == CR_SUCCESS;
        let _ = PropVariantClear(&mut value);
        if !located {
            return None;
        }
    }
    Some(node)
}

pub(super) fn unique<D>(
    target: Controller,
    candidates: impl IntoIterator<Item = (D, Option<Controller>)>,
) -> Result<D, &'static str> {
    let mut found = candidates
        .into_iter()
        .filter_map(|(device, id)| (id == Some(target)).then_some(device));
    let only = found
        .next()
        .ok_or("no active playback endpoint on the same USB composite and container")?;
    if found.next().is_some() {
        return Err("multiple matching DualSense playback endpoints");
    }
    Ok(only)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mmdevice_id_is_not_parsed_or_used_as_a_free_form_device_path() {
        let id = "{0.0.0.00000000}.{01234567-89ab-cdef-0123-456789abcdef}";
        let key = endpoint_instance(&id.encode_utf16().collect::<Vec<_>>()).unwrap();
        assert_eq!(
            String::from_utf16(&key).unwrap(),
            format!("SWD\\MMDEVAPI\\{id}\0")
        );
        assert!(endpoint_instance(&[]).is_none());
        assert!(endpoint_instance(&[1, 0, 2]).is_none());
        assert!(endpoint_instance(&[b'\\' as u16, 42]).is_none());
        assert!(endpoint_instance(&[1; MAX_DEVICE_ID_LEN as usize]).is_none());
    }

    #[test]
    fn container_must_be_a_device_specific_guid() {
        let id = GUID::from_u128(1);
        assert_eq!(checked_container(DEVPROP_TYPE_GUID, 16, id), Some(id));
        assert_eq!(checked_container(DEVPROP_TYPE_STRING, 16, id), None);
        assert_eq!(checked_container(DEVPROP_TYPE_GUID, 15, id), None);
        assert_eq!(
            checked_container(DEVPROP_TYPE_GUID, 16, GUID::zeroed()),
            None
        );
        assert_eq!(
            checked_container(DEVPROP_TYPE_GUID, 16, SYSTEM_CONTAINER),
            None
        );
    }

    #[test]
    fn only_physical_sony_dualsense_composites_qualify() {
        assert!(usb_dualsense(r"USB\VID_054C&PID_0CE6\1"));
        assert!(usb_dualsense(r"usb\vid_054c&pid_0df2\2"));
        for id in [
            r"ROOT\VID_054C&PID_0CE6\1",
            r"HID\VID_054C&PID_0CE6\1",
            r"USB\VID_054C&PID_09CC\1",
            r"USB\VID_054C&PID_0CE6&MI_03\1",
            r"USB\VID_045E&PID_0CE6\1",
            r"USB\VID_054C&PID_0CE60\1",
            "DualSense",
        ] {
            assert!(!usb_dualsense(id), "{id}");
        }
    }

    #[test]
    fn reject_missing_ambiguous_and_virtual_endpoints_even_with_a_shared_container() {
        let pad = Controller {
            composite: 7,
            container: GUID::from_u128(1),
        };
        let virtual_device = Controller {
            composite: 8,
            ..pad
        };
        let other_pad = Controller {
            container: GUID::from_u128(2),
            ..pad
        };
        let candidates = [(0, None), (1, Some(virtual_device)), (2, Some(other_pad))];
        let missing = unique(pad, candidates).unwrap_err();
        assert_eq!(
            unique(pad, candidates.into_iter().chain([(3, Some(pad))])),
            Ok(3)
        );
        let ambiguous = unique(pad, [(1, Some(pad)), (2, Some(pad))]).unwrap_err();
        assert_ne!(missing, ambiguous);
    }
}

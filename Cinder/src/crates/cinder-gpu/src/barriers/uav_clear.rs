//! A narrow alternative to a zero copy. All fallible work precedes recording.
use super::{
    ACCESS_UNORDERED_ACCESS, HostList, LAYOUT_DIRECT_UNORDERED_ACCESS, LAYOUT_UNORDERED_ACCESS, SYNC_ALL, SYNC_SPLIT,
    Texture, WHOLE,
};
use windows::{
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::*},
    core::Interface,
};

fn eligible(t: Texture, d: &D3D12_RESOURCE_DESC) -> bool {
    matches!(d.Format, DXGI_FORMAT_R32_UINT | DXGI_FORMAT_R32_FLOAT)
        && d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && d.SampleDesc.Count == 1
        && d.SampleDesc.Quality == 0
        && d.DepthOrArraySize == 1
        && d.MipLevels == 1
        && d.Flags == D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
        && t.flags == 1
        && t.sync[1] != 0
        && t.sync.iter().all(|s| s & SYNC_SPLIT == 0)
        && t.access[1] == ACCESS_UNORDERED_ACCESS
        && matches!(t.layout[1], LAYOUT_UNORDERED_ACCESS | LAYOUT_DIRECT_UNORDERED_ACCESS)
        && (t.sub == WHOLE || t.sub == [0; 6] || t.sub == [0, 1, 0, 1, 0, 1])
}

/// Remove an index only after both descriptors and all lifetime holds
/// have succeeded. Repeated mentions require the original chain analysis.
pub(super) fn select<T>(
    textures: &[Texture],
    copied: &mut Vec<usize>,
    mut prepare: impl FnMut(Texture) -> Option<T>,
) -> Vec<T> {
    let mut clears = Vec::new();
    copied.retain(|&i| {
        let t = textures[i];
        if textures.iter().filter(|e| e.resource == t.resource).count() != 1 {
            return true;
        }
        let Some(clear) = prepare(t) else {
            return true;
        };
        clears.push(clear);
        false
    });
    clears
}

pub(super) struct Clear {
    t: Texture,
    resource: ID3D12Resource,
    uint: bool,
    cpu: D3D12_CPU_DESCRIPTOR_HANDLE,
    gpu: D3D12_GPU_DESCRIPTOR_HANDLE,
}

pub(super) fn prepare(list: &HostList, state: &mut crate::draw::State, t: Texture) -> Option<Clear> {
    let device = &crate::host::host()?.device;
    // SAFETY: the title read batch holds this host texture until recording finishes.
    let resource = unsafe { ID3D12Resource::from_raw_borrowed(&t.resource) }?;
    // SAFETY: live texture.
    let d = unsafe { resource.GetDesc() };
    if !eligible(t, &d) {
        return None;
    }
    let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT {
        Format: d.Format,
        ..Default::default()
    };
    // SAFETY: the feature struct and its size match the query.
    unsafe {
        device.CheckFeatureSupport(
            D3D12_FEATURE_FORMAT_SUPPORT,
            std::ptr::from_mut(&mut support).cast(),
            size_of_val(&support) as u32,
        )
    }
    .ok()?;
    if !support
        .Support1
        .contains(D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW)
        || !support.Support2.contains(D3D12_FORMAT_SUPPORT2_UAV_TYPED_STORE)
    {
        return None;
    }
    let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    // SAFETY: one CPU-only view, no shader-visible flag.
    let heap: ID3D12DescriptorHeap = unsafe {
        device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
            Type: kind,
            NumDescriptors: 1,
            ..Default::default()
        })
    }
    .ok()?;
    let (visible, gpu) = state.clear_slot(list)?;
    // SAFETY: an unambiguous single-slice, single-mip typed view. Both
    // handles are dedicated, and both heaps and the resource outlive execution.
    let cpu = unsafe {
        let cpu = heap.GetCPUDescriptorHandleForHeapStart();
        device.CreateUnorderedAccessView(resource, None, None, cpu);
        device.CopyDescriptorsSimple(1, visible, cpu, kind);
        cpu
    };
    list.hold(Box::new((heap, resource.clone())));
    Some(Clear {
        t,
        resource: resource.clone(),
        uint: d.Format == DXGI_FORMAT_R32_UINT,
        cpu,
        gpu,
    })
}

impl Clear {
    pub(super) fn record(self, list: &HostList) {
        let t = self.t;
        let sync = D3D12_BARRIER_SYNC_CLEAR_UNORDERED_ACCESS_VIEW.0 as u32;
        let order = |sync| {
            super::record(
                &list.list7,
                &[],
                &[Texture {
                    sync,
                    access: [ACCESS_UNORDERED_ACCESS; 2],
                    layout: [t.layout[1]; 2],
                    flags: 0,
                    ..t
                }],
            )
        };
        order([SYNC_ALL, sync]);
        // SAFETY: the original discard transitioned to UAV. The matching
        // visible and non-visible descriptors were both reserved in prepare.
        unsafe {
            if self.uint {
                list.list7
                    .ClearUnorderedAccessViewUint(self.gpu, self.cpu, &self.resource, &[0; 4], &[]);
            } else {
                list.list7
                    .ClearUnorderedAccessViewFloat(self.gpu, self.cpu, &self.resource, &[0.; 4], &[]);
            }
        }
        order([sync, t.sync[1]]);
    }
}

#[test]
fn uav_clear_copied_subset() {
    let mut t = Texture {
        sync: [SYNC_ALL; 2],
        access: [0, ACCESS_UNORDERED_ACCESS],
        layout: [u32::MAX, LAYOUT_UNORDERED_ACCESS],
        resource: std::ptr::null_mut(),
        sub: WHOLE,
        flags: 1,
    };
    let mut d = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Format: DXGI_FORMAT_R32_UINT,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    assert!(eligible(t, &d));
    for f in [DXGI_FORMAT_R32_TYPELESS, DXGI_FORMAT_D32_FLOAT, DXGI_FORMAT_NV12] {
        d.Format = f;
        assert!(!eligible(t, &d));
    }
    d.Format = DXGI_FORMAT_R32_FLOAT;
    assert!(eligible(t, &d));
    d.SampleDesc.Count = 2;
    assert!(!eligible(t, &d));
    d.SampleDesc.Count = 1;
    t.sync[0] = SYNC_SPLIT;
    assert!(!eligible(t, &d));
    t.sync[0] = SYNC_ALL;
    t.sub = [0, 2, 0, 1, 0, 1];
    assert!(!eligible(t, &d));
    t.sub = WHOLE;
    t.layout[1] = 0;
    assert!(!eligible(t, &d));
}

#[test]
fn uav_clear_exhaustion_and_repeated_resources_keep_copy_order() {
    let t = |id| Texture {
        sync: [SYNC_ALL; 2],
        access: [0, ACCESS_UNORDERED_ACCESS],
        layout: [u32::MAX, LAYOUT_UNORDERED_ACCESS],
        resource: std::ptr::without_provenance_mut(id),
        sub: WHOLE,
        flags: 1,
    };
    let textures = [t(1), t(2), t(3), t(2), t(4)];
    let mut copy = vec![0, 1, 2, 3, 4];
    assert!(select::<usize>(&textures, &mut copy, |_| None).is_empty());
    assert_eq!(copy, [0, 1, 2, 3, 4]);
    let cleared = select(&textures, &mut copy, |t| {
        let id = t.resource as usize;
        assert_ne!(id, 2);
        (id != 3).then_some(id)
    });
    assert_eq!(cleared, [1, 4]);
    assert_eq!(copy, [1, 2, 3]);
}

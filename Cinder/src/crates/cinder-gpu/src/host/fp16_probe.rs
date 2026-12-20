//! D3D12 execution for the #232 and #325 startup probes.
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC};
use windows::core::{Error, Interface};

use cinder_shader::emit::{ROOT_CBV_SPACE, fp16_probe::{SLOT, IN, OUT, GROUP}};
/// How long the device may take. The work is a few microseconds; a device that is lost, or one
/// another process keeps busy this long, is taken as one that gives a wrong answer.
const PATIENCE: Duration = Duration::from_secs(2);

#[test]
fn startup_probes_dispatch_and_read_back_on_a_device() {
    use cinder_shader::emit::fp16_probe;
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
    let mut device: Option<ID3D12Device> = None;
    // SAFETY: create a standalone test device on the default adapter.
    if unsafe { D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device) }.is_err() {
        eprintln!("no D3D12 device available");
        return;
    }
    let device = device.unwrap();
    let dispatch = |code: &[u8], input: &[u32], out, groups| {
        let words = run(&device, None, code, input, out, groups).expect("probe dispatch");
        assert_eq!(words.len(), out);
        Ok(words)
    };
    // Different rounding is a valid outcome. It disables the corresponding optimization.
    eprintln!("RTZ probe result {:?}", fp16_probe::check_rtz(dispatch));
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS4::default();
    // SAFETY: the size and pointer both refer to OPTIONS4.
    if unsafe {
        device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS4, (&raw mut options).cast(), size_of_val(&options) as u32)
    }.is_ok() && options.Native16BitShaderOpsSupported.as_bool() {
        eprintln!("native FP16 probe result {:?}", fp16_probe::check_native(dispatch));
    }
}

fn buffer(
    device: &ID3D12Device,
    bytes: usize,
    heap: D3D12_HEAP_TYPE,
    state: D3D12_RESOURCE_STATES,
) -> windows::core::Result<ID3D12Resource> {
    let heap = D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes as u64,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT_UNKNOWN,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: if heap.Type == D3D12_HEAP_TYPE_DEFAULT {
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
        } else {
            D3D12_RESOURCE_FLAG_NONE
        },
        ..Default::default()
    };
    let mut made = None;
    // SAFETY: the descriptions and the out pointer are live locals.
    unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made)? };
    made.ok_or_else(Error::empty)
}

/// Runs the compute shader `code` in `groups` thread groups on `queue` of `device` (`None`: one
/// of its own), and waits: `input` is behind the raw root SRV of [`SLOT`], and `out` dwords are
/// read back from its root UAV.
pub(super) fn run(
    device: &ID3D12Device,
    queue: Option<&ID3D12CommandQueue>,
    code: &[u8],
    input: &[u32],
    out: usize,
    groups: u32,
) -> Result<Vec<u32>, String> {
    let root = root_signature(device).map_err(|e| format!("no root signature: {e}"))?;
    let err = |e: Error| e.to_string();
    let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
        // SAFETY: a borrowed pointer, which the description never releases.
        pRootSignature: unsafe { std::mem::transmute_copy(&root) },
        CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
        ..Default::default()
    };
    // SAFETY: `desc` points at the live `root` and `code`.
    let pso: ID3D12PipelineState =
        unsafe { device.CreateComputePipelineState(&desc) }.map_err(|e| format!("no pipeline: {e}"))?;
    // Every thread of the last group reads a record, and a root view has no bounds: the records
    // past `input` are zeros.
    let records = size_of_val(input).next_multiple_of(4 * IN * GROUP as usize);
    let upload =
        buffer(device, records, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ).map_err(err)?;
    // The dispatch writes a whole group's results.
    let bytes = (4 * out).next_multiple_of(4 * OUT * GROUP as usize);
    let results = buffer(device, bytes, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON).map_err(err)?;
    let back = buffer(device, bytes, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST).map_err(err)?;
    // SAFETY: plain D3D12 calls with a live description.
    let queue = match queue {
        Some(queue) => queue.clone(),
        None => unsafe {
            device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                Type: D3D12_COMMAND_LIST_TYPE_COMPUTE,
                ..Default::default()
            })
        }
        .map_err(err)?,
    };
    // SAFETY: a plain getter.
    let kind = unsafe { queue.GetDesc() }.Type;
    // SAFETY: plain D3D12 calls on live objects. The mapping of `upload` spans `input`, whose
    // bytes it takes. The list names only objects that live until `finished` returns, or
    // for good where it fails.
    let (allocator, list, fence) = unsafe {
        let mut p = std::ptr::null_mut();
        upload.Map(0, None, Some(&mut p)).map_err(err)?;
        std::ptr::copy_nonoverlapping(input.as_ptr(), p.cast::<u32>(), input.len());
        upload.Unmap(0, None);
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(kind).map_err(err)?;
        let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, kind, &allocator, &pso).map_err(err)?;
        list.SetComputeRootSignature(&root);
        list.SetComputeRootShaderResourceView(0, upload.GetGPUVirtualAddress());
        list.SetComputeRootUnorderedAccessView(1, results.GetGPUVirtualAddress());
        list.Dispatch(groups, 1, 1);
        // (from the state a buffer in COMMON is promoted to by the dispatch)
        list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
            Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
            Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
            Anonymous: D3D12_RESOURCE_BARRIER_0 {
                Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                    pResource: std::mem::transmute_copy(&results),
                    Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                    StateBefore: D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                    StateAfter: D3D12_RESOURCE_STATE_COPY_SOURCE,
                }),
            },
        }]);
        list.CopyBufferRegion(&back, 0, &results, 0, bytes as u64);
        list.Close().map_err(err)?;
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(err)?;
        queue.ExecuteCommandLists(&[Some(list.cast().map_err(err)?)]);
        (allocator, list, fence)
    };
    if let Err(why) = finished(device, &queue, &fence) {
        // The GPU may still use them: never released, once in a process's life.
        std::mem::forget((root, pso, upload, results, back, queue, allocator, list, fence));
        return Err(why);
    }
    // SAFETY: the GPU is done with `back`, and the mapping spans its `bytes`, at least `out`
    // dwords, all written by the copy.
    unsafe {
        let mut p = std::ptr::null_mut();
        back.Map(0, None, Some(&mut p)).map_err(err)?;
        let got = std::slice::from_raw_parts(p.cast::<u32>(), out).to_vec();
        back.Unmap(0, Some(&D3D12_RANGE::default()));
        Ok(got)
    }
}

/// Waits until `queue` has done what it was given, at most [`PATIENCE`].
fn finished(device: &ID3D12Device, queue: &ID3D12CommandQueue, fence: &ID3D12Fence) -> Result<(), String> {
    // SAFETY: plain D3D12 calls on live objects.
    unsafe { queue.Signal(fence, 1) }.map_err(|e| e.to_string())?;
    let start = Instant::now();
    loop {
        // SAFETY: as above. A removed device reads `u64::MAX` here.
        match unsafe { fence.GetCompletedValue() } {
            0 => {}
            u64::MAX => {
                // SAFETY: as above.
                let why = unsafe { device.GetDeviceRemovedReason() }.map_or_else(|e| e.to_string(), |()| String::new());
                return Err(format!("the device was removed: {why}"));
            }
            _ => return Ok(()),
        }
        if start.elapsed() > PATIENCE {
            return Err(format!("no answer in {} s", PATIENCE.as_secs()));
        }
        // Usually done in well under a millisecond, so without giving up the time slice first.
        if start.elapsed() < Duration::from_millis(1) {
            std::thread::yield_now();
        } else {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

fn root_signature(device: &ID3D12Device) -> windows::core::Result<ID3D12RootSignature> {
    let params = [D3D12_ROOT_PARAMETER_TYPE_SRV, D3D12_ROOT_PARAMETER_TYPE_UAV].map(|kind| D3D12_ROOT_PARAMETER {
        ParameterType: kind,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: u32::from(SLOT), RegisterSpace: ROOT_CBV_SPACE },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    });
    let desc = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: params.len() as u32,
        pParameters: params.as_ptr(),
        ..Default::default()
    };
    let mut blob: Option<ID3DBlob> = None;
    // SAFETY: `desc` points at the live `params`; the blob's bytes are read while it lives.
    unsafe {
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
        let blob = blob.ok_or_else(Error::empty)?;
        let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        device.CreateRootSignature(0, bytes)
    }
}

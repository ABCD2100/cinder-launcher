//! Short strips from the scene, FSR result and presented picture. The CPU
//! only sees completed readbacks, never waits for the GPU, and saves no images.
//! Absolute values in different transfer functions are not comparable.
use std::sync::{Arc, Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use windows::Win32::Graphics::{Direct3D12::*, Dxgi::Common::*};
use windows::core::Interface;
use crate::host::{Host, HostList};
use crate::barriers;

const STRIP: usize = 64;
const POINTS: usize = 5;
const PITCH: usize = 512;
const BYTES: usize = POINTS * PITCH;
const LIMIT: usize = 48;

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("CINDER_LIGHT_TRACE").as_deref() == Ok("1")
        && crate::host::host_if_initialized().is_some_and(Host::is_rdna3))
}

#[derive(Default)]
struct Pool {
    free: Vec<ID3D12Resource>,
    allocated: usize,
    ready: Vec<Sample>,
}

static POOL: std::sync::LazyLock<Mutex<Pool>> = std::sync::LazyLock::new(Default::default);
static LOST: AtomicU64 = AtomicU64::new(0);
static ACTIVE: AtomicBool = AtomicBool::new(false);

struct Sample {
    target: ID3D12Resource,
    format: DXGI_FORMAT,
    stage: &'static str,
    frame: u64,
    us: u64,
}

// Held by a recorded list until reset or by the present retirement queue.
// Never map an unsubmitted list or recycle the destination while in flight.
struct Ticket(Option<Sample>, Arc<AtomicBool>);
impl Drop for Ticket {
    fn drop(&mut self) {
        let Some(sample) = self.0.take() else { return };
        let mut pool = POOL.lock().unwrap_or_else(|e| e.into_inner());
        if self.1.load(std::sync::atomic::Ordering::Acquire) {
            pool.ready.push(sample);
        } else {
            pool.free.push(sample.target);
        }
    }
}

fn buffer(host: &Host) -> Option<ID3D12Resource> {
    {
        let mut p = POOL.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = p.free.pop() { return Some(t); }
        if p.allocated >= LIMIT { return None; }
        p.allocated += 1;
    }
    let result = host.read_back_buffer(crate::hostmem::Pool::ReadBack, BYTES as u64);
    if result.is_none() {
        POOL.lock().unwrap_or_else(|e| e.into_inner()).allocated -= 1;
    }
    result
}

fn stride(fmt: DXGI_FORMAT) -> Option<usize> {
    match fmt {
        DXGI_FORMAT_R16G16B16A16_FLOAT => Some(8),
        DXGI_FORMAT_R9G9B9E5_SHAREDEXP | DXGI_FORMAT_R11G11B10_FLOAT |
        DXGI_FORMAT_R10G10B10A2_UNORM | DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB |
        DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => Some(4),
        _ => None,
    }
}

fn luma(fmt: DXGI_FORMAT, pixel: &[u8]) -> Option<f32> {
    let w = u32::from_le_bytes(pixel.get(..4)?.try_into().ok()?);
    let rgb = match fmt {
        DXGI_FORMAT_R16G16B16A16_FLOAT => {
            if pixel.len() < 8 { return None; }
            [0, 2, 4].map(|i| crate::capture::half(u16::from_le_bytes([pixel[i],pixel[i+1]])))
        }
        DXGI_FORMAT_R9G9B9E5_SHAREDEXP => {
            let scale = 2f32.powi((w >> 27) as i32 - 24);
            [0u32,9,18].map(|n| ((w >> n) & 511) as f32 * scale)
        }
        DXGI_FORMAT_R11G11B10_FLOAT => [
            crate::capture::small_float(w & 2047, 6),
            crate::capture::small_float((w >> 11) & 2047, 6),
            crate::capture::small_float(w >> 22, 5),
        ],
        DXGI_FORMAT_R10G10B10A2_UNORM => [0u32,10,20].map(|n| ((w >> n) & 1023) as f32 / 1023.0),
        DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => [0,1,2].map(|i| pixel[i] as f32 / 255.0),
        DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => [2,1,0].map(|i| pixel[i] as f32 / 255.0),
        _ => return None,
    };
    let y = rgb[0] * 0.2126 + rgb[1] * 0.7152 + rgb[2] * 0.0722;
    y.is_finite().then_some(y.max(0.0))
}

fn read(sample: &Sample) -> Option<f32> {
    let bytes = stride(sample.format)?;
    let mut ptr = std::ptr::null_mut();
    // SAFETY: the ticket has retired, the buffer is BYTES bytes, and
    // only the written STRIP pixels of each row are inspected.
    unsafe {
        sample.target.Map(0, Some(&D3D12_RANGE { Begin: 0, End: BYTES }), Some(&mut ptr)).ok()?;
        if ptr.is_null() { return None; }
        let mut values = [0f32; POINTS];
        let mut valid = true;
        for (i, out) in values.iter_mut().enumerate() {
            let row = std::slice::from_raw_parts(ptr.cast::<u8>().add(i * PITCH), bytes * STRIP);
            let mut count = 0;
            for y in row.chunks_exact(bytes).filter_map(|p| luma(sample.format, p)) {
                *out += y;
                count += 1;
            }
            if count == 0 { valid = false; } else { *out /= count as f32; }
        }
        sample.target.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
        values.sort_unstable_by(f32::total_cmp);
        valid.then_some(values[POINTS / 2])
    }
}

fn drain() {
    // No driver calls while holding the pool lock.
    loop {
        let entry = POOL.lock().unwrap_or_else(|e| e.into_inner()).ready.pop();
        let Some(s) = entry else { break };
        if let Some(y) = read(&s) {
            batch(format_args!("{}:{}:{}:{}:{:.6}", s.stage, s.frame, s.us, s.format.0, y));
        } else {
            LOST.fetch_add(1, Relaxed);
        }
        POOL.lock().unwrap_or_else(|e| e.into_inner()).free.push(s.target);
    }
}

// Compact chronological keys allow joining samples even if lists retire out of order.
fn batch(entry: std::fmt::Arguments<'_>) {
    use std::fmt::Write;
    static LOG: Mutex<String> = Mutex::new(String::new());
    let mut line = LOG.lock().unwrap_or_else(|e| e.into_inner());
    let _ = write!(&mut *line, " {entry}");
    if line.len() >= 1024 {
        tracing::info!(lost = LOST.load(Relaxed), "lighting samples:{}", *line);
        line.clear();
    }
}

fn record(host: &Host, list: &HostList, texture: &ID3D12Resource, size: [u32;2], stage: &'static str, frame: u64) -> Option<Ticket> {
    // SAFETY: caller holds the source and provides the current subresource state.
    let d = unsafe { texture.GetDesc() };
    let [width,height] = size;
    if width < STRIP as u32 || height == 0 || width as u64 > d.Width || height > d.Height
        || d.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D || d.SampleDesc.Count != 1
        || d.DepthOrArraySize != 1 || stride(d.Format).is_none()
    {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::info!(stage, fmt = d.Format.0, ?size, "lighting: unsupported sample"));
        return None;
    }
    let target = buffer(host)?;
    let sample = Sample { target, format: d.Format, stage, frame, us: crate::host::now_us() };
    // FSR leaves its result writable. Return it to that same layout before
    // the next consumer. Input and presentation callers supply copy-readable textures.
    let moved = (stage == "out").then(|| barriers::around(texture, [0;6],
        barriers::LAYOUT_UNORDERED_ACCESS, barriers::ACCESS_COPY_SOURCE));
    if let Some([a,_]) = &moved {
        barriers::record_textures(&list.list, std::slice::from_ref(a));
    }
    // SAFETY: non-owning COM references, one in-bounds strip per aligned
    // footprint. Both resources live through list retirement.
    unsafe {
        let src = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(texture),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        for (i,(x,y)) in [(1,1),(3,1),(2,2),(1,3),(3,3)].into_iter().enumerate() {
            let left = (width - STRIP as u32) * x / 4;
            let top = (height - 1) * y / 4;
            let area = D3D12_BOX { left, top, front: 0, right: left + STRIP as u32, bottom: top+1, back: 1 };
            let fp = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: (i * PITCH) as u64,
                Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                    Format: d.Format, Width: STRIP as u32, Height: 1, Depth: 1, RowPitch: PITCH as u32,
                },
            };
            let dst = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&sample.target),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: fp },
            };
            list.list.CopyTextureRegion(&dst, 0, 0, 0, &src, Some(&area));
        }
    }
    if let Some([_,b]) = &moved {
        barriers::record_textures(&list.list, std::slice::from_ref(b));
    }
    Some(Ticket(Some(sample), Arc::new(AtomicBool::new(false))))
}

pub(super) fn scene(list: &HostList, name: crate::object::This, texture: &ID3D12Resource,
    size: [u32;2], stage: &'static str, frame: u64) {
    if !enabled() { return; }
    ACTIVE.store(true, Relaxed);
    let Some(host) = crate::host::host_if_initialized() else { return };
    let Some(tex) = crate::resource::host_copy_made(name) else { LOST.fetch_add(1, Relaxed); return };
    let state = if stage == "in" { crate::host::TEXTURE_READ } else { 0x8 };
    if tex.texture.as_raw() != texture.as_raw() || tex.rest().is_some() || list.last_use(&tex) != Some(state) {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::info!(stage, last = ?list.last_use(&tex), rest = ?tex.rest(), "lighting: unverified layout"));
        LOST.fetch_add(1, Relaxed);
        return;
    }
    let Some(ticket) = record(host, list, texture, size, stage, frame) else { LOST.fetch_add(1, Relaxed); return };
    let submitted = ticket.1.clone();
    list.defer_host(move || submitted.store(true, std::sync::atomic::Ordering::Release));
    list.hold(Box::new(ticket));
}

pub(crate) fn active() -> bool { ACTIVE.load(Relaxed) }

pub(crate) fn presenting(host: &Host, list: &HostList, texture: &ID3D12Resource, size: [u32;2], frame: u64) -> Option<impl Send + 'static> {
    if !ACTIVE.load(Relaxed) { return None; }
    drain();
    let ticket = record(host, list, texture, size, "present", frame)?;
    ticket.1.store(true, std::sync::atomic::Ordering::Release);
    Some(ticket)
}

pub(super) fn metadata(frame: u64, d: &super::DispatchUpscale, copied: u8, rejected: u8, status: u32) {
    if !enabled() { return; }
    let absent = d.resources.iter().enumerate().fold(0u8, |m,(i,r)| m | ((r.resource.is_null() as u8) << i));
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| tracing::info!(
        "lighting: in/out/present:frame:us:DXGI:median; fsr:frame:us:render:preExposure:reset:missing:copied:rejected:status:sharpness:jitterXY"
    ));
    batch(format_args!("fsr:{frame}:{}:{}x{}:{}:{}:{absent}:{copied}:{rejected}:{status}:{:.2}:{:.3},{:.3}",
        crate::host::now_us(), d.render[0], d.render[1], d.pre_exposure, d.reset, d.sharpness, d.jitter[0], d.jitter[1]));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires hardware D3D12 with enhanced barriers"]
    fn strips_round_trip_on_hardware() {
        let host = crate::host::host().expect("D3D12 host");
        let fmt = DXGI_FORMAT_R8G8B8A8_UNORM;
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D, Width: 128, Height: 48,
            DepthOrArraySize: 1, MipLevels: 1, Format: fmt, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, ..Default::default()
        };
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT, CreationNodeMask: 1, VisibleNodeMask: 1, ..Default::default()
        };
        let mut tex: Option<ID3D12Resource> = None;
        // SAFETY: one live texture, transitioned back to COPY_SOURCE for a second check.
        unsafe {
            host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc,
                D3D12_RESOURCE_STATE_COPY_DEST, None, &mut tex).unwrap();
        }
        let tex = tex.unwrap();
        for (i, value) in [0u8,128,255].into_iter().enumerate() {
            let list = host.new_list().unwrap();
            let (up, ptr) = host.upload_buffer(crate::hostmem::Pool::Upload, 512*48).unwrap();
            // SAFETY: each row fits the upload allocation, all resources stay
            // live until the synchronous execute has finished.
            unsafe {
                ptr.write_bytes(value, 512*48);
                let src = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&up), Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                        PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                            Offset: 0, Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                                Format: fmt, Width: 128, Height: 48, Depth: 1, RowPitch: 512,
                            },
                        },
                    },
                };
                let dst = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&tex), Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
                };
                if i != 0 {
                    list.list.ResourceBarrier(&[crate::host::transition(&tex,D3D12_RESOURCE_STATE_COPY_SOURCE,D3D12_RESOURCE_STATE_COPY_DEST)]);
                }
                list.list.CopyTextureRegion(&dst,0,0,0,&src,None);
                barriers::fsr_copy_to_compute(&list);
                list.list.ResourceBarrier(&[crate::host::transition(&tex,D3D12_RESOURCE_STATE_COPY_DEST,D3D12_RESOURCE_STATE_UNORDERED_ACCESS)]);
            }
            let out = record(host,&list,&tex,[128,48],"out",i as u64).unwrap();
            // SAFETY: the output read restored the UAV layout.
            unsafe {
                list.list.ResourceBarrier(&[crate::host::transition(&tex,D3D12_RESOURCE_STATE_UNORDERED_ACCESS,D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            }
            let shown = record(host,&list,&tex,[128,48],"present",i as u64).unwrap();
            list.close();
            host.execute(&[&list]);
            for ticket in [&out,&shown] {
                let measured = read(ticket.0.as_ref().unwrap()).unwrap();
                assert!((measured-value as f32/255.0).abs()<0.0001, "{value} -> {measured}");
            }
        }
    }

    #[test]
    fn signal_brightness_preserves_hdr_and_rejects_invalid_pixels() {
        for (fmt,word) in [(DXGI_FORMAT_R9G9B9E5_SHAREDEXP, (16u32<<27)|(256<<18)|(256<<9)|256),
            (DXGI_FORMAT_R11G11B10_FLOAT,(15<<27)|(15<<17)|(15<<6)),
            (DXGI_FORMAT_R10G10B10A2_UNORM,0x3fff_ffff), (DXGI_FORMAT_B8G8R8A8_UNORM,0x00ff_ffff)] {
            assert!((luma(fmt, &word.to_le_bytes()).unwrap()-1.0).abs()<0.0001);
            assert_eq!(luma(fmt, &[0;4]), Some(0.0));
        }
        let half = DXGI_FORMAT_R16G16B16A16_FLOAT;
        assert_eq!(luma(half, &[0,64,0,64,0,64,0,0]), Some(2.0));
        assert_eq!(luma(half, &[0xff;8]), None);
        assert_eq!(luma(half, &[0;4]), None);
        assert_eq!(stride(DXGI_FORMAT_UNKNOWN), None);
        assert!(STRIP * 8 <= PITCH && PITCH % 512 == 0);
    }
}

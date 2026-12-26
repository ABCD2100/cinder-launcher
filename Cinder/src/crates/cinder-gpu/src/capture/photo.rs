//! Single outstanding title screenshot. The caller owns its result buffer;
//! only an owned frame crosses the presenter/encoder boundary.
use anyhow::{Context, Result, ensure};
use std::{
    path::Path,
    sync::{Mutex, mpsc},
    time::Duration,
};
use windows::Win32::{
    Graphics::{Direct3D12::*, Dxgi::Common::*, Imaging::*},
    System::Com::*,
};
use windows::core::HSTRING;

struct Frame {
    w: u32,
    h: u32,
    fmt: DXGI_FORMAT,
    hdr: bool,
    data: Vec<u8>,
}
pub(crate) struct Request(mpsc::SyncSender<Result<Frame>>);
static PENDING: Mutex<Option<Request>> = Mutex::new(None);
static BUSY: Mutex<()> = Mutex::new(());

pub fn shoot(folder: std::path::PathBuf) -> Result<String> {
    let result = request(folder);
    if let Err(e) = &result {
        // Only static, allowlisted errors go on screen. File, driver, and
        // system error details belong in the caller's error log.
        let key = match e.to_string().as_str() {
            "photo queue full" => "photo.busy",
            "window minimized"
            | "no real frame available (minimized, device lost or timeout)"
            | "device lost or photo copy unavailable" => "photo.unavailable",
            _ => "photo.failed",
        };
        crate::overlay::photo_error(cinder_core::i18n::text(key));
    }
    result
}

fn request(folder: std::path::PathBuf) -> Result<String> {
    let _one = BUSY
        .try_lock()
        .map_err(|_| anyhow::anyhow!("photo queue full"))?;
    let (send, receive) = mpsc::sync_channel(1);
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(Request(send));
    let result = receive.recv_timeout(Duration::from_secs(2));
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).take();
    let frame = result.context("no real frame available (minimized, device lost or timeout)")??;
    std::thread::Builder::new()
        .name("photo encoder".into())
        .spawn(move || {
            let copy = frame.hdr && std::env::var("CINDER_PHOTO_HDR_COPY").as_deref() == Ok("1");
            encode(&folder, &frame, copy)
        })?
        .join()
        .map_err(|_| anyhow::anyhow!("photo encoder failed"))?
}

pub(crate) fn take(minimized: bool) -> Option<Request> {
    let req = PENDING.lock().unwrap_or_else(|e| e.into_inner()).take()?;
    if minimized {
        let _ = req.0.try_send(Err(anyhow::anyhow!("window minimized")));
        None
    } else {
        Some(req)
    }
}

fn unpack(rows: &[u8], row: usize, pitch: usize, height: usize) -> Result<Vec<u8>> {
    ensure!(
        height > 0
            && row > 0
            && pitch >= row
            && (height - 1)
                .checked_mul(pitch)
                .and_then(|n| n.checked_add(row))
                .is_some_and(|n| n <= rows.len()),
        "invalid photo row pitch"
    );
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(row * height)?;
    for y in 0..height {
        bytes.extend_from_slice(&rows[y * pitch..y * pitch + row]);
    }
    Ok(bytes)
}

impl Request {
    pub(crate) fn finish(
        self,
        copy: Option<&(ID3D12Resource, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)>,
        hdr: bool,
    ) {
        let read = || -> Result<Frame> {
            let (buffer, layout) = copy.context("device lost or photo copy unavailable")?;
            let f = layout.Footprint;
            let (w, h, fmt) = (f.Width, f.Height, f.Format);
            let bpp = match fmt {
                DXGI_FORMAT_R8G8B8A8_UNORM
                | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB
                | DXGI_FORMAT_R8G8B8A8_TYPELESS
                | DXGI_FORMAT_B8G8R8A8_UNORM
                | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB
                | DXGI_FORMAT_B8G8R8A8_TYPELESS
                | DXGI_FORMAT_R10G10B10A2_UNORM
                | DXGI_FORMAT_R10G10B10A2_TYPELESS => 4,
                DXGI_FORMAT_R16G16B16A16_FLOAT => 8,
                _ => anyhow::bail!("unsupported photo format {}", fmt.0),
            };
            ensure!(
                w > 0 && h > 0 && u64::from(w) * u64::from(h) <= 64 * 1024 * 1024,
                "photo dimensions out of bounds"
            );
            // SAFETY: synchronous Host::execute completed; use the allocated
            // length, which may omit the padding on the final row.
            let data = unsafe {
                let len = buffer.GetDesc().Width;
                ensure!(
                    layout.Offset < len && len <= isize::MAX as u64,
                    "invalid readback size"
                );
                let mut ptr = std::ptr::null_mut();
                buffer.Map(0, None, Some(&mut ptr))?;
                let bytes = std::slice::from_raw_parts(
                    ptr.cast::<u8>().add(layout.Offset as usize),
                    (len - layout.Offset) as usize,
                );
                let data = unpack(bytes, w as usize * bpp, f.RowPitch as usize, h as usize);
                buffer.Unmap(0, None);
                data?
            };
            Ok(Frame {
                w,
                h,
                fmt,
                hdr: hdr || bpp == 8,
                data,
            })
        };
        let _ = self.0.try_send(read());
    }
}

// ST 2084 absolute luminance, normalized to scRGB white (80 nits).
fn pq(v: f32) -> f32 {
    let p = v.powf(32.0 / 2523.0);
    125.0
        * ((p - 3424.0 / 4096.0).max(0.0) / (2413.0 / 128.0 - 2392.0 / 128.0 * p))
            .powf(16384.0 / 2610.0)
}
fn linear([r, g, b]: [f32; 3]) -> [f32; 3] {
    [
        1.660491 * r - 0.587641 * g - 0.072850 * b,
        -0.124550 * r + 1.132900 * g - 0.008349 * b,
        -0.018151 * r - 0.100579 * g + 1.118730 * b,
    ]
}
fn sdr(v: f32) -> u8 {
    let v = v.max(0.0);
    let t = v / (1.0 + v);
    let y = if t <= 0.0031308 {
        12.92 * t
    } else {
        1.055 * t.powf(1.0 / 2.4) - 0.055
    };
    (y * 255.0).round() as u8
}
fn pixels(frame: &Frame, copy: bool) -> Result<(Vec<u8>, Vec<u8>)> {
    let Frame {
        w,
        h,
        fmt,
        hdr,
        ref data,
    } = *frame;
    let wide = fmt == DXGI_FORMAT_R16G16B16A16_FLOAT;
    let ten = matches!(
        fmt,
        DXGI_FORMAT_R10G10B10A2_UNORM | DXGI_FORMAT_R10G10B10A2_TYPELESS
    );
    let bgra = matches!(
        fmt,
        DXGI_FORMAT_B8G8R8A8_UNORM
            | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB
            | DXGI_FORMAT_B8G8R8A8_TYPELESS
    );
    ensure!(!hdr || wide || ten, "HDR transfer function unavailable");
    let n = w as usize * h as usize;
    let stride = if wide { 8 } else { 4 };
    ensure!(n > 0 && n * stride == data.len(), "incomplete photo frame");
    let mut raw = Vec::with_capacity(n * 3 + h as usize);
    let mut half = Vec::with_capacity(if copy { n * 8 } else { 0 });
    let lut: [f32; 1024] = std::array::from_fn(|i| pq(i as f32 / 1023.0));
    for row in data.chunks_exact(w as usize * stride) {
        raw.push(0);
        for p in row.chunks_exact(stride) {
            let rgb = if wide {
                [0, 2, 4].map(|i| super::half(u16::from_le_bytes([p[i], p[i + 1]])))
            } else if ten {
                let word = u32::from_le_bytes(p.try_into()?);
                let v = [0, 10, 20].map(|s| ((word >> s) & 1023u32) as usize);
                if !hdr {
                    raw.extend(v.map(|x| ((x * 255 + 511) / 1023) as u8));
                    continue;
                }
                linear(v.map(|i| lut[i]))
            } else {
                raw.extend(if bgra {
                    [p[2], p[1], p[0]]
                } else {
                    [p[0], p[1], p[2]]
                });
                continue;
            };
            let rgb = rgb.map(|x| if x.is_finite() { x } else { 0.0 });
            raw.extend(rgb.map(sdr));
            if copy {
                for v in rgb.into_iter().chain([1.0]) {
                    half.extend(crate::primitive::f32_to_half(v).to_le_bytes());
                }
            }
        }
    }
    Ok((raw, half))
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
// Field drop order guarantees the WIC factory releases before CoUninitialize().
struct Wic {
    factory: IWICImagingFactory,
    _apartment: Apartment,
}
fn com() -> Result<Wic> {
    // SAFETY: a dedicated worker with one balanced MTA lifetime.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let _apartment = Apartment;
        let factory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        Ok(Wic {
            factory,
            _apartment,
        })
    }
}
fn jxr(path: &Path, w: u32, h: u32, half: &[u8]) -> Result<()> {
    ensure!(
        half.len() == w as usize * h as usize * 8,
        "invalid HDR data"
    );
    let wic = com()?;
    let factory = &wic.factory;
    // SAFETY: COM lives on this thread, row length and buffer size match RGBAHalf.
    unsafe {
        let stream = factory.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(path.as_os_str()), 0x40000000)?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatWmp, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut out = None;
        encoder.CreateNewFrame(&mut out, std::ptr::null_mut())?;
        let out = out.context("WIC missing frame")?;
        out.Initialize(None)?;
        out.SetSize(w, h)?;
        let mut fmt = GUID_WICPixelFormat64bppRGBAHalf;
        out.SetPixelFormat(&mut fmt)?;
        ensure!(
            fmt == GUID_WICPixelFormat64bppRGBAHalf,
            "WIC rejected scRGB RGBAHalf"
        );
        out.WritePixels(h, w * 8, half)?;
        out.Commit()?;
        encoder.Commit()?;
    }
    Ok(())
}

fn encode(dir: &Path, f: &Frame, copy: bool) -> Result<String> {
    use std::io::Write;
    let (raw, half) = pixels(f, copy)?;
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::new();
    header.extend(f.w.to_be_bytes());
    header.extend(f.h.to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    super::chunk(&mut png, b"IHDR", &header);
    super::chunk(&mut png, b"sRGB", &[0]);
    if f.hdr {
        super::chunk(&mut png, b"tEXt", b"Description\0SDR tone mapped from HDR");
    }
    let mut compressed = vec![0; zlib_rs::compress_bound(raw.len())];
    let (idat, rc) = zlib_rs::compress_slice(&mut compressed, &raw, zlib_rs::DeflateConfig::new(3));
    ensure!(rc == zlib_rs::ReturnCode::Ok, "PNG compression failed");
    super::chunk(&mut png, b"IDAT", idat);
    super::chunk(&mut png, b"IEND", &[]);
    std::fs::create_dir_all(dir)?;
    let mut t = windows_sys::Win32::Foundation::SYSTEMTIME::default();
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    let base = format!(
        "photo_{:04}{:02}{:02}_{:02}{:02}{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    );
    for n in 0..1000 {
        let name = if n == 0 {
            base.clone()
        } else {
            format!("{base}_{n}")
        };
        let path = dir.join(format!("{name}.png"));
        let hdr = path.with_extension("jxr");
        let tmp = path.with_extension("png.new");
        let extra = path.with_extension("jxr.new");
        if path.try_exists()? || hdr.try_exists()? {
            continue;
        }
        let mut file = match std::fs::File::create_new(&tmp) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            x => x?,
        };
        let mut owns_extra = false;
        let mut linked_hdr = false;
        let mut retry = false;
        let result = (|| -> Result<()> {
            file.write_all(&png)?;
            file.sync_all()?;
            drop(file);
            if copy {
                match std::fs::File::create_new(&extra) {
                    Ok(f) => {
                        drop(f);
                        owns_extra = true;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                        retry = true;
                        return Ok(());
                    }
                    Err(e) => return Err(e.into()),
                }
                jxr(&extra, f.w, f.h, &half)?;
                match std::fs::hard_link(&extra, &hdr) {
                    Ok(()) => linked_hdr = true,
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                        retry = true;
                        return Ok(());
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            if let Err(e) = std::fs::hard_link(&tmp, &path) {
                if linked_hdr {
                    let _ = std::fs::remove_file(&hdr);
                }
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    retry = true;
                    return Ok(());
                }
                return Err(e.into());
            }
            Ok(())
        })();
        let _ = std::fs::remove_file(tmp);
        if owns_extra {
            let _ = std::fs::remove_file(extra);
        }
        result?;
        if retry {
            continue;
        }
        tracing::info!(%name,copy,"photo saved");
        return Ok(name);
    }
    anyhow::bail!("photo name collision")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn photo_rows_and_transfer() {
        assert_eq!(unpack(&[1, 2, 0, 0, 3, 4], 2, 4, 2).unwrap(), [1, 2, 3, 4]);
        assert!(unpack(&[1; 6], 3, 2, 2).is_err());
        assert!(unpack(&[1; 5], 2, 4, 2).is_err());
        assert!((pq(0.5080784) - 1.25).abs() < 0.002);
        assert!((pq(1.0) - 125.0).abs() < 0.01);
        assert!(linear([1.0, 0.0, 0.0])[1] < 0.0);
        let (tx, rx) = mpsc::sync_channel(1);
        *PENDING.lock().unwrap() = Some(Request(tx));
        assert!(take(true).is_none());
        assert!(rx.recv().unwrap().is_err());
        let _busy = BUSY.lock().unwrap();
        assert!(request(std::path::PathBuf::new()).is_err());
        let (tx, rx) = mpsc::sync_channel(1);
        Request(tx).finish(None, false);
        assert!(rx.recv().unwrap().is_err());
        let f = Frame {
            w: 1,
            h: 1,
            fmt: DXGI_FORMAT_B8G8R8A8_UNORM,
            hdr: false,
            data: vec![1, 2, 3, 255],
        };
        assert_eq!(pixels(&f, false).unwrap().0, [0, 3, 2, 1]);
    }

    #[test]
    fn wic_roundtrip_keeps_hdr_luminance_and_png_dimensions() -> Result<()> {
        let dir = std::env::temp_dir().join(format!(
            "cinder-photo-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir(&dir)?;
        let result = (|| -> Result<()> {
            let word = 520u32 * 0x100401;
            let f = Frame {
                w: 32,
                h: 16,
                fmt: DXGI_FORMAT_R10G10B10A2_UNORM,
                hdr: true,
                data: word.to_le_bytes().repeat(512),
            };
            let name = encode(&dir, &f, true)?;
            let png = dir.join(format!("{name}.png"));
            let bytes = std::fs::read(&png)?;
            assert_eq!(&bytes[16..24], &[0, 0, 0, 32, 0, 0, 0, 16]);
            let stale_extra = dir.join(format!("{name}_1.jxr.new"));
            std::fs::write(&stale_extra, b"other-writer")?;
            let second = encode(&dir, &f, true)?;
            assert_ne!(name, second);
            assert_ne!(second, format!("{name}_1"));
            assert_eq!(std::fs::read(&stale_extra)?, b"other-writer");
            assert!(!dir.join(format!("{name}_1.png.new")).exists());
            assert!(encode(&png, &f, false).is_err());
            let wic = com()?;
            let factory = &wic.factory;
            unsafe {
                let file = HSTRING::from(png.with_extension("jxr").as_os_str());
                let dec = factory.CreateDecoderFromFilename(
                    &file,
                    None,
                    windows::Win32::Foundation::GENERIC_READ,
                    WICDecodeMetadataCacheOnLoad,
                )?;
                let frame = dec.GetFrame(0)?;
                let (mut w, mut h) = (0, 0);
                frame.GetSize(&mut w, &mut h)?;
                ensure!(
                    (w, h) == (32, 16)
                        && frame.GetPixelFormat()? == GUID_WICPixelFormat64bppRGBAHalf,
                    "unexpected WIC format"
                );
                let mut data = vec![0u8; 512 * 8];
                frame.CopyPixels(std::ptr::null(), 32 * 8, &mut data)?;
                let v = super::super::half(u16::from_le_bytes([data[0], data[1]]));
                ensure!(
                    (v - pq(520.0 / 1023.0)).abs() < 0.04,
                    "incorrect scRGB white {v}"
                );
            }
            Ok(())
        })();
        std::fs::remove_dir_all(dir)?;
        result
    }
}

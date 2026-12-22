//! Bounded startup warm probe for multi-file NVIDIA `DXCache` shader caches.
//!
//! Adapted from VODKA `e55a8b2`, `e3beab5` (#4708), and `0a38d9b` (#4984,
//! credit @fromthemoonx), GPL-3.0-or-later.
//!
//! On NVIDIA drivers with large multi-file `DXCache` folders, creating the
//! first shader/clamp pipeline on a worker thread can enter a process-wide
//! driver lock while the driver CRC-walks the cache files. This module runs
//! an optional bounded probe (600 s limit) before releasing the title when
//! physical RAM has headroom (`cache_bytes + 512 MiB`), warming the indirect
//! clamp pipeline under the same guard and reporting a timeout without
//! re-entering the driver's lock (`host::fail_without_device`).
//!
//! Controlled by `CINDER_DRIVER_CACHE_WARM` (`auto|1|0`, compat
//! `LARP_DRIVER_CACHE_WARM`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

static PROBING: AtomicBool = AtomicBool::new(false);
const RAM_MARGIN: u64 = 512 << 20;
const PROBE_TIMEOUT: Duration = Duration::from_secs(600);
const LOG_INTERVAL: Duration = Duration::from_secs(15);

pub(crate) fn is_probing() -> bool {
    PROBING.load(Ordering::Relaxed)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum WarmMode {
    Off,
    On,
    Auto,
}

impl WarmMode {
    fn parse(value: Option<&str>) -> Self {
        match value.unwrap_or_default().trim().to_ascii_lowercase().as_str() {
            "0" | "off" | "false" | "no" => Self::Off,
            "1" | "on" | "true" | "yes" => Self::On,
            _ => Self::Auto,
        }
    }
}

struct ProbeGuard<'a>(&'a AtomicBool);

impl<'a> ProbeGuard<'a> {
    fn begin(flag: &'a AtomicBool) -> Self {
        flag.store(true, Ordering::Release);
        Self(flag)
    }
}

impl Drop for ProbeGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

fn cache_dir() -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("NVIDIA").join("DXCache"))
}

fn cache_bytes(dir: &std::path::Path) -> Option<u64> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(0),
        Err(_) => return None,
    };
    let mut bytes = 0u64;
    for (i, entry) in entries.enumerate() {
        if i >= 65_536 {
            return None;
        }
        let metadata = entry.ok()?.metadata().ok()?;
        if metadata.is_file() {
            bytes = bytes.checked_add(metadata.len())?;
        }
    }
    Some(bytes)
}

fn fits_in_ram(available: Option<u64>, cache: Option<u64>) -> bool {
    let required = cache.and_then(|n| n.checked_add(RAM_MARGIN));
    matches!((available, required), (Some(avail), Some(needed)) if avail >= needed)
}

fn startup_headroom() -> bool {
    let cache = cache_dir().and_then(|dir| cache_bytes(&dir));
    let available = crate::host::available_physical_ram();
    if fits_in_ram(available, cache) {
        return true;
    }
    let mb = |n: Option<u64>| n.map_or_else(|| "unknown".to_owned(), |n| (n >> 20).to_string());
    tracing::info!(
        status = "skipped_low_ram",
        avail_phys_mb = %mb(available),
        cache_mb = %mb(cache),
        margin_mb = RAM_MARGIN >> 20,
        "driver shader cache: insufficient or unknown RAM headroom, keeping compiles on workers"
    );
    false
}

fn compile_probe() -> windows::core::Result<()> {
    use crate::host;
    use std::mem::ManuallyDrop;
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_COMPUTE_PIPELINE_STATE_DESC, D3D12_ROOT_PARAMETER_TYPE_UAV,
        D3D12_SHADER_BYTECODE, ID3D12PipelineState,
    };
    use windows::core::s;

    let device = &host::host().ok_or_else(windows::core::Error::empty)?.device;
    let literal = std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_millis() as u32;
    let source = format!(
        "RWByteAddressBuffer u : register(u0); [numthreads(1,1,1)] void main() {{ u.Store(0, {literal}u); }}"
    );
    let code = host::compile(&source, s!("main"), s!("cs_5_1"))?;
    let params = [host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0)];
    let root = host::root_signature_from_params(device, &params)?;
    let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
        pRootSignature: ManuallyDrop::new(Some(root)),
        CS: D3D12_SHADER_BYTECODE {
            pShaderBytecode: code.as_ptr().cast(),
            BytecodeLength: code.len(),
        },
        ..Default::default()
    };
    // SAFETY: signature and bytecode live through PSO creation.
    let result = unsafe { device.CreateComputePipelineState::<ID3D12PipelineState>(&desc) };
    drop(ManuallyDrop::into_inner(desc.pRootSignature));
    result.map(drop)
}

fn wait_for_probe(
    recv: &std::sync::mpsc::Receiver<bool>,
    interval: Duration,
    limit: Duration,
    mut progress: impl FnMut(Duration),
) -> Result<bool, RecvTimeoutError> {
    let start = Instant::now();
    loop {
        let remaining = limit.saturating_sub(start.elapsed());
        match recv.recv_timeout(interval.min(remaining)) {
            Err(RecvTimeoutError::Timeout) if start.elapsed() < limit => progress(start.elapsed()),
            result => return result,
        }
    }
}

/// Runs once on startup for discrete NVIDIA adapters on native Windows.
/// Keeps the indirect clamp pipeline creation under the same bounded deadline.
pub(crate) fn warm_at_startup(warm_clamp: impl FnOnce() -> bool + Send + 'static) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let Some(host) = crate::host::host_if_initialized() else { return };
        if !host.is_discrete_nvidia() || crate::host::on_wine() {
            return;
        }
        let raw = std::env::var("CINDER_DRIVER_CACHE_WARM")
            .or_else(|_| std::env::var("LARP_DRIVER_CACHE_WARM"))
            .ok();
        let mode = WarmMode::parse(raw.as_deref());
        if mode == WarmMode::Off {
            tracing::info!(status = "disabled", "driver shader cache: startup warm probe disabled");
            return;
        }
        if mode == WarmMode::Auto && !startup_headroom() {
            return;
        }
        let guard = ProbeGuard::begin(&PROBING);
        let started = Instant::now();
        let (send, recv) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("cinder-cache-probe".into())
            .spawn(move || {
                let probe_ok = compile_probe().is_ok();
                let clamp_ok = warm_clamp();
                drop(guard);
                let _ = send.send(probe_ok && clamp_ok);
            });
        let Ok(worker) = spawned else {
            PROBING.store(false, Ordering::Release);
            return;
        };
        let result = wait_for_probe(&recv, LOG_INTERVAL, PROBE_TIMEOUT, |elapsed| {
            tracing::info!(elapsed_s = elapsed.as_secs(), "driver shader cache: waiting for startup probe");
        });
        if result == Err(RecvTimeoutError::Timeout) {
            crate::host::fail_without_device(
                "NVIDIA driver cache probe exceeded 600 s. Retry with CINDER_DRIVER_CACHE_WARM=0.",
            );
        }
        let _ = worker.join();
        tracing::info!(
            ok = matches!(result, Ok(true)),
            elapsed_ms = started.elapsed().as_millis() as u64,
            "driver shader cache: startup warm probe finished"
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warm_mode_and_ram_headroom_checks() {
        assert_eq!(WarmMode::parse(None), WarmMode::Auto);
        assert_eq!(WarmMode::parse(Some("0")), WarmMode::Off);
        assert_eq!(WarmMode::parse(Some("1")), WarmMode::On);
        assert!(fits_in_ram(Some(2 << 30), Some(1 << 30)));
        assert!(!fits_in_ram(Some(1 << 30), Some(1 << 30)));
        assert!(!fits_in_ram(None, Some(1 << 20)));
    }
}

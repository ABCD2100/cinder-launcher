//! Orderly shutdown only. Reuse the same gates as presentation, command
//! submission, mip readback and the relay. No new gate on the render path.

use super::*;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};

const LIMIT: Duration = Duration::from_secs(2);

/// Keep this guard alive through teardown. The worker owns the non-Send
/// guards and releases them when the sender is dropped. Bound even driver
/// calls and acquisition of a gate held by the thread requesting exit.
#[must_use]
pub fn freeze_for_exit() -> Option<mpsc::Sender<()>> {
    let host = host_if_initialized()?;
    if std::thread::panicking() || device_lost() {
        return None;
    }
    let deadline = Instant::now() + LIMIT;
    let (release, held) = mpsc::channel::<()>();
    let (ready, done) = mpsc::channel();
    let worker = std::thread::Builder::new()
        .name("cinder-exit-drain".into())
        .spawn(move || {
            // Present also holds presenter before taking submitted. The mip
            // reader and the relay each use their own lock to submit directly.
            // Never keep a partial set while waiting for another owner:
            // a readback or the relay may itself need to finish a frame.
            let acquire = || {
                Some((
                    host.presenter.try_lock().ok()?,
                    host.submitted.try_lock().ok()?,
                    READ_NOW.try_lock().ok()?,
                    QUEUE_ORDER.try_lock().ok()?,
                ))
            };
            let _gates = loop {
                if Instant::now() >= deadline || device_lost() {
                    return;
                }
                if let Some(gates) = acquire() {
                    break gates;
                }
                std::thread::sleep(Duration::from_millis(1));
            };
            let queues = [&host.queues[0], &host.queues[1], &host.copy_queue];
            let status = drain(&host.device, queues, deadline);
            if ready.send(status).is_ok() {
                let _ = held.recv();
            }
        });
    if let Err(error) = worker {
        tracing::warn!(%error, "exit: unable to start GPU drain");
        return None;
    }
    match done.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok(Ok(())) => tracing::info!("exit: graphics, compute and copy queues drained"),
        Ok(Err(why)) => tracing::warn!(why, "exit: GPU completion unconfirmed"),
        Err(error) => {
            tracing::warn!(%error, "exit: GPU drain not confirmed within the shutdown deadline");
            return None;
        }
    }
    Some(release)
}

fn signal_then_wait<T>(
    mut signal: impl FnMut(usize) -> Result<T, &'static str>,
    mut wait: impl FnMut(T) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    // Never let completion of one queue satisfy the other queues' markers.
    let markers = [0, 1, 2].map(&mut signal);
    let mut result = Ok(());
    for marker in markers {
        result = result.and(marker.and_then(&mut wait));
    }
    result
}

fn drain(
    device: &ID3D12Device,
    queues: [&ID3D12CommandQueue; 3],
    deadline: Instant,
) -> Result<(), &'static str> {
    // SAFETY: live device, separate private fences, one event per pending
    // fence. A removed device returns UINT64_MAX, never a successful wait.
    unsafe {
        signal_then_wait(
            |i| {
                let fence: ID3D12Fence = device
                    .CreateFence(0, D3D12_FENCE_FLAG_NONE)
                    .map_err(|_| "CreateFence")?;
                queues[i].Signal(&fence, 1).map_err(|_| "Signal")?;
                Ok(fence)
            },
            |fence| {
                if fence.GetCompletedValue() == 0 {
                    let event =
                        CreateEventW(None, false, false, None).map_err(|_| "CreateEvent")?;
                    let armed = fence.SetEventOnCompletion(1, event);
                    let ms = deadline
                        .saturating_duration_since(Instant::now())
                        .as_millis() as u32;
                    let done = armed.is_ok() && WaitForSingleObject(event, ms) == WAIT_OBJECT_0;
                    let _ = CloseHandle(event);
                    if !done {
                        return Err("fence event failed or timed out");
                    }
                }
                if fence.GetCompletedValue() != 1 {
                    return Err("fence incomplete or device lost");
                }
                Ok(())
            },
        )
    }
}

#[test]
fn every_exit_queue_is_marked_before_waiting_even_on_failure() {
    let calls = std::cell::RefCell::new(Vec::new());
    let result = signal_then_wait(
        |i| {
            calls.borrow_mut().push(i);
            if i == 1 { Err("signal") } else { Ok(i) }
        },
        |i| {
            calls.borrow_mut().push(i + 3);
            Err("timeout")
        },
    );
    assert_eq!(result, Err("timeout"));
    assert_eq!(calls.into_inner(), [0, 1, 2, 3, 5]);
}

#[test]
#[ignore = "standalone D3D12 adapter and queues, no window"]
fn selected_adapter_memory_and_exit_fences() {
    let (device, desc) = probe_device_and_adapter().unwrap();
    let name = String::from_utf16_lossy(&desc.Description);
    let uma = device_uma(&device).expect("ARCHITECTURE1");
    let (_, limit) = system_commit().expect("system commit");
    let private = private_bytes();
    let memory = cached_memory();
    // SAFETY: resolve the live device back to its actual adapter.
    let adapter: IDXGIAdapter3 = unsafe {
        CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))
            .unwrap()
            .EnumAdapterByLuid(device.GetAdapterLuid())
            .unwrap()
    };
    let mut local = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
    // SAFETY: The adapter belongs to this device. Test only creates standalone queues.
    unsafe {
        adapter
            .QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut local)
            .unwrap()
    };
    println!(
        "{} UMA={uma} LOCAL={}/{} RAM/commit/private MiB={memory:?} SM66={:?} tier={:?} bary={:?}",
        name.trim_end_matches('\0'),
        local.CurrentUsage,
        local.Budget,
        sm66_supported(&device),
        mesh_tier_supported(&device),
        barycentrics_supported(&device)
    );
    assert!(local.Budget > 0 && limit > 0 && private > 0 && memory.iter().all(Option::is_some));
    let make = |kind| -> ID3D12CommandQueue {
        // SAFETY: independent queues on the selected adapter.
        unsafe {
            device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                    Type: kind,
                    ..Default::default()
                })
                .unwrap()
        }
    };
    let direct = make(D3D12_COMMAND_LIST_TYPE_DIRECT);
    let copy = make(D3D12_COMMAND_LIST_TYPE_COPY);
    for kind in [crate::queues::COMPUTE_TYPE, D3D12_COMMAND_LIST_TYPE_COMPUTE] {
        let compute = make(kind);
        drain(&device, [&direct, &compute, &copy], Instant::now() + LIMIT).unwrap();
    }
    // Hold only COPY behind a CPU fence, then release it even if the
    // deadline check was wrong. Other queues must not mask the timeout.
    // SAFETY: a standalone test queue and live independent gate.
    unsafe {
        let gate: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let compute = make(crate::queues::COMPUTE_TYPE);
        copy.Wait(&gate, 1).unwrap();
        let result = drain(
            &device,
            [&direct, &compute, &copy],
            Instant::now() + Duration::from_millis(30),
        );
        gate.Signal(1).unwrap();
        drain(&device, [&direct, &compute, &copy], Instant::now() + LIMIT).unwrap();
        assert_eq!(result, Err("fence event failed or timed out"));
    }
}

#[test]
#[ignore = "isolated D3D12 host, no window or swap chain"]
fn exit_guard_holds_all_submission_gates_through_teardown() {
    let host = host().expect("hardware adapter");
    let guard = freeze_for_exit().expect("all four gates acquired within deadline");
    assert!(host.presenter.try_lock().is_err());
    assert!(host.submitted.try_lock().is_err());
    assert!(READ_NOW.try_lock().is_err());
    assert!(QUEUE_ORDER.try_lock().is_err());
    drop(guard);
    // A second acquisition proves the worker released every gate.
    let next = freeze_for_exit().expect("gates released after teardown");
    drop(next);
    let _busy = host.submitted.lock().unwrap();
    assert!(freeze_for_exit().is_none(), "a busy gate must time out");
    assert!(
        host.presenter.try_lock().is_ok(),
        "no partial freeze after timeout"
    );
}

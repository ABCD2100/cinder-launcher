//! Device-loss lookup must work even if the landing thread holds LINE.
//! Index only CPU-side notes, never a COM object or a borrowed HostList.
use super::{Note, fault_in};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak};
use windows::Win32::Graphics::Direct3D12::*;

static RECORDINGS: RwLock<BTreeMap<usize, Weak<Recording>>> = RwLock::new(BTreeMap::new());

const MAX_RECORDED_PIPELINES: usize = 32;
const NO_QUEUE: u8 = u8::MAX;

pub(super) struct Recording {
    pub notes: Mutex<Vec<Note>>,
    pipelines: Mutex<Vec<String>>,
    submission: AtomicU64,
}

impl Default for Recording {
    fn default() -> Self {
        Self {
            notes: Mutex::new(Vec::new()),
            pipelines: Mutex::new(Vec::new()),
            submission: AtomicU64::new(0),
        }
    }
}

impl Recording {
    pub fn register(key: usize) -> Arc<Self> {
        let recording = Arc::new(Self::default());
        if super::dred_on() {
            RECORDINGS.write().unwrap_or_else(|e| e.into_inner()).insert(key, Arc::downgrade(&recording));
        }
        recording
    }

    // Called before releasing the list's COM reference, so a reused pointer
    // cannot be removed by the previous owner.
    pub fn unregister(&self, key: usize) {
        if super::dred_on() {
            RECORDINGS.write().unwrap_or_else(|e| e.into_inner()).remove(&key);
        }
    }

    pub fn submitted(&self, number: u64, queue: usize) {
        if super::dred_on() {
            self.stamp(number, queue);
        }
    }

    // Publish the pair atomically, even on replay to a different queue.
    fn stamp(&self, number: u64, queue: usize) {
        let tag = if number == 0 || number > u64::MAX >> 2 {
            0
        } else {
            (number << 2) | queue.min(3) as u64
        };
        self.submission.store(tag, Ordering::Release);
    }

    fn last(&self) -> Option<(u64, u8)> {
        let tag = self.submission.load(Ordering::Acquire);
        (tag != 0).then_some((tag >> 2, if tag & 3 == 3 { NO_QUEUE } else { (tag & 3) as u8 }))
    }

    pub fn note_pipeline(&self, name: &str) {
        if !super::dred_on() {
            return;
        }
        let mut pipelines = self.pipelines.lock().unwrap_or_else(|e| e.into_inner());
        if pipelines.len() < MAX_RECORDED_PIPELINES && !pipelines.iter().any(|p| p == name) {
            pipelines.push(name.to_owned());
        }
    }

    pub fn clear(&self) {
        let mut notes = self.notes.lock().unwrap_or_else(|e| e.into_inner());
        let mut pipelines = self.pipelines.lock().unwrap_or_else(|e| e.into_inner());
        self.submission.store(0, Ordering::Release);
        notes.clear();
        pipelines.clear();
    }
}

/// Non-blocking lookup of the last submission number and queue recorded for a
/// command-list pointer. Returns `None` if `RECORDINGS` is write-locked or the
/// list has no active submitted recording.
pub(super) fn submission_of(key: usize) -> Option<(u64, u8)> {
    let index = RECORDINGS.try_read().ok()?;
    let recording = index.get(&key)?.upgrade()?;
    recording.last()
}

fn queue_label(queue: u8) -> &'static str {
    match queue {
        0 => "graphics",
        1 => "compute",
        2 => "copy",
        _ => "unknown",
    }
}

fn barrier(op: D3D12_AUTO_BREADCRUMB_OP) -> bool {
    matches!(op, D3D12_AUTO_BREADCRUMB_OP_RESOURCEBARRIER | D3D12_AUTO_BREADCRUMB_OP_BARRIER)
}

fn kind(op: D3D12_AUTO_BREADCRUMB_OP) -> &'static str {
    match op {
        D3D12_AUTO_BREADCRUMB_OP_BARRIER => "Barrier",
        D3D12_AUTO_BREADCRUMB_OP_RESOURCEBARRIER => "ResourceBarrier",
        D3D12_AUTO_BREADCRUMB_OP_EXECUTEINDIRECT => "ExecuteIndirect",
        D3D12_AUTO_BREADCRUMB_OP_DISPATCH => "Dispatch",
        D3D12_AUTO_BREADCRUMB_OP_DRAWINSTANCED => "DrawInstanced",
        D3D12_AUTO_BREADCRUMB_OP_DRAWINDEXEDINSTANCED => "DrawIndexedInstanced",
        D3D12_AUTO_BREADCRUMB_OP_DISPATCHMESH => "DispatchMesh",
        D3D12_AUTO_BREADCRUMB_OP_DISPATCHRAYS => "DispatchRays",
        D3D12_AUTO_BREADCRUMB_OP_SETMARKER => "SetMarker",
        _ => "other",
    }
}

// Never borrow a different list's notes, guess after reset, or shift all
// marker identities when the runtime's history and our marker counts differ.
pub(super) fn describe(
    key: Option<usize>,
    supplied: Option<&Recording>,
    history: &[D3D12_AUTO_BREADCRUMB_OP],
    done: usize,
    fault_va: Option<u64>,
) -> String {
    if done >= history.len() && done != 0 {
        return "; no unfinished breadcrumb".into();
    }
    let mut text = String::new();
    let indexed;
    let recording = if let Some(r) = supplied {
        text.push_str("; matched supplied list");
        Some(r)
    } else if let Ok(index) = RECORDINGS.try_read() {
        indexed = key.and_then(|k| index.get(&k)).and_then(Weak::upgrade);
        if indexed.is_none() {
            text.push_str("; no matching in-flight list");
        }
        indexed.as_deref()
    } else {
        text.push_str("; flight lookup unavailable");
        None
    };
    let before = if done > 0 && barrier(history[done]) { 12 } else { 6 };
    let mut matched_recording = false;
    let mut head_notes: Vec<String> = Vec::new();
    let markers = recording.and_then(|r| {
        let (number, queue) = r.last().unwrap_or((0, NO_QUEUE));
        if supplied.is_none() {
            if number == 0 {
                text.push_str("; no matching in-flight list (not submitted or reset)");
                return None;
            }
            text.push_str("; matched indexed list");
        }
        matched_recording = true;
        if number != 0 {
            if queue != NO_QUEUE {
                text.push_str(&format!("; last submission {number} (queue {})", queue_label(queue)));
            } else {
                text.push_str(&format!("; last submission {number}"));
            }
        }
        let Ok(notes) = r.notes.try_lock() else {
            text.push_str("; notes unavailable");
            return None;
        };
        if done == 0 {
            head_notes = notes.iter().take(4).map(|(note, _)| note.clone()).collect();
            return None;
        }
        let positions = history.iter().enumerate()
            .filter(|(_, op)| **op == D3D12_AUTO_BREADCRUMB_OP_SETMARKER)
            .map(|(i, _)| i);
        let count = positions.clone().count();
        if count != notes.len() {
            text.push_str(&format!("; marker count mismatch ({count} markers, {} notes)", notes.len()));
            return None;
        }
        // Keep only the immediate neighborhood matching the lookback window.
        // Do not clone whole frames while other threads report the same loss.
        let min_marker = done.saturating_sub(before + 1);
        let max_marker = done.saturating_add(6);
        Some(positions.zip(notes.iter()).filter(|&(i, _)| i >= min_marker && i <= max_marker)
            .map(|(i, (note, range))| {
                let place = fault_va.zip(*range).map(|(va, r)| fault_in(va, r)).unwrap_or_default();
                (i, format!("{note}{place}"))
            }).collect::<Vec<_>>())
    }).unwrap_or_default();

    let need_pipelines = matched_recording && (done == 0 || supplied.is_none() || markers.is_empty());
    if need_pipelines && let Some(r) = recording {
        match r.pipelines.try_lock() {
            Ok(pipelines) if !pipelines.is_empty() => {
                let preview: Vec<&str> = pipelines.iter().take(16).map(String::as_str).collect();
                let suffix = if pipelines.len() > preview.len() {
                    format!(" (+{} more)", pipelines.len() - preview.len())
                } else {
                    String::new()
                };
                text.push_str(&format!("; pipelines {preview:?}{suffix}"));
            }
            Ok(_) => {}
            Err(_) => text.push_str("; pipelines unavailable"),
        }
    }
    if done == 0 && !head_notes.is_empty() {
        text.push_str(&format!("; first events {head_notes:?}"));
    }

    if done == 0 {
        return text;
    }

    // DRED's first unfinished op is a boundary, not proof of causality.
    // Show the preceding work even when the boundary itself is a barrier.
    let from = history[..done].iter().rposition(|op| barrier(*op)).map_or(0, |b| b + 1);
    let to = history[done..].iter().position(|op| barrier(*op))
        .map_or(history.len(), |b| (done + b).max(done + 1));
    text.push_str(&format!("; DRED stop={} window={from}..{to}", kind(history[done])));
    for i in done.saturating_sub(before)..history.len().min(done + 7) {
        let op = history[i];
        if op == D3D12_AUTO_BREADCRUMB_OP_SETMARKER && i != done {
            continue;
        }
        let marker = markers.iter().find(|(m, _)| m + 1 == i)
            .map_or("no marker", |(_, s)| s.as_str());
        text.push_str(&format!("; command {i} (op {}): {marker}", op.0));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::Interface;

    #[test]
    fn report_while_submission_line_is_locked() {
        // DRED is cached process-wide. Exercise the actual marker path in a
        // child process with a mock COM list, without changing other tests.
        if std::env::var_os("CINDER_DRED_TEST_CHILD").is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "host::dred::tests::report_while_submission_line_is_locked"])
                .env("CINDER_DRED_TEST_CHILD", "1")
                .env("CINDER_D3D12_DRED", "1")
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success() && stdout.contains("1 passed;"), "{stdout} {}", String::from_utf8_lossy(&output.stderr));
            return;
        }
        let (list, _log) = super::super::pix_test_support::mock_host_list();
        let key = Some(list.list.as_raw() as usize);
        list.pix_set_marker("lighting");
        list.marker("indirect dispatch [compute 2dc364df5d3278b8] task=FinalGather_0_1_1_0".into(), None);
        list.marker("dispatch [compute 0123456789abcdef]".into(), None);
        list.recording.submitted(5403, crate::queues::GRAPHICS);
        list.recording.note_pipeline("PS_Wire_d42a2d8a9d2c954a");
        let mut ops = vec![D3D12_AUTO_BREADCRUMB_OP_DISPATCH; 283];
        ops[101] = D3D12_AUTO_BREADCRUMB_OP_SETMARKER;
        ops[103] = D3D12_AUTO_BREADCRUMB_OP_BARRIER;
        ops[104] = D3D12_AUTO_BREADCRUMB_OP_SETMARKER;
        ops[105] = D3D12_AUTO_BREADCRUMB_OP_EXECUTEINDIRECT;
        ops[106] = D3D12_AUTO_BREADCRUMB_OP_BARRIER;
        ops[107] = D3D12_AUTO_BREADCRUMB_OP_SETMARKER;
        ops[109] = D3D12_AUTO_BREADCRUMB_OP_RESOURCEBARRIER;
        let line = super::super::line();
        let report = describe(key, None, &ops, 106, None);
        drop(line);
        assert!(report.contains("matched indexed list; last submission 5403 (queue graphics)"));
        assert!(report.contains("pipelines [\"PS_Wire_d42a2d8a9d2c954a\"]"));
        assert!(report.contains("DRED stop=Barrier window=104..107"));
        assert!(report.contains("command 105 (op 5): indirect dispatch [compute 2dc364df5d3278b8]"));
        assert!(report.contains("command 106 (op 45): no marker"));
        assert!(report.contains("command 108 (op 6): dispatch [compute 0123456789abcdef]"));
        assert!(report.contains("command 94 ("));
        assert!(!report.contains("command 93 ("));
        let legacy = describe(key, None, &ops, 109, None);
        assert!(legacy.contains("command 97 ("));
        assert!(!legacy.contains("command 96 ("));
        assert!(legacy.contains("command 102 (op 6): pix: lighting"));
        assert!(!describe(key, None, &ops, 105, None).contains("command 98 ("));
        let zero_report = describe(key, None, &ops, 0, None);
        assert!(zero_report.contains("last submission 5403 (queue graphics)"));
        assert!(zero_report.contains("pipelines [\"PS_Wire_d42a2d8a9d2c954a\"]"));
        assert!(zero_report.contains("first events [\"pix: lighting\""));
        assert_eq!(submission_of(key.unwrap()), Some((5403, crate::queues::GRAPHICS as u8)));
        let busy = list.recording.notes.lock().unwrap();
        assert!(describe(key, None, &ops, 105, None).contains("notes unavailable"));
        assert!(super::super::last_notes(&[&list]).contains("unavailable"));
        let _trail = super::super::TRAIL.lock().unwrap();
        assert!(super::super::removal_context().contains("trail unavailable"));
        drop(_trail);
        drop(busy);
        let busy_pipelines = list.recording.pipelines.lock().unwrap();
        assert!(describe(key, None, &ops, 0, None).contains("pipelines unavailable"));
        drop(busy_pipelines);
        let write_guard = RECORDINGS.write().unwrap();
        assert_eq!(submission_of(key.unwrap()), None);
        drop(write_guard);
        assert!(describe(None, None, &ops, 105, None).contains("no matching"));
        list.recording.clear();
        assert!(describe(key, None, &ops, 105, None).contains("not submitted or reset"));
        assert_eq!(submission_of(key.unwrap()), None);
        drop(list);
        assert!(!RECORDINGS.read().unwrap().contains_key(&key.unwrap()));
    }

    #[test]
    fn exact_list_preserves_fault_ranges_and_rejects_shifted_markers() {
        let recording = Recording::default();
        recording.notes.lock().unwrap().push(("copy".into(), Some((100, 50))));
        recording.pipelines.lock().unwrap().push("MS_Wire_38ad582f523fd7cf".into());
        recording.stamp(u64::MAX, 1);
        assert_eq!(recording.last(), None);
        recording.stamp(77, 1);
        let ops = [D3D12_AUTO_BREADCRUMB_OP_SETMARKER, D3D12_AUTO_BREADCRUMB_OP_DISPATCH,
            D3D12_AUTO_BREADCRUMB_OP_RESOURCEBARRIER];
        assert!(describe(None, Some(&recording), &ops, ops.len(), None).contains("no unfinished"));
        let report = describe(None, Some(&recording), &ops, 1, Some(103));
        assert!(report.contains("matched supplied list"));
        assert!(report.contains("last submission 77 (queue compute)"));
        assert!(report.contains("DRED stop=Dispatch window=0..2"));
        assert!(report.contains("command 1 (op 6): copy (fault at source +0x3)"));
        recording.notes.lock().unwrap().push(("wrong".into(), None));
        let report = describe(None, Some(&recording), &ops, 1, None);
        assert!(report.contains("marker count mismatch"));
        assert!(report.contains("pipelines [\"MS_Wire_38ad582f523fd7cf\"]"));
        assert!(!report.contains("copy") && !report.contains("wrong"));
    }
}

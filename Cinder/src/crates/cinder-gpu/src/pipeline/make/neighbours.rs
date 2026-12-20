//! Opt-in Windows AMD experiment. Only during the menu hold, make a bounded
//! set of previously unseen neighbours live via the ordinary graphics path.
//! Never extend the drawn history or make a second queue for speculative work.
use std::collections::{HashMap, VecDeque};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use super::super::created::{GraphicsStates, visit_listed};

const TAIL: usize = 8192;
const RADIUS: usize = 4;
const LIMIT: usize = 256;
// Stop admitting work. A driver call already running cannot be interrupted.
const WINDOW: Duration = Duration::from_secs(12);

#[derive(Default)]
pub(super) struct Candidate {
    kept: AtomicBool,
}

struct Plan {
    entries: HashMap<String, Candidate>,
    first: OnceLock<Instant>,
    attempts: AtomicUsize,
}
static PLAN: OnceLock<Plan> = OnceLock::new();

struct Record {
    key: String,
    drawn: bool,
    mesh_pixel: bool,
}

fn select(records: &[Record], limit: usize) -> HashMap<String, Candidate> {
    let mut entries = HashMap::new();
    for (i, r) in records.iter().enumerate().rev() {
        if entries.len() >= limit {
            break;
        }
        if r.drawn || !r.mesh_pixel {
            continue;
        }
        let near = &records[i.saturating_sub(RADIUS)..(i + RADIUS + 1).min(records.len())];
        if near.iter().any(|n| n.drawn) {
            entries.entry(r.key.clone()).or_default();
        }
    }
    entries
}

fn catalog<'a>(bytes: &'a [u8], states: &mut GraphicsStates<'a>, drawn: impl Fn(&str) -> bool) -> HashMap<String, Candidate> {
    let mut tail = VecDeque::with_capacity(TAIL);
    let whole = visit_listed(bytes, |item| {
        if tail.len() == TAIL {
            tail.pop_front();
        }
        tail.push_back(item);
    });
    if whole != bytes.len() as u64 {
        return HashMap::new();
    }
    let records: Vec<_> = tail.into_iter().map(|item| {
        let key = item.key_cached(states);
        let has = |stage| item.shaders().iter().any(|&(s, _)| s == stage);
        Record { drawn: drawn(&key), key, mesh_pixel: has("mesh") && has("pixel") && !has("compute") }
    }).collect();
    select(&records, LIMIT)
}

pub(in crate::pipeline) fn prepare<'a>(bytes: &'a [u8], states: &mut GraphicsStates<'a>) {
    if !cfg!(windows) || std::env::var("CINDER_AMD_NEIGHBOR_WARM").as_deref() != Ok("1")
        || !super::holding_input() || !super::keep_drawn_pipelines_enabled() || super::keep_graphics_pipelines()
        || crate::host::on_wine() || !super::amd_host()
    {
        return;
    }
    PLAN.get_or_init(|| {
        let started = Instant::now();
        let entries = catalog(bytes, states, super::drawn_before);
        tracing::info!(selected = entries.len(), scan_ms = started.elapsed().as_millis() as u64,
            "pipeline neighbours: menu plan");
        Plan { entries, first: OnceLock::new(), attempts: AtomicUsize::new(0) }
    });
}

fn admissible(holding: bool, paused: bool, age: Duration) -> bool {
    holding && !paused && age < WINDOW
}

pub(super) fn admit(key: &str, paused: bool) -> Option<&'static Candidate> {
    let plan = PLAN.get()?;
    let entry = plan.entries.get(key)?;
    let first = plan.first.get_or_init(Instant::now);
    if !admissible(super::holding_input(), paused, first.elapsed()) {
        return None;
    }
    plan.attempts.fetch_add(1, Relaxed);
    Some(entry)
}

impl Candidate {
    pub(super) fn retained(&self) {
        self.kept.store(true, Relaxed);
    }
}

pub(super) fn first_draw(key: &str, ready: bool) {
    if let Some(entry) = PLAN.get().and_then(|p| p.entries.get(key)) {
        let hit = ready && entry.kept.load(Relaxed);
        tracing::info!(pso = %key, hit, "pipeline neighbours: first draw");
    }
}

pub(super) fn summary() {
    if let Some(plan) = PLAN.get() {
        let retained = plan.entries.values().filter(|v| v.kept.load(Relaxed)).count();
        tracing::info!(selected = plan.entries.len(), attempted = plan.attempts.load(Relaxed), retained,
            "pipeline neighbours: menu complete");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sides_and_no_fake_draws_or_chaining() {
        let mut rows: Vec<Record> = (0..11).map(|i| Record {
            key: i.to_string(), drawn: i == 5, mesh_pixel: i != 7,
        }).collect();
        let selected = select(&rows, LIMIT);
        assert_eq!(selected.len(), 7);
        for i in [1, 2, 3, 4, 6, 8, 9] {
            assert!(selected.contains_key(&i.to_string()));
        }
        rows[5].drawn = false;
        assert!(select(&rows, LIMIT).is_empty());
    }

    #[test]
    fn newest_first_bounded_deduplicated() {
        let rows: Vec<_> = ["a","b","b","anchor","c","c"].into_iter().map(|key| Record {
            key: key.to_owned(), drawn: key == "anchor", mesh_pixel: true,
        }).collect();
        let selected = select(&rows, 2);
        assert_eq!(selected.len(), 2);
        assert!(selected.contains_key("b") && selected.contains_key("c"));
        assert!(select(&rows, 0).is_empty());
        assert!(select(&[], LIMIT).is_empty());
    }

    #[test]
    fn ends_at_input_release_commit_pause_or_time_limit() {
        assert!(admissible(true, false, Duration::ZERO));
        assert!(!admissible(false, false, Duration::ZERO));
        assert!(!admissible(true, true, Duration::ZERO));
        assert!(!admissible(true, false, WINDOW));
        assert!(catalog(b"broken", &mut GraphicsStates::default(), |_| true).is_empty());
    }
}


//! One tracing setup for every binary.
//!
//! Filter with `CINDER_LOG` (falls back to `RUST_LOG`), e.g.
//! `CINDER_LOG=cinder_loader=trace,info`. A plain release build logs info
//! and above whatever the filter asks for; a build with the `diagnostics`
//! feature can log every level and by default logs the layer's own debug
//! lines too.
//!
//! # Levels
//!
//! - `error`: something failed and has consequences the layer cannot
//!   cover (the device is removed, a call with no fallback fails).
//! - `warn`: something went wrong or is not supported and the layer fell
//!   back in a way that may show (a feature refused, a file missing, a view
//!   left null). Once per kind, with a count if it repeats; never for an
//!   expected event.
//! - `info`, what a release build shows: what is running (build, console,
//!   title, device, the settings and switches in effect, the upscaler),
//!   milestones (the world is running, the title exited), and the periodic
//!   frame line with the presents' timing. A few dozen lines at the start,
//!   then a few lines each report.
//! - `debug`, what a diagnostics build shows: the periodic reports of
//!   counters, once-per-kind notes, the debugging switches' states, and
//!   events that come at most a few hundred times a run.
//! - `trace`: one line per object, call or frame beyond that; shown only
//!   when `CINDER_LOG` asks for it.
//!
//! # Form
//!
//! - A message starts with its subject and a colon (`copy queue: ...`,
//!   `pipelines: ...`): the thing it is about, in plain words, not the
//!   module, which the target already names.
//! - Then what happened, in plain words. A report says what it counts and
//!   over what (`per frame`, `since the last line`).
//! - Every number has a label and a unit (`sent 12.3 MB/frame`,
//!   `waited 0.4 ms`); identifiers are fields (`hash=...`).
//! - No history and no commentary: no "as before", run names, or why the
//!   code is as it is. That is for comments.
//! - A count that shows a wrong premise when it is not 0 says `expected 0`.
//! - A long report continues on lines indented two spaces; no line much
//!   past 200 characters.

use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use std::io::{self, Write};
use std::sync::{OnceLock, mpsc};
use std::time::Duration;
use tracing_subscriber::fmt::MakeWriter;

enum Record {
    Line(Vec<u8>),
    Drain(mpsc::Sender<()>),
}

type Queue = mpsc::SyncSender<Record>;
static PLAY_LOG: OnceLock<Option<Queue>> = OnceLock::new();

fn start_worker() -> Option<Queue> {
    let (tx, rx) = mpsc::sync_channel(1024);
    std::thread::Builder::new().name("cinder-log".into()).spawn(move || {
        let mut sink = io::stderr();
        while let Ok(record) = rx.recv() {
            match record {
                Record::Line(bytes) => { let _ = sink.write_all(&bytes); }
                Record::Drain(ack) => {
                    let _ = sink.flush();
                    let _ = ack.send(());
                }
            }
        }
    }).ok()?;
    Some(tx)
}

/// The title also has a TerminateProcess path which bypasses Drop.
pub fn drain() {
    if let Some(Some(queue)) = PLAY_LOG.get() {
        let (tx, rx) = mpsc::channel();
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let mut marker = Record::Drain(tx);
        loop {
            match queue.try_send(marker) {
                Ok(()) => {
                    let _ = rx.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()));
                    break;
                }
                Err(mpsc::TrySendError::Full(m)) if std::time::Instant::now() < deadline => {
                    marker = m;
                    std::thread::sleep(Duration::from_millis(1));
                }
                _ => break,
            }
        }
    }
}

pub struct PlayLog;
impl Drop for PlayLog {
    fn drop(&mut self) { drain(); }
}

struct Output(Option<&'static Queue>);
struct Line<'a>(Option<&'a Queue>);

impl<'a> MakeWriter<'a> for Output {
    type Writer = Line<'a>;
    fn make_writer(&'a self) -> Line<'a> { Line(None) }
    fn make_writer_for(&'a self, metadata: &tracing::Metadata<'_>) -> Line<'a> {
        Line(self.0.filter(|_| *metadata.level() == tracing::Level::INFO))
    }
}

impl Write for Line<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // The fmt layer passes a complete event. Preserve diagnostics on
        // overload or a dead worker, even at the cost of a synchronous write.
        if self.0.is_none_or(|q| q.try_send(Record::Line(bytes.to_vec())).is_err()) {
            io::stderr().write_all(bytes)?;
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        if self.0.is_some() { drain(); }
        io::stderr().flush()
    }
}

/// The most verbose level this build can log.
const CAP: LevelFilter = if cfg!(feature = "diagnostics") {
    LevelFilter::TRACE
} else {
    LevelFilter::INFO
};

/// The filter without `CINDER_LOG`: info, and in a diagnostics build the
/// debug lines of the layer's own crates (every target starting `cinder`).
const DEFAULT: &str = if cfg!(feature = "diagnostics") {
    "info,cinder=debug"
} else {
    "info"
};

pub fn init() {
    install(None);
}

/// Only game sessions benefit from the background writer.
pub fn init_play() -> PlayLog {
    let queue = PLAY_LOG.get_or_init(|| {
        if std::env::var("CINDER_LOG_ASYNC").as_deref() == Ok("0") { None } else { start_worker() }
    });
    install(queue.as_ref());
    PlayLog
}

fn install(queue: Option<&'static Queue>) {
    let filter = filter(
        std::env::var("CINDER_LOG").ok(),
        std::env::var("RUST_LOG").ok(),
    );
    let _ = tracing_subscriber::registry()
        .with(CAP)
        .with(filter)
        .with(
            tracing_subscriber::fmt::layer()
                .with_target(true)
                .with_writer(Output(queue)),
        )
        .try_init();
}

/// The filter `CINDER_LOG`'s value asks for, else `RUST_LOG`'s, else
/// [`DEFAULT`]. Surrounding whitespace goes, as cmd keeps it (`set
/// CINDER_LOG=info && ...` stores `"info "`, which the filter would read as a
/// target named `info `), and an empty value is as unset (the filter reads
/// it as no level at all, not even errors).
fn filter(cinder: Option<String>, rust: Option<String>) -> EnvFilter {
    [cinder, rust]
        .into_iter()
        .flatten()
        .map(|v| v.trim().to_owned())
        .find(|v| !v.is_empty())
        .and_then(|v| EnvFilter::try_new(v).ok())
        .unwrap_or_else(|| EnvFilter::new(DEFAULT))
}

#[cfg(test)]
mod tests {
    #[test]
    fn queue_preserves_complete_lines_and_a_disconnected_worker_falls_back() {
        use super::{Line, Record, Write, mpsc};
        let (tx, rx) = mpsc::sync_channel(2);
        let mut line = Line(Some(&tx));
        for bytes in [b"first\n".as_slice(), b"second\n"] { line.write_all(bytes).unwrap(); }
        for want in [b"first\n".as_slice(), b"second\n"] {
            let Record::Line(bytes) = rx.recv().unwrap() else { panic!() };
            assert_eq!(bytes, want);
        }
        drop(rx);
        assert_eq!(line.write(b"").unwrap(), 0);
    }

    use super::{DEFAULT, filter};
    use tracing_subscriber::filter::LevelFilter;

    fn read(cinder: Option<&str>, rust: Option<&str>) -> String {
        filter(cinder.map(str::to_owned), rust.map(str::to_owned)).to_string()
    }

    #[test]
    fn an_empty_value_is_as_unset() {
        assert_eq!(read(Some(""), None), DEFAULT);
        assert_eq!(read(Some("  "), None), DEFAULT);
        assert_eq!(read(Some(""), Some("warn")), "warn");
        let off = filter(Some(String::new()), None).max_level_hint();
        assert_ne!(
            off,
            Some(LevelFilter::OFF),
            "an empty CINDER_LOG must not silence every line"
        );
    }

    #[test]
    fn the_spaces_cmd_keeps_are_not_part_of_the_filter() {
        assert_eq!(read(Some("info "), None), "info");
        assert_eq!(
            read(Some("cinder_loader=trace,info "), None),
            "cinder_loader=trace,info"
        );
        assert_eq!(read(None, Some(" debug\r")), "debug");
    }

    #[test]
    fn cinder_log_wins_over_rust_log() {
        assert_eq!(read(Some("warn"), Some("trace")), "warn");
        assert_eq!(read(None, Some("trace")), "trace");
        assert_eq!(read(None, None), DEFAULT);
    }
}

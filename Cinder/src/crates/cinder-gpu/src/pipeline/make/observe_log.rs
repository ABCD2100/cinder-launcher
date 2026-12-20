//! Single bounded consumer for the optional PSO observation stream. The
//! writer owns no scheduling state and never touches the cache writer.
use std::collections::HashSet;
use std::fmt::Write;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use super::{Counts, Detail, Event, Key, Stamp, key, low};

const HISTORY_BYTES: u64 = 8 << 20;
const TICK: Duration = Duration::from_millis(250);
const TICKS: u32 = 14_400;
const BATCH: usize = 64;

type Prefix = Result<(File, u64), &'static str>;

pub(super) fn history_prefix(dir: Option<&Path>) -> Prefix {
    let path = dir.ok_or("disabled")?.join("drawn-pipelines.txt");
    let file = File::open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "absent",
        _ => "error",
    })?;
    let len = file.metadata().map_err(|_| "error")?.len();
    if len > HISTORY_BYTES {
        return Err("limit");
    }
    Ok((file, len))
}

#[derive(Default)]
struct History {
    status: &'static str,
    keys: HashSet<Key>,
}

impl History {
    fn read(prefix: Prefix) -> Self {
        match prefix {
            Ok((file, len)) => Self::read_len(file, len),
            Err(status) => Self { status, ..Self::default() },
        }
    }

    fn read_len(mut input: impl Read, len: u64) -> Self {
        if len > HISTORY_BYTES {
            return Self { status: "limit", ..Self::default() };
        }
        let mut bytes = vec![0u8; len as usize];
        if input.read_exact(&mut bytes).is_err() {
            return Self { status: "error", ..Self::default() };
        }
        let mut history = Self { status: "ok", ..Self::default() };
        for line in bytes.split(|b| *b == b'\n') {
            let line = line.trim_ascii();
            if line.is_empty() {
                continue;
            }
            // A torn suffix cannot certify absence. Keep confirmed matches,
            // including a complete final key without a trailing newline.
            if let Ok(text) = std::str::from_utf8(line)
                && let Some(k) = key(text)
                && k.iter().all(u8::is_ascii_hexdigit)
            {
                history.keys.insert(k);
            } else {
                history.status = "partial";
            }
        }
        history
    }

    fn drawn(&self, pso: Option<&Key>) -> &'static str {
        match pso {
            Some(k) if self.keys.contains(k) => "1",
            Some(_) if self.status == "ok" => "0",
            _ => "na",
        }
    }
}

fn text(k: Option<&Key>) -> &str {
    k.filter(|k| k.iter().all(u8::is_ascii_hexdigit))
        .and_then(|k| std::str::from_utf8(k).ok())
        .unwrap_or("na")
}

fn flag(value: bool) -> u8 {
    u8::from(value)
}

fn number(value: Option<u64>) -> String {
    value.map_or_else(|| "na".into(), |v| v.to_string())
}

#[derive(Default)]
struct Output {
    pid: u32,
    seq: u64,
    events: u64,
    registers: u64,
    asks: u64,
    peak: Option<u64>,
    private_peak: Option<u64>,
    bytes: u64,
    writer_us: u64,
    history: History,
    buffer: String,
}

impl Output {
    fn header(&mut self, event: &str, at: Stamp) {
        if !self.buffer.is_empty() {
            self.buffer.push('\n');
        }
        self.seq += 1;
        let _ = write!(
            self.buffer, "NEXT_PSO v=1 pid={} seq={} event={event} us={} tid={} frame={}",
            self.pid, self.seq, at.us, at.tid, at.frame,
        );
    }

    fn event(&mut self, e: Event) {
        self.events += 1;
        let name = match &e.detail {
            Detail::Sample { source: Some(_), .. } => {
                self.registers += 1;
                "register"
            }
            Detail::Sample { source: None, .. } => {
                self.asks += 1;
                "ask"
            }
            Detail::Queue { .. } => "queue",
            Detail::Build { .. } => "build",
            Detail::Finish { .. } => "finish",
            Detail::Wait { .. } => "wait",
            Detail::Drop { .. } => "drop",
            Detail::List { .. } => "list",
        };
        self.header(name, e.at);
        let out = &mut self.buffer;
        if !matches!(e.detail, Detail::List { .. }) {
            let _ = write!(out, " pso={} gen={}", text(e.pso.as_ref()), e.generation);
        }
        match e.detail {
            Detail::Sample { source, state: s } => {
                if let Some(source) = source {
                    let _ = write!(out, " source={source}");
                }
                let _ = write!(
                    out, " base={} quad={} compute={} described={} listed={} warmed={} world_load={} \
                    drawn={} ready={} low={} asked={} in_world={} holding={} queue_state={}",
                    text(s.base.as_ref()), flag(s.base.is_some()), flag(s.compute), flag(s.described),
                    flag(s.listed), flag(s.warmed), flag(s.world_load),
                    self.history.drawn(e.pso.as_ref()), s.ready, flag(s.low), flag(s.asked),
                    flag(s.in_world), flag(s.holding), s.queue_state,
                );
            }
            Detail::Queue { priority, depth } => {
                let _ = write!(out, " priority={priority} depth={depth}");
            }
            Detail::Build { worker } => {
                let _ = write!(out, " worker={worker}");
            }
            Detail::Finish { result, skip, host, policy, low } => {
                let _ = write!(out, " result={result} skip={skip} low={}", flag(low));
                if let Some((n, us)) = host {
                    let _ = write!(out, " host_calls={n} host_us={us}");
                } else {
                    out.push_str(" host_calls=na host_us=na");
                }
                if let Some(p) = policy {
                    let _ = write!(
                        out, " low_start={} keep_drawn={} keep={} warming={} expected={}",
                        flag(p.low_start), flag(p.keep_drawn), flag(p.keep), flag(p.warming),
                        flag(p.expected),
                    );
                } else {
                    out.push_str(" low_start=na keep_drawn=na keep=na warming=na expected=na");
                }
            }
            Detail::Wait { issued, returned, span, part, parts, mode, ready, missed } => {
                let _ = write!(
                    out, " issued_us={issued} start_us={} mode={mode} ready={ready} budget_miss={} here={} part={part} parts={parts} returned_us={returned}",
                    span.start, flag(missed), flag(span.here),
                );
            }
            Detail::Drop { kind, ready } => {
                let _ = write!(out, " kind={kind} ready={ready}");
            }
            Detail::List { status, bases, quads, without_shader } => {
                let _ = write!(out, " status={status} bases={bases} quads={quads} without_shader={}",
                    number((status == "ok").then_some(without_shader)));
            }
        }
    }

    fn pressure(&mut self, commit: Option<(u64, u64)>, private: u64) {
        let (used, limit) = commit.unzip();
        let private = (private != 0).then_some(private);
        self.peak = self.peak.max(used);
        self.private_peak = self.private_peak.max(private);
        self.header("pressure", Stamp::now());
        let _ = write!(
            self.buffer, " used_b={} limit_b={} peak_b={} low={} private_b={} private_peak_b={} avail_b={}",
            number(used), number(limit), number(self.peak), flag(low()), number(private),
            number(self.private_peak), number(crate::host::available_physical_ram()),
        );
    }

    fn checkpoint(&mut self, status: &str, lost: u64, attempts: u64) {
        self.header("checkpoint", Stamp::now());
        let backlog = attempts.saturating_sub(lost).saturating_sub(self.events);
        let _ = write!(
            self.buffer, " lost={lost} host_ms={} registers={} asks={} status={status} \
            history={} history_keys={} events={} attempts={attempts} backlog={backlog} \
            diagnostics={} payload_b={} writer_us={}",
            crate::host::now_ms(), self.registers, self.asks, self.history.status,
            self.history.keys.len(), self.events, flag(cfg!(feature = "diagnostics")),
            self.bytes, self.writer_us,
        );
    }

    fn flush(&mut self) {
        // One stderr write for a burst. Every physical line has its own
        // version, sequence and original producer stamp, including line 2+.
        self.bytes += self.buffer.len() as u64;
        tracing::info!("{}", self.buffer);
        self.buffer.clear();
    }
}

pub(super) fn unavailable() {
    let mut out = Output {
        pid: std::process::id(),
        history: History { status: "error", ..History::default() },
        ..Output::default()
    };
    out.checkpoint("spawn_failed", 1, 1);
    out.flush();
}

pub(super) fn run(rx: Receiver<Event>, prefix: Prefix, counters: &Counts) {
    let started = Instant::now();
    let mut out = Output {
        pid: std::process::id(),
        history: History::read(prefix),
        buffer: String::with_capacity(BATCH * 384),
        ..Output::default()
    };
    out.writer_us = started.elapsed().as_micros() as u64;
    let mut tick = 0;
    let mut next = Instant::now();
    let mut last_counts = (0, 0, 0);
    loop {
        if Instant::now() >= next {
            let since = Instant::now();
            next = since + TICK;
            let lost = counters.lost.load(Relaxed);
            let attempts = counters.attempts.load(Relaxed);
            let limit = tick >= TICKS || attempts > super::EVENT_LIMIT;
            let counts = (attempts, out.events, lost);
            if limit || tick % 4 == 0 || counts != last_counts {
                out.checkpoint(if limit { "limit" } else { "running" }, lost, attempts);
                last_counts = counts;
            }
            out.pressure(crate::host::system_commit(), crate::host::private_bytes());
            out.flush();
            out.writer_us += since.elapsed().as_micros() as u64;
            if tick >= TICKS || (limit && counters.pending.load(Relaxed) == 0) {
                return;
            }
            tick += 1;
        }
        match rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(first) => {
                let since = Instant::now();
                let before = out.events;
                out.event(first);
                for event in rx.try_iter().take(BATCH - 1) {
                    out.event(event);
                }
                out.flush();
                counters.pending.fetch_sub(out.events - before, Relaxed);
                out.writer_us += since.elapsed().as_micros() as u64;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{Build, Enqueue, Pending, Sink, State, Wait};
    use std::sync::{Arc, Barrier, mpsc};

    #[test]
    fn drawn_history_never_infers_absence_from_a_partial_prefix() {
        let valid = b"1234567890abcdef1234567890abcdef\r\n";
        let known = key(std::str::from_utf8(&valid[..32]).unwrap()).unwrap();
        let other = [b'b';32];
        let input = [valid.as_slice(),b"torn"].concat();
        let frozen = History::read_len(input.as_slice(),valid.len() as u64);
        assert_eq!(frozen.drawn(Some(&known)),"1");
        assert_eq!(frozen.drawn(Some(&other)),"0");
        let partial = History::read_len(input.as_slice(),input.len() as u64);
        assert_eq!(partial.drawn(Some(&known)),"1");
        assert_eq!(partial.drawn(Some(&other)),"na");
        assert_eq!(History::read_len(input.as_slice(),input.len() as u64+1).status,"error");
        assert_eq!(History::read_len(input.as_slice(),HISTORY_BYTES+1).status,"limit");
        assert_eq!(History::read(Err("absent")).drawn(Some(&known)),"na");
    }

    fn sender() -> (Sink, Receiver<Event>) {
        let (tx,rx) = mpsc::channel();
        (Sink { tx, counts: Arc::new(Counts::default()) },rx)
    }

    #[test]
    fn only_one_first_ask_and_visit_keeps_its_generation_after_release() {
        let p = Pending::new(Vec::new(),None);
        let (sink,rx) = sender();
        Enqueue::new(&sink,&p,"warm",1).emit(&p);
        let first = Build::start(Some(&sink),&p,3);
        first.policy(false,false,false,true,true,true);
        assert!(p.release_if_unasked(false));
        let gate = Barrier::new(12);
        let winners = std::thread::scope(|s| {
            let workers: Vec<_> = (0..12).map(|_| s.spawn(|| {
                gate.wait();
                p.first_ask(91)
            })).collect();
            workers.into_iter().map(|w| u32::from(w.join().unwrap())).sum::<u32>()
        });
        assert_eq!(winners,1);
        assert!(!p.release_if_unasked(false));
        Enqueue::new(&sink,&p,"request",1).emit(&p);
        first.finish(&p,"release");
        let second = Build::start(Some(&sink),&p,0);
        second.disk();
        assert_eq!(second.host(|| 4),4);
        second.finish(&p,"publish");
        let records: Vec<_> = rx.try_iter().collect();
        assert_eq!(records.iter().map(|e| e.generation).collect::<Vec<_>>(),[1,1,2,1,2,2]);
        assert!(matches!(records[3].detail, Detail::Finish { result:"release", skip:"manifest", host:Some((0,0)), .. }));
        assert!(matches!(records[5].detail, Detail::Finish { result:"publish", skip:"disk", host:Some((1,_)), .. }));
    }

    #[test]
    fn bounded_nonblocking_observer_counts_full_disconnected_and_limit() {
        assert!(!super::super::enabled(Some("true")));
        assert!(!super::super::enabled(None));
        assert!(super::super::enabled(Some("1")));
        let (sink,rx) = sender();
        let make = || Event { at: Stamp::now(), pso:None, generation:0,
            detail:Detail::List { status:"ok",bases:0,quads:0,without_shader:0 } };
        sink.counts.pending.store(super::super::CAPACITY,Relaxed);
        sink.send(make());
        assert!(rx.try_recv().is_err());
        assert_eq!(sink.counts.pending.load(Relaxed),super::super::CAPACITY);
        sink.counts.pending.store(0,Relaxed);
        drop(rx);
        sink.send(make());
        assert_eq!(sink.counts.pending.load(Relaxed),0);
        sink.counts.attempts.store(super::super::EVENT_LIMIT,Relaxed);
        sink.send(make());
        assert_eq!(sink.counts.lost.load(Relaxed),3);
    }

    #[test]
    fn census_serializes_wait_parts_and_checkpoints_without_faking_a_draw() {
        let p = Pending::new(Vec::new(),None);
        let (sink,rx) = sender();
        let mut out = Output { pid: std::process::id(), history: History::read_len(&[][..],0), ..Default::default() };
        let event = |detail| Event {at:Stamp::now(),pso:key(p.key()),generation:0,detail};
        out.event(event(Detail::Sample {source:Some("title"),state:State::sample(&p)}));
        out.event(event(Detail::List {status:"ok",bases:0,quads:0,without_shader:0}));
        out.event(event(Detail::Sample {source:None,state:State::sample(&p)}));
        Enqueue::new(&sink,&p,"request",1).emit(&p);
        let mut wait = Wait { issued: Some(crate::host::now_us()),primary:None,lasting:None,missed:false };
        let visit = Build::start(Some(&sink),&p,1);
        visit.host(|| ());
        visit.finish(&p,"failed");
        wait.end(wait.start(),false);
        wait.measured(Duration::ZERO,true);
        wait.emit(&sink,&p,Stamp::now(),"frame",Some(false));
        for e in rx.try_iter() { out.event(e); }
        out.event(event(Detail::Drop {kind:"indirect",ready:"failed"}));
        out.pressure(Some((1,2)),3);
        out.checkpoint("running",0,out.events);
        assert_eq!(out.registers,1);
        assert_eq!(out.asks,1);
        assert!(out.buffer.contains("described=0"));
        assert!(out.buffer.contains("part=2 parts=2"));
        assert!(out.buffer.contains("backlog=0"));
        for (i,line) in out.buffer.lines().enumerate() {
            assert!(line.contains(&format!(" seq={} ",i+1)));
            assert!(line.split_whitespace().skip(1).all(|field| field.matches('=').count()==1));
        }
        println!("{}",out.buffer);
    }
}

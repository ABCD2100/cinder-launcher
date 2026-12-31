//! Faults in the title's script interpreter (`hooks::script`).
//!
//! Ported from Clancy (`ka1qux/clancy-larp` `script_vm.rs` + commit `14749f4865`).
//!
//! A script that reads or writes a field of an object that is null faults in
//! the interpreter with a small address: the field's offset. Players' reports
//! hit +0x3de5030 (read 0x2c, the videogame mission), +0x3de5cea (read 0) and
//! +0x3de5f4f (a write), each inside a call the game made into a script.
//!
//! Such a call now ends as a function of the script that returns 0 does
//! ([`end_call`], or [`returned`] if the frames cannot be checked), so the
//! game takes the call as done and goes on. Every byte of the layout
//! `hooks::script` describes is checked first, so a fault anywhere else ends
//! the run as before. `CINDER_SCRIPT_FAULT=1` leaves the fault to end the run.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows_sys::Win32::Foundation::EXCEPTION_ACCESS_VIOLATION;
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_POINTERS};

use crate::hooks::script;

pub(crate) mod empty_reads;

/// Addresses under this are no object: a null one plus a field's offset.
const NULL_PAGE_END: usize = 0x1_0000;

/// Frames of one call past which a thread is taken for something else.
const MOST_LEVELS: usize = 4096;

/// What [`call_end`] reads and [`end_call`] writes.
pub(crate) trait Memory {
    fn read(&self, at: usize, buf: &mut [u8]) -> bool;
    fn writable(&self, at: usize, len: usize) -> bool;
    fn write(&mut self, at: usize, bytes: &[u8]);

    fn word(&self, at: usize) -> Option<usize> {
        let mut b = [0u8; 8];
        self.read(at, &mut b).then(|| usize::from_le_bytes(b))
    }
    fn dword(&self, at: usize) -> Option<u32> {
        let mut b = [0u8; 4];
        self.read(at, &mut b).then(|| u32::from_le_bytes(b))
    }
}

/// The process's own memory, for the exception handler: nothing is touched
/// that the address space's bookkeeping does not show readable or writable.
struct Live;

impl Memory for Live {
    fn read(&self, at: usize, buf: &mut [u8]) -> bool {
        if at < NULL_PAGE_END || !crate::crash::readable(at, buf.len()) {
            return false;
        }
        // SAFETY: `buf.len()` bytes at `at` are committed readable memory.
        unsafe { std::ptr::copy_nonoverlapping(at as *const u8, buf.as_mut_ptr(), buf.len()) };
        true
    }
    fn writable(&self, at: usize, len: usize) -> bool {
        at >= NULL_PAGE_END && writable(at) && writable(at + len - 1)
    }
    fn write(&mut self, at: usize, bytes: &[u8]) {
        // SAFETY: checked writable by the caller; the title writes these
        // fields from this thread too.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) };
    }
}

/// Whether the page of `address` is committed, read-write and no guard page.
fn writable(address: usize) -> bool {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READWRITE, PAGE_GUARD, PAGE_READWRITE,
        VirtualQuery,
    };
    // SAFETY: a zeroed MEMORY_BASIC_INFORMATION is valid.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: reads the address space's bookkeeping, not `address` itself.
    let n = unsafe { VirtualQuery(address as *const _, &mut info, size_of_val(&info)) };
    n != 0
        && info.State == MEM_COMMIT
        && info.Protect & PAGE_GUARD == 0
        && matches!(info.Protect & 0xff, PAGE_READWRITE | PAGE_EXECUTE_READWRITE)
}

/// A call the game made into a script, to be ended where the fault is.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CallEnd {
    pub thread: usize,
    pub base_frame: usize,
    pub levels: usize,
    pub result: usize,
    pub locals: usize,
    pub resume: usize,
}

#[cfg(test)]
pub(crate) fn call_end(
    memory: &impl Memory,
    base: usize,
    rip: usize,
    rsp: usize,
    kind: usize,
    address: usize,
) -> Option<CallEnd> {
    let thread = in_a_call(memory, base, rip, rsp, kind, address)?;
    unwound(memory, base, rsp, thread)
}

/// How a fault's call ends: unwound by hand ([`end_call`]), or, where the
/// frames do not let the unwinding be checked but the call is the game's into
/// the interpreter all the same, as a returned function ([`returned`]).
pub(crate) enum Ending {
    Unwound(CallEnd),
    Returned { thread: usize, resume: usize },
}

pub(crate) fn ending(
    memory: &impl Memory,
    base: usize,
    rip: usize,
    rsp: usize,
    kind: usize,
    address: usize,
) -> Option<Ending> {
    let thread = in_a_call(memory, base, rip, rsp, kind, address)?;
    if let Some(end) = unwound(memory, base, rsp, thread) {
        return Some(Ending::Unwound(end));
    }
    if !memory.writable(thread.checked_add(script::STATE)?, 1) {
        return None;
    }
    Some(Ending::Returned {
        thread,
        resume: base.checked_add(script::EXIT)?,
    })
}

pub(crate) fn returned(thread: usize, memory: &mut impl Memory) {
    memory.write(thread + script::STATE, &[script::RETURNED]);
}

fn in_a_call(
    memory: &impl Memory,
    base: usize,
    rip: usize,
    rsp: usize,
    kind: usize,
    address: usize,
) -> Option<usize> {
    if !matches!(kind, 0 | 1)
        || address >= NULL_PAGE_END
        || !script::BODY.contains(&rip.checked_sub(base)?)
    {
        return None;
    }
    // No allocation: this runs in the exception handler.
    let mut found = [0u8; 32];
    for &(rva, want) in script::CODE {
        let found = found.get_mut(..want.len())?;
        if !memory.read(base.checked_add(rva)?, found) || found != want {
            return None;
        }
    }
    let at = |offset: usize| rsp.checked_add(offset);
    let thread = memory.word(at(script::THREAD_SLOT)?)?;
    let mut state = [0u8];
    if thread < NULL_PAGE_END
        || memory.word(at(script::STACK_SLOT)?)? != thread.checked_add(script::STACK)?
        || !memory.read(thread + script::STATE, &mut state)
        || state[0] != script::RUNNING
        || memory.word(at(script::RETURN_SLOT)?)? != base.checked_add(script::CALLED_FROM)?
        || memory.word(at(script::WRAPPER_SLOT)?)? != base.checked_add(script::WRAPPER_RETURN)?
    {
        return None;
    }
    Some(thread)
}

fn unwound(memory: &impl Memory, base: usize, rsp: usize, thread: usize) -> Option<CallEnd> {
    let at = |offset: usize| rsp.checked_add(offset);
    let frame = memory.word(thread + script::FRAME)?;
    let base_frame = memory.word(thread + script::BASE_FRAME)?;
    let depth = frame.checked_sub(base_frame)?;
    let levels = depth / script::FRAME_SIZE + 1;
    if base_frame < NULL_PAGE_END || depth % script::FRAME_SIZE != 0 || levels > MOST_LEVELS {
        return None;
    }
    let result = memory.word(base_frame + script::FRAME_ARGUMENTS)?;
    let top = memory.word(thread + script::STACK)?;
    if result < NULL_PAGE_END || result != memory.word(at(script::R15_SLOT)?)? || result > top {
        return None;
    }
    let locals = memory.word(base_frame + script::FRAME_LOCALS)?;
    let fields = [
        script::FRAME,
        script::BASE_FRAME,
        script::LOCALS,
        script::STACK,
    ];
    if !memory.writable(result, 8)
        || !memory.writable(thread + script::STATE, 1)
        || !fields.iter().all(|&f| memory.writable(thread + f, 8))
    {
        return None;
    }
    Some(CallEnd {
        thread,
        base_frame,
        levels,
        result,
        locals,
        resume: base.checked_add(script::EXIT)?,
    })
}

pub(crate) fn end_call(end: &CallEnd, memory: &mut impl Memory, tls: usize) {
    let word = |v: usize| v.to_le_bytes();
    memory.write(end.result, &word(0));
    memory.write(end.thread + script::STACK, &word(end.result + 8));
    memory.write(end.thread + script::LOCALS, &word(end.locals));
    memory.write(
        end.thread + script::FRAME,
        &word(end.base_frame - script::FRAME_SIZE),
    );
    if tls >= NULL_PAGE_END {
        pop_tls_calls(memory, tls, end.levels);
    }
    memory.write(end.thread + script::STATE, &[script::RETURNED]);
}

fn pop_tls_calls(memory: &mut impl Memory, tls: usize, levels: usize) {
    for _ in 0..levels {
        let Some(depth) = memory.dword(tls + script::TLS_DEPTH).map(|d| d as i32) else {
            return;
        };
        if !(1..=script::TLS_MAX_DEPTH).contains(&depth) {
            return;
        }
        let entry = tls + script::TLS_CALLS + depth as usize * 8;
        let Some(overflow) = memory.dword(tls + script::TLS_OVERFLOW) else {
            return;
        };
        if !memory.writable(entry, 8) || !memory.writable(tls + script::TLS_DEPTH, 8) {
            return;
        }
        memory.write(entry, &0u64.to_le_bytes());
        if overflow != 0 {
            memory.write(tls + script::TLS_OVERFLOW, &(overflow - 1).to_le_bytes());
        } else {
            memory.write(tls + script::TLS_DEPTH, &((depth - 1) as u32).to_le_bytes());
        }
    }
}

fn kept_fault() -> bool {
    static KEEP: OnceLock<bool> = OnceLock::new();
    *KEEP.get_or_init(|| std::env::var("CINDER_SCRIPT_FAULT").is_ok_and(|v| v.trim() == "1"))
}

fn tls_block() -> usize {
    let array: usize;
    // SAFETY: the thread's TLS array pointer, a plain load.
    unsafe {
        std::arch::asm!("mov {}, gs:[0x58]", out(reg) array, options(nostack, readonly, preserves_flags))
    };
    Live.word(array).unwrap_or(0)
}

/// For the vectored handler: a script's fault through a null object inside
/// the interpreter, in a call the game made, ends that call (`true`: continue
/// execution at the interpreter's exit).
///
/// # Safety
/// `info` comes from the system, for an exception being dispatched on this
/// thread, with its record and context non-null.
pub(crate) unsafe fn past_null_object(info: *mut EXCEPTION_POINTERS) -> bool {
    static ENDED: AtomicU64 = AtomicU64::new(0);
    // SAFETY: the caller checked both pointers.
    let (record, context) = unsafe { (&*(*info).ExceptionRecord, &mut *(*info).ContextRecord) };
    if record.ExceptionCode != EXCEPTION_ACCESS_VIOLATION
        || record.NumberParameters < 2
        || record.ExceptionInformation[1] >= NULL_PAGE_END
        || kept_fault()
    {
        return false;
    }
    let rip = context.Rip as usize;
    let Some((image, rva)) = crate::crash::module_and_offset(rip) else {
        return false;
    };
    if !crate::hooks::is_1_0_2_1(&image) {
        return false;
    }
    let (kind, address) = (
        record.ExceptionInformation[0],
        record.ExceptionInformation[1],
    );
    let base = rip - rva;
    let Some(ending) = ending(&Live, base, rip, context.Rsp as usize, kind, address) else {
        return false;
    };
    let n = ENDED.load(Relaxed) + 1;
    let said = n
        .is_power_of_two()
        .then(|| report_lines(&image, rva, context));
    let (resume, levels, how) = match &ending {
        Ending::Unwound(end) => {
            end_call(end, &mut Live, tls_block());
            (end.resume, end.levels, "unwound")
        }
        Ending::Returned { thread, resume } => {
            returned(*thread, &mut Live);
            (*resume, 0, "as a returned function")
        }
    };
    context.Rip = resume as u64;
    let n = ENDED.fetch_add(1, Relaxed) + 1;
    if let Some(lines) = said {
        let access = if kind == 1 { "wrote" } else { "read" };
        tracing::warn!(
            at = format_args!("title+{rva:#x}"),
            address = format_args!("{address:#x}"),
            ended = n,
            levels,
            how,
            "script: a script {access} through a null object in a call the game made: that call ended there as a \
             return of 0 and the game goes on; a step of a scene or mission may be skipped (said at the 1st, 2nd, \
             4th... time; CINDER_SCRIPT_FAULT=1 ends the run there instead)"
        );
        for line in lines {
            tracing::warn!("{}", line.trim_start());
        }
    }
    true
}

fn words(address: usize, n: usize) -> Option<String> {
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        out.push(format!("{:x}", Live.word(address.checked_add(i * 8)?)?));
    }
    Some(out.join(" "))
}

fn word(address: usize) -> Option<usize> {
    Live.word(address)
}

fn thread_of(context: &CONTEXT) -> usize {
    let rsp = context.Rsp as usize;
    match (
        word(rsp + script::THREAD_SLOT),
        word(rsp + script::STACK_SLOT),
    ) {
        (Some(thread), Some(stack)) if thread.checked_add(script::STACK) == Some(stack) => thread,
        _ => context.Rbp as usize,
    }
}

pub(crate) fn report_lines(image: &str, rva: usize, context: &CONTEXT) -> Vec<String> {
    let mut lines = Vec::new();
    if !crate::hooks::is_1_0_2_1(image) || !script::BODY.contains(&rva) {
        return lines;
    }
    lines.push(
        "  script: the fault is in the title's script interpreter; a small address is a field of a null object \
         the script read or wrote"
            .to_owned(),
    );
    let thread = thread_of(context);
    if let Some(frame) = word(thread + script::FRAME) {
        let program = word(frame + 8).unwrap_or(0);
        lines.push(format!(
            "  script frame {frame:#x} (thread {thread:#x}): {}; program {program:#x}: {}",
            words(frame, 6).unwrap_or_default(),
            words(program, 8).unwrap_or_default()
        ));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Synthetic(Vec<(usize, Vec<u8>)>);

    impl Synthetic {
        fn of_a_call(
            base: usize,
            rsp: usize,
            thread: usize,
            levels: usize,
            tls: usize,
            depth: u32,
        ) -> Synthetic {
            let mut regions: Vec<(usize, Vec<u8>)> = script::CODE
                .iter()
                .map(|&(rva, bytes)| (base + rva, bytes.to_vec()))
                .collect();
            let mut word =
                |at: usize, value: usize| regions.push((at, value.to_le_bytes().to_vec()));
            let (frames, stack) = (0x5000_0000, 0x6000_0000);
            word(rsp + script::THREAD_SLOT, thread);
            word(rsp + script::STACK_SLOT, thread + script::STACK);
            word(rsp + script::R15_SLOT, stack);
            word(rsp + script::RETURN_SLOT, base + script::CALLED_FROM);
            word(rsp + script::WRAPPER_SLOT, base + script::WRAPPER_RETURN);
            word(
                thread + script::FRAME,
                frames + (levels - 1) * script::FRAME_SIZE,
            );
            word(thread + script::BASE_FRAME, frames);
            word(thread + script::LOCALS, 0x7000_0400);
            word(thread + script::STACK, stack + 0x80);
            word(frames + script::FRAME_ARGUMENTS, stack);
            word(frames + script::FRAME_LOCALS, 0x7000_0000);
            word(stack, 0x1234);
            regions.push((thread + script::STATE, vec![script::RUNNING]));
            let mut list = vec![0u8; 0x1000];
            list[script::TLS_DEPTH..script::TLS_DEPTH + 4].copy_from_slice(&depth.to_le_bytes());
            for i in 1..=depth as usize {
                list[script::TLS_CALLS + i * 8..script::TLS_CALLS + i * 8 + 8]
                    .copy_from_slice(&[0xaa; 8]);
            }
            regions.push((tls, list));
            Synthetic(regions)
        }

        fn set(&mut self, at: usize, bytes: &[u8]) {
            self.0
                .retain(|(start, b)| at + bytes.len() <= *start || *start + b.len() <= at);
            self.0.push((at, bytes.to_vec()));
        }

        fn region(&self, at: usize, len: usize) -> Option<(usize, usize)> {
            self.0
                .iter()
                .enumerate()
                .find(|(_, (start, b))| at >= *start && at + len <= start + b.len())
                .map(|(i, (start, _))| (i, at - start))
        }
    }

    impl Memory for Synthetic {
        fn read(&self, at: usize, buf: &mut [u8]) -> bool {
            let Some((i, off)) = self.region(at, buf.len()) else {
                return false;
            };
            buf.copy_from_slice(&self.0[i].1[off..off + buf.len()]);
            true
        }
        fn writable(&self, at: usize, len: usize) -> bool {
            self.region(at, len).is_some()
        }
        fn write(&mut self, at: usize, bytes: &[u8]) {
            let (i, off) = self
                .region(at, bytes.len())
                .expect("written where it was checked");
            self.0[i].1[off..off + bytes.len()].copy_from_slice(bytes);
        }
    }

    const BASE: usize = 0x7ffe_3bc1_c000;
    const RSP: usize = 0xc3_1c5f_e420;
    const THREAD: usize = 0x9_35b8_d010;
    const TLS: usize = 0x1_0000_0000;

    fn end_of(memory: &Synthetic, rva: usize, kind: usize, address: usize) -> Option<CallEnd> {
        call_end(memory, BASE, BASE + rva, RSP, kind, address)
    }

    #[test]
    fn a_null_object_in_a_call_the_game_made_ends_that_call() {
        let memory = Synthetic::of_a_call(BASE, RSP, THREAD, 3, TLS, 5);
        let end = CallEnd {
            thread: THREAD,
            base_frame: 0x5000_0000,
            levels: 3,
            result: 0x6000_0000,
            locals: 0x7000_0000,
            resume: BASE + script::EXIT,
        };
        assert_eq!(end_of(&memory, 0x3de5030, 0, 0x2c), Some(end));
        assert!(end_of(&memory, 0x3de5cea, 0, 0).is_some());
        assert!(end_of(&memory, 0x3de5f4f, 1, 0x8).is_some());
    }

    #[test]
    fn a_call_whose_frames_do_not_check_ends_as_a_returned_function() {
        let mut memory = Synthetic::of_a_call(BASE, RSP, THREAD, 1, TLS, 5);
        memory.set(RSP + script::R15_SLOT, &0x6000_0030usize.to_le_bytes());
        let rip = BASE + 0x3de5030;
        assert!(call_end(&memory, BASE, rip, RSP, 0, 0x2c).is_none());
        let Some(Ending::Returned { thread, resume }) = ending(&memory, BASE, rip, RSP, 0, 0x2c) else {
            panic!("no ending as a returned function");
        };
        assert_eq!((thread, resume), (THREAD, BASE + script::EXIT));
        returned(thread, &mut memory);
        let mut state = [0u8];
        assert!(memory.read(THREAD + script::STATE, &mut state));
        assert_eq!(state[0], script::RETURNED);
        let full = Synthetic::of_a_call(BASE, RSP, THREAD, 3, TLS, 5);
        assert!(matches!(ending(&full, BASE, rip, RSP, 0, 0x2c), Some(Ending::Unwound(_))));
        let mut other = Synthetic::of_a_call(BASE, RSP, THREAD, 1, TLS, 5);
        other.set(RSP + script::WRAPPER_SLOT, &(BASE + 0x10).to_le_bytes());
        assert!(ending(&other, BASE, rip, RSP, 0, 0x2c).is_none());
    }

    #[test]
    fn the_call_ends_as_a_last_return_of_0_does() {
        let mut memory = Synthetic::of_a_call(BASE, RSP, THREAD, 3, TLS, 5);
        let end = end_of(&memory, 0x3de5030, 0, 0x2c).unwrap();
        end_call(&end, &mut memory, TLS);
        assert_eq!(memory.word(end.result), Some(0));
        assert_eq!(memory.word(THREAD + script::STACK), Some(end.result + 8));
        assert_eq!(memory.word(THREAD + script::LOCALS), Some(end.locals));
        assert_eq!(memory.word(THREAD + script::FRAME), Some(end.base_frame - script::FRAME_SIZE));
        assert_eq!(memory.dword(TLS + script::TLS_DEPTH), Some(2));
        let mut state = [0u8];
        assert!(memory.read(THREAD + script::STATE, &mut state));
        assert_eq!(state[0], script::RETURNED);
    }
}

//! Interpreter reads only. Adapted from LarpCity 797c7e0f58 (GPL-3.0-or-later).
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use iced_x86::{Decoder, DecoderOptions, Mnemonic};
use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION};
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_RECORD};

use crate::crash::{CMP_FLAGS, gpr};
/// Windows maps nothing in the first 64 KiB of a process.
const NOTHING_IS_MAPPED_BELOW: usize = 0x1_0000;

/// The interpreter's reads through an address of its script: the instruction,
/// and where it stands. Each is followed by the store of what was read to the
/// script's stack, the two compares by the branch to "no such element".
const SCRIPT_READS: &[(&[u8], &[usize])] = &[
    // mov edx, dword ptr [rdx]
    (&[0x8b, 0x12], &[0x3de_5030]),
    // movzx edx, byte ptr [rdx]
    (&[0x0f, 0xb6, 0x12], &[0x3de_45d8]),
    // movzx edx, word ptr [rdx]
    (&[0x0f, 0xb7, 0x12], &[0x3de_4ae7]),
    // movsx edx, byte ptr [rdx]
    (&[0x0f, 0xbe, 0x12], &[0x3de_4412]),
    // movsx edx, word ptr [rdx]
    (&[0x0f, 0xbf, 0x12], &[0x3de_475c]),
    // mov rdx, qword ptr [rdx]
    (&[0x48, 0x8b, 0x12], &[0x3de_5553]),
    // cmp ecx, dword ptr [rdx + 8]
    (&[0x3b, 0x4a, 0x08], &[0x3de_52cb]),
    // cmp edx, dword ptr [rax + 8]
    (&[0x3b, 0x50, 0x08], &[0x3de_27ee, 0x3de_29d2, 0x3de_2c30, 0x3de_2f54, 0x3de_39f1, 0x3de_9530]),
    // mov edx, dword ptr [rdx + 8]
    (&[0x8b, 0x52, 0x08], &[0x3de_915c, 0x3de_916c]),
    // mov eax, dword ptr [rax + rdx]
    (&[0x8b, 0x04, 0x10], &[0x3de_683b]),
    // mov ecx, dword ptr [rcx + rdx]
    (&[0x8b, 0x0c, 0x11], &[0x3de_3655, 0x3de_4797]),
    // movzx ecx, byte ptr [rcx + rdx]
    (&[0x0f, 0xb6, 0x0c, 0x11], &[0x3de_2b48, 0x3de_39b5]),
    // movzx ecx, word ptr [rcx + rdx]
    (&[0x0f, 0xb7, 0x0c, 0x11], &[0x3de_312e, 0x3de_6dc8]),
    // movsx ecx, byte ptr [rcx + rdx]
    (&[0x0f, 0xbe, 0x0c, 0x11], &[0x3de_2963, 0x3de_61cd]),
    // movsx ecx, word ptr [rcx + rdx]
    (&[0x0f, 0xbf, 0x0c, 0x11], &[0x3de_2dd7, 0x3de_508d]),
    // mov rax, qword ptr [rax + rdx]
    (&[0x48, 0x8b, 0x04, 0x10], &[0x3de_6899]),
    // mov rcx, qword ptr [rcx + rdx]
    (&[0x48, 0x8b, 0x0c, 0x11], &[0x3de_460a, 0x3de_5401]),
    // mov eax, dword ptr [rax + rdx + 8]
    (&[0x8b, 0x44, 0x10, 0x08], &[0x3de_62ca]),
    // mov ecx, dword ptr [rcx + rdx + 8]
    (&[0x8b, 0x4c, 0x11, 0x08], &[0x3de_298c, 0x3de_6d94]),
    // mov ecx, dword ptr [rcx + rdx + 0x18]
    (&[0x8b, 0x4c, 0x11, 0x18], &[0x3de_53eb]),
    // movzx ecx, byte ptr [rcx + rdx + 8]
    (&[0x0f, 0xb6, 0x4c, 0x11, 0x08], &[0x3de_527d, 0x3de_8e27]),
    // movzx ecx, byte ptr [rcx + rdx + 0x18]
    (&[0x0f, 0xb6, 0x4c, 0x11, 0x18], &[0x3de_49a5]),
    // movzx ecx, word ptr [rcx + rdx + 8]
    (&[0x0f, 0xb7, 0x4c, 0x11, 0x08], &[0x3de_792b, 0x3de_9724]),
    // movzx ecx, word ptr [rcx + rdx + 0x18]
    (&[0x0f, 0xb7, 0x4c, 0x11, 0x18], &[0x3de_4f10]),
    // movsx ecx, byte ptr [rcx + rdx + 8]
    (&[0x0f, 0xbe, 0x4c, 0x11, 0x08], &[0x3de_64b2, 0x3de_8a50]),
    // movsx ecx, byte ptr [rcx + rdx + 0x18]
    (&[0x0f, 0xbe, 0x4c, 0x11, 0x18], &[0x3de_498e]),
    // movsx ecx, word ptr [rcx + rdx + 8]
    (&[0x0f, 0xbf, 0x4c, 0x11, 0x08], &[0x3de_45c6, 0x3de_922e]),
    // movsx ecx, word ptr [rcx + rdx + 0x18]
    (&[0x0f, 0xbf, 0x4c, 0x11, 0x18], &[0x3de_4ad5]),
    // mov rax, qword ptr [rax + rdx + 8]
    (&[0x48, 0x8b, 0x44, 0x10, 0x08], &[0x3de_531d]),
    // mov rcx, qword ptr [rcx + rdx + 8]
    (&[0x48, 0x8b, 0x4c, 0x11, 0x08], &[0x3de_2b7b, 0x3de_5770]),
    // mov rcx, qword ptr [rcx + rdx + 0x18]
    (&[0x48, 0x8b, 0x4c, 0x11, 0x18], &[0x3de_591f]),
];

#[derive(Clone, Copy)]
enum Gives {
    /// 0 in this register.
    Zero(u8),
    /// The flags of comparing this register's low half with 0.
    ComparedWithZero(u8),
}

struct ScriptRead {
    at: usize,
    code: &'static [u8],
    gives: Gives,
}

/// The mapped image, and its script reads by their place.
struct Image {
    base: usize,
    script: Vec<ScriptRead>,
}

/// None: another build, other code, or switched off.
static IMAGE: OnceLock<Image> = OnceLock::new();
static ANSWERED: AtomicU64 = AtomicU64::new(0);

/// # Safety
/// The caller verified the full retail image hash and size. Its code stays
/// mapped for the lifetime of the exception handler.
pub unsafe fn enable_empty_reads(base: usize) {
    match Image::with(base, |at, code| {
        // SAFETY: all 49 offsets lie in the verified image's text.
        unsafe { std::slice::from_raw_parts((base + at) as *const u8, code.len()) == code }
    }) {
        Ok(image) => { let _ = IMAGE.set(image); }
        Err(at) => tracing::warn!(at, "unexpected script code, empty reads disabled"),
    }
}

pub(crate) fn count() -> u64 {
    ANSWERED.load(Ordering::Relaxed)
}

pub(crate) fn answer(record: &EXCEPTION_RECORD, context: &mut CONTEXT) -> bool {
    if let Some(image) = IMAGE.get() {
        if image.answer(record, context, |at, code| {
            // SAFETY: installed text only, unchanged lifetime, recheck the complete instruction.
            unsafe { std::slice::from_raw_parts((image.base + at) as *const u8, code.len()) == code }
        }).is_some() {
            ANSWERED.fetch_add(1, Ordering::Relaxed);
            return true;
        }
    }
    false
}

impl Image {
    /// The image at `base`, if `holds` says of every place that it has the
    /// code expected; else the first that does not.
    fn with(base: usize, holds: impl Fn(usize, &[u8]) -> bool) -> Result<Self, usize> {
        let mut script = Vec::new();
        for (code, places) in SCRIPT_READS {
            let i = Decoder::new(64, code, DecoderOptions::NONE).decode();
            if i.len() != code.len() { return Err(places[0]); }
            let register = i.op0_register().full_register().number() as u8;
            let gives = match i.mnemonic() {
                Mnemonic::Mov | Mnemonic::Movzx | Mnemonic::Movsx => Gives::Zero(register),
                Mnemonic::Cmp => Gives::ComparedWithZero(register),
                _ => return Err(places[0]),
            };
            for &at in *places {
                if !holds(at, code) {
                    return Err(at);
                }
                script.push(ScriptRead { at, code, gives });
            }
        }
        script.sort_unstable_by_key(|r| r.at);
        Ok(Self { base, script })
    }

    /// The place of the read that was answered.
    fn answer(&self, record: &EXCEPTION_RECORD, context: &mut CONTEXT, holds: impl Fn(usize, &[u8]) -> bool) -> Option<usize> {
        let [kind, address] = [record.ExceptionInformation[0], record.ExceptionInformation[1]];
        let at_nothing = record.ExceptionCode == EXCEPTION_ACCESS_VIOLATION
            && record.NumberParameters >= 2
            && kind == 0
            && address < NOTHING_IS_MAPPED_BELOW
            && record.ExceptionAddress as u64 == context.Rip;
        if !at_nothing {
            return None;
        }
        let rva = (context.Rip as usize).checked_sub(self.base)?;
        if let Ok(i) = self.script.binary_search_by_key(&rva, |r| r.at) {
            let read = &self.script[i];
            if !holds(rva, read.code) { return None; }
            match read.gives {
                Gives::Zero(n) => *gpr(context, n) = 0,
                Gives::ComparedWithZero(n) => {
                    let flags = flags_of_comparing_with_zero(*gpr(context, n) as u32);
                    context.EFlags = context.EFlags & !CMP_FLAGS | flags;
                }
            }
            context.Rip += read.code.len() as u64;
            return Some(rva);
        }
        None
    }
}


/// `cmp <a>, 0`: no carry, no overflow, no borrow into the upper half of a
/// byte; zero, sign and the parity of the low byte are `a`'s own.
fn flags_of_comparing_with_zero(a: u32) -> u32 {
    u32::from((a as u8).count_ones().is_multiple_of(2)) << 2 | u32::from(a == 0) << 6 | (a >> 31) << 7
}

#[cfg(test)]
mod tests {
    use super::*;


    const BASE: usize = 0x1_4000_0000;

    fn image() -> Image {
        Image::with(BASE, |_, _| true).ok().expect("every place holds its code")
    }

    fn read_of(address: usize, at: usize) -> EXCEPTION_RECORD {
        // SAFETY: integers, a pointer and an array of integers.
        let mut record: EXCEPTION_RECORD = unsafe { std::mem::zeroed() };
        record.ExceptionCode = EXCEPTION_ACCESS_VIOLATION;
        record.ExceptionAddress = (BASE + at) as *mut _;
        record.NumberParameters = 2;
        record.ExceptionInformation[1] = address;
        record
    }

    /// All general registers `!0`, at `at`, over `stack`.
    fn context(at: usize, stack: &[usize]) -> CONTEXT {
        // SAFETY: integers and arrays of integers.
        let mut context: CONTEXT = unsafe { std::mem::zeroed() };
        for n in 0..16 {
            *gpr(&mut context, n) = !0;
        }
        context.Rsp = stack.as_ptr() as u64;
        context.Rip = (BASE + at) as u64;
        context
    }

    /// The three places of players' crash reports, by hand: what the register
    /// holds and where the next instruction is.
    #[test]
    fn a_scripts_read_of_nothing_gives_zero() {
        type Register = fn(&CONTEXT) -> u64;
        let seen: [(usize, usize, usize, Register); 3] = [
            (0x3de_5030, 0x2c, 0x3de_5032, |c| c.Rdx),
            (0x3de_527d, 0x8, 0x3de_5282, |c| c.Rcx),
            (0x3de_915c, 0x8, 0x3de_915f, |c| c.Rdx),
        ];
        for (at, address, next, register) in seen {
            let mut c = context(at, &[]);
            assert_eq!(image().answer(&read_of(address, at), &mut c, |_, _| true), Some(at), "{at:#x}");
            assert_eq!((c.Rip, register(&c)), ((BASE + next) as u64, 0), "{at:#x}");
            assert_eq!(c.Rbx, !0, "{at:#x}: another register");
        }
    }

    #[test]
    fn only_reads_below_64_kib_at_the_listed_places_count() {
        type Change = fn(&mut EXCEPTION_RECORD, &mut CONTEXT);
        let changes: [(&str, bool, Change); 9] = [
            ("the read itself", true, |_, _| {}),
            ("the last address nothing is mapped at", true, |r, _| r.ExceptionInformation[1] = 0xffff),
            ("a stale address", false, |r, _| r.ExceptionInformation[1] = 0x1_0000),
            ("execute", false, |r, _| r.ExceptionInformation[0] = 8),
            ("a write", false, |r, _| r.ExceptionInformation[0] = 1),
            ("another exception", false, |r, _| r.ExceptionCode += 1),
            ("no details", false, |r, _| r.NumberParameters = 0),
            ("reported elsewhere", false, |r, _| r.ExceptionAddress = (BASE + 0x3de_5032) as *mut _),
            // The interpreter's read of a program it is to call: not listed.
            ("the read of a call", false, |r, c| {
                r.ExceptionAddress = (BASE + 0x3de_5cea) as *mut _;
                c.Rip = (BASE + 0x3de_5cea) as u64;
            }),
        ];
        for (what, expected, change) in changes {
            let (mut record, mut c) = (read_of(0x2c, 0x3de_5030), context(0x3de_5030, &[]));
            change(&mut record, &mut c);
            let before = c.Rip;
            assert_eq!(image().answer(&record, &mut c, |_, _| true).is_some(), expected, "{what}");
            assert_eq!(c.Rip == before, !expected, "{what}: where it goes on");
        }
    }

    #[test]
    fn exact_instructions_and_cmp_flags() {
        let image = image();
        assert_eq!(image.script.len(), 49);
        for read in &image.script {
            let mut c = context(read.at, &[]);
            let record = read_of(0, read.at);
            assert_eq!(image.answer(&record, &mut c, |_, _| false), None);
            assert_eq!(image.answer(&record, &mut c, |_, code| code == read.code), Some(read.at));
            assert_eq!(c.Rip, (BASE + read.at + read.code.len()) as u64);
        }
        for (value, flags) in [(0, 0x44), (1, 0), (0x8000_0000, 0x84)] {
            let at = 0x3de_52cb;
            let mut c = context(at, &[]);
            c.Rcx = value;
            c.EFlags = 0x202 | CMP_FLAGS;
            assert_eq!(image.answer(&read_of(8, at), &mut c, |_, _| true), Some(at));
            assert_eq!((c.EFlags, c.Rcx), (0x202 | flags, value));
        }
    }
}

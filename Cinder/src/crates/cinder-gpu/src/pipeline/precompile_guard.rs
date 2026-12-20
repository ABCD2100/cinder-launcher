//! Opt-in isolation of speculative host pipeline builds on native Windows.
//!
//! Each in-flight key has its own journal entry. An interrupted task leaves
//! its entry behind, and a later run defers that key until a draw or dispatch
//! needs it. The journal never modifies pipeline blobs or warm-bad.txt.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use super::super::blobs::WindowsIdentity;

const PREFIX: &str = "precompile-guard-v2-";
const MARKER: &str = "active-";
static NATIVE_IDENTITY: OnceLock<Option<WindowsIdentity>> = OnceLock::new();
static ENABLED: OnceLock<bool> = OnceLock::new();
static STATE: OnceLock<Option<State>> = OnceLock::new();

struct State {
    directory: PathBuf,
    // Exclusive Windows sharing remains in effect until this process exits.
    _owner: File,
    suspicious: Mutex<HashSet<String>>,
    active: Mutex<HashMap<String, usize>>,
}

impl State {
    fn open(directory: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&directory)?;
        let owner = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(directory.join("owner.lock"))?;
        let mut suspicious = HashSet::new();
        for entry in fs::read_dir(&directory)? {
            let entry = entry?;
            let name = entry.file_name();
            let key = name.to_str().and_then(|name| name.strip_prefix(MARKER));
            if let Some(key) = key.filter(|key| is_key(key))
                && entry.file_type()?.is_file()
            {
                suspicious.insert(key.to_owned());
            }
        }
        Ok(Self { directory, _owner: owner, suspicious: Mutex::new(suspicious), active: Mutex::new(HashMap::new()) })
    }

    fn marker(&self, key: &str) -> PathBuf {
        self.directory.join(format!("{MARKER}{key}"))
    }

    fn begin(&self, key: &str) -> io::Result<Option<Task<'_>>> {
        if !is_key(key) || self.suspicious.lock().unwrap_or_else(|e| e.into_inner()).contains(key) {
            return Ok(None);
        }
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let count = active.entry(key.to_owned()).or_default();
        if *count == 0 {
            // Creating the entry is the journal update. It is visible before
            // the driver is called and survives termination of this process.
            match File::create_new(self.marker(key)) {
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => {
                    active.remove(key);
                    return Err(error);
                }
            }
        }
        *count += 1;
        Ok(Some(Task { state: self, key: key.to_owned() }))
    }

    fn remove_marker(&self, key: &str) {
        match fs::remove_file(self.marker(key)) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => tracing::warn!(pipeline = key, %error, "precompile guard: could not remove journal entry"),
        }
    }
}

/// Native adapter, driver and PIX mode, published before pipeline workers run.
pub(crate) fn set_windows_identity(identity: Option<WindowsIdentity>) {
    let _ = NATIVE_IDENTITY.set(identity);
}

pub(super) struct Task<'a> {
    state: &'a State,
    key: String,
}

impl Task<'static> {
    pub(super) fn begin(key: &str) -> Option<Self> {
        match state()?.begin(key) {
            Ok(task) => task,
            Err(error) => {
                tracing::warn!(pipeline = key, %error, "precompile guard: build is proceeding without a journal entry");
                None
            }
        }
    }
}

impl Drop for Task<'_> {
    fn drop(&mut self) {
        let mut active = self.state.active.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(count) = active.get_mut(&self.key) {
            *count -= 1;
            if *count == 0 {
                active.remove(&self.key);
                self.state.remove_marker(&self.key);
            }
        }
    }
}

pub(super) fn defer_suspect(key: &str) -> bool {
    state().is_some_and(|state| state.suspicious.lock().unwrap_or_else(|e| e.into_inner()).contains(key))
}

/// A successful build after a real request clears the previous run's entry.
/// Suspect keys cannot start speculative tasks in this process, so this
/// cannot remove a current task's marker.
pub(super) fn resolved(key: &str) {
    if let Some(Some(state)) = STATE.get() {
        if state.suspicious.lock().unwrap_or_else(|e| e.into_inner()).remove(key) {
            state.remove_marker(key);
        }
    }
}

fn state() -> Option<&'static State> {
    if !*ENABLED.get_or_init(|| cinder_core::switch::asked("CINDER_PRECOMPILE_GUARD") == Some(true)) {
        return None;
    }
    // A caller before device setup must not disable the journal for the run.
    // Wine and native devices with incomplete identity have no journal.
    let identity = NATIVE_IDENTITY.get().copied().flatten()?;
    let root = super::super::blobs::dir()?;
    STATE
        .get_or_init(|| {
            let directory = scoped_directory(root, identity);
            match State::open(directory) {
                Ok(state) => {
                    let count = state.suspicious.lock().unwrap_or_else(|e| e.into_inner()).len();
                    if count != 0 {
                        tracing::warn!(count, "precompile guard: interrupted tasks are deferred until first use");
                    }
                    Some(state)
                }
                Err(error) => {
                    tracing::warn!(%error, "precompile guard: could not acquire or read the scoped journal");
                    None
                }
            }
        })
        .as_ref()
}

fn scoped_directory(root: &Path, identity: WindowsIdentity) -> PathBuf {
    let adapter: String = identity.adapter.iter().map(|byte| format!("{byte:02x}")).collect();
    root.join(format!("{PREFIX}{adapter}-{:016x}-{}", identity.driver, u8::from(identity.pix)))
}

fn is_key(value: &str) -> bool {
    value.len() == 32 && value.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "0123456789abcdef0123456789abcdef";
    const B: &str = "abcdef0123456789abcdef0123456789";

    #[test]
    fn journal_identity_includes_all_native_fields() {
        let root = Path::new("cache");
        let identity = WindowsIdentity { adapter: [1; 32], driver: 2, pix: false };
        let base = scoped_directory(root, identity);
        assert_ne!(base, scoped_directory(root, WindowsIdentity { adapter: [2; 32], ..identity }));
        assert_ne!(base, scoped_directory(root, WindowsIdentity { driver: 3, ..identity }));
        assert_ne!(base, scoped_directory(root, WindowsIdentity { pix: true, ..identity }));
        assert!(is_key(A));
        assert!(!is_key("../not-a-key"));
        assert!(!is_key(&A.to_uppercase()));
    }

    #[test]
    fn journal_keeps_live_keys_and_excludes_another_owner() {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let directory = std::env::temp_dir().join(format!("cinder-precompile-test-{}-{stamp}", std::process::id()));
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                for key in [A, B] {
                    let _ = fs::remove_file(self.0.join(format!("{MARKER}{key}")));
                }
                let _ = fs::remove_file(self.0.join("owner.lock"));
                let _ = fs::remove_dir(&self.0);
            }
        }
        let _scratch = Scratch(directory.clone());
        let state = State::open(directory.clone()).unwrap();
        assert!(State::open(directory.clone()).is_err());
        let first = state.begin(A).unwrap().unwrap();
        let second = state.begin(A).unwrap().unwrap();
        let interrupted = state.begin(B).unwrap().unwrap();
        drop(first);
        assert!(state.marker(A).is_file());
        drop(second);
        assert!(!state.marker(A).exists());
        std::mem::forget(interrupted);
        drop(state);
        let next = State::open(directory).unwrap();
        assert_eq!(*next.suspicious.lock().unwrap(), HashSet::from([B.to_owned()]));
        assert!(next.begin(B).unwrap().is_none());
        next.remove_marker(B);
        assert!(!next.marker(B).exists());
    }
}

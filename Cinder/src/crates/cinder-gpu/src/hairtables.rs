//! Snapshot hair colour uploads when recording the copy (VODKA #4932,
//! larpcity/larp#3450, GPL-3.0-or-later).
//!
//! At 30 fps the title can reuse its row source buffer before submission,
//! pairing this frame's row indices with next frame's colours (grey flashes).
//! The hair resolve's descriptor table identifies the two LUT textures;
//! subsequent uploads to either texture are read at recording in `crate::list`.

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use crate::descriptor::View;

/// The hair resolve's programs (`CS_ResolveToGBufferTiled_0` to `_7`).
const RESOLVE: [&str; 8] = [
    "1c8165626a581de4",
    "0ccc14877cbec21e",
    "a83a0864ccef9b67",
    "738350c1a01b713a",
    "d240837d597ce9d1",
    "f7fecc64e2b98ed5",
    "0c0380d9ec648626",
    "54bcc8478432ba15",
];

/// Where the resolve's first table (root slot 0) holds their views, in bytes.
pub(crate) const VIEWS_AT: [u64; 2] = [31 * 32, 32 * 32];

struct Tables([AtomicUsize; 2]);

static TABLES: Tables = Tables::new();

impl Tables {
    const fn new() -> Tables {
        Tables([const { AtomicUsize::new(0) }; 2])
    }

    fn note(&self, views: [Option<View>; 2]) {
        for (table, view) in self.0.iter().zip(views) {
            if let Some(View::Shader(resource, _)) = view {
                table.store(resource, Relaxed);
            }
        }
    }

    fn holds(&self, resource: usize) -> bool {
        resource != 0 && self.0.iter().any(|t| t.load(Relaxed) == resource)
    }

    fn forget(&self, resource: usize) {
        for table in &self.0 {
            if table.load(Relaxed) == resource {
                let _ = table.compare_exchange(resource, 0, Relaxed, Relaxed);
            }
        }
    }
}

pub(crate) fn resolves(hash: &str) -> bool {
    RESOLVE.contains(&hash)
}

pub(crate) fn note(views: [Option<View>; 2]) {
    TABLES.note(views);
}

pub(crate) fn forget(resource: usize) {
    if resource != 0 {
        TABLES.forget(resource);
    }
}

pub(crate) fn read_at_recording(footprint: bool, resource: usize) -> bool {
    let read = !footprint && TABLES.holds(resource);
    if read {
        static LOGGED: std::sync::Once = std::sync::Once::new();
        LOGGED.call_once(|| {
            tracing::info!("hair tables: snapshotting colour uploads at recording (#4932)");
        });
    }
    read
}

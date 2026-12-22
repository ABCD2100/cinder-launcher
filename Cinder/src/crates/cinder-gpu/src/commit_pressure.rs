//! System commit-pressure level for throttling speculative background pipeline
//! compilation under Windows memory pressure.
//!
//! Adapted from LarpCity `fe2c716a` (#123), `4807657b` (#347), and `e39f04eb`
//! (#710), GPL-3.0-or-later. Controlled by `CINDER_COMMIT_PRESSURE` (compat
//! `LARP_COMMIT_PRESSURE`): enabled by default on native Windows, disabled by
//! default under Wine/Proton.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

const GIB: u64 = 1 << 30;
pub(crate) const TIGHT_BELOW: u64 = 3 << 30;
pub(crate) const NORMAL_FROM: u64 = 5 << 30;
const LIVE_TIGHT_GROWABLE_BELOW: u64 = 8 * GIB;
const LIVE_TIGHT_GROWABLE_FROM: u64 = 10 * GIB;
pub(crate) const CRITICAL_BELOW: u64 = 3 << 29;
pub(crate) const TIGHT_FROM: u64 = 5 << 29;

pub(crate) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        let asked = cinder_core::switch::asked("CINDER_COMMIT_PRESSURE")
            .or_else(|| cinder_core::switch::asked("LARP_COMMIT_PRESSURE"));
        let wine = crate::host::on_wine();
        let on = enabled_for(asked, wine);
        if asked.is_some() || wine {
            let why = if asked.is_some() {
                "set by CINDER_COMMIT_PRESSURE"
            } else {
                "off by default under Wine"
            };
            tracing::info!(enabled = on, wine, "commit pressure: {why}");
        }
        on
    })
}

fn enabled_for(asked: Option<bool>, on_wine: bool) -> bool {
    asked.unwrap_or(!on_wine)
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum CommitPressure {
    Normal = 0,
    Tight = 1,
    Critical = 2,
}

impl CommitPressure {
    fn from_stored(value: u8) -> Self {
        match value {
            1 => Self::Tight,
            2 => Self::Critical,
            _ => Self::Normal,
        }
    }

    pub(crate) fn after(was: Self, headroom: u64) -> Self {
        if headroom >= NORMAL_FROM {
            return Self::Normal;
        }
        if headroom < CRITICAL_BELOW {
            return Self::Critical;
        }
        match was {
            Self::Normal if headroom < TIGHT_BELOW => Self::Tight,
            Self::Normal => Self::Normal,
            Self::Tight => Self::Tight,
            Self::Critical if headroom >= TIGHT_FROM => Self::Tight,
            Self::Critical => Self::Critical,
        }
    }

    pub(crate) fn scale_background(self, base: usize) -> usize {
        match self {
            Self::Normal => base,
            Self::Tight => base.div_ceil(2),
            Self::Critical => base.min(1),
        }
    }
}

static LEVEL: AtomicU8 = AtomicU8::new(CommitPressure::Normal as u8);
static WARNED: AtomicU8 = AtomicU8::new(0);

pub(crate) fn current() -> CommitPressure {
    if !enabled() {
        return CommitPressure::Normal;
    }
    CommitPressure::from_stored(LEVEL.load(Ordering::Relaxed))
}

/// Scales a background pipeline worker cap according to current commit pressure.
pub(crate) fn background_cap(base: usize) -> usize {
    current().scale_background(base)
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Reading {
    pub(crate) used: u64,
    pub(crate) limit: u64,
    pub(crate) ceiling: u64,
}

impl Reading {
    pub(crate) fn live_headroom(self) -> u64 {
        self.limit.saturating_sub(self.used)
    }

    pub(crate) fn growable_headroom(self) -> u64 {
        self.ceiling.max(self.limit).saturating_sub(self.used)
    }

    pub(crate) fn level_after(self, was: CommitPressure) -> CommitPressure {
        use CommitPressure::{Critical, Normal, Tight};
        let room = self.growable_headroom();
        let baseline = CommitPressure::after(was, room);
        let (live_limit, room_limit) = match was {
            Normal => (TIGHT_BELOW, LIVE_TIGHT_GROWABLE_BELOW),
            Tight | Critical => (NORMAL_FROM, LIVE_TIGHT_GROWABLE_FROM),
        };
        if baseline == Normal && room < room_limit && self.live_headroom() < live_limit {
            Tight
        } else {
            baseline
        }
    }
}

pub(crate) fn note(reading: Reading) -> bool {
    if !enabled() {
        return false;
    }
    let was = CommitPressure::from_stored(LEVEL.load(Ordering::Relaxed));
    let now = reading.level_after(was);
    if now == was {
        return false;
    }
    LEVEL.store(now as u8, Ordering::Relaxed);
    let bit = 1u8 << (now as u8);
    let first_warn = now != CommitPressure::Normal && WARNED.fetch_or(bit, Ordering::Relaxed) & bit == 0;
    if first_warn {
        tracing::warn!(
            level = ?now,
            used_mb = reading.used >> 20,
            limit_mb = reading.limit >> 20,
            ceiling_mb = reading.ceiling >> 20,
            "commit pressure: throttling speculative background pipeline compiles"
        );
    } else {
        tracing::info!(
            level = ?now,
            used_mb = reading.used >> 20,
            limit_mb = reading.limit >> 20,
            ceiling_mb = reading.ceiling >> 20,
            "commit pressure: level changed"
        );
    }
    now < was
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commit_pressure_hysteresis_and_background_scaling() {
        let mut level = CommitPressure::Normal;
        level = Reading { used: 18 * GIB, limit: 20 * GIB, ceiling: 20 * GIB }.level_after(level);
        assert_eq!(level, CommitPressure::Tight);
        assert_eq!(level.scale_background(8), 4);
        assert_eq!(level.scale_background(3), 2);
        assert_eq!(level.scale_background(1), 1);

        level = Reading { used: 19 * GIB, limit: 20 * GIB, ceiling: 20 * GIB }.level_after(level);
        assert_eq!(level, CommitPressure::Critical);
        assert_eq!(level.scale_background(8), 1);

        // Ample pagefile growth avoids Critical even when live limit is close.
        let grown = Reading { used: 19 * GIB, limit: 20 * GIB, ceiling: 32 * GIB }.level_after(CommitPressure::Normal);
        assert_eq!(grown, CommitPressure::Normal);

        // Recovery requires crossing the wider hysteresis band.
        level = Reading { used: 18 * GIB, limit: 20 * GIB, ceiling: 22 * GIB }.level_after(level);
        assert_eq!(level, CommitPressure::Tight);
        level = Reading { used: 14 * GIB, limit: 20 * GIB, ceiling: 20 * GIB }.level_after(level);
        assert_eq!(level, CommitPressure::Normal);
        assert_eq!(level.scale_background(8), 8);
    }
}

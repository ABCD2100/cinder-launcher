//! The application owns the native hooks. Register each setter only after
//! installation succeeds, replaying settings loaded before the image was mapped.

use std::sync::OnceLock;

use cinder_game::settings::{Density, Target};

static POPULATION: OnceLock<fn(Density, Option<f32>)> = OnceLock::new();
static HEAT_HAZE: OnceLock<fn(bool)> = OnceLock::new();

pub fn on_population(set: fn(Density, Option<f32>)) {
    if POPULATION.set(set).is_ok() {
        replay(|target| matches!(target, Target::Density(_)));
    }
}

pub fn on_heat_haze(set: fn(bool)) {
    if HEAT_HAZE.set(set).is_ok() {
        replay(|target| target == Target::HeatHaze);
    }
}

fn replay(matches: impl Fn(Target) -> bool) {
    if let Some(s) = super::state().as_ref() {
        for opt in &s.opts {
            if matches(opt.def.target) {
                apply(opt.def.target, opt.written());
            }
        }
    }
}

pub(super) fn unavailable(target: Target) -> bool {
    match target {
        Target::Density(_) => POPULATION.get().is_none(),
        Target::HeatHaze => HEAT_HAZE.get().is_none(),
        _ => false,
    }
}

pub(super) fn apply(target: Target, value: Option<f64>) {
    match target {
        Target::Density(kind) => {
            if let Some(set) = POPULATION.get() {
                set(kind, value.map(|v| v as f32));
            }
        }
        Target::HeatHaze => {
            if let Some(set) = HEAT_HAZE.get() {
                set(value != Some(0.0));
            }
        }
        _ => {}
    }
}

// Environment multipliers retain full f32 precision, independent of F10 steps.
// An explicit 1 still fixes the row, even though no native is called.
pub(super) fn density(text: &str) -> Option<f32> {
    text.trim()
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(0.0, 1.0))
}

//! Cinder's full-screen settings menu with a dark translucent background,
//! the tabs along the top, the rows of the tab
//! on the left and what the row picked does on the right. The rows, their
//! values and what changing them does are the menu's (`super::menu`); this
//! file says which tab and section a row is in and how it all looks.
//!
//! Painted on the processor with GDI (Bahnschrift and Verdana) into a
//! picture the size of the output only when something changes, and blended
//! over the game by each pixel's alpha (`cinder_gpu::overlay`): the
//! background 20% see-through, the text and the controls solid. The layout
//! is that of a 1920 x 1080 reference, scaled and kept in a 16:9 area in
//! the middle. M switches to the classic panel; if the picture cannot be
//! painted the classic panel is shown instead.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Arc;

use cinder_game::settings::{Page, Target, When};

use crate::modules::gameinput::mouse;

use super::State;
use super::menu::{self, BACK, CONFIRM, DOWN, LEFT, NEXT_PAGE, PREV_PAGE, RESET, RESET_ALL, RIGHT, UP};

/// Where the cursor is in the new look.
#[derive(Default)]
pub(super) struct Place {
    tab: usize,
    /// Per tab: the row picked (an index into the tab's rows).
    row: Vec<usize>,
    /// Per tab, the list's vertical offset in the 1920 × 1080 reference layout.
    scroll: Vec<f32>,
    /// Asking whether to reset the tab's options to their defaults.
    ask_reset: bool,
    /// Choosing a value of the row from its list (Enter opened it): the
    /// value the cursor is on.
    pub(super) choosing: Option<usize>,
    /// The last input came from a pad: its buttons are shown at the foot.
    pub(super) pad: bool,
}

/// A row of a tab: an option (an index into the state's) or the menu's style.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Item {
    Opt(usize),
    Style,
    Console,
    See,
    /// The size of the new look's text.
    Text,
    /// NVIDIA's shader heap.
    Heap,
    Resident,
    /// One of `super::extra::STARTS`.
    Start(usize),
    /// Writes every F10 setting to a shareable `.ini` (`super::share`).
    Export,
    /// Reads such a file, chosen in a dialog, and applies it.
    Import,
    /// The recommended settings for this PC, reviewed before anything changes
    /// (`super::recommend`).
    Recommend,
    /// Starts the game again (two presses).
    Restart,
    /// Keyboard driving.
    KeyboardDriving,
    Nitro,
}

struct Section {
    title: &'static str,
    items: Vec<Item>,
}

struct Tab {
    name: &'static str,
    sections: Vec<Section>,
}

/// The tested options' places: tab, then its sections and their keys. A
/// key that is not an option is passed over; `*style` is the menu's style.
const LAYOUT: &[(&str, &[(&str, &[&str])])] = &[
    (
        "look.tab.display",
        &[
            ("look.section.output", &["*console", "+display_mode", "frame_rate", "language", "resolution", "sync_interval",
                "hud_placement", "hud_scale", "+stretch"]),
            ("look.section.hdr", &["hdr", "hdr_paper_white", "hdr_peak_nits"]),
            ("look.section.menu", &["*style", "*see", "*text", "*export", "*import", "*recommend", "*restart"]),
        ],
    ),
    (
        "look.tab.upscaling",
        &[
            ("look.section.upscaler", &["upscaler", "upscaler_mode", "upscaler_sharpening"]),
            ("look.section.generation", &["frame_generation", "frame_generator", "+fg_backend"]),
            ("look.section.latency", &["antilag2", "reflex"]),
            ("look.section.compat", &["+mfg_unlocker"]),
        ],
    ),
    (
        "look.section.image",
        &[
            ("look.section.detail", &["texture_detail", "+aniso", "+graphics_preset", "exposure", "gamma", "first_person"]),
            ("look.section.fov", &["fov_third_on_foot", "fov_third_vehicle", "fov_first_on_foot", "fov_first_vehicle"]),
            ("look.section.effects", &["vignette", "film_grain", "lens_flares", "heat_haze"]),
            ("look.section.population", &["ped_density", "traffic_density", "parked_density"]),
            ("look.section.image", &["scaling_mode", "taa"]),
            ("look.section.blur", &["motion_blur", "motion_blur_limit", "motion_blur_scale"]),
        ],
    ),
    (
        "look.tab.memory",
        &[
            ("look.section.weather", &["weather_fix"]),
            ("look.section.memory", &["nvapi_cvv", "*resident", "+stream_budget", "+card_budget", "*heap"]),
        ],
    ),
    (
        "look.tab.controls",
        &[
            ("look.section.mouse", &["+sensitivity", "+invert_y", "+wheel_invert"]),
            ("look.section.camera", &["+vehicle_auto_center"]),
            ("look.section.vehicle", &["*keyboard_driving", "*nitro"]),
            (
                "look.section.pad",
                &[
                    "+controls",
                    "+prompts",
                    "+ds_triggers",
                    "+ds_trigger_strength",
                    "+ds_trigger_strength_left",
                    "+ds_trigger_strength_right",
                    "+ds_lightbar",
                    "+ds_haptics",
                    "+haptics_gain",
                    "+ds_speaker",
                    "+ds_speaker_gain",
                    "+ds_police_radio",
                    "+ds_speed_limiter",
                    "+ds_haptics_lowpass",
                ],
            ),
            (
                "look.section.triggers",
                &[
                    "trigger_style",
                    "trigger_weapons",
                    "trigger_bursts",
                    "trigger_aim",
                    "trigger_brake",
                    "trigger_throttle",
                    "trigger_brake_buzz",
                    "trigger_reverse",
                    "trigger_throw_click",
                    "trigger_wheel_free",
                ],
            ),
        ],
    ),
    (
        "look.tab.hud",
        &[
            ("look.section.indicators", &["+advisor"]),
            (
                "look.section.panels",
                &["+panel_shown", "+perf_overlay", "+panel_corner", "+panel_scale", "+panel_opacity", "+panel_color"],
            ),
            ("look.section.panel_small", &["+panel_small_detail"]),
        ],
    ),
];

/// Shared ordering with F10SettingsCatalog. Prefix matching misclassified RT, LOD and vehicle rows.
const UNTESTED_TABS: &[(&str, &[&str])] = &[
    ("look.tab.quality", &[
        "global_illumination_quality",
        "ambient_lighting_quality",
        "lighting_quality",
        "reflection_quality",
        "mirror_quality",
        "subsurface_scatter_quality",
        "alpha_transmission",
        "bvh_quality",
        "rt_directional_shadows",
        "rt_local_shadows",
        "rt_lod_light_shadows",
        "rt_dynamic_shadows",
        "ssro_sample_count",
        "timecycle_quality",
        "lens_flares_screen_res_div_exponent",
    ]),
    ("look.tab.shadows", &[
        "directional_shadow_quality",
        "terrain_shadow_quality",
        "local_shadow_quality",
        "directional_screen_space_shadow_quality",
        "shadow_alpha_shadow_quality",
        "shadow_alpha_tinted_shadows",
        "shadow_grass_shadows",
        "shadow_long_shadows",
        "shadow_particle_shadows",
        "shadow_soft_shadows",
        "world_height_shadow_quality",
    ]),
    ("look.tab.textures", &[
        "texture_quality",
        "texture_streaming_quality",
        "texture_upgrades_a_frame",
        "texture_level_bias",
        "decoration_texture_shift",
        "terrain_quality",
        "pom_quality",
        "object_detail_distance",
        "grass_lod",
        "small_cull_threshold",
        "imposter_quality",
        "texture_distance_all",
        "texture_distance_high_mat",
        "texture_distance_medium_mat",
        "texture_distance_low_mat",
        "texture_distance_buildings",
        "texture_distance_objects",
        "texture_distance_hd_models",
        "texture_distance_lone_hd",
        "texture_distance_distant",
        "texture_distance_far_1",
        "texture_distance_far_2",
        "texture_distance_far_3",
        "texture_distance_far_4",
    ]),
    ("look.tab.water", &[
        "volumetrics_quality",
        "scattering_volume_quality",
        "volumetrics_lighting_quality",
        "volumetrics_raymarch_quality",
        "volumetrics_raymarch_resolution_unclamped",
        "water_quality",
        "water_lighting_quality",
        "water_reflection_res_x",
        "water_reflection_res_y",
        "water_reflection_ssr",
        "water_simulation_quality",
        "water_surface_wave_sim_quality",
        "water_tessellation_quality",
        "deepsurface_quality",
        "particle_lighting_quality",
        "particle_quality",
    ]),
    ("look.tab.models", &[
        "damage_models_enabled",
        "decal_quality",
        "fur_display_quality",
        "hair_gpu_memory_budget",
        "hair_quality",
        "hair_simulation_quality",
        "people_texture_limit",
        "people_props_texture_limit",
        "vehicle_lod_bias",
        "vehicle_texture_limit",
        "vehicle_hd_count",
        "weapon_texture_limit",
        "tree_quality",
        "tree_tessellation_enabled",
        "tessellation",
    ]),
    ("look.tab.pipeline", &[
        "desired_fps",
        "graphics_quality_preset",
        "async_compute_enabled",
        "transfer_queues_enabled",
        "sharpen_enabled",
        "sharpen_intensity",
        "map_msaa",
        "vrs_enabled",
    ]),
];

pub(super) fn catalog_order(key: &str) -> usize {
    LAYOUT.iter().flat_map(|(_, sections)| sections.iter().flat_map(|(_, keys)| keys.iter()))
        .chain(UNTESTED_TABS.iter().flat_map(|(_, keys)| keys.iter()))
        .position(|&k| k == key).unwrap_or(usize::MAX)
}

/// The tabs with the options there are, every option in one of them.
fn tabs(s: &State) -> Vec<Tab> {
    let find = |key: &str| s.opts.iter().position(|o| o.def.key == key);
    let amd = cinder_gpu::dlss::defer_upscaler_changes();
    let mut placed = vec![false; s.opts.len()];
    let mut tabs: Vec<Tab> = LAYOUT
        .iter()
        .map(|(name, sections)| Tab {
            name,
            sections: sections
                .iter()
                .map(|(title, keys)| Section {
                    title,
                    items: keys
                        .iter()
                        .filter_map(|&k| {
                            if k == "*style" {
                                return Some(Item::Style);
                            }
                            if k == "*see" {
                                return Some(Item::See);
                            }
                            if k == "*text" {
                                return Some(Item::Text);
                            }
                            if k == "*resident" {
                                return Some(Item::Resident);
                            }
                            if k == "*heap" {
                                return Some(Item::Heap);
                            }
                            if k == "*recommend" {
                                return Some(Item::Recommend);
                            }
                            if k == "*restart" {
                                return Some(Item::Restart);
                            }
                            if k == "*export" {
                                return Some(Item::Export);
                            }
                            if k == "*import" {
                                return Some(Item::Import);
                            }
                            if k == "*nitro" {
                                return Some(Item::Nitro);
                            }
                            if k == "*keyboard_driving" {
                                return Some(Item::KeyboardDriving);
                            }
                            if let Some(key) = k.strip_prefix('+') {
                                return super::extra::start(key).map(Item::Start);
                            }
                            if k == "*console" {
                                return Some(Item::Console);
                            }
                            let o = find(k).filter(|&o| matches!(s.opts[o].def.page, Page::Picture | Page::Triggers))?;
                            placed[o] = true;
                            s.opts[o].visible_for(amd).then_some(Item::Opt(o))
                        })
                        .collect(),
                })
                .collect(),
        })
        .collect();
    // Tested options this layout does not name: under "Other" in the first tab.
    let other: Vec<Item> = (0..s.opts.len())
        .filter(|&o| !placed[o] && s.opts[o].def.page == Page::Picture)
        .map(Item::Opt)
        .collect();
    tabs[0].sections.push(Section { title: "look.section.other", items: other });
    for &(name, keys) in UNTESTED_TABS {
        let items = keys.iter().filter_map(|k| {
            let o = find(k).filter(|&o| s.opts[o].def.page == Page::Untested)?;
            placed[o] = true;
            Some(Item::Opt(o))
        }).collect();
        tabs.push(Tab { name, sections: vec![Section { title: "look.section.untested", items }] });
    }
    // Never hide a future experimental key if it arrives before a catalog update.
    let more = s.opts.iter().enumerate().filter(|(i, opt)| !placed[*i] && opt.def.page == Page::Untested)
        .map(|(i, _)| Item::Opt(i));
    tabs.last_mut().unwrap().sections[0].items.extend(more);
    for t in &mut tabs {
        t.sections.retain(|s| !s.items.is_empty());
    }
    tabs.retain(|t| !t.sections.is_empty());
    tabs.push(Tab{name:"menu.page.saves",sections:Vec::new()});
    tabs
}

fn rows(tab: &Tab) -> Vec<Item> {
    tab.sections.iter().flat_map(|s| s.items.iter().copied()).collect()
}

fn t(key: &str) -> &str {
    cinder_core::i18n::text(key)
}

const RESIDENT: &str = "keep_graphics_pipelines";
const RESIDENT_ENV: &str = "CINDER_KEEP_GRAPHICS_PIPELINES";
const RESIDENT_VALUES: [&str; 3] = ["default", "off", "on"];

fn residency(s: &State) -> usize {
    let saved = s.file.entries().filter(|e| e.key == RESIDENT).last().map(|e| e.value);
    RESIDENT_VALUES.iter().position(|&value| Some(value) == saved).unwrap_or(0)
}

fn resident_words() -> Vec<String> {
    ["menu.value.default", "menu.choice.off", "menu.choice.on"].map(|key| t(key).to_owned()).into()
}

// This is a startup-only layer setting, never a live game option.
fn set_residency(s: &mut State, to: usize) {
    if std::env::var_os(RESIDENT_ENV).is_some() {
        s.menu.note = Some(cinder_core::i18n::format("menu.note.fixed_by_env", &[&RESIDENT_ENV]));
        return;
    }
    let Some(value) = RESIDENT_VALUES.get(to) else { return };
    if to == residency(s) { return; }
    let mut file = s.file.clone();
    file.set_in(RESIDENT, value, "layer");
    match super::save(&s.path, &file.text()) {
        Ok(()) => {
            s.file = file;
            s.menu.note = Some(t("look.console.next").to_owned());
        }
        Err(_) => s.menu.note = Some(cinder_core::i18n::format("menu.note.sync_failed", &[&"settings.ini"])),
    }
}

/// How many values a row has and the index of the one it has, in the order
/// the help lists them; none for a row whose value is not chosen here.
fn values_of(s: &State, item: &Item) -> Option<(usize, usize)> {
    match *item {
        Item::Opt(o) if s.opts[o].env.is_none() && !s.opts[o].unavailable() => Some(s.opts[o].menu_position()),
        Item::Resident if std::env::var_os(RESIDENT_ENV).is_none() => Some((3, residency(s))),
        Item::Style => Some((2, usize::from(menu::classic(s)))),
        Item::Text => Some((TEXTS.len(), TEXTS.iter().position(|t| t.0 == text_size(s).0).unwrap_or(0))),
        Item::Heap => {
            let now = super::extra::asked().or(super::extra::heap().flatten());
            Some((super::extra::HEAPS.len(), super::extra::HEAPS.iter().position(|&mb| Some(mb) == now).unwrap_or(0)))
        }
        Item::Start(i) if !super::extra::fixed(i) => Some((super::extra::STARTS[i].values.len(), super::extra::current(s, i))),
        Item::See => Some((menu::SEES.len(), menu::SEES.iter().position(|&v| v == menu::see(s)).unwrap_or(0))),
        Item::Console if !menu::console_fixed() => Some((2, usize::from(menu::series_s(s)))),
        Item::KeyboardDriving => Some((2, usize::from(mouse::keyboard_driving_wanted()))),
        _ => None,
    }
}

/// The row given its value `to`, an index as [`values_of`] counts.
fn set_to(s: &mut State, item: Item, to: usize) {
    match item {
        Item::Opt(o) => {
            let pick = s.opts[o].menu_picks().nth(to);
            if let Some(pick) = pick {
                menu::interactive_change(s, o, pick);
            }
        }
        Item::Resident => set_residency(s, to),
        Item::Style => {
            if (to == 1) != menu::classic(s) {
                menu::switch_style(s);
            }
        }
        Item::Text => menu::set_value(s, "text", (to != 0).then_some(TEXTS[to].0)),
        Item::Heap => {
            let mb = super::extra::HEAPS[to];
            let now = super::extra::asked().or(super::extra::heap().flatten());
            if Some(mb) != now && !super::extra::set_heap(mb) {
                s.menu.note = Some(t("look.heap.refused").to_owned());
            }
        }
        Item::Start(i) => {
            if super::extra::current(s, i) != to {
                super::extra::set(s, i, to);
            }
        }
        Item::See => menu::set_see(s, menu::SEES[to]),
        Item::Console => {
            if (to == 1) != menu::series_s(s) {
                menu::switch_console(s);
            }
        }
        Item::KeyboardDriving => menu::set_keyboard_driving(s, to != 0),
        Item::Nitro | Item::Restart | Item::Export | Item::Import | Item::Recommend => {}
    }
}

/// The new look's share of a press: `act`, the actions pressed or repeating.
pub(super) fn on_saves(s:&State)->bool {
    tabs(s).get(s.menu.look.tab).is_some_and(|t|t.name=="menu.page.saves")
}

pub(super) fn act_on(s: &mut State, act: u32) {
    let tabs = tabs(s);
    let n = tabs.len();
    s.menu.look.row.resize(n, 0);
    s.menu.look.tab = s.menu.look.tab.min(n - 1);
    let tab = s.menu.look.tab;
    if tabs[tab].name=="menu.page.saves" {
        if act & (PREV_PAGE|LEFT)!=0 {s.menu.look.tab=tab.saturating_sub(1);}
        else if act & (NEXT_PAGE|RIGHT)!=0 {s.menu.look.tab=0;}
        else {menu::save_action(s,act);}
        return;
    }
    let list = rows(&tabs[tab]);
    let at = s.menu.look.row[tab].min(list.len().saturating_sub(1));
    let armed = s.menu.note.as_deref() == Some(t("look.restart.again"));
    s.menu.note = None;
    // Reset the tab? Yes or no, nothing else.
    if s.menu.look.ask_reset {
        if act & CONFIRM != 0 {
            let mut batch = menu::Batch::default();
            for item in &list {
                if let Item::Opt(o) = *item
                    && s.opts[o].env.is_none()
                    && !s.opts[o].unavailable()
                {
                    menu::change_in(s, o, None, &mut batch);
                }
            }
            s.menu.look.ask_reset = false;
        } else if act & BACK != 0 {
            s.menu.look.ask_reset = false;
        }
        return;
    }
    // Choosing from the row's list: up and down move, Enter takes, back leaves.
    if let Some(k) = s.menu.look.choosing {
        let Some((n, _)) = list.get(at).and_then(|i| values_of(s, i)) else {
            s.menu.look.choosing = None;
            return;
        };
        if act & UP != 0 {
            s.menu.look.choosing = Some((k + n - 1) % n);
        } else if act & DOWN != 0 {
            s.menu.look.choosing = Some((k + 1) % n);
        } else if act & CONFIRM != 0 {
            s.menu.look.choosing = None;
            set_to(s, list[at], k);
        } else if act & BACK != 0 {
            s.menu.look.choosing = None;
        }
        return;
    }
    if act & UP != 0 {
        s.menu.look.row[tab] = (at + list.len() - 1) % list.len();
    } else if act & DOWN != 0 {
        s.menu.look.row[tab] = (at + 1) % list.len();
    } else if act & PREV_PAGE != 0 {
        s.menu.look.tab = (tab + n - 1) % n;
    } else if act & NEXT_PAGE != 0 {
        s.menu.look.tab = (tab + 1) % n;
    } else if act & RESET_ALL != 0 {
        s.menu.look.ask_reset = true;
    } else if act & CONFIRM != 0
        && let Some((n, now)) = list.get(at).and_then(|i| values_of(s, i))
        && n > 2
    {
        s.menu.look.choosing = Some(now);
    } else if act & (LEFT | RIGHT | CONFIRM | RESET) != 0 {
        let back = act & LEFT != 0;
        match list.get(at) {
            Some(Item::Export) => {
                if act & CONFIRM != 0 {
                    s.menu.note = Some(super::share::export(s));
                }
            }
            Some(Item::Import) => {
                if act & CONFIRM != 0 {
                    s.menu.note = Some(super::share::start_import(s));
                }
            }
            Some(Item::Recommend) => {
                if act & CONFIRM != 0 {
                    super::recommend::open(s, false);
                }
            }
            Some(Item::Restart) => {
                if act & CONFIRM != 0 {
                    if !armed {
                        s.menu.note = Some(t("look.restart.again").to_owned());
                    } else if !super::extra::restart() {
                        s.menu.note = Some(t("look.restart.failed").to_owned());
                    }
                }
            }
            Some(Item::Resident) => {
                let to = if act & RESET != 0 { 0 } else { (residency(s) + if back { 2 } else { 1 }) % 3 };
                set_residency(s, to);
            }
            Some(Item::Style) => {
                if act & RESET == 0 || menu::classic(s) {
                    menu::switch_style(s);
                }
            }
            Some(Item::Text) => {
                let now = TEXTS.iter().position(|t| t.0 == text_size(s).0).unwrap_or(0);
                let n = TEXTS.len();
                let to = if act & RESET != 0 { 0 } else if back { (now + n - 1) % n } else { (now + 1) % n };
                menu::set_value(s, "text", (to != 0).then_some(TEXTS[to].0));
            }
            Some(Item::Heap) => {
                if act & RESET == 0 {
                    let now = super::extra::asked().or(super::extra::heap().flatten());
                    let to = match now {
                        Some(1024) if !back => 2048,
                        Some(2048) if back => 1024,
                        Some(mb @ (1024 | 2048)) => mb,
                        _ => if back { 2048 } else { 1024 },
                    };
                    if Some(to) != now && !super::extra::set_heap(to) {
                        s.menu.note = Some(t("look.heap.refused").to_owned());
                    }
                }
            }
            Some(&Item::Start(i)) if super::extra::STARTS[i].key == "graphics_preset" => {
                if act & CONFIRM != 0 {
                    super::extra::toggle_performance_preset(s);
                } else if act & RIGHT != 0 {
                    super::extra::apply_performance_preset(s);
                } else if act & (RESET | LEFT) != 0 {
                    super::extra::restore_performance_preset(s);
                }
            }
            Some(&Item::Start(i)) if super::extra::fixed(i) => {
                s.menu.note = Some(t("look.start.fixed").to_owned());
            }
            Some(&Item::Start(i)) => {
                let n = super::extra::STARTS[i].values.len();
                let now = super::extra::current(s, i);
                let to = if act & RESET != 0 { 0 } else if back { (now + n - 1) % n } else { (now + 1) % n };
                super::extra::set(s, i, to);
            }
            Some(Item::See) => {
                let now = menu::SEES.iter().position(|&v| v == menu::see(s)).unwrap_or(2);
                let count = menu::SEES.len();
                let to = if act & RESET != 0 {
                    menu::SEE_DEFAULT
                } else {
                    menu::SEES[if back { (now + count - 1) % count } else { (now + 1) % count }]
                };
                menu::set_see(s, to);
            }
            Some(Item::Console) if menu::console_fixed() => {
                s.menu.note = Some(t("look.console.cli").to_owned());
            }
            Some(Item::Console) => {
                if act & RESET == 0 || menu::series_s(s) {
                    menu::switch_console(s);
                }
            }
            Some(Item::Nitro) => {
                if act & CONFIRM != 0
                    && let Some(idx) = mouse::CONTROLS.iter().position(|m| m.key == "nitro")
                {
                    menu::start_rebind(s, idx);
                }
            }
            Some(Item::KeyboardDriving) => {
                let now = usize::from(mouse::keyboard_driving_wanted());
                let to = if act & RESET != 0 { 0 } else { 1 - now };
                if to != now {
                    menu::set_keyboard_driving(s, to != 0);
                }
            }
            Some(&Item::Opt(o)) if s.opts[o].unavailable() => {
                s.menu.note = Some(t("menu.status.no_hooks").to_owned());
            }
            Some(&Item::Opt(o)) => match s.opts[o].def.env.filter(|_| s.opts[o].env.is_some()) {
                Some(var) => s.menu.note = Some(cinder_core::i18n::format("menu.note.fixed_by_env", &[&var])),
                None if act & RESET != 0 => {
                    menu::interactive_change(s, o, None);
                }
                None => {
                    let (count, now) = s.opts[o].menu_position();
                    let next = if back { (now + count - 1) % count } else { (now + 1) % count };
                    set_to(s, Item::Opt(o), next);
                }
            },
            None => {}
        }
    } else if act & BACK != 0 {
        menu::close(s);
    }
}

/// A row's control at the right of the list.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Control {
    /// Off or on, as a switch.
    Switch(bool),
    /// One of a list: the value, its place ("2 / 5") and both arrows.
    Choice,
}

/// A line of the list as it is laid out.
#[derive(Clone)]
enum Line {
    Heading(String),
    Row { label: String, value: String, values: Vec<String>, control: Control, dim: bool, pending: bool },
}

const LIST_TOP: f32 = 171.0;
const LIST_BOTTOM: f32 = 850.0;

#[derive(Clone)]
struct ListLayout {
    bounds: Vec<(f32, f32)>,
    scroll: f32,
}

impl ListLayout {
    fn new(lines: &[Line], picked: usize, previous: f32) -> Self {
        let mut y = LIST_TOP;
        let mut bounds = Vec::with_capacity(lines.len());
        for (i, line) in lines.iter().enumerate() {
            if i > 0 && matches!(line, Line::Heading(_)) {
                y += 30.0;
            }
            bounds.push((y, y + 68.0));
            y += 68.0;
        }
        let mut scroll = previous.clamp(0.0, (y - LIST_BOTTOM).max(0.0));
        if let Some(&(start, end)) = bounds.get(picked) {
            // Keep a section heading with its first row when scrolling back up.
            let start = if picked > 0 && matches!(lines[picked - 1], Line::Heading(_)) {
                bounds[picked - 1].0
            } else {
                start
            };
            scroll = scroll.clamp(end - LIST_BOTTOM, start - LIST_TOP);
        }
        Self { bounds, scroll }
    }
}

/// What the picture shows, read from the state under its lock, so that the
/// painting (at the present) needs nothing of it.
#[derive(Clone)]
struct View {
    chinese: bool,
    title: String,
    tabs: Vec<String>,
    tab: usize,
    lines: Vec<Line>,
    layout: ListLayout,
    picked: usize,
    help_title: String,
    help_text: String,
    options: Vec<(String, bool)>,
    /// The option the cursor is on while a value is chosen from the list.
    pub(super) choosing: Option<usize>,
    notes: Vec<String>,
    foot_note: Option<String>,
    pad: bool,
    ask_reset: bool,
    see: u8,
    /// The text's own scale (letters and button prompts, not the layout).
    text: f32,
    words: Words,
}

/// The look's own words in the language shown.
#[derive(Clone)]
struct Words {
    options: String,
    buttons: [(String, char); 5],
    reset_title: String,
    reset_text: String,
    yes: String,
    no: String,
}

fn upper(text: &str, chinese: bool) -> String {
    if chinese { text.to_owned() } else { text.to_uppercase() }
}

/// The sizes of the new look's text: kept value, message key, scale (as Darner's).
const TEXTS: [(&str, &str, f32); 4] =
    [("small", "look.text.small", 1.0), ("medium", "look.text.medium", 1.12), ("large", "look.text.large", 1.25), ("xlarge", "look.text.xlarge", 1.4)];

fn text_size(s: &State) -> (&'static str, &'static str, f32) {
    let kept = menu::value(s, "text");
    TEXTS.iter().copied().find(|t| Some(t.0) == kept.as_deref()).unwrap_or(TEXTS[0])
}

/// The text size kept in the menu's file, by its name (`small` when none).
pub(super) fn text_name(s: &State) -> &'static str {
    text_size(s).0
}

/// The names of the text sizes, the default first.
pub(super) fn text_names() -> Vec<&'static str> {
    TEXTS.iter().map(|t| t.0).collect()
}

fn heap_name(mb: Option<u32>) -> String {
    match mb {
        Some(mb) => format!("{mb} MiB"),
        None => format!("512 MiB ({})", t("look.heap.driver_default")),
    }
}

fn console_name(series_s: bool) -> &'static str {
    if series_s { "Xbox Series S" } else { "Xbox Series X" }
}

fn view(s: &mut State) -> View {
    let chinese = cinder_core::i18n::language().starts_with("zh");
    let tabs = tabs(s);
    let tab = s.menu.look.tab.min(tabs.len() - 1);
    let list = rows(&tabs[tab]);
    let at = s.menu.look.row.get(tab).copied().unwrap_or(0).min(list.len().saturating_sub(1));
    let style_words = [t("look.menu_style.new").to_owned(), t("look.menu_style.classic").to_owned()];
    let console_words = [console_name(false).to_owned(), console_name(true).to_owned()];
    let mut lines = Vec::new();
    let mut picked = 0;
    let mut n = 0;
    let mut pending_any = false;
    for section in &tabs[tab].sections {
        lines.push(Line::Heading(upper(t(section.title), chinese)));
        for item in &section.items {
            if n == at {
                picked = lines.len();
            }
            n += 1;
            lines.push(match *item {
                Item::Style => Line::Row {
                    label: t("look.menu_style.label").to_owned(),
                    value: style_words[usize::from(menu::classic(s))].clone(),
                    values: style_words.to_vec(),
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Export => Line::Row {
                    label: t("look.share.export.label").to_owned(),
                    value: t("look.share.export.value").to_owned(),
                    values: vec![t("look.share.export.value").to_owned()],
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Import => Line::Row {
                    label: t("look.share.import.label").to_owned(),
                    value: t("look.share.import.value").to_owned(),
                    values: vec![t("look.share.import.value").to_owned()],
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Recommend => Line::Row {
                    label: t("recommend.row.label").to_owned(),
                    value: t("recommend.row.value").to_owned(),
                    values: vec![t("recommend.row.value").to_owned()],
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Restart => Line::Row {
                    label: t("look.restart.label").to_owned(),
                    value: t("look.restart.value").to_owned(),
                    values: vec![t("look.restart.value").to_owned()],
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Nitro => Line::Row {
                    label: t("controls.nitro.label").to_owned(),
                    value: menu::binding("nitro"),
                    values: vec![menu::binding("nitro")],
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::KeyboardDriving => {
                    let on = mouse::keyboard_driving_wanted();
                    // (Never pending a restart: it applies at once, or this build does not have it.)
                    Line::Row {
                        label: t("controls.keyboard_driving.label").to_owned(),
                        value: t(if on { "menu.choice.on" } else { "menu.choice.off" }).to_owned(),
                        values: vec![t("menu.choice.off").to_owned(), t("menu.choice.on").to_owned()],
                        control: Control::Switch(on),
                        dim: false,
                        pending: false,
                    }
                }
                Item::Text => Line::Row {
                    label: t("look.text.label").to_owned(),
                    value: t(text_size(s).1).to_owned(),
                    values: TEXTS.iter().map(|x| t(x.1).to_owned()).collect(),
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Resident => {
                    let values = resident_words();
                    Line::Row {
                        label: t("look.resident.label").to_owned(), value: values[residency(s)].clone(),
                        values, control: Control::Choice, dim: std::env::var_os(RESIDENT_ENV).is_some(), pending: false,
                    }
                }
                Item::Heap => {
                    let read = super::extra::heap();
                    let pending = super::extra::asked().is_some_and(|a| Some(Some(a)) != read);
                    pending_any |= pending;
                    let shown = super::extra::asked().map(Some).or(read);
                    Line::Row {
                        label: t("look.heap.label").to_owned(),
                        value: shown.map_or_else(|| t("look.heap.unknown").to_owned(), heap_name),
                        values: super::extra::HEAPS.iter().map(|&mb| heap_name(Some(mb))).collect(),
                        control: Control::Choice,
                        dim: read.is_none(),
                        pending,
                    }
                }
                Item::Start(i) => {
                    let o = &super::extra::STARTS[i];
                    let at = super::extra::current(s, i);
                    let fixed = super::extra::fixed(i);
                    let values: Vec<String> = o.values.iter().map(|v| super::extra::name(v.1).to_owned()).collect();
                    let off_on = o.values.len() == 2 && o.values.iter().all(|v| v.1.starts_with("menu.choice.o"));
                    Line::Row {
                        label: t(&format!("look.start.{}.label", o.key)).to_owned(),
                        value: values[at].clone(),
                        control: if off_on { Control::Switch(o.values[at].0 == "1") } else { Control::Choice },
                        values,
                        dim: fixed,
                        pending: false,
                    }
                }
                Item::See => Line::Row {
                    label: t("look.see.label").to_owned(),
                    value: format!("{} %", menu::see(s)),
                    values: menu::SEES.iter().map(|v| format!("{v} %")).collect(),
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Console => {
                    let chosen = menu::series_s(s);
                    let running = crate::console::current() == crate::console::Console::SeriesS;
                    let pending = !menu::console_fixed() && chosen != running;
                    pending_any |= pending;
                    Line::Row {
                        label: t("look.console.label").to_owned(),
                        value: console_words[usize::from(chosen)].clone(),
                        values: console_words.to_vec(),
                        control: Control::Choice,
                        dim: menu::console_fixed(),
                        pending,
                    }
                }
                Item::Opt(o) => {
                    let opt = &s.opts[o];
                    let label = menu::setting_label(opt.def).to_owned();
                    match &opt.env {
                        _ if opt.unavailable() => Line::Row {
                            label,
                            value: t("menu.value.unavailable").to_owned(),
                            values: Vec::new(),
                            control: Control::Choice,
                            dim: true,
                            pending: false,
                        },
                        Some((text, _)) => Line::Row {
                            label,
                            value: opt.fixed_text(text),
                            values: vec![opt.fixed_text(text)],
                            control: Control::Choice,
                            dim: true,
                            pending: false,
                        },
                        None => {
                            let values: Vec<String> = opt.menu_picks()
                                .map(|p| with_size(s, opt, p, opt.display_text(p))).collect();
                            let texts: Vec<&str> = opt.def.choices.iter().map(|c| c.text).collect();
                            let control = match opt.wanted {
                                Some(i) if texts == ["off", "on"] => Control::Switch(i == 1),
                                _ => Control::Choice,
                            };
                            let pending = opt.wanted != opt.running && matches!(opt.when(s.live), When::Start(_));
                            pending_any |= pending;
                            let value = with_size(s, opt, opt.wanted, opt.display_text(opt.wanted));
                            Line::Row { label, value, values, control, dim: unused(s, opt), pending }
                        }
                    }
                }
            });
        }
    }
    let (help_title, help_text, options, mut notes) = match list.get(at) {
        Some(Item::Style) => (
            t("look.menu_style.label").to_owned(),
            t("look.menu_style.about").to_owned(),
            vec![(style_words[0].clone(), !menu::classic(s)), (style_words[1].clone(), menu::classic(s))],
            Vec::new(),
        ),
        Some(Item::Export) => (
            t("look.share.export.label").to_owned(),
            cinder_core::i18n::format("look.share.export.about", &[&super::share::FILE_NAME]),
            Vec::new(),
            vec![t("look.share.effect").to_owned()],
        ),
        Some(Item::Import) => (
            t("look.share.import.label").to_owned(),
            t("look.share.import.about").to_owned(),
            Vec::new(),
            vec![t("look.share.effect").to_owned()],
        ),
        Some(Item::Recommend) => (
            t("recommend.row.label").to_owned(),
            t("recommend.row.about").to_owned(),
            Vec::new(),
            Vec::new(),
        ),
        Some(Item::Restart) => (
            t("look.restart.label").to_owned(),
            t("look.restart.about").to_owned(),
            Vec::new(),
            Vec::new(),
        ),
        Some(Item::Nitro) => (
            t("controls.nitro.label").to_owned(),
            t("controls.nitro.about").to_owned(),
            Vec::new(),
            Vec::new(),
        ),
        Some(Item::KeyboardDriving) => (
            t("controls.keyboard_driving.label").to_owned(),
            t("controls.about.keyboard_driving").to_owned(),
            vec![
                (t("menu.choice.off").to_owned(), !mouse::keyboard_driving_wanted()),
                (t("menu.choice.on").to_owned(), mouse::keyboard_driving_wanted()),
            ],
            Vec::new(),
        ),
        Some(Item::Text) => (
            t("look.text.label").to_owned(),
            t("look.text.about").to_owned(),
            TEXTS.iter().map(|x| (t(x.1).to_owned(), x.0 == text_size(s).0)).collect(),
            Vec::new(),
        ),
        Some(Item::Resident) => {
            let mut notes = vec![t("look.console.next").to_owned()];
            if std::env::var_os(RESIDENT_ENV).is_some() {
                notes.push(cinder_core::i18n::format("menu.note.fixed_by_env", &[&RESIDENT_ENV]));
            }
            let at = residency(s);
            (t("look.resident.label").to_owned(), t("look.resident.about").to_owned(),
                resident_words().into_iter().enumerate().map(|(i, word)| (word, i == at)).collect(), notes)
        }
        Some(Item::Heap) => {
            let read = super::extra::heap();
            let mut notes = vec![t("look.heap.admin").to_owned()];
            if read.is_none() {
                notes.push(t("look.heap.unknown").to_owned());
            }
            if let Some(a) = super::extra::asked() {
                notes.push(format!("\t{}", cinder_core::i18n::format("look.heap.asked", &[&heap_name(Some(a))])));
            }
            (
                t("look.heap.label").to_owned(),
                t("look.heap.about").to_owned(),
                super::extra::HEAPS.iter().map(|&mb| (heap_name(Some(mb)), read == Some(Some(mb)))).collect(),
                notes,
            )
        }
        Some(&Item::Start(i)) => {
            let o = &super::extra::STARTS[i];
            let at = super::extra::current(s, i);
            let mut notes = if matches!(
                o.key,
                "display_mode"
                    | "graphics_preset"
                    | "ds_trigger_strength"
                    | "ds_trigger_strength_left"
                    | "ds_trigger_strength_right"
                    | "aniso"
                    | "ds_lightbar"
                    | "haptics_gain"
                    | "ds_speaker"
                    | "ds_speaker_gain"
                    | "ds_police_radio"
                    | "ds_speed_limiter"
                    | "ds_haptics_lowpass"
                    | "sensitivity"
                    | "invert_y"
                    | "wheel_invert"
            ) || o.key.starts_with("panel_")
                || (o.key == "ds_haptics" && crate::modules::gameinput::dualsense_haptics_live())
                || (o.key == "vehicle_auto_center" && crate::vehicle::auto_center_hook_active())
            {
                Vec::new()
            } else {
                vec![t("look.console.next").to_owned()]
            };
            if super::extra::fixed(i) {
                notes.push(cinder_core::i18n::format("look.start.fixed_by", &[&o.first.unwrap_or("")]));
            }
            (
                t(&format!("look.start.{}.label", o.key)).to_owned(),
                t(&format!("look.start.{}.about", o.key)).to_owned(),
                o.values.iter().enumerate().map(|(j, v)| (super::extra::name(v.1).to_owned(), j == at)).collect(),
                notes,
            )
        }
        Some(Item::See) => (
            t("look.see.label").to_owned(),
            t("look.see.about").to_owned(),
            menu::SEES.iter().map(|&v| (format!("{v} %"), v == menu::see(s))).collect(),
            Vec::new(),
        ),
        Some(Item::Console) => {
            let chosen = menu::series_s(s);
            let running = crate::console::current() == crate::console::Console::SeriesS;
            let mut notes = vec![t("look.console.next").to_owned()];
            if menu::console_fixed() {
                notes.push(t("look.console.cli").to_owned());
            }
            notes.push(format!("\t{}", cinder_core::i18n::format("menu.status.this_run", &[&console_name(running)])));
            (
                t("look.console.label").to_owned(),
                t("look.console.about").to_owned(),
                vec![(console_words[0].clone(), !chosen), (console_words[1].clone(), chosen)],
                notes,
            )
        }
        Some(&Item::Opt(o)) => {
            let opt = &s.opts[o];
            // The default named for whose it is: the game's or the layer's.
            let layer = opt.def.target.layer_default().is_some();
            let short = cinder_core::i18n::text(if layer { "menu.value.default" } else { "menu.value.title" });
            let shown = opt.display_text(None);
            let whose = t(if layer { "look.default.layer_name" } else { "look.default.title_name" });
            // "Default (Cinder): DLSS ...", the value known after a colon.
            let detail = shown.strip_prefix(short).map(str::trim).and_then(|d| d.strip_prefix('(')).and_then(|d| d.strip_suffix(')'));
            let default_text = match detail {
                Some(d) if !d.is_empty() => format!("{whose}: {d}"),
                _ => whose.to_owned(),
            };
            let mut options = vec![(with_size(s, opt, None, default_text), opt.wanted.is_none())];
            options.extend(opt.menu_picks().skip(1).map(|p| (with_size(s, opt, p, opt.display_text(p)), opt.wanted == p)));
            let mut notes = Vec::new();
            if matches!(opt.def.key, "scaling_mode" | "upscaler_mode") {
                let (w, h) = output_size(s);
                notes.push(cinder_core::i18n::format("look.res.output", &[&format!("{w} × {h}")]));
                if unused(s, opt) {
                    notes.push(t(if opt.def.key == "scaling_mode" { "look.res.unused_upscaler" } else { "look.res.needs_upscaler" }).to_owned());
                }
            }
            match (&opt.env, opt.def.env) {
                _ if opt.unavailable() => {
                    options.clear();
                    notes.push(t("menu.status.no_hooks").to_owned());
                }
                (Some((text, _)), Some(var)) => {
                    if matches!(opt.def.target, Target::Density(_) | Target::HeatHaze) {
                        options.clear();
                    }
                    notes.push(cinder_core::i18n::format("menu.effect.env", &[&var, &opt.fixed_text(text)]));
                }
                _ => {
                    let when = opt.when(s.live);
                    let soon = matches!(when, When::Now | When::Reset);
                    let running = if opt.wanted != opt.running && !soon {
                        cinder_core::i18n::format("menu.status.this_run", &[&opt.display_text(opt.running)])
                    } else {
                        super::ours_status(opt.def.target)
                    };
                    // A line after a tab: plain help under the pink note, in white.
                    notes.push(format!("{}\t{running}", super::file::when_localized(when)));
                }
            }
            if opt.env.is_none() && !opt.unavailable() {
                // What the first value, the default, is.
                let key = if opt.def.target.layer_default().is_some() { "look.default.layer" } else { "look.default.title" };
                notes.push(format!("	{}", t(key)));
            }
            if s.manager.is_none() && opt.def.target.in_block() {
                notes.push(t("menu.status.no_hooks").to_owned());
            }
            (menu::setting_label(opt.def).to_owned(), menu::setting_about(opt.def).to_owned(), options, notes)
        }
        None => (String::new(), String::new(), Vec::new(), Vec::new()),
    };
    if tabs[tab].sections.iter().any(|s| s.title == "look.section.untested") {
        notes.push(format!("\t{}", t("menu.page_about.untested")));
    }
    let foot_note = match &s.menu.note {
        Some(note) => Some(note.clone()),
        None if pending_any => Some(t("look.pending_restart").to_owned()),
        None => None,
    };
    s.menu.look.scroll.resize(tabs.len(), 0.0);
    let layout = ListLayout::new(&lines, picked, s.menu.look.scroll[tab]);
    s.menu.look.scroll[tab] = layout.scroll;
    View {
        chinese,
        title: t("look.title").to_owned(),
        tabs: tabs.iter().map(|t_| upper(t(t_.name), chinese)).collect(),
        tab,
        lines,
        layout,
        picked,
        help_title: upper(&help_title, chinese),
        help_text,
        options,
        choosing: s.menu.look.choosing,
        notes,
        foot_note,
        pad: s.menu.look.pad,
        ask_reset: s.menu.look.ask_reset,
        see: menu::see(s),
        text: text_size(s).2,
        words: Words {
            options: t("look.options").to_owned(),
            buttons: [
                (upper(t("look.foot.reset_all"), chinese), 'Y'),
                (upper(t("look.foot.reset_default"), chinese), 'X'),
                (upper(t("look.foot.switch_tab"), chinese), 'T'),
                (upper(t("look.foot.select"), chinese), 'A'),
                (upper(t("look.foot.back"), chinese), 'B'),
            ],
            reset_title: upper(t("look.reset.title"), chinese),
            reset_text: t("look.reset.text").to_owned(),
            yes: upper(t("look.reset.yes"), chinese),
            no: upper(t("look.reset.no"), chinese),
        },
    }
}

fn opt_of<'a>(s: &'a State, key: &str) -> Option<&'a super::Opt> {
    s.opts.iter().find(|o| o.def.key == key)
}

/// The value an option has in the file (the environment's first), if any.
fn value_of(opt: &super::Opt) -> Option<f64> {
    match &opt.env {
        Some((_, v)) => Some(*v),
        None => opt.wanted.map(|i| opt.def.choices[i].value),
    }
}

/// The output size chosen (at the next start), else the console's default.
fn output_size(s: &State) -> (u32, u32) {
    match opt_of(s, "resolution").and_then(value_of) {
        Some(v) => cinder_game::settings::size_of(v),
        None if crate::console::current() == crate::console::Console::SeriesS => (1920, 1080),
        None => (3840, 2160),
    }
}

/// Whether DLSS or FSR upscales (the default is the layer's DLSS or FSR).
fn upscaler_on(s: &State) -> bool {
    if cinder_gpu::dlss::live() {
        return menu::live_upscaler_active(s);
    }
    opt_of(s, "upscaler").and_then(value_of).is_none_or(|v| v != 0.0)
}

/// Whether the option does nothing as the others stand.
fn unused(s: &State, opt: &super::Opt) -> bool {
    match opt.def.key {
        "scaling_mode" => upscaler_on(s),
        "upscaler_mode" => !upscaler_on(s),
        _ => false,
    }
}

/// The render size of a value of the render scale or of the upscaler's mode,
/// after its name: "2/3 · 1280 × 720".
fn with_size(s: &State, opt: &super::Opt, pick: Option<usize>, text: String) -> String {
    let (w, h) = output_size(s);
    let size = match opt.def.key {
        "scaling_mode" => {
            let i = match pick {
                Some(i) => Some(i),
                None => opt.title.map(|v| v as usize),
            };
            i.and_then(|i| opt.def.choices.get(i)).and_then(|c| {
                let (a, b) = c.text.split_once('/')?;
                let (a, b): (f64, f64) = (a.parse().ok()?, b.parse().ok()?);
                Some(((w as f64 * a / b).round() as u32, (h as f64 * a / b).round() as u32))
            })
        }
        "upscaler_mode" => {
            let r = match &opt.env {
                Some((_, v)) => *v,
                None => pick.map_or(0.5, |i| opt.def.choices[i].value),
            };
            let side = |x: u32| (((x as f64 * r) / 16.0).round() as u32 * 16).max(16);
            Some((side(w), side(h)))
        }
        _ => None,
    };
    match size {
        Some((a, b)) => format!("{text} · {a} × {b}"),
        None => text,
    }
}

/// Shows the menu as it stands in the new look, from the next present on.
/// False if it cannot be (the caller shows the classic panel).
pub(super) fn show(s: &mut State) -> bool {
    if on_saves(s) {menu::show_saves(s);return true;}
    if s.opts.is_empty() {
        return false;
    }
    let v = view(s);
    // A first painting here, small, tells whether GDI paints at all.
    if paint(&v, 320, 180).is_none() {
        return false;
    }
    cinder_gpu::overlay::show_painted(Arc::new(move |w, h| paint(&v, w, h)));
    true
}

// ---------------------------------------------------------------- painting

type Rgb = (u8, u8, u8);

const CANVAS_TL: Rgb = (18, 26, 39);
const CANVAS_BL: Rgb = (10, 14, 22);
const CANVAS_TR: Rgb = (54, 42, 33);
const CANVAS_BR: Rgb = (22, 26, 35);
const WHITE: Rgb = (0xFF, 0xFF, 0xFF);
const IVORY: Rgb = (0xFB, 0xF3, 0xED);
const GOLD: Rgb = (249, 184, 96);
const INK: Rgb = (24, 24, 28);
const AMBER: Rgb = (255, 191, 105);
const DIM: Rgb = (177, 190, 205);

const TITLE_FACE: &str = "Bahnschrift SemiBold Condensed";
const HEAD_FACE: &str = "Bahnschrift SemiBold Condensed";
const BODY_FACE: &str = "Verdana";
const CHINESE_FACE: &str = "Microsoft YaHei UI";

#[repr(C)]
struct BitmapInfoHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bit_count: u16,
    compression: u32,
    size_image: u32,
    x_pels_per_meter: i32,
    y_pels_per_meter: i32,
    clr_used: u32,
    clr_important: u32,
}

#[repr(C)]
struct BitmapInfo {
    header: BitmapInfoHeader,
    colors: [u32; 1],
}

#[repr(C)]
struct GdiSize {
    cx: i32,
    cy: i32,
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(hdc: *mut c_void) -> *mut c_void;
    fn DeleteDC(hdc: *mut c_void) -> i32;
    fn CreateDIBSection(
        hdc: *mut c_void,
        info: *const BitmapInfo,
        usage: u32,
        bits: *mut *mut c_void,
        section: *mut c_void,
        offset: u32,
    ) -> *mut c_void;
    fn SelectObject(hdc: *mut c_void, object: *mut c_void) -> *mut c_void;
    fn DeleteObject(object: *mut c_void) -> i32;
    #[allow(clippy::too_many_arguments)]
    fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strikeout: u32,
        charset: u32,
        out_precision: u32,
        clip_precision: u32,
        quality: u32,
        pitch_and_family: u32,
        face: *const u16,
    ) -> *mut c_void;
    fn SetBkMode(hdc: *mut c_void, mode: i32) -> i32;
    fn SetTextColor(hdc: *mut c_void, color: u32) -> u32;
    fn TextOutW(hdc: *mut c_void, x: i32, y: i32, text: *const u16, count: i32) -> i32;
    fn GetTextExtentPoint32W(hdc: *mut c_void, text: *const u16, count: i32, size: *mut GdiSize) -> i32;
    #[cfg(test)]
    fn GetGlyphIndicesW(hdc: *mut c_void, text: *const u16, count: i32, glyphs: *mut u16, flags: u32) -> u32;
    fn GdiFlush() -> i32;
}

const TRANSPARENT: i32 = 1;
const ANTIALIASED_QUALITY: u32 = 4;
const DEFAULT_CHARSET: u32 = 1;

type Font = (&'static str, u32, i32);

/// A DIB section to paint on: shapes into its pixels, text with GDI as it
/// comes (GDI leaves the alpha byte of the pixels it touched at 0, which
/// [`Canvas::finish`] makes solid).
struct Canvas {
    dc: *mut c_void,
    bitmap: *mut c_void,
    old: *mut c_void,
    bits: *mut u8,
    w: i32,
    h: i32,
    fonts: HashMap<Font, *mut c_void>,
    #[cfg(test)]
    text_boxes: Vec<(i32, i32, i32, i32, String)>,
    chinese: bool,
}

impl Canvas {
    fn new(w: u32, h: u32, chinese: bool) -> Option<Canvas> {
        let info = BitmapInfo {
            header: BitmapInfoHeader {
                size: size_of::<BitmapInfoHeader>() as u32,
                width: w as i32,
                height: -(h as i32),
                planes: 1,
                bit_count: 32,
                compression: 0,
                size_image: 0,
                x_pels_per_meter: 0,
                y_pels_per_meter: 0,
                clr_used: 0,
                clr_important: 0,
            },
            colors: [0],
        };
        // SAFETY: a DC and a DIB section of our own, released in `drop`.
        unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            if dc.is_null() {
                return None;
            }
            let mut bits: *mut c_void = std::ptr::null_mut();
            let bitmap = CreateDIBSection(dc, &info, 0, &mut bits, std::ptr::null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(dc);
                return None;
            }
            let old = SelectObject(dc, bitmap);
            SetBkMode(dc, TRANSPARENT);
            Some(Canvas { dc, bitmap, old, bits: bits.cast(), w: w as i32, h: h as i32, fonts: HashMap::new(), #[cfg(test)] text_boxes: Vec::new(), chinese })
        }
    }

    fn px(&mut self) -> &mut [u8] {
        // SAFETY: the DIB section's pixels, 4 bytes each, ours while the canvas lives; GDI's
        // drawing so far is finished first.
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, (self.w * self.h * 4) as usize)
        }
    }

    fn font(&mut self, (face, px, weight): Font) -> *mut c_void {
        let face = if self.chinese { CHINESE_FACE } else { face };
        *self.fonts.entry((face, px, weight)).or_insert_with(|| {
            let name: Vec<u16> = face.encode_utf16().chain([0]).collect();
            // SAFETY: a font of our own, deleted in `drop`.
            unsafe { CreateFontW(-(px as i32), 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET, 0, 0, ANTIALIASED_QUALITY, 0, name.as_ptr()) }
        })
    }

    fn width(&mut self, text: &str, font: Font) -> f32 {
        let f = self.font(font);
        let wide: Vec<u16> = text.encode_utf16().collect();
        let mut size = GdiSize { cx: 0, cy: 0 };
        // SAFETY: our DC and font; the text and size are ours.
        unsafe {
            SelectObject(self.dc, f);
            GetTextExtentPoint32W(self.dc, wide.as_ptr(), wide.len() as i32, &mut size);
        }
        size.cx as f32
    }

    /// Text at `x` with its middle at `mid`.
    fn text(&mut self, x: f32, mid: f32, text: &str, font: Font, (r, g, b): Rgb) {
        let f = self.font(font);
        let wide: Vec<u16> = text.encode_utf16().collect();
        let top = mid - font.1 as f32 * if font.0 == BODY_FACE { 0.70 } else { 0.62 };
        #[cfg(test)]
        if std::env::var_os("TEST_CINDER_F10_LANGUAGE").is_some() && !text.is_empty() {
            let left = x.round() as i32;
            let right = left + self.width(text, font) as i32;
            let y = top.round() as i32;
            let bottom = y + font.1 as i32;
            assert!(left >= 0 && right <= self.w && y >= 0 && bottom <= self.h, "outside {text}: {left}..{right} {y}..{bottom}");
            for (x0, y0, x1, y1, other) in &self.text_boxes {
                assert!(left >= *x1 || right <= *x0 || y >= *y1 || bottom <= *y0, "overlap {text} / {other}");
            }
            self.text_boxes.push((left, y, right, bottom, text.to_owned()));
        }
        // SAFETY: our DC and font; the text is ours.
        unsafe {
            SelectObject(self.dc, f);
            SetTextColor(self.dc, u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16);
            TextOutW(self.dc, x.round() as i32, top.round() as i32, wide.as_ptr(), wide.len() as i32);
        }
    }

    fn text_right(&mut self, right: f32, mid: f32, text: &str, font: Font, rgb: Rgb) {
        let w = self.width(text, font);
        self.text(right - w, mid, text, font, rgb);
    }

    fn sized(&mut self, text: &str, font: Font, room: f32, min_px: f32) -> Font {
        let width = self.width(text, font);
        if width <= room { return font; }
        (font.0, (font.1 as f32 * room / width).max(min_px).floor().max(1.0) as u32, font.2)
    }

    /// Cut with an ellipsis only after scaling to the minimum readable size.
    fn fitted(&mut self, text: &str, font: Font, room: f32) -> String {
        if self.width(text, font) <= room {
            return text.to_owned();
        }
        #[cfg(test)]
        assert!(std::env::var_os("TEST_CINDER_F10_LANGUAGE").is_none(), "unwanted ellipsis: {text}");
        let chars: Vec<char> = text.chars().collect();
        for n in (0..chars.len()).rev() {
            let cut = chars[..n].iter().collect::<String>().trim_end().to_owned() + "…";
            if self.width(&cut, font) <= room {
                return cut;
            }
        }
        String::new()
    }

    /// `text` broken into lines no wider than `room`.
    fn wrap(&mut self, text: &str, font: Font, room: f32) -> Vec<String> {
        let mut lines = Vec::new();
        for paragraph in text.lines() {
            let mut line = String::new();
            for word in paragraph.split_inclusive(char::is_whitespace) {
                let cjk = word.chars().any(|c| cinder_core::i18n::char_width(c) > 1);
                if !cjk && self.width(word.trim_end(), font) <= room {
                    if !line.is_empty() && self.width(&format!("{line}{}", word.trim_end()), font) > room {
                        lines.push(line.trim_end().to_owned());
                        line.clear();
                    }
                    line.push_str(word);
                    continue;
                }
                // CJK and long filenames may need a break inside a token.
                // A CJK phrase may end in a percentage or resolution. Keep its
                // ASCII runs intact, splitting only words wider than the column.
                let mut chars = word.char_indices().peekable();
                while let Some((at, ch)) = chars.next() {
                    if ch.is_ascii_alphanumeric() {
                        let run = word[at..].split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '.' | '%')).next().unwrap();
                        if self.width(run, font) <= room {
                            if !line.is_empty() && self.width(&format!("{line}{run}"), font) > room {
                                lines.push(line.trim_end().to_owned());
                                line.clear();
                            }
                            line.push_str(run);
                            while chars.next_if(|(i, _)| *i < at + run.len()).is_some() {}
                            continue;
                        }
                    }
                    if !line.is_empty() && !ch.is_whitespace() && self.width(&format!("{line}{ch}"), font) > room {
                        lines.push(line.trim_end().to_owned());
                        line.clear();
                    }
                    line.push(ch);
                }
            }
            if !line.trim().is_empty() { lines.push(line.trim_end().to_owned()); }
        }
        lines
    }

    /// `rgb` over pixel `(x, y)` by `a`; `solid`: the pixel becomes as solid as that much of it.
    fn put(px: &mut [u8], w: i32, h: i32, x: i32, y: i32, (r, g, b): Rgb, a: f32, solid: bool) {
        if x < 0 || y < 0 || x >= w || y >= h || a <= 0.0 {
            return;
        }
        let a = a.min(1.0);
        let i = (y * w + x) as usize * 4;
        let p = &mut px[i..i + 4];
        p[0] = mix(p[0], b, a);
        p[1] = mix(p[1], g, a);
        p[2] = mix(p[2], r, a);
        if solid {
            let old = if p[3] == 0 { 255.0 } else { f32::from(p[3]) };
            p[3] = (old + (255.0 - old) * a).round().clamp(1.0, 255.0) as u8;
        }
    }

    fn rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, rgb: Rgb, a: f32, solid: bool) {
        let (w, h) = (self.w, self.h);
        let px = self.px();
        for y in (y0.floor() as i32).max(0)..(y1.ceil() as i32).min(h) {
            let cy = (y1.min(y as f32 + 1.0) - y0.max(y as f32)).clamp(0.0, 1.0);
            for x in (x0.floor() as i32).max(0)..(x1.ceil() as i32).min(w) {
                let cx = (x1.min(x as f32 + 1.0) - x0.max(x as f32)).clamp(0.0, 1.0);
                Self::put(px, w, h, x, y, rgb, a * cx * cy, solid);
            }
        }
    }

    fn gradient(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, left: Rgb, right: Rgb) {
        let (w, h) = (self.w, self.h);
        let px = self.px();
        let span = (x1 - x0).max(1.0);
        for x in (x0.floor() as i32).max(0)..(x1.ceil() as i32).min(w) {
            let t = ((x as f32 + 0.5 - x0) / span).clamp(0.0, 1.0);
            let cx = (x1.min(x as f32 + 1.0) - x0.max(x as f32)).clamp(0.0, 1.0);
            let c = mix_rgb(left, right, t);
            for y in (y0.floor() as i32).max(0)..(y1.ceil() as i32).min(h) {
                let cy = (y1.min(y as f32 + 1.0) - y0.max(y as f32)).clamp(0.0, 1.0);
                Self::put(px, w, h, x, y, c, cx * cy, true);
            }
        }
    }

    fn outline(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, t: f32, rgb: Rgb, a: f32) {
        self.rect(x0, y0, x1, y0 + t, rgb, a, true);
        self.rect(x0, y1 - t, x1, y1, rgb, a, true);
        self.rect(x0, y0 + t, x0 + t, y1 - t, rgb, a, true);
        self.rect(x1 - t, y0 + t, x1, y1 - t, rgb, a, true);
    }

    /// A shape by its signed distance (negative inside) over its box, smoothed at the edge.
    fn shape(&mut self, (x0, y0, x1, y1): (f32, f32, f32, f32), rgb: Rgb, a: f32, solid: bool, d: impl Fn(f32, f32) -> f32) {
        let (w, h) = (self.w, self.h);
        let px = self.px();
        for y in (y0.floor() as i32 - 1).max(0)..(y1.ceil() as i32 + 1).min(h) {
            for x in (x0.floor() as i32 - 1).max(0)..(x1.ceil() as i32 + 1).min(w) {
                let cover = (0.5 - d(x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0);
                if cover > 0.0 {
                    Self::put(px, w, h, x, y, rgb, a * cover, solid);
                }
            }
        }
    }

    fn capsule(&mut self, x: f32, y: f32, w: f32, h: f32, rgb: Rgb) {
        let r = h / 2.0;
        let (ax, bx, cy) = (x + r, x + w - r, y + r);
        self.shape((x, y, x + w, y + h), rgb, 1.0, true, |px, py| {
            let qx = px.clamp(ax, bx);
            ((px - qx).powi(2) + (py - cy).powi(2)).sqrt() - r
        });
    }

    fn disc(&mut self, cx: f32, cy: f32, r: f32, rgb: Rgb) {
        self.shape((cx - r, cy - r, cx + r, cy + r), rgb, 1.0, true, |px, py| ((px - cx).powi(2) + (py - cy).powi(2)).sqrt() - r);
    }

    fn ring(&mut self, cx: f32, cy: f32, r: f32, t: f32, rgb: Rgb) {
        self.shape((cx - r - t, cy - r - t, cx + r + t, cy + r + t), rgb, 1.0, true, |px, py| {
            (((px - cx).powi(2) + (py - cy).powi(2)).sqrt() - r).abs() - t / 2.0
        });
    }

    fn line(&mut self, (ax, ay): (f32, f32), (bx, by): (f32, f32), t: f32, rgb: Rgb) {
        let (dx, dy) = (bx - ax, by - ay);
        let len2 = (dx * dx + dy * dy).max(1e-6);
        let r = t / 2.0;
        let b = (ax.min(bx) - r, ay.min(by) - r, ax.max(bx) + r, ay.max(by) + r);
        self.shape(b, rgb, 1.0, true, |px, py| {
            let s = (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0);
            ((px - ax - s * dx).powi(2) + (py - ay - s * dy).powi(2)).sqrt() - r
        });
    }

    /// A chevron pointing left or right, its middle at `(x, y)`, `h` high.
    fn chevron(&mut self, x: f32, y: f32, h: f32, right: bool, rgb: Rgb) {
        let w = h * 0.45 * if right { 1.0 } else { -1.0 };
        let t = (h * 0.13).max(1.4);
        self.line((x - w / 2.0, y - h / 2.0), (x + w / 2.0, y), t, rgb);
        self.line((x + w / 2.0, y), (x - w / 2.0, y + h / 2.0), t, rgb);
    }

    /// The picture as RGBA: GDI's letters (alpha left at 0) made solid.
    fn finish(mut self) -> Vec<[u8; 4]> {
        self.px().chunks_exact(4).map(|p| [p[2], p[1], p[0], if p[3] == 0 { 255 } else { p[3] }]).collect()
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: objects created by `new` and `font`, deselected before deletion.
        unsafe {
            SelectObject(self.dc, self.old);
            for &f in self.fonts.values() {
                DeleteObject(f);
            }
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

fn mix(a: u8, b: u8, t: f32) -> u8 {
    (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round().clamp(0.0, 255.0) as u8
}

fn mix_rgb(a: Rgb, b: Rgb, t: f32) -> Rgb {
    (mix(a.0, b.0, t), mix(a.1, b.1, t), mix(a.2, b.2, t))
}

/// The reference's measures scaled into the picture: `k` reference pixels to one, and the
/// 16:9 area's corner.
#[derive(Clone, Copy)]
struct Geo {
    k: f32,
    ox: f32,
    oy: f32,
    /// The text's own scale ([`TEXTS`]).
    text: f32,
}

impl Geo {
    fn x(&self, v: f32) -> f32 {
        self.ox + v * self.k
    }
    fn y(&self, v: f32) -> f32 {
        self.oy + v * self.k
    }
    fn s(&self, v: f32) -> f32 {
        v * self.k
    }
    fn px(&self, v: f32) -> u32 {
        (v * self.k * self.text).round().max(8.0) as u32
    }
}

/// A row's control at the right of the list, its middle at `mid`.
#[allow(clippy::too_many_arguments)]
fn draw_control(
    c: &mut Canvas,
    geo: Geo,
    control: Control,
    value: &str,
    values: &[String],
    mid: f32,
    arrow_right: f32,
    picked: bool,
    dim: bool,
    font: Font,
    label_end: f32,
    yes_no: (&str, &str),
) {
    let ink = if picked { INK } else if dim { DIM } else { WHITE };
    let chevron_h = geo.s(17.0);
    match control {
        Control::Switch(on) => {
            // The word, then the switch at the right.
            let (x, wd, ht) = (geo.x(875.0), geo.s(61.0), geo.s(28.0));
            let track = if on && picked { (136, 66, 12) } else if on { AMBER } else if picked { (94, 102, 116) } else { (76, 87, 103) };
            c.capsule(x, mid - ht / 2.0, wd, ht, track);
            let r = ht / 2.0 - geo.s(3.0);
            let cx = if on { x + wd - ht / 2.0 } else { x + ht / 2.0 };
            c.disc(cx, mid, r, IVORY);
            c.text_right(geo.x(855.0), mid, if on { yes_no.0 } else { yes_no.1 }, font, ink);
        }
        Control::Choice => {
            // As Darner's: the value, its place in the list ("1 / 4"), then both arrows at the right.
            let left = geo.x(arrow_right - 36.0);
            let right = geo.x(arrow_right);
            let at = values.iter().position(|v| v == value);
            let mut end = geo.x(855.0);
            if let (Some(i), true) = (at, values.len() > 1) {
                let count = format!("{}  /  {}", i + 1, values.len());
                c.text_right(end, mid, &count, font, ink);
                end -= c.width(&count, font) + geo.s(26.0);
            }
            let room = (end - label_end - geo.s(20.0)).max(0.0);
            let value_font = c.sized(value, font, room, geo.s(17.0));
            let shown = c.fitted(value, value_font, room);
            c.text_right(end, mid, &shown, value_font, ink);
            if let Some(i) = at.filter(|_| values.len() > 2 && picked) {
                let y = mid + geo.s(23.0);
                let x = geo.x(650.0);
                let width = geo.s(286.0);
                let filled = width * i as f32 / (values.len() - 1) as f32;
                c.rect(x, y, x + width, y + geo.s(3.0), INK, 0.25, false);
                c.rect(x, y, x + filled, y + geo.s(3.0), INK, 1.0, true);
                c.disc(x + filled, y + geo.s(1.5), geo.s(4.0), INK);
            }
            if values.len() > 1 {
                c.chevron(left, mid, chevron_h, false, ink);
                c.chevron(right, mid, chevron_h, true, ink);
            }
        }
    }
}

/// A button's word and its key at the foot, ending at `right`. Where it begins.
#[allow(clippy::too_many_arguments)]
fn foot_button(c: &mut Canvas, geo: Geo, right: f32, mid: f32, word: &str, key: char, pad: bool, px: u32) -> f32 {
    let r = geo.s(17.0) * geo.text;
    let gap = geo.s(14.0) * geo.text;
    let key_font = (HEAD_FACE, geo.px(19.0), 400);
    let boxed = |c: &mut Canvas, k: &str| {
        let kw = c.width(k, key_font);
        let key_w = kw + geo.s(22.0);
        c.outline(right - key_w, mid - r, right, mid + r, geo.s(2.0).max(1.0), WHITE, 1.0);
        c.text(right - key_w + geo.s(11.0), mid, k, key_font, WHITE);
        key_w
    };
    let key_w = if key == 'T' {
        boxed(c, if pad { "LB / RB" } else { "Q / E" })
    } else if pad {
        let cx = right - r;
        c.ring(cx, mid, r - geo.s(1.0), geo.s(2.2), WHITE);
        let k = key.to_string();
        let kf = (HEAD_FACE, geo.px(22.0), 400);
        let kw = c.width(&k, kf);
        c.text(cx - kw / 2.0, mid, &k, kf, WHITE);
        2.0 * r
    } else {
        boxed(
            c,
            match key {
                'A' => "ENTER",
                'X' => "SPACE",
                'Y' => "F",
                _ => "ESC",
            },
        )
    };
    let font = (HEAD_FACE, px, 400);
    let ww = c.width(word, font);
    let x = right - key_w - gap - ww;
    c.text(x, mid, word, font, WHITE);
    x
}

/// Keep the selection in view even when the list contains dozens of values.
fn option_window(len: usize, focus: usize, capacity: usize) -> std::ops::Range<usize> {
    let count = capacity.min(len);
    let start = focus.saturating_sub(count / 2).min(len - count);
    start..start + count
}

/// The picture of `v` for an output `w` x `h`.
fn paint(v: &View, w: u32, h: u32) -> Option<(u32, u32, Vec<[u8; 4]>)> {
    if w < 64 || h < 36 {
        return None;
    }
    let mut c = Canvas::new(w, h, v.chinese)?;
    let k = (w as f32 / 1920.0).min(h as f32 / 1080.0);
    let geo = Geo { k, ox: (w as f32 - 1920.0 * k) / 2.0, oy: (h as f32 - 1080.0 * k) / 2.0, text: v.text };
    // Quiet slate background, with a warm highlight above the detail column.
    {
        let alpha = (255.0 * (1.0 - f32::from(v.see) / 100.0)).round() as u8;
        let (fw, fh) = ((w.max(2) - 1) as f32, (h.max(2) - 1) as f32);
        let px = c.px();
        for y in 0..h as usize {
            let t = y as f32 / fh;
            let (l, r) = (mix_rgb(CANVAS_TL, CANVAS_BL, t), mix_rgb(CANVAS_TR, CANVAS_BR, t));
            for x in 0..w as usize {
                let col = mix_rgb(l, r, x as f32 / fw);
                let i = (y * w as usize + x) * 4;
                px[i..i + 4].copy_from_slice(&[col.2, col.1, col.0, alpha]);
            }
        }
    }
    let line_t = geo.s(1.5).max(1.0);
    let tab_font = (TITLE_FACE, geo.px(23.0).min(geo.s(28.0) as u32), 500);
    let heading_font = (HEAD_FACE, geo.px(29.0), 600);
    let label_font = (BODY_FACE, geo.px(22.0), 400);
    let help_font = (BODY_FACE, geo.px(25.0), 400);
    // Isolate both columns from bright scenes.
    for (left, right) in [(22.0, 995.0), (1020.0, 1898.0)] {
        c.rect(geo.x(left), geo.y(154.0), geo.x(right), geo.y(916.0), (11, 16, 26), 0.76, true);
        c.rect(geo.x(left), geo.y(154.0), geo.x(right), geo.y(156.0), (92, 100, 112), 0.6, true);
    }
    c.rect(0.0, geo.y(965.0), w as f32, h as f32, (11, 16, 26), 0.84, true);

    // The title and the tabs.
    c.text(geo.x(33.0), geo.y(45.0), &v.title, (TITLE_FACE, geo.px(37.0), 400), WHITE);
    // The tab bar spans both columns, each tab a light see-through
    // block as wide as its name, slanted at both sides, the tab shown white with dark letters.
    // What does not fit is hidden, faded out where it begins; the strip slides so the tab shown
    // is in sight. The keys that turn the tabs at both ends.
    let (ty0, ty1) = (geo.y(76.0), geo.y(126.0));
    let tmid = (ty0 + ty1) / 2.0;
    let (key_l, key_r) = if v.pad { ("LB", "RB") } else { ("Q", "E") };
    let (room0, room1) = (geo.x(76.0), geo.x(1840.0));
    let (gap, slant, fade) = (geo.s(7.0), geo.s(3.0), geo.s(30.0));
    let text_width = v.tabs.iter().map(|name| c.width(name, tab_font)).sum::<f32>();
    let count = v.tabs.len() as f32;
    let pad_x = ((room1 - room0 - text_width - gap * (count - 1.0)) / (2.0 * count))
        .clamp(geo.s(8.0), geo.s(14.0));
    let widths: Vec<f32> = v.tabs.iter().map(|n| c.width(n, tab_font) + 2.0 * pad_x).collect();
    let mut starts = Vec::with_capacity(widths.len());
    let mut x = 0.0;
    for wd in &widths {
        starts.push(x);
        x += wd + gap;
    }
    let row_len = x - gap;
    let room = room1 - room0;
    let shown_end = starts[v.tab] + widths[v.tab] + if v.tab + 1 < widths.len() { fade } else { 0.0 };
    let shift = (shown_end - room).max(0.0).min((row_len - room).max(0.0));
    // The strip's ground before the tabs: what hidden parts and the fade go back to.
    let (sx0, sx1) = (0u32, ((room1 + slant * 2.0 + geo.s(400.0)) as u32).min(w));
    let (sy0, sy1) = ((ty0.floor() as u32).saturating_sub(1), (ty1.ceil() as u32 + 1).min(h));
    let ground: Vec<[u8; 4]> = {
        let bits = c.px();
        (sy0..sy1)
            .flat_map(|y| (sx0..sx1).map(move |x| (x, y)))
            .map(|(x, y)| {
                let i = ((y * w + x) * 4) as usize;
                [bits[i], bits[i + 1], bits[i + 2], bits[i + 3]]
            })
            .collect()
    };
    for (i, name) in v.tabs.iter().enumerate() {
        let x0 = room0 + starts[i] - shift;
        let x1 = x0 + widths[i];
        if x1 <= room0 - slant || x0 >= room1 + slant {
            continue;
        }
        let active = i == v.tab;
        let (hh, s) = (ty1 - ty0, slant);
        // Both sides lean as "/": the bottom further left than the top.
        c.shape((x0 - s, ty0, x1 + s, ty1), WHITE, if active { 1.0 } else { 0.16 }, true, |px, py| {
            let off = s * ((py - ty0) / hh - 0.5);
            (x0 - off - px).max(px - (x1 - off)).max(ty0 - py).max(py - ty1)
        });
        if active {
            c.rect(x0, ty1 - geo.s(4.0), x1, ty1, AMBER, 1.0, true);
        }
        let tw = c.width(name, tab_font);
        c.text(x0 + (widths[i] - tw) / 2.0, tmid, name, tab_font, if active { INK } else { WHITE });
    }
    // Past the ends: the ground again; just inside an end with more hidden past it, a fade to it.
    let (hidden_l, hidden_r) = (shift > 0.5, row_len - shift > room + 0.5);
    {
        let out = c.px();
        for y in sy0..sy1 {
            for x in sx0..sx1 {
                let fx = x as f32 + 0.5;
                let back = if fx < room0 || fx > room1 {
                    1.0
                } else if hidden_r && fx > room1 - fade {
                    (fx - (room1 - fade)) / fade
                } else if hidden_l && fx < room0 + fade {
                    ((room0 + fade) - fx) / fade
                } else {
                    0.0
                };
                if back > 0.0 {
                    let g = ground[((y - sy0) * (sx1 - sx0) + (x - sx0)) as usize];
                    let (i, k) = (((y * w + x) * 4) as usize, back.min(1.0));
                    for b in 0..3 {
                        out[i + b] = (f32::from(out[i + b]) * (1.0 - k) + f32::from(g[b]) * k).round() as u8;
                    }
                    // GDI's letters leave the alpha at 0: the ground's is kept.
                    out[i + 3] = g[3].max(out[i + 3]);
                }
            }
        }
    }
    let right_key = (room0 + row_len.min(room) + geo.s(35.0)).min(room1 + geo.s(35.0));
    for (kname, kx) in [(key_l, geo.x(48.0)), (key_r, right_key)] {
        let kf = (HEAD_FACE, geo.px(19.0), 700);
        let kw = c.width(kname, kf);
        let (bw, bh) = ((kw + geo.s(12.0)).max(geo.s(30.0)), geo.s(22.0));
        c.rect(kx - bw / 2.0, tmid - bh / 2.0, kx + bw / 2.0, tmid + bh / 2.0, WHITE, 1.0, true);
        c.text(kx - kw / 2.0, tmid, kname, kf, INK);
    }

    let (top, bottom) = (LIST_TOP, LIST_BOTTOM);
    let ys = &v.layout.bounds;
    let scroll = v.layout.scroll;
    let content_end = ys.last().map_or(top, |&(_, end)| end);
    let (lx0, lx1): (f32, f32) = (33.0, 970.0);
    let arrow_right = 925.0;
    let yes_no = (t("menu.choice.on"), t("menu.choice.off"));
    let mut counter = (0, 0);
    for (i, (l, &(y0, y1))) in v.lines.iter().zip(ys).enumerate() {
        if matches!(l, Line::Row { .. }) {
            counter.1 += 1;
            if i == v.picked {
                counter.0 = counter.1;
            }
        }
        let (y0, y1) = (y0 - scroll, y1 - scroll);
        if y0 < top - 0.5 || y1 > bottom + 0.5 {
            continue;
        }
        // A heading is not left at the foot without its first row.
        if matches!(l, Line::Heading(_)) && ys.get(i + 1).is_some_and(|&(_, next)| next - scroll > bottom + 0.5) {
            continue;
        }
        let mid = geo.y((y0 + y1) / 2.0);
        match l {
            Line::Heading(title) => {
                let font = c.sized(title, heading_font, geo.s(890.0), geo.s(18.0));
                let title = c.fitted(title, font, geo.s(890.0));
                c.text(geo.x(lx0 + 16.0), geo.y(y0 + 35.0), &title, font, AMBER);
            }
            Line::Row { label, value, values, control, dim, pending } => {
                let picked = i == v.picked;
                let ink = if picked { INK } else if *dim { DIM } else { WHITE };
                if picked {
                    c.gradient(geo.x(lx0), geo.y(y0 + 2.0), geo.x(lx1), geo.y(y1 - 2.0), IVORY, GOLD);
                } else {
                    c.rect(geo.x(lx0), geo.y(y1) - line_t, geo.x(950.0), geo.y(y1), WHITE, 0.18, false);
                }
                if *pending {
                    c.disc(geo.x(lx0 + 7.0), mid, geo.s(4.5), if picked { INK } else { AMBER });
                }
                let label_font = c.sized(label, label_font, geo.s(465.0), geo.s(18.0));
                let label = c.fitted(label, label_font, geo.s(465.0));
                c.text(geo.x(lx0 + 16.0), mid, &label, label_font, ink);
                let label_end = geo.x(lx0 + 16.0) + c.width(&label, label_font);
                draw_control(&mut c, geo, *control, value, values, mid, arrow_right, picked, *dim, label_font, label_end, yes_no);
            }
        }
    }
    // Where the row picked is in the list, under it at the left: "17 / 24".
    if counter.0 > 0 {
        let (cf, cy) = ((BODY_FACE, geo.px(23.0), 400), geo.y(879.0));
        let here = counter.0.to_string();
        let rest = format!("  /  {}", counter.1);
        c.text(geo.x(lx0), cy, &here, cf, WHITE);
        let hw = c.width(&here, cf);
        c.text(geo.x(lx0) + hw, cy, &rest, cf, DIM);
    }
    // More above or below: a thin light bar at the list's right, as long as the part shown.
    let total = content_end - top;
    if total > bottom - top + 0.5 {
        let (bx0, bx1) = (geo.x(978.0), geo.x(985.0));
        let shown = (bottom - top) / total;
        let t0 = top + (bottom - top) * (scroll / total);
        let t1 = (t0 + (bottom - top) * shown).min(bottom);
        c.rect(bx0, geo.y(t0), bx1, geo.y(t1), WHITE, 0.3, true);
    }

    // Reserve status and restart warnings before allocating the scrollable value list.
    let (hx0, hx1) = (1050.0, 1868.0);
    let room = geo.s(hx1 - hx0);
    let title_font = c.sized(&v.help_title, heading_font, room, geo.s(18.0));
    let title = c.fitted(&v.help_title, title_font, room);
    c.text(geo.x(hx0), geo.y(205.0), &title, title_font, WHITE);
    c.rect(geo.x(hx0), geo.y(235.0), geo.x(hx1), geo.y(235.0) + line_t, AMBER, 0.9, true);

    let has_values = v.options.len() > 1;
    let mut px = 23.0 * geo.text;
    let (font, step, capacity, details) = loop {
        let font = (BODY_FACE, geo.s(px).round().max(1.0) as u32, 400);
        let step = (px * 1.58).ceil();
        let capacity = (630.0 / step).floor() as usize;
        let mut details: Vec<_> = c.wrap(&v.help_text, font, room).into_iter().map(|line| (line, WHITE)).collect();
        for note in &v.notes {
            let (warn, plain) = note.split_once('\t').unwrap_or((note.as_str(), ""));
            for (text, colour) in [(warn, AMBER), (plain, DIM)] {
                details.extend(c.wrap(text, font, room).into_iter().map(|line| (line, colour)));
            }
        }
        if details.len() + if has_values { 4 } else { 0 } <= capacity || px <= 17.0 {
            break (font, step, capacity, details);
        }
        px = (px - 2.0).max(17.0);
    };
    let mut y = 266.0;
    let count = details.len().min(capacity.saturating_sub(if has_values { 2 } else { 0 }));
    #[cfg(test)]
    if std::env::var_os("TEST_CINDER_F10_LANGUAGE").is_some() {
        assert_eq!(count, details.len(), "truncated details: {}", v.help_title);
    }
    for (i, (line, colour)) in details.iter().take(count).enumerate() {
        let shown = if i + 1 == count && count < details.len() {
            c.fitted(&format!("{line} …"), font, room)
        } else { line.clone() };
        c.text(geo.x(hx0), geo.y(y), &shown, font, *colour);
        y += step;
    }
    if has_values {
        let strong = (font.0, font.1, 600);
        let focus = v.choosing.or_else(|| v.options.iter().position(|o| o.1)).unwrap_or(0).min(v.options.len() - 1);
        let width = room - geo.s(32.0);
        let mut lines = Vec::new();
        for (i, (word, current)) in v.options.iter().enumerate() {
            let font = if *current { strong } else { font };
            lines.extend(c.wrap(word, font, width).into_iter().map(|line| (i, line, font)));
        }
        let first = lines.iter().position(|p| p.0 == focus).unwrap_or(0);
        let last = lines.iter().rposition(|p| p.0 == focus).unwrap_or(first);
        let window = option_window(lines.len(), (first + last) / 2, capacity.saturating_sub(count + 1));
        c.text(geo.x(hx0), geo.y(y), &v.words.options, strong, AMBER);
        c.text_right(geo.x(hx1), geo.y(y), &format!("{} / {}", focus + 1, v.options.len()), font, DIM);
        y += step;
        for (i, shown, font) in lines.into_iter().skip(window.start).take(window.len()) {
            let current = v.options[i].1;
            let selected = v.choosing == Some(i);
            if selected || current {
                let top = geo.y(y - step * 0.48);
                let bottom = geo.y(y + step * 0.48);
                c.rect(geo.x(hx0), top, geo.x(hx1), bottom, AMBER, if selected { 0.24 } else { 0.1 }, true);
                c.rect(geo.x(hx0), top, geo.x(hx0 + 5.0), bottom, if selected { AMBER } else { DIM }, 1.0, true);
            }
            c.text(geo.x(hx0 + 20.0), geo.y(y), &shown, font, if current { AMBER } else { WHITE });
            y += step;
        }
    }
    debug_assert!(y - step * 0.5 < 916.0);

    // The foot: what the menu says, and the buttons.
    let foot_mid = geo.y(1036.0);
    let foot_px = geo.px(23.0);
    let mut right = geo.x(1884.0);
    for (word, key) in v.words.buttons.iter().rev() {
        right = foot_button(&mut c, geo, right, foot_mid, word, *key, v.pad, foot_px);
        right -= geo.s(24.0);
    }
    if let Some(note) = &v.foot_note {
        let f = (BODY_FACE, geo.px(24.0), 400);
        let beside = right - geo.x(33.0);
        let (mid, room) = if c.width(note, f) <= beside { (foot_mid, beside) } else { (geo.y(943.0), geo.s(1851.0)) };
        let note = c.fitted(note, f, room);
        c.text(geo.x(33.0), mid, &note, f, AMBER);
    }

    // Reset the tab? Over all of it.
    if v.ask_reset {
        #[cfg(test)]
        c.text_boxes.clear();
        c.rect(0.0, 0.0, w as f32, h as f32, CANVAS_TL, 1.0, true);
        let big = (HEAD_FACE, geo.px(53.0), 600);
        let mut yy = 350.0;
        for l in c.wrap(&v.words.reset_title, big, geo.s(900.0)) {
            c.text(geo.x(480.0), geo.y(yy), &l, big, WHITE);
            yy += 86.0;
        }
        let ly = yy - 86.0 + 53.0;
        c.gradient(geo.x(480.0), geo.y(ly), geo.x(1130.0), geo.y(ly) + geo.s(2.0).max(1.0), AMBER, mix_rgb(AMBER, CANVAS_TL, 0.8));
        let mut ty = ly + 45.0;
        for l in c.wrap(&v.words.reset_text, help_font, geo.s(620.0)) {
            c.text(geo.x(480.0), geo.y(ty), &l, help_font, WHITE);
            ty += 39.0;
        }
        let mut right = geo.x(1884.0);
        right = foot_button(&mut c, geo, right, foot_mid, &v.words.no, 'B', v.pad, foot_px);
        right -= geo.s(36.0);
        foot_button(&mut c, geo, right, foot_mid, &v.words.yes, 'A', v.pad, foot_px);
    }
    Some((w, h, c.finish()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amd_choices_preserve_file_indices_and_existing_overrides() {
        for key in ["reflex", "nvapi_cvv", "upscaler", "frame_generator"] {
            let def = cinder_game::settings::SETTINGS.iter().find(|def| def.key == key).unwrap();
            let mut opt = super::super::Opt { def, wanted: None, running: None, queued: None, title: None, env: None };
            assert!(opt.visible_for(false));
            assert_eq!(opt.picks_for(false).count(), def.choices.len() + 1);
            if let Some(i) = def.choices.iter().position(|c| c.text == "dlss") {
                assert!(!opt.picks_for(true).any(|p| p == Some(i)));
                let fsr = opt.picks_for(true).flatten().find(|&j| def.choices[j].text == "fsr").unwrap();
                assert!(fsr > i);
                opt.wanted = Some(i);
                assert!(opt.picks_for(true).any(|p| p == Some(i)));
            } else {
                assert!(!opt.visible_for(true));
                opt.wanted = Some(0);
                assert!(opt.visible_for(true));
            }
        }
    }

    #[test]
    fn every_setting_has_one_catalog_row_on_the_right_page() {
        let tested: Vec<_> = LAYOUT.iter().flat_map(|(_, sections)| sections.iter().flat_map(|(_, keys)| keys.iter()))
            .copied().filter(|key| !key.starts_with(['*', '+'])).collect();
        let advanced: Vec<_> = UNTESTED_TABS.iter().flat_map(|(_, keys)| keys.iter().copied()).collect();
        for def in cinder_game::settings::SETTINGS {
            let keys = if def.page == Page::Untested { &advanced } else { &tested };
            assert_eq!(keys.iter().filter(|&&k| k == def.key).count(), 1, "{}", def.key);
        }
        assert_eq!(tested.len() + advanced.len(), cinder_game::settings::SETTINGS.len());
        for (name, keys) in UNTESTED_TABS {
            assert_ne!(t(name), *name);
            assert!(!keys.is_empty());
        }
        for (key, tab) in [("shadow_soft_shadows", 1), ("rt_local_shadows", 0), ("water_quality", 3),
            ("texture_distance_hd_models", 2), ("object_detail_distance", 2), ("lighting_quality", 0),
            ("vehicle_lod_bias", 4), ("desired_fps", 5)] {
            assert!(UNTESTED_TABS[tab].1.contains(&key));
        }
    }

    #[test]
    fn display_and_picture_tabs_have_the_hdr_and_screen_effect_options() {
        let display = LAYOUT.iter().find(|(tab, _)| *tab == "look.tab.display").expect("display tab");
        let section = |title: &str| display.1.iter().find(|(t, _)| *t == title).map(|(_, keys)| *keys);
        assert_eq!(section("look.section.hdr"), Some(&["hdr", "hdr_paper_white", "hdr_peak_nits"][..]));
        let picture = LAYOUT.iter().find(|(tab, _)| *tab == "look.section.image").unwrap();
        let section = |title: &str| picture.1.iter().find(|(t, _)| *t == title).map(|(_, keys)| *keys);
        assert_eq!(section("look.section.effects"), Some(&["vignette", "film_grain", "lens_flares", "heat_haze"][..]));
        assert_eq!(section("look.section.population"), Some(&["ped_density", "traffic_density", "parked_density"][..]));
        for key in ["hdr", "hdr_paper_white", "hdr_peak_nits", "vignette", "film_grain", "lens_flares", "motion_blur",
                    "heat_haze", "ped_density", "traffic_density", "parked_density"] {
            assert!(cinder_game::settings::SETTINGS.iter().any(|s| s.key == key), "{key} is no option");
            assert!(
                LAYOUT.iter().flat_map(|(_, sections)| sections.iter()).any(|(_, keys)| keys.contains(&key)),
                "{key} has no row"
            );
        }
    }

    #[test]
    fn the_advanced_tab_has_the_weather_fix_row_and_it_is_an_option() {
        let display = LAYOUT.iter().find(|(tab, _)| *tab == "look.tab.memory").expect("advanced tab");
        let section = display.1.iter().find(|(title, _)| *title == "look.section.weather").map(|(_, keys)| *keys);
        assert_eq!(section, Some(&["weather_fix"][..]));
        assert!(cinder_game::settings::SETTINGS.iter().any(|s| s.key == "weather_fix"), "weather_fix is no option");
        // Its strings are in the catalog (every locale has every English key: `cinder_core::i18n`).
        for key in ["look.section.weather", "setting.weather_fix.label", "setting.weather_fix.about"] {
            assert_ne!(cinder_core::i18n::text(key), key, "{key} has no text");
        }
    }

    #[test]
    fn controls_tab_includes_keyboard_driving_toggle() {
        let controls = LAYOUT
            .iter()
            .find(|(tab, _)| *tab == "look.tab.controls")
            .expect("controls tab");
        assert!(
            controls
                .1
                .iter()
                .any(|(_, items)| items.contains(&"*keyboard_driving") && items.contains(&"*nitro"))
        );
    }

    fn row(label: &str, control: Control) -> Line {
        Line::Row {
            label: label.into(),
            value: "b".into(),
            values: vec!["a".into(), "b".into()],
            control,
            dim: false,
            pending: true,
        }
    }

    fn sample(ask_reset: bool) -> View {
        let lines = vec![Line::Heading("H".into()), row("one", Control::Choice), row("two", Control::Switch(true))];
        View {
            layout: ListLayout::new(&lines, 1, 0.0),
            chinese: false,
            title: "CINDER SETTINGS".into(),
            tabs: (0..7).map(|i| format!("TAB NUMBER {i}")).collect(),
            tab: 5,
            lines,
            picked: 1,
            help_title: "T".into(),
            help_text: "some help text that wraps".into(),
            options: vec![("a".into(), true), ("b".into(), false)],
            choosing: None,
            notes: vec!["note\tplain".into()],
            foot_note: Some("pending".into()),
            pad: false,
            ask_reset,
            see: 20,
            text: 1.0,
            words: Words {
                options: "Options".into(),
                buttons: [('Y', "RESET ALL"), ('X', "RESET"), ('T', "TAB"), ('A', "SELECT"), ('B', "BACK")].map(|(k, w)| (w.to_owned(), k)),
                reset_title: "RESET?".into(),
                reset_text: "text".into(),
                yes: "YES".into(),
                no: "NO".into(),
            },
        }
    }

    #[test]
    fn moving_up_from_the_bottom_moves_the_highlight_inside_the_list() {
        use crate::settings::{Opt, SETTINGS, file};
        let mut state = State {
            path: Default::default(),
            file: file::File::parse(""),
            opts: SETTINGS.iter().map(|def| Opt {
                def, wanted: None, running: None, queued: None, title: None, env: None,
            }).collect(),
            menu: Default::default(),
            manager: None,
            live: false,
            applied: false,
        };
        // Up on the first Display option wraps to the last one.
        act_on(&mut state, UP);
        let last = view(&mut state);
        assert_eq!(last.layout.bounds[last.picked].1 - last.layout.scroll, LIST_BOTTOM);
        act_on(&mut state, UP);
        let up = view(&mut state);
        assert!(up.picked < last.picked);
        assert_eq!(up.layout.scroll, last.layout.scroll);
        assert!(up.layout.bounds[up.picked].1 - up.layout.scroll < LIST_BOTTOM);

        act_on(&mut state, NEXT_PAGE);
        assert_eq!(view(&mut state).layout.scroll, 0.0);
        act_on(&mut state, PREV_PAGE);
        let back = view(&mut state);
        assert_eq!((back.picked, back.layout.scroll), (up.picked, up.layout.scroll));
    }

    #[test]
    fn scrolling_up_keeps_the_heading_with_its_first_row() {
        let mut lines = vec![row("option", Control::Choice); 24];
        lines[9] = Line::Heading("section".into());
        let bottom = ListLayout::new(&lines, 23, 0.0);
        let up = ListLayout::new(&lines, 10, bottom.scroll);
        assert_eq!(up.bounds[9].0 - up.scroll, LIST_TOP);
        let short = ListLayout::new(&lines[..3], 2, up.scroll);
        assert_eq!(short.scroll, 0.0);
    }

    #[test]
    fn long_selected_option_expands_its_highlight() {
        let mut view = sample(false);
        view.choosing = Some(0);
        for (w, h) in [(1280, 720), (1920, 1080), (3840, 2160)] {
            view.options[0].0 = "Short".into();
            let short = paint(&view, w, h).unwrap().2;
            view.options[0].0 = "Default frame generation uses the available provider for the selected graphics adapter".into();
            let pixels = paint(&view, w, h).unwrap().2;
            let rows = pixels.chunks_exact(w as usize).zip(short.chunks_exact(w as usize))
                .filter(|(a, b)| a != b).count();
            assert!(rows > (h / 25) as usize, "{w}: {rows}");
            if let Some(dir) = std::env::var_os("CINDER_MENU_TEST_PICTURES") {
                let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
                for p in pixels { ppm.extend_from_slice(&p[..3]); }
                std::fs::write(std::path::Path::new(&dir).join(format!("choice-{w}.ppm")), ppm).unwrap();
            }
        }
    }

    #[test]
    fn localized_overlay_values_and_actual_tabs() {
        use super::super::{Opt, SETTINGS, extra, file};
        const CHILD: &str = "TEST_CINDER_F10_LANGUAGE";
        let Ok(lang) = std::env::var(CHILD) else {
            for lang in ["zh-CN", "en"] {
                assert!(std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["localized_overlay_values_and_actual_tabs", "--nocapture"])
                    .env(CHILD, lang).status().unwrap().success());
            }
            return;
        };
        cinder_core::i18n::set_language(Some(&lang));
        let mut s = State {
            path: std::env::temp_dir().join("f10-offline/settings.ini"),
            file: file::File::parse(""),
            opts: SETTINGS.iter().map(|def| Opt {
                def, wanted: None, running: None, queued: None, title: None, env: None,
            }).collect(),
            menu: Default::default(), manager: None, live: true, applied: false,
        };
        let check = |text: &str| {
            assert!(!text.contains("LARP") && !text.contains("VODKA"), "{text}");
            if lang == "zh-CN" {
                for ch in text.chars().filter(|c| !c.is_ascii()) {
                    assert!(cinder_gpu::overlay::ZH_GLYPHS.contains(ch), "missing {ch} in {text}");
                }
                for token in text.split(|c: char| !c.is_ascii_alphabetic()) {
                    assert!(!matches!(token.to_ascii_lowercase().as_str(),
                        "on" | "off" | "enabled" | "disabled" | "default" | "title" | "none" | "auto" |
                        "high" | "low" | "medium" | "ultra" | "quality" | "performance" | "balanced" |
                        "native" | "custom" | "restart" | "press" | "unbound" | "cancel" | "active" |
                        "navigate" | "adjust" | "toggle" | "close" | "reset" | "apply" | "search" |
                        "the" | "this" | "when" | "only" | "resources" | "startup" | "change"), "{text}");
                }
            }
        };
        if lang == "zh-CN" {
            menu::check_chinese_controls();
            for raw in [
                "enabled (awaiting GPU probe)", "off (default)", "off or unavailable",
                "inactive: BAR1 only 128 MiB (needs > 256 MiB)", "active: NVAPI CVV (512 MiB BAR1)",
                "active", "off", "on from the next start", "not for this game build (1.0.2.1 only)",
                "Streamline: not in (see the log).",
                "DLSS-G through Streamline: 4x (shown 3x). Built-in MFG Unlocker active (Ada gate patched, up to 4x).",
                "DLSS-G through Streamline: 2x asked, but no generated frame is shown (the generator did not start).",
                "OptiScaler: frames made by XeSS from DLSS-G's inputs, 2x set in OptiScaler.ini (Insert: its menu).",
                "OptiScaler: generates by itself (FGInput=fsr); keep this setting off.",
                "XeSS-FG 4x → 2x (XeLL)",
            ] {
                let localized = super::super::zh::status(raw.to_owned());
                assert!(!localized.is_ascii(), "{raw}");
                check(&localized);
            }
        }
        for opt in &s.opts {
            check(&file::when_localized(opt.def.when));
            check(&opt.display_text(None));
            for (i, choice) in opt.def.choices.iter().enumerate() {
                check(&opt.display_text(Some(i)));
                check(&opt.fixed_text(choice.text));
            }
        }
        for start in extra::STARTS {
            for &(_, name) in start.values { check(extra::name(name)); }
        }
        menu::check_classic_layout(&mut s);
        let tabs = tabs(&s);
        s.menu.look.row.resize(tabs.len(), 0);
        let mut checked = 0;
        let mut measure = Canvas::new(64, 64, lang == "zh-CN").unwrap();
        for (tab, page) in tabs.iter().enumerate() {
            s.menu.look.tab = tab;
            for row in 0..rows(page).len() {
                s.menu.look.row[tab] = row;
                let mut v = view(&mut s);
                for text in [&v.title, &v.help_title, &v.help_text, &v.words.reset_title, &v.words.reset_text,
                    &v.words.options, &v.words.yes, &v.words.no].into_iter().chain(&v.tabs).chain(&v.notes)
                    .chain(v.options.iter().map(|o| &o.0)).chain(v.words.buttons.iter().map(|b| &b.0)) {
                    check(text);
                }
                let (top, bottom) = v.layout.bounds[v.picked];
                assert!(top - v.layout.scroll >= LIST_TOP - 0.5 && bottom - v.layout.scroll <= LIST_BOTTOM + 0.5);
                if row == 0 {
                    for line in &v.lines {
                        match line {
                            Line::Heading(name) => check(name),
                            Line::Row { label, value, values, .. } => {
                                check(label);
                                check(value);
                                for word in values { check(word); }
                                for k in [2.0 / 3.0, 1.0, 4.0 / 3.0, 2.0] {
                                    let font = (BODY_FACE, (22.0_f32 * k).round() as u32, 400);
                                    let font = measure.sized(label, font, 465.0 * k, 18.0 * k);
                                    let width = measure.width(label, font);
                                    assert!(width <= 465.0 * k, "label {label}");
                                    let count = format!("{}  /  {}", values.len(), values.len());
                                    let counter = if values.len() > 1 { measure.width(&count, font) + 26.0 * k } else { 0.0 };
                                    let room = (855.0 - 49.0 - 20.0) * k - width - counter;
                                    for value in values.iter().chain([value]) {
                                        let f = measure.sized(value, font, room, 17.0 * k);
                                        assert!(measure.width(value, f) <= room, "{label} / {value}, room {room}");
                                    }
                                }
                            }
                        }
                    }
                }
                checked += 1;
                let sample = tab == 1 && row == 1;
                let all_tabs = row == 0 && std::env::var_os("CINDER_MENU_TEST_PICTURES").is_some();
                if sample || all_tabs {
                    for (w, h) in [(1280, 800), (1920, 1080), (2560, 1440), (3840, 2160)] {
                        let (_, _, pixels) = paint(&v, w, h).unwrap();
                        assert_eq!(pixels.len(), (w * h) as usize);
                        if let Some(dir) = std::env::var_os("CINDER_MENU_TEST_PICTURES") {
                            let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
                            for p in pixels { ppm.extend_from_slice(&p[..3]); }
                            std::fs::write(std::path::Path::new(&dir).join(format!("menu-{lang}-{w}-{tab}-{row}.ppm")), ppm).unwrap();
                            if sample {
                                v.ask_reset = true;
                                let (_, _, pixels) = paint(&v, w, h).unwrap();
                                v.ask_reset = false;
                                let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
                                for p in pixels { ppm.extend_from_slice(&p[..3]); }
                                std::fs::write(std::path::Path::new(&dir).join(format!("reset-{lang}-{w}.ppm")), ppm).unwrap();
                            }
                        }
                    }
                }
            }
        }
        assert!(checked >= 128);
        println!("F10 {lang}: {checked} rows, {} tabs", tabs.len());
    }

    #[test]
    fn cinder_bilingual_glyphs_and_layout() {
        let en = include_str!("../../../../locales/en.json");
        let zh = include_str!("../../../../locales/zh-CN.json");
        for locale in [en, zh] {
            for def in cinder_game::settings::SETTINGS {
                for field in ["label", "about"] {
                    let key = format!("\"setting.{}.{field}\": \"", def.key);
                    let value = locale.split_once(&key).unwrap_or_else(|| panic!("missing {key}")).1.split('"').next().unwrap();
                    assert!(!value.is_empty() && !value.contains("LARP") && !value.contains("VODKA"), "{key}");
                }
            }
        }
        let mut c = Canvas::new(1024, 64, true).unwrap();
        let chars: std::collections::BTreeSet<_> = cinder_gpu::overlay::ZH_GLYPHS.chars().collect();
        for source in [zh, include_str!("zh.rs"), include_str!("menu.rs"), include_str!("file.rs"),
            include_str!("share.rs"), include_str!("recommend.rs"), include_str!("../settings.rs"),
            include_str!("look.rs").split("mod tests {").next().unwrap(),
            include_str!("extra.rs"), include_str!("world.rs")] {
            for ch in source.chars().filter(|c| !c.is_ascii()) {
                assert!(chars.contains(&ch), "missing {ch} in embedded glyph table");
            }
        }
        println!("F9/F10 zh-CN: {} embedded glyphs", chars.len());
        assert!(chars.len() > 300);
        let units: Vec<_> = chars.into_iter().map(|ch| ch as u16).collect();
        for weight in [400, 600] {
            let font = c.font((BODY_FACE, 24, weight));
            let mut glyphs = vec![0xffff; units.len()];
            // SAFETY: the DC belongs to this test; input/output buffers are equally sized.
            unsafe {
                SelectObject(c.dc, font);
                assert_eq!(GetGlyphIndicesW(c.dc, units.as_ptr(), units.len() as i32, glyphs.as_mut_ptr(), 1), units.len() as u32);
            }
            for (unit, glyph) in units.iter().zip(glyphs) {
                assert!(!matches!(glyph, 0 | 0xffff), "missing U+{unit:04X}");
            }
        }
        for i in 0..100 {
            let window = option_window(100, i, 8);
            assert!(window.contains(&i) && window.len() == 8 && window.end <= 100);
        }
        for (w, h) in [(1280, 800), (1920, 1080), (2560, 1440), (3840, 2160)] {
            for chinese in [true, false] {
                c.chinese = chinese;
                let mut v = sample(false);
                v.chinese = chinese;
                v.text = 1.4;
                v.pad = chinese;
                v.help_text = if chinese { "选择超分模式后，重启游戏以应用尚未生效的设置。".repeat(5) }
                    else { format!("{} {}", "Adaptive rendering and presentation. ".repeat(5), "X".repeat(80)) };
                v.options = (0..48).map(|i| (format!("Mode {i}"), i == 0)).collect();
                v.choosing = Some(47);
                v.notes = vec!["Restart\t2560 × 1440".into()];
                let font = (BODY_FACE, h / 36, 400);
                let room = w as f32 * 0.4;
                let lines = c.wrap(&v.help_text, font, room);
                assert!(lines.len() > 1 && lines.iter().all(|line| c.width(line, font) <= room));
                let (_, _, pixels) = paint(&v, w, h).unwrap();
                assert_eq!(pixels.len(), (w * h) as usize);
                if let Some(dir) = std::env::var_os("CINDER_MENU_TEST_PICTURES") {
                    let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
                    for p in pixels { ppm.extend_from_slice(&p[..3]); }
                    std::fs::write(std::path::Path::new(&dir).join(format!("cinder-{w}-{chinese}.ppm")), ppm).unwrap();
                }
            }
        }
    }

    #[test]
    fn paints() {
        for ask in [false, true] {
            let (w, h, px) = paint(&sample(ask), 1280, 720).expect("painted");
            assert_eq!(px.len(), (w * h) as usize);
            assert!(px.iter().any(|p| p[3] == 255));
        }
        // The background is see-through.
        let (_, _, px) = paint(&sample(false), 1280, 720).unwrap();
        assert!(px.iter().any(|p| p[3] == 204));
    }

    #[test]
    fn the_tab_shown_is_solid_on_a_see_through_background() {
        let mut v = sample(false);
        (v.tab, v.see) = (0, 80);
        let (w, _, px) = paint(&v, 1920, 1080).expect("painted");
        // Inside the first tab, left of its name.
        assert_eq!(px[(80 * w + 84) as usize], [255; 4]);
    }

    /// A sample picture, or a localized catalog page in an isolated test process.
    #[test]
    #[ignore = "writes a picture; run with CINDER_MENU_SHOT"]
    fn look_picture() {
        let Some(path) = std::env::var_os("CINDER_MENU_SHOT") else { return };
        let page = std::env::var("CINDER_MENU_TEST_PAGE").ok();
        let picture = if let Some(page) = page {
            cinder_core::i18n::initialize(None);
            let mut s = State {
                path: Default::default(),
                file: super::super::file::File::parse(""),
                opts: cinder_game::settings::SETTINGS.iter().map(|def| super::super::Opt {
                    def, wanted: None, running: None, queued: None, title: None, env: None,
                }).collect(),
                menu: menu::Menu::default(),
                manager: None,
                live: false,
                applied: false,
            };
            let tab = page.parse::<usize>().unwrap();
            assert!(tab < tabs(&s).len() - 1);
            s.menu.look.tab = tab;
            s.menu.look.row = vec![0; tabs(&s).len()];
            if tab == 1 { s.menu.look.row[tab] = 4; }
            s.menu.look.pad = cinder_core::i18n::language() == "zh-CN";
            view(&mut s)
        } else {
            sample(false)
        };
        let (w, h, px) = paint(&picture, 1920, 1080).unwrap();
        let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
        for p in px {
            ppm.extend_from_slice(&p[..3]);
        }
        std::fs::write(path, ppm).unwrap();
    }
}

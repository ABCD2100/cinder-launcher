//! `cinder_shader::sources` (part of what identifies the translator, and so
//! of every kept translation's key) holds every source of the crate but the
//! data entries of the rules by hash and the files only tests compile, each
//! exactly once.
//!
//! Here, not in `src/`: `lib.rs` is among the sources, and a test added to
//! it would change the key of every kept translation.

use std::path::{Path, PathBuf};

/// What a file of data entries begins with (`emit/by_hash/`, and
/// `emit/sites/table.rs`): each program's key takes its own entries, not
/// the translator's.
const DATA_ENTRIES: &str = "// The entries of ";

/// Whether `name` (relative to `src`, `/`-separated) is a module its parent
/// declares only for tests: `#[cfg(test)]` on the line before `mod <stem>;`.
/// Such a file is never compiled into the translator, so editing it must not
/// change every kept translation's key. Nothing else is exempt: a file the
/// translator compiles, `#[cfg(test)]` blocks inside it included, stays listed.
fn test_only(src: &Path, name: &str) -> bool {
    let path = Path::new(name);
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { return false };
    let dir = path.parent().unwrap_or(Path::new(""));
    // The parent module: `dir/mod.rs`, or `dir.rs` beside the folder, or
    // `lib.rs` for a file at the top.
    let parents = if dir.as_os_str().is_empty() {
        vec![src.join("lib.rs")]
    } else {
        vec![src.join(dir).join("mod.rs"), src.join(dir.with_extension("rs"))]
    };
    let decl = format!("#[cfg(test)]\nmod {stem};");
    parents
        .iter()
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .any(|t| t.replace("\r\n", "\n").lines().map(str::trim).collect::<Vec<_>>().join("\n").contains(&decl))
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

const SCOPED: &[&str] = &[
    "emit/alike.rs",
    "emit/bitcode/pairs.rs",
    "emit/counted.rs",
    "emit/intersect.rs",
    "emit/lower/perm.rs",
    "emit/own_bits.rs",
    "emit/rayquery.rs",
    "emit/sites/plan.rs",
];
const AUX: &[&str] = &[
    "emit/buffer_tests.rs",
    "emit/lower_tests.rs",
    "emit/gi_reflect_tests.rs",
    "emit/host.rs",
    "emit/rect.rs",
    "emit/validator.rs",
    "ir/tests.rs",
];

#[test]
fn sources_holds_every_source_but_the_data_entries_once() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    files.sort();
    let core = cinder_shader::sources();
    let scoped = cinder_shader::scoped_sources();
    let aux = cinder_shader::aux_sources();
    let mut code = 0;
    let mut missing = Vec::new();
    for path in &files {
        let text = std::fs::read_to_string(path).unwrap();
        let name = path
            .strip_prefix(&src)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let in_core = core.iter().any(|s| *s == text);
        let in_scoped = scoped.iter().any(|s| *s == text);
        let in_aux = aux.iter().any(|s| *s == text);
        if text.starts_with(DATA_ENTRIES) {
            assert!(
                name.starts_with("emit/by_hash/") || name == "emit/sites/table.rs",
                "{name}: data entries outside `emit/by_hash/` and `emit/sites/table.rs`"
            );
            assert!(
                !in_core && !in_scoped && !in_aux,
                "{name}: data entries are not the translator's sources"
            );
        } else {
            // A module only tests compile (`#[cfg(test)] mod x;`) is never in
            // the key, but it is still listed explicitly in `aux_sources` (the
            // `AUX` allowlist below): a heuristic exemption could hide a file
            // the translator compiles too (#3099 review).
            if test_only(&src, &name) {
                assert!(
                    !in_core && !in_scoped,
                    "{name}: only tests compile it; it is not the translator's source"
                );
            }
            code += 1;
            let count = usize::from(in_core) + usize::from(in_scoped) + usize::from(in_aux);
            assert!(
                count <= 1,
                "{name}: listed across multiple source buckets ({in_core}/{in_scoped}/{in_aux})"
            );
            if count == 0 {
                missing.push(name.clone());
            }
            if SCOPED.contains(&name.as_str()) {
                assert!(in_scoped, "{name}: expected in `scoped_sources`");
            } else if AUX.contains(&name.as_str()) {
                assert!(in_aux, "{name}: expected in `aux_sources`");
            } else {
                assert!(in_core, "{name}: expected in core `sources`");
            }
        }
    }
    assert!(
        missing.is_empty(),
        "sources not in `cinder_shader::{{sources,scoped_sources,aux_sources}}`: {missing:?}"
    );
    assert_eq!(
        code,
        core.len() + scoped.len() + aux.len(),
        "`cinder_shader` source lists hold an entry twice"
    );
}

#[test]
fn core_reaches_scoped_only_at_known_sites() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    files.sort();

    let mut actual_refs: Vec<(String, String)> = Vec::new();
    for path in &files {
        let name = path
            .strip_prefix(&src)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if SCOPED.contains(&name.as_str())
            || AUX.contains(&name.as_str())
            || name.starts_with("emit/by_hash/")
            || name == "emit/sites/table.rs"
        {
            continue;
        }
        let text = std::fs::read_to_string(path).unwrap();
        for raw_line in text.lines() {
            let trimmed = raw_line.trim();
            if trimmed.starts_with("//") {
                continue;
            }
            if trimmed.contains("own_bits::")
                || trimmed.contains("alike::")
                || trimmed.contains("rayquery::")
                || trimmed.contains("self.synthetic(")
                || trimmed.contains("counted::")
                || trimmed.contains(".bvh(")
                || trimmed.contains("self.indexed_read(")
                || trimmed.contains("self.perm_constant(")
                || trimmed.contains("self.perm_dynamic(")
                || trimmed.contains(".pair_lanes(")
                || trimmed.contains("dx_code(")
                || trimmed.contains("mod plan;")
                || trimmed.contains("plan::")
            {
                actual_refs.push((name.clone(), trimmed.to_owned()));
            }
        }
    }

    let expected_refs: Vec<(String, String)> = vec![
        ("emit/lower.rs", "alike: Option<super::alike::Alike>,"),
        ("emit/lower.rs", "own_bits: super::own_bits::OwnBits,"),
        ("emit/lower.rs", "ray_queries: HashMap<u32, rayquery::OpenQuery>,"),
        ("emit/lower.rs", "return super::alike::find(p, st, &res.waterfall.reads)?.branches_around(p, st, needs);"),
        ("emit/lower.rs", "let mut alike: Option<super::alike::Alike> = None;"),
        ("emit/lower.rs", "alike = super::alike::find(p, x.st, &x.res.waterfall.reads);"),
        ("emit/lower.rs", "let own_bits: super::own_bits::OwnBits = match &exchange {"),
        ("emit/lower.rs", "super::own_bits::find(p, x.st)"),
        ("emit/lower.rs", "&& counted.get_or_insert_with(|| super::counted::Counted::new(p)).passes(b, back).is_none();"),
        ("emit/lower.rs", "self.s.pair_lanes(MEETING_MODE).map_err(|w| unsupported(0, w))?;"),
        ("emit/lower.rs", "self.spanned(inst, live, |l| l.bvh(inst, b, i)).map_err(|why| unsupported(offset, why))?;"),
        ("emit/lower.rs", "return self.synthetic(inst, b, i, s).map_err(|why| unsupported(offset, why));"),
        ("emit/lower.rs", ".bvh(inst, b, i)"),
        ("emit/lower.rs", "self.indexed_read(c, m0, regs)"),
        ("emit/lower.rs", "Ok(x) => self.perm_constant(a, b, x),"),
        ("emit/lower.rs", "Err(sv) => self.perm_dynamic(a, b, sv),"),
        ("emit/shader.rs", "self.m.pair_lanes(counter)?;"),
        ("emit/sites.rs", "mod plan;"),
        ("emit/sites.rs", "pub(crate) use plan::note;"),
        ("emit/sites.rs", "plan::substituted(c, native, p)"),
    ]
    .into_iter()
    .map(|(f, s)| (f.to_owned(), s.to_owned()))
    .collect();
    assert_eq!(
        actual_refs, expected_refs,
        "core references to scoped subsystems changed; audit cache keys!"
    );

    let extract_exports = |rel: &str| -> Vec<String> {
        let text = std::fs::read_to_string(src.join(rel)).unwrap();
        let mut items = Vec::new();
        let mut prev_cfg_test = false;
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed == "#[cfg(test)]" {
                prev_cfg_test = true;
                continue;
            }
            if trimmed.starts_with("mod tests") {
                break;
            }
            let exported = trimmed
                .strip_prefix("pub(super) ")
                .or_else(|| trimmed.strip_prefix("pub(crate) "))
                .or_else(|| trimmed.strip_prefix("pub "));
            if let Some(rest) = exported {
                let is_item = rest.starts_with("fn ")
                    || rest.starts_with("struct ")
                    || rest.starts_with("enum ")
                    || rest.starts_with("static ")
                    || rest.starts_with("const ")
                    || rest.starts_with("type ");
                if is_item {
                    if prev_cfg_test {
                        prev_cfg_test = false;
                        continue;
                    }
                    let sig = rest
                        .split(['{', '('])
                        .next()
                        .unwrap()
                        .trim()
                        .to_owned();
                    items.push(sig);
                } else {
                    prev_cfg_test = false;
                }
            } else if !trimmed.starts_with("//") && !trimmed.is_empty() {
                prev_cfg_test = false;
            }
        }
        items
    };

    assert_eq!(
        extract_exports("emit/alike.rs"),
        vec!["struct Alike", "fn holds", "fn branches_around", "fn find"]
    );
    assert_eq!(
        extract_exports("emit/own_bits.rs"),
        vec!["struct OwnBits", "fn find"]
    );
    assert_eq!(
        extract_exports("emit/rayquery.rs"),
        vec!["struct OpenQuery", "fn synthetic"]
    );
    assert_eq!(
        extract_exports("emit/sites/plan.rs"),
        vec!["fn substituted", "fn note"]
    );
    assert_eq!(
        extract_exports("emit/bitcode/pairs.rs"),
        vec!["fn dx_code", "fn pair_lanes"]
    );
    assert_eq!(
        extract_exports("emit/intersect.rs"),
        vec!["fn bvh"]
    );
    assert_eq!(
        extract_exports("emit/lower/perm.rs"),
        vec!["fn perm_constant", "fn perm_dynamic", "fn indexed_read"]
    );
    assert_eq!(
        extract_exports("emit/counted.rs"),
        vec!["struct Counted<'a>", "fn new", "fn passes"]
    );
}

/// Only a module its parent declares with `#[cfg(test)]` is exempt: the
/// buffer tests are; a module the translator compiles is not, even one that
/// holds `#[cfg(test)]` blocks of its own (`emit/lower.rs`).
#[test]
fn only_modules_declared_for_tests_are_left_out() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    assert!(test_only(&src, "emit/buffer_tests.rs"));
    assert!(test_only(&src, "emit/lower_tests.rs"));
    for name in ["emit/lower.rs", "emit/mod.rs", "lib.rs", "emit/bitcode/opt.rs"] {
        assert!(!test_only(&src, name), "{name}");
    }
    let sources = cinder_shader::sources();
    let tests = std::fs::read_to_string(src.join("emit/buffer_tests.rs")).unwrap();
    assert!(!sources.iter().any(|s| *s == tests), "buffer tests in the translator's key");
}

/// Guards for the shader cache's key (`cinder-gpu` `shader_cache`): a translator file or
/// switch left out of it serves translations made without the change. Adapted from
/// MrEikka/jaxe v2026.12.18.5 (`key_sources.rs`, `switches_tests`; GPL-3.0-or-later).
#[cfg(test)]
mod key_tests {
    use std::collections::BTreeMap;
    use super::{Path, rust_files};

    // Cinder keys sources globally or per program. The source inventory test
    // above also checks the separate test/auxiliary allowlist and duplicates.
    #[test]
    fn every_translator_file_is_keyed() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        rust_files(&src, &mut files);
        let mut missing = Vec::new();
        for file in files {
            let name = file.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
            let text = std::fs::read_to_string(&file).unwrap();
            if super::AUX.contains(&name.as_str())
                || (text.starts_with(super::DATA_ENTRIES)
                    && (name.starts_with("emit/by_hash/") || name == "emit/sites/table.rs"))
            {
                continue;
            }
            if !cinder_shader::sources().contains(&text.as_str())
                && !cinder_shader::scoped_sources().contains(&text.as_str())
            {
                missing.push(name);
            }
        }
        assert!(missing.is_empty(), "translator files not in the cache key: {missing:?}");
    }

    /// Switches the translator reads whose effective value `cinder-gpu`'s `shader_cache`
    /// keys itself (they depend on the host as well as on the environment).
    const KEYED_BY_THE_CACHE: &[&str] = &["CINDER_HOST_FLOAT", "CINDER_NO_LIVE_QUADS"];

    /// Switches the translator reads that change no translation: audits, the
    /// validator, the test device, and test output folders.
    const NOT_TRANSLATION: &[&str] = &[
        "CINDER_D3D12_DEBUG",
        "CINDER_DXIL",
        "CINDER_TEST_GBV",
        "CINDER_WARP",
    ];

    /// Every `"CINDER_..."` string in the translator's sources, with how often it is written.
    fn named() -> BTreeMap<String, usize> {
        let mut names = BTreeMap::new();
        let mut files = Vec::new();
        rust_files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        // This override is read by the GPU host before configuring the translator.
        files.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../cinder-gpu/src/host.rs"));
        for path in files {
            let host = path.ends_with("cinder-gpu/src/host.rs");
            let text = std::fs::read_to_string(&path).unwrap();
            for (at, _) in text.match_indices("\"CINDER_") {
                let rest = &text[at + 1..];
                let len = rest
                    .find(|c: char| !(c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'))
                    .unwrap_or(rest.len());
                if host && &rest[..len] != "CINDER_HOST_WAVE" {
                    continue;
                }
                if len > "CINDER_".len() && rest[len..].starts_with('"') {
                    *names.entry(rest[..len].to_owned()).or_insert(0) += 1;
                }
            }
        }
        names
    }

    #[test]
    fn switches_are_what_the_translator_reads() {
        let named = named();
        let unkeyed: Vec<_> = named
            .keys()
            .map(String::as_str)
            .filter(|n| {
                !cinder_shader::SWITCHES.contains(n)
                    && !KEYED_BY_THE_CACHE.contains(n)
                    && !NOT_TRANSLATION.contains(n)
            })
            .collect();
        assert!(
            unkeyed.is_empty(),
            "switches the translator reads, not in SWITCHES: {unkeyed:?}"
        );
        // Written once: only in SWITCHES itself, so nothing reads it.
        let unread: Vec<_> = cinder_shader::SWITCHES
            .iter()
            .filter(|n| named.get(**n).copied().unwrap_or(0) < 2)
            .collect();
        assert!(
            unread.is_empty(),
            "SWITCHES entries nothing reads: {unread:?}"
        );
    }
}

//! Raw heap views may start up to twelve bytes before the guest address.
//! Check every use, including loads nested inside another load's address
//! or a store's value (Jaxe #1055). Other buffer helpers shift separately.

fn argument(s: &str) -> (&str, &str) {
    let mut depth = 1;
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => continue,
        }
        if depth == 0 {
            return (&s[..i], &s[i + 1..]);
        }
    }
    panic!("unclosed heap view")
}

fn check(source: &str) -> (usize, Vec<String>) {
    let source: String = source
        .lines()
        .flat_map(|l| l.split("//").next().unwrap().split_whitespace())
        .collect();
    let mut count = 0;
    let mut missing = Vec::new();
    for (at, _) in source.match_indices("heap_") {
        let Some(args) = ["srv_raw(", "uav_raw(", "srv_raw_nu(", "uav_raw_nu("]
            .into_iter()
            .find_map(|prefix| source[at + 5..].strip_prefix(prefix))
        else {
            continue;
        };
        let (slot, tail) = argument(args);
        if slot.starts_with("uint") && tail.starts_with('{') {
            continue;
        } // helper declaration
        let slot = slot
            .strip_prefix("NonUniformResourceIndex(")
            .map_or(slot, |s| argument(s).0);
        let mut inspect = |pos: usize, call: &str| {
            count += 1;
            let offset = call.split_once('(').unwrap().1;
            let shift = slot.replacen("s_", "sh_", 1);
            let own = offset.starts_with(&format!("shifted({slot},"))
                || offset.starts_with(&format!("shifted_by({shift},"));
            // Some generated loads copy the slot into a local immediately before use.
            let copied = offset
                .strip_prefix("shifted(")
                .and_then(|s| s.split_once(','))
                .is_some_and(|(name, _)| {
                    source[..pos]
                        .rsplit(';')
                        .nth(1)
                        .is_some_and(|s| s.ends_with(&format!("uint{name}={slot}")))
                });
            if !own && !copied {
                missing.push(slot.to_owned());
            }
        };
        if tail.starts_with('.') {
            inspect(at, tail);
        } else {
            let declaration = source[..at]
                .strip_suffix('=')
                .expect("expected a named raw view");
            let (_, name) = declaration
                .rsplit_once("ByteAddressBuffer")
                .expect("raw view declaration");
            for (pos, _) in source.match_indices(&format!("{name}.")) {
                inspect(pos, &source[pos + name.len()..]);
            }
        }
    }
    (count, missing)
}

#[test]
fn catches_nested_missing_or_wrong_shifts() {
    assert_eq!(
        check("heap_srv_raw(uintSlot).Load(4);"),
        (1, vec!["uintSlot".into()])
    );
    assert_eq!(
        check(
            "ByteAddressBuffer v = heap_srv_raw_nu(slot); uint alias = slot; v.Load(shifted(alias, 4));"
        ),
        (1, vec![])
    );
    assert_eq!(
        check(
            "ByteAddressBuffer v = heap_srv_raw_nu(slot); uint alias = other; v.Load(shifted(alias, 4));"
        ),
        (1, vec!["slot".into()])
    );
    assert_eq!(
        check("heap_srv_raw(a).Load(shifted(a, heap_srv_raw(b).Load(0)));"),
        (2, vec!["b".into()])
    );
    assert_eq!(
        check("ByteAddressBuffer v = heap_srv_raw(s_b); v.Load(shifted(s_a, 0));"),
        (1, vec!["s_b".into()])
    );
    assert_eq!(
        check("heap_uav_raw(s_a).Store(shifted_by(sh_a, 4), 0);"),
        (1, vec![])
    );
}

#[test]
fn every_raw_heap_access_uses_its_own_shift() {
    let mut total = 0;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders");
    for entry in ["replace", "amd"]
        .into_iter()
        .flat_map(|dir| std::fs::read_dir(root.join(dir)).unwrap())
    {
        let path = entry.unwrap().path();
        if !matches!(
            path.extension().and_then(|x| x.to_str()),
            Some("hlsl" | "hlsli")
        ) {
            continue;
        }
        let (count, missing) = check(&std::fs::read_to_string(&path).unwrap());
        assert!(missing.is_empty(), "{}: {missing:?}", path.display());
        total += count;
    }
    eprintln!("{total} raw heap accesses");
    assert!(total > 1000);
}

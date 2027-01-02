// Regression checks for the replacement pack (LarpCity #1674, #1725, #1675, #1723).
/// In six lighting programs every loop over a ray's candidates ends within 65,535 of them,
/// whatever the structure holds: a longer one outlasts the time the driver gives a dispatch.
#[test]
fn every_candidate_loop_of_six_lighting_programs_has_an_end() {
    for (hash, loops, source) in [
        ("3592426e3e9142d8", 8, include_str!("../../../shaders/replace/3592426e3e9142d8.compute.hlsl")),
        ("36f04a4ed0ad1d9b", 4, include_str!("../../../shaders/replace/36f04a4ed0ad1d9b.compute.hlsl")),
        ("3d121c93c7f9a057", 2, include_str!("../../../shaders/replace/3d121c93c7f9a057.compute.hlsl")),
        ("a74a0746279f960d", 3, include_str!("../../../shaders/replace/a74a0746279f960d.compute.hlsl")),
        ("aeb93e0888250bd3", 3, include_str!("../../../shaders/replace/aeb93e0888250bd3.compute.hlsl")),
        ("b58eb3ca6ee46427", 8, include_str!("../../../shaders/replace/b58eb3ca6ee46427.compute.hlsl")),
    ] {
        let lines: Vec<&str> = source.lines().map(str::trim).collect();
        let steps = lines.iter().enumerate().filter(|(_, l)| !l.starts_with("//") && l.contains(".Proceed()"));
        let mut found = 0;
        for (at, step) in steps {
            found += 1;
            let query = step.split_once(".Proceed()").unwrap().0.rsplit(' ').next().unwrap();
            // The loop counts the candidate, tests the count, and on its end stops the query and leaves.
            let counted = lines[at..]
                .iter()
                .position(|l| l.split_once(" = ").is_some_and(|(n, sum)| n.ends_with("_count") && sum == format!("{n} + 1u;")))
                .map(|i| at + i)
                .expect("the loop's count");
            let count = lines[counted].split_once(" = ").unwrap().0;
            let ends = [format!("if ({count} > 65534u)"), format!("if (!({count} < 65535u))")];
            assert!(ends.iter().any(|e| e == lines[counted + 1]), "{hash}, {query}: {}", lines[counted + 1]);
            let block: Vec<&str> = lines[counted + 2..].iter().copied().take_while(|l| *l != "}").collect();
            assert!(block.contains(&format!("{query}.Abort();").as_str()), "{hash}, {query}: {block:?}");
            assert_eq!(block.last(), Some(&"break;"), "{hash}, {query}");
            // Where the title has a mark for a walk that was stopped, the end leaves it.
            let mark = count.replace("_count", "_cap");
            if source.contains(&format!("uint {mark} = 0u;")) {
                assert!(block.contains(&format!("{mark} = 4294967295u;").as_str()), "{hash}, {query}: {block:?}");
            }
        }
        assert_eq!(found, loops, "{hash}");
    }
}

/// The two ray programs that read the triangle they hit take the buffers from descriptor words
/// of the hit geometry's record. Two rays of a wave hit different geometry, so every use of such
/// a slot is marked as different in each lane: unmarked, the driver may read one lane's buffer
/// for the whole wave.
#[test]
fn slots_read_from_a_hit_geometrys_record_are_marked_per_lane() {
    for (hash, source) in [
        ("08e50a381bf0a55d", include_str!("../../../shaders/replace/08e50a381bf0a55d.compute.hlsl")),
        ("0fa0a1fcb90a8d21", include_str!("../../../shaders/replace/0fa0a1fcb90a8d21.compute.hlsl")),
    ] {
        let defined: Vec<(&str, &str)> = source
            .lines()
            .filter_map(|l| l.trim().strip_prefix("uint ")?.strip_suffix(';')?.split_once(" = "))
            .collect();
        // A word of title memory, held to the slots a title has; a list's own word is not.
        let from_title = |word: &str| defined.iter().any(|&(n, e)| n == word && e.contains(", TITLE_LIMIT)"));
        let slots: Vec<&str> = defined
            .iter()
            .filter(|(_, e)| {
                e.strip_prefix("min(").and_then(|e| e.strip_suffix(", NULL_SLOT)")).is_some_and(from_title)
            })
            .map(|&(n, _)| n)
            .collect();
        assert_eq!(slots.len(), 5, "{hash}: {slots:?}");
        for slot in slots {
            let marked = source.matches(&format!("heap_ByteAddressBuffer(NonUniformResourceIndex({slot}))")).count();
            assert!(marked > 0, "{hash}: {slot} is not used");
            let bare = source.matches(&format!("heap_ByteAddressBuffer({slot})")).count();
            assert_eq!(bare, 0, "{hash}: {slot} without its mark");
        }
    }
}

/// dxc joins the same marked index of two branches into one, and the handle made of that has
/// lost the mark. The two programs where it did take such a view once, ahead of the branches.
#[test]
fn a_view_read_in_several_branches_is_taken_from_the_heap_once() {
    let normals = include_str!("../../../shaders/replace/caf96a3229145fa6.compute.hlsl");
    assert_eq!(normals.matches("min(min((_7778 >> 5u), TITLE_LIMIT), NULL_SLOT)").count(), 1);
    assert_eq!(normals.matches("heap_srv_raw_nu(_7778_slot)").count(), 1);
    assert_eq!(normals.matches("_7778_view.Load<uint>(").count(), 8);
    let decals = include_str!("../../../shaders/replace/c4183d3cbee28e8e.compute.hlsl");
    assert_eq!(decals.matches("decal_texture(m16)").count(), 1);
    assert_eq!(decals.matches("decal_sample(masks, ").count(), 3);
}

#[test]
fn every_inline_trace_validates_both_mask_and_geometry() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
    let mut traces = 0;
    for file in std::fs::read_dir(dir).unwrap() {
        let path = file.unwrap().path();
        if !matches!(path.extension().and_then(|s| s.to_str()), Some("hlsl" | "hlsli")) {
            continue;
        }
        let source = std::fs::read_to_string(&path).unwrap();
        for line in source.lines().map(str::trim).filter(|s| !s.starts_with("//") && s.contains(".TraceRayInline(")) {
            traces += 1;
            assert!(source.contains("#include \"sound_rays.hlsli\""), "{path:?}");
            let (mask, ray) = line.split_once("), sound_ray(").expect("trace must sanitize the ray");
            let name = ray.strip_suffix("));").unwrap();
            assert!(mask.contains(", sound_mask(") && mask.ends_with(&format!(", {name}")), "{path:?}: {line}");
        }
    }
    assert!(traces >= 386);
}

#[test]
fn lighting_replacements_no_longer_allocate_a_write_only_wave_stack() {
    for hash in [
        "0873f80dd84a3c5c", "3592426e3e9142d8", "36f04a4ed0ad1d9b", "3d121c93c7f9a057",
        "5f13c9550dc4ab39", "9ac4b1d124bf5473", "a74a0746279f960d", "aeb93e0888250bd3",
        "b58eb3ca6ee46427", "be59cd593738e557", "f22a76fcb967ee59", "f607780aa8e502d0",
    ] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../shaders/replace/{hash}.compute.hlsl"));
        let src = std::fs::read_to_string(path).unwrap();
        assert!(!src.lines().any(|l| l.contains("groupshared uint") && l.contains("[512]")), "{hash}");
    }
}

#[test]
fn triangle_vertices_use_the_original_two_three_word_ranges() {
    let src = include_str!("../../../shaders/replace/6d7fe7745ab9c6d8.compute.hlsl");
    for query in [1, 25, 3, 46] {
        for offset in [0, 12] {
            let read = format!("asfloat(rt_pool.Load3(rq{query}_tri + {offset}u))");
            assert_eq!(src.matches(&read).count(), 1, "{read}");
        }
    }
}

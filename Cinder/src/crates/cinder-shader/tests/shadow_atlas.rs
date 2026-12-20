//! VODKA #4057 (c8bfb8c7) with Cinder's console-layout history reads.
#[test]
fn final_visibility_is_linear_and_history_stays_in_console_layout() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
    for (hash, stores) in [
        ("002e93a6cc2aa355", 2), ("07c93bfb77fecebb", 1),
        ("0e64f14fae060d04", 4), ("96ccb14ef981fd85", 4),
        ("dbdbf36298727135", 2), ("b1eb5db361c10621", 0), ("c07823591d4c66c0", 0),
    ] {
        let text = std::fs::read_to_string(folder.join(format!("{hash}.compute.hlsl"))).unwrap();
        let count = |needle: &str| text.lines().filter(|l| !l.trim_start().starts_with("//") && l.contains(needle)).count();
        assert_eq!(count("mad(255.0f, saturate("), if stores == 0 { 2 } else { stores }, "{hash}");
        if stores == 0 {
            assert_eq!(count("* (1.0f / 9.0f)"), 1, "{hash}");
        } else {
            assert_eq!(count("mad(63.0f, sqrt("), stores, "{hash}");
            assert_eq!(count("_lin.xxxx"), stores, "{hash}");
            assert!(count("+ 224u") > 0 && count(">> 6u) & 3u") > 0, "{hash}");
        }
    }
}

//! Jaxe #927. The later LDS atlas publication and its barrier are separate.

#[cfg(windows)]
#[path = "support/probe.rs"]
mod probe;

#[test]
fn quarter_and_eighth_reduce_before_publishing_the_atlas_slot() {
    for (text, tile) in [
        (
            include_str!("../../../shaders/replace/0e64f14fae060d04.compute.hlsl"),
            "_261, 2u",
        ),
        (
            include_str!("../../../shaders/replace/96ccb14ef981fd85.compute.hlsl"),
            "_237, 4u",
        ),
    ] {
        assert!(text.contains("[WaveSize(32)]") && text.contains("[numthreads(32, 1, 1)]"));
        assert!(text.contains(&format!("shadow_tile_reduce({tile},")));
        assert!(!text.contains("InterlockedMin(_9"));
        assert!(text.contains("GroupMemoryBarrierWithGroupSync();"));
    }
}

#[cfg(windows)]
#[test]
fn wave_tile_ranges_and_sums_are_independent_even_with_a_missing_lane() {
    let shader = concat!(
        include_str!("../../../shaders/replace/shadow_tile_reduce.hlsli"),
        r#"
RWStructuredBuffer<uint> results : register(u0);
[RootSignature("UAV(u0)")]
[numthreads(32, 1, 1)]
void main(uint3 group : SV_GroupID, uint lane : SV_GroupIndex) {
    uint layout = group.x % 3u;
    uint scenario = group.x / 3u;
    // Production uses Wave32. WARP can issue a shorter wave: exercise
    // the same two/four reductions per actual wave with fewer members.
    uint width = min(WaveGetLaneCount(), 32u);
    uint member = WaveGetLaneIndex();
    uint row = member / 8u;
    uint tile = (width == 32u ? row : member) & ((1u << layout) - 1u);
    if (member == 0u && scenario == 3u) {
        results[group.x * 32u + lane] = width;
        return;
    }

    // Adjacent tiles have different ranges and sums. A constant tile
    // must stay constant even beside one with mixed visibility.
    uint rank = width == 32u ? (row >> layout) * 8u + member % 8u : (member >> layout);
    uint lanes = width >> layout;
    uint first = uint(scenario == 3u && tile == 0u);
    uint count = lanes - first;
    uint base = 1u + 48u * tile;
    bool mixed = scenario != 0u && tile % 2u == 0u;
    uint2 low = uint2(base + (mixed ? rank : 0u), tile);
    uint2 high = low + uint2(uint(mixed), uint(scenario == 2u && tile == 0u));
    uint2 step = uint2(8388608u * (tile + 1u), 113u + tile);
    uint2 moments = step + uint2(rank, 2u * rank);
    ShadowTileReduction stats;
    if (layout == 0u) stats = shadow_tile_reduce(tile, 1u, low, high, moments);
    else if (layout == 1u) stats = shadow_tile_reduce(tile, 2u, low, high, moments);
    else stats = shadow_tile_reduce(tile, 4u, low, high, moments);
    uint total = lanes * (lanes - 1u) / 2u;
    bool valid = all(stats.low == uint2(base + (mixed ? first : 0u), tile))
        && all(stats.high == uint2(base + (mixed ? lanes : 0u), max(tile, uint(scenario == 2u))))
        && all(stats.moments == step * count + uint2(total, 2u * total));
    results[group.x * 32u + lane] = valid ? width : 0u;
}
"#
    );
    let dxil = probe::compile(shader).expect("the tile probe compiles");
    let runs = probe::run(&dxil, [12, 1, 1], 12 * 32);
    for (adapter, values) in runs {
        let width = values[0];
        eprintln!("{adapter}: {} lanes, wave {width}", values.len());
        assert!(matches!(width, 4 | 8 | 16 | 32), "{adapter}");
        assert_eq!(values, vec![width; 12 * 32], "{adapter}");
    }
}

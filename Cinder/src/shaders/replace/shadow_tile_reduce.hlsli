// Jaxe #927, GPL-3.0-or-later.

// Quarter and Eighth cover two and four tiles in a Wave32. Each lane
// contributes a range of visibility and history class values, plus two
// fixed-point sums. Keep the integer arithmetic of the original atomics.
struct ShadowTileReduction
{
    uint2 low;
    uint2 high;
    uint2 moments;
};

ShadowTileReduction shadow_tile_reduce(uint tile, uint tileCount,
                                       uint2 low, uint2 high, uint2 moments)
{
    ShadowTileReduction result = (ShadowTileReduction)0;
    [unroll]
    for (uint t = 0u; t < tileCount; ++t)
    {
        // All active lanes participate. Other tiles supply the identity
        // for each operation, even when some lanes left the tracer early.
        bool member = tile == t;
        uint2 lo = WaveActiveMin(member ? low : uint2(~0u, ~0u));
        uint2 hi = WaveActiveMax(member ? high : uint2(0u, 0u));
        uint2 sums = WaveActiveSum(member ? moments : uint2(0u, 0u));
        result.low = member ? lo : result.low;
        result.high = member ? hi : result.high;
        result.moments = member ? sums : result.moments;
    }
    return result;
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted from VGLALALA/vodka-rdna v1.5.0-pre.4.1 for Cinder. See README.md.
// 456f02b52910aabc, pixel: DoF bicubic B-spline composite.
// Drawn with vertex program e732a8b4bea4c0dd (8x8 pixel tile grid)
// into R16G16B16A16_FLOAT with SRC_ALPHA / INV_SRC_ALPHA RGB blend (write mask 0x7), no depth.
//
// Interface (matches translation 1:1):
// - b0, space0: UserData (12 dwords): ud[2].x = slot 0 table (A), ud[2].y = slot 1 table (B)
// - t252, space1: descriptor table slot lists
// - t253, space1: per-slot raw buffer view byte shifts
// - s0 (linear clamp), s1 (point clamp), s2 (trilinear clamp), space0
// - ISG1: SV_Position0 (reg 0, xyzw, noperspective), TEXCOORD0 (reg 1, xy, linear)
// - OSG1: SV_Target0 (reg 0, xyzw)
//
// Optimizations vs translated DXIL (757 IR insts -> clean native HLSL 6.6):
// - Coalesces tabB descriptor reads (Load4 low + Load3 high) and opens cb1/cb2/dofBuf once.
// - Fast early discard whenever |cocBias| <= 0.5 (mathematically guarantees alpha == 0 for all
//   physCoc), skipping depthTex, CoC math, bokeh taps, and RGBA16F ROP read-modify-write.
// - Near-field fast path (cocBias < -0.5) computes alpha directly; unified ranges smoothstep
//   shares artistic CoC evaluation across both modes, and discards alpha == 0 pixels.
// - Checks uniform jitterScale == 0 before computing maxCoc / loading jitterUVScale / blue-noise.
// - Vectorizes dofParams (Load3) and cb1 pairs (Load4 at +168 and +220), and cancels 1/6 in B-spline offsets.

cbuffer UserData : register(b0, space0)
{
    uint4 ud[3];
};

ByteAddressBuffer t_tables : register(t252, space1);
ByteAddressBuffer t_shifts : register(t253, space1);

SamplerState s0 : register(s0, space0);
SamplerState s1 : register(s1, space0);
SamplerState s2 : register(s2, space0);

#include "../replace/view_heap_layout.hlsli"
static const uint NULL_VIEW_SLOT = NULL_SLOT;
static const uint SHIFT_MAX_SLOT = 2097151u;
static const uint RAW_MAX_OFFSET = 2147483584u;

uint table_word(uint table_base, uint byte_off)
{
    return t_tables.Load(((table_base + byte_off) >> 5u) << 2u);
}

ByteAddressBuffer open_cbv_w(uint w, out uint base_off)
{
    bool hi = (w >> 31u) != 0u;
    base_off = hi ? (w << 4u) : 0u;
    uint slot = min(WaveReadLaneFirst(hi ? HEAP_VIEW_SLOT : w), NULL_VIEW_SLOT);
    return ResourceDescriptorHeap[slot];
}

ByteAddressBuffer open_raw_w(uint w, out uint base_off)
{
    bool hi = (w >> 31u) != 0u;
    base_off = hi ? (w << 4u) : t_shifts.Load(min(w, SHIFT_MAX_SLOT) << 2u);
    uint slot = min(WaveReadLaneFirst(hi ? HEAP_VIEW_SLOT : w), NULL_VIEW_SLOT);
    return ResourceDescriptorHeap[slot];
}

uint raw_off(uint base_off, uint off)
{
    uint sum = base_off + off;
    return min((sum < base_off) ? off : sum, RAW_MAX_OFFSET);
}


struct PSInput
{
    noperspective float4 pos : SV_Position;
    linear float2 uv : TEXCOORD0;
};

float4 main(PSInput input) : SV_Target0
{
    const uint tabA = ud[2].x;
    const uint tabB = ud[2].y;
    const uint tabBOff = (tabB >> 5u) << 2u;
    const float2 uv = input.uv;

    // Coalesce tabB +0x00 (dofBuf), +0x40 (bokehTex), +0x60 (cocTex) into one b128 load.
    uint4 tabB_lo = t_tables.Load4(tabBOff);
    Texture2D<float4> cocTex = ResourceDescriptorHeap[min(WaveReadLaneFirst(tabB_lo.w), NULL_VIEW_SLOT)];
    float cocBias = cocTex.SampleLevel(s0, uv, 0.0f).x - 1.0f;

    // Win 1A: |cocBias| <= 0.5 guarantees alpha == 0 unconditionally.
    [branch]
    if (abs(cocBias) <= 0.5f)
    {
        discard;
        return float4(0.0f, 0.0f, 0.0f, 0.0f);
    }

    // Coalesce tabB +0xa0 (depthTex), +0xc0 (cb1), +0xe0 (cb2) into one b96 load.
    uint3 tabB_hi = t_tables.Load3(tabBOff + 20u);

    uint cb1Base, cb2Base;
    ByteAddressBuffer cb1 = open_cbv_w(tabB_hi.y, cb1Base);
    ByteAddressBuffer cb2 = open_cbv_w(tabB_hi.z, cb2Base);

    float  jitterScale   = asfloat(cb1.Load(min(cb1Base + 252u, RAW_MAX_OFFSET)));
    float4 bokehSizeInfo = asfloat(cb2.Load4(min(cb2Base, RAW_MAX_OFFSET)));

    bool isNear = cocBias < -0.5f;
    bool needDof = WaveActiveAnyTrue(!isNear) || (jitterScale != 0.0f);

    float3 dofParams = float3(0.0f, 0.0f, 0.0f);
    uint4  cb_dc_mode = uint4(0u, 0u, 0u, 0u);
    float4 cb_lens    = float4(0.0f, 0.0f, 0.0f, 0.0f);
    if (needDof)
    {
        uint dofBase;
        ByteAddressBuffer dofBuf = open_raw_w(tabB_lo.x, dofBase);
        dofParams  = asfloat(dofBuf.Load3(raw_off(dofBase, 4u)));
        cb_dc_mode = cb1.Load4(min(cb1Base + 220u, RAW_MAX_OFFSET));
        cb_lens    = asfloat(cb1.Load4(min(cb1Base + 168u, RAW_MAX_OFFSET)));
    }

    float alpha;
    [branch]
    if (isNear)
    {
        alpha = saturate(mad(-2.0f, cocBias, -1.0f));
    }
    else
    {
        if (dofParams.x >= dofParams.z)
        {
            discard;
            return float4(0.0f, 0.0f, 0.0f, 0.0f);
        }

        Texture2D<float4> depthTex = ResourceDescriptorHeap[min(WaveReadLaneFirst(tabB_hi.x), NULL_VIEW_SLOT)];
        float  rawDepth      = depthTex.SampleLevel(s1, uv, 0.0f).x;
        float2 depthProj     = asfloat(cb1.Load2(min(cb1Base + 8u, RAW_MAX_OFFSET)));
        float2 artisticScale = asfloat(cb1.Load2(min(cb1Base + 144u, RAW_MAX_OFFSET)));
        float  linDepth      = depthProj.x * rcp(depthProj.y + (1.0f - rawDepth));

        float coc = 0.0f;
        bool useArtistic = (cb_dc_mode.w != 0u);
        if (!useArtistic)
        {
            const float invLensDiff = rcp(dofParams.z - dofParams.x);
            const float lensGain    = (dofParams.y * cb_lens.x) * (dofParams.x * invLensDiff);
            if (lensGain != 0.0f)
            {
                float d_mm    = 1000.0f * linDepth;
                float ratio   = mad(1000.0f, linDepth, -dofParams.z) * rcp(d_mm);
                float cocNorm = clamp(lensGain * ratio, -1.0f, 1.0f);
                coc = cb_lens.w * (0.5f * (asfloat(cb_dc_mode.x) * cocNorm));
            }
        }
        if (useArtistic || !(artisticScale.x <= 0.0f && artisticScale.y <= 0.0f))
        {
            float4 ranges = asfloat(cb1.Load4(min(cb1Base + 80u, RAW_MAX_OFFSET)));
            if (linDepth < ranges.y)
            {
                float t = saturate((linDepth - ranges.x) * rcp(ranges.y - ranges.x));
                float nearCoc = artisticScale.x * mad(t * t, mad(-2.0f, t, 3.0f), -1.0f);
                coc = useArtistic ? nearCoc : min(coc, nearCoc);
            }
            else if (linDepth > ranges.z)
            {
                float t = saturate((linDepth - ranges.z) * rcp(ranges.w - ranges.z));
                float farCoc = (artisticScale.y * (t * t)) * mad(-2.0f, t, 3.0f);
                coc = useArtistic ? farCoc : max(coc, farCoc);
            }
        }

        float physCoc = clamp(coc, -23.0f, 23.0f);
        float minCoc  = min(cocBias, abs(physCoc));
        alpha = saturate(mad(2.0f, minCoc, -1.0f));
        if (alpha <= 0.0f)
        {
            discard;
            return float4(0.0f, 0.0f, 0.0f, 0.0f);
        }
    }

    float2 sampleUV = uv;
    [branch]
    if (jitterScale != 0.0f)
    {
        float maxCoc = 0.0f;
        [branch]
        if (dofParams.x < dofParams.z)
        {
            float rawMax;
            if (cb_dc_mode.w != 0u)
            {
                rawMax = asfloat(cb1.Load(min(cb1Base + 148u, RAW_MAX_OFFSET)));
            }
            else
            {
                float infCocNorm = clamp(cb_lens.x * ((dofParams.x * dofParams.y) * rcp(dofParams.z - dofParams.x)), -1.0f, 1.0f);
                rawMax = cb_lens.w * (0.5f * (asfloat(cb_dc_mode.x) * infCocNorm));
            }
            maxCoc = clamp(rawMax, -23.0f, 23.0f);
        }

        const float ONE_FIFTEENTH = asfloat(0x3d888889u);
        float jitterWeight = saturate((abs(maxCoc) - 8.0f) * ONE_FIFTEENTH);
        float jitterAmp    = jitterScale * jitterWeight;
        [branch]
        if (jitterAmp != 0.0f)
        {
            float2 jitterUVScale = asfloat(cb2.Load2(min(cb2Base + 24u, RAW_MAX_OFFSET)));
            uint2  screenDim     = cb2.Load2(min(cb2Base + 40u, RAW_MAX_OFFSET));

            uint frmBase;
            ByteAddressBuffer frmBuf = open_raw_w(table_word(tabA, 192u), frmBase);
            uint frameIdx = frmBuf.Load(raw_off(frmBase, 1520u));

            int ix = int(float(screenDim.x) * uv.x);
            int iy = int(float(screenDim.y) * uv.y);
            uint bnIdx = ((uint(iy) << 7u) & 0x3f80u) | (uint(ix) & 0x7fu) | ((frameIdx << 14u) & 0x1c000u);

            Buffer<float4> blueNoise = ResourceDescriptorHeap[min(WaveReadLaneFirst(table_word(tabA, 256u)), NULL_VIEW_SLOT)];
            uint bnRaw = asuint(blueNoise.Load(bnIdx).x);

            float2 jitter = mad(3.90625e-3f, float2(float(bnRaw & 255u), float((bnRaw >> 8u) & 255u)) + 0.5f, -0.5f);
            sampleUV = mad(jitterUVScale * jitterAmp, jitter, uv);
        }
    }

    Texture2D<float4> bokehTex = ResourceDescriptorHeap[min(WaveReadLaneFirst(tabB_lo.z), NULL_VIEW_SLOT)];
    const float2 invBokehSize = bokehSizeInfo.xy;
    const float2 bokehSize    = bokehSizeInfo.zw;

    float2 tc  = floor(mad(sampleUV, bokehSize, -0.5f));
    float2 f   = mad(bokehSize, sampleUV, -0.5f - tc);
    float2 omf = 1.0f - f;

    float2 f2   = f * f;
    float2 f3   = f2 * f;
    float2 omf2 = omf * omf;
    float2 omf3 = omf2 * omf;

    const float ONE_SIXTH = asfloat(0x3e2aaaabu);
    float2 p1   = mad(f2, mad(3.0f, f, -6.0f), 4.0f);
    float2 sum0 = omf3 + p1;
    float2 sum1 = 6.0f - sum0;
    float2 s0   = ONE_SIXTH * sum0;
    float2 s1   = 1.0f - s0;

    float2 uv0 = invBokehSize * mad(p1, rcp(sum0), tc - 0.5f);
    float2 uv1 = invBokehSize * mad(f3, rcp(sum1), tc + 1.5f);

    float3 c00 = bokehTex.SampleLevel(s2, float2(uv0.x, uv0.y), 0.0f).rgb;
    float3 c01 = bokehTex.SampleLevel(s2, float2(uv0.x, uv1.y), 0.0f).rgb;
    float3 c10 = bokehTex.SampleLevel(s2, float2(uv1.x, uv0.y), 0.0f).rgb;
    float3 c11 = bokehTex.SampleLevel(s2, float2(uv1.x, uv1.y), 0.0f).rgb;

    float3 col0  = mad(s1.x, c10, s0.x * c00);
    float3 col1  = mad(s1.x, c11, s0.x * c01);
    float3 color = mad(s1.y, col1, s0.y * col0);

    return float4(color, alpha);
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted from VGLALALA/vodka-rdna v1.5.0-pre.4.1 for Cinder. See README.md.
// Shared vertex implementation for the 4 identical tiled-lighting TOPO(19)
// vertex shaders:
// - 25ebc92075b62822 (60 pipelines)
// - 1d7b30217b395cd8 (60 pipelines)
// - 72c739b61097456d (60 pipelines)
// - 23f70fe3863757dc (60 pipelines)
//
// Cinder keeps the original 3-vertex draws. Its rect_list_gs produces
// the fourth corner, including on indirect TOPO(19) calls.
// - Culled tiles emit quiet NaN (asfloat(0xFFFFFFFFu)) in SV_Position.xy, matching the
//   console shader's hardware primitive cull (`v_mov_b32 v10, -1`) before GS completion.
// - Also collapses the duplicated t87 branch into a single path and skips loading t87
//   uniformly when mode == 0.
//
// Binding interface (matches translation 1:1):
// - b0, space0: UserData (12 dwords):
//     ud[2].x = slot 0 table (A)
//     ud[2].y = slot 1 table (B)
//     ud[2].z = slot 2 root constant 0 (materialClassId)
//     ud[2].w = slot 2 root constant 1 (mode: 0 = always, 1 = t87 > 0, 2 = t87 == 0)
// - t252, space1: descriptor table slot lists
// - ISG1: SV_VertexID (no VB inputs)
// - OSG1: SV_Position (reg 0, xyzw, noperspective)

cbuffer UserData : register(b0, space0)
{
    uint4 ud[3];
};

ByteAddressBuffer t_tables : register(t252, space1);

#include "../replace/view_heap_layout.hlsli"
static const uint NULL_VIEW_SLOT = NULL_SLOT;
static const uint RAW_MAX_OFFSET = 2147483584u;

uint table_word(uint table_base, uint byte_off)
{
    return t_tables.Load(((table_base + byte_off) >> 5u) << 2u);
}

ByteAddressBuffer open_cbv(uint table_base, uint byte_off, out uint base_off)
{
    uint w = table_word(table_base, byte_off);
    bool hi = (w >> 31u) != 0u;
    base_off = hi ? (w << 4u) : 0u;
    uint slot = min(hi ? HEAP_VIEW_SLOT : w, NULL_VIEW_SLOT);
    ByteAddressBuffer buf = ResourceDescriptorHeap[slot];
    return buf;
}

// Top left, bottom left, top right for the normal three-vertex tile.
// Preserve the fallback layout for a title-supplied six-vertex tile.
static const float2 TILE_CORNERS[6] = {
    float2(0.0f, 0.0f),
    float2(0.0f, 1.0f),
    float2(1.0f, 0.0f),
    float2(1.0f, 0.0f),
    float2(0.0f, 1.0f),
    float2(1.0f, 1.0f),
};

float4 main(uint vid : SV_VertexID) : SV_Position
{
    const uint tabA     = ud[2].x;
    const uint tabB     = ud[2].y;
    const uint matClass = ud[2].z;
    const uint mode     = ud[2].w;

    // Constant buffer b5 at table A + 0x1640 (dword 1424).
    uint cb5Base;
    ByteAddressBuffer cb5 = open_cbv(tabA, 5696u, cb5Base);
    uint4 hdr = cb5.Load4(min(cb5Base, RAW_MAX_OFFSET));
    const float invTileCols = asfloat(hdr.x);
    const float invTileRows = asfloat(hdr.y);
    const uint  cbVpt       = hdr.z;
    const uint  numTilesX   = cb5.Load(min(cb5Base + 16u, RAW_MAX_OFFSET));

    // Material depth encoding: matClass / 65535.0f (0x37800080).
    const float z = float(matClass) * asfloat(0x37800080u);
    const float nanVal = asfloat(0xFFFFFFFFu);

    [branch]
    if (cbVpt == 0u || numTilesX == 0u)
    {
        return float4(nanVal, nanVal, z, 1.0f);
    }

    const uint tileIdx = vid / cbVpt;
    const uint localVert = vid - tileIdx * cbVpt;

    const uint tileY = tileIdx / numTilesX;
    const uint tileX = tileIdx - tileY * numTilesX;
    const int3 coord = int3(tileX, tileY, 0);

    // Primary material bitmask (t85 at table B + 0x0e0, bit matClass % 30).
    const uint groupIdx = matClass / 30u;
    const uint bitInGroup = matClass - groupIdx * 30u;
    const uint mask85 = 1u << bitInGroup;

    Texture2D<float4> tex85 = ResourceDescriptorHeap[min(table_word(tabB, 224u), NULL_VIEW_SLOT)];
    const uint m85 = asuint(tex85.Load(coord).x);

    [branch]
    if ((m85 & mask85) == 0u)
    {
        return float4(nanVal, nanVal, z, 1.0f);
    }

    // Secondary group bitmask (t86 at table B + 0x0c0, bit (matClass / 30) & 31).
    // When that bit is 0 AND (cb5[+0x3c] & 2) != 0, cull the tile.
    Texture2D<float4> tex86 = ResourceDescriptorHeap[min(table_word(tabB, 192u), NULL_VIEW_SLOT)];
    const uint m86 = asuint(tex86.Load(coord).x);
    const uint mask86 = 1u << (groupIdx & 31u);

    if ((m86 & mask86) == 0u)
    {
        const uint cbFlags = cb5.Load(min(cb5Base + 60u, RAW_MAX_OFFSET));
        if ((cbFlags & 2u) != 0u)
        {
            return float4(nanVal, nanVal, z, 1.0f);
        }
    }

    // Optional tertiary float test (t87 at table B + 0x100):
    // mode == 0: always pass (skip texture load uniformly)
    // mode == 1: pass if t87 > 0.0
    // mode == 2: pass if t87 == 0.0
    // other:     always cull
    [branch]
    if (mode != 0u)
    {
        if (mode == 1u || mode == 2u)
        {
            Texture2D<float4> tex87 = ResourceDescriptorHeap[min(table_word(tabB, 256u), NULL_VIEW_SLOT)];
            const float v87 = tex87.Load(coord).x;
            const bool pass = (mode == 1u) ? (v87 > 0.0f) : (v87 == 0.0f);
            if (!pass)
            {
                return float4(nanVal, nanVal, z, 1.0f);
            }
        }
        else
        {
            return float4(nanVal, nanVal, z, 1.0f);
        }
    }

    const float2 corner = TILE_CORNERS[min(localVert, 5u)];
    const float2 p = float2(float(tileX), float(tileY)) + corner;
    const float ndcX = mad(invTileCols + invTileCols, p.x, -1.0f);
    const float ndcY = mad(-(invTileRows + invTileRows), p.y, 1.0f);
    return float4(ndcX, ndcY, z, 1.0f);
}

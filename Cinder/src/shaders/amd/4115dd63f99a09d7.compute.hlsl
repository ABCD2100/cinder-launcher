// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted from VGLALALA/vodka-rdna v1.5.0-pre.4.1 for Cinder. See README.md.
#include "raw_heap_abi.hlsli"

// Lossless optimized replacement for 4115dd63f99a09d7.compute (strand previous-position copy):
// 1. Upgrades Wave32 -> [WaveSize(64)] on [numthreads(64,1,1)] (2x fewer waves/scalar chains,
//    2x max threads/SIMD on RDNA4 for DRAM latency hiding).
// 2. Coalesces buf_inst[+240] (dst_base) and buf_inst[+244] (src_base) into one Load2 and
//    overlaps it + buf_verts descriptor fetch with the bindless buf_asset count indirection.
// 3. Factors tid * 36u once (hidden in scalar waits) and computes scalar base * 36u in SALU.

cbuffer UserData : register(b0, space0) {
    uint4 ud[3];
};

[WaveSize(64)]
[numthreads(64, 1, 1)]
void main(uint3 gid : SV_GroupID, uint3 gtid : SV_GroupThreadID) {
    uint table_base = ud[1].x;
    uint tid        = ((gid.x + ud[2].z) << 6u) + gtid.x;
    uint tid_off    = tid * 36u;

    uint inst_slot, inst_shift;
    larp_table_raw(table_base, 672u, inst_slot, inst_shift);
    uint verts_slot, verts_shift;
    larp_table_uav(table_base, 1056u, verts_slot, verts_shift);

    uint inst_off = ud[2].x * 336u + inst_shift;
    ByteAddressBuffer   buf_inst  = ResourceDescriptorHeap[inst_slot];
    RWByteAddressBuffer buf_verts = ResourceDescriptorHeap[verts_slot];

    uint  hdr_word = buf_inst.Load(inst_off + 288u);
    uint2 bases    = buf_inst.Load2(inst_off + 240u); // .x = dst_base (+240), .y = src_base (+244)

    uint asset_slot, asset_shift;
    bool asset_raw, asset_cbv;
    larp_bindless_asset(hdr_word, asset_slot, asset_shift, asset_raw, asset_cbv);
    uint vert_count = larp_asset_load1(asset_slot, asset_shift, asset_raw, asset_cbv, 84u) >> 8u;
    if (tid >= vert_count) {
        return;
    }

    uint dst_base = bases.x * 36u + verts_shift;
    uint src_base = bases.y * 36u + verts_shift;

    uint3 pos = buf_verts.Load3(src_base + tid_off);
    buf_verts.Store3(dst_base + tid_off + 12u, pos);
}

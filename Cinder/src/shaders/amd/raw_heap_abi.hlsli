// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted from VGLALALA/vodka-rdna v1.5.0-pre.4.1 for Cinder. See README.md.
#ifndef LARP_RAW_HEAP_ABI_INCLUDED
#define LARP_RAW_HEAP_ABI_INCLUDED

// VODKA raw-heap ABI helpers (SM 6.6) for built-in compute replacements.
// Matches the translator's descriptor-table, raw-shift, and bindless asset
// resolution (`t252`/`t253`/`t255` in space1, `view_heap_layout.hlsli`).
#include "../replace/view_heap_layout.hlsli"

ByteAddressBuffer larp_tables  : register(t252, space1);
ByteAddressBuffer larp_shifts  : register(t253, space1);
ByteAddressBuffer larp_strides : register(t255, space1);

static const uint LARP_SHIFT_INDEX_LIMIT = 2097151u;
static const uint LARP_CBV_STRIDE_SENTINEL = 0x3FFFFFFFu;

static inline void larp_table_raw(uint table_base, uint console_byte_off, out uint slot, out uint shift) {
    uint word = larp_tables.Load(((table_base >> 5u) << 2u) + (console_byte_off >> 3u));
    bool in_heap = ((int)word < 0);
    slot  = min(in_heap ? HEAP_VIEW_SLOT : word, NULL_SLOT);
    shift = in_heap ? (word << 4u) : larp_shifts.Load(min(word, LARP_SHIFT_INDEX_LIMIT) << 2u);
}

static inline void larp_table_uav(uint table_base, uint console_byte_off, out uint slot, out uint shift) {
    uint word = larp_tables.Load(((table_base >> 5u) << 2u) + (console_byte_off >> 3u));
    bool in_heap = ((int)word < 0);
    slot  = min(word, NULL_SLOT);
    shift = in_heap ? (word << 4u) : larp_shifts.Load(min(word, LARP_SHIFT_INDEX_LIMIT) << 2u);
}

struct LarpAssetCbuf {
    uint4 v[8];
};

static inline void larp_bindless_asset(uint raw_hdr_word, out uint slot, out uint shift, out bool is_raw, out bool is_cbv) {
    uint clamped = min(raw_hdr_word & 0x07FFFFFFu, TITLE_LIMIT);
    uint stride  = larp_strides.Load(clamped << 2u) & LARP_CBV_STRIDE_SENTINEL;
    is_raw = (stride != 0u) && (stride != LARP_CBV_STRIDE_SENTINEL);
    is_cbv = (stride == LARP_CBV_STRIDE_SENTINEL);
    slot   = (is_raw || is_cbv) ? clamped : NULL_SLOT;
    shift  = is_raw ? larp_shifts.Load(clamped << 2u) : 0u;
}

static inline uint larp_asset_load1(uint slot, uint shift, bool is_raw, bool is_cbv, uint off) {
    if (is_cbv) {
        ConstantBuffer<LarpAssetCbuf> cb = ResourceDescriptorHeap[slot];
        return cb.v[off >> 4u][(off >> 2u) & 3u];
    }
    if (is_raw) {
        ByteAddressBuffer b = ResourceDescriptorHeap[slot];
        return b.Load(off + shift);
    }
    return 0u;
}

static inline uint2 larp_asset_load2(uint slot, uint shift, bool is_raw, bool is_cbv, uint off) {
    if (is_cbv) {
        ConstantBuffer<LarpAssetCbuf> cb = ResourceDescriptorHeap[slot];
        uint o0 = off;
        uint o1 = off + 4u;
        return uint2(
            cb.v[o0 >> 4u][(o0 >> 2u) & 3u],
            cb.v[o1 >> 4u][(o1 >> 2u) & 3u]
        );
    }
    if (is_raw) {
        ByteAddressBuffer b = ResourceDescriptorHeap[slot];
        return b.Load2(off + shift);
    }
    return uint2(0u, 0u);
}

static inline uint3 larp_asset_load3(uint slot, uint shift, bool is_raw, bool is_cbv, uint off) {
    if (is_cbv) {
        ConstantBuffer<LarpAssetCbuf> cb = ResourceDescriptorHeap[slot];
        uint o0 = off;
        uint o1 = off + 4u;
        uint o2 = off + 8u;
        return uint3(
            cb.v[o0 >> 4u][(o0 >> 2u) & 3u],
            cb.v[o1 >> 4u][(o1 >> 2u) & 3u],
            cb.v[o2 >> 4u][(o2 >> 2u) & 3u]
        );
    }
    if (is_raw) {
        ByteAddressBuffer b = ResourceDescriptorHeap[slot];
        return b.Load3(off + shift);
    }
    return uint3(0u, 0u, 0u);
}

static inline uint4 larp_asset_load4(uint slot, uint shift, bool is_raw, bool is_cbv, uint off) {
    if (is_cbv) {
        ConstantBuffer<LarpAssetCbuf> cb = ResourceDescriptorHeap[slot];
        uint o0 = off;
        uint o1 = off + 4u;
        uint o2 = off + 8u;
        uint o3 = off + 12u;
        return uint4(
            cb.v[o0 >> 4u][(o0 >> 2u) & 3u],
            cb.v[o1 >> 4u][(o1 >> 2u) & 3u],
            cb.v[o2 >> 4u][(o2 >> 2u) & 3u],
            cb.v[o3 >> 4u][(o3 >> 2u) & 3u]
        );
    }
    if (is_raw) {
        ByteAddressBuffer b = ResourceDescriptorHeap[slot];
        return b.Load4(off + shift);
    }
    return uint4(0u, 0u, 0u, 0u);
}

#endif

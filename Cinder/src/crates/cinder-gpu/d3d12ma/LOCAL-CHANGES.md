# Local changes to D3D12 Memory Allocator

Based on AMD D3D12 Memory Allocator v3.3.0 (MIT License, see `LICENSE.txt` and `NOTICES.txt`).

## Texture pressure maintenance and retiring-block priority (LarpCity #210, #705)

- Adapted under `GPL-3.0-or-later` from LarpCity `e20f8f16` (#210) and `7d35287f` (#705) using `Cinder*` / `cinder_d3d12ma_*` naming.
- Tracks `m_Placed.leaving`, per-block `m_CinderRetiring`, and per-vector `m_CinderRevision` / `m_CinderPending` / `m_CinderTaken` / `m_CinderDraining` under `BlockVector::m_Mutex`.
- `Pool::CinderState`, `Pool::CinderSparse`, and `Pool::CinderDrain` expose copied counts and heap identities without issuing driver calls under the lock.
- `BlockVector::AllocatePage` searches blocks in priority order:
  0. Partially occupied blocks with surviving allocations
  1. Wholly retiring blocks (all occupied bytes marked leaving)
  2. Empty blocks (when `m_HasEmptyBlock` is set)
  3. Explicitly draining blocks
- Leaving bytes stay allocated until `BlockVector::Free`; no resource is relocated.

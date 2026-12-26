> **Historical LarpCity documentation.** This file describes an upstream version. For Cinder v1.0.2, see [the current guide](../../../README.md) and [dependency review](../../../THIRD_PARTY.md).

# Contributor architecture

This is a source-tree map for contributors to the compatibility layer. For installation and user-facing options, see [the current guide](../../../README.md). Start with upstream `CONTRIBUTING.md` and upstream `AGENTS.md` before changing code or opening a PR.

## Workspace map

The root [Cargo.toml](../Cargo.toml) defines a Rust workspace containing `apps/*` and `crates/*`. The following entry points are useful when tracing a bug to its owning subsystem.

| Component | Responsibility |
| --- | --- |
| [`apps/larp`](../apps/cinder/src/main.rs) | Command-line front end: dispatch, inspection, translation, runtime startup and diagnostic reports. |
| [`larp-core`](../crates/cinder-core/src/lib.rs) | Shared configuration, filesystem policy, logging, localization and switches. |
| [`larp-pe`](../crates/cinder-pe/src/lib.rs) | Read-only PE32+ and COFF import-library analysis; not the place for executable patching. |
| [`larp-loader`](../crates/cinder-loader/src/lib.rs) | Image preparation, native module loading, import resolution and TLS/thread lifecycle. |
| [`larp-hle`](../crates/cinder-hle/src/lib.rs) | Console system API implementations, import registry and host pass-through policy. |
| [`larp-gpu`](../crates/cinder-gpu/src/lib.rs) | Console graphics API implementation on host D3D12: resources, descriptors, queues, pipeline states and frame pacing. |
| [`larp-shader`](../crates/cinder-shader/src/lib.rs) | Shader container parsing, GFX10 translation and host shader emission. |
| [`larp-formats`](../crates/cinder-formats/src/lib.rs) | Pure platform data-format transformations, including texture layouts, BCPack and XMA. |
| [`larp-pipeline`](../crates/cinder-pipeline/src/lib.rs) | Deterministic offline converters and content-addressed caching of their outputs. |
| [`larp-game`](../crates/cinder-game/src/lib.rs) | Title-specific build identification, container formats, settings and hook definitions. |
| [`larp-tracy`](../crates/cinder-tracy/src/lib.rs) | Optional profiling instrumentation shared across subsystems. |

## How the pieces fit together

- The CLI coordinates commands and runtime startup. Shared configuration and logging live in `larp-core`, rather than in individual commands.
- `larp-pe` reads image metadata. `larp-loader` handles native loading and import binding; `larp-hle` supplies console API implementations and decides which host imports are allowed. Keep parsing separate from runtime side effects.
- Graphics calls cross into `larp-gpu`. Shader translation is a separate concern in `larp-shader`; pure format transformations belong in `larp-formats`. Do not assume the offline conversion cache in `larp-pipeline` is the same as the GPU's runtime pipeline or shader caches.
- Title-specific behavior belongs in `larp-game` where appropriate. Profiling instrumentation is exposed through `larp-tracy` and the corresponding build feature.

## Choosing a first change

1. Locate the report in the grouped issue backlog and look for overlapping pull requests using the catalogs linked in upstream `AGENTS.md`.
2. Follow the relevant entry point above to the owning module. Reproduce the problem on current `main` and add a focused regression test for code fixes. Prefer synthetic test inputs when practical.
3. Keep platform-specific work gated or on the correct track. Preserve adapter/driver/PIX scoping of Windows pipeline blobs and follow the shader-cache rules in `AGENTS.md`.
4. Keep user-supplied files and generated data outside the repository. Never commit game data, binaries, proprietary assets, dumps or keys.

## Verification

The contribution guide specifies these workspace checks:

```text
cargo test --workspace
cargo check --workspace --features diagnostics
cargo build --release -p larp
```

Report which checks actually ran and distinguish unit tests from in-game and hardware verification. Performance changes need measured before/after evidence; shader changes need the cache-impact classification described in upstream `CONTRIBUTING.md` and upstream `AGENTS.md`. Keep the PR limited to one change.

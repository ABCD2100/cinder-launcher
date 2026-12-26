# Embedded AMD shader replacements

These 14 HLSL programs and two headers are adapted from [VGLALALA/vodka-rdna v1.5.0-pre.4.1](https://git.gtahub.st/VGLALALA/vodka-rdna/src/tag/v1.5.0-pre.4.1/shaders/replace)
at 5564fcdbd3b48e52b9ccdd1167502db2a4d4c854 (GPL-3.0-or-later).
See upstream changes [3ee21c2b](https://git.gtahub.st/VGLALALA/vodka-rdna/commit/3ee21c2bcb3b2afe0c16ece8e9fd8aba78666a03)
and [360a5841](https://git.gtahub.st/VGLALALA/vodka-rdna/commit/360a5841f43683af1c19915eca0dfcfcc76afee8).
Cinder adaptations made on 2026-12-26 retain the local 34fb51b8a0312e82
temporal GI shader, including disocclusion and history fixes, in the ordinary pack.

## Build and layout

The Windows cinder-gpu build script compiles each main entry point with DXC
(SM 6.6, HLSL 2021, O3, stripped debug and reflection) into OUT_DIR, once
per heap size. Both DXIL variants are linked into Cinder. Keep this directory
separate from the promoted external pack. Copying these files into that pack
would bypass the device, interface and dispatch checks.

The programs share [Cinder's heap definitions](../replace/view_heap_layout.hlsli).
The accepted (count, null, title end, heap view) tuples are
(1000000, 999999, 606782, 606783) and (2097152, 2097151, 1703934, 1703935).
The shift/stride table retains its own 21-bit bound. There are no RT reads,
additional views or interface sidecars. PSV0 bindings and b0 dword roles
must fit the actual console-layout translation. The two pixel programs use
first-lane uniform descriptor indices and early returns after discard.
The five vertex programs retain Cinder's three-vertex rectangle submissions
and geometry-stage completion for both direct and indirect draws.

## Selection

* CINDER_SMH_OPT=1 enables the four strand simulation candidates. Only
  1ea7e2dbf731c8dc and 889d32cc4e668148 need ceiling division of group X
  by 32 and 4 respectively, on the selected PSO. They check tail strands.
* CINDER_RDNA_OPT=1 enables three other compute candidates, two pixel and
  five vertex candidates. Raw reflections (CINDER_RR_RAW or LARP_RR_RAW)
  exclude f0c91b4d2578f5bf.
* The v1.0.2 launcher and launch.ps1 enable both by default. Recovery disables both. A standalone runtime with neither variable set leaves both off. Native Windows AMD, known heap ABI and supported wave
  sizes are required. CINDER_SHADER_REPLACE=0 and CINDER_NATIVE_SHADERS
  take priority. A refused candidate leaves a normal same-key disk file
  available. A disk replacement or translated fallback keeps group X.
* Active replacements contribute to the warm pipeline identity. The shared
  translator and its cache identity are unchanged. Hardware image quality,
  performance and stability still require validation on supported cards.

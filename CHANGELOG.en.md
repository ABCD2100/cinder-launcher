# Changelog

[简体中文](CHANGELOG.md) · **English** · [English README](README.en.md)

## [1.0.0](https://github.com/ABCD2100/cinder-launcher/releases/tag/v1.0.0) · 2026-12-21

First stable release for Windows x64.

- Added a Chinese and English launcher with F10 picture settings, advanced graphics, control mapping, DualSense options, and diagnostics.
- Added Performance and Quality presets for 1080p, 2K, and 4K, plus **PS5 Pro Style (Experimental)** and **Stock Default**. Switching presets preserves the frame cap and other launch settings. Removed duplicate frame cap labels.
- Updated AMD GPU barrier synchronization, memory reclamation, pipeline caching, streaming, and tree transitions based on upstream work. Added [setup guidance for Radeon RX 6000, 7000, and 9000 cards](README.en.md#hardware-guidance).
- Aligned version numbers across the executables and build manifests. Separated default settings from personal data.
- Documented [upstream contributions](CREDITS.md) and [third-party licenses](THIRD_PARTY.md) separately. Added checks, official downloads, and offline import for [eight external DLLs](README.en.md#prepare-the-dependencies) while retaining full package verification.

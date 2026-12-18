# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0] - 2026-12-17

### Added
- Pure-Rust SDF, MSDF, and MTSDF distance field generation (`#![forbid(unsafe_code)]`, panic-free library lints, zero external dependencies in the default build).
- Self-intersection planarization, dual-channel edge coloring, cross-contour color coordination, and Chlumský-style median excursion error correction (`EdgePriority`, `Indiscriminate`, `Disabled`).
- Optional `skrifa` backend (`SkrifaFontSource`, `SkrifaShape`, `FontFace`) for OpenType/TrueType outlines, metrics, `cmap`, and `kern` + `GPOS` kerning.
- Optional `swash` backend (`SwashFontSource`, `SwashShape`, `FontMetrics::from_swash`) for `cosmic-text` integration.
- Optional multi-page variable-size font atlas generator (`atlas`), Skyline and MaxRects rectangle packers, PNG export (`image`), `serde` derives, `json` helpers, and opt-in `rayon` parallelism with byte-identical deterministic output.
- Standalone `fontdf` CLI tool (`cli` with `rayon`, `cli-base` single-threaded).

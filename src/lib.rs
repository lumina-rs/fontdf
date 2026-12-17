//! # fontdf
//!
//! Pure Rust MSDF/SDF/MTSDF font distance field generator.
//!
//! This crate provides high-quality signed distance field generation for fonts and
//! arbitrary vector shapes, enabling resolution-independent text rendering with
//! sharp corners and smooth scaling.
//!
//! ## Distance Field Formats
//!
//! | Format | Channels | Sharp Corners | Effects Support |
//! |--------|----------|---------------|-----------------|
//! | SDF    | 1 (R8)   | No (rounded)  | Basic           |
//! | MSDF   | 3 (RGB8) | Yes           | Limited         |
//! | MTSDF  | 4 (RGBA8)| Yes           | Full (outline, glow, shadow) |
//!
//! ## Architecture
//!
//! The crate is organized in layers:
//!
//! 1. **Math primitives** (`math`): Pure geometry types and operations
//! 2. **Core algorithm** (`core`): MSDF generation, edge coloring
//! 3. **Font bridges** (optional features): Integration with font parsing crates
//!
//! ## Example
//!
//! ```
//! use fontdf::{Contour, MsdfConfig, MsdfGenerator, Point2, Shape};
//!
//! // Build a square shape manually (or extract one from a font via `skrifa`/`swash`)
//! let mut contour = Contour::new();
//! contour.add_line(Point2::new(0.0, 0.0), Point2::new(10.0, 0.0));
//! contour.add_line(Point2::new(10.0, 0.0), Point2::new(10.0, 10.0));
//! contour.add_line(Point2::new(10.0, 10.0), Point2::new(0.0, 10.0));
//! contour.add_line(Point2::new(0.0, 10.0), Point2::new(0.0, 0.0));
//! let mut shape = Shape::new();
//! shape.add_contour(contour);
//!
//! // Generate MSDF
//! let generator = MsdfGenerator::default();
//! let config = MsdfConfig::default();
//! let result = generator.generate(&mut shape, &config);
//!
//! // Use the bitmap and transform data
//! let pixels: &[u8] = result.bitmap.data();
//! assert_eq!(pixels.len(), 32 * 32 * 3);
//! assert!(result.scale > 0.0);
//! ```
//!
//! ## Features
//!
//! - `skrifa` - Pure-Rust OpenType/TrueType parsing via `skrifa` (outlines, metrics, kerning)
//! - `swash` - Integration with `swash` for `cosmic-text` compatibility
//! - `image` - PNG export via the `image` crate
//! - `atlas` - Font atlas generation utilities
//! - `rayon` - Parallel batch generation
//! - `serde` - `Serialize` / `Deserialize` derives for metrics and atlas metadata
//! - `json` - JSON serialization helpers (`serde` + `serde_json`)
//! - `cli` - Command-line tool for atlas generation (`cli-base` + `rayon`)
//! - `cli-base` - The same tool without a thread pool, for thread-free builds

#![warn(missing_docs)]
#![cfg_attr(docsrs, feature(doc_cfg))]
// The panic-free lints are about library code. A unit test asserts by panicking,
// so `cargo clippy --all-targets` would otherwise deny the tests' own idiom; the
// library itself is still covered by the lib-only pass, where this does not apply.
#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

pub mod core;
pub mod error;
pub mod font;
pub mod math;
pub mod metrics;
pub mod packing;

#[cfg(feature = "skrifa")]
pub mod skrifa_bridge;

#[cfg(feature = "swash")]
pub mod swash_bridge;

#[cfg(feature = "atlas")]
pub mod atlas;

// Re-export atlas types
#[cfg(feature = "atlas")]
pub use atlas::{
    ATLAS_FORMAT_VERSION, AtlasBounds, AtlasInfo, AtlasMetadata, Charset, FontAtlasGenerator,
    FontMetricsEm, GeneratedAtlas, GlyphRequest, KerningPairEm, PackedGlyph, PageInfo,
};

// Re-export error types at crate root
pub use crate::error::{Error, Result};

// Re-export core types at crate root
pub use crate::core::{
    Bitmap, DistanceFieldFormat, ErrorCorrectionConfig, ErrorCorrectionMode, GeneratedBitmap,
    GeneratedGlyph, MsdfConfig, MsdfGenerator, PlaneBounds,
};

pub use crate::math::{
    Contour, CubicSegment, EdgeColor, EdgeSegment, LineSegment, Point2, QuadraticSegment, Rect,
    Shape, ShapeError, SignedDistance, Vec2, Winding,
};

pub use crate::metrics::{
    FontMetrics, KerningPair, LineMetrics, ScaledFontMetrics, ScaledLineMetrics,
};

// Re-export font trait
pub use font::FontSource;

// Re-export font bridge types
#[cfg(feature = "skrifa")]
pub use skrifa_bridge::{FontFace, SkrifaFontSource, SkrifaShape};

#[cfg(feature = "swash")]
pub use swash_bridge::{SwashFontSource, SwashShape};

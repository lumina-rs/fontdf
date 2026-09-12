//! Font atlas generation and data types.
//!
//! This module provides a high-level API for generating font atlases with
//! variable-size glyphs and efficient packing.
//!
//! # Example
//!
//! ```ignore
//! use fontdf::atlas::{FontAtlasGenerator, Charset};
//! use fontdf::ttf_parser_bridge::TtfFontSource;
//!
//! let face = ttf_parser::Face::parse(&font_data, 0)?;
//! let source = TtfFontSource::new(&face);
//!
//! let atlas = FontAtlasGenerator::new()
//!     .with_em_size(48.0)
//!     .generate(&source, Charset::Ascii)?;
//!
//! atlas.save("my-font")?;
//! ```

pub mod generator;
pub mod types;

// Re-export types
pub use generator::{Charset, FontAtlasGenerator, GeneratedAtlas, GlyphRequest};
pub use types::{
    ATLAS_FORMAT_VERSION, AtlasBounds, AtlasInfo, AtlasMetadata, FontMetricsEm, KerningPairEm,
    PackedGlyph, PageInfo,
};

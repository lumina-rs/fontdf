//! Font atlas generation and data types.
//!
//! This module provides a high-level API for generating font atlases with
//! variable-size glyphs and efficient packing.
//!
//! # Example
//!
//! ```no_run
//! # #[cfg(all(feature = "skrifa", feature = "image", feature = "json"))]
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! use fontdf::atlas::{Charset, FontAtlasGenerator};
//! use fontdf::skrifa_bridge::SkrifaFontSource;
//!
//! let font_data = std::fs::read("font.ttf")?;
//! let font = skrifa::FontRef::new(&font_data)?;
//! let source = SkrifaFontSource::new(&font);
//!
//! let mut atlas = FontAtlasGenerator::new()
//!     .with_em_size(48.0)
//!     .generate(&source, Charset::Ascii)?;
//!
//! atlas.save("my-font")?;
//! # Ok(())
//! # }
//! # #[cfg(not(all(feature = "skrifa", feature = "image", feature = "json")))]
//! # fn main() {}
//! ```

pub mod generator;
pub mod types;

// Re-export types
pub use generator::{Charset, FontAtlasGenerator, GeneratedAtlas, GlyphRequest};
pub use types::{
    ATLAS_FORMAT_VERSION, AtlasBounds, AtlasInfo, AtlasMetadata, FontMetricsEm, KerningPairEm,
    PackedGlyph, PageInfo,
};

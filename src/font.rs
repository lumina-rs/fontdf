//! Font source abstraction for atlas generation.
//!
//! This module provides the [`FontSource`] trait which abstracts over different
//! font parsing backends (swash, ttf-parser, etc.) to enable generic atlas generation.
//!
//! # Example
//!
//! ```ignore
//! use fontdf::font::FontSource;
//! use fontdf::ttf_parser_bridge::TtfFontSource;
//! use ttf_parser::Face;
//!
//! let data = std::fs::read("font.ttf")?;
//! let face = Face::parse(&data, 0)?;
//! let source = TtfFontSource::new(&face);
//!
//! // Use the generic interface
//! let metrics = source.metrics();
//! let glyph_id = source.glyph_id('A').unwrap();
//! let outline = source.outline(glyph_id).unwrap();
//! ```

use crate::math::{Rect, Shape};
use crate::metrics::FontMetrics;

/// Trait for font data sources.
///
/// This trait abstracts over different font parsing backends, allowing the
/// atlas generator to work with any font source that implements it.
///
/// All measurements are in font units unless otherwise specified.
/// Use [`FontMetrics::scaled`] to convert to pixel measurements.
///
/// The `Sync` bound lets atlas generation fan glyphs out across a thread pool
/// under the `rayon` feature. A font source is a read-only view of font data,
/// so every backend in this crate already satisfies it; an implementor that
/// needs interior mutability should use a `Sync` cell type such as `Mutex`.
pub trait FontSource: Sync {
    /// Get font-level metrics.
    ///
    /// Returns metrics including units_per_em, ascender, descender, etc.
    fn metrics(&self) -> FontMetrics;

    /// Get units per em.
    ///
    /// This is the number of font units per em-square and is used to
    /// convert between font units and other measurements.
    fn units_per_em(&self) -> u16;

    /// Map a character to a glyph ID.
    ///
    /// Returns `None` if the character is not present in the font.
    fn glyph_id(&self, c: char) -> Option<u16>;

    /// Get the horizontal advance width for a glyph.
    ///
    /// Returns the advance width in font units, or `None` if the glyph
    /// doesn't exist or has no horizontal metrics.
    fn advance(&self, glyph_id: u16) -> Option<u16>;

    /// Get the bounding box for a glyph.
    ///
    /// Returns the tight bounding box in font units (Y-up coordinate system),
    /// or `None` if the glyph has no outline (e.g., space character).
    fn bounds(&self, glyph_id: u16) -> Option<Rect>;

    /// Extract a glyph's outline as a Shape.
    ///
    /// Returns the outline in font units (Y-up coordinate system),
    /// or `None` if the glyph has no outline (e.g., space character).
    fn outline(&self, glyph_id: u16) -> Option<Shape>;

    /// Get kerning between two glyphs.
    ///
    /// Returns the horizontal kerning adjustment in font units (typically negative
    /// for tightening), or `None` if no kerning exists for this pair.
    fn kerning(&self, left: u16, right: u16) -> Option<i16>;

    /// Get the advance width in em units (normalized to 0-1 range per em).
    fn advance_em(&self, glyph_id: u16) -> Option<f32> {
        let advance = self.advance(glyph_id)?;
        Some(advance as f32 / self.units_per_em() as f32)
    }

    /// Get the bounding box in em units.
    fn bounds_em(&self, glyph_id: u16) -> Option<Rect> {
        let bounds = self.bounds(glyph_id)?;
        let scale = 1.0 / self.units_per_em() as f32;
        Some(Rect::new(
            crate::math::Point2::new(bounds.min.x * scale, bounds.min.y * scale),
            crate::math::Point2::new(bounds.max.x * scale, bounds.max.y * scale),
        ))
    }

    /// Get kerning in em units.
    fn kerning_em(&self, left: u16, right: u16) -> Option<f32> {
        let kern = self.kerning(left, right)?;
        Some(kern as f32 / self.units_per_em() as f32)
    }
}

#[cfg(test)]
mod tests {
    // Tests require font implementations, see bridge modules
}

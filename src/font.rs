//! Font source abstraction for atlas generation.
//!
//! This module provides the [`FontSource`] trait which abstracts over different
//! font parsing backends (`skrifa`, `swash`, or custom sources) to enable generic
//! atlas generation.
//!
//! # Example
//!
//! ```no_run
//! # #[cfg(feature = "skrifa")]
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! use fontdf::font::FontSource;
//! use fontdf::skrifa_bridge::SkrifaFontSource;
//! use skrifa::FontRef;
//!
//! let data = std::fs::read("font.ttf")?;
//! let font = FontRef::new(&data)?;
//! let source = SkrifaFontSource::new(&font);
//!
//! let _metrics = source.metrics();
//! if let Some(glyph_id) = source.glyph_id('A') {
//!     let _outline = source.outline(glyph_id);
//! }
//! # Ok(())
//! # }
//! # #[cfg(not(feature = "skrifa"))]
//! # fn main() {}
//! ```

use crate::math::{Rect, Shape};
use crate::metrics::{FontMetrics, KerningPair};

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

    /// Number of glyphs in the font.
    ///
    /// Valid glyph ids are `0..glyph_count()`. This is what makes "every glyph
    /// in the font" expressible, which a `cmap` walk cannot express: a ligature
    /// or a positional form is reachable only through shaping.
    fn glyph_count(&self) -> u16;

    /// Every `(codepoint, glyph_id)` pair the font's character map defines.
    ///
    /// Used to label glyphs with the characters that reach them, so an atlas
    /// built from glyph ids is still readable by a consumer that starts from
    /// text. The mapping is many-to-one: several codepoints commonly share a
    /// glyph, and glyphs only shaping can select appear in no pair at all.
    ///
    /// The default returns nothing, which costs only those labels. A backend
    /// that can walk its `cmap` should override it. The order is unspecified.
    fn cmap_entries(&self) -> Vec<(u32, u16)> {
        Vec::new()
    }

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

    /// Every kerning pair among `glyphs` that has a non-zero adjustment.
    ///
    /// The default implementation asks [`kerning`](Self::kerning) about every
    /// combination, which is O(n²) in the glyph count: fine for a Latin charset,
    /// but a full CJK one is hundreds of millions of queries. A backend that can
    /// enumerate its kerning tables should override this.
    ///
    /// Duplicate glyph ids in `glyphs` yield a pair once, not once per occurrence.
    /// The order of the returned pairs is unspecified; sort them if it matters.
    fn kerning_pairs(&self, glyphs: &[u16]) -> Vec<KerningPair> {
        let mut unique: Vec<u16> = glyphs.to_vec();
        unique.sort_unstable();
        unique.dedup();

        let row = |&left: &u16| -> Vec<KerningPair> {
            unique
                .iter()
                .filter_map(|&right| {
                    let value = self.kerning(left, right)?;
                    (value != 0).then(|| KerningPair::new(left, right, value))
                })
                .collect()
        };

        // Glyphs are independent, so the outer loop splits across the pool.
        #[cfg(feature = "rayon")]
        {
            use rayon::prelude::*;
            unique.par_iter().flat_map_iter(row).collect()
        }
        #[cfg(not(feature = "rayon"))]
        {
            unique.iter().flat_map(row).collect()
        }
    }

    /// Get the advance width in em units (normalized to 0-1 range per em).
    fn advance_em(&self, glyph_id: u16) -> Option<f32> {
        let upem = self.units_per_em();
        if upem == 0 {
            return None;
        }
        let advance = self.advance(glyph_id)?;
        Some(advance as f32 / upem as f32)
    }

    /// Get the bounding box in em units.
    fn bounds_em(&self, glyph_id: u16) -> Option<Rect> {
        let upem = self.units_per_em();
        if upem == 0 {
            return None;
        }
        let bounds = self.bounds(glyph_id)?;
        let scale = 1.0 / upem as f32;
        Some(Rect::new(
            crate::math::Point2::new(bounds.min.x * scale, bounds.min.y * scale),
            crate::math::Point2::new(bounds.max.x * scale, bounds.max.y * scale),
        ))
    }

    /// Get kerning in em units.
    fn kerning_em(&self, left: u16, right: u16) -> Option<f32> {
        let upem = self.units_per_em();
        if upem == 0 {
            return None;
        }
        let kern = self.kerning(left, right)?;
        Some(kern as f32 / upem as f32)
    }
}

#[cfg(test)]
mod tests {
    // Tests require font implementations, see bridge modules
}

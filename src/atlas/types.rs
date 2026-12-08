//! Data types for font atlas metadata and bounds.
//!
//! These types follow msdf-atlas-gen semantics with Rust snake_case naming.
//! They are designed for trivial text rendering at any font size.

use crate::core::PlaneBounds;

/// Glyph location in an atlas page, in pixels.
///
/// Uses bottom-left origin to match msdf-atlas-gen convention.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct AtlasBounds {
    /// Left edge in pixels
    pub left: f32,
    /// Bottom edge in pixels
    pub bottom: f32,
    /// Right edge in pixels
    pub right: f32,
    /// Top edge in pixels
    pub top: f32,
}

impl AtlasBounds {
    /// Create new atlas bounds.
    #[inline]
    pub const fn new(left: f32, bottom: f32, right: f32, top: f32) -> Self {
        Self {
            left,
            bottom,
            right,
            top,
        }
    }

    /// Create atlas bounds from position and size.
    #[inline]
    pub fn from_pos_size(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            left: x,
            bottom: y,
            right: x + width,
            top: y + height,
        }
    }

    /// Width in pixels.
    #[inline]
    pub fn width(&self) -> f32 {
        self.right - self.left
    }

    /// Height in pixels.
    #[inline]
    pub fn height(&self) -> f32 {
        self.top - self.bottom
    }

    /// Compute UV coordinates for this region.
    ///
    /// Returns `[u0, v0, u1, v1]` in 0-1 range.
    pub fn uv(&self, atlas_width: u32, atlas_height: u32) -> [f32; 4] {
        if atlas_width == 0 || atlas_height == 0 {
            return [0.0; 4];
        }
        [
            self.left / atlas_width as f32,
            self.bottom / atlas_height as f32,
            self.right / atlas_width as f32,
            self.top / atlas_height as f32,
        ]
    }
}

impl Default for AtlasBounds {
    fn default() -> Self {
        Self {
            left: 0.0,
            bottom: 0.0,
            right: 0.0,
            top: 0.0,
        }
    }
}

/// Complete glyph data for text rendering.
///
/// A glyph is identified by its [`glyph_id`](Self::glyph_id), not by a
/// codepoint: shaping (HarfBuzz, rustybuzz, swash, parley) consumes a string and
/// emits glyph ids, and a ligature, a positional form or a stylistic alternate
/// has no codepoint pointing at it. See [`codepoints`](Self::codepoints) for the
/// other direction.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PackedGlyph {
    /// Glyph id within the font. The key for this entry.
    pub glyph_id: u16,
    /// Every codepoint in the requested charset that maps to this glyph, in
    /// charset order.
    ///
    /// A label for consumers doing their own simple layout, not a key: several
    /// codepoints commonly reach one glyph (U+0020 and U+00A0, U+002D and
    /// U+00AD), and a glyph the `cmap` does not reach has none at all, which is
    /// why this is a list and may be empty.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Vec::is_empty")
    )]
    pub codepoints: Vec<u32>,
    /// Horizontal advance in em units
    pub advance: f32,
    /// Quad positioning relative to pen/baseline (em units)
    pub plane_bounds: PlaneBounds,
    /// Location in atlas texture (pixels)
    pub atlas_bounds: AtlasBounds,
    /// Which atlas page this glyph is on (0 for single-page atlases)
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "is_zero"))]
    pub page: u32,
}

#[cfg(feature = "serde")]
fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl PackedGlyph {
    /// Check if this glyph has a visual representation.
    ///
    /// Returns false for glyphs like space that have no outline.
    pub fn has_outline(&self) -> bool {
        self.atlas_bounds.width() > 0.0 && self.atlas_bounds.height() > 0.0
    }

    /// Whether this glyph is the one the charset reached through `c`.
    pub fn covers_char(&self, c: char) -> bool {
        self.codepoints.contains(&(c as u32))
    }
}

/// Kerning pair adjustment.
///
/// Both glyphs are named by glyph id, matching the `kern` and GPOS tables.
///
/// These tables are for a consumer doing its own simple layout. Anything with a
/// real shaper applies kerning during shaping and ignores them.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct KerningPairEm {
    /// First glyph id
    pub first: u16,
    /// Second glyph id
    pub second: u16,
    /// Advance adjustment in em units (typically negative)
    pub advance: f32,
}

/// Atlas configuration and metrics.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct AtlasMetadata {
    /// Atlas page dimensions and format
    pub atlas: AtlasInfo,
    /// Font-level metrics in em units
    pub metrics: FontMetricsEm,
    /// All packed glyphs
    pub glyphs: Vec<PackedGlyph>,
    /// Kerning pairs (empty if none)
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Vec::is_empty")
    )]
    pub kerning: Vec<KerningPairEm>,
}

#[cfg(feature = "serde")]
impl AtlasMetadata {
    /// Serialize to JSON string.
    pub fn to_json(&self) -> crate::error::Result<String> {
        serde_json::to_string(self).map_err(|e| crate::error::Error::serialization(e.to_string()))
    }

    /// Serialize to pretty-printed JSON string.
    pub fn to_json_pretty(&self) -> crate::error::Result<String> {
        serde_json::to_string_pretty(self)
            .map_err(|e| crate::error::Error::serialization(e.to_string()))
    }

    /// Deserialize from a JSON string.
    pub fn from_json(json: &str) -> crate::error::Result<Self> {
        serde_json::from_str(json).map_err(|e| crate::error::Error::serialization(e.to_string()))
    }
}

/// Metadata layout version written by this crate.
///
/// Version 1 keys glyphs and kerning pairs by glyph id. A file with no `version`
/// field predates that and keys both by Unicode codepoint, so a loader that must
/// read old atlases can tell the two apart; `serde` deserializes the missing
/// field as 0.
pub const ATLAS_FORMAT_VERSION: u32 = 1;

/// Atlas format and page information.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct AtlasInfo {
    /// Metadata layout version; see [`ATLAS_FORMAT_VERSION`].
    #[cfg_attr(feature = "serde", serde(default))]
    pub version: u32,
    /// Distance field format ("sdf", "msdf", "mtsdf")
    pub format: String,
    /// SDF range in pixels
    pub sdf_range: f32,
    /// Pixels per em used during generation
    pub em_size: f32,
    /// Atlas pages (width, height per page)
    pub pages: Vec<PageInfo>,
}

/// Information about a single atlas page.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PageInfo {
    /// Page index
    pub index: u32,
    /// Width in pixels
    pub width: u32,
    /// Height in pixels
    pub height: u32,
    /// Image filename (relative)
    pub image: String,
}

/// Font-level metrics in em units.
///
/// All values are normalized so that 1.0 = 1 em.
/// To convert to pixels, multiply by font size.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FontMetricsEm {
    /// Line height (ascender - descender + line gap) in em units
    pub line_height: f32,
    /// Ascender in em units (positive, above baseline)
    pub ascender: f32,
    /// Descender in em units (negative, below baseline)
    pub descender: f32,
    /// Underline position in em units (negative, below baseline)
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub underline_y: Option<f32>,
    /// Underline thickness in em units
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub underline_thickness: Option<f32>,
}

impl FontMetricsEm {
    /// Create from raw font metrics.
    ///
    /// Returns zeroed metrics if `metrics.units_per_em` is zero.
    pub fn from_metrics(metrics: &crate::metrics::FontMetrics) -> Self {
        if metrics.units_per_em == 0 {
            return Self {
                line_height: 0.0,
                ascender: 0.0,
                descender: 0.0,
                underline_y: None,
                underline_thickness: None,
            };
        }
        let units = metrics.units_per_em as f32;
        Self {
            line_height: metrics.line_height() as f32 / units,
            ascender: metrics.ascender as f32 / units,
            descender: metrics.descender as f32 / units,
            underline_y: metrics
                .underline
                .as_ref()
                .map(|u| u.position as f32 / units),
            underline_thickness: metrics
                .underline
                .as_ref()
                .map(|u| u.thickness as f32 / units),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_atlas_bounds_basic() {
        let bounds = AtlasBounds::new(10.0, 20.0, 50.0, 80.0);
        assert!((bounds.width() - 40.0).abs() < 1e-6);
        assert!((bounds.height() - 60.0).abs() < 1e-6);
    }

    #[test]
    fn test_atlas_bounds_uv() {
        let bounds = AtlasBounds::new(64.0, 128.0, 96.0, 192.0);
        let uv = bounds.uv(512, 512);
        assert!((uv[0] - 0.125).abs() < 1e-6); // 64/512
        assert!((uv[1] - 0.25).abs() < 1e-6); // 128/512
        assert!((uv[2] - 0.1875).abs() < 1e-6); // 96/512
        assert!((uv[3] - 0.375).abs() < 1e-6); // 192/512
    }

    #[test]
    fn test_packed_glyph_has_outline() {
        let with_outline = PackedGlyph {
            glyph_id: 36,
            codepoints: vec![65],
            advance: 0.5,
            plane_bounds: PlaneBounds::new(0.0, 0.0, 0.5, 0.7),
            atlas_bounds: AtlasBounds::new(0.0, 0.0, 32.0, 48.0),
            page: 0,
        };
        assert!(with_outline.has_outline());
        assert!(with_outline.covers_char('A'));
        assert!(!with_outline.covers_char('B'));

        let without_outline = PackedGlyph {
            glyph_id: 1,
            codepoints: vec![32, 160], // space and no-break space share a glyph
            advance: 0.25,
            plane_bounds: PlaneBounds::default(),
            atlas_bounds: AtlasBounds::default(),
            page: 0,
        };
        assert!(!without_outline.has_outline());
        assert!(without_outline.covers_char('\u{00A0}'));
    }

    /// A glyph a shaper selected has no codepoint at all; it must still be a
    /// legal entry, and it must not claim to cover any character.
    #[test]
    fn glyph_without_codepoints_is_addressable() {
        let ligature = PackedGlyph {
            glyph_id: 2048,
            codepoints: Vec::new(),
            advance: 0.6,
            plane_bounds: PlaneBounds::new(0.0, 0.0, 0.6, 0.7),
            atlas_bounds: AtlasBounds::new(0.0, 0.0, 40.0, 48.0),
            page: 0,
        };
        assert!(ligature.has_outline());
        assert!(!ligature.covers_char('f'));
    }
}

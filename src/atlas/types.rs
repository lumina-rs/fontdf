//! Data types for the new atlas format.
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
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PackedGlyph {
    /// Unicode codepoint
    pub codepoint: u32,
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
}

/// Kerning pair adjustment.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct KerningPairEm {
    /// First glyph codepoint
    pub first: u32,
    /// Second glyph codepoint
    pub second: u32,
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
}

/// Atlas format and page information.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct AtlasInfo {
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
    pub fn from_metrics(metrics: &crate::metrics::FontMetrics) -> Self {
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
            codepoint: 65,
            advance: 0.5,
            plane_bounds: PlaneBounds::new(0.0, 0.0, 0.5, 0.7),
            atlas_bounds: AtlasBounds::new(0.0, 0.0, 32.0, 48.0),
            page: 0,
        };
        assert!(with_outline.has_outline());

        let without_outline = PackedGlyph {
            codepoint: 32, // space
            advance: 0.25,
            plane_bounds: PlaneBounds::default(),
            atlas_bounds: AtlasBounds::default(),
            page: 0,
        };
        assert!(!without_outline.has_outline());
    }
}

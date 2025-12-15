//! Simple atlas packing utilities.
//!
//! This module provides basic atlas packing for pre-generating SDF font atlases.
//! For runtime atlas management with dynamic updates, consider implementing your
//! own solution with LRU eviction and GPU texture management.

use crate::error::{Error, Result};
use crate::math::Rect;
use crate::metrics::{FontMetrics, KerningPair};

/// A simple shelf-based atlas packer.
///
/// This is suitable for offline atlas generation. For runtime use with
/// dynamic glyph addition, consider a more sophisticated implementation.
#[derive(Debug)]
pub struct SimpleAtlas {
    /// Atlas width in pixels
    width: u32,
    /// Atlas height in pixels
    height: u32,
    /// Current shelf Y position
    shelf_y: u32,
    /// Current shelf height
    shelf_height: u32,
    /// Current X position within shelf
    cursor_x: u32,
    /// Padding between glyphs
    padding: u32,
    /// Pixel data
    data: Vec<u8>,
    /// Bytes per pixel (1 for SDF, 3 for MSDF, 4 for MTSDF)
    channels: usize,
}

/// A region within an atlas.
#[derive(Debug, Clone, Copy)]
pub struct AtlasRegion {
    /// X position in pixels
    pub x: u32,
    /// Y position in pixels
    pub y: u32,
    /// Width in pixels
    pub width: u32,
    /// Height in pixels
    pub height: u32,
}

impl AtlasRegion {
    /// Get UV coordinates for this region (0.0 to 1.0).
    pub fn uvs(&self, atlas_width: u32, atlas_height: u32) -> [f32; 4] {
        let u0 = self.x as f32 / atlas_width as f32;
        let v0 = self.y as f32 / atlas_height as f32;
        let u1 = (self.x + self.width) as f32 / atlas_width as f32;
        let v1 = (self.y + self.height) as f32 / atlas_height as f32;
        [u0, v0, u1, v1]
    }

    /// Convert to a Rect.
    pub fn to_rect(&self) -> Rect {
        Rect::from_pos_size(
            self.x as f32,
            self.y as f32,
            self.width as f32,
            self.height as f32,
        )
    }

    /// Convert to serializable AtlasRegionData with UV coordinates.
    pub fn to_data(&self, atlas_width: u32, atlas_height: u32) -> AtlasRegionData {
        let [u0, v0, u1, v1] = self.uvs(atlas_width, atlas_height);
        AtlasRegionData {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
            uv: [u0, v0, u1, v1],
        }
    }
}

/// Serializable atlas region data with pre-computed UV coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct AtlasRegionData {
    /// X position in pixels
    pub x: u32,
    /// Y position in pixels
    pub y: u32,
    /// Width in pixels
    pub width: u32,
    /// Height in pixels
    pub height: u32,
    /// UV coordinates [u0, v0, u1, v1] (0.0 to 1.0)
    pub uv: [f32; 4],
}

/// Glyph data for structured atlas output.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct GlyphData {
    /// Unicode codepoint
    pub codepoint: u32,
    /// The character as a string (handles multi-byte UTF-8)
    pub character: String,
    /// Raw glyph ID from the font
    pub glyph_id: u16,
    /// Atlas region (None for space and other non-visual glyphs)
    pub region: Option<AtlasRegionData>,
    /// Horizontal advance in pixels
    pub advance: f32,
    /// Horizontal bearing (left side bearing) in pixels
    pub bearing_x: f32,
    /// Vertical bearing (top of glyph relative to baseline) in pixels
    pub bearing_y: f32,
}

/// Complete atlas data for serialization.
///
/// This structure contains all information needed to render text using
/// the generated atlas, including font metrics and optional kerning data.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct AtlasData {
    /// Atlas width in pixels
    pub width: u32,
    /// Atlas height in pixels
    pub height: u32,
    /// Glyph cell size in pixels
    pub glyph_size: u32,
    /// Distance field range in pixels
    pub range: f32,
    /// Distance field format (sdf, msdf, mtsdf)
    pub format: String,
    /// Font-level metrics
    pub font_metrics: FontMetrics,
    /// Per-glyph data
    pub glyphs: Vec<GlyphData>,
    /// Kerning pairs (empty if kerning not requested)
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Vec::is_empty"))]
    pub kerning: Vec<KerningPair>,
}

#[cfg(feature = "serde")]
impl AtlasData {
    /// Serialize to JSON string.
    pub fn to_json(&self) -> Result<String> {
        serde_json::to_string(self).map_err(|e| Error::serialization(e.to_string()))
    }

    /// Serialize to pretty-printed JSON string.
    pub fn to_json_pretty(&self) -> Result<String> {
        serde_json::to_string_pretty(self).map_err(|e| Error::serialization(e.to_string()))
    }
}

/// Builder for constructing AtlasData incrementally.
///
/// # Example
///
/// ```ignore
/// use fontdf::atlas::AtlasDataBuilder;
/// use fontdf::metrics::FontMetrics;
///
/// let metrics = FontMetrics { /* ... */ };
/// let atlas_data = AtlasDataBuilder::new(512, 512, 48, 4.0, "msdf")
///     .font_metrics(metrics)
///     .add_glyph(glyph_data)
///     .kerning(kerning_pairs)
///     .build();
/// ```
#[derive(Debug)]
pub struct AtlasDataBuilder {
    width: u32,
    height: u32,
    glyph_size: u32,
    range: f32,
    format: String,
    font_metrics: Option<FontMetrics>,
    glyphs: Vec<GlyphData>,
    kerning: Vec<KerningPair>,
}

impl AtlasDataBuilder {
    /// Create a new builder with required atlas parameters.
    pub fn new(width: u32, height: u32, glyph_size: u32, range: f32, format: impl Into<String>) -> Self {
        Self {
            width,
            height,
            glyph_size,
            range,
            format: format.into(),
            font_metrics: None,
            glyphs: Vec::new(),
            kerning: Vec::new(),
        }
    }

    /// Set font metrics.
    pub fn font_metrics(mut self, metrics: FontMetrics) -> Self {
        self.font_metrics = Some(metrics);
        self
    }

    /// Add a glyph to the atlas data.
    pub fn add_glyph(mut self, glyph: GlyphData) -> Self {
        self.glyphs.push(glyph);
        self
    }

    /// Add multiple glyphs to the atlas data.
    pub fn add_glyphs(mut self, glyphs: impl IntoIterator<Item = GlyphData>) -> Self {
        self.glyphs.extend(glyphs);
        self
    }

    /// Set kerning pairs.
    pub fn kerning(mut self, pairs: Vec<KerningPair>) -> Self {
        self.kerning = pairs;
        self
    }

    /// Build the AtlasData.
    ///
    /// # Panics
    ///
    /// Panics if font_metrics was not set.
    pub fn build(self) -> AtlasData {
        AtlasData {
            width: self.width,
            height: self.height,
            glyph_size: self.glyph_size,
            range: self.range,
            format: self.format,
            font_metrics: self.font_metrics.expect("font_metrics must be set"),
            glyphs: self.glyphs,
            kerning: self.kerning,
        }
    }

    /// Build the AtlasData, returning an error if font_metrics is not set.
    pub fn try_build(self) -> Result<AtlasData> {
        let font_metrics = self.font_metrics.ok_or_else(|| {
            Error::invalid_argument("font_metrics must be set before building AtlasData")
        })?;

        Ok(AtlasData {
            width: self.width,
            height: self.height,
            glyph_size: self.glyph_size,
            range: self.range,
            format: self.format,
            font_metrics,
            glyphs: self.glyphs,
            kerning: self.kerning,
        })
    }
}

impl SimpleAtlas {
    /// Create a new atlas with the given size.
    ///
    /// # Arguments
    /// * `width` - Atlas width in pixels
    /// * `height` - Atlas height in pixels
    /// * `channels` - Bytes per pixel (1, 3, or 4)
    /// * `padding` - Padding between glyphs
    pub fn new(width: u32, height: u32, channels: usize, padding: u32) -> Self {
        let data = vec![0u8; (width * height) as usize * channels];
        Self {
            width,
            height,
            shelf_y: padding,
            shelf_height: 0,
            cursor_x: padding,
            padding,
            data,
            channels,
        }
    }

    /// Get the atlas dimensions.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Try to allocate a region for a glyph.
    ///
    /// Returns an error if the atlas is full.
    pub fn allocate(&mut self, width: u32, height: u32) -> Result<AtlasRegion> {
        let padded_width = width + self.padding;
        let padded_height = height + self.padding;

        // Check if we need a new shelf
        if self.cursor_x + padded_width > self.width {
            // Start new shelf
            self.shelf_y += self.shelf_height + self.padding;
            self.shelf_height = 0;
            self.cursor_x = self.padding;
        }

        // Check if we have vertical space
        if self.shelf_y + padded_height > self.height {
            return Err(Error::atlas_full(width, height));
        }

        let region = AtlasRegion {
            x: self.cursor_x,
            y: self.shelf_y,
            width,
            height,
        };

        self.cursor_x += padded_width;
        self.shelf_height = self.shelf_height.max(padded_height);

        Ok(region)
    }

    /// Insert bitmap data at a region.
    ///
    /// Returns an error if the bitmap dimensions don't match the region or channel count.
    pub fn insert(&mut self, region: &AtlasRegion, data: &[u8]) -> Result<()> {
        let expected_size = (region.width * region.height) as usize * self.channels;
        if data.len() != expected_size {
            return Err(Error::atlas_size_mismatch(expected_size, data.len()));
        }

        for y in 0..region.height {
            let src_offset = (y * region.width) as usize * self.channels;
            let dst_offset = ((region.y + y) * self.width + region.x) as usize * self.channels;
            let row_size = region.width as usize * self.channels;

            self.data[dst_offset..dst_offset + row_size]
                .copy_from_slice(&data[src_offset..src_offset + row_size]);
        }

        Ok(())
    }

    /// Get the raw atlas data.
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Consume the atlas and return the raw data.
    pub fn into_data(self) -> Vec<u8> {
        self.data
    }

    /// Get the number of channels.
    pub fn channels(&self) -> usize {
        self.channels
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_atlas_allocate() {
        let mut atlas = SimpleAtlas::new(256, 256, 3, 2);

        let r1 = atlas.allocate(32, 32).expect("first allocation should succeed");
        assert_eq!(r1.x, 2); // padding
        assert_eq!(r1.y, 2); // padding

        let r2 = atlas.allocate(32, 32).expect("second allocation should succeed");
        assert_eq!(r2.x, 36); // 2 + 32 + 2
    }

    #[test]
    fn test_atlas_new_shelf() {
        let mut atlas = SimpleAtlas::new(100, 256, 1, 2);

        // Fill first shelf
        atlas.allocate(30, 20).expect("allocation 1");
        atlas.allocate(30, 20).expect("allocation 2");
        atlas.allocate(30, 20).expect("allocation 3");

        // Should wrap to new shelf
        let r = atlas.allocate(30, 20).expect("allocation 4 (new shelf)");
        assert_eq!(r.x, 2);
        assert!(r.y > 20);
    }

    #[test]
    fn test_atlas_full() {
        let mut atlas = SimpleAtlas::new(64, 64, 1, 0);

        // Should succeed
        atlas.allocate(64, 64).expect("should fit exactly");

        // Should fail - atlas is full
        let result = atlas.allocate(1, 1);
        assert!(result.is_err());
    }

    #[test]
    fn test_insert_size_mismatch() {
        let mut atlas = SimpleAtlas::new(64, 64, 1, 0);
        let region = atlas.allocate(8, 8).expect("allocation");

        // Wrong size data
        let bad_data = vec![0u8; 32]; // Should be 64 (8*8*1)
        let result = atlas.insert(&region, &bad_data);
        assert!(result.is_err());

        // Correct size data
        let good_data = vec![0u8; 64];
        atlas.insert(&region, &good_data).expect("insert should succeed");
    }
}

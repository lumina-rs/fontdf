//! High-level font atlas generator.
//!
//! This module provides a batteries-included API for generating complete font atlases
//! with variable-size glyphs and tight packing.
//!
//! # Example
//!
//! ```ignore
//! use fontdf::atlas::{FontAtlasGenerator, Charset};
//! use fontdf::ttf_parser_bridge::TtfFontSource;
//! use fontdf::DistanceFieldFormat;
//!
//! let font_data = std::fs::read("font.ttf")?;
//! let face = ttf_parser::Face::parse(&font_data, 0)?;
//! let source = TtfFontSource::new(&face);
//!
//! let atlas = FontAtlasGenerator::new()
//!     .with_format(DistanceFieldFormat::Mtsdf)
//!     .with_em_size(48.0)
//!     .with_range(4.0)
//!     .generate(&source, Charset::Ascii)?;
//!
//! atlas.save("my-font")?;
//! ```

use std::path::Path;

use crate::core::{Bitmap, DistanceFieldFormat, MsdfGenerator, PlaneBounds};
use crate::error::{Error, Result};
use crate::font::FontSource;
use crate::math::Point2;
use crate::packing::{MultiPagePacker, PackedRect, Packing};

use super::types::{
    AtlasBounds, AtlasInfo, AtlasMetadata, FontMetricsEm, KerningPairEm, PackedGlyph, PageInfo,
};

/// Internal data structure for glyph generation.
struct GlyphGenData {
    codepoint: u32,
    glyph_id: u16,
    advance_em: f32,
    bitmap: Bitmap,
    plane_bounds: PlaneBounds,
}

/// Character set specification for atlas generation.
#[derive(Debug, Clone)]
pub enum Charset {
    /// ASCII printable characters (32-126)
    Ascii,
    /// ASCII + Latin-1 Supplement (32-255)
    Latin1,
    /// Custom character list
    Custom(Vec<char>),
    /// Unicode ranges (inclusive)
    Ranges(Vec<std::ops::RangeInclusive<char>>),
}

impl Charset {
    /// Get all characters in this charset.
    pub fn chars(&self) -> Vec<char> {
        match self {
            Charset::Ascii => (' '..='~').collect(),
            Charset::Latin1 => (' '..='\u{00FF}').filter(|c| !c.is_control() || *c == ' ').collect(),
            Charset::Custom(chars) => chars.clone(),
            Charset::Ranges(ranges) => {
                ranges.iter().flat_map(|r| r.clone()).collect()
            }
        }
    }

    /// Create a charset from a string of characters.
    pub fn from_string(s: &str) -> Self {
        Charset::Custom(s.chars().collect())
    }
}

impl Default for Charset {
    fn default() -> Self {
        Charset::Ascii
    }
}

/// Font atlas generator with builder pattern.
///
/// This is the main entry point for generating font atlases with variable-size
/// glyphs and efficient packing.
#[derive(Debug, Clone)]
pub struct FontAtlasGenerator {
    format: DistanceFieldFormat,
    em_size: f32,
    range: f32,
    packing: Packing,
    max_width: u32,
    max_height: u32,
    padding: u32,
    include_kerning: bool,
}

impl Default for FontAtlasGenerator {
    fn default() -> Self {
        Self::new()
    }
}

impl FontAtlasGenerator {
    /// Create a new atlas generator with default settings.
    ///
    /// Defaults:
    /// - Format: MTSDF
    /// - Em size: 48 pixels
    /// - Range: 4 pixels
    /// - Packing: Skyline
    /// - Max size: 2048x2048
    /// - Padding: 1 pixel
    /// - Kerning: enabled
    pub fn new() -> Self {
        Self {
            format: DistanceFieldFormat::Mtsdf,
            em_size: 48.0,
            range: 4.0,
            packing: Packing::Skyline,
            max_width: 2048,
            max_height: 2048,
            padding: 1,
            include_kerning: true,
        }
    }

    /// Set the distance field format.
    pub fn with_format(mut self, format: DistanceFieldFormat) -> Self {
        self.format = format;
        self
    }

    /// Set the pixels per em (glyph size).
    pub fn with_em_size(mut self, pixels: f32) -> Self {
        self.em_size = pixels;
        self
    }

    /// Set the SDF range in pixels.
    pub fn with_range(mut self, range: f32) -> Self {
        self.range = range;
        self
    }

    /// Set the packing algorithm.
    pub fn with_packing(mut self, packing: Packing) -> Self {
        self.packing = packing;
        self
    }

    /// Set the maximum atlas page size.
    pub fn with_max_size(mut self, width: u32, height: u32) -> Self {
        self.max_width = width;
        self.max_height = height;
        self
    }

    /// Set padding between glyphs.
    pub fn with_padding(mut self, padding: u32) -> Self {
        self.padding = padding;
        self
    }

    /// Set whether to include kerning data.
    pub fn with_kerning(mut self, include: bool) -> Self {
        self.include_kerning = include;
        self
    }

    /// Generate an atlas from a font source and character set.
    pub fn generate(
        &self,
        font: &impl FontSource,
        charset: Charset,
    ) -> Result<GeneratedAtlas> {
        let chars = charset.chars();
        let metrics = font.metrics();
        let units_per_em = font.units_per_em() as f32;

        let generator = MsdfGenerator::new();
        let mut packer = MultiPagePacker::new(
            self.packing,
            self.max_width,
            self.max_height,
            self.padding,
        );

        // First pass: generate all glyph bitmaps and collect data
        let mut glyph_data: Vec<GlyphGenData> = Vec::new();

        for c in &chars {
            let Some(glyph_id) = font.glyph_id(*c) else {
                continue;
            };

            let advance_em = font.advance(glyph_id)
                .map(|a| a as f32 / units_per_em)
                .unwrap_or(0.0);

            // Get glyph bounds in em units
            let bounds_em = font.bounds_em(glyph_id);

            // Get outline and generate SDF
            if let Some(mut shape) = font.outline(glyph_id) {
                // Scale shape from font units to em units
                let scale = 1.0 / units_per_em;
                for contour in &mut shape.contours {
                    for edge in &mut contour.edges {
                        *edge = scale_edge(edge, scale);
                    }
                }

                if let Some(bounds) = bounds_em {
                    let result = generator.generate_glyph(
                        &mut shape,
                        bounds,
                        self.em_size,
                        self.range,
                        self.format,
                    );

                    glyph_data.push(GlyphGenData {
                        codepoint: *c as u32,
                        glyph_id,
                        advance_em,
                        bitmap: result.bitmap,
                        plane_bounds: result.plane_bounds,
                    });
                }
            } else {
                // Glyph with no outline (e.g., space)
                glyph_data.push(GlyphGenData {
                    codepoint: *c as u32,
                    glyph_id,
                    advance_em,
                    bitmap: Bitmap::new(0, 0, self.format),
                    plane_bounds: PlaneBounds::default(),
                });
            }
        }

        // Second pass: pack all glyphs
        let mut packed_glyphs: Vec<(GlyphGenData, Option<PackedRect>)> = Vec::new();

        for data in glyph_data {
            if data.bitmap.width() > 0 && data.bitmap.height() > 0 {
                let rect = packer.pack(data.bitmap.width(), data.bitmap.height())?;
                packed_glyphs.push((data, Some(rect)));
            } else {
                packed_glyphs.push((data, None));
            }
        }

        // Build atlas pages
        let page_sizes = packer.used_sizes();
        let mut pages: Vec<Bitmap> = page_sizes
            .iter()
            .map(|_| {
                // Create page with max dimensions (we'll trim or use actual packed area)
                // Bitmap::new already initializes to 128 (zero distance encoding)
                Bitmap::new(self.max_width, self.max_height, self.format)
            })
            .collect();

        // If no pages were created (empty charset), create one empty page
        if pages.is_empty() {
            pages.push(Bitmap::new(1, 1, self.format));
        }

        // Copy glyph bitmaps to atlas pages
        for (data, rect) in &packed_glyphs {
            if let Some(rect) = rect {
                let page = &mut pages[rect.page as usize];
                copy_bitmap_to_atlas(page, &data.bitmap, rect.x, rect.y);
            }
        }

        // Build metadata
        let format_str = match self.format {
            DistanceFieldFormat::Sdf => "sdf",
            DistanceFieldFormat::Msdf => "msdf",
            DistanceFieldFormat::Mtsdf => "mtsdf",
        };

        let page_infos: Vec<PageInfo> = pages
            .iter()
            .enumerate()
            .map(|(i, _)| PageInfo {
                index: i as u32,
                width: self.max_width,
                height: self.max_height,
                image: String::new(), // Will be set when saving
            })
            .collect();

        let glyphs: Vec<PackedGlyph> = packed_glyphs
            .iter()
            .map(|(data, rect)| {
                let atlas_bounds = rect.map(|r| AtlasBounds::from_pos_size(
                    r.x as f32,
                    r.y as f32,
                    r.width as f32,
                    r.height as f32,
                )).unwrap_or_default();

                PackedGlyph {
                    codepoint: data.codepoint,
                    advance: data.advance_em,
                    plane_bounds: data.plane_bounds,
                    atlas_bounds,
                    page: rect.map(|r| r.page).unwrap_or(0),
                }
            })
            .collect();

        // Extract kerning if requested
        let kerning = if self.include_kerning {
            self.extract_kerning(font, &packed_glyphs, units_per_em)
        } else {
            Vec::new()
        };

        let metadata = AtlasMetadata {
            atlas: AtlasInfo {
                format: format_str.to_string(),
                sdf_range: self.range,
                em_size: self.em_size,
                pages: page_infos,
            },
            metrics: FontMetricsEm::from_metrics(&metrics),
            glyphs,
            kerning,
        };

        Ok(GeneratedAtlas { pages, metadata })
    }

    /// Extract kerning pairs for the generated glyphs.
    fn extract_kerning(
        &self,
        font: &impl FontSource,
        glyphs: &[(GlyphGenData, Option<PackedRect>)],
        units_per_em: f32,
    ) -> Vec<KerningPairEm> {
        let mut kerning = Vec::new();

        // Build glyph ID to codepoint map
        let glyph_ids: Vec<(u16, u32)> = glyphs
            .iter()
            .map(|(data, _)| (data.glyph_id, data.codepoint))
            .collect();

        // Query all pairs
        for &(left_id, left_cp) in &glyph_ids {
            for &(right_id, right_cp) in &glyph_ids {
                if let Some(kern) = font.kerning(left_id, right_id) {
                    if kern != 0 {
                        kerning.push(KerningPairEm {
                            first: left_cp,
                            second: right_cp,
                            advance: kern as f32 / units_per_em,
                        });
                    }
                }
            }
        }

        kerning
    }
}

/// A fully generated atlas ready for export.
#[derive(Debug)]
pub struct GeneratedAtlas {
    pages: Vec<Bitmap>,
    metadata: AtlasMetadata,
}

impl GeneratedAtlas {
    /// Number of atlas pages.
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// Get a specific page's bitmap.
    pub fn page(&self, index: usize) -> Option<&Bitmap> {
        self.pages.get(index)
    }

    /// Get the metadata.
    pub fn metadata(&self) -> &AtlasMetadata {
        &self.metadata
    }

    /// Get mutable metadata (for setting image paths before saving).
    pub fn metadata_mut(&mut self) -> &mut AtlasMetadata {
        &mut self.metadata
    }

    /// Look up a glyph by codepoint.
    pub fn get_glyph(&self, codepoint: u32) -> Option<&PackedGlyph> {
        self.metadata.glyphs.iter().find(|g| g.codepoint == codepoint)
    }

    /// Save atlas to files.
    ///
    /// Creates `{base_name}.json` and `{base_name}_0.png`, `{base_name}_1.png`, etc.
    #[cfg(feature = "image")]
    pub fn save(&mut self, base_name: impl AsRef<Path>) -> Result<()> {
        use image::{ImageBuffer, Rgba, Rgb, Luma};

        let base = base_name.as_ref();
        let base_str = base.to_string_lossy();

        // Save each page
        for (i, page) in self.pages.iter().enumerate() {
            let image_name = format!("{}_{}.png", base_str, i);
            let image_path = base.with_file_name(&image_name);

            // Update metadata with image filename
            if let Some(page_info) = self.metadata.atlas.pages.get_mut(i) {
                page_info.image = image_name;
            }

            // Save based on channel count
            match page.channels() {
                1 => {
                    let img: ImageBuffer<Luma<u8>, _> = ImageBuffer::from_raw(
                        page.width(),
                        page.height(),
                        page.data().to_vec(),
                    ).ok_or_else(|| Error::image("Failed to create grayscale image"))?;
                    img.save(&image_path)
                        .map_err(|e| Error::image(e.to_string()))?;
                }
                3 => {
                    let img: ImageBuffer<Rgb<u8>, _> = ImageBuffer::from_raw(
                        page.width(),
                        page.height(),
                        page.data().to_vec(),
                    ).ok_or_else(|| Error::image("Failed to create RGB image"))?;
                    img.save(&image_path)
                        .map_err(|e| Error::image(e.to_string()))?;
                }
                4 => {
                    let img: ImageBuffer<Rgba<u8>, _> = ImageBuffer::from_raw(
                        page.width(),
                        page.height(),
                        page.data().to_vec(),
                    ).ok_or_else(|| Error::image("Failed to create RGBA image"))?;
                    img.save(&image_path)
                        .map_err(|e| Error::image(e.to_string()))?;
                }
                _ => return Err(Error::image("Unsupported channel count")),
            }
        }

        // Save metadata JSON
        self.save_metadata(base.with_extension("json"))
    }

    /// Save just the metadata to a JSON file.
    #[cfg(feature = "serde")]
    pub fn save_metadata(&self, path: impl AsRef<Path>) -> Result<()> {
        let json = self.metadata.to_json_pretty()?;
        std::fs::write(path, json)
            .map_err(|e| Error::io(e.to_string()))?;
        Ok(())
    }

    /// Save a specific page as PNG.
    #[cfg(feature = "image")]
    pub fn save_page(&self, index: usize, path: impl AsRef<Path>) -> Result<()> {
        use image::{ImageBuffer, Rgba, Rgb, Luma};

        let page = self.pages.get(index)
            .ok_or_else(|| Error::invalid_argument(format!("Page index {} out of range", index)))?;

        match page.channels() {
            1 => {
                let img: ImageBuffer<Luma<u8>, _> = ImageBuffer::from_raw(
                    page.width(),
                    page.height(),
                    page.data().to_vec(),
                ).ok_or_else(|| Error::image("Failed to create grayscale image"))?;
                img.save(path)
                    .map_err(|e| Error::image(e.to_string()))?;
            }
            3 => {
                let img: ImageBuffer<Rgb<u8>, _> = ImageBuffer::from_raw(
                    page.width(),
                    page.height(),
                    page.data().to_vec(),
                ).ok_or_else(|| Error::image("Failed to create RGB image"))?;
                img.save(path)
                    .map_err(|e| Error::image(e.to_string()))?;
            }
            4 => {
                let img: ImageBuffer<Rgba<u8>, _> = ImageBuffer::from_raw(
                    page.width(),
                    page.height(),
                    page.data().to_vec(),
                ).ok_or_else(|| Error::image("Failed to create RGBA image"))?;
                img.save(path)
                    .map_err(|e| Error::image(e.to_string()))?;
            }
            _ => return Err(Error::image("Unsupported channel count")),
        }

        Ok(())
    }
}

/// Copy a glyph bitmap to an atlas page at the given position.
fn copy_bitmap_to_atlas(atlas: &mut Bitmap, glyph: &Bitmap, x: u32, y: u32) {
    let channels = glyph.channels();

    for gy in 0..glyph.height() {
        for gx in 0..glyph.width() {
            for c in 0..channels {
                let value = glyph.get_channel(gx, gy, c);
                atlas.set_channel(x + gx, y + gy, c, value);
            }
        }
    }
}

/// Scale an edge by a factor.
fn scale_edge(edge: &crate::math::EdgeSegment, scale: f32) -> crate::math::EdgeSegment {
    use crate::math::segment::{LineSegment, QuadraticSegment, CubicSegment};
    use crate::math::EdgeSegment;

    match edge {
        EdgeSegment::Line(l) => EdgeSegment::Line(LineSegment::with_color(
            Point2::new(l.p0.x * scale, l.p0.y * scale),
            Point2::new(l.p1.x * scale, l.p1.y * scale),
            l.color,
        )),
        EdgeSegment::Quadratic(q) => EdgeSegment::Quadratic(QuadraticSegment::with_color(
            Point2::new(q.p0.x * scale, q.p0.y * scale),
            Point2::new(q.p1.x * scale, q.p1.y * scale),
            Point2::new(q.p2.x * scale, q.p2.y * scale),
            q.color,
        )),
        EdgeSegment::Cubic(c) => EdgeSegment::Cubic(CubicSegment::with_color(
            Point2::new(c.p0.x * scale, c.p0.y * scale),
            Point2::new(c.p1.x * scale, c.p1.y * scale),
            Point2::new(c.p2.x * scale, c.p2.y * scale),
            Point2::new(c.p3.x * scale, c.p3.y * scale),
            c.color,
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_charset_ascii() {
        let chars = Charset::Ascii.chars();
        assert_eq!(chars.len(), 95); // 32-126 inclusive
        assert_eq!(chars[0], ' ');
        assert_eq!(chars[94], '~');
    }

    #[test]
    fn test_charset_custom() {
        let chars = Charset::from_string("ABC").chars();
        assert_eq!(chars, vec!['A', 'B', 'C']);
    }

    #[test]
    fn test_charset_ranges() {
        let chars = Charset::Ranges(vec!['A'..='C', '0'..='2']).chars();
        assert_eq!(chars, vec!['A', 'B', 'C', '0', '1', '2']);
    }

    #[test]
    fn test_generator_builder() {
        let gen = FontAtlasGenerator::new()
            .with_format(DistanceFieldFormat::Msdf)
            .with_em_size(64.0)
            .with_range(8.0)
            .with_packing(Packing::MaxRects)
            .with_max_size(4096, 4096)
            .with_padding(2)
            .with_kerning(false);

        assert_eq!(gen.format, DistanceFieldFormat::Msdf);
        assert!((gen.em_size - 64.0).abs() < 1e-6);
        assert!((gen.range - 8.0).abs() < 1e-6);
        assert_eq!(gen.max_width, 4096);
        assert_eq!(gen.max_height, 4096);
        assert_eq!(gen.padding, 2);
        assert!(!gen.include_kerning);
    }
}

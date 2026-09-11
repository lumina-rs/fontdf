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

use std::collections::HashMap;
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
#[derive(Debug, Clone, Default)]
pub enum Charset {
    /// ASCII printable characters (32-126)
    #[default]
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
    ///
    /// Duplicates are removed and first-seen order is preserved, so overlapping
    /// ranges (`unicode-range:0020-00FF,00A0-024F`) or a repeated character in a
    /// custom string cannot produce two atlas entries for the same codepoint.
    pub fn chars(&self) -> Vec<char> {
        let raw: Vec<char> = match self {
            Charset::Ascii => (' '..='~').collect(),
            Charset::Latin1 => (' '..='\u{00FF}')
                .filter(|c| !c.is_control() || *c == ' ')
                .collect(),
            Charset::Custom(chars) => chars.clone(),
            Charset::Ranges(ranges) => ranges.iter().flat_map(|r| r.clone()).collect(),
        };

        let mut seen = std::collections::HashSet::with_capacity(raw.len());
        raw.into_iter().filter(|c| seen.insert(*c)).collect()
    }

    /// Create a charset from a string of characters.
    pub fn from_string(s: &str) -> Self {
        Charset::Custom(s.chars().collect())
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
    pub fn generate(&self, font: &impl FontSource, charset: Charset) -> Result<GeneratedAtlas> {
        let chars = charset.chars();
        let metrics = font.metrics();
        let units_per_em = font.units_per_em() as f32;

        let generator = MsdfGenerator::new();
        let mut packer =
            MultiPagePacker::new(self.packing, self.max_width, self.max_height, self.padding);

        // First pass: generate all glyph bitmaps and collect data.
        //
        // Every glyph is independent, so with the `rayon` feature this fans out
        // across the thread pool. `filter_map(...).collect()` preserves charset
        // order in both paths, which keeps packing (and therefore the atlas
        // layout) identical whether or not the feature is enabled.
        #[cfg(feature = "rayon")]
        let glyph_data: Vec<GlyphGenData> = {
            use rayon::prelude::*;
            chars
                .par_iter()
                .filter_map(|c| self.generate_one(font, &generator, *c, units_per_em))
                .collect()
        };
        #[cfg(not(feature = "rayon"))]
        let glyph_data: Vec<GlyphGenData> = chars
            .iter()
            .filter_map(|c| self.generate_one(font, &generator, *c, units_per_em))
            .collect();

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
                // The packer allocated these page indices, so one that is out of
                // range means the packer and the page list disagree; drop the glyph
                // rather than take the whole atlas down with it.
                if let Some(page) = pages.get_mut(rect.page as usize) {
                    copy_bitmap_to_atlas(page, &data.bitmap, rect.x, rect.y);
                }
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
                index: u32::try_from(i).unwrap_or(u32::MAX),
                width: self.max_width,
                height: self.max_height,
                image: String::new(), // Will be set when saving
            })
            .collect();

        let glyphs: Vec<PackedGlyph> = packed_glyphs
            .iter()
            .map(|(data, rect)| {
                let atlas_bounds = rect
                    .map(|r| {
                        AtlasBounds::from_pos_size(
                            r.x as f32,
                            r.y as f32,
                            r.width as f32,
                            r.height as f32,
                        )
                    })
                    .unwrap_or_default();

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

    /// Generate the bitmap and metadata for a single character.
    ///
    /// Returns `None` when the font has no glyph for `c`, or when it has an
    /// outline but no bounding box (nothing to rasterize into).
    fn generate_one(
        &self,
        font: &impl FontSource,
        generator: &MsdfGenerator,
        c: char,
        units_per_em: f32,
    ) -> Option<GlyphGenData> {
        let glyph_id = font.glyph_id(c)?;

        let advance_em = font
            .advance(glyph_id)
            .map(|a| a as f32 / units_per_em)
            .unwrap_or(0.0);

        // Get glyph bounds in em units
        let bounds_em = font.bounds_em(glyph_id);

        // Get outline and generate SDF
        let Some(mut shape) = font.outline(glyph_id) else {
            // Glyph with no outline (e.g., space)
            return Some(GlyphGenData {
                codepoint: c as u32,
                glyph_id,
                advance_em,
                bitmap: Bitmap::new(0, 0, self.format),
                plane_bounds: PlaneBounds::default(),
            });
        };

        // Scale shape from font units to em units
        let scale = 1.0 / units_per_em;
        for contour in &mut shape.contours {
            for edge in &mut contour.edges {
                *edge = scale_edge(edge, scale);
            }
        }

        let bounds = bounds_em?;
        let result =
            generator.generate_glyph(&mut shape, bounds, self.em_size, self.range, self.format);

        Some(GlyphGenData {
            codepoint: c as u32,
            glyph_id,
            advance_em,
            bitmap: result.bitmap,
            plane_bounds: result.plane_bounds,
        })
    }

    /// Extract kerning pairs for the generated glyphs.
    fn extract_kerning(
        &self,
        font: &impl FontSource,
        glyphs: &[(GlyphGenData, Option<PackedRect>)],
        units_per_em: f32,
    ) -> Vec<KerningPairEm> {
        // Where each glyph sits in the atlas, by glyph id. Two codepoints can map
        // to the same glyph (a no-break space and a space, say), so this is a list
        // per glyph rather than a single position.
        let mut positions: HashMap<u16, Vec<usize>> = HashMap::new();
        for (index, (data, _)) in glyphs.iter().enumerate() {
            positions.entry(data.glyph_id).or_default().push(index);
        }

        // Ask for the pairs among these glyphs in one go. The font source decides
        // how: the ttf-parser backend walks its kerning tables, and the default
        // falls back to a query per combination.
        let mut unique_ids: Vec<u16> = positions.keys().copied().collect();
        unique_ids.sort_unstable();
        let pairs = font.kerning_pairs(&unique_ids);

        // Expand back to codepoints and put the pairs in charset order, which is
        // the order a pair-per-combination scan would have produced.
        let mut ordered: Vec<(usize, usize, KerningPairEm)> = Vec::with_capacity(pairs.len());
        for pair in pairs {
            let (Some(lefts), Some(rights)) =
                (positions.get(&pair.left), positions.get(&pair.right))
            else {
                continue;
            };

            for (left_index, right_index) in lefts
                .iter()
                .flat_map(|&l| rights.iter().map(move |&r| (l, r)))
            {
                let (Some((left, _)), Some((right, _))) =
                    (glyphs.get(left_index), glyphs.get(right_index))
                else {
                    continue;
                };

                ordered.push((
                    left_index,
                    right_index,
                    KerningPairEm {
                        first: left.codepoint,
                        second: right.codepoint,
                        advance: pair.value as f32 / units_per_em,
                    },
                ));
            }
        }

        ordered.sort_unstable_by_key(|&(left, right, _)| (left, right));
        ordered.into_iter().map(|(_, _, pair)| pair).collect()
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
        self.metadata
            .glyphs
            .iter()
            .find(|g| g.codepoint == codepoint)
    }

    /// Save atlas to files.
    ///
    /// Creates `{base_name}.json` and `{base_name}_0.png`, `{base_name}_1.png`, etc.
    ///
    /// The metadata records each page by file name alone, so the JSON and its
    /// images can be moved together without rewriting the paths inside.
    ///
    /// Requires both the `image` and `serde` features, since it writes the pages
    /// *and* the metadata. With `image` alone, use [`save_page`](Self::save_page).
    #[cfg(all(feature = "image", feature = "serde"))]
    pub fn save(&mut self, base_name: impl AsRef<Path>) -> Result<()> {
        use image::{ImageBuffer, Luma, Rgb, Rgba};

        let base = base_name.as_ref();
        // Just the last component: `with_file_name` below puts the page back in the
        // base path's directory. Building the name from the whole path instead would
        // nest that directory inside itself -- "out/atlas" wrote its pages to
        // "out/out/atlas_0.png", which does not exist -- except when the path is
        // absolute, where the join silently discards the directory and it works.
        let stem = base.file_name().unwrap_or_default().to_string_lossy();

        // Save each page
        for (i, page) in self.pages.iter().enumerate() {
            let image_name = format!("{}_{}.png", stem, i);
            let image_path = base.with_file_name(&image_name);

            // Update metadata with image filename
            if let Some(page_info) = self.metadata.atlas.pages.get_mut(i) {
                page_info.image.clone_from(&image_name);
            }

            // Save based on channel count
            match page.channels() {
                1 => {
                    let img: ImageBuffer<Luma<u8>, _> =
                        ImageBuffer::from_raw(page.width(), page.height(), page.data().to_vec())
                            .ok_or_else(|| Error::image("Failed to create grayscale image"))?;
                    img.save(&image_path)
                        .map_err(|e| Error::image(e.to_string()))?;
                }
                3 => {
                    let img: ImageBuffer<Rgb<u8>, _> =
                        ImageBuffer::from_raw(page.width(), page.height(), page.data().to_vec())
                            .ok_or_else(|| Error::image("Failed to create RGB image"))?;
                    img.save(&image_path)
                        .map_err(|e| Error::image(e.to_string()))?;
                }
                4 => {
                    let img: ImageBuffer<Rgba<u8>, _> =
                        ImageBuffer::from_raw(page.width(), page.height(), page.data().to_vec())
                            .ok_or_else(|| Error::image("Failed to create RGBA image"))?;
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
        std::fs::write(path, json).map_err(|e| Error::io(e.to_string()))?;
        Ok(())
    }

    /// Save a specific page as PNG.
    #[cfg(feature = "image")]
    pub fn save_page(&self, index: usize, path: impl AsRef<Path>) -> Result<()> {
        use image::{ImageBuffer, Luma, Rgb, Rgba};

        let page = self
            .pages
            .get(index)
            .ok_or_else(|| Error::invalid_argument(format!("Page index {} out of range", index)))?;

        match page.channels() {
            1 => {
                let img: ImageBuffer<Luma<u8>, _> =
                    ImageBuffer::from_raw(page.width(), page.height(), page.data().to_vec())
                        .ok_or_else(|| Error::image("Failed to create grayscale image"))?;
                img.save(path).map_err(|e| Error::image(e.to_string()))?;
            }
            3 => {
                let img: ImageBuffer<Rgb<u8>, _> =
                    ImageBuffer::from_raw(page.width(), page.height(), page.data().to_vec())
                        .ok_or_else(|| Error::image("Failed to create RGB image"))?;
                img.save(path).map_err(|e| Error::image(e.to_string()))?;
            }
            4 => {
                let img: ImageBuffer<Rgba<u8>, _> =
                    ImageBuffer::from_raw(page.width(), page.height(), page.data().to_vec())
                        .ok_or_else(|| Error::image("Failed to create RGBA image"))?;
                img.save(path).map_err(|e| Error::image(e.to_string()))?;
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
    use crate::math::EdgeSegment;
    use crate::math::segment::{CubicSegment, LineSegment, QuadraticSegment};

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

    /// Regression: overlapping ranges and repeated characters used to emit one
    /// atlas entry per occurrence, wasting page area and putting duplicate
    /// codepoints in the metadata.
    #[test]
    fn charset_deduplicates_and_keeps_order() {
        let overlapping = Charset::Ranges(vec!['A'..='C', 'B'..='D']);
        assert_eq!(overlapping.chars(), vec!['A', 'B', 'C', 'D']);

        assert_eq!(Charset::from_string("AABB").chars(), vec!['A', 'B']);
        assert_eq!(Charset::from_string("banana").chars(), vec!['b', 'a', 'n']);

        let ascii = Charset::Ascii.chars();
        assert_eq!(ascii.len(), 95);
        let unique: std::collections::HashSet<char> = ascii.iter().copied().collect();
        assert_eq!(unique.len(), ascii.len());
    }

    #[test]
    fn test_generator_builder() {
        let atlas_gen = FontAtlasGenerator::new()
            .with_format(DistanceFieldFormat::Msdf)
            .with_em_size(64.0)
            .with_range(8.0)
            .with_packing(Packing::MaxRects)
            .with_max_size(4096, 4096)
            .with_padding(2)
            .with_kerning(false);

        assert_eq!(atlas_gen.format, DistanceFieldFormat::Msdf);
        assert!((atlas_gen.em_size - 64.0).abs() < 1e-6);
        assert!((atlas_gen.range - 8.0).abs() < 1e-6);
        assert_eq!(atlas_gen.max_width, 4096);
        assert_eq!(atlas_gen.max_height, 4096);
        assert_eq!(atlas_gen.padding, 2);
        assert!(!atlas_gen.include_kerning);
    }
}

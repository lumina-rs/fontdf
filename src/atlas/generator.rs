//! High-level font atlas generator.
//!
//! This module provides a batteries-included API for generating complete font atlases
//! with variable-size glyphs and tight packing.
//!
//! # Example
//!
//! ```no_run
//! # #[cfg(all(feature = "skrifa", feature = "image", feature = "json"))]
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! use fontdf::atlas::{Charset, FontAtlasGenerator};
//! use fontdf::skrifa_bridge::SkrifaFontSource;
//! use fontdf::DistanceFieldFormat;
//!
//! let font_data = std::fs::read("font.ttf")?;
//! let font = skrifa::FontRef::new(&font_data)?;
//! let source = SkrifaFontSource::new(&font);
//!
//! let mut atlas = FontAtlasGenerator::new()
//!     .with_format(DistanceFieldFormat::Mtsdf)
//!     .with_em_size(48.0)
//!     .with_range(4.0)
//!     .generate(&source, Charset::Ascii)?;
//!
//! atlas.save("my-font")?;
//! # Ok(())
//! # }
//! # #[cfg(not(all(feature = "skrifa", feature = "image", feature = "json")))]
//! # fn main() {}
//! ```

use std::collections::HashMap;
// Only the save methods below name a path, and each of those is gated on
// `image` or `json`. Ungated, this import warns in builds that have neither.
#[cfg(any(feature = "image", feature = "json"))]
use std::path::Path;

use crate::core::{Bitmap, DistanceFieldFormat, MsdfGenerator, PlaneBounds};
use crate::error::{Error, Result};
use crate::font::FontSource;
use crate::packing::{MultiPagePacker, PackedRect, Packing};

use super::types::{
    AtlasBounds, AtlasInfo, AtlasMetadata, FontMetricsEm, KerningPairEm, PackedGlyph, PageInfo,
};

/// Internal data structure for glyph generation.
struct GlyphGenData {
    glyph_id: u16,
    codepoints: Vec<u32>,
    advance_em: f32,
    bitmap: Bitmap,
    plane_bounds: PlaneBounds,
}

/// One glyph a [`Charset`] asks a font for, with the characters that reach it.
///
/// The atlas is keyed by glyph id, so this is what a charset resolves to before
/// anything is rasterized: one entry per distinct glyph, never one per character.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlyphRequest {
    /// The glyph to rasterize.
    pub glyph_id: u16,
    /// Codepoints that map to it, ascending for a glyph-id charset and in
    /// charset order for a character one. Empty for a glyph no `cmap` reaches.
    pub codepoints: Vec<u32>,
}

/// Character set specification for atlas generation.
///
/// The character variants resolve through the font's `cmap`; the glyph variants
/// name glyphs directly, which is what a consumer that shapes its own text needs
/// — a ligature or a positional form has no codepoint to ask for it by.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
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
    /// Specific glyph ids. Ids the font does not have are dropped.
    Glyphs(Vec<u16>),
    /// Every glyph in the font, `.notdef` included.
    AllGlyphs,
}

impl Charset {
    /// Get all characters in this charset.
    ///
    /// Duplicates are removed and first-seen order is preserved, so overlapping
    /// ranges (`unicode-range:0020-00FF,00A0-024F`) or a repeated character in a
    /// custom string cannot produce two atlas entries for the same codepoint.
    ///
    /// The glyph-id variants name no characters and return an empty list; ask
    /// [`resolve`](Self::resolve) instead for what a charset actually requests.
    pub fn chars(&self) -> Vec<char> {
        let raw: Vec<char> = match self {
            Charset::Ascii => (' '..='~').collect(),
            Charset::Latin1 => (' '..='\u{00FF}')
                .filter(|c| !c.is_control() || *c == ' ')
                .collect(),
            Charset::Custom(chars) => chars.clone(),
            Charset::Ranges(ranges) => ranges.iter().flat_map(|r| r.clone()).collect(),
            Charset::Glyphs(_) | Charset::AllGlyphs => Vec::new(),
        };

        let mut seen = std::collections::HashSet::with_capacity(raw.len());
        raw.into_iter().filter(|c| seen.insert(*c)).collect()
    }

    /// Resolve this charset against a font into the glyphs to rasterize.
    ///
    /// Deduplicated by glyph id, because that is the atlas key: U+0020 and
    /// U+00A0 are one glyph in most fonts, as are U+002D and U+00AD, and
    /// rasterizing either twice would put two rows under one key and waste the
    /// page area to boot. Both codepoints survive on the entry's
    /// [`codepoints`](GlyphRequest::codepoints).
    ///
    /// Order is first-seen: charset order for the character variants, ascending
    /// glyph id for [`AllGlyphs`](Self::AllGlyphs). Packing follows this order,
    /// so it is what fixes the atlas layout.
    pub fn resolve(&self, font: &impl FontSource) -> Vec<GlyphRequest> {
        match self {
            Charset::Glyphs(ids) => label_glyphs(font, ids.iter().copied()),
            Charset::AllGlyphs => label_glyphs(font, 0..font.glyph_count()),
            _ => {
                let mut requests: Vec<GlyphRequest> = Vec::new();
                let mut position: HashMap<u16, usize> = HashMap::new();

                for c in self.chars() {
                    let Some(glyph_id) = font.glyph_id(c) else {
                        continue;
                    };
                    match position.get(&glyph_id).and_then(|&i| requests.get_mut(i)) {
                        Some(existing) => existing.codepoints.push(c as u32),
                        None => {
                            position.insert(glyph_id, requests.len());
                            requests.push(GlyphRequest {
                                glyph_id,
                                codepoints: vec![c as u32],
                            });
                        }
                    }
                }

                requests
            }
        }
    }

    /// Create a charset from a string of characters.
    pub fn from_string(s: &str) -> Self {
        Charset::Custom(s.chars().collect())
    }
}

/// Attach the codepoints that reach each of `ids`, dropping ids the font lacks.
///
/// A glyph only shaping can select keeps an empty codepoint list rather than
/// being dropped: it is exactly the glyph a glyph-id charset exists to reach.
fn label_glyphs(font: &impl FontSource, ids: impl Iterator<Item = u16>) -> Vec<GlyphRequest> {
    let mut by_glyph: HashMap<u16, Vec<u32>> = HashMap::new();
    for (codepoint, glyph_id) in font.cmap_entries() {
        by_glyph.entry(glyph_id).or_default().push(codepoint);
    }

    let glyph_count = font.glyph_count();
    let mut seen = std::collections::HashSet::new();
    ids.filter(|id| *id < glyph_count && seen.insert(*id))
        .map(|glyph_id| {
            let mut codepoints = by_glyph.get(&glyph_id).cloned().unwrap_or_default();
            // `cmap_entries` promises no order; the atlas should not inherit one.
            codepoints.sort_unstable();
            GlyphRequest {
                glyph_id,
                codepoints,
            }
        })
        .collect()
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
        if !self.em_size.is_finite() || self.em_size <= 0.0 {
            return Err(Error::invalid_config(
                "em_size",
                "must be positive and finite",
            ));
        }
        if !self.range.is_finite() || self.range <= 0.0 {
            return Err(Error::invalid_config(
                "range",
                "must be positive and finite",
            ));
        }
        if self.max_width == 0 || self.max_height == 0 {
            return Err(Error::invalid_config(
                "max_size",
                "width and height must be greater than 0",
            ));
        }
        let raw_upem = font.units_per_em();
        if raw_upem == 0 {
            return Err(Error::invalid_config(
                "units_per_em",
                "font units_per_em must be greater than 0",
            ));
        }
        let units_per_em = raw_upem as f32;

        let requests = charset.resolve(font);
        let metrics = font.metrics();

        let generator = MsdfGenerator::new();
        let mut packer =
            MultiPagePacker::new(self.packing, self.max_width, self.max_height, self.padding);

        // First pass: generate all glyph bitmaps and collect data.
        //
        // Every glyph is independent, so with the `rayon` feature this fans out
        // across the thread pool. `collect::<Result<Vec<_>>>()` preserves charset
        // order in both paths, which keeps packing (and therefore the atlas
        // layout) identical whether or not the feature is enabled.
        #[cfg(feature = "rayon")]
        let glyph_data: Vec<GlyphGenData> = {
            use rayon::prelude::*;
            requests
                .par_iter()
                .map(|request| self.generate_one(font, &generator, request, units_per_em))
                .collect::<Result<Vec<_>>>()?
                .into_iter()
                .flatten()
                .collect()
        };
        #[cfg(not(feature = "rayon"))]
        let glyph_data: Vec<GlyphGenData> = requests
            .iter()
            .map(|request| self.generate_one(font, &generator, request, units_per_em))
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            .flatten()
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
        let mut pages: Vec<Bitmap> = (0..packer.page_count())
            .map(|_| {
                // Create page with max dimensions (Bitmap::try_new initializes
                // to 128, the zero-distance encoding).
                Bitmap::try_new(self.max_width, self.max_height, self.format)
            })
            .collect::<Result<Vec<_>>>()?;

        // If no pages were created (empty charset), create one empty page
        if pages.is_empty() {
            pages.push(Bitmap::try_new(1, 1, self.format)?);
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
            .map(|(i, page)| PageInfo {
                index: u32::try_from(i).unwrap_or(u32::MAX),
                width: page.width(),
                height: page.height(),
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
                    glyph_id: data.glyph_id,
                    codepoints: data.codepoints.clone(),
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
                version: super::types::ATLAS_FORMAT_VERSION,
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

    /// Generate the bitmap and metadata for a single glyph.
    ///
    /// Returns `Ok(None)` when the glyph has an outline but no bounding box, so
    /// there is nothing to rasterize into. Returns `Err` before allocating if a
    /// glyph's padded bitmap cannot fit in a page (protecting against hostile
    /// font metrics triggering unbounded allocations).
    fn generate_one(
        &self,
        font: &impl FontSource,
        generator: &MsdfGenerator,
        request: &GlyphRequest,
        units_per_em: f32,
    ) -> Result<Option<GlyphGenData>> {
        let glyph_id = request.glyph_id;

        let advance_em = font
            .advance(glyph_id)
            .map(|a| a as f32 / units_per_em)
            .unwrap_or(0.0);

        // Get glyph bounds in em units
        let bounds_em = font.bounds_em(glyph_id);

        // Get outline and generate SDF
        let Some(mut shape) = font.outline(glyph_id) else {
            // Glyph with no outline (e.g., space)
            return Ok(Some(GlyphGenData {
                glyph_id,
                codepoints: request.codepoints.clone(),
                advance_em,
                bitmap: Bitmap::new(0, 0, self.format),
                plane_bounds: PlaneBounds::default(),
            }));
        };

        // Scale shape from font units to em units
        shape.scale(1.0 / units_per_em);

        let Some(bounds) = bounds_em else {
            return Ok(None);
        };

        if !bounds.is_empty() && !shape.contours.is_empty() {
            if !bounds.min.x.is_finite()
                || !bounds.min.y.is_finite()
                || !bounds.max.x.is_finite()
                || !bounds.max.y.is_finite()
            {
                return Err(Error::invalid_config("glyph_bounds", "must be finite"));
            }

            // Reject glyphs larger than a single atlas page before allocating
            // their bitmap, matching `MultiPagePacker::pack`'s bounds check.
            let (width, height) =
                MsdfGenerator::glyph_bitmap_dimensions(bounds, self.em_size, self.range);
            let padded_w = width.checked_add(self.padding);
            let padded_h = height.checked_add(self.padding);
            if padded_w.is_none_or(|w| w > self.max_width)
                || padded_h.is_none_or(|h| h > self.max_height)
            {
                return Err(Error::atlas_full(width, height));
            }
        }

        let result = generator.try_generate_glyph(
            &mut shape,
            bounds,
            self.em_size,
            self.range,
            self.format,
        )?;

        Ok(Some(GlyphGenData {
            glyph_id,
            codepoints: request.codepoints.clone(),
            advance_em,
            bitmap: result.bitmap,
            plane_bounds: result.plane_bounds,
        }))
    }

    /// Extract kerning pairs for the generated glyphs.
    fn extract_kerning(
        &self,
        font: &impl FontSource,
        glyphs: &[(GlyphGenData, Option<PackedRect>)],
        units_per_em: f32,
    ) -> Vec<KerningPairEm> {
        // Where each glyph sits in the atlas. The charset resolved to one entry
        // per glyph id, so a single position each.
        let mut positions: HashMap<u16, usize> = HashMap::new();
        for (index, (data, _)) in glyphs.iter().enumerate() {
            positions.insert(data.glyph_id, index);
        }

        // Ask for the pairs among these glyphs in one go. The font source decides
        // how: the skrifa backend walks its kerning tables, and the default
        // falls back to a query per combination.
        let mut unique_ids: Vec<u16> = positions.keys().copied().collect();
        unique_ids.sort_unstable();
        let pairs = font.kerning_pairs(&unique_ids);

        // The pairs are already in glyph-id space, so nothing is converted; they
        // are only put in atlas order, which `kerning_pairs` does not promise.
        let mut ordered: Vec<(usize, usize, KerningPairEm)> = Vec::with_capacity(pairs.len());
        for pair in pairs {
            let (Some(&left_index), Some(&right_index)) =
                (positions.get(&pair.left), positions.get(&pair.right))
            else {
                continue;
            };

            ordered.push((
                left_index,
                right_index,
                KerningPairEm {
                    first: pair.left,
                    second: pair.right,
                    advance: pair.value as f32 / units_per_em,
                },
            ));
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

    /// Look up a glyph by glyph id.
    pub fn get_glyph(&self, glyph_id: u16) -> Option<&PackedGlyph> {
        self.metadata.glyphs.iter().find(|g| g.glyph_id == glyph_id)
    }

    /// Look up the glyph a character was packed under.
    ///
    /// Only finds characters the charset actually asked for: a glyph-id charset
    /// labels its glyphs from the `cmap`, but one built from
    /// [`Charset::Custom`] knows nothing about characters left out of it.
    pub fn get_glyph_for_char(&self, c: char) -> Option<&PackedGlyph> {
        self.metadata.glyphs.iter().find(|g| g.covers_char(c))
    }

    /// Save atlas to files.
    ///
    /// Creates `{base_name}.json` and `{base_name}_0.png`, `{base_name}_1.png`, etc.
    ///
    /// The metadata records each page by file name alone, so the JSON and its
    /// images can be moved together without rewriting the paths inside.
    ///
    /// Requires both the `image` and `json` features, since it writes the pages
    /// *and* the metadata. With `image` alone, use [`save_page`](Self::save_page).
    #[cfg(all(feature = "image", feature = "json"))]
    pub fn save(&mut self, base_name: impl AsRef<Path>) -> Result<()> {
        let base = base_name.as_ref();
        // Just the last component: `with_file_name` below puts each output file back
        // in the base path's directory. Reject empty or directory-only paths (such
        // as "", ".", "..", or "/") rather than emitting "_0.png" or "/_0.png".
        let Some(stem_os) = base.file_name() else {
            return Err(Error::invalid_argument(format!(
                "output base path '{}' must end with a file name",
                base.display()
            )));
        };
        let stem = stem_os.to_string_lossy();
        if stem.is_empty() {
            return Err(Error::invalid_argument(
                "output base path must not be empty",
            ));
        }

        // Save each page
        for i in 0..self.pages.len() {
            let image_name = format!("{}_{}.png", stem, i);
            let image_path = base.with_file_name(&image_name);

            // Update metadata with image filename
            if let Some(page_info) = self.metadata.atlas.pages.get_mut(i) {
                page_info.image.clone_from(&image_name);
            }

            self.save_page(i, &image_path)?;
        }

        // Append `.json` to the full stem rather than using `with_extension`, so a
        // base name containing dots (e.g. "my.font") writes "my.font.json" to match
        // "my.font_0.png" instead of stripping ".font" to "my.json".
        let metadata_path = base.with_file_name(format!("{}.json", stem));
        self.save_metadata(metadata_path)
    }

    /// Save just the metadata to a JSON file.
    #[cfg(feature = "json")]
    pub fn save_metadata(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let json = self.metadata.to_json_pretty()?;
        std::fs::write(path, json).map_err(|e| Error::output_write(path, e))?;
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

        let path = path.as_ref();
        match page.channels() {
            1 => {
                let img: ImageBuffer<Luma<u8>, _> =
                    ImageBuffer::from_raw(page.width(), page.height(), page.data())
                        .ok_or_else(|| Error::image("Failed to create grayscale image"))?;
                img.save(path)
                    .map_err(|e| Error::image_with_source("Failed to save atlas page", e))?;
            }
            3 => {
                let img: ImageBuffer<Rgb<u8>, _> =
                    ImageBuffer::from_raw(page.width(), page.height(), page.data())
                        .ok_or_else(|| Error::image("Failed to create RGB image"))?;
                img.save(path)
                    .map_err(|e| Error::image_with_source("Failed to save atlas page", e))?;
            }
            4 => {
                let img: ImageBuffer<Rgba<u8>, _> =
                    ImageBuffer::from_raw(page.width(), page.height(), page.data())
                        .ok_or_else(|| Error::image("Failed to create RGBA image"))?;
                img.save(path)
                    .map_err(|e| Error::image_with_source("Failed to save atlas page", e))?;
            }
            _ => return Err(Error::image("Unsupported channel count")),
        }

        Ok(())
    }
}

/// Copy a glyph bitmap to an atlas page at the given position.
fn copy_bitmap_to_atlas(atlas: &mut Bitmap, glyph: &Bitmap, x: u32, y: u32) {
    let channels = glyph.channels();
    if channels != atlas.channels() || glyph.width() == 0 || glyph.height() == 0 {
        return;
    }

    let atlas_w = atlas.width() as usize;
    let atlas_h = atlas.height() as usize;
    let glyph_w = glyph.width() as usize;
    let glyph_h = glyph.height() as usize;
    let dst_x = x as usize;
    let dst_y = y as usize;

    let Some(end_x) = dst_x.checked_add(glyph_w) else {
        return;
    };
    let Some(end_y) = dst_y.checked_add(glyph_h) else {
        return;
    };
    if end_x > atlas_w || end_y > atlas_h {
        return;
    }

    let row_bytes = glyph_w * channels;
    let atlas_stride = atlas_w * channels;
    let src_data = glyph.data();
    let dst_data = atlas.data_mut();

    for gy in 0..glyph_h {
        let src_start = gy * row_bytes;
        let dst_start = (dst_y + gy) * atlas_stride + dst_x * channels;
        if let (Some(src_row), Some(dst_row)) = (
            src_data.get(src_start..src_start + row_bytes),
            dst_data.get_mut(dst_start..dst_start + row_bytes),
        ) {
            dst_row.copy_from_slice(src_row);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::{Rect, Shape};
    use crate::metrics::FontMetrics;

    /// A font with no outlines, defined entirely by its character map. What a
    /// charset resolves to is a `cmap` question, so that is all this supplies.
    struct StubFont {
        glyph_count: u16,
        cmap: Vec<(u32, u16)>,
    }

    impl FontSource for StubFont {
        fn metrics(&self) -> FontMetrics {
            FontMetrics {
                units_per_em: 1000,
                ascender: 800,
                descender: -200,
                line_gap: 0,
                cap_height: None,
                x_height: None,
                underline: None,
                strikeout: None,
            }
        }
        fn units_per_em(&self) -> u16 {
            1000
        }
        fn glyph_id(&self, c: char) -> Option<u16> {
            self.cmap
                .iter()
                .find(|(codepoint, _)| *codepoint == c as u32)
                .map(|&(_, glyph_id)| glyph_id)
        }
        fn glyph_count(&self) -> u16 {
            self.glyph_count
        }
        fn cmap_entries(&self) -> Vec<(u32, u16)> {
            self.cmap.clone()
        }
        fn advance(&self, _: u16) -> Option<u16> {
            Some(500)
        }
        fn bounds(&self, _: u16) -> Option<Rect> {
            None
        }
        fn outline(&self, _: u16) -> Option<Shape> {
            None
        }
        fn kerning(&self, _: u16, _: u16) -> Option<i16> {
            None
        }
    }

    /// Space/no-break space and hyphen/soft-hyphen as Source Sans 3, Source
    /// Serif 4 and Noto Sans JP actually map them.
    fn shared_glyph_font() -> StubFont {
        StubFont {
            glyph_count: 40,
            // Deliberately not in codepoint order: `cmap_entries` promises none.
            cmap: vec![(0x41, 36), (0xAD, 14), (0x20, 1), (0x2D, 14), (0xA0, 1)],
        }
    }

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

    /// Two codepoints on one glyph must produce one atlas entry carrying both,
    /// not two entries under the same key. This is what keys the atlas.
    #[test]
    fn resolve_deduplicates_shared_glyphs() {
        let font = shared_glyph_font();
        let charset = Charset::Custom(vec![' ', '\u{00A0}', '-', '\u{00AD}', 'A']);

        let resolved = charset.resolve(&font);

        assert_eq!(
            resolved,
            vec![
                GlyphRequest {
                    glyph_id: 1,
                    codepoints: vec![0x20, 0xA0]
                },
                GlyphRequest {
                    glyph_id: 14,
                    codepoints: vec![0x2D, 0xAD]
                },
                GlyphRequest {
                    glyph_id: 36,
                    codepoints: vec![0x41]
                },
            ]
        );
    }

    /// Order is first-seen by glyph, not by codepoint: packing follows it, so a
    /// charset whose duplicates arrive in a different order must not relayout
    /// the atlas around them.
    #[test]
    fn resolve_orders_by_first_character_that_reached_the_glyph() {
        let font = shared_glyph_font();
        let charset = Charset::Custom(vec!['\u{00AD}', 'A', '-', ' ']);

        let ids: Vec<u16> = charset
            .resolve(&font)
            .into_iter()
            .map(|request| request.glyph_id)
            .collect();

        assert_eq!(ids, vec![14, 36, 1]);
    }

    #[test]
    fn resolve_skips_characters_the_font_lacks() {
        let font = shared_glyph_font();
        let charset = Charset::Custom(vec!['A', 'Z', 'B']);

        let resolved = charset.resolve(&font);

        assert_eq!(resolved.len(), 1, "only A is in this font");
        assert_eq!(resolved.first().map(|r| r.glyph_id), Some(36));
    }

    /// The point of the glyph variants: a glyph no `cmap` reaches -- a ligature,
    /// a positional form, a stylistic alternate -- is requestable, and arrives
    /// labelled with nothing rather than being dropped for having no codepoint.
    #[test]
    fn glyph_charset_reaches_glyphs_no_codepoint_names() {
        let font = StubFont {
            glyph_count: 8,
            cmap: vec![(0x66, 3), (0x69, 4)], // 'f' and 'i'; the fi ligature is 7
        };

        let resolved = Charset::Glyphs(vec![7, 3]).resolve(&font);

        assert_eq!(
            resolved,
            vec![
                GlyphRequest {
                    glyph_id: 7,
                    codepoints: Vec::new()
                },
                GlyphRequest {
                    glyph_id: 3,
                    codepoints: vec![0x66]
                },
            ]
        );
    }

    #[test]
    fn glyph_charset_drops_ids_past_the_end_and_repeats() {
        let font = StubFont {
            glyph_count: 8,
            cmap: vec![(0x66, 3)],
        };

        let ids: Vec<u16> = Charset::Glyphs(vec![3, 8, 3, 100, 5])
            .resolve(&font)
            .into_iter()
            .map(|request| request.glyph_id)
            .collect();

        assert_eq!(ids, vec![3, 5], "8 is one past the last valid id");
    }

    #[test]
    fn all_glyphs_is_every_id_in_ascending_order() {
        let font = shared_glyph_font();

        let resolved = Charset::AllGlyphs.resolve(&font);

        assert_eq!(resolved.len(), 40);
        let ids: Vec<u16> = resolved.iter().map(|r| r.glyph_id).collect();
        assert_eq!(ids, (0..40).collect::<Vec<u16>>());

        // Labels come off the cmap, ascending, and most glyphs have none.
        let space = resolved.get(1).expect("glyph 1 was requested");
        assert_eq!(space.codepoints, vec![0x20, 0xA0]);
        let unmapped = resolved.get(2).expect("glyph 2 was requested");
        assert!(unmapped.codepoints.is_empty());
    }

    /// The glyph variants name no characters; `chars()` must say so rather than
    /// quietly returning something a caller could mistake for the request.
    #[test]
    fn glyph_charsets_name_no_characters() {
        assert!(Charset::AllGlyphs.chars().is_empty());
        assert!(Charset::Glyphs(vec![1, 2]).chars().is_empty());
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

    /// A hostile font with tiny `units_per_em` and a huge glyph bounding box
    /// must fail cleanly with `Error::AtlasFull` before allocating a giant
    /// glyph bitmap.
    #[test]
    fn oversized_glyph_fails_before_allocating_bitmap() {
        struct HostileFont;

        impl FontSource for HostileFont {
            fn metrics(&self) -> FontMetrics {
                FontMetrics {
                    units_per_em: 1,
                    ascender: 1,
                    descender: 0,
                    line_gap: 0,
                    cap_height: None,
                    x_height: None,
                    underline: None,
                    strikeout: None,
                }
            }
            fn units_per_em(&self) -> u16 {
                1
            }
            fn glyph_id(&self, c: char) -> Option<u16> {
                (c == 'A').then_some(1)
            }
            fn glyph_count(&self) -> u16 {
                2
            }
            fn advance(&self, _: u16) -> Option<u16> {
                Some(1)
            }
            fn bounds(&self, id: u16) -> Option<Rect> {
                (id == 1).then_some(Rect::new(
                    crate::math::Point2::new(0.0, 0.0),
                    crate::math::Point2::new(32767.0, 32767.0),
                ))
            }
            fn outline(&self, id: u16) -> Option<Shape> {
                if id != 1 {
                    return None;
                }
                let mut c = crate::math::Contour::new();
                c.add_line(
                    crate::math::Point2::new(0.0, 0.0),
                    crate::math::Point2::new(1.0, 0.0),
                );
                c.add_line(
                    crate::math::Point2::new(1.0, 0.0),
                    crate::math::Point2::new(1.0, 1.0),
                );
                c.add_line(
                    crate::math::Point2::new(1.0, 1.0),
                    crate::math::Point2::new(0.0, 0.0),
                );
                let mut shape = Shape::new();
                shape.add_contour(c);
                Some(shape)
            }
            fn kerning(&self, _: u16, _: u16) -> Option<i16> {
                None
            }
        }

        let err = FontAtlasGenerator::new()
            .with_em_size(48.0)
            .with_max_size(512, 512)
            .generate(&HostileFont, Charset::Custom(vec!['A']))
            .expect_err("oversized glyph must be rejected before bitmap allocation");

        assert!(
            matches!(err, Error::AtlasFull { .. }),
            "expected AtlasFull, got {err:?}"
        );
    }
}

//! Integration with the swash crate for cosmic-text compatibility.
//!
//! This module provides a bridge between swash's font handling and fontdf's
//! shape representation, enabling MSDF generation from fonts loaded via
//! cosmic-text or swash directly.
//!
//! # Example
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! use fontdf::{MsdfGenerator, MsdfConfig, swash_bridge::SwashShape};
//! use swash::FontRef;
//!
//! let font_data = std::fs::read("font.ttf")?;
//! let font = FontRef::from_index(&font_data, 0).ok_or("invalid font")?;
//!
//! let glyph_id = font.charmap().map('A');
//! let shape = SwashShape::from_glyph(&font, glyph_id, 48.0).ok_or("no outline")?;
//! let mut shape = shape.into_shape();
//!
//! let generator = MsdfGenerator::new();
//! let config = MsdfConfig::new(48, 48);
//! let result = generator.generate(&mut shape, &config);
//!
//! let _bitmap = result.bitmap;
//! let _origin_x = result.translate_x;
//! # Ok(())
//! # }
//! ```

use crate::math::segment::{CubicSegment, LineSegment, QuadraticSegment};
use crate::math::{Contour, EdgeSegment, Point2, Shape};
use crate::metrics::{FontMetrics, LineMetrics};
use swash::scale::ScaleContext;
use swash::zeno::{Command, PathData};
use swash::{FontRef, GlyphId};

/// A shape extracted from a swash font glyph.
///
/// This type implements conversion to fontdf's `Shape` type for MSDF generation.
#[derive(Debug, Clone)]
pub struct SwashShape {
    /// The extracted contours
    contours: Vec<Contour>,
    /// Units per em of the source font
    units_per_em: u16,
    /// The glyph's advance width (scaled to the requested size)
    advance_width: f32,
}

impl SwashShape {
    /// Extract a glyph shape from a swash font.
    ///
    /// # Arguments
    /// * `font` - The swash font reference
    /// * `glyph_id` - The glyph to extract
    /// * `size` - The size to scale the outline to (in pixels)
    ///
    /// # Returns
    /// `None` if the glyph has no outline (e.g., space character)
    pub fn from_glyph(font: &FontRef, glyph_id: GlyphId, size: f32) -> Option<Self> {
        let mut context = ScaleContext::new();
        let mut scaler = context.builder(*font).size(size).build();

        // Get the outline
        let outline = scaler.scale_outline(glyph_id)?;

        // Get metrics
        let metrics = font.metrics(&[]);
        let units_per_em = metrics.units_per_em;

        // Get advance width scaled to the requested pixel size
        let raw_advance = font.glyph_metrics(&[]).advance_width(glyph_id);
        let advance_width = if units_per_em == 0 {
            0.0
        } else {
            raw_advance * (size / units_per_em as f32)
        };

        // Convert the outline to our shape format
        let contours = convert_path_to_contours(outline.path());

        if contours.is_empty() {
            return None;
        }

        Some(Self {
            contours,
            units_per_em,
            advance_width,
        })
    }

    /// Extract a glyph shape from a character.
    ///
    /// # Arguments
    /// * `font` - The swash font reference
    /// * `c` - The character to extract
    /// * `size` - The size to scale the outline to (in pixels)
    ///
    /// # Returns
    /// `None` if the character is not in the font or has no outline
    pub fn from_char(font: &FontRef, c: char, size: f32) -> Option<Self> {
        let glyph_id = font.charmap().map(c);
        if glyph_id == 0 {
            return None;
        }
        Self::from_glyph(font, glyph_id, size)
    }

    /// Get the units per em of the source font.
    pub fn units_per_em(&self) -> u16 {
        self.units_per_em
    }

    /// Get the advance width of the glyph.
    pub fn advance_width(&self) -> f32 {
        self.advance_width
    }

    /// Convert to a fontdf Shape for MSDF generation.
    pub fn into_shape(self) -> Shape {
        let mut shape = Shape::new();
        for contour in self.contours {
            shape.add_contour(contour);
        }
        shape
    }

    /// Get a reference to the contours.
    pub fn contours(&self) -> &[Contour] {
        &self.contours
    }
}

impl From<SwashShape> for Shape {
    fn from(swash_shape: SwashShape) -> Self {
        swash_shape.into_shape()
    }
}

impl FontMetrics {
    /// Extract font metrics from a swash `FontRef`.
    ///
    /// Note: swash handles kerning through shaping, not direct table access.
    /// For direct kerning table access, use the `skrifa` backend.
    ///
    /// # Example
    ///
    /// ```no_run
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// use fontdf::metrics::FontMetrics;
    /// use swash::FontRef;
    ///
    /// let font_data = std::fs::read("font.ttf")?;
    /// let font = FontRef::from_index(&font_data, 0).ok_or("invalid font")?;
    /// let _metrics = FontMetrics::from_swash(&font);
    /// # Ok(())
    /// # }
    /// ```
    pub fn from_swash(font: &FontRef) -> Self {
        let metrics = font.metrics(&[]);

        // Swash reports metrics as f32; the ttf-parser convention this type
        // follows stores them as i16 font units. Valid fonts stay well
        // within i16 (units_per_em caps at 16384); rounding first and
        // saturating at the type bounds makes the cast lossless in practice
        // and sound in the degenerate case.
        #[allow(clippy::cast_possible_truncation)]
        fn font_units(value: f32) -> i16 {
            value
                .round()
                .clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16
        }

        // swash provides underline/strikeout via metrics
        let underline = if metrics.underline_offset != 0.0 || metrics.stroke_size != 0.0 {
            Some(LineMetrics {
                position: font_units(metrics.underline_offset),
                thickness: font_units(metrics.stroke_size),
            })
        } else {
            None
        };

        let strikeout = if metrics.strikeout_offset != 0.0 || metrics.stroke_size != 0.0 {
            Some(LineMetrics {
                position: font_units(metrics.strikeout_offset),
                thickness: font_units(metrics.stroke_size),
            })
        } else {
            None
        };

        Self {
            units_per_em: metrics.units_per_em,
            ascender: font_units(metrics.ascent),
            // swash returns descent as positive, but our convention
            // is that descender is negative for distance below the baseline.
            // Negate before clamping to i16 so `-i16::MIN` cannot overflow.
            descender: font_units(-metrics.descent),
            line_gap: font_units(metrics.leading),
            cap_height: if metrics.cap_height != 0.0 {
                Some(font_units(metrics.cap_height))
            } else {
                None
            },
            x_height: if metrics.x_height != 0.0 {
                Some(font_units(metrics.x_height))
            } else {
                None
            },
            underline,
            strikeout,
        }
    }
}

/// Convert a swash/zeno path to fontdf contours.
fn convert_path_to_contours(path: impl PathData) -> Vec<Contour> {
    let mut contours = Vec::new();
    let mut current_contour = Contour::new();
    let mut current_point = Point2::ZERO;
    let mut contour_start = Point2::ZERO;

    for command in path.commands() {
        match command {
            Command::MoveTo(p) => {
                // Start a new contour
                if !current_contour.is_empty() {
                    contours.push(current_contour);
                    current_contour = Contour::new();
                }
                current_point = Point2::new(p.x, p.y);
                contour_start = current_point;
            }
            Command::LineTo(p) => {
                let end = Point2::new(p.x, p.y);
                if current_point.distance(end) > 1e-6 {
                    current_contour
                        .add_edge(EdgeSegment::Line(LineSegment::new(current_point, end)));
                }
                current_point = end;
            }
            Command::QuadTo(c, p) => {
                let control = Point2::new(c.x, c.y);
                let end = Point2::new(p.x, p.y);
                current_contour.add_edge(EdgeSegment::Quadratic(QuadraticSegment::new(
                    current_point,
                    control,
                    end,
                )));
                current_point = end;
            }
            Command::CurveTo(c1, c2, p) => {
                let control1 = Point2::new(c1.x, c1.y);
                let control2 = Point2::new(c2.x, c2.y);
                let end = Point2::new(p.x, p.y);
                current_contour.add_edge(EdgeSegment::Cubic(CubicSegment::new(
                    current_point,
                    control1,
                    control2,
                    end,
                )));
                current_point = end;
            }
            Command::Close => {
                // Close the contour by adding a line back to start if needed
                if current_point.distance(contour_start) > 1e-6 {
                    current_contour.add_edge(EdgeSegment::Line(LineSegment::new(
                        current_point,
                        contour_start,
                    )));
                }
                if !current_contour.is_empty() {
                    contours.push(current_contour);
                    current_contour = Contour::new();
                }
                current_point = contour_start;
            }
        }
    }

    // Handle unclosed contours
    if !current_contour.is_empty() {
        contours.push(current_contour);
    }

    contours
}

/// Extract all printable ASCII glyphs from a font.
///
/// This is useful for pre-generating SDF atlases for common characters.
pub fn extract_ascii_shapes(font: &FontRef, size: f32) -> Vec<(char, GlyphId, SwashShape)> {
    let charmap = font.charmap();
    let mut shapes = Vec::new();

    for c in ' '..='~' {
        let glyph_id = charmap.map(c);
        if glyph_id != 0 {
            if let Some(shape) = SwashShape::from_glyph(font, glyph_id, size) {
                shapes.push((c, glyph_id, shape));
            }
        }
    }

    shapes
}

// FontSource implementation for swash

use crate::font::FontSource;
use crate::math::Rect;

/// A swash font wrapped to implement [`FontSource`].
///
/// This provides a unified interface for atlas generation that works
/// with any font parsing backend.
///
/// Note: Swash handles kerning through shaping, not direct table access.
/// The [`kerning`](FontSource::kerning) method always returns `None`. For direct
/// kerning table access, use the `skrifa` feature (`SkrifaFontSource`).
///
/// # Example
///
/// ```no_run
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// use fontdf::font::FontSource;
/// use fontdf::swash_bridge::SwashFontSource;
/// use swash::FontRef;
///
/// let data = std::fs::read("font.ttf")?;
/// let font = FontRef::from_index(&data, 0).ok_or("invalid font")?;
/// let source = SwashFontSource::new(&font);
///
/// let _metrics = source.metrics();
/// let _advance = source.glyph_id('A').and_then(|id| source.advance(id));
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Copy)]
pub struct SwashFontSource<'a> {
    font: &'a FontRef<'a>,
}

impl std::fmt::Debug for SwashFontSource<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let metrics = self.font.metrics(&[]);
        f.debug_struct("SwashFontSource")
            .field("units_per_em", &metrics.units_per_em)
            .field("glyph_count", &metrics.glyph_count)
            .finish()
    }
}

impl<'a> SwashFontSource<'a> {
    /// Create a new font source from a swash FontRef.
    pub fn new(font: &'a FontRef<'a>) -> Self {
        Self { font }
    }

    /// Get the underlying swash FontRef.
    pub fn font(&self) -> &FontRef<'a> {
        self.font
    }
}

impl<'a> FontSource for SwashFontSource<'a> {
    fn metrics(&self) -> crate::metrics::FontMetrics {
        crate::metrics::FontMetrics::from_swash(self.font)
    }

    fn units_per_em(&self) -> u16 {
        self.font.metrics(&[]).units_per_em
    }

    fn glyph_id(&self, c: char) -> Option<u16> {
        let id = self.font.charmap().map(c);
        if id == 0 { None } else { Some(id) }
    }

    fn glyph_count(&self) -> u16 {
        self.font.metrics(&[]).glyph_count
    }

    /// Enumerates the character map, then resolves each codepoint back through
    /// [`glyph_id`](Self::glyph_id).
    ///
    /// The round trip is not redundant: `Charmap::map` remaps U+0000..=U+00FF
    /// into the U+F000 private-use block for symbol encodings, so what the
    /// enumeration reports and what a lookup returns can differ, and the labels
    /// have to match the lookups the rest of the pipeline makes.
    fn cmap_entries(&self) -> Vec<(u32, u16)> {
        let charmap = self.font.charmap();

        let mut codepoints: Vec<u32> = Vec::new();
        charmap.enumerate(|codepoint, _| codepoints.push(codepoint));
        codepoints.sort_unstable();
        codepoints.dedup();

        codepoints
            .into_iter()
            .filter_map(|codepoint| {
                let c = char::from_u32(codepoint)?;
                Some((codepoint, self.glyph_id(c)?))
            })
            .collect()
    }

    fn advance(&self, glyph_id: u16) -> Option<u16> {
        // swash provides advance in font units when no size is specified
        let glyph_metrics = self.font.glyph_metrics(&[]);
        let advance = glyph_metrics.advance_width(glyph_id);
        // advance_width returns f32 font units; advances are non-negative
        // and far below u16::MAX for valid fonts — round and saturate.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let advance = advance.round().clamp(0.0, f32::from(u16::MAX)) as u16;
        Some(advance)
    }

    fn bounds(&self, glyph_id: u16) -> Option<Rect> {
        // Get bounds using the scaler at 1:1 scale (font units)
        let mut context = ScaleContext::new();
        let mut scaler = context.builder(*self.font).hint(false).build();

        let outline = scaler.scale_outline(glyph_id)?;
        let bounds = outline.bounds();

        if bounds.is_empty() {
            return None;
        }

        Some(Rect::new(
            Point2::new(bounds.min.x, bounds.min.y),
            Point2::new(bounds.max.x, bounds.max.y),
        ))
    }

    fn outline(&self, glyph_id: u16) -> Option<Shape> {
        // Extract outline at font units scale
        let mut context = ScaleContext::new();
        let mut scaler = context.builder(*self.font).hint(false).build();

        let outline = scaler.scale_outline(glyph_id)?;
        let contours = convert_path_to_contours(outline.path());

        if contours.is_empty() {
            return None;
        }

        let mut shape = Shape::new();
        for contour in contours {
            shape.add_contour(contour);
        }
        Some(shape)
    }

    fn kerning(&self, _left: u16, _right: u16) -> Option<i16> {
        // Swash handles kerning through shaping, not direct table access.
        None
    }

    fn kerning_pairs(&self, _glyphs: &[u16]) -> Vec<crate::metrics::KerningPair> {
        // Avoid running the O(n^2) default scan over a backend that never yields kerning.
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    // Tests would require a font file, which we don't have in the test environment
    // These would be integration tests with actual font files
}

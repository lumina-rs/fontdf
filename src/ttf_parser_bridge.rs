//! Integration with the ttf-parser crate for lightweight font parsing.
//!
//! This module provides a minimal bridge between ttf-parser's font handling
//! and fontdf's shape representation. Use this when you don't need the full
//! features of swash/cosmic-text.
//!
//! # Example
//!
//! ```ignore
//! use fontdf::{MsdfGenerator, MsdfConfig, ttf_parser_bridge::TtfShape};
//! use ttf_parser::Face;
//!
//! let font_data = std::fs::read("font.ttf")?;
//! let face = Face::parse(&font_data, 0)?;
//!
//! let glyph_id = face.glyph_index('A')?;
//! let shape = TtfShape::from_glyph(&face, glyph_id)?;
//! let mut shape = shape.into_shape();
//!
//! let generator = MsdfGenerator::new();
//! let config = MsdfConfig::new(48, 48);
//! let bitmap = generator.generate(&mut shape, &config);
//! ```

use crate::math::{Contour, Point2, Shape, EdgeSegment};
use crate::math::segment::{LineSegment, QuadraticSegment, CubicSegment};
use ttf_parser::{Face, GlyphId, OutlineBuilder};

/// A shape extracted from a ttf-parser font glyph.
///
/// This type implements conversion to fontdf's `Shape` type for MSDF generation.
#[derive(Debug, Clone)]
pub struct TtfShape {
    /// The extracted contours
    contours: Vec<Contour>,
    /// Units per em of the source font
    units_per_em: u16,
    /// The glyph's advance width (in font units)
    advance_width: u16,
}

impl TtfShape {
    /// Extract a glyph shape from a ttf-parser face.
    ///
    /// # Arguments
    /// * `face` - The parsed font face
    /// * `glyph_id` - The glyph to extract
    ///
    /// # Returns
    /// `None` if the glyph has no outline (e.g., space character)
    pub fn from_glyph(face: &Face, glyph_id: GlyphId) -> Option<Self> {
        let mut builder = ContourBuilder::new();

        // Get the outline - returns None if glyph has no outline
        face.outline_glyph(glyph_id, &mut builder)?;

        let contours = builder.finish();

        if contours.is_empty() {
            return None;
        }

        let units_per_em = face.units_per_em();
        let advance_width = face.glyph_hor_advance(glyph_id).unwrap_or(0);

        Some(Self {
            contours,
            units_per_em,
            advance_width,
        })
    }

    /// Extract a glyph shape by character.
    ///
    /// # Arguments
    /// * `face` - The parsed font face
    /// * `c` - The character to extract
    ///
    /// # Returns
    /// `None` if the character is not in the font or has no outline
    pub fn from_char(face: &Face, c: char) -> Option<Self> {
        let glyph_id = face.glyph_index(c)?;
        Self::from_glyph(face, glyph_id)
    }

    /// Get the units per em of the source font.
    pub fn units_per_em(&self) -> u16 {
        self.units_per_em
    }

    /// Get the advance width of the glyph (in font units).
    pub fn advance_width(&self) -> u16 {
        self.advance_width
    }

    /// Get the advance width scaled to a specific size.
    pub fn advance_width_scaled(&self, size: f32) -> f32 {
        (self.advance_width as f32 / self.units_per_em as f32) * size
    }

    /// Convert to a fontdf Shape for MSDF generation.
    ///
    /// The shape is in font units. Use `into_shape_scaled` if you need
    /// a specific pixel size.
    pub fn into_shape(self) -> Shape {
        let mut shape = Shape::new();
        for contour in self.contours {
            shape.add_contour(contour);
        }
        shape
    }

    /// Convert to a fontdf Shape scaled to a specific size.
    ///
    /// # Arguments
    /// * `size` - Target size in pixels
    pub fn into_shape_scaled(self, size: f32) -> Shape {
        let scale = size / self.units_per_em as f32;
        let mut shape = Shape::new();

        for contour in self.contours {
            let mut scaled_contour = Contour::new();
            for edge in contour.edges {
                let scaled_edge = scale_edge(&edge, scale);
                scaled_contour.add_edge(scaled_edge);
            }
            shape.add_contour(scaled_contour);
        }

        shape
    }

    /// Get a reference to the contours.
    pub fn contours(&self) -> &[Contour] {
        &self.contours
    }
}

impl From<TtfShape> for Shape {
    fn from(ttf_shape: TtfShape) -> Self {
        ttf_shape.into_shape()
    }
}

/// Scale an edge by a factor.
fn scale_edge(edge: &EdgeSegment, scale: f32) -> EdgeSegment {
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

/// Builder that implements ttf-parser's OutlineBuilder trait.
struct ContourBuilder {
    contours: Vec<Contour>,
    current_contour: Contour,
    current_point: Point2,
    contour_start: Point2,
}

impl ContourBuilder {
    fn new() -> Self {
        Self {
            contours: Vec::new(),
            current_contour: Contour::new(),
            current_point: Point2::ZERO,
            contour_start: Point2::ZERO,
        }
    }

    fn finish(mut self) -> Vec<Contour> {
        // Handle any remaining unclosed contour
        if !self.current_contour.is_empty() {
            self.contours.push(self.current_contour);
        }
        self.contours
    }
}

impl OutlineBuilder for ContourBuilder {
    fn move_to(&mut self, x: f32, y: f32) {
        // Start a new contour
        if !self.current_contour.is_empty() {
            self.contours.push(std::mem::take(&mut self.current_contour));
        }
        self.current_point = Point2::new(x, y);
        self.contour_start = self.current_point;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let end = Point2::new(x, y);
        if self.current_point.distance(end) > 1e-6 {
            self.current_contour.add_edge(EdgeSegment::Line(
                LineSegment::new(self.current_point, end)
            ));
        }
        self.current_point = end;
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let control = Point2::new(x1, y1);
        let end = Point2::new(x, y);
        self.current_contour.add_edge(EdgeSegment::Quadratic(
            QuadraticSegment::new(self.current_point, control, end)
        ));
        self.current_point = end;
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let control1 = Point2::new(x1, y1);
        let control2 = Point2::new(x2, y2);
        let end = Point2::new(x, y);
        self.current_contour.add_edge(EdgeSegment::Cubic(
            CubicSegment::new(self.current_point, control1, control2, end)
        ));
        self.current_point = end;
    }

    fn close(&mut self) {
        // Close the contour by adding a line back to start if needed
        if self.current_point.distance(self.contour_start) > 1e-6 {
            self.current_contour.add_edge(EdgeSegment::Line(
                LineSegment::new(self.current_point, self.contour_start)
            ));
        }
        if !self.current_contour.is_empty() {
            self.contours.push(std::mem::take(&mut self.current_contour));
        }
        self.current_point = self.contour_start;
    }
}

/// Extract all printable ASCII glyphs from a font.
///
/// This is useful for pre-generating SDF atlases for common characters.
pub fn extract_ascii_shapes(face: &Face) -> Vec<(char, GlyphId, TtfShape)> {
    let mut shapes = Vec::new();

    for c in ' '..='~' {
        if let Some(glyph_id) = face.glyph_index(c) {
            if let Some(shape) = TtfShape::from_glyph(face, glyph_id) {
                shapes.push((c, glyph_id, shape));
            }
        }
    }

    shapes
}

/// Get glyph metrics for a character.
pub struct GlyphMetrics {
    /// Glyph ID
    pub glyph_id: GlyphId,
    /// Advance width in font units
    pub advance_width: u16,
    /// Left side bearing in font units
    pub left_side_bearing: i16,
    /// Bounding box (if available)
    pub bounds: Option<ttf_parser::Rect>,
}

/// Get metrics for a glyph.
pub fn get_glyph_metrics(face: &Face, glyph_id: GlyphId) -> Option<GlyphMetrics> {
    let advance_width = face.glyph_hor_advance(glyph_id)?;
    let left_side_bearing = face.glyph_hor_side_bearing(glyph_id).unwrap_or(0);
    let bounds = face.glyph_bounding_box(glyph_id);

    Some(GlyphMetrics {
        glyph_id,
        advance_width,
        left_side_bearing,
        bounds,
    })
}

#[cfg(test)]
mod tests {
    // Tests would require a font file, which we don't have in the test environment
    // These would be integration tests with actual font files
}

//! MSDF/SDF generation core algorithm.
//!
//! # Coordinate Systems
//!
//! This module handles the conversion between two different coordinate systems:
//!
//! - **TrueType/Font coordinates (Y-up)**: Font glyphs use a coordinate system where
//!   the Y-axis points upward. The baseline is at Y=0, ascenders go up (positive Y),
//!   and descenders go down (negative Y).
//!
//! - **Image/Bitmap coordinates (Y-down)**: Standard image formats (PNG, etc.) use a
//!   coordinate system where row 0 is at the top of the image and Y increases downward.
//!
//! During SDF generation, we flip the Y-axis so that the output bitmap can be saved
//! directly to standard image formats without appearing upside-down. This is done by
//! mapping bitmap row `y` to font coordinate `(height - 1 - y)`.
//!
//! # Origin Tracking
//!
//! The [`GeneratedBitmap`] struct includes transform information that allows callers
//! to determine where the shape's origin (0, 0) maps to within the output bitmap.
//! This is essential for text rendering, where glyphs must be positioned relative
//! to the typographic baseline.
//!
//! # Variable-Size Glyph Generation
//!
//! The [`MsdfGenerator::generate_glyph`] method produces tight-fitting bitmaps sized
//! to the glyph content plus SDF range padding. This is ideal for atlas packing where
//! each glyph should occupy minimal space. The returned [`GeneratedGlyph`] includes
//! [`PlaneBounds`] which provide typographic positioning in em units for easy text
//! rendering at any font size.

use super::bitmap::Bitmap;
use super::config::{DistanceFieldFormat, MsdfConfig};
use super::contour_flattening::coordinate_cross_contour_colors;
use super::edge_coloring::color_edges_with_forced;
use super::error_correction::{
    ErrorCorrectionConfig, ErrorCorrectionMode, OutlineProbe, correct_errors,
};
use super::planarizer;
use crate::error::Result;
use crate::math::{EdgeSegment, Point2, Rect, Shape, ShapeIndex, SignedDistance};

/// Result of MSDF/SDF generation, containing the bitmap and transform metadata.
///
/// The transform fields allow callers to determine where the shape's coordinate
/// system maps to within the output bitmap. This is essential for correctly
/// positioning glyphs during text rendering.
///
/// # Coordinate Convention
///
/// - `translate_x` and `translate_y` are in **bitmap pixel coordinates**
/// - The bitmap uses Y-down coordinates (row 0 at top)
/// - The shape origin (0, 0) maps to bitmap position (`translate_x`, `translate_y`)
///   after accounting for the Y-flip
///
/// # Computing Glyph Origin
///
/// For text rendering, you typically need to know where the glyph's typographic
/// origin (baseline cursor position) ended up in the bitmap:
///
/// ```
/// # use fontdf::{MsdfConfig, MsdfGenerator, Shape};
/// # let result = MsdfGenerator::new().generate(&mut Shape::new(), &MsdfConfig::new(32, 32));
/// // Where shape x=0 maps in the bitmap (horizontal origin)
/// let _origin_x = result.translate_x;
///
/// // Where shape y=0 maps in the bitmap (baseline), accounting for Y-flip
/// let _origin_y = (result.bitmap.height() as f32) - result.translate_y;
/// ```
#[derive(Debug, Clone)]
pub struct GeneratedBitmap {
    /// The generated distance field bitmap.
    pub bitmap: Bitmap,

    /// Scale factor applied during generation (shape units → pixels).
    ///
    /// To convert a distance in shape units to pixels: `distance_px = distance * scale`
    pub scale: f32,

    /// X translation in bitmap pixels.
    ///
    /// This is where shape coordinate x=0 maps to in the bitmap.
    /// Combined with `scale`, defines the full transform from shape to bitmap coordinates.
    pub translate_x: f32,

    /// Y translation in bitmap pixels (in font/shape coordinate space, Y-up).
    ///
    /// **Important**: This value is in the pre-flip coordinate space. The bitmap
    /// stores pixels with Y-down (row 0 at top), but this translation is computed
    /// before the Y-flip is applied during generation.
    ///
    /// To find where the shape's y=0 (baseline) maps in bitmap coordinates:
    /// ```
    /// # use fontdf::{MsdfConfig, MsdfGenerator, Shape};
    /// # let res = MsdfGenerator::new().generate(&mut Shape::new(), &MsdfConfig::new(32, 32));
    /// # let (bitmap, translate_y) = (&res.bitmap, res.translate_y);
    /// let _baseline_in_bitmap = (bitmap.height() as f32) - translate_y;
    /// ```
    pub translate_y: f32,
}

/// Glyph quad bounds relative to typographic origin, in em units (0-1 = 1em).
///
/// To render at a specific font size, multiply all values by `font_size`.
/// The origin (0, 0) represents the pen position on the baseline.
///
/// # Example
///
/// ```
/// # use fontdf::PlaneBounds;
/// # let plane_bounds = PlaneBounds::new(-0.02, -0.05, 0.6, 0.75);
/// # let (pen_x, baseline_y, font_size) = (10.0f32, 100.0f32, 32.0f32);
/// let _x = pen_x + plane_bounds.left * font_size;
/// let _y = baseline_y + plane_bounds.bottom * font_size;
/// let _w = plane_bounds.width() * font_size;
/// let _h = plane_bounds.height() * font_size;
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlaneBounds {
    /// Left edge relative to pen position (negative = extends left of pen)
    pub left: f32,
    /// Bottom edge relative to baseline (negative = descender)
    pub bottom: f32,
    /// Right edge relative to pen position
    pub right: f32,
    /// Top edge relative to baseline (positive = ascender)
    pub top: f32,
}

impl PlaneBounds {
    /// Create new plane bounds.
    #[inline]
    pub const fn new(left: f32, bottom: f32, right: f32, top: f32) -> Self {
        Self {
            left,
            bottom,
            right,
            top,
        }
    }

    /// Create plane bounds from a Rect (in em units).
    #[inline]
    pub fn from_rect(rect: Rect) -> Self {
        Self {
            left: rect.min.x,
            bottom: rect.min.y,
            right: rect.max.x,
            top: rect.max.y,
        }
    }

    /// Width of the glyph quad in em units.
    #[inline]
    pub fn width(&self) -> f32 {
        self.right - self.left
    }

    /// Height of the glyph quad in em units.
    #[inline]
    pub fn height(&self) -> f32 {
        self.top - self.bottom
    }

    /// Check if bounds are empty (zero or negative area).
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.left >= self.right || self.bottom >= self.top
    }
}

impl Default for PlaneBounds {
    fn default() -> Self {
        Self {
            left: 0.0,
            bottom: 0.0,
            right: 0.0,
            top: 0.0,
        }
    }
}

/// Transform parameters for glyph distance field generation.
///
/// Bundles the coordinate mapping parameters needed to convert between
/// bitmap pixel coordinates and shape (em unit) coordinates.
#[derive(Debug, Clone, Copy)]
struct GlyphTransform {
    /// SDF range in pixels (distance field extent).
    range: f32,
    /// Scale factor from em units to pixels.
    scale: f32,
    /// Inverse scale (1/scale) for pixel to em conversion.
    inv_scale: f32,
    /// X translation: where shape x=0 maps in bitmap pixels.
    translate_x: f32,
    /// Y translation: where shape y=0 maps in bitmap pixels.
    translate_y: f32,
}

/// Result of generating a glyph with tight bounds.
///
/// Unlike [`GeneratedBitmap`], this struct is designed for atlas packing workflows
/// where each glyph bitmap is sized to fit its content with minimal padding.
///
/// The [`plane_bounds`](Self::plane_bounds) field provides positioning information
/// in em units, making it trivial to render text at any font size.
#[derive(Debug, Clone)]
pub struct GeneratedGlyph {
    /// The distance field bitmap (sized to content + padding).
    pub bitmap: Bitmap,

    /// Glyph bounds in em units relative to typographic origin (pen position on baseline).
    ///
    /// To position the glyph at render time:
    /// ```
    /// # use fontdf::PlaneBounds;
    /// # let plane_bounds = PlaneBounds::new(-0.02, -0.05, 0.6, 0.75);
    /// # let (pen_x, baseline_y, font_size) = (10.0f32, 100.0f32, 32.0f32);
    /// let _x = pen_x + plane_bounds.left * font_size;
    /// let _y = baseline_y + plane_bounds.bottom * font_size;
    /// ```
    pub plane_bounds: PlaneBounds,
}

/// The MSDF generator.
///
/// This is the main entry point for generating distance fields from shapes.
#[derive(Debug, Clone, Default)]
pub struct MsdfGenerator {
    /// How to remove the false edges a multi-channel encoding can introduce
    /// between texels.
    ///
    /// [`generate`](Self::generate) takes this from its [`MsdfConfig`] instead,
    /// which carries its own; this field is what the positional
    /// [`generate_glyph`](Self::generate_glyph) entry point uses.
    error_correction: ErrorCorrectionConfig,
}

impl MsdfGenerator {
    /// Create a new generator
    pub fn new() -> Self {
        Self::default()
    }

    /// Set how false edges between texels are removed, for
    /// [`generate_glyph`](Self::generate_glyph).
    pub fn with_error_correction(mut self, error_correction: ErrorCorrectionConfig) -> Self {
        self.error_correction = error_correction;
        self
    }

    /// Generate a distance field from a shape.
    ///
    /// Returns a [`GeneratedBitmap`] containing the distance field and the transform
    /// parameters used during generation. The transform can be used to determine
    /// where the shape's origin maps to within the bitmap.
    ///
    /// The shape is modified in place to add edge coloring for MSDF/MTSDF.
    ///
    /// This method does not validate the shape or config. For validated generation,
    /// use [`try_generate`](Self::try_generate).
    pub fn generate(&self, shape: &mut Shape, config: &MsdfConfig) -> GeneratedBitmap {
        let bitmap = Bitmap::new(config.width, config.height, config.format);
        self.generate_into(shape, config, bitmap)
    }

    /// Generate a distance field from a shape with validation.
    ///
    /// This validates both the configuration and the shape before generation.
    /// Use this method when working with untrusted input (e.g., user-provided fonts).
    ///
    /// The shape is modified in place to add edge coloring for MSDF/MTSDF.
    pub fn try_generate(&self, shape: &mut Shape, config: &MsdfConfig) -> Result<GeneratedBitmap> {
        config.validate()?;
        shape.validate()?;
        let bitmap = Bitmap::try_new(config.width, config.height, config.format)?;
        Ok(self.generate_into(shape, config, bitmap))
    }

    fn generate_into(
        &self,
        shape: &mut Shape,
        config: &MsdfConfig,
        mut bitmap: Bitmap,
    ) -> GeneratedBitmap {
        // Step 0: Pre-compute and cache winding for all contours
        // This is needed for correct signed distance calculation
        for contour in &mut shape.contours {
            contour.winding(); // Computes and caches
        }

        // Resolve self-intersections to prevent artifacts
        let forced_corners = planarizer::resolve_intersections(shape);

        // Step 1: Apply edge coloring if needed
        if config.format != DistanceFieldFormat::Sdf {
            color_edges_with_forced(shape, config.angle_threshold, &forced_corners);

            // Step 1b: Coordinate colors at cross-contour intersections
            // This handles overlapping same-winding contours (component composition)
            coordinate_cross_contour_colors(shape, &forced_corners);
        }

        // Step 2: Compute transform
        let bounds = shape.bounds();
        let (scale, translate_x, translate_y) = config.compute_transform(bounds);
        let transform = GlyphTransform {
            range: config.range,
            scale,
            inv_scale: 1.0 / scale,
            translate_x,
            translate_y,
        };

        // Step 3: Generate distance field
        match config.format {
            DistanceFieldFormat::Sdf => {
                self.generate_sdf(shape, &mut bitmap, config, scale, translate_x, translate_y);
            }
            DistanceFieldFormat::Msdf => {
                self.generate_msdf(shape, &mut bitmap, config, scale, translate_x, translate_y);
                correct_field_errors(&mut bitmap, shape, &transform, &config.error_correction);
            }
            DistanceFieldFormat::Mtsdf => {
                self.generate_mtsdf(shape, &mut bitmap, config, scale, translate_x, translate_y);
                correct_field_errors(&mut bitmap, shape, &transform, &config.error_correction);
            }
        }

        GeneratedBitmap {
            bitmap,
            scale,
            translate_x,
            translate_y,
        }
    }

    /// Generate a glyph bitmap sized to fit its content.
    ///
    /// Unlike [`generate()`](Self::generate) which uses fixed dimensions, this sizes the
    /// output bitmap to exactly fit the glyph shape plus SDF range padding. This is
    /// ideal for atlas packing where each glyph should occupy minimal space.
    ///
    /// # Arguments
    ///
    /// * `shape` - The glyph shape (will be modified for edge coloring)
    /// * `glyph_bounds` - Glyph bounds in em units (from font metrics)
    /// * `em_size` - Pixels per em (e.g., 48.0)
    /// * `range` - SDF range in pixels
    /// * `format` - Output format (SDF/MSDF/MTSDF)
    ///
    /// # Returns
    ///
    /// A [`GeneratedGlyph`] containing the tight-fitting bitmap and plane bounds
    /// in em units for text rendering.
    ///
    /// # Example
    ///
    /// ```
    /// use fontdf::{Contour, DistanceFieldFormat, MsdfGenerator, Point2, Rect, Shape};
    ///
    /// let generator = MsdfGenerator::new();
    /// let mut contour = Contour::new();
    /// contour.add_line(Point2::new(0.0, 0.0), Point2::new(0.5, 0.0));
    /// contour.add_line(Point2::new(0.5, 0.0), Point2::new(0.5, 0.7));
    /// contour.add_line(Point2::new(0.5, 0.7), Point2::new(0.0, 0.7));
    /// contour.add_line(Point2::new(0.0, 0.7), Point2::new(0.0, 0.0));
    /// let mut shape = Shape::new();
    /// shape.add_contour(contour);
    /// let glyph_bounds = Rect::new(Point2::new(0.0, 0.0), Point2::new(0.5, 0.7));
    ///
    /// let result = generator.generate_glyph(
    ///     &mut shape,
    ///     glyph_bounds,
    ///     48.0,                        // 48 pixels per em
    ///     4.0,                         // 4 pixel SDF range
    ///     DistanceFieldFormat::Mtsdf,
    /// );
    ///
    /// assert!(result.bitmap.width() > 0);
    /// assert!(result.plane_bounds.width() > 0.5);
    /// ```
    pub fn generate_glyph(
        &self,
        shape: &mut Shape,
        glyph_bounds: Rect,
        em_size: f32,
        range: f32,
        format: DistanceFieldFormat,
    ) -> GeneratedGlyph {
        // Handle empty shapes (e.g., space character)
        if glyph_bounds.is_empty() || shape.contours.is_empty() {
            return GeneratedGlyph {
                bitmap: Bitmap::new(0, 0, format),
                plane_bounds: PlaneBounds::default(),
            };
        }

        // Convert glyph bounds from em units to pixels
        let pixel_bounds = Rect::new(
            Point2::new(glyph_bounds.min.x * em_size, glyph_bounds.min.y * em_size),
            Point2::new(glyph_bounds.max.x * em_size, glyph_bounds.max.y * em_size),
        );

        // Add SDF range padding to get the bitmap size
        let padded_bounds = pixel_bounds.expand(range);

        // Compute bitmap dimensions (round up to ensure coverage)
        // Use a small epsilon to avoid floating-point errors causing spurious rounding up
        // (e.g., 32.0000001 becoming 33 instead of 32)
        const EPSILON: f32 = 1e-4;
        // Glyph bitmap dimensions are small positive values; clamping before
        // the cast makes it sound for degenerate bounds too.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        fn to_pixel_dim(value: f32) -> u32 {
            let rounded = if (value - value.round()).abs() < EPSILON {
                value.round()
            } else {
                value.ceil()
            };
            rounded.clamp(1.0, u32::MAX as f32) as u32
        }
        let width = to_pixel_dim(padded_bounds.width());
        let height = to_pixel_dim(padded_bounds.height());

        // plane_bounds must match the ACTUAL bitmap dimensions exactly.
        // This ensures correct UV-to-screen mapping when rendering.
        //
        // The bitmap covers from padded_bounds.min to padded_bounds.min + (width, height).
        // Convert these pixel coordinates back to em units for plane_bounds.
        let plane_bounds = PlaneBounds::new(
            padded_bounds.min.x / em_size,
            padded_bounds.min.y / em_size,
            (padded_bounds.min.x + width as f32) / em_size,
            (padded_bounds.min.y + height as f32) / em_size,
        );

        // Step 0: Pre-compute and cache winding for all contours
        for contour in &mut shape.contours {
            contour.winding();
        }

        // Resolve self-intersections to prevent artifacts
        let forced_corners = planarizer::resolve_intersections(shape);

        // Step 1: Apply edge coloring if needed
        if format != DistanceFieldFormat::Sdf {
            color_edges_with_forced(shape, std::f32::consts::PI * 3.0 / 180.0, &forced_corners); // 3 degrees

            // Step 1b: Coordinate colors at cross-contour intersections
            // This handles overlapping same-winding contours (component composition)
            coordinate_cross_contour_colors(shape, &forced_corners);
        }

        // Step 2: Create output bitmap
        let mut bitmap = Bitmap::new(width, height, format);

        // Step 3: Generate distance field
        // The transform maps bitmap pixels to shape coordinates (em units * em_size = pixels)
        // We position so that shape origin (0,0) corresponds to a specific bitmap location
        //
        // translate_x: where x=0 in shape coordinates maps to in bitmap pixels
        // translate_y: where y=0 in shape coordinates maps to in bitmap pixels
        //
        // Since padded_bounds.min represents the left/bottom of the bitmap in pixel coords,
        // shape x=0 maps to bitmap x = -padded_bounds.min.x = range - glyph_bounds.min.x * em_size
        let translate_x = -padded_bounds.min.x;
        let translate_y = -padded_bounds.min.y;

        // Scale is 1.0 because shape is already in pixel units (em_size applied to bounds)
        // But the actual shape is still in em units, so we need em_size as scale
        let transform = GlyphTransform {
            range,
            scale: em_size,
            inv_scale: 1.0 / em_size,
            translate_x,
            translate_y,
        };

        match format {
            DistanceFieldFormat::Sdf => {
                self.generate_glyph_sdf(shape, &mut bitmap, &transform);
            }
            DistanceFieldFormat::Msdf => {
                self.generate_glyph_msdf(shape, &mut bitmap, &transform);
                correct_field_errors(&mut bitmap, shape, &transform, &self.error_correction);
            }
            DistanceFieldFormat::Mtsdf => {
                self.generate_glyph_mtsdf(shape, &mut bitmap, &transform);
                correct_field_errors(&mut bitmap, shape, &transform, &self.error_correction);
            }
        }

        GeneratedGlyph {
            bitmap,
            plane_bounds,
        }
    }

    /// Generate SDF for a variable-size glyph bitmap.
    fn generate_glyph_sdf(&self, shape: &Shape, bitmap: &mut Bitmap, transform: &GlyphTransform) {
        let height = bitmap.height();
        let width = bitmap.width();
        let index = shape.index();

        for y in 0..height {
            for x in 0..width {
                // Convert bitmap pixel to shape coordinates
                // Y is flipped for image coordinate system
                let px = (x as f32 + 0.5 - transform.translate_x) * transform.inv_scale;
                let flipped_y = height - 1 - y;
                let py = (flipped_y as f32 + 0.5 - transform.translate_y) * transform.inv_scale;
                let point = Point2::new(px, py);

                // Compute minimum unsigned distance to any edge
                let min_abs_dist = min_abs_distance(shape, &index, point);

                // Determine sign using point-in-polygon test
                let inside = shape.contains_point_indexed(point, &index);
                let sign = if inside { 1.0 } else { -1.0 };

                // Scale distance to pixel units and encode
                let pixel_dist = sign * min_abs_dist * transform.scale;
                let encoded = Bitmap::encode_distance(pixel_dist, transform.range);
                bitmap.set_channel(x, y, 0, encoded);
            }
        }
    }

    /// Generate MSDF for a variable-size glyph bitmap.
    fn generate_glyph_msdf(&self, shape: &Shape, bitmap: &mut Bitmap, transform: &GlyphTransform) {
        let height = bitmap.height();
        let width = bitmap.width();
        let index = shape.index();

        for y in 0..height {
            for x in 0..width {
                let px = (x as f32 + 0.5 - transform.translate_x) * transform.inv_scale;
                let flipped_y = height - 1 - y;
                let py = (flipped_y as f32 + 0.5 - transform.translate_y) * transform.inv_scale;
                let point = Point2::new(px, py);

                let inside = shape.contains_point_indexed(point, &index);
                let sign = if inside { 1.0 } else { -1.0 };
                let (r, g, b) = self.compute_channel_distances(shape, &index, point, sign);

                let r_encoded = Bitmap::encode_distance(r * transform.scale, transform.range);
                let g_encoded = Bitmap::encode_distance(g * transform.scale, transform.range);
                let b_encoded = Bitmap::encode_distance(b * transform.scale, transform.range);

                bitmap.set_channel(x, y, 0, r_encoded);
                bitmap.set_channel(x, y, 1, g_encoded);
                bitmap.set_channel(x, y, 2, b_encoded);
            }
        }
    }

    /// Generate MTSDF for a variable-size glyph bitmap.
    fn generate_glyph_mtsdf(&self, shape: &Shape, bitmap: &mut Bitmap, transform: &GlyphTransform) {
        let height = bitmap.height();
        let width = bitmap.width();
        let index = shape.index();

        for y in 0..height {
            for x in 0..width {
                let px = (x as f32 + 0.5 - transform.translate_x) * transform.inv_scale;
                let flipped_y = height - 1 - y;
                let py = (flipped_y as f32 + 0.5 - transform.translate_y) * transform.inv_scale;
                let point = Point2::new(px, py);

                // One point-in-polygon test serves both the channel distances and the
                // true SDF; the sign is a property of the pixel, not of the channel.
                let inside = shape.contains_point_indexed(point, &index);
                let sign = if inside { 1.0 } else { -1.0 };

                let (r, g, b) = self.compute_channel_distances(shape, &index, point, sign);

                // Compute true SDF for alpha channel
                let min_abs_dist = min_abs_distance(shape, &index, point);
                let true_sdf = if inside { min_abs_dist } else { -min_abs_dist };

                let r_encoded = Bitmap::encode_distance(r * transform.scale, transform.range);
                let g_encoded = Bitmap::encode_distance(g * transform.scale, transform.range);
                let b_encoded = Bitmap::encode_distance(b * transform.scale, transform.range);
                let a_encoded =
                    Bitmap::encode_distance(true_sdf * transform.scale, transform.range);

                bitmap.set_channel(x, y, 0, r_encoded);
                bitmap.set_channel(x, y, 1, g_encoded);
                bitmap.set_channel(x, y, 2, b_encoded);
                bitmap.set_channel(x, y, 3, a_encoded);
            }
        }
    }

    /// Generate a simple SDF (single channel).
    fn generate_sdf(
        &self,
        shape: &Shape,
        bitmap: &mut Bitmap,
        config: &MsdfConfig,
        scale: f32,
        translate_x: f32,
        translate_y: f32,
    ) {
        let inv_scale = 1.0 / scale;
        let index = shape.index();

        for y in 0..config.height {
            for x in 0..config.width {
                // Convert bitmap pixel (x, y) to shape/font coordinates (px, py).
                //
                // The Y-axis is flipped here: bitmap row 0 corresponds to the TOP of the
                // glyph (highest Y in font coordinates), and bitmap row (height-1)
                // corresponds to the BOTTOM (lowest Y in font coordinates).
                //
                // Without this flip, the output would appear upside-down when saved to
                // standard image formats like PNG, which expect row 0 at the top.
                //
                // The +0.5 offset samples at pixel centers rather than corners.
                let px = (x as f32 + 0.5 - translate_x) * inv_scale;
                let flipped_y = config.height - 1 - y;
                let py = (flipped_y as f32 + 0.5 - translate_y) * inv_scale;
                let point = Point2::new(px, py);

                // Compute minimum unsigned distance to any edge
                let min_abs_dist = min_abs_distance(shape, &index, point);

                // Determine sign using point-in-polygon test (handles holes correctly)
                // Standard MSDF convention: positive = inside, negative = outside
                let inside = shape.contains_point_indexed(point, &index);
                let sign = if inside { 1.0 } else { -1.0 };

                // Scale distance to pixel units and encode
                let pixel_dist = sign * min_abs_dist * scale;
                let encoded = Bitmap::encode_distance(pixel_dist, config.range);
                bitmap.set_channel(x, y, 0, encoded);
            }
        }
    }

    /// Generate an MSDF (multi-channel).
    fn generate_msdf(
        &self,
        shape: &Shape,
        bitmap: &mut Bitmap,
        config: &MsdfConfig,
        scale: f32,
        translate_x: f32,
        translate_y: f32,
    ) {
        let inv_scale = 1.0 / scale;
        let index = shape.index();

        for y in 0..config.height {
            for x in 0..config.width {
                // Convert bitmap pixel to shape coordinates (see generate_sdf for detailed explanation)
                // Y is flipped to convert from image coordinates (Y-down) to font coordinates (Y-up)
                let px = (x as f32 + 0.5 - translate_x) * inv_scale;
                let flipped_y = config.height - 1 - y;
                let py = (flipped_y as f32 + 0.5 - translate_y) * inv_scale;
                let point = Point2::new(px, py);

                // Compute signed distance for each color channel
                let inside = shape.contains_point_indexed(point, &index);
                let sign = if inside { 1.0 } else { -1.0 };
                let (r, g, b) = self.compute_channel_distances(shape, &index, point, sign);

                // Scale to pixel units and encode
                let r_encoded = Bitmap::encode_distance(r * scale, config.range);
                let g_encoded = Bitmap::encode_distance(g * scale, config.range);
                let b_encoded = Bitmap::encode_distance(b * scale, config.range);

                bitmap.set_channel(x, y, 0, r_encoded);
                bitmap.set_channel(x, y, 1, g_encoded);
                bitmap.set_channel(x, y, 2, b_encoded);
            }
        }
    }

    /// Generate an MTSDF (multi-channel + true SDF).
    fn generate_mtsdf(
        &self,
        shape: &Shape,
        bitmap: &mut Bitmap,
        config: &MsdfConfig,
        scale: f32,
        translate_x: f32,
        translate_y: f32,
    ) {
        let inv_scale = 1.0 / scale;
        let index = shape.index();

        for y in 0..config.height {
            for x in 0..config.width {
                // Convert bitmap pixel to shape coordinates (see generate_sdf for detailed explanation)
                // Y is flipped to convert from image coordinates (Y-down) to font coordinates (Y-up)
                let px = (x as f32 + 0.5 - translate_x) * inv_scale;
                let flipped_y = config.height - 1 - y;
                let py = (flipped_y as f32 + 0.5 - translate_y) * inv_scale;
                let point = Point2::new(px, py);

                // One point-in-polygon test serves both the channel distances and the
                // true SDF; the sign is a property of the pixel, not of the channel.
                let inside = shape.contains_point_indexed(point, &index);
                let sign = if inside { 1.0 } else { -1.0 };

                // Compute signed distance for each color channel
                let (r, g, b) = self.compute_channel_distances(shape, &index, point, sign);

                // Compute true SDF (minimum unsigned distance, then apply sign from contains_point)
                // This correctly handles shapes with holes using the non-zero winding fill rule
                let min_abs_dist = min_abs_distance(shape, &index, point);
                let true_sdf = if inside { min_abs_dist } else { -min_abs_dist };

                // Scale to pixel units and encode
                let r_encoded = Bitmap::encode_distance(r * scale, config.range);
                let g_encoded = Bitmap::encode_distance(g * scale, config.range);
                let b_encoded = Bitmap::encode_distance(b * scale, config.range);
                let a_encoded = Bitmap::encode_distance(true_sdf * scale, config.range);

                bitmap.set_channel(x, y, 0, r_encoded);
                bitmap.set_channel(x, y, 1, g_encoded);
                bitmap.set_channel(x, y, 2, b_encoded);
                bitmap.set_channel(x, y, 3, a_encoded);
            }
        }
    }

    /// Compute the signed distance for each RGB channel.
    ///
    /// Returns (red_distance, green_distance, blue_distance).
    ///
    /// Sign convention (standard MSDF):
    /// - Positive distance = inside the shape
    /// - Negative distance = outside the shape
    fn compute_channel_distances(
        &self,
        shape: &Shape,
        index: &ShapeIndex,
        point: Point2,
        sign: f32,
    ) -> (f32, f32, f32) {
        // Each channel follows the nearest edge that carries its colour. Which
        // edge that is gets decided on the true distance, exactly as a
        // single-channel field would; the extension past the endpoints is
        // applied afterwards, to the winner only. Picking the winner on the
        // extended distance instead would let a far-away edge whose line happens
        // to pass nearby capture the channel.
        let mut best_r: Option<&EdgeSegment> = None;
        let mut best_g: Option<&EdgeSegment> = None;
        let mut best_b: Option<&EdgeSegment> = None;
        let mut min_r = SignedDistance::INFINITE;
        let mut min_g = SignedDistance::INFINITE;
        let mut min_b = SignedDistance::INFINITE;

        // The nearest edge of any colour, which is where the geometry says the
        // outline is. Used only to check the per-edge sign convention against
        // the shape-level one below.
        let mut min_any = SignedDistance::INFINITE;

        for (contour, contour_index) in shape.contours.iter().zip(&index.contours) {
            let worst = min_r
                .distance
                .abs()
                .max(min_g.distance.abs())
                .max(min_b.distance.abs());
            if cannot_improve(contour_index.bounds.distance_squared_to_point(point), worst) {
                continue;
            }

            for (edge, edge_bounds) in contour.edges.iter().zip(&contour_index.edges) {
                let color = edge.color();

                // An edge can only lower the channels it is assigned to, so it is
                // dead weight once it is farther away than every one of them.
                let mut limit = 0.0f32;
                if color.red {
                    limit = limit.max(min_r.distance.abs());
                }
                if color.green {
                    limit = limit.max(min_g.distance.abs());
                }
                if color.blue {
                    limit = limit.max(min_b.distance.abs());
                }
                if limit == 0.0
                    || cannot_improve(edge_bounds.distance_squared_to_point(point), limit)
                {
                    continue;
                }

                let dist = edge.signed_distance(point);
                min_any = min_any.select_closer(dist);

                // The comparison breaks a tie on orthogonality, which is what
                // decides between the two edges meeting at a corner when a point
                // is equidistant from both -- the case this whole function exists
                // to get right.
                if color.red && dist < min_r {
                    min_r = dist;
                    best_r = Some(edge);
                }
                if color.green && dist < min_g {
                    min_g = dist;
                    best_g = Some(edge);
                }
                if color.blue && dist < min_b {
                    min_b = dist;
                    best_b = Some(edge);
                }
            }
        }

        // An edge signs by which side of its own direction a point falls on, so
        // what that sign *means* depends on the contour's winding: inside is
        // positive around a clockwise contour (TrueType outers) and negative
        // around a counter-clockwise one. `Contour::signed_distance` resolves
        // that by consulting the cached winding; this loop deliberately does not
        // go through it, because overlapping contours make per-contour winding
        // the wrong authority and the caller has already settled the question
        // for the whole pixel with one non-zero winding test.
        //
        // The negation here therefore assumes nothing -- it lands the channels
        // in the field's convention for one winding and the wrong way round for
        // the other, and the check below is what actually decides.
        let channel = |edge: Option<&EdgeSegment>, fallback: &SignedDistance| -> f32 {
            match edge {
                Some(edge) => -edge.pseudo_distance(point).distance,
                None => sign * fallback.distance.abs(),
            }
        };

        let (r, g, b) = (
            channel(best_r, &min_r),
            channel(best_g, &min_g),
            channel(best_b, &min_b),
        );

        // Orient the triple against the nearest edge of any colour. This is not
        // only an overlap safeguard: it is what makes the negation above correct
        // for both windings, and it fires for every pixel of a clockwise
        // contour. Flipping all three together is the point -- a channel
        // reoriented on its own would dissent from the median.
        let implied = -min_any.distance;
        if implied != 0.0 && implied.is_finite() && implied.signum() != sign.signum() {
            (-r, -g, -b)
        } else {
            (r, g, b)
        }
    }
}

/// Remove false edges the multi-channel encoding introduced between texels.
///
/// Both generation paths end here so that an atlas glyph and a directly
/// generated bitmap of the same outline agree.
fn correct_field_errors(
    bitmap: &mut Bitmap,
    shape: &Shape,
    transform: &GlyphTransform,
    config: &ErrorCorrectionConfig,
) {
    if config.mode == ErrorCorrectionMode::Disabled {
        return;
    }
    let index = shape.index();
    let probe = OutlineProbe {
        shape,
        index: &index,
        scale: transform.scale,
        translate_x: transform.translate_x,
        translate_y: transform.translate_y,
        height: bitmap.height(),
    };
    correct_errors(bitmap, transform.range, Some(&probe), config);
}

/// Can an edge at squared lower-bound distance `bound_sq` beat a best-so-far of `best`?
///
/// `SignedDistance::compare_with_tolerance` treats two distances as tied when they are
/// within `1e-6`, and breaks the tie on the pseudo-distance, so a candidate merely
/// larger than `best` can still displace it. Skipping is therefore only safe beyond
/// that tolerance, and the margin is relative as well as absolute because the shape may
/// be in em units or in font units, where `1e-6` is below the float precision of the
/// coordinates themselves.
#[inline]
fn cannot_improve(bound_sq: f32, best: f32) -> bool {
    if !best.is_finite() {
        return false;
    }
    let limit = best + best * 1e-6 + 1e-6;
    bound_sq > limit * limit
}

/// Minimum unsigned distance from `point` to any contour of the shape.
///
/// Equivalent to taking `Contour::signed_distance` for every contour and keeping the
/// smallest absolute value, which is what the unpruned loops did; the per-contour
/// `select_closer` chain is reproduced edge by edge so that the pseudo-distance
/// tie-breaking still picks the same edge.
pub(super) fn min_abs_distance(shape: &Shape, index: &ShapeIndex, point: Point2) -> f32 {
    let mut best = f32::INFINITY;

    for (contour, contour_index) in shape.contours.iter().zip(&index.contours) {
        if cannot_improve(contour_index.bounds.distance_squared_to_point(point), best) {
            continue;
        }

        let mut min_dist = SignedDistance::INFINITE;
        for (edge, edge_bounds) in contour.edges.iter().zip(&contour_index.edges) {
            // The running minimum within this contour can never beat the best found
            // in an earlier one, so prune against whichever is tighter.
            let cur = min_dist.distance.abs().min(best);
            if cannot_improve(edge_bounds.distance_squared_to_point(point), cur) {
                continue;
            }
            min_dist = min_dist.select_closer(edge.signed_distance(point));
        }

        let abs_dist = min_dist.distance.abs();
        if abs_dist < best {
            best = abs_dist;
        }
    }

    best
}

/// Compute the median of three values.
///
/// This is used in MSDF shaders to reconstruct the signed distance from RGB channels.
#[inline]
pub fn median(a: f32, b: f32, c: f32) -> f32 {
    a.max(b.min(c)).min(a.min(b).max(c))
}

/// Compute the median of three byte values.
#[inline]
pub fn median_u8(a: u8, b: u8, c: u8) -> u8 {
    a.max(b.min(c)).min(a.min(b).max(c))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Contour;

    /// A multi-channel field reconstructs a sharp corner; a single-channel one
    /// rounds it off. That difference is the entire reason MSDF exists, it is
    /// worth exactly one analytic test, and it has no other guard: every
    /// property the suite checks about a bitmap held just as well while the
    /// three channels were quietly collapsing to the single-channel answer.
    ///
    /// A square gives the answer in closed form. For a point outside one corner
    /// by `(dx, dy)`, a true distance field measures to the vertex --
    /// `-hypot(dx, dy)` -- because that is the nearest point of the outline. The
    /// median of a correct multi-channel field measures to the nearer of the two
    /// edges' infinite extensions instead, `-max(dx, dy)`, which is what keeps
    /// the corner square. The two disagree by more than a quantisation step
    /// wherever `dx` and `dy` differ, so asking which model the field follows is
    /// a decisive question rather than a tolerance.
    #[test]
    fn msdf_reconstructs_a_corner_that_sdf_rounds() {
        const LOW: f32 = 16.0;
        const HIGH: f32 = 48.0;
        const RANGE: f32 = 4.0;

        let mut contour = Contour::new();
        contour.add_line(Point2::new(LOW, LOW), Point2::new(HIGH, LOW));
        contour.add_line(Point2::new(HIGH, LOW), Point2::new(HIGH, HIGH));
        contour.add_line(Point2::new(HIGH, HIGH), Point2::new(LOW, HIGH));
        contour.add_line(Point2::new(LOW, HIGH), Point2::new(LOW, LOW));
        let mut square = Shape::new();
        square.add_contour(contour);

        let config = MsdfConfig {
            width: 32,
            height: 32,
            range: RANGE,
            format: DistanceFieldFormat::Msdf,
            ..Default::default()
        };
        let generated = MsdfGenerator::new().generate(&mut square.clone(), &config);
        let bitmap = &generated.bitmap;

        let mut checked = 0;
        for y in 0..bitmap.height() {
            for x in 0..bitmap.width() {
                // Undo the generator's mapping to find where this texel sampled.
                let px = (x as f32 + 0.5 - generated.translate_x) / generated.scale;
                let flipped = config.height - 1 - y;
                let py = (flipped as f32 + 0.5 - generated.translate_y) / generated.scale;

                // Only the quadrant beyond the top-right corner, and only far
                // enough out that the two models are distinguishable once the
                // field has been quantised to a byte.
                let (dx, dy) = (px - HIGH, py - HIGH);
                if dx <= 0.5 || dy <= 0.5 || (dx - dy).abs() < 1.0 {
                    continue;
                }
                let to_vertex = -dx.hypot(dy) * generated.scale;
                let to_nearer_edge = -dx.max(dy) * generated.scale;
                if to_vertex < -RANGE {
                    continue;
                }

                let median = Bitmap::decode_distance(
                    median_u8(
                        bitmap.get_channel(x, y, 0),
                        bitmap.get_channel(x, y, 1),
                        bitmap.get_channel(x, y, 2),
                    ),
                    RANGE,
                );

                // One quantisation step of an 8-bit field over this range.
                // The measured deviation is a third of that; the wrong answers
                // are whole pixels away, so the bound does not need slack.
                let tolerance = 2.0 * RANGE / 255.0;
                let deviation = (median - to_nearer_edge).abs();
                assert!(
                    deviation <= tolerance,
                    "texel ({x}, {y}), {dx:.2} by {dy:.2} past the corner, reads \
                     {median:.4}px. A square corner is {to_nearer_edge:.4}px \
                     (the nearer edge's extension); rounding it off like a \
                     single-channel field would give {to_vertex:.4}px, and \
                     following the wrong edge of the two meeting at the corner \
                     would give {:.4}px.",
                    -dx.min(dy) * generated.scale
                );
                checked += 1;
            }
        }

        assert!(
            checked >= 8,
            "only {checked} texels fell in the test region"
        );

        // Also check bilinear reconstruction directly at ALL FOUR vertices of
        // the square. A wrap-around edge-coloring bug leaves corner 0 (LOW, LOW)
        // with two identical-color edges, rounding it off like an SDF (~-0.25px)
        // while the other three corners read ~0.0px.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let sample_bilinear = |fx: f32, fy: f32, ch: usize| -> f32 {
            let u = fx - 0.5;
            let v = fy - 0.5;
            let x0 = u.floor();
            let y0 = v.floor();
            let tx = u - x0;
            let ty = v - y0;
            let cx = |x: f32| x.clamp(0.0, (bitmap.width() - 1) as f32) as u32;
            let cy = |y: f32| y.clamp(0.0, (bitmap.height() - 1) as f32) as u32;
            let (xa, xb) = (cx(x0), cx(x0 + 1.0));
            let (ya, yb) = (cy(y0), cy(y0 + 1.0));
            let p00 = Bitmap::decode_distance(bitmap.get_channel(xa, ya, ch), RANGE);
            let p10 = Bitmap::decode_distance(bitmap.get_channel(xb, ya, ch), RANGE);
            let p01 = Bitmap::decode_distance(bitmap.get_channel(xa, yb, ch), RANGE);
            let p11 = Bitmap::decode_distance(bitmap.get_channel(xb, yb, ch), RANGE);
            let top = p00 + (p10 - p00) * tx;
            let bot = p01 + (p11 - p01) * tx;
            top + (bot - top) * ty
        };

        for (name, vx, vy) in [
            ("bottom-left", LOW, LOW),
            ("bottom-right", HIGH, LOW),
            ("top-right", HIGH, HIGH),
            ("top-left", LOW, HIGH),
        ] {
            let fx = vx * generated.scale + generated.translate_x;
            let fy = config.height as f32 - (vy * generated.scale + generated.translate_y);
            let m = median(
                sample_bilinear(fx, fy, 0),
                sample_bilinear(fx, fy, 1),
                sample_bilinear(fx, fy, 2),
            );
            assert!(
                m.abs() <= 0.1,
                "{name} corner ({vx}, {vy}) rounded off: bilinear median = {m:.4}px (expected ~0.0)"
            );
        }
    }

    /// The unpruned loop `min_abs_distance` replaced, kept as the reference to
    /// compare against: the bounding box index is only worth having if it cannot
    /// change an answer.
    fn min_abs_distance_naive(shape: &Shape, point: Point2) -> f32 {
        let mut min_abs_dist = f32::INFINITY;
        for contour in &shape.contours {
            let abs_dist = contour.signed_distance(point).distance.abs();
            if abs_dist < min_abs_dist {
                min_abs_dist = abs_dist;
            }
        }
        min_abs_dist
    }

    /// A glyph-like shape: an outer ring of curves with a hole inside it, so both
    /// the per-contour and per-edge rejections have something to reject.
    fn make_curvy_ringed_shape() -> Shape {
        let mut outer = Contour::new();
        outer.add_cubic(
            Point2::new(0.0, 0.0),
            Point2::new(-6.0, 14.0),
            Point2::new(16.0, 18.0),
            Point2::new(20.0, 6.0),
        );
        outer.add_quadratic(
            Point2::new(20.0, 6.0),
            Point2::new(22.0, -6.0),
            Point2::new(10.0, -4.0),
        );
        outer.add_line(Point2::new(10.0, -4.0), Point2::new(0.0, 0.0));

        let mut hole = Contour::new();
        hole.add_line(Point2::new(8.0, 4.0), Point2::new(8.0, 9.0));
        hole.add_quadratic(
            Point2::new(8.0, 9.0),
            Point2::new(14.0, 11.0),
            Point2::new(13.0, 4.0),
        );
        hole.add_line(Point2::new(13.0, 4.0), Point2::new(8.0, 4.0));

        let mut shape = Shape::new();
        shape.add_contour(outer);
        shape.add_contour(hole);
        shape
    }

    #[test]
    fn test_pruned_distance_matches_unpruned() {
        let mut shape = make_curvy_ringed_shape();
        for contour in &mut shape.contours {
            contour.winding();
        }
        let index = shape.index();

        let area = shape.bounds().expand(5.0);
        let steps = 60;
        for i in 0..=steps {
            for j in 0..=steps {
                let point = Point2::new(
                    area.min.x + area.width() * i as f32 / steps as f32,
                    area.min.y + area.height() * j as f32 / steps as f32,
                );
                let pruned = min_abs_distance(&shape, &index, point);
                let naive = min_abs_distance_naive(&shape, point);
                assert_eq!(
                    pruned.to_bits(),
                    naive.to_bits(),
                    "pruning changed the distance at {point:?}: {pruned} vs {naive}"
                );
            }
        }
    }

    #[test]
    fn test_cannot_improve_never_prunes_a_tie() {
        // A candidate exactly as far away as the best so far can still win on the
        // pseudo-distance tie-break, so it must survive the bounds test.
        assert!(!cannot_improve(4.0, 2.0));
        // So can one within the comparator's tolerance of it.
        assert!(!cannot_improve(2.0 * 2.0 + 1e-7, 2.0));
        // Nothing is pruned before a first candidate exists.
        assert!(!cannot_improve(1e30, f32::INFINITY));
        // Clearly farther away: prune.
        assert!(cannot_improve(4.1, 2.0));
    }

    #[test]
    fn test_distance_field_is_symmetric_for_a_symmetric_shape() {
        // The index visits edges in storage order, so a shape symmetric about its
        // centre must still come out symmetric; an order-dependent prune would show
        // up here as a lopsided field.
        let generator = MsdfGenerator::new();
        let mut shape = make_square_shape();
        let config = MsdfConfig::new(16, 16)
            .with_range(4.0)
            .with_format(DistanceFieldFormat::Sdf);

        let result = generator.generate(&mut shape, &config);

        for y in 0..16 {
            for x in 0..8 {
                let left = result.bitmap.get_channel(x, y, 0);
                let right = result.bitmap.get_channel(15 - x, y, 0);
                assert_eq!(left, right, "row {y} is not symmetric at column {x}");
            }
        }
    }

    fn make_square_shape() -> Shape {
        let mut contour = Contour::new();
        contour.add_line(Point2::new(0.0, 0.0), Point2::new(10.0, 0.0));
        contour.add_line(Point2::new(10.0, 0.0), Point2::new(10.0, 10.0));
        contour.add_line(Point2::new(10.0, 10.0), Point2::new(0.0, 10.0));
        contour.add_line(Point2::new(0.0, 10.0), Point2::new(0.0, 0.0));

        let mut shape = Shape::new();
        shape.add_contour(contour);
        shape
    }

    #[test]
    fn test_generate_sdf() {
        let generator = MsdfGenerator::new();
        let mut shape = make_square_shape();
        let config = MsdfConfig::new(32, 32)
            .with_range(4.0)
            .with_format(DistanceFieldFormat::Sdf);

        let result = generator.generate(&mut shape, &config);

        assert_eq!(result.bitmap.width(), 32);
        assert_eq!(result.bitmap.height(), 32);
        assert_eq!(result.bitmap.channels(), 1);

        // Verify transform values are populated
        assert!(result.scale > 0.0, "Scale should be positive");

        // Center pixel should be inside (> 128 with standard MSDF convention)
        let center = result.bitmap.get_channel(16, 16, 0);
        assert!(
            center > 128,
            "Center should be inside (>128), got {}",
            center
        );
    }

    #[test]
    fn test_generate_msdf() {
        let generator = MsdfGenerator::new();
        let mut shape = make_square_shape();
        let config = MsdfConfig::new(32, 32)
            .with_range(4.0)
            .with_format(DistanceFieldFormat::Msdf);

        let result = generator.generate(&mut shape, &config);

        assert_eq!(result.bitmap.channels(), 3);

        // All three channels should have values
        let r = result.bitmap.get_channel(16, 16, 0);
        let g = result.bitmap.get_channel(16, 16, 1);
        let b = result.bitmap.get_channel(16, 16, 2);

        // Median should indicate "inside" (> 128 with standard MSDF convention)
        let m = median_u8(r, g, b);
        assert!(
            m > 128,
            "Median at center should indicate inside (>128), got {}",
            m
        );
    }

    #[test]
    fn test_generate_mtsdf() {
        let generator = MsdfGenerator::new();
        let mut shape = make_square_shape();
        let config = MsdfConfig::new(32, 32)
            .with_range(4.0)
            .with_format(DistanceFieldFormat::Mtsdf);

        let result = generator.generate(&mut shape, &config);

        assert_eq!(result.bitmap.channels(), 4);

        // Alpha channel should be true SDF (> 128 inside with standard convention)
        let alpha = result.bitmap.get_channel(16, 16, 3);
        assert!(
            alpha > 128,
            "True SDF at center should indicate inside (>128), got {}",
            alpha
        );
    }

    #[test]
    fn test_generated_bitmap_transform() {
        let generator = MsdfGenerator::new();
        let mut shape = make_square_shape(); // 10x10 square at origin
        let config = MsdfConfig::new(64, 64).with_range(4.0);

        let result = generator.generate(&mut shape, &config);

        // The shape is 10x10 starting at (0,0)
        // With range=4, available space is 64-8=56 pixels
        // Scale should be 56/10 = 5.6
        assert!(
            (result.scale - 5.6).abs() < 0.1,
            "Scale should be ~5.6, got {}",
            result.scale
        );

        // Translation should center the scaled shape
        // Scaled shape is 56x56, centered in 64x64 means 4px offset
        // Plus we need to account for shape starting at (0,0)
        assert!(
            result.translate_x > 0.0,
            "translate_x should be positive for centering"
        );
        assert!(
            result.translate_y > 0.0,
            "translate_y should be positive for centering"
        );
    }

    #[test]
    fn test_median() {
        assert_eq!(median(1.0, 2.0, 3.0), 2.0);
        assert_eq!(median(3.0, 1.0, 2.0), 2.0);
        assert_eq!(median(2.0, 3.0, 1.0), 2.0);
        assert_eq!(median(1.0, 1.0, 1.0), 1.0);
    }

    #[test]
    fn test_median_u8() {
        assert_eq!(median_u8(100, 150, 200), 150);
        assert_eq!(median_u8(200, 100, 150), 150);
    }

    #[test]
    fn test_plane_bounds_basic() {
        let bounds = PlaneBounds::new(-0.1, -0.2, 0.5, 0.8);
        assert!((bounds.width() - 0.6).abs() < 1e-6);
        assert!((bounds.height() - 1.0).abs() < 1e-6);
        assert!(!bounds.is_empty());
    }

    #[test]
    fn test_plane_bounds_from_rect() {
        let rect = Rect::new(Point2::new(0.1, 0.2), Point2::new(0.6, 0.9));
        let bounds = PlaneBounds::from_rect(rect);
        assert!((bounds.left - 0.1).abs() < 1e-6);
        assert!((bounds.bottom - 0.2).abs() < 1e-6);
        assert!((bounds.right - 0.6).abs() < 1e-6);
        assert!((bounds.top - 0.9).abs() < 1e-6);
    }

    #[test]
    fn test_plane_bounds_empty() {
        let empty = PlaneBounds::default();
        assert!(empty.is_empty());

        // Zero-width is empty
        let zero_width = PlaneBounds::new(0.0, 0.0, 0.0, 1.0);
        assert!(zero_width.is_empty());

        // Inverted is empty
        let inverted = PlaneBounds::new(1.0, 0.0, 0.0, 1.0);
        assert!(inverted.is_empty());
    }

    /// Create a shape suitable for testing generate_glyph (in em units)
    fn make_em_square_shape() -> Shape {
        // A 0.5 x 0.5 em square starting at (0.1, 0.1)
        let mut contour = Contour::new();
        contour.add_line(Point2::new(0.1, 0.1), Point2::new(0.6, 0.1));
        contour.add_line(Point2::new(0.6, 0.1), Point2::new(0.6, 0.6));
        contour.add_line(Point2::new(0.6, 0.6), Point2::new(0.1, 0.6));
        contour.add_line(Point2::new(0.1, 0.6), Point2::new(0.1, 0.1));

        let mut shape = Shape::new();
        shape.add_contour(contour);
        shape
    }

    #[test]
    fn test_generate_glyph_basic() {
        let generator = MsdfGenerator::new();
        let mut shape = make_em_square_shape();
        let glyph_bounds = Rect::new(Point2::new(0.1, 0.1), Point2::new(0.6, 0.6));

        let result = generator.generate_glyph(
            &mut shape,
            glyph_bounds,
            48.0, // em_size
            4.0,  // range
            DistanceFieldFormat::Sdf,
        );

        // Bitmap should be sized to content + padding
        // Glyph is 0.5em * 48 = 24px, plus 2 * 4px range = 32px
        // Allow +/- 1 pixel for floating point rounding
        assert!(
            result.bitmap.width() >= 32 && result.bitmap.width() <= 33,
            "width should be ~32, got {}",
            result.bitmap.width()
        );
        assert!(
            result.bitmap.height() >= 32 && result.bitmap.height() <= 33,
            "height should be ~32, got {}",
            result.bitmap.height()
        );
        assert_eq!(result.bitmap.channels(), 1);

        // plane_bounds should be glyph bounds + range in em units
        // range = 4px / 48 = 0.0833... em
        let range_em = 4.0 / 48.0;
        assert!((result.plane_bounds.left - (0.1 - range_em)).abs() < 1e-5);
        assert!((result.plane_bounds.bottom - (0.1 - range_em)).abs() < 1e-5);
        assert!((result.plane_bounds.right - (0.6 + range_em)).abs() < 1e-5);
        assert!((result.plane_bounds.top - (0.6 + range_em)).abs() < 1e-5);
    }

    #[test]
    fn test_generate_glyph_msdf() {
        let generator = MsdfGenerator::new();
        let mut shape = make_em_square_shape();
        let glyph_bounds = Rect::new(Point2::new(0.1, 0.1), Point2::new(0.6, 0.6));

        let result = generator.generate_glyph(
            &mut shape,
            glyph_bounds,
            48.0,
            4.0,
            DistanceFieldFormat::Msdf,
        );

        assert_eq!(result.bitmap.channels(), 3);

        // Center pixel should be inside
        let cx = result.bitmap.width() / 2;
        let cy = result.bitmap.height() / 2;
        let r = result.bitmap.get_channel(cx, cy, 0);
        let g = result.bitmap.get_channel(cx, cy, 1);
        let b = result.bitmap.get_channel(cx, cy, 2);
        let m = median_u8(r, g, b);
        assert!(m > 128, "Center should be inside, got median {}", m);
    }

    #[test]
    fn test_generate_glyph_mtsdf() {
        let generator = MsdfGenerator::new();
        let mut shape = make_em_square_shape();
        let glyph_bounds = Rect::new(Point2::new(0.1, 0.1), Point2::new(0.6, 0.6));

        let result = generator.generate_glyph(
            &mut shape,
            glyph_bounds,
            48.0,
            4.0,
            DistanceFieldFormat::Mtsdf,
        );

        assert_eq!(result.bitmap.channels(), 4);

        // Center pixel's alpha (true SDF) should be inside
        let cx = result.bitmap.width() / 2;
        let cy = result.bitmap.height() / 2;
        let alpha = result.bitmap.get_channel(cx, cy, 3);
        assert!(
            alpha > 128,
            "True SDF at center should be inside, got {}",
            alpha
        );
    }

    #[test]
    fn test_generate_glyph_empty_shape() {
        let generator = MsdfGenerator::new();
        let mut shape = Shape::new(); // Empty shape
        let glyph_bounds = Rect::new(Point2::new(0.0, 0.0), Point2::new(0.5, 0.5));

        let result = generator.generate_glyph(
            &mut shape,
            glyph_bounds,
            48.0,
            4.0,
            DistanceFieldFormat::Msdf,
        );

        // Should return empty bitmap for empty shape
        assert_eq!(result.bitmap.width(), 0);
        assert_eq!(result.bitmap.height(), 0);
        assert!(result.plane_bounds.is_empty());
    }

    #[test]
    fn test_generate_glyph_empty_bounds() {
        let generator = MsdfGenerator::new();
        let mut shape = make_em_square_shape();
        let glyph_bounds = Rect::EMPTY; // Empty bounds

        let result = generator.generate_glyph(
            &mut shape,
            glyph_bounds,
            48.0,
            4.0,
            DistanceFieldFormat::Msdf,
        );

        // Should return empty bitmap for empty bounds
        assert_eq!(result.bitmap.width(), 0);
        assert_eq!(result.bitmap.height(), 0);
    }

    #[test]
    fn test_generate_glyph_different_em_sizes() {
        let generator = MsdfGenerator::new();
        let glyph_bounds = Rect::new(Point2::new(0.0, 0.0), Point2::new(0.5, 0.5));

        // At 48 pixels per em, 0.5em = 24px, so bitmap should be ~32px (24 + 2*4 range)
        let mut shape1 = make_em_square_shape();
        let result1 = generator.generate_glyph(
            &mut shape1,
            glyph_bounds,
            48.0,
            4.0,
            DistanceFieldFormat::Sdf,
        );

        // At 96 pixels per em, 0.5em = 48px, so bitmap should be ~56px (48 + 2*4 range)
        let mut shape2 = make_em_square_shape();
        let result2 = generator.generate_glyph(
            &mut shape2,
            glyph_bounds,
            96.0,
            4.0,
            DistanceFieldFormat::Sdf,
        );

        // Second bitmap should be larger
        assert!(result2.bitmap.width() > result1.bitmap.width());
        assert!(result2.bitmap.height() > result1.bitmap.height());

        // But plane_bounds should be the same (they're in em units)
        // Both have the same glyph bounds, same range in pixels, but different em_size
        // So range_em differs: 4/48 vs 4/96
        let range1_em = 4.0 / 48.0;
        let range2_em = 4.0 / 96.0;

        assert!((result1.plane_bounds.width() - (0.5 + 2.0 * range1_em)).abs() < 1e-5);
        assert!((result2.plane_bounds.width() - (0.5 + 2.0 * range2_em)).abs() < 1e-5);
    }
}

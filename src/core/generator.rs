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

use crate::error::Result;
use crate::math::{Point2, Shape};
use super::bitmap::Bitmap;
use super::config::{DistanceFieldFormat, MsdfConfig};
use super::edge_coloring::{color_edges, color_edges_optimized};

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
/// ```ignore
/// // Where shape x=0 maps in the bitmap (horizontal origin)
/// let origin_x = result.translate_x;
///
/// // Where shape y=0 maps in the bitmap (baseline), accounting for Y-flip
/// let origin_y = (result.bitmap.height() as f32) - result.translate_y;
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
    /// ```ignore
    /// let baseline_in_bitmap = (bitmap.height() as f32) - translate_y;
    /// ```
    pub translate_y: f32,
}

/// The MSDF generator.
///
/// This is the main entry point for generating distance fields from shapes.
#[derive(Debug, Clone, Default)]
pub struct MsdfGenerator {
    // Currently stateless, but we keep the struct for future caching opportunities
}

impl MsdfGenerator {
    /// Create a new generator
    pub fn new() -> Self {
        Self {}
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
        // Step 0: Pre-compute and cache winding for all contours
        // This is needed for correct signed distance calculation
        for contour in &mut shape.contours {
            contour.winding(); // Computes and caches
        }

        // Step 1: Apply edge coloring if needed
        if config.format != DistanceFieldFormat::Sdf {
            if config.optimized_coloring {
                color_edges_optimized(shape, config.angle_threshold);
            } else {
                color_edges(shape, config.angle_threshold);
            }
        }

        // Step 2: Compute transform
        let bounds = shape.bounds();
        let (scale, translate_x, translate_y) = config.compute_transform(bounds);

        // Step 3: Create output bitmap
        let mut bitmap = Bitmap::new(config.width, config.height, config.format);

        // Step 4: Generate distance field
        match config.format {
            DistanceFieldFormat::Sdf => {
                self.generate_sdf(shape, &mut bitmap, config, scale, translate_x, translate_y);
            }
            DistanceFieldFormat::Msdf => {
                self.generate_msdf(shape, &mut bitmap, config, scale, translate_x, translate_y);
            }
            DistanceFieldFormat::Mtsdf => {
                self.generate_mtsdf(shape, &mut bitmap, config, scale, translate_x, translate_y);
            }
        }

        GeneratedBitmap {
            bitmap,
            scale,
            translate_x,
            translate_y,
        }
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
        Ok(self.generate(shape, config))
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
                let mut min_abs_dist = f32::INFINITY;
                for contour in &shape.contours {
                    let dist = contour.signed_distance(point);
                    let abs_dist = dist.distance.abs();
                    if abs_dist < min_abs_dist {
                        min_abs_dist = abs_dist;
                    }
                }

                // Determine sign using point-in-polygon test (handles holes correctly)
                // Standard MSDF convention: positive = inside, negative = outside
                let inside = shape.contains_point(point);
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

        for y in 0..config.height {
            for x in 0..config.width {
                // Convert bitmap pixel to shape coordinates (see generate_sdf for detailed explanation)
                // Y is flipped to convert from image coordinates (Y-down) to font coordinates (Y-up)
                let px = (x as f32 + 0.5 - translate_x) * inv_scale;
                let flipped_y = config.height - 1 - y;
                let py = (flipped_y as f32 + 0.5 - translate_y) * inv_scale;
                let point = Point2::new(px, py);

                // Compute signed distance for each color channel
                let (r, g, b) = self.compute_channel_distances(shape, point);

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

        for y in 0..config.height {
            for x in 0..config.width {
                // Convert bitmap pixel to shape coordinates (see generate_sdf for detailed explanation)
                // Y is flipped to convert from image coordinates (Y-down) to font coordinates (Y-up)
                let px = (x as f32 + 0.5 - translate_x) * inv_scale;
                let flipped_y = config.height - 1 - y;
                let py = (flipped_y as f32 + 0.5 - translate_y) * inv_scale;
                let point = Point2::new(px, py);

                // Compute signed distance for each color channel
                let (r, g, b) = self.compute_channel_distances(shape, point);

                // Compute true SDF (minimum unsigned distance, then apply sign from contains_point)
                // This correctly handles shapes with holes using the even-odd fill rule
                let mut min_abs_dist = f32::INFINITY;
                for contour in &shape.contours {
                    let dist = contour.signed_distance(point);
                    let abs_dist = dist.distance.abs();
                    if abs_dist < min_abs_dist {
                        min_abs_dist = abs_dist;
                    }
                }
                let inside = shape.contains_point(point);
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
    fn compute_channel_distances(&self, shape: &Shape, point: Point2) -> (f32, f32, f32) {
        // First, determine if the point is inside or outside the shape.
        // This gives us the correct sign for all channels.
        // Standard MSDF convention: positive = inside, negative = outside.
        let inside = shape.contains_point(point);
        let sign = if inside { 1.0 } else { -1.0 };

        // Find the minimum UNSIGNED distance to edges of each color
        let mut min_r_abs = f32::INFINITY;
        let mut min_g_abs = f32::INFINITY;
        let mut min_b_abs = f32::INFINITY;

        for contour in &shape.contours {
            for edge in &contour.edges {
                let dist = edge.signed_distance(point);
                let abs_dist = dist.distance.abs();
                let color = edge.color();

                if color.red && abs_dist < min_r_abs {
                    min_r_abs = abs_dist;
                }
                if color.green && abs_dist < min_g_abs {
                    min_g_abs = abs_dist;
                }
                if color.blue && abs_dist < min_b_abs {
                    min_b_abs = abs_dist;
                }
            }
        }

        // Apply the shape-level sign to get proper signed distances
        (sign * min_r_abs, sign * min_g_abs, sign * min_b_abs)
    }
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
        assert!(center > 128, "Center should be inside (>128), got {}", center);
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
        assert!(m > 128, "Median at center should indicate inside (>128), got {}", m);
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
        assert!(alpha > 128, "True SDF at center should indicate inside (>128), got {}", alpha);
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
        assert!((result.scale - 5.6).abs() < 0.1, "Scale should be ~5.6, got {}", result.scale);

        // Translation should center the scaled shape
        // Scaled shape is 56x56, centered in 64x64 means 4px offset
        // Plus we need to account for shape starting at (0,0)
        assert!(result.translate_x > 0.0, "translate_x should be positive for centering");
        assert!(result.translate_y > 0.0, "translate_y should be positive for centering");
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
}

//! MSDF/SDF generation core algorithm.

use crate::math::{Point2, Shape, SignedDistance};
use super::bitmap::Bitmap;
use super::config::{DistanceFieldFormat, MsdfConfig};
use super::edge_coloring::{color_edges, color_edges_optimized};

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
    /// The shape is modified in place to add edge coloring for MSDF/MTSDF.
    pub fn generate(&self, shape: &mut Shape, config: &MsdfConfig) -> Bitmap {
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

        bitmap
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
                // Convert pixel coordinates to shape coordinates
                let px = (x as f32 + 0.5 - translate_x) * inv_scale;
                let py = (y as f32 + 0.5 - translate_y) * inv_scale;
                let point = Point2::new(px, py);

                // Compute minimum signed distance to any edge
                let mut min_dist = SignedDistance::INFINITE;
                for contour in &shape.contours {
                    let dist = contour.signed_distance(point);
                    min_dist = min_dist.select_closer(dist);
                }

                // Scale distance to pixel units and encode
                let pixel_dist = min_dist.distance * scale;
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
                // Convert pixel coordinates to shape coordinates
                let px = (x as f32 + 0.5 - translate_x) * inv_scale;
                let py = (y as f32 + 0.5 - translate_y) * inv_scale;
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
                // Convert pixel coordinates to shape coordinates
                let px = (x as f32 + 0.5 - translate_x) * inv_scale;
                let py = (y as f32 + 0.5 - translate_y) * inv_scale;
                let point = Point2::new(px, py);

                // Compute signed distance for each color channel
                let (r, g, b) = self.compute_channel_distances(shape, point);

                // Compute true SDF (minimum distance to any edge)
                let mut min_dist = SignedDistance::INFINITE;
                for contour in &shape.contours {
                    let dist = contour.signed_distance(point);
                    min_dist = min_dist.select_closer(dist);
                }
                let true_sdf = min_dist.distance;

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
    fn compute_channel_distances(&self, shape: &Shape, point: Point2) -> (f32, f32, f32) {
        let mut min_r = SignedDistance::INFINITE;
        let mut min_g = SignedDistance::INFINITE;
        let mut min_b = SignedDistance::INFINITE;

        for contour in &shape.contours {
            for edge in &contour.edges {
                let dist = edge.signed_distance(point);
                let color = edge.color();

                if color.red {
                    min_r = min_r.select_closer(dist);
                }
                if color.green {
                    min_g = min_g.select_closer(dist);
                }
                if color.blue {
                    min_b = min_b.select_closer(dist);
                }
            }
        }

        (min_r.distance, min_g.distance, min_b.distance)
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

        let bitmap = generator.generate(&mut shape, &config);

        assert_eq!(bitmap.width(), 32);
        assert_eq!(bitmap.height(), 32);
        assert_eq!(bitmap.channels(), 1);

        // Center pixel should be inside (< 128)
        let center = bitmap.get_channel(16, 16, 0);
        assert!(center < 128, "Center should be inside, got {}", center);
    }

    #[test]
    fn test_generate_msdf() {
        let generator = MsdfGenerator::new();
        let mut shape = make_square_shape();
        let config = MsdfConfig::new(32, 32)
            .with_range(4.0)
            .with_format(DistanceFieldFormat::Msdf);

        let bitmap = generator.generate(&mut shape, &config);

        assert_eq!(bitmap.channels(), 3);

        // All three channels should have values
        let r = bitmap.get_channel(16, 16, 0);
        let g = bitmap.get_channel(16, 16, 1);
        let b = bitmap.get_channel(16, 16, 2);

        // At least some channels should indicate "inside"
        let m = median_u8(r, g, b);
        assert!(m < 140, "Median at center should indicate inside, got {}", m);
    }

    #[test]
    fn test_generate_mtsdf() {
        let generator = MsdfGenerator::new();
        let mut shape = make_square_shape();
        let config = MsdfConfig::new(32, 32)
            .with_range(4.0)
            .with_format(DistanceFieldFormat::Mtsdf);

        let bitmap = generator.generate(&mut shape, &config);

        assert_eq!(bitmap.channels(), 4);

        // Alpha channel should be true SDF
        let alpha = bitmap.get_channel(16, 16, 3);
        assert!(alpha < 128, "True SDF at center should indicate inside, got {}", alpha);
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

//! MSDF error correction algorithm.
//!
//! This module implements error correction for MSDF bitmaps to eliminate
//! artifacts at sharp inner corners (like the center of the letter X).
//!
//! The algorithm is based on msdfgen's approach:
//! - Detect "clashes" where adjacent pixels have inconsistent channel orderings
//! - Fix clashes by equalizing RGB channels to their median
//!
//! Reference: https://github.com/Chlumsky/msdfgen/blob/master/core/msdf-error-correction.cpp

use super::bitmap::Bitmap;
use super::generator::median;

/// Configuration for error correction.
#[derive(Clone, Debug)]
pub struct ErrorCorrectionConfig {
    /// Minimum ratio between the second-largest and largest channel differences
    /// to consider a clash. Lower values are more aggressive.
    pub min_deviation_ratio: f32,
    /// Whether to check diagonal neighbors in addition to orthogonal ones.
    pub check_diagonals: bool,
}

impl Default for ErrorCorrectionConfig {
    fn default() -> Self {
        Self {
            min_deviation_ratio: 10.0 / 9.0, // msdfgen default (1.111...)
            check_diagonals: true,
        }
    }
}

/// Apply error correction to an MSDF/MTSDF bitmap.
///
/// This detects and fixes interpolation artifacts at sharp inner corners
/// by finding pixels where neighboring channel values are inconsistent
/// and equalizing them to their median.
pub fn apply_error_correction(bitmap: &mut Bitmap, config: &ErrorCorrectionConfig) {
    let width = bitmap.width();
    let height = bitmap.height();
    let channels = bitmap.channels();

    if channels < 3 || width < 2 || height < 2 {
        return;
    }

    // Build a stencil of pixels that need correction
    let Some(stencil_size) = (width as usize).checked_mul(height as usize) else {
        return;
    };
    let mut stencil = vec![false; stencil_size];

    // Pass 1: Check orthogonal neighbors (left/right, up/down)
    for y in 0..height {
        for x in 0..width {
            let idx = (y * width + x) as usize;

            // Check right neighbor
            if x + 1 < width && detect_clash(bitmap, x, y, x + 1, y, config) {
                stencil[idx] = true;
            }

            // Check bottom neighbor
            if y + 1 < height && detect_clash(bitmap, x, y, x, y + 1, config) {
                stencil[idx] = true;
            }
        }
    }

    // Pass 2: Check diagonal neighbors (optional)
    if config.check_diagonals {
        for y in 0..height {
            for x in 0..width {
                let idx = (y * width + x) as usize;

                // Check bottom-right diagonal
                if x + 1 < width
                    && y + 1 < height
                    && detect_clash(bitmap, x, y, x + 1, y + 1, config)
                {
                    stencil[idx] = true;
                }

                // Check bottom-left diagonal
                if x > 0
                    && y + 1 < height
                    && detect_clash(bitmap, x, y, x - 1, y + 1, config)
                {
                    stencil[idx] = true;
                }
            }
        }
    }

    // Apply corrections to marked pixels
    for y in 0..height {
        for x in 0..width {
            let idx = (y * width + x) as usize;
            if stencil[idx] {
                apply_median_correction(bitmap, x, y);
            }
        }
    }
}

/// Detect if there's a "clash" between two adjacent pixels.
///
/// A clash occurs when the channel orderings differ between adjacent pixels
/// in a way that would cause bilinear interpolation to produce incorrect results.
///
/// Based on msdfgen's approach: sort each pixel's channels, then compare
/// the sorted middle values. If they differ significantly, there's a clash.
fn detect_clash(
    bitmap: &Bitmap,
    x1: u32,
    y1: u32,
    x2: u32,
    y2: u32,
    config: &ErrorCorrectionConfig,
) -> bool {
    // Get RGB values for both pixels (normalized to 0-1 range)
    let r1 = bitmap.get_channel(x1, y1, 0) as f32 / 255.0;
    let g1 = bitmap.get_channel(x1, y1, 1) as f32 / 255.0;
    let b1 = bitmap.get_channel(x1, y1, 2) as f32 / 255.0;

    let r2 = bitmap.get_channel(x2, y2, 0) as f32 / 255.0;
    let g2 = bitmap.get_channel(x2, y2, 1) as f32 / 255.0;
    let b2 = bitmap.get_channel(x2, y2, 2) as f32 / 255.0;

    // Sort channels for each pixel (descending order)
    let mut a = [r1, g1, b1];
    let mut b = [r2, g2, b2];
    a.sort_by(|x, y| y.partial_cmp(x).unwrap_or(std::cmp::Ordering::Equal));
    b.sort_by(|x, y| y.partial_cmp(x).unwrap_or(std::cmp::Ordering::Equal));

    // Check if neighbor is already equalized (all channels same)
    if (b[0] - b[1]).abs() < 0.001 && (b[1] - b[2]).abs() < 0.001 {
        return false;
    }

    // Compute differences between sorted channels
    let d0 = (b[0] - a[0]).abs(); // Largest channels
    let d1 = (b[1] - a[1]).abs(); // Middle channels
    let _d2 = (b[2] - a[2]).abs(); // Smallest channels (reserved for future use)

    // A clash is detected when the middle-channel difference is significant
    // relative to the largest-channel difference
    let threshold = d0 / config.min_deviation_ratio;

    if d1 < threshold {
        return false;
    }

    // Additional check: only flag the pixel farther from the edge (0.5)
    // a[2] is the smallest channel (closest to edge for inside pixels)
    let dist_a = (a[2] - 0.5).abs();
    let dist_b = (b[2] - 0.5).abs();

    dist_a >= dist_b
}

/// Apply median correction to a pixel by setting all RGB channels to their median.
fn apply_median_correction(bitmap: &mut Bitmap, x: u32, y: u32) {
    let r = bitmap.get_channel(x, y, 0);
    let g = bitmap.get_channel(x, y, 1);
    let b = bitmap.get_channel(x, y, 2);

    // Compute median
    let med = {
        let rf = f32::from(r);
        let gf = f32::from(g);
        let bf = f32::from(b);
        // The median of three u8-derived values stays within u8 range.
        crate::core::bitmap::to_u8_clamped(median(rf, gf, bf))
    };

    // Set all channels to median
    bitmap.set_channel(x, y, 0, med);
    bitmap.set_channel(x, y, 1, med);
    bitmap.set_channel(x, y, 2, med);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config::DistanceFieldFormat;

    #[test]
    fn test_no_crash_on_small_bitmap() {
        let mut bitmap = Bitmap::new(1, 1, DistanceFieldFormat::Mtsdf);
        apply_error_correction(&mut bitmap, &ErrorCorrectionConfig::default());
    }

    #[test]
    fn test_no_correction_needed_for_uniform() {
        let mut bitmap = Bitmap::new(4, 4, DistanceFieldFormat::Mtsdf);
        // Fill with uniform values
        for y in 0..4 {
            for x in 0..4 {
                bitmap.set_channel(x, y, 0, 200);
                bitmap.set_channel(x, y, 1, 200);
                bitmap.set_channel(x, y, 2, 200);
                bitmap.set_channel(x, y, 3, 200);
            }
        }

        apply_error_correction(&mut bitmap, &ErrorCorrectionConfig::default());

        // Should remain unchanged
        for y in 0..4 {
            for x in 0..4 {
                assert_eq!(bitmap.get_channel(x, y, 0), 200);
            }
        }
    }
}

//! Configuration for MSDF generation.

use std::f32::consts::PI;

use crate::core::error_correction::ErrorCorrectionConfig;
use crate::error::{Error, Result};

/// Distance field output format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DistanceFieldFormat {
    /// Single-channel signed distance field (R8).
    /// Produces smooth edges but rounded corners.
    Sdf,

    /// Multi-channel signed distance field (RGB8).
    /// Preserves sharp corners through edge coloring.
    #[default]
    Msdf,

    /// Multi-channel + true SDF (RGBA8).
    /// RGB channels for sharp corners, A channel for true distance.
    /// Best for effects like outlines and glows.
    Mtsdf,
}

impl DistanceFieldFormat {
    /// Number of channels in this format
    pub fn channels(&self) -> usize {
        match self {
            DistanceFieldFormat::Sdf => 1,
            DistanceFieldFormat::Msdf => 3,
            DistanceFieldFormat::Mtsdf => 4,
        }
    }

    /// Bytes per pixel
    pub fn bytes_per_pixel(&self) -> usize {
        self.channels()
    }
}

/// Configuration for MSDF/SDF generation.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct MsdfConfig {
    /// Output width in pixels
    pub width: u32,

    /// Output height in pixels
    pub height: u32,

    /// Distance field range in shape units.
    /// This determines how far from edges the distance field extends.
    /// Larger values give more room for effects but less precision.
    pub range: f32,

    /// Scale factor from shape units to pixels.
    /// If None, automatically computed to fit the shape.
    pub scale: Option<f32>,

    /// Translation to apply to the shape (in shape units).
    /// If None, automatically centers the shape.
    pub translate: Option<(f32, f32)>,

    /// Output format (SDF, MSDF, or MTSDF)
    pub format: DistanceFieldFormat,

    /// Angle threshold for corner detection (radians).
    /// Smaller values detect more corners.
    pub angle_threshold: f32,

    /// How to remove the false edges a multi-channel encoding can introduce
    /// between texels. Ignored for [`DistanceFieldFormat::Sdf`], which has a
    /// single channel and so cannot have them.
    pub error_correction: ErrorCorrectionConfig,
}

/// Default corner-detection angle threshold (3 degrees, in radians).
pub(crate) const DEFAULT_ANGLE_THRESHOLD: f32 = 3.0 * PI / 180.0;

impl Default for MsdfConfig {
    fn default() -> Self {
        Self {
            width: 32,
            height: 32,
            range: 4.0,
            scale: None,
            translate: None,
            format: DistanceFieldFormat::Msdf,
            angle_threshold: DEFAULT_ANGLE_THRESHOLD,
            error_correction: ErrorCorrectionConfig::default(),
        }
    }
}

impl MsdfConfig {
    /// Create a new config with the given dimensions
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            ..Default::default()
        }
    }

    /// Set the distance field range
    pub fn with_range(mut self, range: f32) -> Self {
        self.range = range;
        self
    }

    /// Set how false edges between texels are removed.
    pub fn with_error_correction(mut self, error_correction: ErrorCorrectionConfig) -> Self {
        self.error_correction = error_correction;
        self
    }

    /// Set the output format
    pub fn with_format(mut self, format: DistanceFieldFormat) -> Self {
        self.format = format;
        self
    }

    /// Set explicit scale (disables auto-fit)
    pub fn with_scale(mut self, scale: f32) -> Self {
        self.scale = Some(scale);
        self
    }

    /// Set explicit translation (disables auto-center)
    pub fn with_translate(mut self, x: f32, y: f32) -> Self {
        self.translate = Some((x, y));
        self
    }

    /// Set the angle threshold for corner detection
    pub fn with_angle_threshold(mut self, radians: f32) -> Self {
        self.angle_threshold = radians;
        self
    }

    /// Validate the configuration.
    ///
    /// Returns an error if any configuration values are invalid.
    pub fn validate(&self) -> Result<()> {
        if self.width == 0 {
            return Err(Error::invalid_config("width", "must be greater than 0"));
        }
        if self.height == 0 {
            return Err(Error::invalid_config("height", "must be greater than 0"));
        }
        if (self.width as usize)
            .checked_mul(self.height as usize)
            .and_then(|s| s.checked_mul(self.format.channels()))
            .is_none()
        {
            return Err(Error::invalid_config(
                "dimensions",
                "bitmap dimensions overflow",
            ));
        }
        if !self.range.is_finite() || self.range <= 0.0 {
            return Err(Error::invalid_config(
                "range",
                "must be positive and finite",
            ));
        }
        if let Some(scale) = self.scale {
            if scale <= 0.0 || !scale.is_finite() {
                return Err(Error::invalid_config(
                    "scale",
                    "must be positive and finite",
                ));
            }
        } else if 2.0 * self.range >= self.width as f32 || 2.0 * self.range >= self.height as f32 {
            return Err(Error::invalid_config(
                "range",
                "2 * range must be smaller than width and height when auto-fitting",
            ));
        }
        if let Some((tx, ty)) = self.translate {
            if !tx.is_finite() || !ty.is_finite() {
                return Err(Error::invalid_config("translate", "must be finite"));
            }
        }
        if !self.angle_threshold.is_finite() {
            return Err(Error::invalid_config("angle_threshold", "must be finite"));
        }
        if !self.error_correction.min_deviation.is_finite()
            || self.error_correction.min_deviation < 0.0
        {
            return Err(Error::invalid_config(
                "error_correction.min_deviation",
                "must be finite and non-negative",
            ));
        }
        Ok(())
    }

    /// Compute the scale and translation to fit a shape.
    ///
    /// Returns (scale, translate_x, translate_y)
    pub fn compute_transform(&self, shape_bounds: crate::math::Rect) -> (f32, f32, f32) {
        let shape_width = shape_bounds.width();
        let shape_height = shape_bounds.height();

        // Use explicit scale if provided
        let scale = self.scale.unwrap_or_else(|| {
            // Compute scale to fit shape in output, with margin for distance field range
            let margin = self.range;
            let available_width = self.width as f32 - 2.0 * margin;
            let available_height = self.height as f32 - 2.0 * margin;

            if shape_width <= 0.0 || shape_height <= 0.0 {
                1.0
            } else {
                (available_width / shape_width).min(available_height / shape_height)
            }
        });

        // Use explicit translation if provided
        let (translate_x, translate_y) = self.translate.unwrap_or_else(|| {
            // Center the shape in the output
            let scaled_width = shape_width * scale;
            let scaled_height = shape_height * scale;

            let offset_x = (self.width as f32 - scaled_width) / 2.0 - shape_bounds.min.x * scale;
            let offset_y = (self.height as f32 - scaled_height) / 2.0 - shape_bounds.min.y * scale;

            (offset_x, offset_y)
        });

        (scale, translate_x, translate_y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::{Point2, Rect};

    #[test]
    fn test_format_channels() {
        assert_eq!(DistanceFieldFormat::Sdf.channels(), 1);
        assert_eq!(DistanceFieldFormat::Msdf.channels(), 3);
        assert_eq!(DistanceFieldFormat::Mtsdf.channels(), 4);
    }

    #[test]
    fn test_default_config() {
        let config = MsdfConfig::default();
        assert_eq!(config.width, 32);
        assert_eq!(config.height, 32);
        assert_eq!(config.format, DistanceFieldFormat::Msdf);
    }

    #[test]
    fn test_compute_transform() {
        let config = MsdfConfig::new(64, 64).with_range(4.0);
        let bounds = Rect::new(Point2::new(0.0, 0.0), Point2::new(10.0, 10.0));

        let (scale, tx, ty) = config.compute_transform(bounds);

        // Should fit a 10x10 shape into 64-8=56 pixels (accounting for range margin)
        assert!((scale - 5.6).abs() < 0.1);
        // Should be centered
        assert!(tx > 0.0);
        assert!(ty > 0.0);
    }

    #[test]
    fn test_validate_valid_config() {
        let config = MsdfConfig::default();
        assert!(config.validate().is_ok());
    }

    #[test]
    fn test_validate_zero_dimensions() {
        let config = MsdfConfig::new(0, 32);
        assert!(config.validate().is_err());

        let config = MsdfConfig::new(32, 0);
        assert!(config.validate().is_err());
    }

    #[test]
    fn test_validate_invalid_range() {
        let config = MsdfConfig::new(32, 32).with_range(0.0);
        assert!(config.validate().is_err());

        let config = MsdfConfig::new(32, 32).with_range(-1.0);
        assert!(config.validate().is_err());

        let config = MsdfConfig::new(32, 32).with_range(f32::NAN);
        assert!(config.validate().is_err());
    }

    #[test]
    fn test_validate_invalid_scale() {
        let config = MsdfConfig::new(32, 32).with_scale(0.0);
        assert!(config.validate().is_err());

        let config = MsdfConfig::new(32, 32).with_scale(-1.0);
        assert!(config.validate().is_err());
    }
}

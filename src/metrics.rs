//! Font metrics and kerning data types.
//!
//! This module provides types for representing font-level metrics and kerning
//! information, independent of the font parsing backend used.

/// Round an `f32` font-unit measurement into an `i16`, clamping to `i16` bounds.
#[cfg(any(feature = "skrifa", feature = "swash", test))]
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn to_i16_font_units(value: f32) -> i16 {
    value
        .round()
        .clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16
}

/// Round a non-negative `f32` font-unit measurement into a `u16`, clamping to `u16` bounds.
#[cfg(any(feature = "skrifa", feature = "swash", test))]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(crate) fn to_u16_font_units(value: f32) -> u16 {
    value.round().clamp(0.0, f32::from(u16::MAX)) as u16
}

/// Metrics for a horizontal line (underline, strikeout).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LineMetrics {
    /// Position relative to baseline (negative = below baseline)
    pub position: i16,
    /// Thickness of the line
    pub thickness: i16,
}

/// Font-level metrics in font units.
///
/// All values are in font design units unless otherwise specified.
/// To convert to pixels, multiply by `(pixel_size / units_per_em)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FontMetrics {
    /// Font design units per em square
    pub units_per_em: u16,

    /// Distance from baseline to top of typical characters (positive)
    pub ascender: i16,

    /// Distance from baseline to bottom of typical descenders (negative)
    pub descender: i16,

    /// Additional line spacing beyond ascender + |descender|
    pub line_gap: i16,

    /// Height of capital letters (if available)
    pub cap_height: Option<i16>,

    /// Height of lowercase 'x' (if available)
    pub x_height: Option<i16>,

    /// Underline metrics (if available)
    pub underline: Option<LineMetrics>,

    /// Strikeout metrics (if available)
    pub strikeout: Option<LineMetrics>,
}

impl FontMetrics {
    /// Calculate the recommended line height.
    ///
    /// This is `ascender - descender + line_gap` in font units.
    #[inline]
    pub fn line_height(&self) -> i16 {
        // descender is typically negative, so we subtract it (adding its absolute value)
        self.ascender
            .saturating_sub(self.descender)
            .saturating_add(self.line_gap)
    }

    /// Scale these metrics to a specific pixel size.
    ///
    /// Returns zeroed metrics if `units_per_em` is zero.
    pub fn scaled(&self, size: f32) -> ScaledFontMetrics {
        let scale = if self.units_per_em == 0 {
            0.0
        } else {
            size / self.units_per_em as f32
        };
        ScaledFontMetrics {
            ascender: self.ascender as f32 * scale,
            descender: self.descender as f32 * scale,
            line_gap: self.line_gap as f32 * scale,
            line_height: self.line_height() as f32 * scale,
            cap_height: self.cap_height.map(|h| h as f32 * scale),
            x_height: self.x_height.map(|h| h as f32 * scale),
            underline: self.underline.map(|u| ScaledLineMetrics {
                position: u.position as f32 * scale,
                thickness: u.thickness as f32 * scale,
            }),
            strikeout: self.strikeout.map(|s| ScaledLineMetrics {
                position: s.position as f32 * scale,
                thickness: s.thickness as f32 * scale,
            }),
        }
    }
}

/// Scaled font metrics in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ScaledFontMetrics {
    /// Distance from baseline to top of typical characters (positive)
    pub ascender: f32,

    /// Distance from baseline to bottom of typical descenders (negative)
    pub descender: f32,

    /// Additional line spacing beyond ascender + |descender|
    pub line_gap: f32,

    /// Recommended line height (ascender - descender + line_gap)
    pub line_height: f32,

    /// Height of capital letters (if available)
    pub cap_height: Option<f32>,

    /// Height of lowercase 'x' (if available)
    pub x_height: Option<f32>,

    /// Underline metrics (if available)
    pub underline: Option<ScaledLineMetrics>,

    /// Strikeout metrics (if available)
    pub strikeout: Option<ScaledLineMetrics>,
}

/// Scaled line metrics in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ScaledLineMetrics {
    /// Position relative to baseline
    pub position: f32,
    /// Thickness of the line
    pub thickness: f32,
}

/// A kerning adjustment between two glyphs.
///
/// The value represents a horizontal adjustment in font units.
/// Negative values move glyphs closer together, positive values move them apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct KerningPair {
    /// Left glyph ID
    pub left: u16,
    /// Right glyph ID
    pub right: u16,
    /// Horizontal adjustment in font units
    pub value: i16,
}

impl KerningPair {
    /// Create a new kerning pair.
    pub fn new(left: u16, right: u16, value: i16) -> Self {
        Self { left, right, value }
    }

    /// Scale the kerning value to a specific pixel size.
    ///
    /// Returns `0.0` if `units_per_em` is zero.
    pub fn scaled_value(&self, size: f32, units_per_em: u16) -> f32 {
        if units_per_em == 0 {
            return 0.0;
        }
        self.value as f32 * (size / units_per_em as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_metrics() -> FontMetrics {
        FontMetrics {
            units_per_em: 1000,
            ascender: 800,
            descender: -200,
            line_gap: 100,
            cap_height: Some(700),
            x_height: Some(500),
            underline: Some(LineMetrics {
                position: -100,
                thickness: 50,
            }),
            strikeout: Some(LineMetrics {
                position: 300,
                thickness: 50,
            }),
        }
    }

    #[test]
    fn test_line_height_calculation() {
        let metrics = sample_metrics();
        // line_height = ascender - descender + line_gap
        // = 800 - (-200) + 100 = 1100
        assert_eq!(metrics.line_height(), 1100);
    }

    #[test]
    fn test_line_height_with_zero_gap() {
        let metrics = FontMetrics {
            units_per_em: 2048,
            ascender: 1900,
            descender: -500,
            line_gap: 0,
            cap_height: None,
            x_height: None,
            underline: None,
            strikeout: None,
        };
        assert_eq!(metrics.line_height(), 2400);
    }

    #[test]
    fn test_scaled_metrics() {
        let metrics = sample_metrics();
        let scaled = metrics.scaled(48.0);

        // Scale factor: 48 / 1000 = 0.048
        assert!((scaled.ascender - 38.4).abs() < 0.001);
        assert!((scaled.descender - (-9.6)).abs() < 0.001);
        assert!((scaled.line_gap - 4.8).abs() < 0.001);
        assert!((scaled.line_height - 52.8).abs() < 0.001);

        assert!(scaled.cap_height.is_some());
        assert!((scaled.cap_height.unwrap() - 33.6).abs() < 0.001);

        assert!(scaled.x_height.is_some());
        assert!((scaled.x_height.unwrap() - 24.0).abs() < 0.001);

        assert!(scaled.underline.is_some());
        let underline = scaled.underline.unwrap();
        assert!((underline.position - (-4.8)).abs() < 0.001);
        assert!((underline.thickness - 2.4).abs() < 0.001);
    }

    #[test]
    fn test_kerning_pair() {
        let pair = KerningPair::new(36, 57, -80);
        assert_eq!(pair.left, 36);
        assert_eq!(pair.right, 57);
        assert_eq!(pair.value, -80);
    }

    #[test]
    fn test_kerning_pair_scaled() {
        let pair = KerningPair::new(36, 57, -100);
        // Scale: 48px at 1000 units/em = 0.048 scale factor
        // -100 * 0.048 = -4.8
        let scaled = pair.scaled_value(48.0, 1000);
        assert!((scaled - (-4.8)).abs() < 0.001);
    }

    #[test]
    fn test_kerning_pair_equality() {
        let pair1 = KerningPair::new(36, 57, -80);
        let pair2 = KerningPair::new(36, 57, -80);
        let pair3 = KerningPair::new(36, 57, -81);

        assert_eq!(pair1, pair2);
        assert_ne!(pair1, pair3);
    }

    #[test]
    fn test_kerning_pair_hash() {
        use std::collections::HashSet;

        let mut set = HashSet::new();
        set.insert(KerningPair::new(36, 57, -80));
        set.insert(KerningPair::new(36, 57, -80)); // duplicate
        set.insert(KerningPair::new(57, 36, -80)); // different order

        assert_eq!(set.len(), 2);
    }

    #[test]
    fn test_line_metrics() {
        let underline = LineMetrics {
            position: -100,
            thickness: 50,
        };
        assert_eq!(underline.position, -100);
        assert_eq!(underline.thickness, 50);
    }

    #[test]
    fn test_font_unit_clamping() {
        assert_eq!(to_i16_font_units(123.6), 124);
        assert_eq!(to_i16_font_units(-123.6), -124);
        assert_eq!(to_i16_font_units(1e9), i16::MAX);
        assert_eq!(to_i16_font_units(-1e9), i16::MIN);

        assert_eq!(to_u16_font_units(500.4), 500);
        assert_eq!(to_u16_font_units(500.6), 501);
        assert_eq!(to_u16_font_units(-50.0), 0);
        assert_eq!(to_u16_font_units(1e9), u16::MAX);
    }

    #[cfg(feature = "serde")]
    mod serde_tests {
        use super::*;

        #[test]
        fn test_font_metrics_roundtrip() {
            let metrics = sample_metrics();
            let json = serde_json::to_string(&metrics).unwrap();
            let parsed: FontMetrics = serde_json::from_str(&json).unwrap();
            assert_eq!(metrics, parsed);
        }

        #[test]
        fn test_kerning_pair_roundtrip() {
            let pair = KerningPair::new(36, 57, -80);
            let json = serde_json::to_string(&pair).unwrap();
            let parsed: KerningPair = serde_json::from_str(&json).unwrap();
            assert_eq!(pair, parsed);
        }

        #[test]
        fn test_scaled_metrics_roundtrip() {
            let metrics = sample_metrics();
            let scaled = metrics.scaled(48.0);
            let json = serde_json::to_string(&scaled).unwrap();
            let parsed: ScaledFontMetrics = serde_json::from_str(&json).unwrap();
            assert_eq!(scaled, parsed);
        }
    }
}

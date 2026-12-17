//! Output bitmap for distance field data.

use super::config::DistanceFieldFormat;
use crate::Error;

/// A bitmap containing distance field data.
///
/// The bitmap stores distance values encoded as unsigned bytes (0-255).
/// The encoding maps the distance range [-range, +range] to [0, 255],
/// where 128 represents zero distance (on the edge).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bitmap {
    /// Width in pixels
    width: u32,
    /// Height in pixels
    height: u32,
    /// Pixel data in row-major order.
    /// Row 0 is at the TOP of the image (standard image format convention).
    /// The Y-flip from font coordinates happens during generation, not storage.
    data: Vec<u8>,
    /// Distance field format
    format: DistanceFieldFormat,
}

/// Rounds an f32 already scaled to the byte range into a `u8`, saturating
/// at the bounds — the cast is sound because the clamp precedes it.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(crate) fn to_u8_clamped(value: f32) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

impl Bitmap {
    /// Create a new bitmap filled with the "zero distance" value (128).
    ///
    /// # Panics
    /// Panics if `width * height * channels` overflows `usize`.
    /// For untrusted dimensions, use [`try_new`](Self::try_new).
    // expect_used: the overflow panic is this constructor's documented
    // contract; dimensions that overflow usize are unrepresentable anyway.
    #[allow(clippy::expect_used)]
    pub fn new(width: u32, height: u32, format: DistanceFieldFormat) -> Self {
        Self::try_new(width, height, format).expect("bitmap dimensions overflow")
    }

    /// Create a new bitmap filled with the "zero distance" value (128), returning
    /// an error if `width * height * channels` overflows `usize` or cannot be allocated.
    pub fn try_new(width: u32, height: u32, format: DistanceFieldFormat) -> crate::Result<Self> {
        let channels = format.channels();
        let size = (width as usize)
            .checked_mul(height as usize)
            .and_then(|s| s.checked_mul(channels))
            .ok_or_else(|| Error::invalid_config("dimensions", "bitmap dimensions overflow"))?;
        let mut data = Vec::new();
        data.try_reserve_exact(size).map_err(|_| {
            Error::invalid_config("dimensions", "bitmap dimensions exceed available memory")
        })?;
        data.resize(size, 128u8);

        Ok(Self {
            width,
            height,
            data,
            format,
        })
    }

    /// Create a bitmap from existing data.
    ///
    /// Returns an error if data length doesn't match width * height * channels,
    /// or if dimensions overflow.
    pub fn from_data(
        width: u32,
        height: u32,
        format: DistanceFieldFormat,
        data: Vec<u8>,
    ) -> crate::Result<Self> {
        let expected_size = (width as usize)
            .checked_mul(height as usize)
            .and_then(|s| s.checked_mul(format.channels()))
            .ok_or_else(|| Error::invalid_config("dimensions", "bitmap dimensions overflow"))?;

        if data.len() != expected_size {
            return Err(Error::invalid_config(
                "data",
                format!(
                    "bitmap data length {} does not match width * height * channels ({})",
                    data.len(),
                    expected_size
                ),
            ));
        }

        Ok(Self {
            width,
            height,
            data,
            format,
        })
    }

    /// Get the width in pixels
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Get the height in pixels
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Get the format
    pub fn format(&self) -> DistanceFieldFormat {
        self.format
    }

    /// Get the number of channels
    pub fn channels(&self) -> usize {
        self.format.channels()
    }

    /// Get the raw pixel data
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Get mutable access to pixel data
    pub fn data_mut(&mut self) -> &mut [u8] {
        &mut self.data
    }

    /// Consume the bitmap and return the raw data
    pub fn into_data(self) -> Vec<u8> {
        self.data
    }

    /// Get the byte offset for a pixel at (x, y).
    ///
    /// Returns `None` when the coordinates fall outside the bitmap. Row-major
    /// addressing folds an out-of-range `x` into the next row rather than off the
    /// end of the buffer, so the width has to be checked, not just the total length.
    fn pixel_offset(&self, x: u32, y: u32) -> Option<usize> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let channels = self.channels();
        Some(((y as usize) * (self.width as usize) + (x as usize)) * channels)
    }

    /// Set a single channel value at (x, y).
    ///
    /// Coordinates outside the bitmap, or a channel the format does not have, are
    /// ignored.
    pub fn set_channel(&mut self, x: u32, y: u32, channel: usize, value: u8) {
        if channel >= self.channels() {
            return;
        }
        let Some(offset) = self.pixel_offset(x, y) else {
            return;
        };
        if let Some(slot) = self.data.get_mut(offset + channel) {
            *slot = value;
        }
    }

    /// Get a single channel value at (x, y).
    ///
    /// Coordinates outside the bitmap, or a channel the format does not have, read
    /// as 128 — the encoding of zero distance.
    pub fn get_channel(&self, x: u32, y: u32, channel: usize) -> u8 {
        if channel >= self.channels() {
            return 128;
        }
        self.pixel_offset(x, y)
            .and_then(|offset| self.data.get(offset + channel).copied())
            .unwrap_or(128)
    }

    /// Set all channels at (x, y) from a slice.
    ///
    /// Values beyond the format's channel count are ignored, as are coordinates
    /// outside the bitmap.
    pub fn set_pixel(&mut self, x: u32, y: u32, values: &[u8]) {
        let channels = self.channels();
        let Some(offset) = self.pixel_offset(x, y) else {
            return;
        };
        let Some(pixel) = self.data.get_mut(offset..offset + channels) else {
            return;
        };
        for (slot, &v) in pixel.iter_mut().zip(values) {
            *slot = v;
        }
    }

    /// Get all channels at (x, y).
    ///
    /// Returns an empty slice for coordinates outside the bitmap.
    pub fn get_pixel(&self, x: u32, y: u32) -> &[u8] {
        let channels = self.channels();
        self.pixel_offset(x, y)
            .and_then(|offset| self.data.get(offset..offset + channels))
            .unwrap_or(&[])
    }

    /// Encode a signed distance value to a byte (0-255).
    ///
    /// Maps [-range, +range] to [0, 255], where:
    /// - 0 = -range (far outside the shape)
    /// - 128 = 0 (on the edge)
    /// - 255 = +range (deep inside the shape)
    ///
    /// This follows the standard MSDF convention where positive distances
    /// indicate interior regions and negative distances indicate exterior.
    pub fn encode_distance(distance: f32, range: f32) -> u8 {
        let normalized = (distance / range + 1.0) * 0.5;
        to_u8_clamped(normalized.clamp(0.0, 1.0) * 255.0)
    }

    /// Decode a byte value back to a signed distance.
    pub fn decode_distance(value: u8, range: f32) -> f32 {
        let normalized = value as f32 / 255.0;
        (normalized * 2.0 - 1.0) * range
    }

    /// Convert to RGBA format (for display/saving).
    ///
    /// For SDF: R=G=B=distance, A=255
    /// For MSDF: R=R, G=G, B=B, A=255
    /// For MTSDF: unchanged (already RGBA)
    pub fn to_rgba(&self) -> Vec<u8> {
        let rgba_cap = (self.width as usize)
            .saturating_mul(self.height as usize)
            .saturating_mul(4);
        match self.format {
            DistanceFieldFormat::Sdf => {
                let mut rgba = Vec::with_capacity(rgba_cap);
                for y in 0..self.height {
                    for x in 0..self.width {
                        let v = self.get_channel(x, y, 0);
                        rgba.push(v);
                        rgba.push(v);
                        rgba.push(v);
                        rgba.push(255);
                    }
                }
                rgba
            }
            DistanceFieldFormat::Msdf => {
                let mut rgba = Vec::with_capacity(rgba_cap);
                for y in 0..self.height {
                    for x in 0..self.width {
                        rgba.push(self.get_channel(x, y, 0)); // R
                        rgba.push(self.get_channel(x, y, 1)); // G
                        rgba.push(self.get_channel(x, y, 2)); // B
                        rgba.push(255);
                    }
                }
                rgba
            }
            DistanceFieldFormat::Mtsdf => self.data.clone(),
        }
    }

    /// Save to PNG file (requires `image` feature).
    #[cfg(feature = "image")]
    pub fn save_png(&self, path: &std::path::Path) -> crate::Result<()> {
        let img = self.to_image()?;
        img.save(path)
            .map_err(|e| Error::image_with_source("failed to save PNG", e))
    }

    /// Convert to an image::RgbaImage (requires `image` feature).
    #[cfg(feature = "image")]
    pub fn to_image(&self) -> crate::Result<image::RgbaImage> {
        let rgba_data = self.to_rgba();
        image::ImageBuffer::from_raw(self.width, self.height, rgba_data)
            .ok_or_else(|| Error::image("failed to create image buffer"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bitmap_new() {
        let bitmap = Bitmap::new(32, 32, DistanceFieldFormat::Msdf);
        assert_eq!(bitmap.width(), 32);
        assert_eq!(bitmap.height(), 32);
        assert_eq!(bitmap.channels(), 3);
        assert_eq!(bitmap.data().len(), 32 * 32 * 3);
    }

    #[test]
    fn test_bitmap_set_get() {
        let mut bitmap = Bitmap::new(10, 10, DistanceFieldFormat::Msdf);

        bitmap.set_channel(5, 5, 0, 200);
        bitmap.set_channel(5, 5, 1, 100);
        bitmap.set_channel(5, 5, 2, 50);

        assert_eq!(bitmap.get_channel(5, 5, 0), 200);
        assert_eq!(bitmap.get_channel(5, 5, 1), 100);
        assert_eq!(bitmap.get_channel(5, 5, 2), 50);
    }

    #[test]
    fn test_encode_decode_distance() {
        let range = 4.0;

        // Test zero (should be 128)
        let encoded = Bitmap::encode_distance(0.0, range);
        assert_eq!(encoded, 128);

        // Test positive (should be > 128)
        let encoded = Bitmap::encode_distance(2.0, range);
        assert!(encoded > 128);

        // Test negative (should be < 128)
        let encoded = Bitmap::encode_distance(-2.0, range);
        assert!(encoded < 128);

        // Test round-trip
        let original = 1.5;
        let encoded = Bitmap::encode_distance(original, range);
        let decoded = Bitmap::decode_distance(encoded, range);
        assert!((original - decoded).abs() < 0.1);
    }

    #[test]
    fn test_sdf_to_rgba() {
        let mut bitmap = Bitmap::new(2, 2, DistanceFieldFormat::Sdf);
        bitmap.set_channel(0, 0, 0, 100);
        bitmap.set_channel(1, 0, 0, 200);

        let rgba = bitmap.to_rgba();
        assert_eq!(rgba.len(), 2 * 2 * 4);
        // First pixel: R=G=B=100, A=255
        assert_eq!(rgba[0], 100);
        assert_eq!(rgba[1], 100);
        assert_eq!(rgba[2], 100);
        assert_eq!(rgba[3], 255);
    }
}

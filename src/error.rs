//! Error types for fontdf.
//!
//! This module provides a unified error type for all fontdf operations,
//! enabling proper error handling without panics.

use std::fmt;
use std::io;
use std::path::PathBuf;

/// The main error type for fontdf operations.
#[derive(Debug)]
#[non_exhaustive]
#[allow(missing_docs)] // Struct variant fields don't need individual docs
pub enum Error {
    /// Font file could not be read.
    FontRead { path: PathBuf, source: io::Error },

    /// Font file could not be parsed.
    FontParse {
        path: Option<PathBuf>,
        message: String,
    },

    /// The requested glyph was not found in the font.
    GlyphNotFound {
        character: Option<char>,
        glyph_id: Option<u16>,
    },

    /// Shape validation failed.
    InvalidShape { message: String },

    /// Configuration is invalid.
    InvalidConfig {
        field: &'static str,
        message: String,
    },

    /// Atlas is full and cannot fit more glyphs.
    AtlasFull {
        requested_width: u32,
        requested_height: u32,
    },

    /// Atlas operation failed due to size mismatch.
    AtlasSizeMismatch { expected: usize, actual: usize },

    /// Image encoding or writing failed.
    #[cfg(feature = "image")]
    Image {
        message: String,
        source: Option<image::ImageError>,
    },

    /// Output file could not be written.
    OutputWrite { path: PathBuf, source: io::Error },

    /// Invalid format string provided.
    InvalidFormat {
        value: String,
        expected: &'static str,
    },

    /// Shape validation failed.
    ShapeValidation { source: crate::math::ShapeError },

    /// Serialization failed.
    #[cfg(feature = "serde")]
    Serialization { message: String },

    /// Invalid argument provided.
    InvalidArgument { message: String },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::FontRead { path, source } => {
                write!(
                    f,
                    "failed to read font file '{}': {}",
                    path.display(),
                    source
                )
            }
            Error::FontParse { path, message } => {
                if let Some(p) = path {
                    write!(f, "failed to parse font '{}': {}", p.display(), message)
                } else {
                    write!(f, "failed to parse font: {}", message)
                }
            }
            Error::GlyphNotFound {
                character,
                glyph_id,
            } => match (character, glyph_id) {
                (Some(c), _) => write!(f, "glyph not found for character '{}'", c),
                (_, Some(id)) => write!(f, "glyph not found for id {}", id),
                _ => write!(f, "glyph not found"),
            },
            Error::InvalidShape { message } => {
                write!(f, "invalid shape: {}", message)
            }
            Error::InvalidConfig { field, message } => {
                write!(f, "invalid config for '{}': {}", field, message)
            }
            Error::AtlasFull {
                requested_width,
                requested_height,
            } => {
                write!(
                    f,
                    "atlas is full, cannot fit {}x{} region",
                    requested_width, requested_height
                )
            }
            Error::AtlasSizeMismatch { expected, actual } => {
                write!(
                    f,
                    "atlas size mismatch: expected {} bytes, got {}",
                    expected, actual
                )
            }
            #[cfg(feature = "image")]
            Error::Image { message, source } => {
                if let Some(src) = source {
                    write!(f, "image error: {}: {}", message, src)
                } else {
                    write!(f, "image error: {}", message)
                }
            }
            Error::OutputWrite { path, source } => {
                write!(f, "failed to write output '{}': {}", path.display(), source)
            }
            Error::InvalidFormat { value, expected } => {
                write!(f, "invalid format '{}', expected {}", value, expected)
            }
            Error::ShapeValidation { source } => {
                write!(f, "shape validation failed: {}", source)
            }
            #[cfg(feature = "serde")]
            Error::Serialization { message } => {
                write!(f, "serialization failed: {}", message)
            }
            Error::InvalidArgument { message } => {
                write!(f, "invalid argument: {}", message)
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::FontRead { source, .. } => Some(source),
            Error::OutputWrite { source, .. } => Some(source),
            Error::ShapeValidation { source } => Some(source),
            #[cfg(feature = "image")]
            Error::Image { source, .. } => source.as_ref().map(|e| e as &dyn std::error::Error),
            _ => None,
        }
    }
}

impl From<crate::math::ShapeError> for Error {
    fn from(e: crate::math::ShapeError) -> Self {
        Error::ShapeValidation { source: e }
    }
}

/// Convenience type alias for fontdf results.
pub type Result<T> = std::result::Result<T, Error>;

// Convenience constructors
impl Error {
    /// Create a font read error.
    pub fn font_read(path: impl Into<PathBuf>, source: io::Error) -> Self {
        Error::FontRead {
            path: path.into(),
            source,
        }
    }

    /// Create a font parse error.
    pub fn font_parse(message: impl Into<String>) -> Self {
        Error::FontParse {
            path: None,
            message: message.into(),
        }
    }

    /// Create a font parse error with path context.
    pub fn font_parse_with_path(path: impl Into<PathBuf>, message: impl Into<String>) -> Self {
        Error::FontParse {
            path: Some(path.into()),
            message: message.into(),
        }
    }

    /// Create a glyph not found error for a character.
    pub fn glyph_not_found_char(c: char) -> Self {
        Error::GlyphNotFound {
            character: Some(c),
            glyph_id: None,
        }
    }

    /// Create a glyph not found error for a glyph ID.
    pub fn glyph_not_found_id(id: u16) -> Self {
        Error::GlyphNotFound {
            character: None,
            glyph_id: Some(id),
        }
    }

    /// Create an invalid shape error.
    pub fn invalid_shape(message: impl Into<String>) -> Self {
        Error::InvalidShape {
            message: message.into(),
        }
    }

    /// Create an invalid config error.
    pub fn invalid_config(field: &'static str, message: impl Into<String>) -> Self {
        Error::InvalidConfig {
            field,
            message: message.into(),
        }
    }

    /// Create an atlas full error.
    pub fn atlas_full(width: u32, height: u32) -> Self {
        Error::AtlasFull {
            requested_width: width,
            requested_height: height,
        }
    }

    /// Create an atlas size mismatch error.
    pub fn atlas_size_mismatch(expected: usize, actual: usize) -> Self {
        Error::AtlasSizeMismatch { expected, actual }
    }

    /// Create an output write error.
    pub fn output_write(path: impl Into<PathBuf>, source: io::Error) -> Self {
        Error::OutputWrite {
            path: path.into(),
            source,
        }
    }

    /// Create an invalid format error.
    pub fn invalid_format(value: impl Into<String>, expected: &'static str) -> Self {
        Error::InvalidFormat {
            value: value.into(),
            expected,
        }
    }

    /// Create an image error.
    #[cfg(feature = "image")]
    pub fn image(message: impl Into<String>) -> Self {
        Error::Image {
            message: message.into(),
            source: None,
        }
    }

    /// Create an image error with source.
    #[cfg(feature = "image")]
    pub fn image_with_source(message: impl Into<String>, source: image::ImageError) -> Self {
        Error::Image {
            message: message.into(),
            source: Some(source),
        }
    }

    /// Create a serialization error.
    #[cfg(feature = "serde")]
    pub fn serialization(message: impl Into<String>) -> Self {
        Error::Serialization {
            message: message.into(),
        }
    }

    /// Create an invalid argument error.
    pub fn invalid_argument(message: impl Into<String>) -> Self {
        Error::InvalidArgument {
            message: message.into(),
        }
    }

    /// Create an I/O error.
    pub fn io(message: impl Into<String>) -> Self {
        Error::InvalidArgument {
            message: message.into(),
        }
    }
}

#[cfg(feature = "image")]
impl From<image::ImageError> for Error {
    fn from(e: image::ImageError) -> Self {
        Error::Image {
            message: "image operation failed".into(),
            source: Some(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_error_display() {
        let err = Error::glyph_not_found_char('A');
        assert!(err.to_string().contains("'A'"));

        let err = Error::invalid_config("width", "must be positive");
        assert!(err.to_string().contains("width"));
        assert!(err.to_string().contains("must be positive"));
    }

    #[test]
    fn test_error_constructors() {
        let err = Error::atlas_full(64, 64);
        assert!(err.to_string().contains("64x64"));

        let err = Error::atlas_size_mismatch(100, 200);
        assert!(err.to_string().contains("100"));
        assert!(err.to_string().contains("200"));
    }
}

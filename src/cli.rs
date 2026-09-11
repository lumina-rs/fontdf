//! CLI utilities for the fontdf command-line tool.
//!
//! This module provides argument parsing and utilities for the fontdf CLI.
//! The actual CLI binary is in `src/bin/fontdf.rs`.

use std::path::PathBuf;

use clap::Parser;

use crate::atlas::Charset;
use crate::core::DistanceFieldFormat;
use crate::error::{Error, Result};
use crate::packing::Packing;

/// Command-line arguments for the fontdf tool.
#[derive(Parser, Debug)]
#[command(name = "fontdf")]
#[command(author, version, about = "Generate SDF/MSDF font atlases", long_about = None)]
pub struct Args {
    /// Input font file (.ttf or .otf)
    #[arg(short, long)]
    pub font: PathBuf,

    /// Output file base name (without extension).
    /// Creates {output}.json and {output}_0.png, {output}_1.png, etc.
    #[arg(short, long)]
    pub output: PathBuf,

    /// Output format: sdf, msdf, or mtsdf
    #[arg(long, default_value = "msdf")]
    pub format: String,

    /// Pixels per em (glyph rendering size)
    #[arg(long, default_value = "48.0")]
    pub em_size: f32,

    /// Distance field range in pixels
    #[arg(long, default_value = "4.0")]
    pub range: f32,

    /// Packing algorithm: skyline or maxrects
    #[arg(long, default_value = "skyline")]
    pub packing: String,

    /// Maximum atlas dimension (width and height)
    #[arg(long, default_value = "2048")]
    pub max_size: u32,

    /// Padding between glyphs in pixels
    #[arg(long, default_value = "1")]
    pub padding: u32,

    /// Character set to include.
    /// Options: ascii, latin1, custom string, file:path.txt, or unicode-range:XXXX-YYYY
    #[arg(long, default_value = "ascii")]
    pub charset: String,

    /// Include kerning pairs in output. `--kerning false` disables extraction.
    #[arg(
        long,
        default_value_t = true,
        action = clap::ArgAction::Set,
        num_args = 0..=1,
        default_missing_value = "true",
    )]
    pub kerning: bool,
}

impl Args {
    /// Parse command-line arguments.
    pub fn parse_args() -> Self {
        Self::parse()
    }

    /// Parse the charset string into a Charset enum.
    pub fn parse_charset(&self) -> Result<Charset> {
        let s = self.charset.as_str();

        if s == "ascii" {
            return Ok(Charset::Ascii);
        }

        if s == "latin1" {
            return Ok(Charset::Latin1);
        }

        // File reference: file:path/to/chars.txt
        if let Some(path) = s.strip_prefix("file:") {
            let contents = std::fs::read_to_string(path).map_err(|e| {
                Error::invalid_argument(format!("Failed to read charset file '{}': {}", path, e))
            })?;
            let chars: Vec<char> = contents
                .chars()
                .filter(|c| !c.is_whitespace() || *c == ' ')
                .collect();
            return Ok(Charset::Custom(chars));
        }

        // Unicode range: unicode-range:XXXX-YYYY or unicode-range:XXXX-YYYY,ZZZZ-WWWW
        if let Some(ranges_str) = s.strip_prefix("unicode-range:") {
            let mut ranges = Vec::new();
            for range_str in ranges_str.split(',') {
                let range_str = range_str.trim();
                let parts: Vec<&str> = range_str.split('-').collect();
                if parts.len() != 2 {
                    return Err(Error::invalid_argument(format!(
                        "Invalid unicode range '{}', expected format XXXX-YYYY",
                        range_str
                    )));
                }
                let start = u32::from_str_radix(parts[0], 16).map_err(|_| {
                    Error::invalid_argument(format!("Invalid hex value '{}'", parts[0]))
                })?;
                let end = u32::from_str_radix(parts[1], 16).map_err(|_| {
                    Error::invalid_argument(format!("Invalid hex value '{}'", parts[1]))
                })?;
                let start_char = char::from_u32(start).ok_or_else(|| {
                    Error::invalid_argument(format!("Invalid codepoint {:X}", start))
                })?;
                let end_char = char::from_u32(end).ok_or_else(|| {
                    Error::invalid_argument(format!("Invalid codepoint {:X}", end))
                })?;
                ranges.push(start_char..=end_char);
            }
            return Ok(Charset::Ranges(ranges));
        }

        // Otherwise, treat as custom character string
        Ok(Charset::Custom(s.chars().collect()))
    }

    /// Parse the packing algorithm string.
    pub fn parse_packing(&self) -> Result<Packing> {
        match self.packing.to_lowercase().as_str() {
            "skyline" => Ok(Packing::Skyline),
            "maxrects" => Ok(Packing::MaxRects),
            _ => Err(Error::invalid_format(&self.packing, "skyline or maxrects")),
        }
    }

    /// Parse the format string into a DistanceFieldFormat.
    pub fn distance_field_format(&self) -> Result<DistanceFieldFormat> {
        match self.format.to_lowercase().as_str() {
            "sdf" => Ok(DistanceFieldFormat::Sdf),
            "msdf" => Ok(DistanceFieldFormat::Msdf),
            "mtsdf" => Ok(DistanceFieldFormat::Mtsdf),
            _ => Err(Error::invalid_format(&self.format, "sdf, msdf, or mtsdf")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    fn args(extra: &[&str]) -> Args {
        let mut argv = vec!["fontdf", "--font", "f.ttf", "--output", "out"];
        argv.extend_from_slice(extra);
        Args::try_parse_from(argv).expect("args should parse")
    }

    #[test]
    fn kerning_defaults_on() {
        assert!(args(&[]).kerning);
    }

    #[test]
    fn kerning_accepts_a_bare_flag() {
        assert!(args(&["--kerning"]).kerning);
    }

    /// Regression: `--kerning` was a plain `bool` flag with `default_value =
    /// "true"`, so it was always on and `--kerning false` was rejected as an
    /// unexpected argument -- there was no way to turn extraction off.
    #[test]
    fn kerning_can_be_disabled() {
        assert!(!args(&["--kerning", "false"]).kerning);
        assert!(args(&["--kerning", "true"]).kerning);
    }
}

//! CLI utilities for the fontdf command-line tool.
//!
//! This module provides argument parsing and utilities for the fontdf CLI.
//! The actual CLI binary is in `src/bin/fontdf.rs`.

use std::path::PathBuf;

use clap::Parser;

use crate::core::DistanceFieldFormat;
use crate::error::{Error, Result};

/// Command-line arguments for the fontdf tool.
#[derive(Parser, Debug)]
#[command(name = "fontdf")]
#[command(author, version, about = "Generate SDF/MSDF font atlases", long_about = None)]
pub struct Args {
    /// Input font file (.ttf or .otf)
    #[arg(short, long)]
    pub font: PathBuf,

    /// Output file path (.png)
    #[arg(short, long)]
    pub output: PathBuf,

    /// Atlas width in pixels
    #[arg(long, default_value = "512")]
    pub width: u32,

    /// Atlas height in pixels
    #[arg(long, default_value = "512")]
    pub height: u32,

    /// Glyph size in pixels
    #[arg(long, default_value = "48")]
    pub size: u32,

    /// Distance field range in pixels
    #[arg(long, default_value = "4.0")]
    pub range: f32,

    /// Output format: sdf, msdf, or mtsdf
    #[arg(long, default_value = "msdf")]
    pub format: String,

    /// Character set to include (ascii, latin1, or custom string)
    #[arg(long, default_value = "ascii")]
    pub charset: String,

    /// Padding between glyphs in pixels
    #[arg(long, default_value = "2")]
    pub padding: u32,

    /// Output metadata JSON file path (optional)
    #[arg(long)]
    pub metadata: Option<PathBuf>,

    /// Include kerning pairs in metadata output
    #[arg(long, default_value = "false")]
    pub include_kerning: bool,
}

impl Args {
    /// Parse command-line arguments.
    pub fn parse_args() -> Self {
        Self::parse()
    }

    /// Get the character set to render.
    pub fn characters(&self) -> Vec<char> {
        match self.charset.as_str() {
            "ascii" => (' '..='~').collect(),
            "latin1" => (' '..='~').chain('\u{A0}'..='\u{FF}').collect(),
            custom => custom.chars().collect(),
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

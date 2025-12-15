//! CLI utilities for the fontdf command-line tool.
//!
//! This module provides argument parsing and utilities for the fontdf CLI.
//! The actual CLI binary is in `src/bin/fontdf.rs`.

use clap::Parser;

/// Command-line arguments for the fontdf tool.
#[derive(Parser, Debug)]
#[command(name = "fontdf")]
#[command(about = "Generate SDF/MSDF font atlases")]
pub struct Args {
    /// Input font file
    #[arg(short, long)]
    pub font: String,

    /// Output file path
    #[arg(short, long)]
    pub output: String,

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

    /// Padding between glyphs
    #[arg(long, default_value = "2")]
    pub padding: u32,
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
}

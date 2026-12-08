//! CLI tool for generating SDF/MSDF font atlases.
//!
//! This binary is only available when compiled with the `cli` feature (or
//! `cli-base`, which is the same tool without parallel generation).
//!
//! # Example
//!
//! ```bash
//! # Basic usage (generates roboto.json + roboto_0.png)
//! fontdf --font Roboto.ttf --output roboto
//!
//! # Full options
//! fontdf --font NotoSansCJK.otf \
//!        --output noto-cjk \
//!        --charset unicode-range:4E00-9FFF \
//!        --format mtsdf \
//!        --em-size 64 \
//!        --range 6 \
//!        --packing maxrects \
//!        --max-size 4096 \
//!        --kerning \
//!        --threads 4
//! ```
//!
//! `--threads`/`-j` exists only in a build with the `rayon` feature (which the
//! `cli` feature turns on); a `cli-base` build is single-threaded.

#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

mod cli;

use std::fs;
use std::process::ExitCode;

use cli::Args;
use fontdf::atlas::FontAtlasGenerator;
use fontdf::error::{Error, Result};
use fontdf::skrifa_bridge::SkrifaFontSource;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {}", e);
            if let Some(source) = std::error::Error::source(&e) {
                eprintln!("caused by: {}", source);
            }
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let args = Args::parse_args();

    // Size the thread pool before anything touches it, since the first parallel
    // call would otherwise install the default one and make `-j` a no-op.
    args.configure_thread_pool()?;

    // Parse arguments
    let format = args.distance_field_format()?;
    let charset = args.parse_charset()?;
    let packing = args.parse_packing()?;

    // Read font file
    let font_data = fs::read(&args.font).map_err(|e| Error::font_read(&args.font, e))?;

    // Parse font
    let font = skrifa::FontRef::new(&font_data)
        .map_err(|e| Error::font_parse_with_path(&args.font, e.to_string()))?;

    let font_source = SkrifaFontSource::new(&font);

    // Count the glyphs the charset actually asks for. Characters that share a
    // glyph count once, which is also how many entries the atlas will have.
    let requested = charset.resolve(&font_source).len();
    eprintln!(
        "Generating {} atlas for {} glyphs from '{}'",
        args.format.to_uppercase(),
        requested,
        args.font.display()
    );

    // Create and configure generator
    let mut atlas = FontAtlasGenerator::new()
        .with_format(format)
        .with_em_size(args.em_size)
        .with_range(args.range)
        .with_packing(packing)
        .with_max_size(args.max_size, args.max_size)
        .with_padding(args.padding)
        .with_kerning(args.kerning)
        .generate(&font_source, charset)?;

    // Report results
    let metadata = atlas.metadata();
    let glyph_count = metadata.glyphs.len();
    let page_count = atlas.page_count();
    let kerning_count = metadata.kerning.len();

    eprintln!(
        "Generated {} glyphs across {} page(s)",
        glyph_count, page_count
    );

    if args.kerning && kerning_count > 0 {
        eprintln!("Extracted {} kerning pairs", kerning_count);
    }

    // Save atlas
    atlas.save(&args.output)?;

    eprintln!(
        "Saved to {}.json and {} image(s)",
        args.output.display(),
        page_count
    );

    eprintln!("Done!");
    Ok(())
}

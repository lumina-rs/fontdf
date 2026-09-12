//! Font atlas generation example.
//!
//! This example shows how to generate an MSDF atlas for ASCII characters
//! using the new FontAtlasGenerator API.
//!
//! Run with:
//! ```bash
//! cargo run --example font_atlas --features "ttf-parser image atlas serde"
//! ```

use std::fs;

use fontdf::DistanceFieldFormat;
use fontdf::atlas::{Charset, FontAtlasGenerator};
use fontdf::ttf_parser_bridge::TtfFontSource;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Load font
    let font_path = "tests/fonts/JetBrainsMono-Regular.ttf";
    let font_data = fs::read(font_path)
        .map_err(|_| "Font not found. Run: curl -L -o tests/fonts/JetBrainsMono-Regular.ttf https://github.com/JetBrains/JetBrainsMono/raw/master/fonts/ttf/JetBrainsMono-Regular.ttf")?;

    let face = ttf_parser::Face::parse(&font_data, 0)?;
    let font_source = TtfFontSource::new(&face);

    println!("Generating MSDF atlas for ASCII characters...");

    // Create generator with desired settings
    let mut atlas = FontAtlasGenerator::new()
        .with_format(DistanceFieldFormat::Msdf)
        .with_em_size(48.0)
        .with_range(4.0)
        .with_max_size(512, 512)
        .with_padding(1)
        .with_kerning(true)
        .generate(&font_source, Charset::Ascii)?;

    // Report results
    let metadata = atlas.metadata();
    println!("Generated {} glyphs", metadata.glyphs.len());
    println!("Atlas pages: {}", atlas.page_count());
    println!("Kerning pairs: {}", metadata.kerning.len());

    // Save atlas (creates output/font_atlas.json and output/font_atlas_0.png)
    fs::create_dir_all("output")?;
    atlas.save("output/font_atlas")?;

    println!("Saved to output/font_atlas.json and output/font_atlas_0.png");

    // Show a sample glyph
    if let Some(glyph) = atlas.get_glyph_for_char('A') {
        println!("\nSample glyph 'A':");
        println!("  Glyph id: {}", glyph.glyph_id);
        println!("  Codepoints: {:?}", glyph.codepoints);
        println!("  Advance: {:.3} em", glyph.advance);
        println!(
            "  Plane bounds: left={:.3}, bottom={:.3}, right={:.3}, top={:.3}",
            glyph.plane_bounds.left,
            glyph.plane_bounds.bottom,
            glyph.plane_bounds.right,
            glyph.plane_bounds.top
        );
        println!(
            "  Atlas bounds: ({:.1}, {:.1}) - ({:.1}, {:.1})",
            glyph.atlas_bounds.left,
            glyph.atlas_bounds.bottom,
            glyph.atlas_bounds.right,
            glyph.atlas_bounds.top
        );
    }

    Ok(())
}

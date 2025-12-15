//! Font atlas generation example.
//!
//! This example shows how to generate an MSDF atlas for ASCII characters
//! programmatically (without using the CLI).
//!
//! Run with:
//! ```bash
//! cargo run --example font_atlas --features "ttf-parser image atlas"
//! ```

use std::fs;

use fontdf::atlas::SimpleAtlas;
use fontdf::{DistanceFieldFormat, MsdfConfig, MsdfGenerator};
use fontdf::ttf_parser_bridge::TtfShape;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Load font
    let font_path = "tests/fonts/JetBrainsMono-Regular.ttf";
    let font_data = fs::read(font_path)
        .map_err(|_| "Font not found. Run: curl -L -o tests/fonts/JetBrainsMono-Regular.ttf https://github.com/JetBrains/JetBrainsMono/raw/master/fonts/ttf/JetBrainsMono-Regular.ttf")?;

    let face = ttf_parser::Face::parse(&font_data, 0)?;

    // Atlas configuration
    let atlas_size = 512;
    let glyph_size = 32;
    let format = DistanceFieldFormat::Msdf;
    let padding = 2;

    // Create atlas and generator
    let mut atlas = SimpleAtlas::new(atlas_size, atlas_size, format.channels(), padding);
    let generator = MsdfGenerator::new();

    // Characters to include
    let chars: Vec<char> = ('!'..='~').collect();

    println!("Generating MSDF atlas for {} characters...", chars.len());

    let mut generated = 0;
    for c in chars {
        // Get glyph shape
        let Some(ttf_shape) = TtfShape::from_char(&face, c) else {
            continue;
        };

        // Convert to scaled shape
        let mut shape = ttf_shape.into_shape_scaled(glyph_size as f32);

        // Generate MSDF
        let config = MsdfConfig::new(glyph_size, glyph_size)
            .with_range(4.0)
            .with_format(format);

        let result = generator.generate(&mut shape, &config);

        // Allocate space in atlas
        let region = match atlas.allocate(glyph_size, glyph_size) {
            Ok(r) => r,
            Err(_) => {
                eprintln!("Atlas full at character '{}'", c);
                break;
            }
        };

        // Insert bitmap data
        atlas.insert(&region, result.bitmap.data())?;
        generated += 1;
    }

    println!("Generated {} glyphs", generated);

    // Save atlas
    #[cfg(feature = "image")]
    {
        use image::{ImageBuffer, Rgb};

        let (width, height) = atlas.size();
        let img: ImageBuffer<Rgb<u8>, _> =
            ImageBuffer::from_raw(width, height, atlas.data().to_vec())
                .ok_or("Failed to create image buffer")?;

        std::fs::create_dir_all("output")?;
        img.save("output/font_atlas_output.png")?;
        println!("Saved to output/font_atlas_output.png");
    }

    Ok(())
}

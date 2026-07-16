//! Basic SDF generation example.
//!
//! This example shows how to generate a simple single-channel SDF
//! for a glyph using the ttf-parser backend.
//!
//! Run with:
//! ```bash
//! cargo run --example basic_sdf --features "ttf-parser image"
//! ```

use std::fs;

use fontdf::ttf_parser_bridge::TtfShape;
use fontdf::{DistanceFieldFormat, MsdfConfig, MsdfGenerator};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Load a font file (using the test font if available)
    let font_path = "tests/fonts/JetBrainsMono-Regular.ttf";
    let font_data = fs::read(font_path)
        .map_err(|_| "Font not found. Run: curl -L -o tests/fonts/JetBrainsMono-Regular.ttf https://github.com/JetBrains/JetBrainsMono/raw/master/fonts/ttf/JetBrainsMono-Regular.ttf")?;

    // Parse the font
    let face = ttf_parser::Face::parse(&font_data, 0)?;

    // Get the shape for the letter 'A'
    let ttf_shape = TtfShape::from_char(&face, 'A').ok_or("Glyph 'A' not found in font")?;

    // Convert to fontdf shape, scaled to 64 pixels
    let mut shape = ttf_shape.into_shape_scaled(64.0);

    // Configure SDF generation
    let config = MsdfConfig::new(64, 64)
        .with_range(4.0)
        .with_format(DistanceFieldFormat::Sdf);

    // Generate the SDF
    let generator = MsdfGenerator::new();
    let result = generator.generate(&mut shape, &config);

    println!(
        "Generated {}x{} SDF with {} channel(s)",
        result.bitmap.width(),
        result.bitmap.height(),
        result.bitmap.channels()
    );
    println!(
        "Transform: scale={:.2}, translate=({:.2}, {:.2})",
        result.scale, result.translate_x, result.translate_y
    );

    // Save as PNG (requires image feature)
    #[cfg(feature = "image")]
    {
        use image::{ImageBuffer, Luma};

        let img: ImageBuffer<Luma<u8>, _> = ImageBuffer::from_raw(
            result.bitmap.width(),
            result.bitmap.height(),
            result.bitmap.data().to_vec(),
        )
        .ok_or("Failed to create image buffer")?;

        std::fs::create_dir_all("output")?;
        img.save("output/basic_sdf_output.png")?;
        println!("Saved to output/basic_sdf_output.png");
    }

    Ok(())
}

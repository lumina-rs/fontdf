//! CJK (Chinese, Japanese, Korean) support example.
//!
//! This example demonstrates that fontdf correctly handles complex CJK glyphs
//! with many strokes and intricate outlines. CJK characters are significantly
//! more complex than Latin characters, making them a good stress test.
//!
//! Run with:
//! ```bash
//! cargo run --example cjk_support --features "ttf-parser image"
//! ```
//!
//! Before running, download the CJK font:
//! ```bash
//! ./scripts/download-test-fonts.sh
//! ```

use std::fs;

use fontdf::ttf_parser_bridge::TtfShape;
use fontdf::{DistanceFieldFormat, MsdfConfig, MsdfGenerator};

/// Test characters from different CJK writing systems
const CJK_TEST_CHARS: &[(char, &str)] = &[
    // Chinese characters (Hanzi)
    ('中', "Chinese: zhōng (middle)"),
    ('文', "Chinese: wén (writing)"),
    ('字', "Chinese: zì (character)"),
    // Japanese Kanji (shared with Chinese)
    ('日', "Japanese Kanji: hi/nichi (sun/day)"),
    ('本', "Japanese Kanji: hon/moto (origin)"),
    // Japanese Hiragana
    ('あ', "Japanese Hiragana: a"),
    ('の', "Japanese Hiragana: no"),
    // Japanese Katakana
    ('ア', "Japanese Katakana: a"),
    ('ン', "Japanese Katakana: n"),
    // Korean Hangul
    ('한', "Korean Hangul: han"),
    ('글', "Korean Hangul: geul"),
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Load Noto Sans JP which supports CJK characters
    let font_path = "tests/fonts/NotoSansJP-Regular.otf";
    let font_data = fs::read(font_path)
        .map_err(|_| "CJK font not found. Run: ./scripts/download-test-fonts.sh")?;

    let face = ttf_parser::Face::parse(&font_data, 0)?;

    println!("Testing CJK support with Noto Sans JP");
    println!("Font has {} glyphs\n", face.number_of_glyphs());

    // Create output directory
    std::fs::create_dir_all("output/cjk")?;

    let generator = MsdfGenerator::new();

    // CJK characters need larger output for detail
    let glyph_size = 64;

    let mut success_count = 0;
    let mut fail_count = 0;

    for (ch, description) in CJK_TEST_CHARS {
        print!("{} - ", description);

        // Get glyph shape
        let Some(ttf_shape) = TtfShape::from_char(&face, *ch) else {
            println!("MISSING (glyph not in font)");
            fail_count += 1;
            continue;
        };

        // Get contour count for complexity info
        let contour_count = ttf_shape.contours().len();

        // Convert to scaled shape
        let mut shape = ttf_shape.into_shape_scaled(glyph_size as f32);

        // Generate MSDF (3-channel for sharp corners)
        let config = MsdfConfig::new(glyph_size, glyph_size)
            .with_range(4.0)
            .with_format(DistanceFieldFormat::Msdf);

        let result = generator.generate(&mut shape, &config);

        // Save as PNG
        #[cfg(feature = "image")]
        {
            use image::{ImageBuffer, Rgb};

            // Create filename from Unicode code point
            let filename = format!(
                "output/cjk/U+{:04X}_{}.png",
                *ch as u32,
                ch.to_string().chars().next().unwrap_or('_')
            );

            let img: ImageBuffer<Rgb<u8>, _> = ImageBuffer::from_raw(
                result.bitmap.width(),
                result.bitmap.height(),
                result.bitmap.data().to_vec(),
            )
            .ok_or("Failed to create image buffer")?;

            img.save(&filename)?;
            println!("OK ({} contours) -> {}", contour_count, filename);
        }

        #[cfg(not(feature = "image"))]
        {
            println!("OK ({} contours)", contour_count);
        }

        success_count += 1;
    }

    println!("\n--- Summary ---");
    println!("Successful: {}/{}", success_count, CJK_TEST_CHARS.len());
    if fail_count > 0 {
        println!("Missing:    {}", fail_count);
    }

    // Generate a combined preview showing all characters
    #[cfg(feature = "image")]
    {
        generate_combined_preview(&face, &generator, glyph_size)?;
    }

    Ok(())
}

/// Generate a combined image showing all CJK test characters in a grid.
#[cfg(feature = "image")]
fn generate_combined_preview(
    face: &ttf_parser::Face,
    generator: &MsdfGenerator,
    glyph_size: u32,
) -> Result<(), Box<dyn std::error::Error>> {
    use image::{ImageBuffer, Rgb, RgbImage};

    let chars: Vec<char> = CJK_TEST_CHARS.iter().map(|(c, _)| *c).collect();
    let cols = 4u32;
    let count = u32::try_from(chars.len())?;
    let rows = count.div_ceil(cols);

    let padding = 4u32;
    let cell_size = glyph_size + padding * 2;

    let width = cols * cell_size;
    let height = rows * cell_size;

    // Dark background
    let mut combined: RgbImage = ImageBuffer::from_pixel(width, height, Rgb([32, 32, 32]));

    for (i, ch) in chars.iter().enumerate() {
        let i = u32::try_from(i)?;
        let col = i % cols;
        let row = i / cols;

        let Some(ttf_shape) = TtfShape::from_char(face, *ch) else {
            continue;
        };

        let mut shape = ttf_shape.into_shape_scaled(glyph_size as f32);

        let config = MsdfConfig::new(glyph_size, glyph_size)
            .with_range(4.0)
            .with_format(DistanceFieldFormat::Msdf);

        let result = generator.generate(&mut shape, &config);

        // Copy glyph to combined image
        let x_offset = col * cell_size + padding;
        let y_offset = row * cell_size + padding;

        for y in 0..glyph_size {
            for x in 0..glyph_size {
                let r = result.bitmap.get_channel(x, y, 0);
                let g = result.bitmap.get_channel(x, y, 1);
                let b = result.bitmap.get_channel(x, y, 2);

                combined.put_pixel(x_offset + x, y_offset + y, Rgb([r, g, b]));
            }
        }
    }

    combined.save("output/cjk/combined_preview.png")?;
    println!("\nSaved combined preview to output/cjk/combined_preview.png");

    Ok(())
}

//! MSDF rendering preview example.
//!
//! This example generates an MSDF and then renders it back to a grayscale
//! image using the median reconstruction technique. This is useful for
//! previewing the quality of generated MSDFs.
//!
//! Run with:
//! ```bash
//! cargo run --example render_preview --features "ttf-parser image"
//! ```

// This example converts distances and channel values into display pixels
// throughout. The values are already in range and `as` saturates at the bounds,
// so the cast lints the library keeps for its own arithmetic are noise here.
#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use std::fs;

use fontdf::core::median_u8;
use fontdf::ttf_parser_bridge::TtfShape;
use fontdf::{DistanceFieldFormat, MsdfConfig, MsdfGenerator};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Load font
    let font_path = "tests/fonts/JetBrainsMono-Regular.ttf";
    let font_data = fs::read(font_path)
        .map_err(|_| "Font not found. Run: curl -L -o tests/fonts/JetBrainsMono-Regular.ttf https://github.com/JetBrains/JetBrainsMono/raw/master/fonts/ttf/JetBrainsMono-Regular.ttf")?;

    let face = ttf_parser::Face::parse(&font_data, 0)?;

    // Create output directory
    std::fs::create_dir_all("output")?;

    let generator = MsdfGenerator::new();

    // Generate MSDF for letter 'R' (good test case with curves and sharp corners)
    println!("\n=== Generating 'R' ===");
    let ttf_shape = TtfShape::from_char(&face, 'R').ok_or("Glyph 'R' not found")?;

    let mut shape = ttf_shape.into_shape_scaled(128.0);

    let config = MsdfConfig::new(128, 128)
        .with_range(8.0)
        .with_format(DistanceFieldFormat::Msdf);

    let result = generator.generate(&mut shape, &config);

    println!(
        "Generated {}x{} MSDF",
        result.bitmap.width(),
        result.bitmap.height()
    );

    // Render the MSDF at different resolutions
    render_at_scale(&result.bitmap, 1.0, "output/render_preview_R_1x.png")?;
    render_at_scale(&result.bitmap, 2.0, "output/render_preview_R_2x.png")?;
    render_at_scale(&result.bitmap, 4.0, "output/render_preview_R_4x.png")?;

    // Also save the raw MSDF
    #[cfg(feature = "image")]
    {
        use image::{ImageBuffer, Rgb};

        let img: ImageBuffer<Rgb<u8>, _> = ImageBuffer::from_raw(
            result.bitmap.width(),
            result.bitmap.height(),
            result.bitmap.data().to_vec(),
        )
        .ok_or("Failed to create image buffer")?;

        img.save("output/render_preview_R_msdf.png")?;
        println!("Saved raw MSDF to output/render_preview_R_msdf.png");
    }

    // Generate MSDF for letter 'A' (test case for top clipping issue)
    println!("\n=== Generating 'A' ===");
    let ttf_shape_a = TtfShape::from_char(&face, 'A').ok_or("Glyph 'A' not found")?;

    let mut shape_a = ttf_shape_a.into_shape_scaled(128.0);

    let result_a = generator.generate(&mut shape_a, &config);

    println!(
        "Generated {}x{} MSDF",
        result_a.bitmap.width(),
        result_a.bitmap.height()
    );

    // Render the MSDF at different resolutions
    render_at_scale(&result_a.bitmap, 1.0, "output/render_preview_A_1x.png")?;
    render_at_scale(&result_a.bitmap, 2.0, "output/render_preview_A_2x.png")?;
    render_at_scale(&result_a.bitmap, 4.0, "output/render_preview_A_4x.png")?;

    // Also save the raw MSDF
    #[cfg(feature = "image")]
    {
        use image::{ImageBuffer, Rgb};

        let img: ImageBuffer<Rgb<u8>, _> = ImageBuffer::from_raw(
            result_a.bitmap.width(),
            result_a.bitmap.height(),
            result_a.bitmap.data().to_vec(),
        )
        .ok_or("Failed to create image buffer")?;

        img.save("output/render_preview_A_msdf.png")?;
        println!("Saved raw MSDF to output/render_preview_A_msdf.png");
    }

    // Generate MSDF for letter 'x' (test case for crossing artifacts)
    println!("\n=== Generating 'x' ===");
    let ttf_shape_x = TtfShape::from_char(&face, 'x').ok_or("Glyph 'x' not found")?;

    let mut shape_x = ttf_shape_x.into_shape_scaled(128.0);

    let result_x = generator.generate(&mut shape_x, &config);

    println!(
        "Generated {}x{} MSDF",
        result_x.bitmap.width(),
        result_x.bitmap.height()
    );

    render_at_scale(&result_x.bitmap, 1.0, "output/render_preview_x_1x.png")?;
    render_at_scale(&result_x.bitmap, 2.0, "output/render_preview_x_2x.png")?;
    render_at_scale(&result_x.bitmap, 4.0, "output/render_preview_x_4x.png")?;

    #[cfg(feature = "image")]
    {
        use image::{ImageBuffer, Rgb};

        let img: ImageBuffer<Rgb<u8>, _> = ImageBuffer::from_raw(
            result_x.bitmap.width(),
            result_x.bitmap.height(),
            result_x.bitmap.data().to_vec(),
        )
        .ok_or("Failed to create image buffer")?;

        img.save("output/render_preview_x_msdf.png")?;
        println!("Saved raw MSDF to output/render_preview_x_msdf.png");
    }

    Ok(())
}

/// Render an MSDF bitmap at a given scale.
fn render_at_scale(
    bitmap: &fontdf::Bitmap,
    scale: f32,
    output_path: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "image")]
    {
        use image::{ImageBuffer, Luma};

        let output_width = (bitmap.width() as f32 * scale) as u32;
        let output_height = (bitmap.height() as f32 * scale) as u32;

        let mut output = ImageBuffer::new(output_width, output_height);

        // Calculate screen pixel range for anti-aliasing
        // This is typically: range * scale / output_size * bitmap_size
        let screen_px_range = 8.0 * scale / output_width as f32 * bitmap.width() as f32;

        for y in 0..output_height {
            for x in 0..output_width {
                // Sample position in MSDF
                let sx = (x as f32 + 0.5) / scale;
                let sy = (y as f32 + 0.5) / scale;

                // Bilinear sample the MSDF
                let (r, g, b) = sample_msdf_bilinear(bitmap, sx, sy);

                // Compute median
                let median = median_u8(r, g, b);

                // Convert to signed distance (0..255 -> -range..+range)
                let sd = (median as f32 - 128.0) / 128.0 * screen_px_range;

                // Apply smoothstep for anti-aliasing
                let alpha = smoothstep(-0.5, 0.5, sd);

                // Convert to grayscale
                let value = (alpha * 255.0) as u8;
                output.put_pixel(x, y, Luma([value]));
            }
        }

        output.save(output_path)?;
        println!(
            "Saved {}x{} preview to {}",
            output_width, output_height, output_path
        );
    }

    #[cfg(not(feature = "image"))]
    {
        let _ = (bitmap, scale, output_path);
        eprintln!("Rendering requires the 'image' feature");
    }

    Ok(())
}

/// Bilinear sample an MSDF bitmap.
fn sample_msdf_bilinear(bitmap: &fontdf::Bitmap, x: f32, y: f32) -> (u8, u8, u8) {
    let x0 = (x.floor() as u32).min(bitmap.width() - 1);
    let y0 = (y.floor() as u32).min(bitmap.height() - 1);
    let x1 = (x0 + 1).min(bitmap.width() - 1);
    let y1 = (y0 + 1).min(bitmap.height() - 1);

    let fx = x - x.floor();
    let fy = y - y.floor();

    let sample = |px: u32, py: u32| -> (f32, f32, f32) {
        let r = bitmap.get_channel(px, py, 0) as f32;
        let g = bitmap.get_channel(px, py, 1) as f32;
        let b = bitmap.get_channel(px, py, 2) as f32;
        (r, g, b)
    };

    let (r00, g00, b00) = sample(x0, y0);
    let (r10, g10, b10) = sample(x1, y0);
    let (r01, g01, b01) = sample(x0, y1);
    let (r11, g11, b11) = sample(x1, y1);

    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;

    let r = lerp(lerp(r00, r10, fx), lerp(r01, r11, fx), fy);
    let g = lerp(lerp(g00, g10, fx), lerp(g01, g11, fx), fy);
    let b = lerp(lerp(b00, b10, fx), lerp(b01, b11, fx), fy);

    (r as u8, g as u8, b as u8)
}

/// Smooth interpolation function.
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

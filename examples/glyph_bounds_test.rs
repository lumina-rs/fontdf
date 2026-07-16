//! Test for glyph bounds and plane_bounds consistency.
//!
//! This example tests the generate_glyph function which is used for
//! variable-size atlas generation. It verifies that plane_bounds
//! matches the actual bitmap dimensions.
//!
//! Run with:
//! ```bash
//! cargo run --example glyph_bounds_test --features "ttf-parser image"
//! ```

use std::fs;

use fontdf::ttf_parser_bridge::TtfFontSource;
use fontdf::{DistanceFieldFormat, FontSource, MsdfGenerator};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Load font
    let font_path = "tests/fonts/JetBrainsMono-Regular.ttf";
    let font_data = fs::read(font_path).map_err(|_| {
        "Font not found. Run: curl -L -o tests/fonts/JetBrainsMono-Regular.ttf https://github.com/JetBrains/JetBrainsMono/raw/master/fonts/ttf/JetBrainsMono-Regular.ttf"
    })?;

    let face = ttf_parser::Face::parse(&font_data, 0)?;
    let font_source = TtfFontSource::new(&face);

    std::fs::create_dir_all("output")?;

    let generator = MsdfGenerator::new();
    let em_size = 48.0; // Same as lumina's default
    let range = 4.0;

    for c in ['A', 'R', 'g', 'y', 'o', 'x', 'X', 'B', 'O'] {
        let glyph_id = font_source
            .glyph_id(c)
            .ok_or(format!("Glyph '{}' not found", c))?;

        // Get bounds in em units (this is what lumina does)
        let bounds_em = font_source
            .bounds_em(glyph_id)
            .ok_or(format!("No bounds for '{}'", c))?;

        // Get outline and scale to em units
        let mut shape = font_source
            .outline(glyph_id)
            .ok_or(format!("No outline for '{}'", c))?;

        let units_per_em = font_source.units_per_em() as f32;
        let scale = 1.0 / units_per_em;
        for contour in &mut shape.contours {
            for edge in &mut contour.edges {
                *edge = scale_edge(edge, scale);
            }
        }

        // Generate glyph (this is what lumina calls via fontdf)
        let result = generator.generate_glyph(
            &mut shape,
            bounds_em,
            em_size,
            range,
            DistanceFieldFormat::Mtsdf,
        );

        // Check consistency
        let pb = &result.plane_bounds;
        let expected_width = pb.width() * em_size;
        let expected_height = pb.height() * em_size;
        let actual_width = result.bitmap.width() as f32;
        let actual_height = result.bitmap.height() as f32;

        let width_diff = (expected_width - actual_width).abs();
        let height_diff = (expected_height - actual_height).abs();

        println!("\n=== '{}' ===", c);
        println!(
            "Bounds (em): ({:.4}, {:.4}) to ({:.4}, {:.4})",
            bounds_em.min.x, bounds_em.min.y, bounds_em.max.x, bounds_em.max.y
        );
        println!(
            "plane_bounds: left={:.4}, bottom={:.4}, right={:.4}, top={:.4}",
            pb.left, pb.bottom, pb.right, pb.top
        );
        println!(
            "plane_bounds size (em): {:.4} x {:.4}",
            pb.width(),
            pb.height()
        );
        println!(
            "Expected bitmap size: {:.2} x {:.2}",
            expected_width, expected_height
        );
        println!(
            "Actual bitmap size:   {} x {}",
            result.bitmap.width(),
            result.bitmap.height()
        );
        println!("Difference: {:.4} x {:.4}", width_diff, height_diff);

        if width_diff > 0.01 || height_diff > 0.01 {
            println!("WARNING: Significant mismatch detected!");
        } else {
            println!("OK: plane_bounds matches bitmap dimensions");
        }

        // Save the rendered glyph
        #[cfg(feature = "image")]
        {
            use image::{ImageBuffer, Rgba};

            let img: ImageBuffer<Rgba<u8>, _> = ImageBuffer::from_raw(
                result.bitmap.width(),
                result.bitmap.height(),
                result.bitmap.data().to_vec(),
            )
            .ok_or("Failed to create image buffer")?;

            let path = format!("output/glyph_bounds_test_{}.png", c);
            img.save(&path)?;
            println!("Saved to {}", path);
        }
    }

    Ok(())
}

fn scale_edge(edge: &fontdf::EdgeSegment, scale: f32) -> fontdf::EdgeSegment {
    use fontdf::{CubicSegment, EdgeSegment, LineSegment, Point2, QuadraticSegment};

    match edge {
        EdgeSegment::Line(l) => EdgeSegment::Line(LineSegment::with_color(
            Point2::new(l.p0.x * scale, l.p0.y * scale),
            Point2::new(l.p1.x * scale, l.p1.y * scale),
            l.color,
        )),
        EdgeSegment::Quadratic(q) => EdgeSegment::Quadratic(QuadraticSegment::with_color(
            Point2::new(q.p0.x * scale, q.p0.y * scale),
            Point2::new(q.p1.x * scale, q.p1.y * scale),
            Point2::new(q.p2.x * scale, q.p2.y * scale),
            q.color,
        )),
        EdgeSegment::Cubic(c) => EdgeSegment::Cubic(CubicSegment::with_color(
            Point2::new(c.p0.x * scale, c.p0.y * scale),
            Point2::new(c.p1.x * scale, c.p1.y * scale),
            Point2::new(c.p2.x * scale, c.p2.y * scale),
            Point2::new(c.p3.x * scale, c.p3.y * scale),
            c.color,
        )),
    }
}

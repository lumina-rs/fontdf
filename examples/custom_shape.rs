//! Custom shape construction example.
//!
//! This example shows how to build a shape manually without a font,
//! useful for creating SDFs of custom vector graphics.
//!
//! Run with:
//! ```bash
//! cargo run --example custom_shape --features "image"
//! ```

use fontdf::{Contour, DistanceFieldFormat, MsdfConfig, MsdfGenerator, Point2, Shape};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Create a star shape manually
    let mut shape = create_star(5, 30.0, 15.0, Point2::new(32.0, 32.0));

    // Configure MSDF generation
    let config = MsdfConfig::new(64, 64)
        .with_range(4.0)
        .with_format(DistanceFieldFormat::Msdf);

    // Generate MSDF
    let generator = MsdfGenerator::new();
    let result = generator.generate(&mut shape, &config);

    println!(
        "Generated {}x{} MSDF for custom star shape",
        result.bitmap.width(),
        result.bitmap.height()
    );

    // Save as PNG
    #[cfg(feature = "image")]
    {
        use image::{ImageBuffer, Rgb};

        let img: ImageBuffer<Rgb<u8>, _> = ImageBuffer::from_raw(
            result.bitmap.width(),
            result.bitmap.height(),
            result.bitmap.data().to_vec(),
        )
        .ok_or("Failed to create image buffer")?;

        std::fs::create_dir_all("output")?;
        img.save("output/custom_shape_output.png")?;
        println!("Saved to output/custom_shape_output.png");
    }

    Ok(())
}

/// Create a star shape with the given number of points.
fn create_star(points: usize, outer_radius: f32, inner_radius: f32, center: Point2) -> Shape {
    use std::f32::consts::PI;

    let mut contour = Contour::new();

    // Calculate vertices
    let angle_step = PI / points as f32;
    let mut vertices = Vec::with_capacity(points * 2);

    for i in 0..(points * 2) {
        let radius = if i % 2 == 0 {
            outer_radius
        } else {
            inner_radius
        };
        let angle = -PI / 2.0 + (i as f32) * angle_step;

        let x = center.x + radius * angle.cos();
        let y = center.y + radius * angle.sin();
        vertices.push(Point2::new(x, y));
    }

    // Create line segments connecting vertices, closing the loop from the last
    // vertex back to the first
    for (&start, &end) in vertices.iter().zip(vertices.iter().cycle().skip(1)) {
        contour.add_line(start, end);
    }

    let mut shape = Shape::new();
    shape.add_contour(contour);
    shape
}

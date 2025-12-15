//! CLI tool for generating SDF/MSDF font atlases.
//!
//! This binary is only available when compiled with the `cli` feature.
//!
//! # Example
//!
//! ```bash
//! fontdf --font Roboto.ttf --output roboto-msdf.png --format msdf --charset ascii
//! ```

use std::fs;
use std::process::ExitCode;

use fontdf::atlas::{AtlasDataBuilder, GlyphData, SimpleAtlas};
use fontdf::cli::Args;
use fontdf::core::{MsdfConfig, MsdfGenerator};
use fontdf::error::{Error, Result};
use fontdf::ttf_parser_bridge::{FontFace, TtfShape};
use ttf_parser::GlyphId;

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

    // Parse format
    let format = args.distance_field_format()?;
    let channels = format.channels();

    // Read font file
    let font_data = fs::read(&args.font).map_err(|e| Error::font_read(&args.font, e))?;

    // Parse font
    let face = ttf_parser::Face::parse(&font_data, 0)
        .map_err(|e| Error::font_parse_with_path(&args.font, e.to_string()))?;

    // Get font metrics via FontFace wrapper
    let font_face = FontFace::new(&face);
    let font_metrics = font_face.metrics();

    // Get characters to render
    let chars = args.characters();

    eprintln!(
        "Generating {} atlas for {} characters from '{}'",
        args.format.to_uppercase(),
        chars.len(),
        args.font.display()
    );

    // Create atlas
    let mut atlas = SimpleAtlas::new(args.width, args.height, channels, args.padding);

    // Create generator
    let generator = MsdfGenerator::new();

    // Track glyph data and glyph IDs (for kerning extraction)
    let mut glyphs: Vec<GlyphData> = Vec::new();
    let mut glyph_ids: Vec<GlyphId> = Vec::new();
    let mut skipped = 0;

    let scale = args.size as f32 / face.units_per_em() as f32;

    // Generate each glyph
    for c in &chars {
        // Skip whitespace characters that have no outline (except space)
        if c.is_whitespace() && *c != ' ' {
            continue;
        }

        // Get glyph ID
        let glyph_id = match face.glyph_index(*c) {
            Some(id) => id,
            None => continue,
        };

        // Get glyph shape
        let ttf_shape = match TtfShape::from_glyph(&face, glyph_id) {
            Some(s) => s,
            None => {
                // Space and other characters without outlines
                if *c == ' ' {
                    let advance = face.glyph_hor_advance(glyph_id).unwrap_or(0);
                    let advance_scaled = advance as f32 * scale;

                    glyphs.push(GlyphData {
                        codepoint: *c as u32,
                        character: c.to_string(),
                        glyph_id: glyph_id.0,
                        region: None,
                        advance: advance_scaled,
                        bearing_x: 0.0,
                        bearing_y: 0.0,
                    });
                    glyph_ids.push(glyph_id);
                }
                continue;
            }
        };

        // Get metrics
        let advance = face.glyph_hor_advance(glyph_id).unwrap_or(0);
        let bearing_x = face.glyph_hor_side_bearing(glyph_id).unwrap_or(0);
        let bbox = face.glyph_bounding_box(glyph_id);

        let advance_scaled = advance as f32 * scale;
        let bearing_x_scaled = bearing_x as f32 * scale;
        let bearing_y_scaled = bbox.map(|b| b.y_max as f32 * scale).unwrap_or(0.0);

        // Convert to fontdf shape
        let mut shape = ttf_shape.into_shape_scaled(args.size as f32);

        // Create config for this glyph
        let config = MsdfConfig::new(args.size, args.size)
            .with_range(args.range)
            .with_format(format);

        // Generate distance field
        let result = generator.generate(&mut shape, &config);

        // Allocate region in atlas
        let region = match atlas.allocate(args.size, args.size) {
            Ok(r) => r,
            Err(_) => {
                skipped += 1;
                continue;
            }
        };

        // Insert into atlas
        atlas.insert(&region, result.bitmap.data())?;

        // Record glyph data
        glyphs.push(GlyphData {
            codepoint: *c as u32,
            character: c.to_string(),
            glyph_id: glyph_id.0,
            region: Some(region.to_data(args.width, args.height)),
            advance: advance_scaled,
            bearing_x: bearing_x_scaled,
            bearing_y: bearing_y_scaled,
        });
        glyph_ids.push(glyph_id);
    }

    if skipped > 0 {
        eprintln!(
            "Warning: {} glyphs skipped (atlas full). Consider increasing atlas size.",
            skipped
        );
    }

    eprintln!(
        "Generated {} glyphs, saving to '{}'",
        glyphs.len(),
        args.output.display()
    );

    // Save atlas image
    save_atlas_png(&atlas, &args.output, format)?;

    // Save metadata if requested
    if let Some(metadata_path) = &args.metadata {
        // Build atlas data
        let mut builder = AtlasDataBuilder::new(
            args.width,
            args.height,
            args.size,
            args.range,
            &args.format,
        )
        .font_metrics(font_metrics)
        .add_glyphs(glyphs);

        // Extract kerning if requested
        if args.include_kerning {
            eprintln!("Extracting kerning pairs...");
            // Deduplicate glyph IDs before kerning extraction
            let unique_glyph_ids: Vec<GlyphId> = {
                let mut seen = std::collections::HashSet::new();
                glyph_ids
                    .iter()
                    .filter(|id| seen.insert(id.0))
                    .copied()
                    .collect()
            };
            let kerning_pairs = font_face.kerning_pairs_for(&unique_glyph_ids);
            if !kerning_pairs.is_empty() {
                eprintln!("Found {} kerning pairs", kerning_pairs.len());
                builder = builder.kerning(kerning_pairs);
            } else {
                eprintln!("No kerning pairs found for this glyph set");
            }
        }

        let atlas_data = builder.build();

        // Write JSON
        let json = atlas_data.to_json_pretty()?;
        fs::write(metadata_path, &json)
            .map_err(|e| Error::output_write(metadata_path.clone(), e))?;

        eprintln!("Metadata saved to '{}'", metadata_path.display());
    }

    eprintln!("Done!");
    Ok(())
}

/// Save the atlas as a PNG image.
fn save_atlas_png(
    atlas: &SimpleAtlas,
    path: &std::path::Path,
    format: fontdf::DistanceFieldFormat,
) -> Result<()> {
    use image::{ImageBuffer, Luma, Rgb, Rgba};

    let (width, height) = atlas.size();
    let data = atlas.data();

    match format {
        fontdf::DistanceFieldFormat::Sdf => {
            let img: ImageBuffer<Luma<u8>, _> =
                ImageBuffer::from_raw(width, height, data.to_vec())
                    .ok_or_else(|| Error::image("failed to create image buffer"))?;
            img.save(path)
                .map_err(|e| Error::image_with_source("failed to save PNG", e))?;
        }
        fontdf::DistanceFieldFormat::Msdf => {
            let img: ImageBuffer<Rgb<u8>, _> = ImageBuffer::from_raw(width, height, data.to_vec())
                .ok_or_else(|| Error::image("failed to create image buffer"))?;
            img.save(path)
                .map_err(|e| Error::image_with_source("failed to save PNG", e))?;
        }
        fontdf::DistanceFieldFormat::Mtsdf => {
            let img: ImageBuffer<Rgba<u8>, _> = ImageBuffer::from_raw(width, height, data.to_vec())
                .ok_or_else(|| Error::image("failed to create image buffer"))?;
            img.save(path)
                .map_err(|e| Error::image_with_source("failed to save PNG", e))?;
        }
    }

    Ok(())
}


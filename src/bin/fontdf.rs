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
use std::io::Write;
use std::process::ExitCode;

use fontdf::atlas::{AtlasRegion, SimpleAtlas};
use fontdf::cli::Args;
use fontdf::core::{MsdfConfig, MsdfGenerator};
use fontdf::error::{Error, Result};
use fontdf::ttf_parser_bridge::TtfShape;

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

    // Track glyph metadata
    let mut glyph_metadata: Vec<GlyphInfo> = Vec::new();
    let mut skipped = 0;

    // Generate each glyph
    for c in &chars {
        // Skip whitespace characters that have no outline
        if c.is_whitespace() && *c != ' ' {
            continue;
        }

        // Get glyph shape
        let ttf_shape = match TtfShape::from_char(&face, *c) {
            Some(s) => s,
            None => {
                // Space and other characters without outlines
                if *c == ' ' {
                    // Record space with advance but no region
                    let advance = face
                        .glyph_index(*c)
                        .and_then(|id| face.glyph_hor_advance(id))
                        .unwrap_or(0);
                    let advance_scaled =
                        (advance as f32 / face.units_per_em() as f32) * args.size as f32;

                    glyph_metadata.push(GlyphInfo {
                        character: *c,
                        region: None,
                        advance: advance_scaled,
                        bearing_x: 0.0,
                        bearing_y: 0.0,
                    });
                }
                continue;
            }
        };

        // Get metrics
        let glyph_id = face.glyph_index(*c).unwrap();
        let advance = face.glyph_hor_advance(glyph_id).unwrap_or(0);
        let bearing_x = face.glyph_hor_side_bearing(glyph_id).unwrap_or(0);
        let bbox = face.glyph_bounding_box(glyph_id);

        let scale = args.size as f32 / face.units_per_em() as f32;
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
        let bitmap = generator.generate(&mut shape, &config);

        // Allocate region in atlas
        let region = match atlas.allocate(args.size, args.size) {
            Ok(r) => r,
            Err(_) => {
                skipped += 1;
                continue;
            }
        };

        // Insert into atlas
        atlas.insert(&region, bitmap.data())?;

        // Record metadata
        glyph_metadata.push(GlyphInfo {
            character: *c,
            region: Some(region),
            advance: advance_scaled,
            bearing_x: bearing_x_scaled,
            bearing_y: bearing_y_scaled,
        });
    }

    if skipped > 0 {
        eprintln!(
            "Warning: {} glyphs skipped (atlas full). Consider increasing atlas size.",
            skipped
        );
    }

    eprintln!(
        "Generated {} glyphs, saving to '{}'",
        glyph_metadata.len(),
        args.output.display()
    );

    // Save atlas image
    save_atlas_png(&atlas, &args.output, format)?;

    // Save metadata if requested
    if let Some(metadata_path) = &args.metadata {
        let metadata = AtlasMetadata {
            atlas_width: args.width,
            atlas_height: args.height,
            glyph_size: args.size,
            range: args.range,
            format: args.format.clone(),
            glyphs: glyph_metadata,
        };
        save_metadata(&metadata, metadata_path)?;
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

/// Glyph information for metadata output.
#[derive(Debug)]
struct GlyphInfo {
    character: char,
    region: Option<AtlasRegion>,
    advance: f32,
    bearing_x: f32,
    bearing_y: f32,
}

/// Atlas metadata for JSON output.
#[derive(Debug)]
struct AtlasMetadata {
    atlas_width: u32,
    atlas_height: u32,
    glyph_size: u32,
    range: f32,
    format: String,
    glyphs: Vec<GlyphInfo>,
}

/// Save metadata as JSON (Bevy-compatible format).
fn save_metadata(metadata: &AtlasMetadata, path: &std::path::Path) -> Result<()> {
    let mut file =
        fs::File::create(path).map_err(|e| Error::output_write(path.to_path_buf(), e))?;

    // Write JSON manually to avoid serde dependency
    writeln!(file, "{{").map_err(|e| Error::output_write(path.to_path_buf(), e))?;
    writeln!(file, "  \"atlas_width\": {},", metadata.atlas_width)
        .map_err(|e| Error::output_write(path.to_path_buf(), e))?;
    writeln!(file, "  \"atlas_height\": {},", metadata.atlas_height)
        .map_err(|e| Error::output_write(path.to_path_buf(), e))?;
    writeln!(file, "  \"glyph_size\": {},", metadata.glyph_size)
        .map_err(|e| Error::output_write(path.to_path_buf(), e))?;
    writeln!(file, "  \"range\": {},", metadata.range)
        .map_err(|e| Error::output_write(path.to_path_buf(), e))?;
    writeln!(file, "  \"format\": \"{}\",", metadata.format)
        .map_err(|e| Error::output_write(path.to_path_buf(), e))?;
    writeln!(file, "  \"glyphs\": [").map_err(|e| Error::output_write(path.to_path_buf(), e))?;

    for (i, glyph) in metadata.glyphs.iter().enumerate() {
        let comma = if i < metadata.glyphs.len() - 1 {
            ","
        } else {
            ""
        };

        // Escape special characters in JSON
        let char_str = match glyph.character {
            '"' => "\\\"".to_string(),
            '\\' => "\\\\".to_string(),
            '\n' => "\\n".to_string(),
            '\r' => "\\r".to_string(),
            '\t' => "\\t".to_string(),
            c if c.is_control() => format!("\\u{:04x}", c as u32),
            c => c.to_string(),
        };

        if let Some(ref region) = glyph.region {
            let uvs = region.uvs(metadata.atlas_width, metadata.atlas_height);
            writeln!(
                file,
                "    {{ \"char\": \"{}\", \"x\": {}, \"y\": {}, \"width\": {}, \"height\": {}, \"uv\": [{}, {}, {}, {}], \"advance\": {:.2}, \"bearing_x\": {:.2}, \"bearing_y\": {:.2} }}{}",
                char_str,
                region.x,
                region.y,
                region.width,
                region.height,
                uvs[0],
                uvs[1],
                uvs[2],
                uvs[3],
                glyph.advance,
                glyph.bearing_x,
                glyph.bearing_y,
                comma
            )
            .map_err(|e| Error::output_write(path.to_path_buf(), e))?;
        } else {
            // Space or other characters without visual representation
            writeln!(
                file,
                "    {{ \"char\": \"{}\", \"advance\": {:.2} }}{}",
                char_str, glyph.advance, comma
            )
            .map_err(|e| Error::output_write(path.to_path_buf(), e))?;
        }
    }

    writeln!(file, "  ]").map_err(|e| Error::output_write(path.to_path_buf(), e))?;
    writeln!(file, "}}").map_err(|e| Error::output_write(path.to_path_buf(), e))?;

    Ok(())
}

//! Text rendering workflow example.
//!
//! This example demonstrates the complete workflow for text rendering with fontdf:
//! 1. Generate a font atlas with metadata
//! 2. Load the atlas metadata
//! 3. Calculate glyph positions for rendering text
//!
//! Run with:
//! ```bash
//! cargo run --example text_rendering --features "ttf-parser image atlas serde"
//! ```

use std::fs;

use fontdf::DistanceFieldFormat;
use fontdf::atlas::{AtlasMetadata, Charset, FontAtlasGenerator, PackedGlyph};
use fontdf::ttf_parser_bridge::TtfFontSource;

/// Represents a positioned glyph ready for rendering.
#[derive(Debug)]
struct GlyphInstance {
    /// The character this came from, so the printout below can label it. A real
    /// renderer does not need it -- and could not always supply it, since a
    /// shaped glyph may come from several characters or none.
    c: char,
    /// Screen X position (left edge of glyph quad)
    x: f32,
    /// Screen Y position (bottom edge of glyph quad)
    y: f32,
    /// Width in screen units
    width: f32,
    /// Height in screen units
    height: f32,
    /// UV coordinates [u0, v0, u1, v1]
    uv: [f32; 4],
    /// Atlas page index
    page: u32,
}

/// Simple text layout engine using atlas metadata.
struct TextLayout<'a> {
    metadata: &'a AtlasMetadata,
    atlas_width: u32,
    atlas_height: u32,
}

impl<'a> TextLayout<'a> {
    fn new(metadata: &'a AtlasMetadata) -> Self {
        // Get atlas dimensions from first page
        let (atlas_width, atlas_height) = if let Some(page) = metadata.atlas.pages.first() {
            (page.width, page.height)
        } else {
            (1, 1)
        };

        Self {
            metadata,
            atlas_width,
            atlas_height,
        }
    }

    /// Layout text and return glyph instances for rendering.
    fn layout(&self, text: &str, font_size: f32, x: f32, baseline_y: f32) -> Vec<GlyphInstance> {
        let mut instances = Vec::new();
        let mut pen_x = x;

        // One glyph per character, which is all this example claims to do. A
        // consumer with a shaper (rustybuzz, swash, parley) gets glyph ids and
        // positions from it and looks them up by `glyph_id` directly, skipping
        // both the character lookup and the kerning table below.
        let mut prev_glyph: Option<u16> = None;

        for c in text.chars() {
            // Look up glyph
            let Some(glyph) = self.find_glyph(c) else {
                // Unknown glyph, skip
                continue;
            };

            // Apply kerning
            if let Some(prev) = prev_glyph {
                if let Some(kern) = self.find_kerning(prev, glyph.glyph_id) {
                    pen_x += kern * font_size;
                }
            }

            // Calculate screen position from plane_bounds
            // plane_bounds are in em units, multiply by font_size for screen units
            let glyph_x = pen_x + glyph.plane_bounds.left * font_size;
            let glyph_y = baseline_y + glyph.plane_bounds.bottom * font_size;
            let glyph_w = glyph.plane_bounds.width() * font_size;
            let glyph_h = glyph.plane_bounds.height() * font_size;

            // Calculate UV coordinates from atlas_bounds
            let uv = glyph.atlas_bounds.uv(self.atlas_width, self.atlas_height);

            // Only add instance if glyph has visual content
            if glyph_w > 0.0 && glyph_h > 0.0 {
                instances.push(GlyphInstance {
                    c,
                    x: glyph_x,
                    y: glyph_y,
                    width: glyph_w,
                    height: glyph_h,
                    uv,
                    page: glyph.page,
                });
            }

            // Advance pen position
            pen_x += glyph.advance * font_size;
            prev_glyph = Some(glyph.glyph_id);
        }

        instances
    }

    fn find_glyph(&self, c: char) -> Option<&PackedGlyph> {
        self.metadata.glyphs.iter().find(|g| g.covers_char(c))
    }

    fn find_kerning(&self, first: u16, second: u16) -> Option<f32> {
        self.metadata
            .kerning
            .iter()
            .find(|k| k.first == first && k.second == second)
            .map(|k| k.advance)
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // ========================================
    // Step 1: Generate font atlas
    // ========================================

    let font_path = "tests/fonts/JetBrainsMono-Regular.ttf";
    let font_data = fs::read(font_path).map_err(|_| {
        "Font not found. Run: curl -L -o tests/fonts/JetBrainsMono-Regular.ttf https://github.com/JetBrains/JetBrainsMono/raw/master/fonts/ttf/JetBrainsMono-Regular.ttf"
    })?;

    let face = ttf_parser::Face::parse(&font_data, 0)?;
    let font_source = TtfFontSource::new(&face);

    println!("Generating font atlas...");

    let mut atlas = FontAtlasGenerator::new()
        .with_format(DistanceFieldFormat::Msdf)
        .with_em_size(48.0)
        .with_range(4.0)
        .with_max_size(512, 512)
        .with_kerning(true)
        .generate(&font_source, Charset::Ascii)?;

    // Save atlas
    fs::create_dir_all("output")?;
    atlas.save("output/text_render_atlas")?;
    println!("Atlas saved to output/text_render_atlas.json");

    // ========================================
    // Step 2: Load metadata and layout text
    // ========================================

    // In a real application, you'd load the JSON:
    // let json = fs::read_to_string("output/text_render_atlas.json")?;
    // let metadata: AtlasMetadata = serde_json::from_str(&json)?;

    // For this example, we use the in-memory metadata
    let metadata = atlas.metadata();
    let layout = TextLayout::new(metadata);

    // ========================================
    // Step 3: Layout text for rendering
    // ========================================

    let text = "Hello, fontdf!";
    let font_size = 32.0; // 32 pixel font
    let x = 10.0;
    let baseline_y = 100.0;

    let instances = layout.layout(text, font_size, x, baseline_y);

    println!("\nText: \"{}\"\n", text);
    println!("Font size: {}px", font_size);
    println!("Starting position: ({}, {})", x, baseline_y);
    println!("Generated {} glyph instances:\n", instances.len());

    // Label each instance with the character it came from, which the instance
    // carries: indexing the text by instance number instead drifts as soon as a
    // character produces no quad, and the space in this string is one.
    for inst in &instances {
        println!(
            "  '{}': pos=({:.1}, {:.1}) size=({:.1}x{:.1}) uv=[{:.3}, {:.3}, {:.3}, {:.3}] page={}",
            inst.c,
            inst.x,
            inst.y,
            inst.width,
            inst.height,
            inst.uv[0],
            inst.uv[1],
            inst.uv[2],
            inst.uv[3],
            inst.page
        );
    }

    // ========================================
    // Rendering in your engine
    // ========================================

    println!("\n=== How to render ===\n");
    println!("In your rendering code (WGPU, OpenGL, etc.):");
    println!();
    println!("1. Load atlas texture(s) from output/text_render_atlas_0.png");
    println!("2. For each glyph instance:");
    println!("   - Create a quad with vertices at (x, y) to (x+width, y+height)");
    println!("   - Assign UV coordinates from the instance");
    println!("   - Use MSDF shader to render with anti-aliasing");
    println!();
    println!("Example WGSL shader fragment:");
    println!("```wgsl");
    println!("fn median(r: f32, g: f32, b: f32) -> f32 {{");
    println!("    return max(min(r, g), min(max(r, g), b));");
    println!("}}");
    println!();
    println!("@fragment");
    println!("fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {{");
    println!("    let msdf = textureSample(atlas_texture, atlas_sampler, in.uv).rgb;");
    println!("    let sd = median(msdf.r, msdf.g, msdf.b);");
    println!("    let screen_px_range = 4.0 * (font_size / em_size);");
    println!("    let screen_px_dist = screen_px_range * (sd - 0.5);");
    println!("    let alpha = clamp(screen_px_dist + 0.5, 0.0, 1.0);");
    println!("    return vec4(text_color.rgb, text_color.a * alpha);");
    println!("}}");
    println!("```");

    Ok(())
}

//! Multi-page atlas example for large character sets.
//!
//! This example demonstrates generating multi-page atlases for large character
//! sets like CJK (Chinese, Japanese, Korean) that don't fit in a single texture.
//!
//! Run with:
//! ```bash
//! cargo run --example multi_page_atlas --features "ttf-parser image atlas serde"
//! ```
//!
//! Note: Requires a CJK font. The example uses Noto Sans JP if available.

use std::fs;

use fontdf::DistanceFieldFormat;
use fontdf::atlas::{Charset, FontAtlasGenerator};
use fontdf::packing::Packing;
use fontdf::ttf_parser_bridge::TtfFontSource;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Try to load a CJK font
    let font_paths = [
        "tests/fonts/NotoSansJP-Regular.ttf",
        "/System/Library/Fonts/ヒラギノ角ゴシック W4.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        "C:\\Windows\\Fonts\\msyh.ttc",
    ];

    let font_data = font_paths.iter().find_map(|path| fs::read(path).ok());

    let Some(font_data) = font_data else {
        println!("No CJK font found. Creating a demo with ASCII + Latin-1 instead.");
        println!("For CJK support, download a font like Noto Sans JP:");
        println!("  curl -L -o tests/fonts/NotoSansJP-Regular.ttf \\");
        println!(
            "    https://github.com/googlefonts/noto-cjk/raw/main/Sans/OTF/Japanese/NotoSansJP-Regular.otf"
        );
        println!();

        return demo_with_ascii();
    };

    let face = ttf_parser::Face::parse(&font_data, 0)?;
    let font_source = TtfFontSource::new(&face);

    // Define a CJK character range (common Hiragana + some Kanji)
    let charset = Charset::Ranges(vec![
        '\u{3040}'..='\u{309F}', // Hiragana
        '\u{30A0}'..='\u{30FF}', // Katakana
        '\u{4E00}'..='\u{4E4F}', // First 80 CJK Unified Ideographs (for demo)
    ]);

    let char_count = charset.chars().len();
    println!(
        "Generating multi-page atlas for {} characters...",
        char_count
    );
    println!("  - Hiragana: U+3040-U+309F");
    println!("  - Katakana: U+30A0-U+30FF");
    println!("  - CJK sample: U+4E00-U+4E4F");
    println!();

    // Use a smaller page size to force multiple pages
    let mut atlas = FontAtlasGenerator::new()
        .with_format(DistanceFieldFormat::Mtsdf)
        .with_em_size(48.0)
        .with_range(4.0)
        .with_packing(Packing::MaxRects) // Better packing for many glyphs
        .with_max_size(512, 512) // Small pages to demonstrate multi-page
        .with_padding(1)
        .with_kerning(false) // CJK typically doesn't use kerning
        .generate(&font_source, charset)?;

    let metadata = atlas.metadata();
    println!("Results:");
    println!("  Generated {} glyphs", metadata.glyphs.len());
    println!("  Atlas pages: {}", atlas.page_count());
    println!();

    // Show page breakdown
    for (i, page) in metadata.atlas.pages.iter().enumerate() {
        let glyphs_on_page = metadata
            .glyphs
            .iter()
            .filter(|g| u64::from(g.page) == i as u64)
            .count();
        println!(
            "  Page {}: {}x{} ({} glyphs)",
            i, page.width, page.height, glyphs_on_page
        );
    }

    // Save atlas
    fs::create_dir_all("output")?;
    atlas.save("output/multi_page_atlas")?;

    println!();
    println!("Saved to:");
    println!("  - output/multi_page_atlas.json");
    for i in 0..atlas.page_count() {
        println!("  - output/multi_page_atlas_{}.png", i);
    }

    // Show rendering info
    println!();
    println!("=== Multi-page rendering ===");
    println!();
    println!("When rendering with multiple atlas pages:");
    println!("1. Load all page textures into a texture array or separate samplers");
    println!("2. Each glyph has a 'page' field indicating which texture to sample");
    println!("3. Use the page index to select the correct texture in your shader");
    println!();
    println!("Example texture array approach (WGSL):");
    println!("```wgsl");
    println!("@group(0) @binding(0) var atlas_textures: texture_2d_array<f32>;");
    println!();
    println!("@fragment");
    println!("fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {{");
    println!("    let msdf = textureSample(atlas_textures, sampler, in.uv, in.page).rgb;");
    println!("    // ... rest of MSDF shader");
    println!("}}");
    println!("```");

    Ok(())
}

/// Demo with ASCII + Latin-1 when no CJK font is available.
fn demo_with_ascii() -> Result<(), Box<dyn std::error::Error>> {
    let font_path = "tests/fonts/JetBrainsMono-Regular.ttf";
    let font_data = fs::read(font_path).map_err(|_| {
        "JetBrains Mono font not found. Run: curl -L -o tests/fonts/JetBrainsMono-Regular.ttf https://github.com/JetBrains/JetBrainsMono/raw/master/fonts/ttf/JetBrainsMono-Regular.ttf"
    })?;

    let face = ttf_parser::Face::parse(&font_data, 0)?;
    let font_source = TtfFontSource::new(&face);

    // Use Latin-1 charset with small pages to create multiple pages.
    // 191 characters resolve to fewer glyphs in most fonts: space and no-break
    // space share one, as do hyphen and soft hyphen, and the atlas is keyed by
    // glyph, so each pair is packed once.
    let charset = Charset::Latin1;
    let char_count = charset.chars().len();

    println!(
        "Generating multi-page atlas with {} Latin-1 characters...",
        char_count
    );
    println!();

    // Use very small page size to force multiple pages
    let mut atlas = FontAtlasGenerator::new()
        .with_format(DistanceFieldFormat::Msdf)
        .with_em_size(48.0)
        .with_range(4.0)
        .with_packing(Packing::Skyline)
        .with_max_size(256, 256) // Very small to force multiple pages
        .with_padding(1)
        .with_kerning(true)
        .generate(&font_source, charset)?;

    let metadata = atlas.metadata();
    println!("Results:");
    println!("  Generated {} glyphs", metadata.glyphs.len());
    println!("  Atlas pages: {}", atlas.page_count());
    println!("  Kerning pairs: {}", metadata.kerning.len());
    println!();

    // Save atlas
    fs::create_dir_all("output")?;
    atlas.save("output/multi_page_demo")?;

    println!(
        "Saved to output/multi_page_demo.json and {} image(s)",
        atlas.page_count()
    );

    Ok(())
}

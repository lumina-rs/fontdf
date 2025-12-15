//! Integration tests for fontdf with real font files.
//!
//! These tests require the following features:
//! - ttf-parser
//! - atlas
//! - serde (for JSON tests)
//! - swash (for swash tests)
//!
//! Run with: cargo test --all-features --test integration

#![cfg(all(feature = "ttf-parser", feature = "atlas"))]

use fontdf::atlas::{AtlasDataBuilder, GlyphData, SimpleAtlas};
use fontdf::core::{DistanceFieldFormat, MsdfConfig, MsdfGenerator};
use fontdf::metrics::FontMetrics;
use fontdf::ttf_parser_bridge::{FontFace, TtfShape};
use ttf_parser::{Face, GlyphId};

const JETBRAINS_MONO: &[u8] = include_bytes!("fonts/JetBrainsMono-Regular.ttf");
const SOURCE_SANS: &[u8] = include_bytes!("fonts/SourceSans3-Regular.otf");
const SOURCE_CODE_PRO: &[u8] = include_bytes!("fonts/SourceCodePro-Regular.otf");

#[test]
fn test_font_metrics_from_ttf_parser() {
    let face = Face::parse(JETBRAINS_MONO, 0).expect("failed to parse JetBrains Mono");
    let font_face = FontFace::new(&face);
    let metrics = font_face.metrics();

    assert_eq!(metrics.units_per_em, 1000);
    assert_eq!(metrics.ascender, 1020);
    assert_eq!(metrics.descender, -300);
    assert!(metrics.cap_height.is_some());
    assert!(metrics.x_height.is_some());
}

#[test]
fn test_font_metrics_scaling() {
    let face = Face::parse(JETBRAINS_MONO, 0).expect("failed to parse JetBrains Mono");
    let font_face = FontFace::new(&face);
    let metrics = font_face.metrics();

    let scaled = metrics.scaled(48.0);

    // Scale factor: 48 / 1000 = 0.048
    let expected_ascender = 1020.0 * 0.048;
    assert!((scaled.ascender - expected_ascender).abs() < 0.001);

    let expected_descender = -300.0 * 0.048;
    assert!((scaled.descender - expected_descender).abs() < 0.001);
}

#[test]
fn test_kerning_proportional_font() {
    let face = Face::parse(SOURCE_SANS, 0).expect("failed to parse Source Sans");
    let font_face = FontFace::new(&face);

    // Test A-V kerning (common kerning pair)
    let kern_av = font_face.kerning_for_chars('A', 'V');
    // Source Sans should have AV kerning
    assert!(
        kern_av.is_some(),
        "Source Sans should have kerning for A-V pair"
    );
    let kern_value = kern_av.unwrap();
    // Kerning should be negative (letters move closer together)
    assert!(kern_value < 0, "A-V kerning should be negative");

    // Test T-o kerning (common kerning pair)
    let kern_to = font_face.kerning_for_chars('T', 'o');
    assert!(
        kern_to.is_some(),
        "Source Sans should have kerning for T-o pair"
    );
}

#[test]
fn test_no_kerning_monospace_font() {
    let face = Face::parse(JETBRAINS_MONO, 0).expect("failed to parse JetBrains Mono");
    let font_face = FontFace::new(&face);

    // Monospace fonts should not have kerning
    let kern_av = font_face.kerning_for_chars('A', 'V');
    assert!(
        kern_av.is_none(),
        "Monospace font should not have kerning"
    );
}

#[test]
fn test_kerning_pairs_extraction() {
    let face = Face::parse(SOURCE_SANS, 0).expect("failed to parse Source Sans");
    let font_face = FontFace::new(&face);

    // Get glyph IDs for ASCII letters
    let glyph_ids: Vec<GlyphId> = "AVWT".chars()
        .filter_map(|c| face.glyph_index(c))
        .collect();

    let pairs = font_face.kerning_pairs_for(&glyph_ids);

    // Source Sans should have multiple kerning pairs for these letters
    assert!(!pairs.is_empty(), "Should find kerning pairs for A, V, W, T");

    // Verify no duplicate pairs
    let mut seen = std::collections::HashSet::new();
    for pair in &pairs {
        let key = (pair.left, pair.right);
        assert!(seen.insert(key), "Duplicate kerning pair found: {:?}", key);
    }
}

#[test]
fn test_glyph_shape_extraction() {
    let face = Face::parse(JETBRAINS_MONO, 0).expect("failed to parse JetBrains Mono");

    let shape = TtfShape::from_char(&face, 'A').expect("glyph A should exist");

    // Shape should have contours
    assert!(!shape.contours().is_empty(), "Glyph A should have contours");

    // Should have advance width
    assert!(shape.advance_width() > 0, "Glyph should have advance width");
}

#[test]
fn test_space_glyph_no_shape() {
    let face = Face::parse(JETBRAINS_MONO, 0).expect("failed to parse JetBrains Mono");

    // Space character has no outline
    let shape = TtfShape::from_char(&face, ' ');
    assert!(
        shape.is_none(),
        "Space character should have no outline/shape"
    );

    // But it should have a glyph ID and advance
    let glyph_id = face.glyph_index(' ').expect("space should have glyph ID");
    let advance = face.glyph_hor_advance(glyph_id);
    assert!(advance.is_some(), "Space should have advance width");
}

#[test]
fn test_msdf_generation() {
    let face = Face::parse(JETBRAINS_MONO, 0).expect("failed to parse JetBrains Mono");
    let glyph_id = face.glyph_index('A').expect("glyph A should exist");
    let ttf_shape = TtfShape::from_glyph(&face, glyph_id).expect("should get shape");

    let mut shape = ttf_shape.into_shape_scaled(48.0);
    let generator = MsdfGenerator::new();
    let config = MsdfConfig::new(48, 48)
        .with_range(4.0)
        .with_format(DistanceFieldFormat::Msdf);

    let result = generator.generate(&mut shape, &config);

    // MSDF should have 3 channels
    assert_eq!(result.bitmap.channels(), 3);
    assert_eq!(result.bitmap.width(), 48);
    assert_eq!(result.bitmap.height(), 48);

    // Verify transform metadata is populated
    assert!(result.scale > 0.0, "Scale should be positive");

    // Data should be non-zero (not all black)
    let data = result.bitmap.data();
    let has_nonzero = data.iter().any(|&b| b != 0 && b != 128);
    assert!(has_nonzero, "MSDF data should have non-zero values");
}

#[test]
fn test_atlas_builder() {
    let face = Face::parse(JETBRAINS_MONO, 0).expect("failed to parse JetBrains Mono");
    let font_face = FontFace::new(&face);
    let font_metrics = font_face.metrics();

    let glyph_data = GlyphData {
        codepoint: 'A' as u32,
        character: "A".to_string(),
        glyph_id: face.glyph_index('A').unwrap().0,
        region: None,
        advance: 28.8,
        bearing_x: 2.4,
        bearing_y: 35.04,
    };

    let atlas_data = AtlasDataBuilder::new(512, 512, 48, 4.0, "msdf")
        .font_metrics(font_metrics)
        .add_glyph(glyph_data)
        .build();

    assert_eq!(atlas_data.width, 512);
    assert_eq!(atlas_data.height, 512);
    assert_eq!(atlas_data.glyph_size, 48);
    assert_eq!(atlas_data.format, "msdf");
    assert_eq!(atlas_data.glyphs.len(), 1);
    assert!(atlas_data.kerning.is_empty());
}

#[test]
fn test_atlas_builder_with_kerning() {
    let face = Face::parse(SOURCE_SANS, 0).expect("failed to parse Source Sans");
    let font_face = FontFace::new(&face);
    let font_metrics = font_face.metrics();

    // Get glyph IDs for A and V
    let glyph_ids: Vec<GlyphId> = "AV".chars()
        .filter_map(|c| face.glyph_index(c))
        .collect();

    let kerning_pairs = font_face.kerning_pairs_for(&glyph_ids);

    let atlas_data = AtlasDataBuilder::new(512, 512, 48, 4.0, "msdf")
        .font_metrics(font_metrics)
        .kerning(kerning_pairs)
        .build();

    // Source Sans should have AV kerning
    assert!(!atlas_data.kerning.is_empty(), "Should have kerning pairs");
}

#[cfg(feature = "serde")]
#[test]
fn test_atlas_data_json_roundtrip() {
    let face = Face::parse(JETBRAINS_MONO, 0).expect("failed to parse JetBrains Mono");
    let font_face = FontFace::new(&face);
    let font_metrics = font_face.metrics();

    let glyph_data = GlyphData {
        codepoint: 'A' as u32,
        character: "A".to_string(),
        glyph_id: face.glyph_index('A').unwrap().0,
        region: Some(fontdf::atlas::AtlasRegionData {
            x: 2,
            y: 2,
            width: 48,
            height: 48,
            uv: [0.004, 0.004, 0.098, 0.098],
        }),
        advance: 28.8,
        bearing_x: 2.4,
        bearing_y: 35.04,
    };

    let atlas_data = AtlasDataBuilder::new(512, 512, 48, 4.0, "msdf")
        .font_metrics(font_metrics)
        .add_glyph(glyph_data)
        .build();

    // Serialize to JSON
    let json = atlas_data.to_json_pretty().expect("serialization failed");

    // Deserialize back
    let parsed: fontdf::atlas::AtlasData =
        serde_json::from_str(&json).expect("deserialization failed");

    assert_eq!(atlas_data.width, parsed.width);
    assert_eq!(atlas_data.height, parsed.height);
    assert_eq!(atlas_data.glyphs.len(), parsed.glyphs.len());
    assert_eq!(atlas_data.font_metrics, parsed.font_metrics);
}

#[cfg(feature = "serde")]
#[test]
fn test_kerning_pairs_json_format() {
    let face = Face::parse(SOURCE_SANS, 0).expect("failed to parse Source Sans");
    let font_face = FontFace::new(&face);
    let font_metrics = font_face.metrics();

    let glyph_ids: Vec<GlyphId> = "AV".chars()
        .filter_map(|c| face.glyph_index(c))
        .collect();
    let kerning_pairs = font_face.kerning_pairs_for(&glyph_ids);

    let atlas_data = AtlasDataBuilder::new(512, 512, 48, 4.0, "msdf")
        .font_metrics(font_metrics)
        .kerning(kerning_pairs.clone())
        .build();

    let json = atlas_data.to_json_pretty().expect("serialization failed");

    // JSON should contain kerning array
    assert!(json.contains("\"kerning\""), "JSON should contain kerning key");

    // Deserialize and verify
    let parsed: fontdf::atlas::AtlasData =
        serde_json::from_str(&json).expect("deserialization failed");

    assert_eq!(kerning_pairs.len(), parsed.kerning.len());
}

#[test]
fn test_full_atlas_generation_pipeline() {
    let face = Face::parse(JETBRAINS_MONO, 0).expect("failed to parse JetBrains Mono");
    let font_face = FontFace::new(&face);
    let font_metrics = font_face.metrics();

    let generator = MsdfGenerator::new();
    let mut atlas = SimpleAtlas::new(256, 256, 3, 2);
    let mut glyphs = Vec::new();

    let scale = 48.0 / face.units_per_em() as f32;

    for c in "ABC".chars() {
        let glyph_id = face.glyph_index(c).expect("glyph should exist");
        let ttf_shape = TtfShape::from_glyph(&face, glyph_id).expect("shape should exist");

        let advance = face.glyph_hor_advance(glyph_id).unwrap_or(0);
        let bearing_x = face.glyph_hor_side_bearing(glyph_id).unwrap_or(0);
        let bbox = face.glyph_bounding_box(glyph_id);

        let mut shape = ttf_shape.into_shape_scaled(48.0);
        let config = MsdfConfig::new(48, 48)
            .with_range(4.0)
            .with_format(DistanceFieldFormat::Msdf);

        let result = generator.generate(&mut shape, &config);
        let region = atlas.allocate(48, 48).expect("atlas should have space");
        atlas.insert(&region, result.bitmap.data()).expect("insert should work");

        glyphs.push(GlyphData {
            codepoint: c as u32,
            character: c.to_string(),
            glyph_id: glyph_id.0,
            region: Some(region.to_data(256, 256)),
            advance: advance as f32 * scale,
            bearing_x: bearing_x as f32 * scale,
            bearing_y: bbox.map(|b| b.y_max as f32 * scale).unwrap_or(0.0),
        });
    }

    let atlas_data = AtlasDataBuilder::new(256, 256, 48, 4.0, "msdf")
        .font_metrics(font_metrics)
        .add_glyphs(glyphs)
        .build();

    assert_eq!(atlas_data.glyphs.len(), 3);
    assert_eq!(atlas_data.font_metrics.units_per_em, 1000);

    // Verify each glyph has a region
    for glyph in &atlas_data.glyphs {
        assert!(glyph.region.is_some(), "Each glyph should have a region");
    }
}

#[cfg(feature = "swash")]
#[test]
fn test_font_metrics_from_swash() {
    use swash::FontRef;

    let font = FontRef::from_index(JETBRAINS_MONO, 0).expect("failed to parse with swash");
    let metrics = FontMetrics::from_swash(&font);

    assert_eq!(metrics.units_per_em, 1000);
    assert!(metrics.ascender > 0, "ascender should be positive");
    // Descender should be negative (below baseline), matching ttf-parser convention
    assert!(metrics.descender < 0, "descender should be negative");

    // Verify values match ttf-parser for the same font
    let face = Face::parse(JETBRAINS_MONO, 0).expect("failed to parse with ttf-parser");
    let ttf_metrics = FontFace::new(&face).metrics();

    assert_eq!(metrics.units_per_em, ttf_metrics.units_per_em);
    assert_eq!(metrics.ascender, ttf_metrics.ascender);
    assert_eq!(metrics.descender, ttf_metrics.descender);
}

#[test]
fn test_cff_font_support() {
    // SourceCodePro is a CFF/OTF font
    let face = Face::parse(SOURCE_CODE_PRO, 0).expect("failed to parse Source Code Pro (CFF)");
    let font_face = FontFace::new(&face);
    let metrics = font_face.metrics();

    assert_eq!(metrics.units_per_em, 1000);
    assert!(metrics.ascender > 0);

    // Should be able to extract glyph shapes
    let shape = TtfShape::from_char(&face, 'A').expect("should extract glyph from CFF font");
    assert!(!shape.contours().is_empty());
}

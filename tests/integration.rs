//! Integration tests for fontdf with real font files.
//!
//! These tests require the following features:
//! - ttf-parser
//! - atlas
//! - serde (for JSON tests)
//! - swash (for swash tests)
//!
//! Run with: cargo test --all-features --test integration

// `test_fonts` is set by build.rs only when the git-ignored fixture fonts are
// present; see tests/fonts/README.md. Without it this file would fail to
// compile rather than simply not run.
#![cfg(all(feature = "ttf-parser", feature = "atlas", test_fonts))]
// Asserting by panic is what a test is for; the library's panic-free lints do not
// apply to the tests that exercise it.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use fontdf::atlas::{Charset, FontAtlasGenerator};
use fontdf::core::{DistanceFieldFormat, MsdfConfig, MsdfGenerator};
use fontdf::metrics::FontMetrics;
use fontdf::packing::Packing;
use fontdf::ttf_parser_bridge::{FontFace, TtfFontSource, TtfShape};
use ttf_parser::{Face, GlyphId};

const JETBRAINS_MONO: &[u8] = include_bytes!("fonts/JetBrainsMono-Regular.ttf");
const SOURCE_SANS: &[u8] = include_bytes!("fonts/SourceSans3-Regular.otf");
const SOURCE_CODE_PRO: &[u8] = include_bytes!("fonts/SourceCodePro-Regular.otf");

/// Bulk kerning extraction has to agree with asking about every pair, because
/// agreeing is the whole justification for skipping combinations: the pairs that
/// can reach the output are exactly those some subtable gives a non-zero value,
/// and each one is still decided by the same per-pair lookup.
///
/// Runs over every font in `tests/fonts`, so a font dropped in there is covered
/// without touching this test — worth doing for a font with a `kern` table, which
/// none of the fetched ones have (see tests/fonts/README.md).
#[test]
fn test_bulk_kerning_matches_pairwise() {
    let mut fonts_checked = 0;
    let mut pairs_seen = 0;

    for entry in std::fs::read_dir("tests/fonts").expect("tests/fonts should be readable") {
        let path = entry.expect("readable directory entry").path();
        if !matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("ttf") | Some("otf")
        ) {
            continue;
        }

        let data = std::fs::read(&path).expect("font should be readable");
        let Ok(face) = Face::parse(&data, 0) else {
            continue;
        };
        let font = FontFace::new(&face);

        // The printable ASCII glyphs, where kerning actually lives, plus a stride
        // through the rest of the font so other coverage tables get a look in.
        // Kept small deliberately: the pairwise reference below is quadratic.
        let mut ids: Vec<GlyphId> = (' '..='~').filter_map(|c| face.glyph_index(c)).collect();
        ids.extend(
            (0..face.number_of_glyphs())
                .step_by(7)
                .take(40)
                .map(GlyphId),
        );
        ids.sort_unstable();
        ids.dedup();

        let bulk = font.kerning_pairs_for(&ids);

        let mut pairwise = Vec::new();
        for &left in &ids {
            for &right in &ids {
                if let Some(value) = font.kerning(left, right) {
                    if value != 0 {
                        pairwise.push(fontdf::metrics::KerningPair::new(left.0, right.0, value));
                    }
                }
            }
        }
        pairwise.sort_unstable_by_key(|p| (p.left, p.right));

        assert_eq!(
            bulk,
            pairwise,
            "bulk extraction disagreed with pairwise queries for {}",
            path.display()
        );

        fonts_checked += 1;
        pairs_seen += bulk.len();
    }

    assert!(fonts_checked > 0, "no fonts found in tests/fonts");
    assert!(
        pairs_seen > 0,
        "no font produced any kerning pair, so the comparison proved nothing"
    );
}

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
    assert!(kern_av.is_none(), "Monospace font should not have kerning");
}

#[test]
fn test_kerning_pairs_extraction() {
    let face = Face::parse(SOURCE_SANS, 0).expect("failed to parse Source Sans");
    let font_face = FontFace::new(&face);

    // Get glyph IDs for ASCII letters
    let glyph_ids: Vec<GlyphId> = "AVWT".chars().filter_map(|c| face.glyph_index(c)).collect();

    let pairs = font_face.kerning_pairs_for(&glyph_ids);

    // Source Sans should have multiple kerning pairs for these letters
    assert!(
        !pairs.is_empty(),
        "Should find kerning pairs for A, V, W, T"
    );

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
fn test_font_atlas_generator_basic() {
    let face = Face::parse(JETBRAINS_MONO, 0).expect("failed to parse JetBrains Mono");
    let font_source = TtfFontSource::new(&face);

    let atlas = FontAtlasGenerator::new()
        .with_format(DistanceFieldFormat::Msdf)
        .with_em_size(48.0)
        .with_range(4.0)
        .with_max_size(512, 512)
        .with_kerning(false)
        .generate(&font_source, Charset::Custom(vec!['A', 'B', 'C']))
        .expect("atlas generation should succeed");

    let metadata = atlas.metadata();

    // Should have 3 glyphs
    assert_eq!(metadata.glyphs.len(), 3, "Should have 3 glyphs");

    // Verify metadata structure
    assert_eq!(metadata.atlas.format, "msdf");
    assert!((metadata.atlas.em_size - 48.0).abs() < 0.001);
    assert!((metadata.atlas.sdf_range - 4.0).abs() < 0.001);

    // Should have at least one page
    assert!(!metadata.atlas.pages.is_empty());

    // Check glyph data
    let glyph_a = metadata.glyphs.iter().find(|g| g.codepoint == 'A' as u32);
    assert!(glyph_a.is_some(), "Glyph A should be present");
    let glyph_a = glyph_a.unwrap();
    assert!(glyph_a.advance > 0.0, "Advance should be positive");
}

#[test]
fn test_font_atlas_generator_with_kerning() {
    let face = Face::parse(SOURCE_SANS, 0).expect("failed to parse Source Sans");
    let font_source = TtfFontSource::new(&face);

    let atlas = FontAtlasGenerator::new()
        .with_format(DistanceFieldFormat::Msdf)
        .with_em_size(48.0)
        .with_kerning(true)
        .generate(&font_source, Charset::Custom(vec!['A', 'V', 'T', 'o']))
        .expect("atlas generation should succeed");

    let metadata = atlas.metadata();

    // Source Sans should have kerning pairs for these characters
    assert!(!metadata.kerning.is_empty(), "Should have kerning pairs");

    // Verify kerning data structure
    for pair in &metadata.kerning {
        assert!(pair.advance != 0.0, "Kerning advance should be non-zero");
    }
}

#[test]
fn test_font_atlas_generator_ascii() {
    let face = Face::parse(JETBRAINS_MONO, 0).expect("failed to parse JetBrains Mono");
    let font_source = TtfFontSource::new(&face);

    let atlas = FontAtlasGenerator::new()
        .with_format(DistanceFieldFormat::Msdf)
        .with_em_size(32.0)
        .with_max_size(512, 512)
        .generate(&font_source, Charset::Ascii)
        .expect("atlas generation should succeed");

    let metadata = atlas.metadata();

    // ASCII charset should produce 95 glyphs (space through ~)
    // But some may be missing if font doesn't support them
    assert!(metadata.glyphs.len() >= 90, "Should have most ASCII glyphs");

    // Verify space glyph exists but has zero-size bounds
    let space = metadata.glyphs.iter().find(|g| g.codepoint == ' ' as u32);
    assert!(space.is_some(), "Space glyph should be present");
    let space = space.unwrap();
    assert!(space.advance > 0.0, "Space should have advance");
}

#[test]
fn test_font_atlas_generator_maxrects() {
    let face = Face::parse(JETBRAINS_MONO, 0).expect("failed to parse JetBrains Mono");
    let font_source = TtfFontSource::new(&face);

    let atlas = FontAtlasGenerator::new()
        .with_format(DistanceFieldFormat::Msdf)
        .with_em_size(32.0)
        .with_packing(Packing::MaxRects)
        .with_max_size(256, 256)
        .generate(&font_source, Charset::Custom("ABCDEF".chars().collect()))
        .expect("atlas generation with MaxRects should succeed");

    let metadata = atlas.metadata();
    assert_eq!(metadata.glyphs.len(), 6);
}

#[test]
fn test_font_atlas_multi_page() {
    let face = Face::parse(JETBRAINS_MONO, 0).expect("failed to parse JetBrains Mono");
    let font_source = TtfFontSource::new(&face);

    // Use very small page size to force multiple pages
    let atlas = FontAtlasGenerator::new()
        .with_format(DistanceFieldFormat::Msdf)
        .with_em_size(48.0)
        .with_max_size(128, 128) // Very small to force overflow
        .with_padding(1)
        .generate(&font_source, Charset::Ascii)
        .expect("multi-page atlas generation should succeed");

    // Should have multiple pages
    assert!(
        atlas.page_count() > 1,
        "Should use multiple pages with small page size"
    );

    // All glyphs should have valid page indices
    let metadata = atlas.metadata();
    for glyph in &metadata.glyphs {
        assert!(
            u64::from(glyph.page) < atlas.page_count() as u64,
            "Page index should be valid"
        );
    }
}

/// Regression: `save` built each page's file name out of the whole base path and
/// then re-joined it to that path's directory, so `--output sub/atlas` tried to
/// write `sub/sub/atlas_0.png` and failed with "No such file or directory". An
/// absolute base hid it, because joining an absolute path discards the prefix.
#[cfg(all(feature = "serde", feature = "image"))]
#[test]
fn test_save_to_relative_subdirectory() {
    let face = Face::parse(JETBRAINS_MONO, 0).expect("failed to parse JetBrains Mono");
    let font_source = TtfFontSource::new(&face);

    let mut atlas = FontAtlasGenerator::new()
        .with_format(DistanceFieldFormat::Msdf)
        .with_em_size(48.0)
        .generate(&font_source, Charset::Custom(vec!['A', 'B', 'C']))
        .expect("atlas generation should succeed");

    // Cargo runs integration tests from the package root, so this stays inside
    // target/. It has to be a *relative* path with a directory component: that is
    // what the CLI passes through, and an absolute one papers over the bug.
    let dir = std::path::Path::new("target").join(format!("fontdf-save-{}", std::process::id()));
    let nested = dir.join("pages");
    std::fs::create_dir_all(&nested).expect("failed to create temp dir");

    atlas
        .save(nested.join("atlas"))
        .expect("saving to a relative subdirectory should succeed");
    assert!(nested.join("atlas.json").is_file(), "metadata not written");
    assert!(nested.join("atlas_0.png").is_file(), "page not written");

    // The metadata names the page relative to itself, so the pair can be moved.
    for page in &atlas.metadata().atlas.pages {
        assert_eq!(
            page.image,
            std::path::Path::new(&page.image)
                .file_name()
                .expect("page image should have a file name")
                .to_string_lossy(),
            "page image should be a bare file name"
        );
    }

    std::fs::remove_dir_all(&dir).ok();
}

#[cfg(feature = "serde")]
#[test]
fn test_atlas_metadata_json_roundtrip() {
    let face = Face::parse(JETBRAINS_MONO, 0).expect("failed to parse JetBrains Mono");
    let font_source = TtfFontSource::new(&face);

    let atlas = FontAtlasGenerator::new()
        .with_format(DistanceFieldFormat::Msdf)
        .with_em_size(48.0)
        .generate(&font_source, Charset::Custom(vec!['A', 'B', 'C']))
        .expect("atlas generation should succeed");

    let metadata = atlas.metadata();

    // Serialize to JSON
    let json = metadata.to_json_pretty().expect("serialization failed");

    // Deserialize back
    let parsed: fontdf::atlas::AtlasMetadata =
        serde_json::from_str(&json).expect("deserialization failed");

    assert_eq!(metadata.atlas.format, parsed.atlas.format);
    assert_eq!(metadata.glyphs.len(), parsed.glyphs.len());
    assert_eq!(metadata.metrics.ascender, parsed.metrics.ascender);
}

#[cfg(feature = "serde")]
#[test]
fn test_atlas_metadata_json_contains_kerning() {
    let face = Face::parse(SOURCE_SANS, 0).expect("failed to parse Source Sans");
    let font_source = TtfFontSource::new(&face);

    let atlas = FontAtlasGenerator::new()
        .with_format(DistanceFieldFormat::Msdf)
        .with_kerning(true)
        .generate(&font_source, Charset::Custom(vec!['A', 'V', 'W', 'T']))
        .expect("atlas generation should succeed");

    let metadata = atlas.metadata();
    let json = metadata.to_json_pretty().expect("serialization failed");

    // JSON should contain kerning array
    assert!(
        json.contains("\"kerning\""),
        "JSON should contain kerning key"
    );

    // Deserialize and verify
    let parsed: fontdf::atlas::AtlasMetadata =
        serde_json::from_str(&json).expect("deserialization failed");

    assert_eq!(metadata.kerning.len(), parsed.kerning.len());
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

#[test]
fn test_plane_bounds_values() {
    let face = Face::parse(JETBRAINS_MONO, 0).expect("failed to parse JetBrains Mono");
    let font_source = TtfFontSource::new(&face);

    let atlas = FontAtlasGenerator::new()
        .with_format(DistanceFieldFormat::Msdf)
        .with_em_size(48.0)
        .generate(&font_source, Charset::Custom(vec!['A']))
        .expect("atlas generation should succeed");

    let metadata = atlas.metadata();
    let glyph = metadata
        .glyphs
        .iter()
        .find(|g| g.codepoint == 'A' as u32)
        .unwrap();

    // Plane bounds should be in em units (roughly 0-1 range for most glyphs)
    let pb = &glyph.plane_bounds;
    assert!(pb.width() > 0.0, "Width should be positive");
    assert!(pb.height() > 0.0, "Height should be positive");
    assert!(pb.width() < 2.0, "Width should be reasonable in em units");
    assert!(pb.height() < 2.0, "Height should be reasonable in em units");
}

#[test]
fn test_atlas_bounds_values() {
    let face = Face::parse(JETBRAINS_MONO, 0).expect("failed to parse JetBrains Mono");
    let font_source = TtfFontSource::new(&face);

    let atlas = FontAtlasGenerator::new()
        .with_format(DistanceFieldFormat::Msdf)
        .with_em_size(48.0)
        .with_max_size(512, 512)
        .generate(&font_source, Charset::Custom(vec!['A']))
        .expect("atlas generation should succeed");

    let metadata = atlas.metadata();
    let glyph = metadata
        .glyphs
        .iter()
        .find(|g| g.codepoint == 'A' as u32)
        .unwrap();

    // Atlas bounds should be in pixels
    let ab = &glyph.atlas_bounds;
    assert!(ab.left >= 0.0, "Left should be non-negative");
    assert!(ab.bottom >= 0.0, "Bottom should be non-negative");
    assert!(ab.right > ab.left, "Right should be > left");
    assert!(ab.top > ab.bottom, "Top should be > bottom");
    assert!(ab.right <= 512.0, "Right should fit in atlas");
    assert!(ab.top <= 512.0, "Top should fit in atlas");
}

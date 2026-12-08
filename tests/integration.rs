//! Integration tests for fontdf with real font files.
//!
//! Run with: `cargo test --all-features --test integration`
//!
//! Test fonts are git-ignored; fetch them with `bash scripts/download-test-fonts.sh`.

// Asserting by panic is what a test is for; the library's panic-free lints do not
// apply to the tests that exercise it.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::path::Path;

use fontdf::atlas::{Charset, FontAtlasGenerator};
use fontdf::core::{DistanceFieldFormat, MsdfConfig, MsdfGenerator};
use fontdf::font::FontSource;
use fontdf::packing::Packing;
use fontdf::skrifa_bridge::{FontFace, SkrifaFontSource, SkrifaShape};
use skrifa::instance::{LocationRef, Size};
use skrifa::{FontRef, GlyphId, MetadataProvider};

const JETBRAINS_MONO_NAME: &str = "JetBrainsMono-Regular.ttf";
const SOURCE_SANS_NAME: &str = "SourceSans3-Regular.otf";
const SOURCE_CODE_PRO_NAME: &str = "SourceCodePro-Regular.otf";

/// Load a git-ignored test font from `tests/fonts/`.
///
/// Returns `None` when the font has not been downloaded locally (so a fresh
/// clone or crates.io tarball still passes `cargo test` without a build script).
/// In CI (`CI` env var set), a missing fixture panics loudly so the suite can
/// never silently pass empty.
fn load_fixture(name: &str) -> Option<Vec<u8>> {
    let path = Path::new("tests/fonts").join(name);
    match std::fs::read(&path) {
        Ok(bytes) => Some(bytes),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            if std::env::var_os("CI").is_some() {
                panic!(
                    "missing test fixture {} in CI; run `bash scripts/download-test-fonts.sh`",
                    path.display()
                );
            }
            eprintln!(
                "skipping test: {} not present (run `bash scripts/download-test-fonts.sh`)",
                path.display()
            );
            None
        }
        Err(err) => panic!("failed to read {}: {}", path.display(), err),
    }
}

macro_rules! fixture {
    ($name:expr) => {
        match load_fixture($name) {
            Some(bytes) => bytes,
            None => return,
        }
    };
}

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
    let _guard = fixture!(SOURCE_SANS_NAME);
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
        let Ok(font_ref) = FontRef::new(&data) else {
            continue;
        };
        let font = FontFace::new(&font_ref);
        let charmap = font_ref.charmap();
        let glyph_count = font_ref
            .metrics(Size::unscaled(), LocationRef::default())
            .glyph_count;

        // The printable ASCII glyphs, where kerning actually lives, plus a stride
        // through the rest of the font so other coverage tables get a look in.
        // Kept small deliberately: the pairwise reference below is quadratic.
        let mut ids: Vec<GlyphId> = (' '..='~').filter_map(|c| charmap.map(c)).collect();
        ids.extend((0..glyph_count).step_by(7).take(40).map(GlyphId::from));
        ids.sort_unstable();
        ids.dedup();

        let bulk = font.kerning_pairs_for(&ids);

        let mut pairwise = Vec::new();
        for &left in &ids {
            for &right in &ids {
                if let Some(value) = font.kerning(left, right) {
                    if value != 0 {
                        pairwise.push(fontdf::metrics::KerningPair::new(
                            u16::try_from(left.to_u32()).unwrap(),
                            u16::try_from(right.to_u32()).unwrap(),
                            value,
                        ));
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
fn test_font_metrics_from_skrifa() {
    let data = fixture!(JETBRAINS_MONO_NAME);
    let font_ref = FontRef::new(&data).expect("failed to parse JetBrains Mono");
    let font_face = FontFace::new(&font_ref);
    let metrics = font_face.metrics();

    assert_eq!(metrics.units_per_em, 1000);
    assert_eq!(metrics.ascender, 1020);
    assert_eq!(metrics.descender, -300);
    assert!(metrics.cap_height.is_some());
    assert!(metrics.x_height.is_some());
}

#[test]
fn test_font_metrics_scaling() {
    let data = fixture!(JETBRAINS_MONO_NAME);
    let font_ref = FontRef::new(&data).expect("failed to parse JetBrains Mono");
    let font_face = FontFace::new(&font_ref);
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
    let data = fixture!(SOURCE_SANS_NAME);
    let font_ref = FontRef::new(&data).expect("failed to parse Source Sans");
    let font_face = FontFace::new(&font_ref);

    // Test A-V kerning (common kerning pair)
    let kern_av = font_face.kerning_for_chars('A', 'V');
    assert!(
        kern_av.is_some(),
        "Source Sans should have kerning for A-V pair"
    );
    let kern_value = kern_av.unwrap();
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
    let data = fixture!(JETBRAINS_MONO_NAME);
    let font_ref = FontRef::new(&data).expect("failed to parse JetBrains Mono");
    let font_face = FontFace::new(&font_ref);

    let kern_av = font_face.kerning_for_chars('A', 'V');
    assert!(kern_av.is_none(), "Monospace font should not have kerning");
}

#[test]
fn test_kerning_pairs_extraction() {
    let data = fixture!(SOURCE_SANS_NAME);
    let font_ref = FontRef::new(&data).expect("failed to parse Source Sans");
    let font_face = FontFace::new(&font_ref);
    let charmap = font_ref.charmap();

    let glyph_ids: Vec<GlyphId> = "AVWT".chars().filter_map(|c| charmap.map(c)).collect();

    let pairs = font_face.kerning_pairs_for(&glyph_ids);

    assert!(
        !pairs.is_empty(),
        "Should find kerning pairs for A, V, W, T"
    );

    let mut seen = std::collections::HashSet::new();
    for pair in &pairs {
        let key = (pair.left, pair.right);
        assert!(seen.insert(key), "Duplicate kerning pair found: {:?}", key);
    }
}

#[test]
fn test_glyph_shape_extraction() {
    let data = fixture!(JETBRAINS_MONO_NAME);
    let font_ref = FontRef::new(&data).expect("failed to parse JetBrains Mono");

    let shape = SkrifaShape::from_char(&font_ref, 'A').expect("glyph A should exist");

    assert!(!shape.contours().is_empty(), "Glyph A should have contours");
    assert!(shape.advance_width() > 0, "Glyph should have advance width");
}

#[test]
fn test_space_glyph_no_shape() {
    let data = fixture!(JETBRAINS_MONO_NAME);
    let font_ref = FontRef::new(&data).expect("failed to parse JetBrains Mono");

    let shape = SkrifaShape::from_char(&font_ref, ' ');
    assert!(
        shape.is_none(),
        "Space character should have no outline/shape"
    );

    let source = SkrifaFontSource::new(&font_ref);
    let glyph_id = source.glyph_id(' ').expect("space should have glyph ID");
    assert!(source.bounds(glyph_id).is_none(), "space has no bounds");
    assert!(
        source.advance(glyph_id).is_some(),
        "Space should have advance width"
    );
}

#[test]
fn test_msdf_generation() {
    let data = fixture!(JETBRAINS_MONO_NAME);
    let font_ref = FontRef::new(&data).expect("failed to parse JetBrains Mono");
    let glyph_id = font_ref.charmap().map('A').expect("glyph A should exist");
    let glyph_shape = SkrifaShape::from_glyph(&font_ref, glyph_id).expect("should get shape");

    let mut shape = glyph_shape.into_shape_scaled(48.0);
    let generator = MsdfGenerator::new();
    let config = MsdfConfig::new(48, 48)
        .with_range(4.0)
        .with_format(DistanceFieldFormat::Msdf);

    let result = generator.generate(&mut shape, &config);

    assert_eq!(result.bitmap.channels(), 3);
    assert_eq!(result.bitmap.width(), 48);
    assert_eq!(result.bitmap.height(), 48);
    assert!(result.scale > 0.0, "Scale should be positive");

    let data = result.bitmap.data();
    let has_nonzero = data.iter().any(|&b| b != 0 && b != 128);
    assert!(has_nonzero, "MSDF data should have non-zero values");
}

#[test]
fn test_font_atlas_generator_basic() {
    let data = fixture!(JETBRAINS_MONO_NAME);
    let font_ref = FontRef::new(&data).expect("failed to parse JetBrains Mono");
    let font_source = SkrifaFontSource::new(&font_ref);

    let atlas = FontAtlasGenerator::new()
        .with_format(DistanceFieldFormat::Msdf)
        .with_em_size(48.0)
        .with_range(4.0)
        .with_max_size(512, 512)
        .with_kerning(false)
        .generate(&font_source, Charset::Custom(vec!['A', 'B', 'C']))
        .expect("atlas generation should succeed");

    let metadata = atlas.metadata();
    assert_eq!(metadata.glyphs.len(), 3, "Should have 3 glyphs");
    assert_eq!(metadata.atlas.format, "msdf");
    assert!((metadata.atlas.em_size - 48.0).abs() < 0.001);
    assert!((metadata.atlas.sdf_range - 4.0).abs() < 0.001);
    assert!(!metadata.atlas.pages.is_empty());

    let glyph_a = metadata
        .glyphs
        .iter()
        .find(|g| g.covers_char('A'))
        .expect("Glyph A should be present");
    assert!(glyph_a.advance > 0.0, "Advance should be positive");
}

#[test]
fn test_font_atlas_generator_with_kerning() {
    let data = fixture!(SOURCE_SANS_NAME);
    let font_ref = FontRef::new(&data).expect("failed to parse Source Sans");
    let font_source = SkrifaFontSource::new(&font_ref);

    let atlas = FontAtlasGenerator::new()
        .with_format(DistanceFieldFormat::Msdf)
        .with_em_size(48.0)
        .with_kerning(true)
        .generate(&font_source, Charset::Custom(vec!['A', 'V', 'T', 'o']))
        .expect("atlas generation should succeed");

    let metadata = atlas.metadata();
    assert!(!metadata.kerning.is_empty(), "Should have kerning pairs");
    for pair in &metadata.kerning {
        assert!(pair.advance != 0.0, "Kerning advance should be non-zero");
    }
}

#[test]
fn test_font_atlas_generator_ascii() {
    let data = fixture!(JETBRAINS_MONO_NAME);
    let font_ref = FontRef::new(&data).expect("failed to parse JetBrains Mono");
    let font_source = SkrifaFontSource::new(&font_ref);

    let atlas = FontAtlasGenerator::new()
        .with_format(DistanceFieldFormat::Msdf)
        .with_em_size(32.0)
        .with_max_size(512, 512)
        .generate(&font_source, Charset::Ascii)
        .expect("atlas generation should succeed");

    let metadata = atlas.metadata();
    assert!(metadata.glyphs.len() >= 90, "Should have most ASCII glyphs");

    let space = metadata
        .glyphs
        .iter()
        .find(|g| g.covers_char(' '))
        .expect("Space glyph should be present");
    assert!(space.advance > 0.0, "Space should have advance");
}

#[test]
fn test_font_atlas_generator_maxrects() {
    let data = fixture!(JETBRAINS_MONO_NAME);
    let font_ref = FontRef::new(&data).expect("failed to parse JetBrains Mono");
    let font_source = SkrifaFontSource::new(&font_ref);

    let atlas = FontAtlasGenerator::new()
        .with_format(DistanceFieldFormat::Msdf)
        .with_em_size(32.0)
        .with_packing(Packing::MaxRects)
        .with_max_size(256, 256)
        .generate(&font_source, Charset::Custom("ABCDEF".chars().collect()))
        .expect("atlas generation with MaxRects should succeed");

    assert_eq!(atlas.metadata().glyphs.len(), 6);
}

#[test]
fn test_font_atlas_multi_page() {
    let data = fixture!(JETBRAINS_MONO_NAME);
    let font_ref = FontRef::new(&data).expect("failed to parse JetBrains Mono");
    let font_source = SkrifaFontSource::new(&font_ref);

    let atlas = FontAtlasGenerator::new()
        .with_format(DistanceFieldFormat::Msdf)
        .with_em_size(48.0)
        .with_max_size(128, 128)
        .with_padding(1)
        .generate(&font_source, Charset::Ascii)
        .expect("multi-page atlas generation should succeed");

    assert!(
        atlas.page_count() > 1,
        "Should use multiple pages with small page size"
    );

    let metadata = atlas.metadata();
    for glyph in &metadata.glyphs {
        assert!(
            u64::from(glyph.page) < atlas.page_count() as u64,
            "Page index should be valid"
        );
    }
}

/// Regression: an empty charset allocates a 1x1 placeholder page, so PageInfo
/// must report 1x1 rather than `max_width x max_height`.
#[test]
fn empty_charset_page_info_matches_bitmap_dimensions() {
    let data = fixture!(JETBRAINS_MONO_NAME);
    let font_ref = FontRef::new(&data).expect("failed to parse JetBrains Mono");
    let font_source = SkrifaFontSource::new(&font_ref);

    let atlas = FontAtlasGenerator::new()
        .with_max_size(512, 512)
        .generate(&font_source, Charset::Custom(Vec::new()))
        .expect("empty charset should succeed");

    let page = atlas.page(0).expect("placeholder page exists");
    let info = &atlas.metadata().atlas.pages[0];
    assert_eq!(info.width, page.width());
    assert_eq!(info.height, page.height());
    assert_eq!((info.width, info.height), (1, 1));
}

/// Regression: `save` built each page's file name out of the whole base path and
/// then re-joined it to that path's directory, so `--output sub/atlas` tried to
/// write `sub/sub/atlas_0.png` and failed with "No such file or directory".
/// Dotted base names (e.g. `my.font`) must also produce `my.font.json` to match
/// `my.font_0.png` rather than stripping `.font` via `with_extension`.
#[cfg(all(feature = "json", feature = "image"))]
#[test]
fn test_save_to_relative_subdirectory_and_dotted_stem() {
    let data = fixture!(JETBRAINS_MONO_NAME);
    let font_ref = FontRef::new(&data).expect("failed to parse JetBrains Mono");
    let font_source = SkrifaFontSource::new(&font_ref);

    let mut atlas = FontAtlasGenerator::new()
        .with_format(DistanceFieldFormat::Msdf)
        .with_em_size(48.0)
        .generate(&font_source, Charset::Custom(vec!['A', 'B', 'C']))
        .expect("atlas generation should succeed");

    let dir = Path::new("target").join(format!("fontdf-save-{}", std::process::id()));
    let nested = dir.join("pages");
    std::fs::create_dir_all(&nested).expect("failed to create temp dir");

    atlas
        .save(nested.join("my.atlas"))
        .expect("saving to a relative subdirectory with dotted stem should succeed");
    assert!(
        nested.join("my.atlas.json").is_file(),
        "metadata not written"
    );
    assert!(nested.join("my.atlas_0.png").is_file(), "page not written");

    for page in &atlas.metadata().atlas.pages {
        assert_eq!(
            page.image,
            Path::new(&page.image)
                .file_name()
                .expect("page image should have a file name")
                .to_string_lossy(),
            "page image should be a bare file name"
        );
    }

    assert!(
        atlas.save("").is_err(),
        "empty base path should be rejected"
    );
    assert!(
        atlas.save("/").is_err(),
        "directory-only base path should be rejected"
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[cfg(feature = "json")]
#[test]
fn test_atlas_metadata_json_roundtrip() {
    let data = fixture!(JETBRAINS_MONO_NAME);
    let font_ref = FontRef::new(&data).expect("failed to parse JetBrains Mono");
    let font_source = SkrifaFontSource::new(&font_ref);

    let atlas = FontAtlasGenerator::new()
        .with_format(DistanceFieldFormat::Msdf)
        .with_em_size(48.0)
        .generate(&font_source, Charset::Custom(vec!['A', 'B', 'C']))
        .expect("atlas generation should succeed");

    let metadata = atlas.metadata();
    let json = metadata.to_json_pretty().expect("serialization failed");
    let parsed = fontdf::atlas::AtlasMetadata::from_json(&json).expect("deserialization failed");

    assert_eq!(metadata.atlas.format, parsed.atlas.format);
    assert_eq!(metadata.glyphs.len(), parsed.glyphs.len());
    assert_eq!(metadata.metrics.ascender, parsed.metrics.ascender);
}

#[cfg(feature = "json")]
#[test]
fn test_atlas_metadata_json_contains_kerning() {
    let data = fixture!(SOURCE_SANS_NAME);
    let font_ref = FontRef::new(&data).expect("failed to parse Source Sans");
    let font_source = SkrifaFontSource::new(&font_ref);

    let atlas = FontAtlasGenerator::new()
        .with_format(DistanceFieldFormat::Msdf)
        .with_kerning(true)
        .generate(&font_source, Charset::Custom(vec!['A', 'V', 'W', 'T']))
        .expect("atlas generation should succeed");

    let metadata = atlas.metadata();
    let json = metadata.to_json_pretty().expect("serialization failed");
    assert!(
        json.contains("\"kerning\""),
        "JSON should contain kerning key"
    );

    let parsed = fontdf::atlas::AtlasMetadata::from_json(&json).expect("deserialization failed");
    assert_eq!(metadata.kerning.len(), parsed.kerning.len());
}

#[cfg(feature = "swash")]
#[test]
fn test_font_metrics_and_shape_from_swash() {
    use fontdf::metrics::FontMetrics;
    use fontdf::swash_bridge::SwashShape;

    let data = fixture!(JETBRAINS_MONO_NAME);
    let swash_font = swash::FontRef::from_index(&data, 0).expect("failed to parse with swash");
    let metrics = FontMetrics::from_swash(&swash_font);

    assert_eq!(metrics.units_per_em, 1000);
    assert!(metrics.ascender > 0, "ascender should be positive");
    assert!(metrics.descender < 0, "descender should be negative");

    let skrifa_font = FontRef::new(&data).expect("failed to parse with skrifa");
    let skrifa_metrics = FontFace::new(&skrifa_font).metrics();

    assert_eq!(metrics.units_per_em, skrifa_metrics.units_per_em);
    assert_eq!(metrics.ascender, skrifa_metrics.ascender);
    assert_eq!(metrics.descender, skrifa_metrics.descender);

    // Regression: SwashShape::advance_width must be scaled to the requested pixel size,
    // matching SkrifaShape::advance_width_scaled.
    let swash_a = SwashShape::from_char(&swash_font, 'A', 48.0).expect("swash A");
    let skrifa_a = SkrifaShape::from_char(&skrifa_font, 'A').expect("skrifa A");
    assert!(
        (swash_a.advance_width() - skrifa_a.advance_width_scaled(48.0)).abs() < 0.01,
        "SwashShape advance_width {} != scaled {}",
        swash_a.advance_width(),
        skrifa_a.advance_width_scaled(48.0)
    );
}

#[test]
fn test_cff_font_support() {
    let data = fixture!(SOURCE_CODE_PRO_NAME);
    let font_ref = FontRef::new(&data).expect("failed to parse Source Code Pro (CFF)");
    let font_face = FontFace::new(&font_ref);
    let metrics = font_face.metrics();

    assert_eq!(metrics.units_per_em, 1000);
    assert!(metrics.ascender > 0);

    let shape = SkrifaShape::from_char(&font_ref, 'A').expect("should extract glyph from CFF font");
    assert!(!shape.contours().is_empty());
}

#[test]
fn test_plane_bounds_values() {
    let data = fixture!(JETBRAINS_MONO_NAME);
    let font_ref = FontRef::new(&data).expect("failed to parse JetBrains Mono");
    let font_source = SkrifaFontSource::new(&font_ref);

    let atlas = FontAtlasGenerator::new()
        .with_format(DistanceFieldFormat::Msdf)
        .with_em_size(48.0)
        .generate(&font_source, Charset::Custom(vec!['A']))
        .expect("atlas generation should succeed");

    let glyph = atlas
        .metadata()
        .glyphs
        .iter()
        .find(|g| g.covers_char('A'))
        .unwrap();

    let pb = &glyph.plane_bounds;
    assert!(pb.width() > 0.0, "Width should be positive");
    assert!(pb.height() > 0.0, "Height should be positive");
    assert!(pb.width() < 2.0, "Width should be reasonable in em units");
    assert!(pb.height() < 2.0, "Height should be reasonable in em units");
}

#[test]
fn test_atlas_bounds_values() {
    let data = fixture!(JETBRAINS_MONO_NAME);
    let font_ref = FontRef::new(&data).expect("failed to parse JetBrains Mono");
    let font_source = SkrifaFontSource::new(&font_ref);

    let atlas = FontAtlasGenerator::new()
        .with_format(DistanceFieldFormat::Msdf)
        .with_em_size(48.0)
        .with_max_size(512, 512)
        .generate(&font_source, Charset::Custom(vec!['A']))
        .expect("atlas generation should succeed");

    let glyph = atlas
        .metadata()
        .glyphs
        .iter()
        .find(|g| g.covers_char('A'))
        .unwrap();

    let ab = &glyph.atlas_bounds;
    assert!(ab.left >= 0.0);
    assert!(ab.bottom >= 0.0);
    assert!(ab.right > ab.left);
    assert!(ab.top > ab.bottom);
    assert!(ab.right <= 512.0);
    assert!(ab.top <= 512.0);
}

/// Two codepoints reaching one glyph must produce one atlas entry carrying both.
#[test]
fn latin1_collapses_characters_that_share_a_glyph() {
    let data = fixture!(SOURCE_SANS_NAME);
    let font_ref = FontRef::new(&data).expect("failed to parse Source Sans");
    let font_source = SkrifaFontSource::new(&font_ref);

    let atlas = FontAtlasGenerator::new()
        .with_format(DistanceFieldFormat::Msdf)
        .with_em_size(24.0)
        .with_max_size(1024, 1024)
        .with_kerning(false)
        .generate(&font_source, Charset::Latin1)
        .expect("atlas generation should succeed");

    let glyphs = &atlas.metadata().glyphs;
    assert_eq!(glyphs.len(), 189, "191 Latin-1 characters, 189 glyphs");

    let mut ids: Vec<u16> = glyphs.iter().map(|g| g.glyph_id).collect();
    ids.sort_unstable();
    let unique = ids.len();
    ids.dedup();
    assert_eq!(ids.len(), unique, "glyph id is the key; it cannot repeat");

    let space = atlas.get_glyph_for_char(' ').expect("space is packed");
    assert_eq!(space.codepoints, vec![0x20, 0xA0]);
    assert_eq!(
        atlas.get_glyph_for_char('\u{00A0}').map(|g| g.glyph_id),
        Some(space.glyph_id),
        "the no-break space resolves to the same entry"
    );

    let hyphen = atlas.get_glyph_for_char('-').expect("hyphen is packed");
    assert_eq!(hyphen.codepoints, vec![0x2D, 0xAD]);
    assert!(
        hyphen.has_outline(),
        "the hyphen is drawn, unlike the space"
    );
}

#[test]
fn ascii_entries_are_one_character_each() {
    let data = fixture!(SOURCE_SANS_NAME);
    let font_ref = FontRef::new(&data).expect("failed to parse Source Sans");
    let font_source = SkrifaFontSource::new(&font_ref);

    let atlas = FontAtlasGenerator::new()
        .with_em_size(24.0)
        .with_kerning(false)
        .generate(&font_source, Charset::Ascii)
        .expect("atlas generation should succeed");

    let glyphs = &atlas.metadata().glyphs;
    assert_eq!(glyphs.len(), 95);
    for glyph in glyphs {
        assert_eq!(
            glyph.codepoints.len(),
            1,
            "glyph {} carries {:?}",
            glyph.glyph_id,
            glyph.codepoints
        );
    }
}

#[test]
fn kerning_pairs_are_keyed_by_glyph_id() {
    let data = fixture!(SOURCE_SANS_NAME);
    let font_ref = FontRef::new(&data).expect("failed to parse Source Sans");
    let font_source = SkrifaFontSource::new(&font_ref);

    let atlas = FontAtlasGenerator::new()
        .with_em_size(24.0)
        .with_kerning(true)
        .generate(&font_source, Charset::Custom(vec!['A', 'V', 'T', 'o']))
        .expect("atlas generation should succeed");

    let metadata = atlas.metadata();
    assert!(!metadata.kerning.is_empty(), "Source Sans kerns these");

    let packed: Vec<u16> = metadata.glyphs.iter().map(|g| g.glyph_id).collect();
    for pair in &metadata.kerning {
        assert!(packed.contains(&pair.first), "pair names a packed glyph");
        assert!(packed.contains(&pair.second), "pair names a packed glyph");
    }

    let a = font_source.glyph_id('A').expect("A is in the font");
    let v = font_source.glyph_id('V').expect("V is in the font");
    let av = metadata
        .kerning
        .iter()
        .find(|k| k.first == a && k.second == v)
        .expect("A/V should kern");
    assert!(av.advance < 0.0, "A/V tightens");
}

#[test]
fn glyph_charset_packs_a_glyph_no_character_names() {
    let data = fixture!(JETBRAINS_MONO_NAME);
    let font_ref = FontRef::new(&data).expect("failed to parse JetBrains Mono");
    let font_source = SkrifaFontSource::new(&font_ref);

    let mapped: std::collections::HashSet<u16> = font_source
        .cmap_entries()
        .into_iter()
        .map(|(_, id)| id)
        .collect();
    let unmapped = (1..font_source.glyph_count())
        .find(|id| !mapped.contains(id))
        .expect("a font this size has glyphs only shaping can select");

    let a = font_source.glyph_id('A').expect("A is in the font");
    let atlas = FontAtlasGenerator::new()
        .with_em_size(24.0)
        .with_kerning(false)
        .generate(&font_source, Charset::Glyphs(vec![unmapped, a]))
        .expect("atlas generation should succeed");

    let glyphs = &atlas.metadata().glyphs;
    assert_eq!(glyphs.len(), 2);

    let shaped = atlas
        .get_glyph(unmapped)
        .expect("requested glyph is packed");
    assert!(
        shaped.codepoints.is_empty(),
        "no character reaches glyph {}",
        unmapped
    );

    let letter = atlas.get_glyph(a).expect("A is packed");
    assert_eq!(letter.codepoints, vec!['A' as u32]);
}

#[test]
fn all_glyphs_requests_the_whole_font() {
    let data = fixture!(JETBRAINS_MONO_NAME);
    let font_ref = FontRef::new(&data).expect("failed to parse JetBrains Mono");
    let font_source = SkrifaFontSource::new(&font_ref);

    let requested = Charset::AllGlyphs.resolve(&font_source);

    assert_eq!(requested.len(), font_source.glyph_count() as usize);
    assert!(
        requested.iter().any(|r| r.codepoints.is_empty()),
        "some glyphs are unreachable by character"
    );
    assert!(
        requested.iter().any(|r| !r.codepoints.is_empty()),
        "and some are labelled from the cmap"
    );
}

#[test]
fn cmap_walk_agrees_with_character_lookup() {
    for name in [JETBRAINS_MONO_NAME, SOURCE_SANS_NAME, SOURCE_CODE_PRO_NAME] {
        let data = fixture!(name);
        let font_ref = FontRef::new(&data).unwrap_or_else(|_| panic!("failed to parse {}", name));
        let font_source = SkrifaFontSource::new(&font_ref);

        let entries = font_source.cmap_entries();
        assert!(!entries.is_empty(), "{} has a cmap", name);

        for (codepoint, glyph_id) in entries {
            let c = char::from_u32(codepoint).expect("walk yields only characters");
            assert_eq!(
                font_source.glyph_id(c),
                Some(glyph_id),
                "{}: U+{:04X} disagrees",
                name,
                codepoint
            );
        }
    }
}

#[cfg(feature = "json")]
#[test]
fn metadata_declares_its_format_version() {
    let data = fixture!(JETBRAINS_MONO_NAME);
    let font_ref = FontRef::new(&data).expect("failed to parse JetBrains Mono");
    let font_source = SkrifaFontSource::new(&font_ref);

    let atlas = FontAtlasGenerator::new()
        .with_em_size(24.0)
        .generate(&font_source, Charset::Custom(vec!['A']))
        .expect("atlas generation should succeed");

    assert_eq!(
        atlas.metadata().atlas.version,
        fontdf::atlas::ATLAS_FORMAT_VERSION
    );

    let json = atlas
        .metadata()
        .to_json_pretty()
        .expect("serialization failed");
    assert!(json.contains("\"version\""), "version is written out");
    assert!(json.contains("\"glyph_id\""), "glyphs are keyed by id");

    // An atlas written before the version field deserializes as version 0.
    let legacy = json.replacen(
        &format!("\"version\": {},", fontdf::atlas::ATLAS_FORMAT_VERSION),
        "",
        1,
    );
    let parsed = fontdf::atlas::AtlasMetadata::from_json(&legacy)
        .expect("a missing version must not be fatal");
    assert_eq!(parsed.atlas.version, 0);
}

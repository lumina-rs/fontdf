# fontdf

Pure Rust MSDF/SDF/MTSDF font distance field generator.

Generate high-quality signed distance fields from TrueType/OpenType fonts for resolution-independent text rendering with sharp corners and smooth scaling.

## Features

- **Pure Rust** - No C dependencies, no build complexity
- **Multiple formats** - SDF, MSDF, and MTSDF output
- **Sharp corners** - MSDF preserves sharp corners through edge coloring
- **Font metrics** - Extract ascender, descender, line height, underline/strikeout metrics
- **Kerning support** - Extract kerning pairs from kern and GPOS tables
- **Structured output** - JSON-serializable atlas data with font metrics and kerning
- **Font integration** - Optional bridges for `swash` (cosmic-text) and `ttf-parser`
- **CLI tool** - Generate font atlases from the command line

## Distance Field Formats

| Format | Channels | Sharp Corners | Best For |
|--------|----------|---------------|----------|
| SDF    | 1 (R8)   | No (rounded)  | Simple text, smooth shapes |
| MSDF   | 3 (RGB8) | Yes           | UI text, sharp fonts |
| MTSDF  | 4 (RGBA8)| Yes           | Text with effects (outline, glow, shadow) |

## Quick Start

### Generate MSDF from a font

```rust
use fontdf::{MsdfGenerator, MsdfConfig, DistanceFieldFormat};
use fontdf::ttf_parser_bridge::TtfShape;
use ttf_parser::Face;

let font_data = std::fs::read("font.ttf").unwrap();
let face = Face::parse(&font_data, 0).unwrap();

// Extract glyph shape
let shape = TtfShape::from_char(&face, 'A').unwrap();
let mut shape = shape.into_shape_scaled(48.0);

// Generate MSDF
let generator = MsdfGenerator::new();
let config = MsdfConfig::new(48, 48)
    .with_range(4.0)
    .with_format(DistanceFieldFormat::Msdf);

let bitmap = generator.generate(&mut shape, &config);
let pixels: &[u8] = bitmap.data();
```

### Extract font metrics and kerning

```rust
use fontdf::{FontFace, FontMetrics};
use ttf_parser::Face;

let font_data = std::fs::read("font.ttf").unwrap();
let face = Face::parse(&font_data, 0).unwrap();
let font_face = FontFace::new(&face);

// Get font-level metrics
let metrics = font_face.metrics();
println!("Ascender: {}", metrics.ascender);
println!("Descender: {}", metrics.descender);
println!("Line height: {}", metrics.line_height());

// Scale to pixel size
let scaled = metrics.scaled(48.0);
println!("Line height at 48px: {}", scaled.line_height);

// Get kerning for a character pair
if let Some(kern) = font_face.kerning_for_chars('A', 'V') {
    println!("AV kerning: {}", kern);
}

// Extract all kerning pairs for a glyph set
let glyph_ids: Vec<_> = "AVWT".chars()
    .filter_map(|c| face.glyph_index(c))
    .collect();
let kerning_pairs = font_face.kerning_pairs_for(&glyph_ids);
```

### Build structured atlas data

```rust
use fontdf::{AtlasDataBuilder, GlyphData, FontFace};

let font_face = FontFace::new(&face);
let metrics = font_face.metrics();

let atlas_data = AtlasDataBuilder::new(512, 512, 48, 4.0, "msdf")
    .font_metrics(metrics)
    .add_glyphs(glyphs)
    .kerning(kerning_pairs)
    .build();

// Serialize to JSON
let json = atlas_data.to_json_pretty()?;
```

## CLI Tool

Generate font atlases from the command line:

```bash
# Install
cargo install fontdf --features cli

# Generate MSDF atlas with metadata
fontdf --font Roboto.ttf --output roboto.png --metadata roboto.json

# Include kerning data
fontdf --font Roboto.ttf --output roboto.png --metadata roboto.json --include-kerning

# Custom options
fontdf --font Roboto.ttf \
    --output roboto.png \
    --metadata roboto.json \
    --format msdf \
    --size 64 \
    --width 1024 \
    --height 1024 \
    --charset ascii \
    --include-kerning
```

### JSON Output Format

```json
{
  "width": 512,
  "height": 512,
  "glyph_size": 48,
  "range": 4.0,
  "format": "msdf",
  "font_metrics": {
    "units_per_em": 1000,
    "ascender": 1000,
    "descender": -326,
    "line_gap": 0,
    "cap_height": 660,
    "x_height": 486,
    "underline": { "position": -50, "thickness": 50 },
    "strikeout": { "position": 291, "thickness": 50 }
  },
  "glyphs": [
    {
      "codepoint": 65,
      "character": "A",
      "glyph_id": 2,
      "region": { "x": 2, "y": 2, "width": 48, "height": 48, "uv": [0.004, 0.004, 0.098, 0.098] },
      "advance": 26.112,
      "bearing_x": 0.144,
      "bearing_y": 31.488
    }
  ],
  "kerning": [
    { "left": 2, "right": 23, "value": -14 }
  ]
}
```

## With cosmic-text / swash

```rust
use fontdf::{MsdfGenerator, MsdfConfig, FontMetrics};
use fontdf::swash_bridge::SwashShape;
use swash::FontRef;

let font_data = std::fs::read("font.ttf").unwrap();
let font = FontRef::from_index(&font_data, 0).unwrap();

// Extract font metrics
let metrics = FontMetrics::from_swash(&font);

// Extract glyph by character
let shape = SwashShape::from_char(&font, 'A', 48.0).unwrap();
let mut shape = shape.into_shape();

let generator = MsdfGenerator::new();
let config = MsdfConfig::new(48, 48);
let bitmap = generator.generate(&mut shape, &config);
```

## Building Shapes Manually

```rust
use fontdf::{Shape, Contour, Point2, MsdfGenerator, MsdfConfig};

// Create a triangle
let mut contour = Contour::new();
contour.add_line(Point2::new(0.0, 0.0), Point2::new(100.0, 0.0));
contour.add_line(Point2::new(100.0, 0.0), Point2::new(50.0, 86.6));
contour.add_line(Point2::new(50.0, 86.6), Point2::new(0.0, 0.0));

let mut shape = Shape::new();
shape.add_contour(contour);

let generator = MsdfGenerator::new();
let config = MsdfConfig::new(64, 64);
let bitmap = generator.generate(&mut shape, &config);
```

## Feature Flags

```toml
[dependencies]
fontdf = "0.1"

# With ttf-parser (lightweight font parsing + metrics/kerning)
fontdf = { version = "0.1", features = ["ttf-parser"] }

# With swash (for cosmic-text users)
fontdf = { version = "0.1", features = ["swash"] }

# With PNG export
fontdf = { version = "0.1", features = ["image"] }

# With JSON serialization
fontdf = { version = "0.1", features = ["serde"] }

# CLI tool (includes all necessary features)
fontdf = { version = "0.1", features = ["cli"] }

# All features
fontdf = { version = "0.1", features = ["swash", "ttf-parser", "image", "serde", "atlas"] }
```

## MSDF Shader

To render MSDF text in a shader, use the median of RGB channels:

```wgsl
fn median(r: f32, g: f32, b: f32) -> f32 {
    return max(min(r, g), min(max(r, g), b));
}

@fragment
fn fs_main(in: VertexInput) -> @location(0) vec4<f32> {
    let msdf = textureSample(msdf_texture, msdf_sampler, in.uv).rgb;
    let sd = median(msdf.r, msdf.g, msdf.b);

    // Screen-space anti-aliasing
    let screen_px_distance = screen_px_range * (sd - 0.5);
    let alpha = clamp(screen_px_distance + 0.5, 0.0, 1.0);

    return vec4(color.rgb, color.a * alpha);
}
```

## Performance

- Single-threaded generation is fast enough for runtime use
- For batch generation, use the `rayon` feature for parallel processing
- Pre-generate atlases for production using the CLI tool

## License

MIT OR Apache-2.0

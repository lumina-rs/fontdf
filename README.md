# fontdf

Pure Rust MSDF/SDF/MTSDF font distance field generator.

Generate high-quality signed distance fields from TrueType/OpenType fonts for resolution-independent text rendering with sharp corners and smooth scaling.

## Features

- **Pure Rust** - No C dependencies, no build complexity
- **Multiple formats** - SDF, MSDF, and MTSDF output
- **Sharp corners** - MSDF preserves sharp corners through edge coloring
- **Font integration** - Optional bridges for `swash` (cosmic-text) and `ttf-parser`
- **Flexible API** - Works with any vector path, not just fonts

## Distance Field Formats

| Format | Channels | Sharp Corners | Best For |
|--------|----------|---------------|----------|
| SDF    | 1 (R8)   | No (rounded)  | Simple text, smooth shapes |
| MSDF   | 3 (RGB8) | Yes           | UI text, sharp fonts |
| MTSDF  | 4 (RGBA8)| Yes           | Text with effects (outline, glow, shadow) |

## Quick Start

```rust
use fontdf::{MsdfGenerator, MsdfConfig, DistanceFieldFormat};

// With ttf-parser
#[cfg(feature = "ttf-parser")]
{
    use fontdf::TtfShape;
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

    // Use the pixel data
    let pixels: &[u8] = bitmap.data();
}
```

## With cosmic-text / swash

```rust
#[cfg(feature = "swash")]
{
    use fontdf::{MsdfGenerator, MsdfConfig, SwashShape};
    use swash::FontRef;

    let font_data = std::fs::read("font.ttf").unwrap();
    let font = FontRef::from_index(&font_data, 0).unwrap();

    // Extract glyph by character
    let shape = SwashShape::from_char(&font, 'A', 48.0).unwrap();
    let mut shape = shape.into_shape();

    let generator = MsdfGenerator::new();
    let config = MsdfConfig::new(48, 48);
    let bitmap = generator.generate(&mut shape, &config);
}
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

# With swash (for cosmic-text users)
fontdf = { version = "0.1", features = ["swash"] }

# With ttf-parser (lightweight)
fontdf = { version = "0.1", features = ["ttf-parser"] }

# With PNG export
fontdf = { version = "0.1", features = ["image"] }

# All features
fontdf = { version = "0.1", features = ["swash", "ttf-parser", "image"] }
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

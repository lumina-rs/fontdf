# fontdf

Pure Rust MSDF/SDF/MTSDF font distance field generator.

Generate high-quality signed distance fields from TrueType/OpenType fonts for resolution-independent text rendering with sharp corners and smooth scaling.

## Features

- **Pure Rust, zero default dependencies** - No C dependencies, no build script, zero external crates unless you opt into a feature
- **Multiple formats** - SDF, MSDF, and MTSDF output
- **Sharp corners** - MSDF preserves sharp corners through edge coloring
- **Variable-size glyphs** - Tight-fitting bitmaps for efficient atlas space
- **Tight packing** - Skyline and MaxRects algorithms (~85-95% efficiency)
- **Multi-page atlases** - Automatic page overflow for large character sets (CJK)
- **Parallel generation** - The CLI fans glyphs across cores by default (`-j` to cap it); as a library `rayon` is opt-in. Output is byte-identical either way
- **Font metrics** - Extract ascender, descender, line height in em units
- **Kerning support** - Extract kerning pairs from kern and GPOS tables
- **Easy text rendering** - `plane_bounds` and `atlas_bounds` for trivial positioning
- **CLI tool** - Generate font atlases from the command line

## Distance Field Formats

| Format | Channels | Sharp Corners | Best For |
|--------|----------|---------------|----------|
| SDF    | 1 (R8)   | No (rounded)  | Simple text, smooth shapes |
| MSDF   | 3 (RGB8) | Yes           | UI text, sharp fonts |
| MTSDF  | 4 (RGBA8)| Yes           | Text with effects (outline, glow, shadow) |

## Quick Start

### Generate a font atlas (Library)

```rust
use fontdf::atlas::{FontAtlasGenerator, Charset};
use fontdf::skrifa_bridge::SkrifaFontSource;
use fontdf::DistanceFieldFormat;

let font_data = std::fs::read("font.ttf")?;
let font = skrifa::FontRef::new(&font_data)?;
let font_source = SkrifaFontSource::new(&font);

let mut atlas = FontAtlasGenerator::new()
    .with_format(DistanceFieldFormat::Msdf)
    .with_em_size(48.0)           // pixels per em
    .with_range(4.0)              // SDF range in pixels
    .with_max_size(2048, 2048)    // max atlas page size
    .with_kerning(true)
    .generate(&font_source, Charset::Ascii)?;

// Save creates my-font.json + my-font_0.png, my-font_1.png, ...
atlas.save("my-font")?;
```

### Render text using atlas metadata

```rust
// Load atlas metadata
let json = std::fs::read_to_string("my-font.json")?;
let metadata: fontdf::AtlasMetadata = serde_json::from_str(&json)?;

// Look a glyph up by the id a shaper gave you...
let shaped = metadata.glyphs.iter().find(|g| g.glyph_id == shaped_id);
// ...or by character, for text you laid out yourself
let letter = metadata.glyphs.iter().find(|g| g.covers_char('A'));

// Layout text
for glyph in metadata.glyphs.iter().filter(|g| /* your text glyphs */) {
    // Position: multiply em-unit bounds by font size
    let x = pen_x + glyph.plane_bounds.left * font_size;
    let y = baseline_y + glyph.plane_bounds.bottom * font_size;
    let w = glyph.plane_bounds.width() * font_size;
    let h = glyph.plane_bounds.height() * font_size;

    // UV coords from atlas bounds
    let uv = glyph.atlas_bounds.uv(atlas_width, atlas_height);

    draw_quad(x, y, w, h, uv, glyph.page);
    pen_x += glyph.advance * font_size;
}
```

## CLI Tool

Generate font atlases from the command line:

```bash
# Install
cargo install fontdf --features cli

# Basic usage (generates roboto.json + roboto_0.png)
fontdf --font Roboto.ttf --output roboto

# Full options
fontdf --font NotoSansCJK.otf \
    --output noto-cjk \
    --format mtsdf \
    --em-size 64 \
    --range 6 \
    --packing maxrects \
    --max-size 4096 \
    --charset unicode-range:4E00-9FFF \
    --kerning \
    --threads 4
```

### CLI Options

| Option | Default | Description |
|--------|---------|-------------|
| `--font` | required | Input font file (.ttf or .otf) |
| `--output` | required | Output base name (creates .json + _N.png) |
| `--format` | msdf | Distance field format: sdf, msdf, mtsdf |
| `--em-size` | 48.0 | Pixels per em (glyph size) |
| `--range` | 4.0 | SDF range in pixels |
| `--packing` | skyline | Packing algorithm: skyline, maxrects |
| `--max-size` | 2048 | Maximum atlas page dimension |
| `--padding` | 1 | Padding between glyphs |
| `--charset` | ascii | Character set (see below) |
| `--kerning [BOOL]` | true | Include kerning pairs; `--kerning false` to skip |
| `--threads`, `-j` | one per core | Worker threads for glyph generation |

### Threads

Glyphs are generated in parallel, one worker per available core. The count
already respects CPU affinity and cgroup quota, so a single-core box or a
1-CPU container needs no flag -- it just runs with one worker.

Use `-j` to ask for *fewer* threads than the machine has, which is what you
want on a shared build machine or when the atlas bake is sharing a box with
something latency-sensitive:

```bash
fontdf --font Roboto.ttf --output roboto -j 2
```

The atlas is byte-identical whatever the thread count, so `-j` is purely a
speed and politeness knob -- it can never change what you ship.

`RAYON_NUM_THREADS` is honoured too, for setting a cap across a whole build
without touching each invocation; `-j` wins where both are given.

A binary built with `cli-base` instead of `cli` has no thread pool at all and
rejects `-j` rather than silently ignoring it. See [Feature Flags](#feature-flags).

### Charset Options

- `ascii` - Printable ASCII (32-126)
- `latin1` - ASCII + Latin-1 Supplement (32-255)
- `"ABC123"` - Custom character string
- `file:chars.txt` - Load characters from file
- `unicode-range:4E00-9FFF` - Unicode range (hex)
- `unicode-range:3040-309F,30A0-30FF` - Multiple ranges
- `all-glyphs` - Every glyph in the font, ligatures and positional forms included
- `glyphs:4,7,100-120` - Specific glyph ids (decimal)

The character forms resolve through the font's `cmap`; the last two name glyphs
directly, which is what a consumer that shapes its own text needs. Characters
that share a glyph — U+0020 and U+00A0, U+002D and U+00AD — are packed once and
the entry lists both codepoints.

## JSON Output Format

```json
{
  "atlas": {
    "version": 1,
    "format": "msdf",
    "sdf_range": 4.0,
    "em_size": 48.0,
    "pages": [
      { "index": 0, "width": 512, "height": 512, "image": "roboto_0.png" }
    ]
  },
  "metrics": {
    "line_height": 1.174,
    "ascender": 0.94,
    "descender": -0.234
  },
  "glyphs": [
    {
      "glyph_id": 36,
      "codepoints": [65],
      "advance": 0.679,
      "plane_bounds": { "left": -0.013, "bottom": -0.030, "right": 0.694, "top": 0.740 },
      "atlas_bounds": { "left": 0.5, "bottom": 26.5, "right": 34.5, "top": 63.5 }
    }
  ],
  "kerning": [
    { "first": 36, "second": 57, "advance": -0.05 }
  ]
}
```

### Understanding the Fields

- **glyph_id**: The key. Glyphs are identified the way a shaper identifies them,
  because a ligature, a positional form or a stylistic alternate has no codepoint
  pointing at it. Hand the atlas the ids HarfBuzz, rustybuzz, swash or parley
  produced and look them up directly.
- **codepoints**: Which characters reach this glyph, for a consumer doing its own
  simple layout. A label, not a key: several codepoints commonly share a glyph,
  and a glyph only shaping can select has none. Absent from the JSON when empty.
- **kerning**: `first`/`second` are glyph ids. These tables are for simple layout;
  anything with a real shaper applies kerning during shaping and ignores them.
- **version**: Metadata layout. Version 1 keys by glyph id; a file with no
  `version` field predates that and keys by codepoint.
- **plane_bounds**: Glyph quad position in em units (multiply by font_size for pixels)
  - Origin is the pen position on baseline
  - `left/right` are horizontal offsets from pen
  - `bottom/top` are vertical offsets from baseline
- **atlas_bounds**: Pixel coordinates within atlas texture
  - Use `.uv(atlas_width, atlas_height)` to get normalized UV coords
- **advance**: Horizontal advance in em units (multiply by font_size)
- **page**: Which atlas page the glyph is on (0 for single-page atlases)

## Low-Level API

For custom use cases, you can generate individual glyph bitmaps:

```rust
use fontdf::{MsdfGenerator, MsdfConfig, DistanceFieldFormat};
use fontdf::skrifa_bridge::SkrifaShape;

let font_data = std::fs::read("font.ttf")?;
let font = skrifa::FontRef::new(&font_data)?;

// Extract glyph shape
let shape = SkrifaShape::from_char(&font, 'A').unwrap();
let mut shape = shape.into_shape_scaled(48.0);

// Generate MSDF
let generator = MsdfGenerator::new();
let config = MsdfConfig::new(48, 48)
    .with_range(4.0)
    .with_format(DistanceFieldFormat::Msdf);

let result = generator.generate(&mut shape, &config);
let pixels: &[u8] = result.bitmap.data();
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
    let screen_px_range = sdf_range * (font_size / em_size);
    let screen_px_distance = screen_px_range * (sd - 0.5);
    let alpha = clamp(screen_px_distance + 0.5, 0.0, 1.0);

    return vec4(color.rgb, color.a * alpha);
}
```

## Feature Flags

```toml
[dependencies]
# Core generator only (zero external dependencies)
fontdf = "0.1"

# With skrifa (pure-Rust OpenType/TrueType parsing + kerning)
fontdf = { version = "0.1", features = ["skrifa"] }

# With swash (for cosmic-text users)
fontdf = { version = "0.1", features = ["swash"] }

# With PNG export
fontdf = { version = "0.1", features = ["image"] }

# With serde derives only (no serde_json dependency)
fontdf = { version = "0.1", features = ["serde"] }

# With JSON helpers (to_json / from_json / save_metadata)
fontdf = { version = "0.1", features = ["json"] }

# Full atlas generation with PNG + JSON export
fontdf = { version = "0.1", features = ["atlas", "skrifa", "image", "json"] }

# Parallel glyph generation across a rayon thread pool (output is unchanged)
fontdf = { version = "0.1", features = ["atlas", "skrifa", "rayon"] }
```

Requires **Rust 1.88+** (Edition 2024) and enforces `unsafe_code = "forbid"` across every target.

`rayon` is off by default for the library: a thread pool belongs to the
application, not to a crate it depends on, and enabling it by default would
break `wasm32-unknown-unknown` targets outright. The CLI owns its own process,
so it turns `rayon` on -- `cli` is `cli-base` plus `rayon`.

To build the command-line tool without a thread pool (packaging for a sandbox
that forbids spawning threads, or trimming six crates off the dependency
tree), install `cli-base` instead:

```bash
cargo install fontdf --no-default-features --features cli-base
```

It is the same tool and writes the same bytes, only single-threaded, and it
has no `-j` flag.

## Examples

See the `examples/` directory:

- `font_atlas.rs` - Basic atlas generation
- `text_rendering.rs` - Complete text rendering workflow
- `multi_page_atlas.rs` - Large character sets with multiple pages
- `basic_sdf.rs` - Single glyph SDF generation
- `custom_shape.rs` - Generate SDF from custom vector shapes
- `cjk_support.rs` - CJK character support
- `ec_quality.rs` - Error-correction quality comparison
- `glyph_bounds_test.rs` - Per-glyph bounds and transform check
- `render_preview.rs` - Software MSDF renderer for eyeballing output

Run examples with:

```bash
cargo run --example font_atlas --features "skrifa image atlas json"
```

Each example declares the features it needs, so running one without them names
the missing set rather than failing to compile:

```
error: target `font_atlas` in package `fontdf` requires the features: `atlas`, `skrifa`, `image`, `json`
```

They read fonts from `tests/fonts/` at runtime; see `tests/fonts/README.md`.

## Development

Test fonts are not committed. Fetch them before running the test suite:

```bash
bash scripts/download-test-fonts.sh
```

Most changes to the generator are meant to leave output exactly as it was, and
the test suite does not check that — it asserts properties of a bitmap, not that
every pixel matches what the last commit produced. `scripts/ab-compare.sh`
builds a baseline revision in a throwaway worktree and compares the two binaries'
atlases byte for byte:

```bash
scripts/ab-compare.sh                   # working tree vs HEAD
scripts/ab-compare.sh --baseline main   # ...vs another revision
scripts/ab-compare.sh --cjk             # add the slower CJK pages
```

It exits non-zero and names the configuration if any page or its metadata moved.

## Contributing

Bug reports and feature requests are welcome without a patch — open an [issue](https://github.com/lumina-rs/fontdf/issues). See [CONTRIBUTING.md](CONTRIBUTING.md) for what makes a distance-field bug reproducible, the invariants that keep output deterministic and exact, how to prove a change preserves output byte for byte, and the checks CI runs.

## AI built, human stewarded

fontdf is written with AI, and stewarded by a person. Direction, architecture,
review, and the decision to merge anything are human, and someone who can say
why the code is there answers for it when it turns out to be wrong.

That is said here rather than left to be inferred from the commit history.
Judge it the way you would judge any dependency you are thinking of taking on:
read the source, run the tests, point it at the thing you actually need to
build. Where it falls short, [open an issue](https://github.com/lumina-rs/fontdf/issues)
and it gets fixed.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or
  <http://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or
  <http://opensource.org/licenses/MIT>)

at your option.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.

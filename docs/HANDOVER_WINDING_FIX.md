# Handover: MSDF Visual Quality Fix

## Current State

The fontdf library has been enhanced with:
- ✅ Error handling (`src/error.rs`) with proper Result types
- ✅ CLI tool (`src/bin/fontdf.rs`) that generates atlases with Bevy-compatible JSON metadata
- ✅ Config validation
- ✅ Shape validation
- ✅ Example programs in `examples/`

**However, the core MSDF generation produces incorrect output.** The visual quality issue needs debugging.

## The Problem

When generating MSDFs from real fonts (tested with JetBrains Mono), the output is fragmented/broken. A preview render of the letter 'R' showed inverted/fragmented regions instead of a clean glyph shape.

## What Was Attempted

1. **Sign convention fix**: The signed distance calculation in `src/math/segment.rs` uses cross products to determine inside/outside. The sign convention was investigated.

2. **Winding-aware signed distance**: Implemented proper winding detection:
   - `Contour` now caches winding direction (`cached_winding` field)
   - `Contour::signed_distance()` adjusts sign based on winding (CW vs CCW)
   - Generator pre-computes winding for all contours before generation

3. **All 57 unit tests pass** after these changes, but the visual output still needs verification.

## Key Files to Investigate

1. **`src/math/segment.rs`** (lines 160-167, 338-342, 554-558):
   - Signed distance calculation for Line, Quadratic, Cubic segments
   - Cross product determines sign: `cross >= 0.0` → negative distance (inside for CCW)

2. **`src/math/contour.rs`** (lines 241-275):
   - `signed_distance()` method adjusts sign based on winding
   - For CW contours, the sign is flipped

3. **`src/core/generator.rs`** (lines 30-34):
   - Pre-computes winding before generation

4. **`src/ttf_parser_bridge.rs`**:
   - Check if coordinate system or winding from ttf-parser matches expectations

## Likely Root Causes

1. **TrueType coordinate system mismatch**: TrueType uses Y-up with clockwise outer contours. The winding detection or sign adjustment might be backwards.

2. **The shoelace formula in `Contour::compute_winding()`** (line 211-230) might interpret the sign incorrectly for font coordinate systems.

3. **Edge coloring issues**: The fragmented MSDF colors in `render_preview_msdf.png` suggested edge coloring might also have problems.

## How to Test

```bash
# Run unit tests
cargo test --all-features

# Generate a preview (creates render_preview_*.png files)
cargo run --example render_preview --features "ttf-parser image"

# Generate atlas via CLI
cargo run --features cli -- --font tests/fonts/JetBrainsMono-Regular.ttf --output /tmp/test.png --metadata /tmp/test.json
```

## Debugging Suggestions

1. **Add debug output** to `Contour::signed_distance()` to print:
   - The computed winding for each contour
   - Whether sign is being flipped
   - Sample distance values at known points

2. **Test with a simple shape**: Create a clockwise square manually and verify the signed distance is correct at center (should be negative = inside).

3. **Compare with msdfgen**: If you have the original msdfgen tool, generate an MSDF of the same glyph and compare the raw RGB values.

4. **Check the winding of font contours**: Print the winding of each contour from a real font glyph to see if it matches expectations (outer = CW, holes = CCW for TrueType).

## Reference

The sign convention should be:
- **Positive distance** = outside the shape
- **Negative distance** = inside the shape

For TrueType fonts:
- Outer contours are **clockwise** (Y-up coordinates)
- Holes are **counter-clockwise**

The cross product `tangent × to_point`:
- Positive = point is to the LEFT of the edge direction
- For CCW contours: left = inside = negative distance
- For CW contours: left = outside = positive distance (so we flip)

## Remaining Tasks

1. **Fix the visual output** - the core issue
2. Create visual test suite with golden images
3. Add criterion benchmarks
4. Documentation updates

## Test Font Location

```
tests/fonts/JetBrainsMono-Regular.ttf
```

Downloaded from: https://github.com/JetBrains/JetBrainsMono/raw/master/fonts/ttf/JetBrainsMono-Regular.ttf

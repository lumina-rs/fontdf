//! Reconstruction error of an MSDF, measured against the source outline.
//!
//! Error correction is the one part of MSDF generation with no natural unit
//! test: it is meant to remove artifacts that only appear once a shader
//! interpolates the field and takes the median. This harness does what the
//! shader does — supersample the generated bitmap, reconstruct inside/outside
//! from the interpolated median, and compare against the outline the bitmap was
//! generated from.
//!
//! Two numbers come out, and the split is the point:
//!
//! * **interior** — samples reconstructed on the wrong side of the outline while
//!   more than a texel from it. These are artifacts: spurious holes at sharp
//!   inner corners, detached blobs. Error correction exists to drive this to
//!   zero. Nothing else in the suite measures it.
//! * **edge** — wrong-side samples within a texel of the outline. Some of this
//!   is unavoidable (the field is quantized to 8 bits and sampled at finite
//!   resolution), but *rounding off a sharp corner also lands here*. An error
//!   correction pass that lowers `interior` by flattening corners raises `edge`,
//!   so the two have to be read together.
//!
//! ```bash
//! cargo run --release --example ec_quality --features "ttf-parser"
//! cargo run --release --example ec_quality --features "ttf-parser" -- tests/fonts/InterVariable.ttf
//! ```

// Grid indices, texel counts and sample coordinates convert between f32, u32
// and isize throughout. Every one is bounded by a bitmap dimension and clamped
// at the point of use; a measurement harness is not where saturating-cast
// ceremony earns its keep.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap
)]

use fontdf::ttf_parser_bridge::TtfFontSource;
use fontdf::{Bitmap, DistanceFieldFormat, FontSource, MsdfConfig, MsdfGenerator, Point2, Shape};

/// Supersampling factor per texel axis. 4 means each texel is probed 16 times.
const SUPERSAMPLE: u32 = 4;

/// Glyphs with sharp inner corners, where MSDF artifacts live, plus round and
/// thin-stemmed ones so a correction pass that damages curves shows up too.
const GLYPHS: &str = "XWMAKNVZ4&%@EHTZkxyw#$*8BRPgaeso";

/// Texel grids to measure at. Small sizes are where artifacts bite.
const SIZES: &[u32] = &[16, 24, 32, 48];

/// How far from a corner, in texels, still counts as that corner's neighbourhood.
const CORNER_RADIUS: f32 = 2.0;

/// Tangent turn above which a junction counts as a corner. Matches the default
/// the edge colouring uses to decide where to change channel.
const CORNER_ANGLE: f32 = std::f32::consts::PI * 3.0 / 180.0;

#[derive(Default, Clone, Copy)]
struct Stats {
    samples: u64,
    /// Samples lying within a texel of the true outline, away from any corner.
    /// The smooth figure is normalised by this rather than by `samples`, because
    /// the band grows with the boundary length while the empty margin around the
    /// glyph does not -- dividing by every sample would just measure padding.
    smooth_band: u64,
    /// Samples within `CORNER_RADIUS` texels of a corner of the outline. This is
    /// the only place a multi-channel field differs from a single-channel one,
    /// so it is the only place error correction can be judged.
    corner_band: u64,
    interior_wrong: u64,
    smooth_wrong: u64,
    corner_wrong: u64,
}

impl Stats {
    fn add(&mut self, other: Stats) {
        self.samples += other.samples;
        self.smooth_band += other.smooth_band;
        self.corner_band += other.corner_band;
        self.interior_wrong += other.interior_wrong;
        self.smooth_wrong += other.smooth_wrong;
        self.corner_wrong += other.corner_wrong;
    }

    /// Wrong-side samples per million of all samples, away from the outline.
    fn interior_ppm(&self) -> f64 {
        if self.samples == 0 {
            return 0.0;
        }
        self.interior_wrong as f64 * 1.0e6 / self.samples as f64
    }

    /// Percentage of the smooth part of the outline reconstructed wrongly.
    /// A multi-channel field should be no better than a single-channel one here.
    fn smooth_pct(&self) -> f64 {
        if self.smooth_band == 0 {
            return 0.0;
        }
        self.smooth_wrong as f64 * 100.0 / self.smooth_band as f64
    }

    /// Percentage of the corner neighbourhoods reconstructed wrongly. This is
    /// the number MSDF exists to lower.
    fn corner_pct(&self) -> f64 {
        if self.corner_band == 0 {
            return 0.0;
        }
        self.corner_wrong as f64 * 100.0 / self.corner_band as f64
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let paths: Vec<String> = if args.is_empty() {
        vec![
            "tests/fonts/SourceSans3-Regular.otf".to_string(),
            "tests/fonts/JetBrainsMono-Regular.ttf".to_string(),
        ]
    } else {
        args
    };

    let mut grand = Stats::default();

    for path in &paths {
        let data = std::fs::read(path)?;
        let face = ttf_parser::Face::parse(&data, 0)?;
        let font = TtfFontSource::new(&face);

        println!("\n{path}");
        println!(
            "  {:<5} | {:>9} {:>9} {:>7} | {:>9} {:>9} | {:>10}   worst glyphs",
            "size", "sdf cnr", "msdf cnr", "gain", "sdf smth", "msdf smth", "interior"
        );

        for &size in SIZES {
            let mut msdf_total = Stats::default();
            let mut sdf_total = Stats::default();
            // Keep the handful of worst offenders so a regression names a glyph
            // rather than just moving a number.
            let mut worst: Vec<(u64, char)> = Vec::new();

            for ch in GLYPHS.chars() {
                let Some(gid) = font.glyph_id(ch) else {
                    continue;
                };
                let Some(outline) = font.outline(gid) else {
                    continue;
                };
                if outline.contours.is_empty() {
                    continue;
                }

                for format in [DistanceFieldFormat::Sdf, DistanceFieldFormat::Msdf] {
                    // generate() colours edges in place, so each format needs a
                    // shape of its own.
                    let mut shape = outline.clone();
                    let config = MsdfConfig {
                        width: size,
                        height: size,
                        range: 4.0,
                        format,
                        ..Default::default()
                    };

                    let generated = MsdfGenerator::new().generate(&mut shape, &config);
                    let stats = measure(&shape, &generated.bitmap, &config, &generated);

                    if format == DistanceFieldFormat::Msdf {
                        if stats.interior_wrong > 0 {
                            worst.push((stats.interior_wrong, ch));
                        }
                        msdf_total.add(stats);
                    } else {
                        sdf_total.add(stats);
                    }
                }
            }

            worst.sort_unstable_by_key(|&(count, _)| std::cmp::Reverse(count));
            let named: Vec<String> = worst
                .iter()
                .take(5)
                .map(|(count, ch)| format!("{ch}:{count}"))
                .collect();

            // How much sharper MSDF is than a plain SDF at the corners. This is
            // the whole reason MSDF exists; if it sits near 1.00x the
            // multi-channel field is not buying anything.
            let gain = if msdf_total.corner_pct() > 0.0 {
                sdf_total.corner_pct() / msdf_total.corner_pct()
            } else {
                f64::INFINITY
            };

            println!(
                "  {:<5} | {:>8.3}% {:>8.3}% {:>6.2}x | {:>8.3}% {:>8.3}% | {:>6.1} ppm   {}",
                size,
                sdf_total.corner_pct(),
                msdf_total.corner_pct(),
                gain,
                sdf_total.smooth_pct(),
                msdf_total.smooth_pct(),
                msdf_total.interior_ppm(),
                named.join(" ")
            );
            grand.add(msdf_total);
        }
    }

    println!(
        "\nTOTAL (msdf)  corner {:.3}%   smooth {:.3}%   interior {:.1} ppm   ({} samples)",
        grand.corner_pct(),
        grand.smooth_pct(),
        grand.interior_ppm(),
        grand.samples
    );
    Ok(())
}

/// Reconstruct the shape from the bitmap the way a shader would, and count the
/// samples that land on the wrong side of the real outline, split by where they
/// fall relative to the outline's corners.
fn measure(
    shape: &Shape,
    bitmap: &Bitmap,
    config: &MsdfConfig,
    generated: &fontdf::GeneratedBitmap,
) -> Stats {
    let (w, h) = (config.width, config.height);
    let inv_scale = 1.0 / generated.scale;
    let index = shape.index();

    let gw = (w * SUPERSAMPLE) as usize;
    let gh = (h * SUPERSAMPLE) as usize;
    let Some(cells) = gw.checked_mul(gh) else {
        return Stats::default();
    };

    let mut truth = vec![false; cells];
    let mut recon = vec![false; cells];

    for gy in 0..gh {
        for gx in 0..gw {
            // Continuous texel coordinates, matching the generator's sampling:
            // texel (x, y) is probed at (x + 0.5, y + 0.5).
            let fx = (gx as f32 + 0.5) / SUPERSAMPLE as f32;
            let fy = (gy as f32 + 0.5) / SUPERSAMPLE as f32;

            // The generator flips Y: bitmap row 0 is the top of the glyph.
            let sx = (fx - generated.translate_x) * inv_scale;
            let sy = (h as f32 - fy - generated.translate_y) * inv_scale;

            let inside = shape.contains_point_indexed(Point2::new(sx, sy), &index);

            // 127.5/255 is the encoded zero crossing; above it is inside.
            // A single-channel SDF has no median to take.
            let value = if bitmap.channels() == 1 {
                sample_bilinear(bitmap, fx, fy, 0)
            } else {
                let r = sample_bilinear(bitmap, fx, fy, 0);
                let g = sample_bilinear(bitmap, fx, fy, 1);
                let b = sample_bilinear(bitmap, fx, fy, 2);
                median(r, g, b)
            };
            let reconstructed = value > 127.5;

            let cell = gy * gw + gx;
            if let Some(slot) = truth.get_mut(cell) {
                *slot = inside;
            }
            if let Some(slot) = recon.get_mut(cell) {
                *slot = reconstructed;
            }
        }
    }

    // Stamp a disk into a mask around every corner, rather than testing each
    // sample against every corner: glyphs have few corners and the grid is large.
    let mut near_corner = vec![false; cells];
    let radius_samples = CORNER_RADIUS * SUPERSAMPLE as f32;
    for corner in corners(shape) {
        let fx = corner.x * generated.scale + generated.translate_x;
        let fy = h as f32 - (corner.y * generated.scale + generated.translate_y);
        let cx = fx * SUPERSAMPLE as f32 - 0.5;
        let cy = fy * SUPERSAMPLE as f32 - 0.5;

        let lo_x = (cx - radius_samples).floor().max(0.0) as usize;
        let hi_x = ((cx + radius_samples).ceil() as isize).clamp(0, gw as isize - 1) as usize;
        let lo_y = (cy - radius_samples).floor().max(0.0) as usize;
        let hi_y = ((cy + radius_samples).ceil() as isize).clamp(0, gh as isize - 1) as usize;

        for gy in lo_y..=hi_y {
            for gx in lo_x..=hi_x {
                let dx = gx as f32 - cx;
                let dy = gy as f32 - cy;
                if dx * dx + dy * dy <= radius_samples * radius_samples {
                    if let Some(slot) = near_corner.get_mut(gy * gw + gx) {
                        *slot = true;
                    }
                }
            }
        }
    }

    // A sample counts as "at the outline" if the true coverage changes anywhere
    // within one texel of it. Everything else is interior, where a disagreement
    // can only be an artifact.
    let radius = SUPERSAMPLE as isize;
    let mut stats = Stats::default();

    for gy in 0..gh {
        for gx in 0..gw {
            let cell = gy * gw + gx;
            let (Some(&truth_here), Some(&recon_here)) = (truth.get(cell), recon.get(cell)) else {
                continue;
            };
            stats.samples += 1;

            let mut at_outline = false;
            'scan: for dy in -radius..=radius {
                for dx in -radius..=radius {
                    let ny = gy as isize + dy;
                    let nx = gx as isize + dx;
                    if ny < 0 || nx < 0 || ny >= gh as isize || nx >= gw as isize {
                        continue;
                    }
                    if truth.get(ny as usize * gw + nx as usize) != Some(&truth_here) {
                        at_outline = true;
                        break 'scan;
                    }
                }
            }

            let at_corner = at_outline && near_corner.get(cell) == Some(&true);
            if at_corner {
                stats.corner_band += 1;
            } else if at_outline {
                stats.smooth_band += 1;
            }

            if truth_here == recon_here {
                continue;
            }
            if at_corner {
                stats.corner_wrong += 1;
            } else if at_outline {
                stats.smooth_wrong += 1;
            } else {
                stats.interior_wrong += 1;
            }
        }
    }

    stats
}

/// Median of three, the value a shader takes from an MSDF.
fn median(a: f32, b: f32, c: f32) -> f32 {
    a.max(b).min(a.min(b).max(c))
}

/// Bilinear sample of one channel, in the same continuous texel space the
/// generator writes: texel centres sit at integer + 0.5.
fn sample_bilinear(bitmap: &Bitmap, fx: f32, fy: f32, channel: usize) -> f32 {
    let (w, h) = (bitmap.width(), bitmap.height());
    if w == 0 || h == 0 {
        return 0.0;
    }

    let u = fx - 0.5;
    let v = fy - 0.5;
    let x0 = u.floor();
    let y0 = v.floor();
    let tx = u - x0;
    let ty = v - y0;

    let clamp_x = |x: f32| x.clamp(0.0, (w - 1) as f32) as u32;
    let clamp_y = |y: f32| y.clamp(0.0, (h - 1) as f32) as u32;

    let (xa, xb) = (clamp_x(x0), clamp_x(x0 + 1.0));
    let (ya, yb) = (clamp_y(y0), clamp_y(y0 + 1.0));

    let p00 = f32::from(bitmap.get_channel(xa, ya, channel));
    let p10 = f32::from(bitmap.get_channel(xb, ya, channel));
    let p01 = f32::from(bitmap.get_channel(xa, yb, channel));
    let p11 = f32::from(bitmap.get_channel(xb, yb, channel));

    let top = p00 + (p10 - p00) * tx;
    let bottom = p01 + (p11 - p01) * tx;
    top + (bottom - top) * ty
}

/// Corner positions of an outline, in shape coordinates.
///
/// A junction is a corner when the outgoing tangent turns away from the incoming
/// one by more than [`CORNER_ANGLE`] -- the same test the edge colouring uses to
/// decide it must switch channels, so these are exactly the places the three
/// channels are meant to disagree.
fn corners(shape: &Shape) -> Vec<Point2> {
    let mut out = Vec::new();
    for contour in &shape.contours {
        let n = contour.edges.len();
        if n < 2 {
            continue;
        }
        for i in 0..n {
            let Some(edge) = contour.edges.get(i) else {
                continue;
            };
            let Some(next) = contour.edges.get((i + 1) % n) else {
                continue;
            };
            let incoming = edge.direction(1.0);
            let outgoing = next.direction(0.0);
            let (a, b) = (incoming.normalize_or_zero(), outgoing.normalize_or_zero());
            if a == fontdf::Vec2::ZERO || b == fontdf::Vec2::ZERO {
                continue;
            }
            // cross and dot give a signed turn; only its magnitude matters here.
            let turn = a.perp_dot(b).abs().atan2(a.dot(b));
            if turn.abs() > CORNER_ANGLE {
                out.push(edge.end());
            }
        }
    }
    out
}

//! MSDF error correction.
//!
//! A multi-channel field stores three distances per texel and a shader takes
//! their median. Between two adjacent texels the median is piecewise linear,
//! with a breakpoint wherever two channels cross and swap which of them is the
//! middle one. At such a breakpoint the median can leave the interval spanned
//! by the medians at either end -- and if it leaves it far enough to cross the
//! threshold, the shader sees an edge that the outline does not have: a bright
//! sliver at a sharp inner corner, a pinhole in a thin stem.
//!
//! That excursion is the artifact, and it is the whole of what this module
//! looks for. Note where it is *not*: a corner. At a corner the median
//! deliberately disagrees with the true distance -- reconstructing the crease
//! from two edges' extensions is the entire reason the field has three channels
//! ([`Segment::pseudo_distance`](crate::math::Segment::pseudo_distance)). A test
//! that flagged "median far from true distance" would therefore condemn every
//! corner in the glyph and flatten exactly what the extra channels bought.
//! Between two adjacent texels the median stays monotone across a corner, so
//! the excursion test does not fire there.
//!
//! Correcting a texel means setting its three channels to their median. That
//! removes every breakpoint on the segments leaving it, because channels that
//! start out equal cross only at the far endpoint.
//!
//! Follows the algorithm in Chlumský's thesis, §4.4.3.

use super::bitmap::Bitmap;
use super::generator::median;
use crate::math::{Point2, Shape, ShapeIndex};

/// How hard to look, and whether to consult the outline before acting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum ErrorCorrectionMode {
    /// Leave the field alone.
    Disabled,
    /// Correct every spurious edge found, without consulting the outline.
    ///
    /// Cheap, and right almost everywhere. It can flatten a genuinely thin
    /// feature -- a hairline serif narrower than a texel -- because from the
    /// field alone that is indistinguishable from an artifact.
    Indiscriminate,
    /// Ask the outline whether the edge is real before removing it.
    ///
    /// Costs one distance query per candidate, which is a small fraction of
    /// generating the field in the first place, and keeps sub-texel features
    /// that [`Indiscriminate`](Self::Indiscriminate) would erase.
    #[default]
    EdgePriority,
}

/// Configuration for error correction.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct ErrorCorrectionConfig {
    /// Whether to consult the outline before correcting.
    pub mode: ErrorCorrectionMode,
    /// Excursions shallower than this, as a fraction of the field's range, are
    /// left alone. An 8-bit field quantises to 1/255 of twice the range, so
    /// anything near that is the encoding talking, not the geometry.
    pub min_deviation: f32,
}

impl Default for ErrorCorrectionConfig {
    fn default() -> Self {
        Self {
            mode: ErrorCorrectionMode::default(),
            // ~2.5 quantisation steps of an 8-bit encoding.
            min_deviation: 0.02,
        }
    }
}

impl ErrorCorrectionConfig {
    /// Create a new error correction config with the given mode and default deviation threshold.
    pub fn new(mode: ErrorCorrectionMode) -> Self {
        Self {
            mode,
            ..Self::default()
        }
    }

    /// Set the error correction mode.
    pub fn with_mode(mut self, mode: ErrorCorrectionMode) -> Self {
        self.mode = mode;
        self
    }

    /// Set the minimum excursion threshold as a fraction of the distance field range.
    pub fn with_min_deviation(mut self, min_deviation: f32) -> Self {
        self.min_deviation = min_deviation;
        self
    }
}

/// The outline, and the mapping from texels onto it.
///
/// Error correction runs on the encoded bitmap, after the generator has
/// finished, so it has to be able to get back to the geometry to ask whether an
/// edge it found is real.
pub(crate) struct OutlineProbe<'a> {
    pub shape: &'a Shape,
    pub index: &'a ShapeIndex,
    /// Pixels per shape unit.
    pub scale: f32,
    /// Where shape x=0 and y=0 land, in texels.
    pub translate_x: f32,
    pub translate_y: f32,
    /// Needed to undo the generator's Y flip.
    pub height: u32,
}

impl OutlineProbe<'_> {
    /// Signed distance from a continuous texel position to the outline, in
    /// pixels, inside positive -- the same units and sign as the decoded field.
    fn signed_distance(&self, fx: f32, fy: f32) -> f32 {
        let inv_scale = 1.0 / self.scale;
        let sx = (fx - self.translate_x) * inv_scale;
        let sy = (self.height as f32 - fy - self.translate_y) * inv_scale;
        let point = Point2::new(sx, sy);

        let inside = self.shape.contains_point_indexed(point, self.index);
        let distance = super::generator::min_abs_distance(self.shape, self.index, point);
        let signed = if inside { distance } else { -distance };
        signed * self.scale
    }
}

/// Apply error correction to an MSDF or MTSDF bitmap.
///
/// `range` is the field's range in pixels, needed to decode the stored bytes
/// back to distances. `outline` may be `None`, which forces
/// [`ErrorCorrectionMode::Indiscriminate`] behaviour.
pub(crate) fn correct_errors(
    bitmap: &mut Bitmap,
    range: f32,
    outline: Option<&OutlineProbe<'_>>,
    config: &ErrorCorrectionConfig,
) {
    if config.mode == ErrorCorrectionMode::Disabled {
        return;
    }

    let width = bitmap.width();
    let height = bitmap.height();
    if bitmap.channels() < 3 || width < 2 || height < 2 {
        return;
    }

    let Some(stencil_size) = (width as usize).checked_mul(height as usize) else {
        return;
    };
    let mut stencil = vec![false; stencil_size];

    let consult_outline = config.mode == ErrorCorrectionMode::EdgePriority && outline.is_some();

    // Detection reads the field and writes only the stencil, so every texel is
    // tested against the field as the generator left it. Correcting as we went
    // would let one fix mask the next.
    //
    // Right, down and both diagonals reach every neighbouring pair exactly once
    // over the whole pass.
    const NEIGHBOURS: [(i32, i32); 4] = [(1, 0), (0, 1), (1, 1), (-1, 1)];

    for y in 0..height {
        for x in 0..width {
            let here = decode_texel(bitmap, x, y, range);

            for (dx, dy) in NEIGHBOURS {
                let (Some(nx), Some(ny)) =
                    (checked_offset(x, dx, width), checked_offset(y, dy, height))
                else {
                    continue;
                };
                let there = decode_texel(bitmap, nx, ny, range);

                let Some(t) = spurious_edge(here, there, config.min_deviation * range) else {
                    continue;
                };

                if consult_outline {
                    // Where along the segment the false edge sits, in texels.
                    let fx = (x as f32 + 0.5) + t * (nx as f32 - x as f32);
                    let fy = (y as f32 + 0.5) + t * (ny as f32 - y as f32);
                    if let Some(probe) = outline {
                        let truth = probe.signed_distance(fx, fy);
                        let excursion = median_at(here, there, t);
                        // The outline agrees an edge belongs here, so the
                        // excursion is a feature, not an artifact.
                        if (truth > 0.0) == (excursion > 0.0) {
                            continue;
                        }
                    }
                }

                if let Some(marked) = stencil.get_mut(y as usize * width as usize + x as usize) {
                    *marked = true;
                }
                break;
            }
        }
    }

    for y in 0..height {
        for x in 0..width {
            if stencil.get(y as usize * width as usize + x as usize) == Some(&true) {
                flatten_to_median(bitmap, x, y);
            }
        }
    }
}

/// `base + offset`, if it lands inside `limit`.
#[inline]
fn checked_offset(base: u32, offset: i32, limit: u32) -> Option<u32> {
    let value = base.checked_add_signed(offset)?;
    (value < limit).then_some(value)
}

/// The three channel distances at a texel, decoded to pixels.
#[inline]
fn decode_texel(bitmap: &Bitmap, x: u32, y: u32, range: f32) -> [f32; 3] {
    [
        Bitmap::decode_distance(bitmap.get_channel(x, y, 0), range),
        Bitmap::decode_distance(bitmap.get_channel(x, y, 1), range),
        Bitmap::decode_distance(bitmap.get_channel(x, y, 2), range),
    ]
}

/// The median of the linear interpolation between two texels, at parameter `t`.
#[inline]
fn median_at(a: [f32; 3], b: [f32; 3], t: f32) -> f32 {
    median(
        a[0] + t * (b[0] - a[0]),
        a[1] + t * (b[1] - a[1]),
        a[2] + t * (b[2] - a[2]),
    )
}

/// Does the median cross the threshold *between* these two texels while both
/// ends sit on the same side of it?
///
/// Returns where, if so. A crossing with the ends on opposite sides is the real
/// edge between them and is left alone.
fn spurious_edge(a: [f32; 3], b: [f32; 3], min_deviation: f32) -> Option<f32> {
    let m_start = median(a[0], a[1], a[2]);
    let m_end = median(b[0], b[1], b[2]);

    // Ends disagree: there is a genuine edge on this segment.
    if (m_start > 0.0) != (m_end > 0.0) {
        return None;
    }
    let outside = m_start <= 0.0;

    // The median is linear except where two channels swap places, so those
    // crossings are the only interior points that can hold an extremum.
    const PAIRS: [(usize, usize); 3] = [(0, 1), (1, 2), (0, 2)];
    let mut worst: Option<(f32, f32)> = None;

    for (i, j) in PAIRS {
        let (Some(&ai), Some(&aj), Some(&bi), Some(&bj)) = (a.get(i), a.get(j), b.get(i), b.get(j))
        else {
            continue;
        };
        let start_gap = ai - aj;
        let end_gap = bi - bj;
        let denominator = start_gap - end_gap;
        if denominator.abs() < 1e-12 {
            continue;
        }
        let t = start_gap / denominator;
        if !(t > 0.0 && t < 1.0) {
            continue;
        }

        let m = median_at(a, b, t);
        // Same side as the ends: no false edge here.
        if (m <= 0.0) == outside {
            continue;
        }
        // How far past the threshold it goes. A shallow excursion is the 8-bit
        // encoding rounding, not a feature of the geometry.
        let depth = m.abs();
        if depth < min_deviation {
            continue;
        }
        if worst.is_none_or(|(_, d)| depth > d) {
            worst = Some((t, depth));
        }
    }

    worst.map(|(t, _)| t)
}

/// Collapse a texel's three channels onto their median.
fn flatten_to_median(bitmap: &mut Bitmap, x: u32, y: u32) {
    let r = f32::from(bitmap.get_channel(x, y, 0));
    let g = f32::from(bitmap.get_channel(x, y, 1));
    let b = f32::from(bitmap.get_channel(x, y, 2));
    // The median of three values already in u8 range stays in u8 range.
    let med = crate::core::bitmap::to_u8_clamped(median(r, g, b));

    bitmap.set_channel(x, y, 0, med);
    bitmap.set_channel(x, y, 1, med);
    bitmap.set_channel(x, y, 2, med);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config::DistanceFieldFormat;

    /// Channel values around a texel pair whose median crosses the threshold in
    /// between while both ends read as outside. This is the artifact: a shader
    /// interpolating across it draws a sliver of glyph where the outline has
    /// none.
    ///
    /// Note what it takes to build one. Interpolating between two negative
    /// values never leaves the negatives, so an excursion is only possible when
    /// channels straddle the threshold and swap which of them is the median
    /// partway across. Here the outer two channels trade places at the midpoint
    /// and both are positive there, while at each end one of them is outvoted.
    const FALSE_EDGE_START: [f32; 3] = [1.0, -0.1, -0.2];
    const FALSE_EDGE_END: [f32; 3] = [-0.2, -0.1, 1.0];

    #[test]
    fn finds_a_median_excursion_between_two_outside_texels() {
        let t = spurious_edge(FALSE_EDGE_START, FALSE_EDGE_END, 0.02)
            .expect("the median crosses the threshold between these");
        assert!(
            t > 0.0 && t < 1.0,
            "crossing must be strictly interior: {t}"
        );
        // Both ends read outside, the middle reads inside: that is the defect.
        assert!(
            median(
                FALSE_EDGE_START[0],
                FALSE_EDGE_START[1],
                FALSE_EDGE_START[2]
            ) < 0.0
        );
        assert!(median(FALSE_EDGE_END[0], FALSE_EDGE_END[1], FALSE_EDGE_END[2]) < 0.0);
        assert!(median_at(FALSE_EDGE_START, FALSE_EDGE_END, t) > 0.0);
    }

    #[test]
    fn ignores_a_real_edge_between_texels() {
        // Ends on opposite sides: the crossing between them is the outline.
        let outside = [-0.5, -0.4, -0.6];
        let inside = [0.5, 0.4, 0.6];
        assert_eq!(spurious_edge(outside, inside, 0.02), None);
    }

    #[test]
    fn ignores_a_monotone_median() {
        // Channels disagree sharply -- one is a long way outside while the
        // median is inside -- which is exactly the state of things near a
        // corner. The median still never leaves the interval its endpoints
        // span, so there is nothing to correct. This is the case that must not
        // fire: if it did, correction would flatten every corner the three
        // channels exist to reconstruct.
        let near = [0.5, 0.3, -1.0];
        let far = [0.6, 0.35, -0.9];
        assert_eq!(spurious_edge(near, far, 0.02), None);
    }

    #[test]
    fn ignores_excursions_shallower_than_the_deviation_floor() {
        // The same shape of defect, but the median only just clears the
        // threshold: at an 8-bit encoding that is rounding, not geometry.
        let start = [0.22, -0.1, -0.2];
        let end = [-0.2, -0.1, 0.22];
        assert!(spurious_edge(start, end, 0.02).is_none());
        // ...and it is found again once the floor is lowered below it.
        assert!(spurious_edge(start, end, 0.0001).is_some());
    }

    #[test]
    fn flattening_a_texel_removes_the_false_edge() {
        // The point of collapsing a texel onto its median: channels that start
        // out equal cannot cross before the far end, so the segment leaving a
        // corrected texel has no interior breakpoint left to hold an excursion.
        let flattened = {
            let m = median(
                FALSE_EDGE_START[0],
                FALSE_EDGE_START[1],
                FALSE_EDGE_START[2],
            );
            [m, m, m]
        };
        assert_eq!(spurious_edge(flattened, FALSE_EDGE_END, 0.02), None);
    }

    #[test]
    fn disabled_mode_leaves_the_field_alone() {
        let mut bitmap = build(4, 4, |x, y| {
            [
                10 + u8::try_from(x).unwrap_or(0),
                200,
                30 + u8::try_from(y).unwrap_or(0),
                255,
            ]
        });
        let before = bitmap.data().to_vec();
        let config = ErrorCorrectionConfig {
            mode: ErrorCorrectionMode::Disabled,
            ..Default::default()
        };
        correct_errors(&mut bitmap, 4.0, None, &config);
        assert_eq!(bitmap.data(), before.as_slice());
    }

    #[test]
    fn uniform_channels_are_left_alone() {
        // Nothing to correct where the three channels already agree: there is
        // no breakpoint anywhere, so no excursion can exist.
        let mut bitmap = build(4, 4, |_, _| [200, 200, 200, 200]);
        let before = bitmap.data().to_vec();
        correct_errors(&mut bitmap, 4.0, None, &ErrorCorrectionConfig::default());
        assert_eq!(bitmap.data(), before.as_slice());
    }

    #[test]
    fn a_bitmap_too_small_to_have_neighbours_is_not_touched() {
        let mut bitmap = Bitmap::new(1, 1, DistanceFieldFormat::Mtsdf);
        correct_errors(&mut bitmap, 4.0, None, &ErrorCorrectionConfig::default());
    }

    #[test]
    fn indiscriminate_mode_corrects_without_an_outline() {
        // Two rows of the false-edge pair, so the pass has neighbours to work
        // with, and no geometry to consult.
        let encode = |v: [f32; 3]| {
            [
                Bitmap::encode_distance(v[0], 4.0),
                Bitmap::encode_distance(v[1], 4.0),
                Bitmap::encode_distance(v[2], 4.0),
                255,
            ]
        };
        let mut bitmap = build(2, 2, |x, _| {
            encode(if x == 0 {
                FALSE_EDGE_START
            } else {
                FALSE_EDGE_END
            })
        });

        // The defect survives the round trip through 8 bits, or the test would
        // be proving nothing.
        assert!(
            spurious_edge(
                decode_texel(&bitmap, 0, 0, 4.0),
                decode_texel(&bitmap, 1, 0, 4.0),
                0.02
            )
            .is_some()
        );

        let config = ErrorCorrectionConfig {
            mode: ErrorCorrectionMode::Indiscriminate,
            ..Default::default()
        };
        correct_errors(&mut bitmap, 4.0, None, &config);

        assert_eq!(
            spurious_edge(
                decode_texel(&bitmap, 0, 0, 4.0),
                decode_texel(&bitmap, 1, 0, 4.0),
                0.02
            ),
            None,
            "the false edge should be gone"
        );
    }

    /// The invariant the whole module exists to establish, checked over a real
    /// generated field rather than hand-built numbers: once correction has run,
    /// no pair of neighbouring texels has a median that crosses the threshold
    /// between them while both ends agree.
    ///
    /// Stated unconditionally, this is [`ErrorCorrectionMode::Indiscriminate`]'s
    /// guarantee. The default mode holds a weaker one deliberately -- it keeps a
    /// crossing the outline confirms is a real sub-texel feature -- so asserting
    /// the strong form here would be asserting that the outline is never
    /// consulted.
    ///
    /// A star is the useful shape here -- five sharp convex points and five
    /// sharp concave notches, which is where multi-channel artifacts live.
    #[test]
    fn a_generated_star_has_no_false_edges_left() {
        use crate::core::{MsdfConfig, MsdfGenerator};
        use crate::math::{Contour, Point2, Shape};

        let mut contour = Contour::new();
        let (outer, inner, centre) = (30.0f32, 12.0f32, Point2::new(32.0, 32.0));
        let points: Vec<Point2> = (0..10)
            .map(|i| {
                let radius = if i % 2 == 0 { outer } else { inner };
                let angle = i as f32 * std::f32::consts::PI / 5.0;
                Point2::new(
                    centre.x + radius * angle.cos(),
                    centre.y + radius * angle.sin(),
                )
            })
            .collect();
        for i in 0..points.len() {
            let (Some(&from), Some(&to)) = (points.get(i), points.get((i + 1) % points.len()))
            else {
                continue;
            };
            contour.add_line(from, to);
        }
        let mut shape = Shape::new();
        shape.add_contour(contour);

        for size in [16u32, 24, 32, 48] {
            let config = MsdfConfig {
                width: size,
                height: size,
                range: 4.0,
                format: DistanceFieldFormat::Msdf,
                error_correction: ErrorCorrectionConfig {
                    mode: ErrorCorrectionMode::Indiscriminate,
                    ..Default::default()
                },
                ..Default::default()
            };
            let generated = MsdfGenerator::new().generate(&mut shape.clone(), &config);
            let bitmap = &generated.bitmap;

            for y in 0..bitmap.height() {
                for x in 0..bitmap.width() {
                    let here = decode_texel(bitmap, x, y, config.range);
                    for (dx, dy) in [(1i32, 0i32), (0, 1), (1, 1), (-1, 1)] {
                        let (Some(nx), Some(ny)) = (
                            checked_offset(x, dx, bitmap.width()),
                            checked_offset(y, dy, bitmap.height()),
                        ) else {
                            continue;
                        };
                        let there = decode_texel(bitmap, nx, ny, config.range);
                        assert_eq!(
                            spurious_edge(
                                here,
                                there,
                                ErrorCorrectionConfig::default().min_deviation * config.range
                            ),
                            None,
                            "false edge left at {size}px between ({x}, {y}) and ({nx}, {ny})"
                        );
                    }
                }
            }
        }
    }

    #[allow(clippy::expect_used)]
    fn build(width: u32, height: u32, mut pixel: impl FnMut(u32, u32) -> [u8; 4]) -> Bitmap {
        let mut bitmap = Bitmap::new(width, height, DistanceFieldFormat::Mtsdf);
        for y in 0..height {
            for x in 0..width {
                let value = pixel(x, y);
                for (channel, byte) in value.iter().enumerate() {
                    bitmap.set_channel(x, y, channel, *byte);
                }
            }
        }
        bitmap
    }
}

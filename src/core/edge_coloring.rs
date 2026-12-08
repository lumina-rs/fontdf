//! Edge coloring algorithm for multi-channel SDF generation.
//!
//! In MSDF, each edge segment is assigned a color (R, G, B, or combinations).
//! The key insight is that at corners, all three colors must meet so that
//! the median operation can reconstruct sharp corners.
//!
//! The algorithm:
//! 1. Detect corners (where edge direction changes sharply)
//! 2. Split contours at corners into "edge groups"
//! 3. Assign colors to edge groups such that adjacent groups have different colors
//! 4. At corners, ensure all three colors meet

use crate::math::segment::EdgeColor;
use crate::math::{Contour, Shape, Vec2};
use std::f32::consts::PI;

use super::planarizer::ForcedCorners;

/// Default angle threshold for corner detection (in radians).
/// Approximately 3 degrees, matching msdfgen's default.
pub const DEFAULT_ANGLE_THRESHOLD: f32 = 3.0 * PI / 180.0;

/// Color edges in a shape for MSDF generation.
///
/// Assigns dual-channel RGB colors (`CYAN`, `YELLOW`, `MAGENTA`) to edge segments
/// such that adjacent edge groups meeting at every corner (including the wrap-around
/// corner back to the start of a closed contour) receive distinct colors covering
/// all three RGB channels.
///
/// # Arguments
/// * `shape` - The shape to color (modified in place)
/// * `angle_threshold` - Minimum angle (radians) to consider a corner
pub fn color_edges(shape: &mut Shape, angle_threshold: f32) {
    color_edges_with_forced(shape, angle_threshold, &ForcedCorners::new());
}

/// Color edges in a shape, treating intersection split points in `forced_corners`
/// as additional corners regardless of their geometric angle.
pub(crate) fn color_edges_with_forced(
    shape: &mut Shape,
    angle_threshold: f32,
    forced_corners: &ForcedCorners,
) {
    for (contour_idx, contour) in shape.contours.iter_mut().enumerate() {
        color_contour_edges(contour, contour_idx, angle_threshold, forced_corners);
    }
}

/// Set one edge's colour, ignoring an index the contour does not have.
///
/// The colouring passes below walk corner indices and wrap them modulo the edge
/// count, so the index is always in range for a contour they were derived from;
/// a stale corner list skips the edge instead of taking the process down.
fn set_edge_color(contour: &mut Contour, idx: usize, color: EdgeColor) {
    if let Some(edge) = contour.edges.get_mut(idx) {
        edge.set_color(color);
    }
}

/// Color edges in a single contour.
fn color_contour_edges(
    contour: &mut Contour,
    contour_idx: usize,
    angle_threshold: f32,
    forced_corners: &ForcedCorners,
) {
    if contour.edges.is_empty() {
        return;
    }

    // Single edge contour - give it white (all channels)
    if let [only] = contour.edges.as_mut_slice() {
        only.set_color(EdgeColor::WHITE);
        return;
    }

    // Find corners (indices where angle exceeds threshold or forced by planarizer)
    let corners = find_corner_indices(contour, contour_idx, angle_threshold, forced_corners);

    if corners.is_empty() {
        // No corners - smooth contour, use alternating colors
        color_smooth_contour(contour);
    } else {
        // Has corners - color edge groups between corners
        color_cornered_contour(contour, &corners);
    }
}

/// Find indices of edges that start at corners.
fn find_corner_indices(
    contour: &Contour,
    contour_idx: usize,
    angle_threshold: f32,
    forced_corners: &ForcedCorners,
) -> Vec<usize> {
    let mut corners = Vec::new();

    // The contour is closed, so the edge before the first one is the last one.
    let Some(last) = contour.edges.last() else {
        return corners;
    };
    let predecessors = std::iter::once(last).chain(contour.edges.iter());

    for (i, (prev, edge)) in predecessors.zip(&contour.edges).enumerate() {
        // Direction at end of previous edge
        let dir_prev = prev.direction(1.0);
        // Direction at start of current edge
        let dir_curr = edge.direction(0.0);

        // Check if this edge is a forced corner from intersection resolution
        let is_forced = forced_corners.is_forced(contour_idx, i);

        if is_forced || is_corner(dir_prev, dir_curr, angle_threshold) {
            corners.push(i);
        }
    }

    corners
}

/// Check if the angle between two directions constitutes a corner.
fn is_corner(dir1: Vec2, dir2: Vec2, threshold: f32) -> bool {
    // Use cross product to get signed angle
    let cross = dir1.x * dir2.y - dir1.y * dir2.x;
    let dot = dir1.dot(dir2).clamp(-1.0, 1.0);

    // Angle between directions
    let angle = dot.acos();

    // Also check for direction reversal (cusp)
    let is_cusp = cross.abs() < 1e-6 && dot < 0.0;

    angle > threshold || is_cusp
}

/// Color a smooth contour (no corners) with alternating colors.
fn color_smooth_contour(contour: &mut Contour) {
    // For smooth contours, we need at least 3 colors to avoid MSDF artifacts
    // Use a simple alternating pattern
    let colors = [EdgeColor::CYAN, EdgeColor::MAGENTA, EdgeColor::YELLOW];

    for (edge, color) in contour.edges.iter_mut().zip(colors.into_iter().cycle()) {
        edge.set_color(color);
    }
}

/// Color a contour with corners by assigning dual-channel colors to edge groups.
///
/// Dual-channel colors (`CYAN = G+B`, `YELLOW = R+G`, `MAGENTA = R+B`) ensure
/// that any two distinct adjacent colors cover all three RGB channels at their
/// shared corner.
fn color_cornered_contour(contour: &mut Contour, corners: &[usize]) {
    let n = contour.edges.len();
    let num_corners = corners.len();

    // Teardrop contour (1 corner): split the single group so the incoming and
    // outgoing edges at the corner receive distinct dual-channel colors.
    if let &[corner] = corners {
        if n == 2 {
            set_edge_color(contour, corner, EdgeColor::CYAN);
            set_edge_color(contour, (corner + 1) % n, EdgeColor::YELLOW);
        } else {
            // Walk from `corner` around the loop: first segment CYAN, middle
            // segment(s) WHITE (no seam discontinuity on smooth stretches), last
            // segment YELLOW so YELLOW meets CYAN at the corner.
            let third = (n / 3).max(1);
            for offset in 0..n {
                let color = if offset < third {
                    EdgeColor::CYAN
                } else if offset >= n - third {
                    EdgeColor::YELLOW
                } else {
                    EdgeColor::WHITE
                };
                set_edge_color(contour, (corner + offset) % n, color);
            }
        }
        return;
    }

    // For 2+ corners, cycle through dual-channel colors while preventing the
    // last group from colliding with the first group on wrap-around.
    //
    // A naive modulo-3 cycle assigns CYAN to both group 0 and group (3k), so
    // any contour with 4, 7, 10, ... corners (including every rectangle) gave
    // both edges meeting at corner 0 the same color, collapsing that corner
    // back to a single-channel SDF.
    let group_colors = [EdgeColor::CYAN, EdgeColor::YELLOW, EdgeColor::MAGENTA];
    let first_color = EdgeColor::CYAN;

    for (corner_idx, &start) in corners.iter().enumerate() {
        let color = if corner_idx + 1 == num_corners {
            // Last group meets both the previous group and group 0.
            let prev_color = group_colors
                .get((corner_idx - 1) % group_colors.len())
                .copied()
                .unwrap_or(EdgeColor::CYAN);
            group_colors
                .into_iter()
                .find(|&c| c != prev_color && c != first_color)
                .unwrap_or(EdgeColor::YELLOW)
        } else {
            group_colors
                .get(corner_idx % group_colors.len())
                .copied()
                .unwrap_or(EdgeColor::CYAN)
        };

        // The group ends at the next corner, wrapping back to the first.
        let Some(&end) = corners.get(corner_idx + 1).or_else(|| corners.first()) else {
            continue;
        };

        // Determine the range of edges in this group
        let (head, tail) = if start < end {
            (start..end, 0..0)
        } else {
            // Wrap around
            (start..n, 0..end)
        };

        // Set color for all edges in this group
        for idx in head.chain(tail) {
            set_edge_color(contour, idx, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::{Contour, Point2};

    fn make_square_contour() -> Contour {
        let mut c = Contour::new();
        c.add_line(Point2::new(0.0, 0.0), Point2::new(10.0, 0.0));
        c.add_line(Point2::new(10.0, 0.0), Point2::new(10.0, 10.0));
        c.add_line(Point2::new(10.0, 10.0), Point2::new(0.0, 10.0));
        c.add_line(Point2::new(0.0, 10.0), Point2::new(0.0, 0.0));
        c
    }

    #[test]
    fn test_find_corners_square() {
        let contour = make_square_contour();
        let no_forced = ForcedCorners::new();
        let corners = find_corner_indices(&contour, 0, DEFAULT_ANGLE_THRESHOLD, &no_forced);
        // A square has 4 corners (90 degree angles)
        assert_eq!(corners.len(), 4);
    }

    #[test]
    fn test_color_square() {
        let mut contour = make_square_contour();
        let no_forced = ForcedCorners::new();
        color_contour_edges(&mut contour, 0, DEFAULT_ANGLE_THRESHOLD, &no_forced);

        // Verify all edges have been colored
        for edge in &contour.edges {
            let color = edge.color();
            assert!(color.red || color.green || color.blue);
        }
    }

    #[test]
    fn test_color_single_edge() {
        let mut contour = Contour::new();
        contour.add_line(Point2::new(0.0, 0.0), Point2::new(10.0, 0.0));

        let no_forced = ForcedCorners::new();
        color_contour_edges(&mut contour, 0, DEFAULT_ANGLE_THRESHOLD, &no_forced);

        // Single edge should get white (all channels)
        let color = contour.edges[0].color();
        assert!(color.red && color.green && color.blue);
    }

    #[test]
    fn test_is_corner() {
        // 90 degree corner
        let dir1 = Vec2::new(1.0, 0.0);
        let dir2 = Vec2::new(0.0, 1.0);
        assert!(is_corner(dir1, dir2, DEFAULT_ANGLE_THRESHOLD));

        // Straight line (no corner)
        let dir3 = Vec2::new(1.0, 0.0);
        let dir4 = Vec2::new(1.0, 0.0);
        assert!(!is_corner(dir3, dir4, DEFAULT_ANGLE_THRESHOLD));
    }

    fn assert_every_corner_covers_rgb(contour: &Contour, corners: &[usize]) {
        let n = contour.edges.len();
        for &c in corners {
            let prev = contour.edges[(c + n - 1) % n].color();
            let curr = contour.edges[c].color();
            assert_ne!(
                prev, curr,
                "corner {c} has identical adjacent colors {prev:?}"
            );
            assert!(
                (prev.red || curr.red) && (prev.green || curr.green) && (prev.blue || curr.blue),
                "corner {c} missing RGB channel: prev={prev:?}, curr={curr:?}"
            );
        }
    }

    #[test]
    fn regular_polygons_have_no_wraparound_color_collision() {
        // Especially 4, 7, 10 corners (3k + 1), which a naive modulo-3 cycle breaks at corner 0.
        for sides in [3usize, 4, 5, 6, 7, 8, 10] {
            let mut contour = Contour::new();
            let pts: Vec<Point2> = (0..sides)
                .map(|i| {
                    let a = 2.0 * PI * (i as f32) / (sides as f32);
                    Point2::new(10.0 * a.cos(), 10.0 * a.sin())
                })
                .collect();
            for i in 0..sides {
                contour.add_line(pts[i], pts[(i + 1) % sides]);
            }
            let no_forced = ForcedCorners::new();
            let corners = find_corner_indices(&contour, 0, DEFAULT_ANGLE_THRESHOLD, &no_forced);
            assert_eq!(corners.len(), sides);
            color_contour_edges(&mut contour, 0, DEFAULT_ANGLE_THRESHOLD, &no_forced);
            assert_every_corner_covers_rgb(&contour, &corners);
        }
    }

    #[test]
    fn two_edge_lens_contour_covers_rgb_at_both_corners() {
        // Two quadratic arcs meeting at sharp corners at (0, 0) and (10, 0).
        let mut contour = Contour::new();
        contour.add_quadratic(
            Point2::new(0.0, 0.0),
            Point2::new(5.0, 8.0),
            Point2::new(10.0, 0.0),
        );
        contour.add_quadratic(
            Point2::new(10.0, 0.0),
            Point2::new(5.0, -8.0),
            Point2::new(0.0, 0.0),
        );
        let no_forced = ForcedCorners::new();
        let corners = find_corner_indices(&contour, 0, DEFAULT_ANGLE_THRESHOLD, &no_forced);
        assert_eq!(corners.len(), 2);
        color_contour_edges(&mut contour, 0, DEFAULT_ANGLE_THRESHOLD, &no_forced);
        assert_every_corner_covers_rgb(&contour, &corners);
    }

    #[test]
    fn single_corner_teardrop_covers_rgb_at_corner() {
        // Three arcs joining smoothly at (10, 10) and (0, 20), with one sharp
        // corner at (0, 0): outgoing tangent (+1, 0) vs incoming (+1, -2).
        let mut contour = Contour::new();
        contour.add_quadratic(
            Point2::new(0.0, 0.0),
            Point2::new(10.0, 0.0),
            Point2::new(10.0, 10.0),
        );
        contour.add_quadratic(
            Point2::new(10.0, 10.0),
            Point2::new(10.0, 20.0),
            Point2::new(0.0, 20.0),
        );
        contour.add_quadratic(
            Point2::new(0.0, 20.0),
            Point2::new(-10.0, 20.0),
            Point2::new(0.0, 0.0),
        );
        let no_forced = ForcedCorners::new();
        let corners = find_corner_indices(&contour, 0, DEFAULT_ANGLE_THRESHOLD, &no_forced);
        assert_eq!(corners, vec![0]);
        color_contour_edges(&mut contour, 0, DEFAULT_ANGLE_THRESHOLD, &no_forced);
        assert_every_corner_covers_rgb(&contour, &corners);
    }
}

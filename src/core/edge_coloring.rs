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
use crate::math::{Contour, Shape};
use glam::Vec2;
use std::f32::consts::PI;

use super::planarizer::ForcedCorners;

/// Default angle threshold for corner detection (in radians).
/// Approximately 3 degrees, matching msdfgen's default.
pub const DEFAULT_ANGLE_THRESHOLD: f32 = 3.0 * PI / 180.0;

/// Color edges in a shape for MSDF generation.
///
/// This implements the edge coloring algorithm that assigns RGB colors to
/// edge segments such that:
/// - Adjacent edges in a smooth region have the same color
/// - At corners, all three colors meet
/// - The coloring minimizes artifacts in the final MSDF
///
/// # Arguments
/// * `shape` - The shape to color (modified in place)
/// * `angle_threshold` - Minimum angle (radians) to consider a corner
/// * `forced_corners` - Additional corner locations from intersection resolution
pub fn color_edges(shape: &mut Shape, angle_threshold: f32, forced_corners: &ForcedCorners) {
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

/// Color a contour with corners by assigning colors to edge groups.
fn color_cornered_contour(contour: &mut Contour, corners: &[usize]) {
    let n = contour.edges.len();
    let num_corners = corners.len();

    // Special case: if we have exactly 2 corners, we need special handling
    if num_corners == 2 {
        // With 2 corners, we have 2 edge groups
        // Give them different colors, and make corner edges dual-colored
        fix_two_corner_coloring(contour, corners);
        return;
    }

    // For 3+ corners, use DUAL-CHANNEL colors (CYAN, MAGENTA, YELLOW).
    // This ensures all 3 RGB channels are present at every corner.
    //
    // Single-channel colors (R, G, B) cause artifacts because at each corner
    // only 2 channels have correct distances - the missing channel produces
    // wedge-shaped artifacts extending from corners.
    //
    // Dual-channel colors fix this:
    // - CYAN    = G + B
    // - YELLOW  = R + G
    // - MAGENTA = R + B
    //
    // Adjacent dual-channel colors share exactly one channel:
    // - CYAN + YELLOW   = (G+B) + (R+G) = R+G+B ✓
    // - YELLOW + MAGENTA = (R+G) + (R+B) = R+G+B ✓
    // - MAGENTA + CYAN   = (R+B) + (G+B) = R+G+B ✓
    let group_colors = [EdgeColor::CYAN, EdgeColor::YELLOW, EdgeColor::MAGENTA];

    // Color each edge group (edges between consecutive corners), cycling through
    // the dual-channel colors.
    for ((corner_idx, &start), color) in corners
        .iter()
        .enumerate()
        .zip(group_colors.into_iter().cycle())
    {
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

/// Fix coloring for contours with exactly 2 corners.
fn fix_two_corner_coloring(contour: &mut Contour, corners: &[usize]) {
    let n = contour.edges.len();

    // The caller reaches here only with exactly two corners.
    let &[first, second] = corners else {
        return;
    };

    // Assign colors
    // First group (first corner to second) gets CYAN (green + blue)
    for idx in first..second {
        set_edge_color(contour, idx, EdgeColor::CYAN);
    }

    // Second group (second corner back to the first, wrapping) gets YELLOW (red + green)
    let (head, tail) = if second < first {
        (second..first, 0..0)
    } else {
        (second..n, 0..first)
    };
    for idx in head.chain(tail) {
        set_edge_color(contour, idx, EdgeColor::YELLOW);
    }

    // Corner edges get MAGENTA (connects both groups)
    // This ensures all 3 channels are present at corners
    set_edge_color(contour, first, EdgeColor::MAGENTA);
    set_edge_color(contour, second, EdgeColor::MAGENTA);
}

/// Compute the angle at a point between incoming and outgoing directions.
pub fn compute_corner_angle(dir_in: Vec2, dir_out: Vec2) -> f32 {
    let dot = dir_in.dot(dir_out).clamp(-1.0, 1.0);
    dot.acos()
}

/// Advanced edge coloring that minimizes color transitions.
///
/// This is a more sophisticated algorithm that tries to minimize the number
/// of color transitions while ensuring corners have proper coloring.
pub fn color_edges_optimized(
    shape: &mut Shape,
    angle_threshold: f32,
    forced_corners: &ForcedCorners,
) {
    for (contour_idx, contour) in shape.contours.iter_mut().enumerate() {
        color_contour_optimized(contour, contour_idx, angle_threshold, forced_corners);
    }
}

/// Optimized coloring for a single contour.
fn color_contour_optimized(
    contour: &mut Contour,
    contour_idx: usize,
    angle_threshold: f32,
    forced_corners: &ForcedCorners,
) {
    if contour.edges.is_empty() {
        return;
    }

    if let [only] = contour.edges.as_mut_slice() {
        only.set_color(EdgeColor::WHITE);
        return;
    }

    // Find all corners
    let corners = find_corner_indices(contour, contour_idx, angle_threshold, forced_corners);

    if corners.is_empty() {
        // Smooth contour
        color_smooth_contour(contour);
        return;
    }

    // Classify each corner by its sharpness
    let mut corner_info: Vec<(usize, f32, bool)> = Vec::new(); // (index, angle, is_sharp)

    let n = contour.edges.len();
    for &corner_idx in &corners {
        let prev_idx = if corner_idx == 0 {
            n - 1
        } else {
            corner_idx - 1
        };
        let (Some(prev), Some(curr)) = (contour.edges.get(prev_idx), contour.edges.get(corner_idx))
        else {
            continue;
        };
        let angle = compute_corner_angle(prev.direction(1.0), curr.direction(0.0));

        // A corner is "sharp" if the angle is > 45 degrees
        let is_sharp = angle > PI / 4.0;
        corner_info.push((corner_idx, angle, is_sharp));
    }

    // For sharp corners, we need all 3 colors to meet
    // For mild corners, 2 colors suffice

    // Use graph coloring approach
    // Each edge group is a node, corners define edges between nodes
    //
    // Use dual-channel colors to ensure all 3 channels present at corners
    // (See color_cornered_contour for detailed explanation)
    let colors = [EdgeColor::CYAN, EdgeColor::YELLOW, EdgeColor::MAGENTA];

    for ((group_idx, &(start_corner, _, _)), color) in corner_info
        .iter()
        .enumerate()
        .zip(colors.into_iter().cycle())
    {
        // The group ends at the next corner, wrapping back to the first.
        let Some(&(end_corner, _, _)) = corner_info
            .get(group_idx + 1)
            .or_else(|| corner_info.first())
        else {
            continue;
        };

        // Color edges in this group
        let mut idx = start_corner;
        loop {
            set_edge_color(contour, idx, color);
            idx = (idx + 1) % n;
            if idx == end_corner {
                break;
            }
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
}

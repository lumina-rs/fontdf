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
    if contour.edges.len() == 1 {
        contour.edges[0].set_color(EdgeColor::WHITE);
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
    let n = contour.edges.len();
    let mut corners = Vec::new();

    for i in 0..n {
        let prev_idx = if i == 0 { n - 1 } else { i - 1 };

        // Direction at end of previous edge
        let dir_prev = contour.edges[prev_idx].direction(1.0);
        // Direction at start of current edge
        let dir_curr = contour.edges[i].direction(0.0);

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

    for (i, edge) in contour.edges.iter_mut().enumerate() {
        edge.set_color(colors[i % 3]);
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

    // Color each edge group (edges between consecutive corners)
    for corner_idx in 0..num_corners {
        let start = corners[corner_idx];
        let end = corners[(corner_idx + 1) % num_corners];

        // Determine the range of edges in this group
        let edge_indices: Vec<usize> = if start < end {
            (start..end).collect()
        } else {
            // Wrap around
            (start..n).chain(0..end).collect()
        };

        // Choose color for this group - cycle through dual-channel colors
        let color = group_colors[corner_idx % 3];

        // Set color for all edges in this group
        for &idx in &edge_indices {
            contour.edges[idx].set_color(color);
        }
    }
}

/// Fix coloring for contours with exactly 2 corners.
fn fix_two_corner_coloring(contour: &mut Contour, corners: &[usize]) {
    let n = contour.edges.len();

    // First group: corner[0] to corner[1]
    let start1 = corners[0];
    let end1 = corners[1];

    // Second group: corner[1] to corner[0] (wrapping)
    let start2 = corners[1];
    let end2 = corners[0];

    // Assign colors
    // First group gets CYAN (green + blue)
    for i in start1..end1 {
        contour.edges[i].set_color(EdgeColor::CYAN);
    }

    // Second group gets YELLOW (red + green)
    if start2 < end2 {
        for i in start2..end2 {
            contour.edges[i].set_color(EdgeColor::YELLOW);
        }
    } else {
        for i in start2..n {
            contour.edges[i].set_color(EdgeColor::YELLOW);
        }
        for i in 0..end2 {
            contour.edges[i].set_color(EdgeColor::YELLOW);
        }
    }

    // Corner edges get MAGENTA (connects both groups)
    // This ensures all 3 channels are present at corners
    if !contour.edges.is_empty() {
        // The edge AT each corner position
        contour.edges[corners[0]].set_color(EdgeColor::MAGENTA);
        if corners[1] < contour.edges.len() {
            contour.edges[corners[1]].set_color(EdgeColor::MAGENTA);
        }
    }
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

    if contour.edges.len() == 1 {
        contour.edges[0].set_color(EdgeColor::WHITE);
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
        let dir_in = contour.edges[prev_idx].direction(1.0);
        let dir_out = contour.edges[corner_idx].direction(0.0);
        let angle = compute_corner_angle(dir_in, dir_out);

        // A corner is "sharp" if the angle is > 45 degrees
        let is_sharp = angle > PI / 4.0;
        corner_info.push((corner_idx, angle, is_sharp));
    }

    // For sharp corners, we need all 3 colors to meet
    // For mild corners, 2 colors suffice

    // Use graph coloring approach
    // Each edge group is a node, corners define edges between nodes
    let num_groups = corners.len();

    // Use dual-channel colors to ensure all 3 channels present at corners
    // (See color_cornered_contour for detailed explanation)
    let colors = [EdgeColor::CYAN, EdgeColor::YELLOW, EdgeColor::MAGENTA];

    for (group_idx, &(start_corner, _, _)) in corner_info.iter().enumerate() {
        let end_corner = if group_idx + 1 < num_groups {
            corner_info[group_idx + 1].0
        } else {
            corner_info[0].0
        };

        let color = colors[group_idx % 3];

        // Color edges in this group
        let mut idx = start_corner;
        loop {
            contour.edges[idx].set_color(color);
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

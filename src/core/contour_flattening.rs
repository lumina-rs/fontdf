//! Contour flattening for overlapping same-winding contours.
//!
//! This module handles fonts that use component composition (overlapping filled contours)
//! instead of traditional outline + counter structure. Examples include Apple's San Francisco
//! font where the letter 'A' is composed of three overlapping clockwise contours (left leg,
//! crossbar, right leg) instead of a single outer contour with a triangular hole.
//!
//! # Algorithm
//!
//! For proper MSDF generation with overlapping contours, we need to ensure that:
//! 1. Edge coloring treats cross-contour intersections as color transition points
//! 2. All three color channels (RGB) are present at each intersection
//!
//! This is achieved by:
//! 1. Identifying intersection points between contours (done by planarizer)
//! 2. After per-contour coloring, coordinating colors at cross-contour intersections
//! 3. Ensuring all 3 channels meet at each intersection point

use super::planarizer::ForcedCorners;
use crate::math::segment::EdgeColor;
use crate::math::{Point2, Shape, Winding};

/// Check if a shape has overlapping same-winding contours that need special handling.
///
/// This detects the component composition pattern used by fonts like San Francisco,
/// where multiple clockwise (filled) contours overlap spatially.
pub fn has_overlapping_same_winding_contours(shape: &mut Shape) -> bool {
    // Collect CW contours and check for bounding box overlaps
    let mut cw_contours: Vec<(usize, crate::math::Rect)> = Vec::new();

    for (i, contour) in shape.contours.iter_mut().enumerate() {
        if contour.winding() == Winding::Clockwise {
            cw_contours.push((i, contour.bounds()));
        }
    }

    // Check for overlapping bounding boxes
    for i in 0..cw_contours.len() {
        for j in (i + 1)..cw_contours.len() {
            let (_, bounds_i) = &cw_contours[i];
            let (_, bounds_j) = &cw_contours[j];

            if bounds_i.intersection(bounds_j).is_some() {
                return true;
            }
        }
    }

    false
}

/// Coordinate edge colors at cross-contour intersection points.
///
/// After normal per-contour edge coloring, this function adjusts colors at
/// cross-contour intersections to ensure all three RGB channels meet.
///
/// # Arguments
///
/// * `shape` - The shape with already-colored edges
/// * `forced_corners` - Intersection information from planarizer
///
/// # How it works
///
/// The planarizer identifies where edges from different contours intersect and
/// marks these as forced corners. At each such intersection point, multiple
/// edges from different contours meet. For proper MSDF reconstruction at these
/// points, we need edges with colors that together cover R, G, and B.
///
/// The dual-channel colors (CYAN=G+B, YELLOW=R+G, MAGENTA=R+B) ensure that any
/// two adjacent edges cover all 3 channels. However, if two contours happen to
/// have the same color at their intersection, we need to adjust one of them.
pub fn coordinate_cross_contour_colors(shape: &mut Shape, forced_corners: &ForcedCorners) {
    if forced_corners.is_empty() || shape.contours.len() < 2 {
        return;
    }

    // Group forced corners by their spatial location
    // Corners at the same point (within tolerance) represent cross-contour intersections
    let intersection_groups = group_corners_by_location(shape, forced_corners);

    // For each group of corners at the same location
    for group in intersection_groups {
        if group.len() < 2 {
            continue; // Need at least 2 edges meeting from different contours
        }

        coordinate_colors_at_intersection(shape, &group);
    }
}

/// Represents an edge at a corner location
#[derive(Debug, Clone)]
struct CornerEdge {
    contour_idx: usize,
    edge_idx: usize,
    position: Point2,
}

/// Group forced corners that are at the same spatial location.
fn group_corners_by_location(
    shape: &Shape,
    forced_corners: &ForcedCorners,
) -> Vec<Vec<CornerEdge>> {
    let mut corners: Vec<CornerEdge> = Vec::new();

    for idx in forced_corners.iter() {
        if idx.contour < shape.contours.len() && idx.edge < shape.contours[idx.contour].edges.len()
        {
            let edge = &shape.contours[idx.contour].edges[idx.edge];
            corners.push(CornerEdge {
                contour_idx: idx.contour,
                edge_idx: idx.edge,
                position: edge.start(),
            });
        }
    }

    // Group by spatial proximity
    const TOLERANCE: f32 = 1e-4;
    let mut groups: Vec<Vec<CornerEdge>> = Vec::new();
    let mut used: Vec<bool> = vec![false; corners.len()];

    for i in 0..corners.len() {
        if used[i] {
            continue;
        }

        let mut group = vec![corners[i].clone()];
        used[i] = true;

        for j in (i + 1)..corners.len() {
            if used[j] {
                continue;
            }

            let dist = corners[i].position.distance(corners[j].position);
            if dist < TOLERANCE {
                group.push(corners[j].clone());
                used[j] = true;
            }
        }

        // Only keep groups with edges from different contours
        if group
            .iter()
            .map(|c| c.contour_idx)
            .collect::<std::collections::HashSet<_>>()
            .len()
            > 1
        {
            groups.push(group);
        }
    }

    groups
}

/// Coordinate colors at a single intersection point.
fn coordinate_colors_at_intersection(shape: &mut Shape, group: &[CornerEdge]) {
    // Collect current colors and check coverage
    let mut has_red = false;
    let mut has_green = false;
    let mut has_blue = false;

    // Also collect edges by contour
    let mut edges_by_contour: std::collections::HashMap<usize, Vec<usize>> =
        std::collections::HashMap::new();

    for corner in group {
        let edge = &shape.contours[corner.contour_idx].edges[corner.edge_idx];
        let color = edge.color();

        has_red |= color.red;
        has_green |= color.green;
        has_blue |= color.blue;

        edges_by_contour
            .entry(corner.contour_idx)
            .or_default()
            .push(corner.edge_idx);
    }

    // If all channels are covered, no adjustment needed
    if has_red && has_green && has_blue {
        return;
    }

    // Determine which color would add the missing channels
    let missing_color = match (has_red, has_green, has_blue) {
        (false, _, _) => EdgeColor::MAGENTA, // R+B, adds R
        (_, false, _) => EdgeColor::CYAN,    // G+B, adds G
        (_, _, false) => EdgeColor::YELLOW,  // R+G, adds B
        _ => return,                         // All covered
    };

    // Find an edge to recolor - prefer edges from contours with multiple edges in the group
    let mut best_contour = None;
    let mut best_edge_idx = None;

    for (contour_idx, edge_indices) in &edges_by_contour {
        if edge_indices.len() > 1 {
            // This contour has multiple edges at the intersection
            // Recoloring one won't leave it without color coverage
            best_contour = Some(*contour_idx);
            best_edge_idx = Some(edge_indices[0]);
            break;
        }
    }

    // If no contour has multiple edges, just pick the first
    if best_contour.is_none() {
        if let Some(corner) = group.first() {
            best_contour = Some(corner.contour_idx);
            best_edge_idx = Some(corner.edge_idx);
        }
    }

    // Apply the color adjustment
    if let (Some(c_idx), Some(e_idx)) = (best_contour, best_edge_idx) {
        shape.contours[c_idx].edges[e_idx].set_color(missing_color);
    }
}

/// Identifies contour groups that should be colored together.
///
/// When contours overlap, they effectively form a single visual shape and should
/// be edge-colored as a unit. This function returns groups of contour indices
/// that are connected through overlaps.
pub fn find_connected_contour_groups(shape: &mut Shape) -> Vec<Vec<usize>> {
    let n = shape.contours.len();
    if n == 0 {
        return Vec::new();
    }

    // Build adjacency based on bounding box overlaps
    let mut bounds: Vec<crate::math::Rect> = Vec::with_capacity(n);
    let mut windings: Vec<Winding> = Vec::with_capacity(n);

    for contour in &mut shape.contours {
        bounds.push(contour.bounds());
        windings.push(contour.winding());
    }

    // Union-find to group connected contours
    let mut parent: Vec<usize> = (0..n).collect();

    fn find(parent: &mut [usize], i: usize) -> usize {
        if parent[i] != i {
            parent[i] = find(parent, parent[i]);
        }
        parent[i]
    }

    fn union(parent: &mut [usize], i: usize, j: usize) {
        let pi = find(parent, i);
        let pj = find(parent, j);
        if pi != pj {
            parent[pi] = pj;
        }
    }

    // Connect contours that overlap AND have the same winding
    for i in 0..n {
        for j in (i + 1)..n {
            if windings[i] == windings[j] && bounds[i].intersection(&bounds[j]).is_some() {
                union(&mut parent, i, j);
            }
        }
    }

    // Build groups from union-find
    let mut group_map: std::collections::HashMap<usize, Vec<usize>> =
        std::collections::HashMap::new();
    for i in 0..n {
        let root = find(&mut parent, i);
        group_map.entry(root).or_default().push(i);
    }

    group_map.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Contour;

    fn make_square_contour_cw(x: f32, y: f32, size: f32) -> Contour {
        // Create a clockwise contour using the shoelace formula orientation.
        // For positive area (CW): go up on left, right on top, down on right, left on bottom
        // Path: bottom-left -> top-left -> top-right -> bottom-right -> bottom-left
        let mut c = Contour::new();
        c.add_line(Point2::new(x, y), Point2::new(x, y + size)); // left side: up
        c.add_line(Point2::new(x, y + size), Point2::new(x + size, y + size)); // top: left to right
        c.add_line(Point2::new(x + size, y + size), Point2::new(x + size, y)); // right side: down
        c.add_line(Point2::new(x + size, y), Point2::new(x, y)); // bottom: right to left
        c
    }

    #[test]
    fn test_has_overlapping_same_winding_contours() {
        // Two overlapping CW squares
        let mut shape = Shape::new();
        shape.add_contour(make_square_contour_cw(0.0, 0.0, 10.0));
        shape.add_contour(make_square_contour_cw(5.0, 0.0, 10.0)); // Overlaps

        assert!(has_overlapping_same_winding_contours(&mut shape));
    }

    #[test]
    fn test_no_overlap_separate_contours() {
        // Two non-overlapping CW squares
        let mut shape = Shape::new();
        shape.add_contour(make_square_contour_cw(0.0, 0.0, 10.0));
        shape.add_contour(make_square_contour_cw(20.0, 0.0, 10.0)); // No overlap

        assert!(!has_overlapping_same_winding_contours(&mut shape));
    }

    #[test]
    fn test_find_connected_groups() {
        // Three contours: two overlapping, one separate
        let mut shape = Shape::new();
        shape.add_contour(make_square_contour_cw(0.0, 0.0, 10.0));
        shape.add_contour(make_square_contour_cw(5.0, 0.0, 10.0)); // Overlaps with 0
        shape.add_contour(make_square_contour_cw(50.0, 0.0, 10.0)); // Separate

        let groups = find_connected_contour_groups(&mut shape);

        // Should have 2 groups: {0, 1} and {2}
        assert_eq!(groups.len(), 2);

        // Find the group with 2 elements
        let large_group = groups.iter().find(|g| g.len() == 2).unwrap();
        assert!(large_group.contains(&0));
        assert!(large_group.contains(&1));

        // Find the group with 1 element
        let small_group = groups.iter().find(|g| g.len() == 1).unwrap();
        assert!(small_group.contains(&2));
    }
}

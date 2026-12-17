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
use crate::math::{EdgeColor, Point2, Shape};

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
pub(crate) fn coordinate_cross_contour_colors(shape: &mut Shape, forced_corners: &ForcedCorners) {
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
        // A corner naming an edge the shape no longer has is stale, not fatal.
        let Some(edge) = shape
            .contours
            .get(idx.contour)
            .and_then(|contour| contour.edges.get(idx.edge))
        else {
            continue;
        };

        corners.push(CornerEdge {
            contour_idx: idx.contour,
            edge_idx: idx.edge,
            position: edge.start(),
        });
    }

    // Group by spatial proximity. The first ungrouped corner anchors a group and
    // claims every later corner within tolerance of it; consuming the queue as we go
    // says that directly, and keeps the original order within each group.
    const TOLERANCE: f32 = 1e-4;
    let mut groups: Vec<Vec<CornerEdge>> = Vec::new();
    let mut remaining: std::collections::VecDeque<CornerEdge> = corners.into();

    while let Some(anchor) = remaining.pop_front() {
        let position = anchor.position;
        let mut group = vec![anchor];
        let mut ungrouped = std::collections::VecDeque::with_capacity(remaining.len());

        for corner in remaining.drain(..) {
            if position.distance(corner.position) < TOLERANCE {
                group.push(corner);
            } else {
                ungrouped.push_back(corner);
            }
        }
        remaining = ungrouped;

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

    // Also collect edges by contour. This is a BTreeMap, not a HashMap, because the
    // search below stops at the first contour with more than one edge here: with
    // HashMap's per-process iteration order that pick, and so the recoloured edge and
    // the generated atlas, could differ between runs on the same font.
    let mut edges_by_contour: std::collections::BTreeMap<usize, Vec<usize>> =
        std::collections::BTreeMap::new();

    for corner in group {
        let Some(edge) = shape
            .contours
            .get(corner.contour_idx)
            .and_then(|contour| contour.edges.get(corner.edge_idx))
        else {
            continue;
        };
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

    // Determine which color would add the missing channels.
    // Dual-channel colors: CYAN = G+B, YELLOW = R+G, MAGENTA = R+B.
    let missing_color = match (has_red, has_green, has_blue) {
        (false, _, _) => EdgeColor::MAGENTA, // R+B, adds R
        (_, false, _) => EdgeColor::CYAN,    // G+B, adds G
        (_, _, false) => EdgeColor::CYAN,    // G+B, adds B
        _ => return,                         // All covered
    };

    // Find an edge to recolor - prefer edges from contours with multiple edges in the group
    let mut best_contour = None;
    let mut best_edge_idx = None;

    for (contour_idx, edge_indices) in &edges_by_contour {
        if let [first, _, ..] = edge_indices.as_slice() {
            // This contour has multiple edges at the intersection
            // Recoloring one won't leave it without color coverage
            best_contour = Some(*contour_idx);
            best_edge_idx = Some(*first);
            break;
        }
    }

    // If no contour has multiple edges, just pick the first
    if best_contour.is_none()
        && let Some(corner) = group.first()
    {
        best_contour = Some(corner.contour_idx);
        best_edge_idx = Some(corner.edge_idx);
    }

    // Apply the color adjustment
    if let (Some(c_idx), Some(e_idx)) = (best_contour, best_edge_idx)
        && let Some(edge) = shape
            .contours
            .get_mut(c_idx)
            .and_then(|contour| contour.edges.get_mut(e_idx))
    {
        edge.set_color(missing_color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::edge_coloring::{DEFAULT_ANGLE_THRESHOLD, color_edges_with_forced};
    use crate::core::planarizer;
    use crate::math::Contour;

    fn make_square_contour_cw(x: f32, y: f32, size: f32) -> Contour {
        let mut c = Contour::new();
        c.add_line(Point2::new(x, y), Point2::new(x, y + size));
        c.add_line(Point2::new(x, y + size), Point2::new(x + size, y + size));
        c.add_line(Point2::new(x + size, y + size), Point2::new(x + size, y));
        c.add_line(Point2::new(x + size, y), Point2::new(x, y));
        c
    }

    #[test]
    fn coordinate_cross_contour_colors_covers_all_rgb_at_intersections() {
        // Axis-aligned overlapping squares exercise horizontal/vertical edge crossings.
        let mut shape = Shape::new();
        shape.add_contour(make_square_contour_cw(0.0, 0.0, 10.0));
        shape.add_contour(make_square_contour_cw(5.0, 2.0, 10.0));

        let forced = planarizer::resolve_intersections(&mut shape);
        assert!(!forced.is_empty());

        color_edges_with_forced(&mut shape, DEFAULT_ANGLE_THRESHOLD, &forced);
        // Force both contours at a shared intersection to the same color so
        // coordination has work to do.
        for idx in forced.iter() {
            shape.contours[idx.contour].edges[idx.edge].set_color(EdgeColor::YELLOW);
        }

        coordinate_cross_contour_colors(&mut shape, &forced);

        let groups = group_corners_by_location(&shape, &forced);
        assert!(!groups.is_empty());
        for group in groups {
            let (mut r, mut g, mut b) = (false, false, false);
            for corner in group {
                let c = shape.contours[corner.contour_idx].edges[corner.edge_idx].color();
                r |= c.red;
                g |= c.green;
                b |= c.blue;
            }
            assert!(r && g && b, "intersection group must cover R, G, and B");
        }
    }
}

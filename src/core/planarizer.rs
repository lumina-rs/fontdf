//! Geometry planarization for self-intersection resolution.
//!
//! This module detects and resolves self-intersections in glyph shapes by splitting
//! intersecting segments. The split points are returned as "forced corners" which
//! the edge coloring algorithm uses to ensure proper color transitions at intersections.
//!
//! # Algorithm
//!
//! 1. **Intersection Detection**: Compare all segment pairs using bounding box culling.
//! 2. **Splitting**: If an intersection is found, split both segments at the intersection point.
//! 3. **Forced Corners**: Return the indices of split points so the coloring algorithm
//!    treats them as corners (assigns different colors to meeting segments).
//!
//! # Performance
//!
//! This is an O(N²) operation where N is the number of segments. For typical glyphs
//! (N < 100), this completes in microseconds.

use crate::math::intersection::{
    Intersection, intersect_curves_subdivision, intersect_line_cubic, intersect_line_quadratic,
    intersect_lines,
};
use crate::math::{EdgeSegment, Shape};

/// Indices identifying a specific edge in a shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EdgeIndex {
    /// Contour index within the shape
    pub contour: usize,
    /// Edge index within the contour
    pub edge: usize,
}

/// Collection of forced corner locations identified during planarization.
///
/// These are edge indices where the edge coloring algorithm should force a corner
/// (color transition) regardless of the geometric angle.
#[derive(Debug, Default)]
pub struct ForcedCorners {
    /// Set of edge indices that should be treated as corners
    corners: Vec<EdgeIndex>,
}

impl ForcedCorners {
    /// Create an empty forced corners collection.
    pub fn new() -> Self {
        Self {
            corners: Vec::new(),
        }
    }

    /// Check if a specific edge should be forced as a corner.
    pub fn is_forced(&self, contour: usize, edge: usize) -> bool {
        self.corners
            .iter()
            .any(|idx| idx.contour == contour && idx.edge == edge)
    }

    /// Get all forced corner indices.
    pub fn iter(&self) -> impl Iterator<Item = &EdgeIndex> {
        self.corners.iter()
    }

    /// Check if empty.
    pub fn is_empty(&self) -> bool {
        self.corners.is_empty()
    }

    fn add(&mut self, contour: usize, edge: usize) {
        let idx = EdgeIndex { contour, edge };
        if !self.corners.contains(&idx) {
            self.corners.push(idx);
        }
    }
}

/// Add a split point if it's within valid range (not at endpoints).
fn add_split_if_valid(splits: &mut [Vec<Vec<f32>>], c_idx: usize, e_idx: usize, t: f32) {
    const EPS: f32 = 1e-4;
    if t > EPS && t < 1.0 - EPS {
        // `splits` is built to mirror the shape, so a miss here would mean the two
        // have drifted apart; drop the split rather than panic on the mismatch.
        if let Some(edge_splits) = splits.get_mut(c_idx).and_then(|c| c.get_mut(e_idx)) {
            edge_splits.push(t);
        }
    }
}

/// Resolves self-intersections in a shape by splitting segments.
///
/// This function modifies the shape in-place by splitting intersecting segments
/// and returns the indices of edges that should be treated as forced corners.
///
/// # Arguments
///
/// * `shape` - The shape to process (modified in place)
///
/// # Returns
///
/// A `ForcedCorners` structure containing the indices of edges where forced
/// color transitions should occur.
/// Maximum number of edges in a single glyph for O(N²) pairwise intersection
/// resolution. Real glyphs (even dense CJK ideographs) have at most a few hundred
/// segments; skipping planarization above this cap prevents CPU exhaustion from
/// hostile font outlines.
const MAX_PLANARIZE_EDGES: usize = 16_384;

pub fn resolve_intersections(shape: &mut Shape) -> ForcedCorners {
    let mut forced_corners = ForcedCorners::new();

    if shape.edge_count() > MAX_PLANARIZE_EDGES {
        return forced_corners;
    }

    // Collect all split points first.
    // Map: (contour_idx, edge_idx) -> Vec<f32> (sorted split t-values in 0..1 range)
    let mut splits: Vec<Vec<Vec<f32>>> = shape
        .contours
        .iter()
        .map(|c| vec![Vec::new(); c.edges.len()])
        .collect();

    // Compare all unique pairs of edges. `enumerate().skip(n)` keeps the original
    // indices while starting partway in, so each pair is still visited once.
    let contours = &shape.contours;
    for (c1_idx, contour1) in contours.iter().enumerate() {
        for (e1_idx, edge1) in contour1.edges.iter().enumerate() {
            // Compare with subsequent edges (avoid duplicate checks)
            for (c2_idx, contour2) in contours.iter().enumerate().skip(c1_idx) {
                let start_e2 = if c1_idx == c2_idx { e1_idx + 1 } else { 0 };

                for (e2_idx, edge2) in contour2.edges.iter().enumerate().skip(start_e2) {
                    // Bounding box early-out (closed-interval overlap so horizontal
                    // and vertical segments with zero-area boxes are not skipped)
                    if !edge1.bounds().overlaps(&edge2.bounds()) {
                        continue;
                    }

                    // Handle all segment type combinations
                    match (edge1, edge2) {
                        // Line-Line
                        (EdgeSegment::Line(l1), EdgeSegment::Line(l2)) => {
                            if let Intersection::Point { t1, t2, .. } =
                                intersect_lines(l1.p0, l1.p1, l2.p0, l2.p1)
                            {
                                add_split_if_valid(&mut splits, c1_idx, e1_idx, t1);
                                add_split_if_valid(&mut splits, c2_idx, e2_idx, t2);
                            }
                        }

                        // Line-Quadratic
                        (EdgeSegment::Line(l), EdgeSegment::Quadratic(q)) => {
                            for (t_l, t_q) in intersect_line_quadratic(l.p0, l.p1, q.p0, q.p1, q.p2)
                            {
                                add_split_if_valid(&mut splits, c1_idx, e1_idx, t_l);
                                add_split_if_valid(&mut splits, c2_idx, e2_idx, t_q);
                            }
                        }
                        (EdgeSegment::Quadratic(q), EdgeSegment::Line(l)) => {
                            for (t_l, t_q) in intersect_line_quadratic(l.p0, l.p1, q.p0, q.p1, q.p2)
                            {
                                add_split_if_valid(&mut splits, c1_idx, e1_idx, t_q);
                                add_split_if_valid(&mut splits, c2_idx, e2_idx, t_l);
                            }
                        }

                        // Line-Cubic
                        (EdgeSegment::Line(l), EdgeSegment::Cubic(c)) => {
                            for (t_l, t_c) in
                                intersect_line_cubic(l.p0, l.p1, c.p0, c.p1, c.p2, c.p3)
                            {
                                add_split_if_valid(&mut splits, c1_idx, e1_idx, t_l);
                                add_split_if_valid(&mut splits, c2_idx, e2_idx, t_c);
                            }
                        }
                        (EdgeSegment::Cubic(c), EdgeSegment::Line(l)) => {
                            for (t_l, t_c) in
                                intersect_line_cubic(l.p0, l.p1, c.p0, c.p1, c.p2, c.p3)
                            {
                                add_split_if_valid(&mut splits, c1_idx, e1_idx, t_c);
                                add_split_if_valid(&mut splits, c2_idx, e2_idx, t_l);
                            }
                        }

                        // Curve-Curve: use subdivision method with scale-relative
                        // tolerance so em-unit (0..1) and font-unit (0..1000) shapes
                        // behave identically.
                        _ => {
                            let b1 = edge1.bounds();
                            let b2 = edge2.bounds();
                            let extent =
                                b1.width().max(b1.height()).max(b2.width()).max(b2.height());
                            let tolerance = (extent * 1e-4).max(1e-6);
                            let intersections = intersect_curves_subdivision(
                                &|t| edge1.sample(t),
                                b1,
                                &|t| edge2.sample(t),
                                b2,
                                (0.0, 1.0),
                                (0.0, 1.0),
                                tolerance,
                                8, // max depth
                            );
                            for (t1, t2) in intersections {
                                add_split_if_valid(&mut splits, c1_idx, e1_idx, t1);
                                add_split_if_valid(&mut splits, c2_idx, e2_idx, t2);
                            }
                        }
                    }
                }
            }
        }
    }

    // Apply splits to each contour
    for ((c_idx, contour), contour_splits) in shape.contours.iter_mut().enumerate().zip(&mut splits)
    {
        let mut new_edges = Vec::with_capacity(contour.edges.len());
        let mut new_edge_idx = 0usize;

        for (edge, edge_splits) in contour.edges.iter().zip(contour_splits.iter_mut()) {
            if edge_splits.is_empty() {
                // No splits needed, keep edge as-is
                new_edges.push(*edge);
                new_edge_idx += 1;
            } else {
                // Sort and deduplicate split parameters
                edge_splits.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                edge_splits.dedup_by(|a, b| (*a - *b).abs() < 1e-5);

                let mut current_segment = *edge;
                let mut current_t_origin = 0.0f32;

                for &t_world in edge_splits.iter() {
                    const SPLIT_EPS: f32 = 1e-5;
                    if (t_world - current_t_origin).abs() < SPLIT_EPS
                        || (1.0 - t_world).abs() < SPLIT_EPS
                    {
                        continue;
                    }

                    let denom = 1.0 - current_t_origin;
                    if denom.abs() < 1e-6 {
                        break;
                    }

                    let t_local = (t_world - current_t_origin) / denom;
                    let (part1, part2) = current_segment.split_at(t_local);

                    new_edges.push(part1);
                    // Mark the NEXT edge (part2's start) as a forced corner
                    forced_corners.add(c_idx, new_edge_idx + 1);
                    new_edge_idx += 1;

                    current_segment = part2;
                    current_t_origin = t_world;
                }

                // Push the final segment
                new_edges.push(current_segment);
                new_edge_idx += 1;
            }
        }

        contour.edges = new_edges;
    }

    forced_corners
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::{Contour, Point2, Shape};

    /// Create an X-shaped figure with two intersecting lines.
    fn make_x_shape() -> Shape {
        let mut shape = Shape::new();

        // First diagonal: (0,0) -> (10,10)
        let mut c1 = Contour::new();
        c1.add_line(Point2::new(0.0, 0.0), Point2::new(10.0, 10.0));
        c1.add_line(Point2::new(10.0, 10.0), Point2::new(0.0, 0.0));
        shape.add_contour(c1);

        // Second diagonal: (0,10) -> (10,0)
        let mut c2 = Contour::new();
        c2.add_line(Point2::new(0.0, 10.0), Point2::new(10.0, 0.0));
        c2.add_line(Point2::new(10.0, 0.0), Point2::new(0.0, 10.0));
        shape.add_contour(c2);

        shape
    }

    /// Create a self-intersecting bowtie shape (like letter A crossbar).
    fn make_bowtie() -> Shape {
        let mut shape = Shape::new();
        let mut contour = Contour::new();

        // Bowtie: lines that cross in the middle
        contour.add_line(Point2::new(0.0, 0.0), Point2::new(10.0, 10.0));
        contour.add_line(Point2::new(10.0, 10.0), Point2::new(10.0, 0.0));
        contour.add_line(Point2::new(10.0, 0.0), Point2::new(0.0, 10.0));
        contour.add_line(Point2::new(0.0, 10.0), Point2::new(0.0, 0.0));

        shape.add_contour(contour);
        shape
    }

    #[test]
    fn test_no_intersection_square() {
        let mut shape = Shape::new();
        let mut contour = Contour::new();
        contour.add_line(Point2::new(0.0, 0.0), Point2::new(10.0, 0.0));
        contour.add_line(Point2::new(10.0, 0.0), Point2::new(10.0, 10.0));
        contour.add_line(Point2::new(10.0, 10.0), Point2::new(0.0, 10.0));
        contour.add_line(Point2::new(0.0, 10.0), Point2::new(0.0, 0.0));
        shape.add_contour(contour);

        let forced = resolve_intersections(&mut shape);

        // Square has no self-intersections
        assert!(forced.is_empty());
        assert_eq!(shape.contours[0].edges.len(), 4);
    }

    #[test]
    fn test_x_shape_intersection() {
        let mut shape = make_x_shape();
        let original_edge_count: usize = shape.contours.iter().map(|c| c.edges.len()).sum();

        let forced = resolve_intersections(&mut shape);

        // The X has an intersection at (5,5)
        // Each diagonal should be split into 2 segments
        let new_edge_count: usize = shape.contours.iter().map(|c| c.edges.len()).sum();
        assert!(
            new_edge_count > original_edge_count,
            "X shape should have more edges after splitting"
        );
        assert!(
            !forced.is_empty(),
            "X shape should have forced corners at intersection"
        );
    }

    #[test]
    fn test_bowtie_self_intersection() {
        let mut shape = make_bowtie();

        let forced = resolve_intersections(&mut shape);

        // Bowtie has a self-intersection where edges 0-1 cross edges 2-3
        // (Line from (0,0)->(10,10) crosses line from (10,0)->(0,10))
        assert!(
            !forced.is_empty(),
            "Bowtie should have forced corners at self-intersection"
        );
    }

    #[test]
    fn test_forced_corners_lookup() {
        let mut corners = ForcedCorners::new();
        corners.add(0, 5);
        corners.add(1, 2);

        assert!(corners.is_forced(0, 5));
        assert!(corners.is_forced(1, 2));
        assert!(!corners.is_forced(0, 2));
        assert!(!corners.is_forced(2, 5));
    }

    #[test]
    fn test_axis_aligned_crossing_bars_are_split() {
        // Horizontal bar [0,10]x[4,6] crossing vertical bar [4,6]x[0,10]:
        // every crossing is horizontal × vertical (zero-area edge bboxes).
        let mut h = Contour::new();
        h.add_line(Point2::new(0.0, 4.0), Point2::new(10.0, 4.0));
        h.add_line(Point2::new(10.0, 4.0), Point2::new(10.0, 6.0));
        h.add_line(Point2::new(10.0, 6.0), Point2::new(0.0, 6.0));
        h.add_line(Point2::new(0.0, 6.0), Point2::new(0.0, 4.0));

        let mut v = Contour::new();
        v.add_line(Point2::new(4.0, 0.0), Point2::new(6.0, 0.0));
        v.add_line(Point2::new(6.0, 0.0), Point2::new(6.0, 10.0));
        v.add_line(Point2::new(6.0, 10.0), Point2::new(4.0, 10.0));
        v.add_line(Point2::new(4.0, 10.0), Point2::new(4.0, 0.0));

        let mut shape = Shape::new();
        shape.add_contour(h);
        shape.add_contour(v);

        let forced = resolve_intersections(&mut shape);
        // 4 intersection points × 2 split edges each = 8 new splits (8 -> 16 edges).
        assert_eq!(shape.edge_count(), 16);
        assert_eq!(forced.iter().count(), 8);
    }
}

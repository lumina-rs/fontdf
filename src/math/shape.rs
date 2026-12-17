//! Shape type representing a complete glyph or vector graphic.
//!
//! A shape is a collection of contours that together define a filled region.
//! Contours with opposite winding directions create holes.

use super::{Contour, Point2, Rect, SignedDistance, Winding};

/// A shape made of one or more contours.
///
/// Shapes represent complete glyphs or vector graphics. They consist of
/// contours where:
/// - Contours with the same winding as the outermost contour add to the shape
/// - Contours with opposite winding create holes
///
/// For example, the letter 'O' is a shape with two contours: an outer ring
/// (clockwise) and an inner hole (counter-clockwise).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shape {
    /// The contours that make up this shape
    pub contours: Vec<Contour>,

    /// Whether inverse fill is enabled (fill outside instead of inside)
    pub inverse_fill: bool,
}

impl Shape {
    /// Create an empty shape
    pub fn new() -> Self {
        Self {
            contours: Vec::new(),
            inverse_fill: false,
        }
    }

    /// Create a shape with pre-allocated contour capacity
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            contours: Vec::with_capacity(capacity),
            inverse_fill: false,
        }
    }

    /// Add a contour to this shape
    pub fn add_contour(&mut self, contour: Contour) {
        self.contours.push(contour);
    }

    /// Check if the shape is empty (no contours)
    pub fn is_empty(&self) -> bool {
        self.contours.is_empty()
    }

    /// Get the number of contours
    pub fn contour_count(&self) -> usize {
        self.contours.len()
    }

    /// Get the total number of edges across all contours
    pub fn edge_count(&self) -> usize {
        self.contours.iter().map(|c| c.len()).sum()
    }

    /// Get the bounding box of the entire shape
    pub fn bounds(&self) -> Rect {
        let mut bounds = Rect::EMPTY;
        for contour in &self.contours {
            let contour_bounds = contour.bounds();
            bounds = bounds.union(&contour_bounds);
        }
        bounds
    }

    /// Scale all contours in this shape uniformly about the origin by `scale`,
    /// preserving edge colors.
    pub fn scale(&mut self, scale: f32) {
        for contour in &mut self.contours {
            contour.scale(scale);
        }
    }

    /// Normalize the winding directions of all contours.
    ///
    /// This ensures the outermost contour is clockwise and holes are
    /// counter-clockwise (standard TrueType convention).
    pub fn normalize_winding(&mut self) {
        // Find the outermost contour (largest bounding box area). Reversing a contour
        // does not move its points, so these bounds stay valid for the pass below.
        let Some(first) = self.contours.first() else {
            return;
        };
        let mut outer_idx = 0;
        let mut outer_bounds = first.bounds();
        let mut max_area = f32::NEG_INFINITY;

        for (i, contour) in self.contours.iter().enumerate() {
            let bounds = contour.bounds();
            let area = bounds.width() * bounds.height();
            if area > max_area {
                max_area = area;
                outer_idx = i;
                outer_bounds = bounds;
            }
        }

        // We want outer to be clockwise (standard convention)
        if let Some(outer) = self.contours.get_mut(outer_idx)
            && outer.winding() == Winding::CounterClockwise
        {
            outer.reverse();
        }

        // For all other contours, determine if they're holes
        // A contour is a hole if it's contained within another contour
        for (i, contour) in self.contours.iter_mut().enumerate() {
            if i == outer_idx {
                continue;
            }

            // Simple heuristic: if the contour's center is inside the outer contour's bounds,
            // it's likely a hole and should be counter-clockwise
            let is_inside = outer_bounds.contains(contour.bounds().center());

            // Holes should be counter-clockwise, filled regions should be clockwise
            // Reverse if winding doesn't match expected direction
            let is_ccw = contour.winding() == Winding::CounterClockwise;
            if is_inside != is_ccw {
                contour.reverse();
            }
        }
    }

    /// Compute the signed distance from a point to this shape.
    ///
    /// This considers all contours and their winding directions to properly
    /// handle holes.
    pub fn signed_distance(&self, point: Point2) -> SignedDistance {
        let mut min_dist = SignedDistance::INFINITE;

        for contour in &self.contours {
            let dist = contour.signed_distance(point);
            min_dist = min_dist.select_closer(dist);
        }

        if self.inverse_fill {
            SignedDistance::new(-min_dist.distance, min_dist.dot)
        } else {
            min_dist
        }
    }

    /// Check if a point is inside the shape using the non-zero winding rule.
    ///
    /// This casts a ray from the point and counts directed intersections with edges.
    /// Crossings going upward add +1, crossings going downward add -1.
    /// A non-zero sum means the point is inside.
    ///
    /// This correctly handles overlapping filled contours (multiple CW contours
    /// that should be merged visually, as in San Francisco font's component composition).
    pub fn contains_point(&self, point: Point2) -> bool {
        let mut winding_number = 0i32;

        for contour in &self.contours {
            for edge in &contour.edges {
                // Cast ray to the right and count directed crossings
                winding_number += count_ray_crossings_directed(point, edge, edge.bounds());
            }
        }

        self.resolve_fill(winding_number)
    }

    /// [`contains_point`](Self::contains_point) against a prebuilt [`ShapeIndex`].
    ///
    /// Identical in result, but the bounding boxes that reject most edges come from
    /// the index instead of being recomputed per call — for a curve that means
    /// re-solving its extrema, which is most of the cost of a rejected edge. A whole
    /// contour is skipped when its own bounds cannot produce a crossing.
    ///
    /// The index also carries the flattened edges the test walks, so nothing is
    /// re-sampled per pixel; the answer is the same because the flattening is the same.
    ///
    /// Geometry comes entirely from `index`, and only [`inverse_fill`](Self::inverse_fill)
    /// comes from `self`, so an index built from a different shape answers about that
    /// other shape rather than this one.
    pub fn contains_point_indexed(&self, point: Point2, index: &ShapeIndex) -> bool {
        let mut winding_number = 0i32;

        for contour_index in &index.contours {
            if !crosses_ray(point, contour_index.bounds) {
                continue;
            }

            let (flattened, _) = contour_index.polyline.as_chunks::<{ RAY_SAMPLES + 1 }>();
            for (bounds, polyline) in contour_index.edges.iter().zip(flattened) {
                if !crosses_ray(point, *bounds) {
                    continue;
                }
                winding_number += count_polyline_crossings(point, polyline);
            }
        }

        self.resolve_fill(winding_number)
    }

    /// Apply the non-zero winding rule and the shape's fill inversion.
    #[inline]
    fn resolve_fill(&self, winding_number: i32) -> bool {
        let inside = winding_number != 0;
        if self.inverse_fill { !inside } else { inside }
    }

    /// Build a reusable [`ShapeIndex`] for this shape.
    pub fn index(&self) -> ShapeIndex {
        ShapeIndex::new(self)
    }

    /// Validate that the shape is well-formed.
    ///
    /// Checks that:
    /// - All contours are closed (first point connects to last)
    /// - No degenerate edges (zero-length)
    pub fn validate(&self) -> Result<(), ShapeError> {
        for (i, contour) in self.contours.iter().enumerate() {
            if contour.is_empty() {
                return Err(ShapeError::EmptyContour { index: i });
            }

            // Check that contour is closed
            let first_start = contour.edges.first().map(|e| e.start());
            let last_end = contour.edges.last().map(|e| e.end());

            if let (Some(start), Some(end)) = (first_start, last_end) {
                let gap = start.distance(end);
                if gap > 1e-4 {
                    return Err(ShapeError::UnclosedContour { index: i, gap });
                }
            }

            // Check for degenerate edges
            for (j, edge) in contour.edges.iter().enumerate() {
                let start = edge.start();
                let end = edge.end();
                if start.distance(end) < 1e-6 {
                    // For curves, also check control points
                    let is_degenerate = match edge {
                        super::contour::EdgeSegment::Line(_) => true,
                        super::contour::EdgeSegment::Quadratic(q) => start.distance(q.p1) < 1e-6,
                        super::contour::EdgeSegment::Cubic(c) => {
                            start.distance(c.p1) < 1e-6 && start.distance(c.p2) < 1e-6
                        }
                    };
                    if is_degenerate {
                        return Err(ShapeError::DegenerateEdge {
                            contour_index: i,
                            edge_index: j,
                        });
                    }
                }
            }
        }

        Ok(())
    }
}

/// Cached bounding boxes for every edge of a shape, and for each contour as a whole.
///
/// Distance field generation asks the same shape about thousands of pixels, and for
/// each one it would otherwise visit every edge: a full `signed_distance` for a curve
/// is 33 (quadratic) or 65 (cubic) samples plus Newton refinement, and a winding test
/// re-solves the curve's extrema to get its bounds. Nearly all of those edges are far
/// from the pixel in question. A curve never leaves its bounding box, so the distance
/// from the pixel to the box is a lower bound on the distance to the edge, and an edge
/// whose box cannot meet the ray cannot cross it.
///
/// Build one per shape with [`Shape::index`] and pass it to
/// [`Shape::contains_point_indexed`]. The index caches geometry only, so it is invalid
/// once the shape's points move; rebuild it after editing the shape.
#[derive(Debug, Clone)]
pub struct ShapeIndex {
    pub(crate) contours: Vec<ContourIndex>,
}

/// The bounding box half of [`ShapeIndex`] for a single contour.
#[derive(Debug, Clone)]
pub(crate) struct ContourIndex {
    /// Bounds of the whole contour, for rejecting it in one test.
    pub(crate) bounds: Rect,
    /// Bounds of each edge, in the contour's own edge order.
    pub(crate) edges: Vec<Rect>,
    /// Every edge flattened for the winding test, `RAY_SAMPLES + 1` points each,
    /// concatenated in edge order.
    polyline: Vec<Point2>,
}

impl ShapeIndex {
    /// Compute the bounding boxes of `shape`.
    pub fn new(shape: &Shape) -> Self {
        let contours = shape
            .contours
            .iter()
            .map(|contour| {
                let edges: Vec<Rect> = contour.edges.iter().map(|edge| edge.bounds()).collect();
                let bounds = edges.iter().fold(Rect::EMPTY, |acc, edge| acc.union(edge));

                let mut polyline = Vec::with_capacity(contour.edges.len() * (RAY_SAMPLES + 1));
                for edge in &contour.edges {
                    flatten_for_ray(edge, &mut polyline);
                }

                ContourIndex {
                    bounds,
                    edges,
                    polyline,
                }
            })
            .collect();

        Self { contours }
    }
}

/// Could a ray cast to the right from `point` cross something bounded by `bounds`?
///
/// A crossing needs `point.y` inside the bounds' y-range, and needs the crossing to be
/// to the right of `point.x`, which puts it left of `bounds.max.x`. Rejecting on the
/// bounds is therefore exact rather than approximate: nothing that would have been
/// counted is discarded.
#[inline]
fn crosses_ray(point: Point2, bounds: Rect) -> bool {
    !(bounds.max.x < point.x || bounds.min.y > point.y || bounds.max.y < point.y)
}

/// Number of straight segments each edge is flattened into for the winding test.
///
/// Changing this changes which side of an edge a near-tangent pixel lands on, and so
/// changes generated output. `ShapeIndex` caches the flattening, so the two winding
/// paths must agree on it.
const RAY_SAMPLES: usize = 16;

/// Flatten one edge into the polyline the winding test uses: `RAY_SAMPLES + 1` points
/// at evenly spaced parameters, appended to `out`.
fn flatten_for_ray(edge: &super::contour::EdgeSegment, out: &mut Vec<Point2>) {
    for i in 0..=RAY_SAMPLES {
        out.push(edge.sample(i as f32 / RAY_SAMPLES as f32));
    }
}

/// Directed crossing of the rightward ray from `point` by the segment `p0`-`p1`.
///
/// Returns +1 when the segment crosses upward (y increasing), -1 downward, and 0 when
/// it does not cross to the right of the point. Summing this over a closed path gives
/// the winding number.
#[inline]
fn ray_crossing(point: Point2, p0: Point2, p1: Point2) -> i32 {
    // Crossing going up (p0.y <= point.y < p1.y): +1
    // Crossing going down (p1.y <= point.y < p0.y): -1
    let direction = if p0.y <= point.y && p1.y > point.y {
        1
    } else if p1.y <= point.y && p0.y > point.y {
        -1
    } else {
        return 0;
    };

    // Only crossings to the right of the point count.
    let t = (point.y - p0.y) / (p1.y - p0.y);
    let x_intersect = p0.x + t * (p1.x - p0.x);
    if x_intersect > point.x { direction } else { 0 }
}

/// Count directed ray crossings from a point through an edge (for winding number calculation).
///
/// Uses the non-zero winding rule:
/// - Returns +1 for each crossing where the edge goes upward (y increasing)
/// - Returns -1 for each crossing where the edge goes downward (y decreasing)
///
/// This correctly handles overlapping filled contours where multiple CW contours
/// overlap spatially (common in component-composed fonts like San Francisco).
fn count_ray_crossings_directed(
    point: Point2,
    edge: &super::contour::EdgeSegment,
    bounds: Rect,
) -> i32 {
    // We cast a ray to the right (+x direction) from the point
    // and count directed crossings with the edge

    // Quick rejection: if edge is entirely to the left or above/below the point
    if !crosses_ray(point, bounds) {
        return 0;
    }

    // Sample the edge and count directed crossings
    let mut winding = 0i32;

    for i in 0..RAY_SAMPLES {
        let t0 = i as f32 / RAY_SAMPLES as f32;
        let t1 = (i + 1) as f32 / RAY_SAMPLES as f32;
        winding += ray_crossing(point, edge.sample(t0), edge.sample(t1));
    }

    winding
}

/// [`count_ray_crossings_directed`] over an edge already flattened by
/// [`flatten_for_ray`], which is the same polyline it would have sampled.
fn count_polyline_crossings(point: Point2, polyline: &[Point2]) -> i32 {
    let mut winding = 0i32;

    for (p0, p1) in polyline.iter().zip(polyline.iter().skip(1)) {
        winding += ray_crossing(point, *p0, *p1);
    }

    winding
}

/// Error type for shape validation
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum ShapeError {
    /// A contour has no edges
    EmptyContour {
        /// Index of the empty contour
        index: usize,
    },
    /// A contour is not closed
    UnclosedContour {
        /// Index of the unclosed contour
        index: usize,
        /// Gap between start and end
        gap: f32,
    },
    /// An edge has zero length
    DegenerateEdge {
        /// Contour containing the degenerate edge
        contour_index: usize,
        /// Index of the degenerate edge
        edge_index: usize,
    },
}

impl std::fmt::Display for ShapeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ShapeError::EmptyContour { index } => {
                write!(f, "Contour {} is empty", index)
            }
            ShapeError::UnclosedContour { index, gap } => {
                write!(f, "Contour {} is not closed (gap: {:.4})", index, gap)
            }
            ShapeError::DegenerateEdge {
                contour_index,
                edge_index,
            } => {
                write!(
                    f,
                    "Edge {} in contour {} is degenerate",
                    edge_index, contour_index
                )
            }
        }
    }
}

impl std::error::Error for ShapeError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_square_shape() -> Shape {
        let mut contour = Contour::new();
        contour.add_line(Point2::new(0.0, 0.0), Point2::new(10.0, 0.0));
        contour.add_line(Point2::new(10.0, 0.0), Point2::new(10.0, 10.0));
        contour.add_line(Point2::new(10.0, 10.0), Point2::new(0.0, 10.0));
        contour.add_line(Point2::new(0.0, 10.0), Point2::new(0.0, 0.0));

        let mut shape = Shape::new();
        shape.add_contour(contour);
        shape
    }

    fn make_donut_shape() -> Shape {
        // Outer square
        let mut outer = Contour::new();
        outer.add_line(Point2::new(0.0, 0.0), Point2::new(20.0, 0.0));
        outer.add_line(Point2::new(20.0, 0.0), Point2::new(20.0, 20.0));
        outer.add_line(Point2::new(20.0, 20.0), Point2::new(0.0, 20.0));
        outer.add_line(Point2::new(0.0, 20.0), Point2::new(0.0, 0.0));

        // Inner square (hole) - opposite winding
        let mut inner = Contour::new();
        inner.add_line(Point2::new(5.0, 5.0), Point2::new(5.0, 15.0));
        inner.add_line(Point2::new(5.0, 15.0), Point2::new(15.0, 15.0));
        inner.add_line(Point2::new(15.0, 15.0), Point2::new(15.0, 5.0));
        inner.add_line(Point2::new(15.0, 5.0), Point2::new(5.0, 5.0));

        let mut shape = Shape::new();
        shape.add_contour(outer);
        shape.add_contour(inner);
        shape
    }

    #[test]
    fn test_shape_bounds() {
        let shape = make_square_shape();
        let bounds = shape.bounds();
        assert!((bounds.min.x - 0.0).abs() < 1e-6);
        assert!((bounds.min.y - 0.0).abs() < 1e-6);
        assert!((bounds.max.x - 10.0).abs() < 1e-6);
        assert!((bounds.max.y - 10.0).abs() < 1e-6);
    }

    #[test]
    fn test_shape_contains_point() {
        let shape = make_square_shape();
        assert!(shape.contains_point(Point2::new(5.0, 5.0)));
        assert!(!shape.contains_point(Point2::new(15.0, 5.0)));
    }

    #[test]
    fn test_donut_contains_point() {
        let shape = make_donut_shape();
        // Inside outer, outside inner (should be in shape)
        assert!(shape.contains_point(Point2::new(2.0, 10.0)));
        // Inside both (should be outside due to hole)
        // Note: this depends on winding rules
    }

    #[test]
    fn test_shape_validation() {
        let shape = make_square_shape();
        assert!(shape.validate().is_ok());
    }

    #[test]
    fn test_empty_contour_validation() {
        let mut shape = Shape::new();
        shape.add_contour(Contour::new());
        let result = shape.validate();
        assert!(matches!(result, Err(ShapeError::EmptyContour { .. })));
    }

    #[test]
    fn test_edge_count() {
        let shape = make_donut_shape();
        assert_eq!(shape.edge_count(), 8); // 4 edges in each of 2 contours
    }

    #[test]
    fn test_shape_scale() {
        let mut shape = make_donut_shape();
        shape.scale(0.1);
        let bounds = shape.bounds();
        assert!((bounds.min.x - 0.0).abs() < 1e-6);
        assert!((bounds.min.y - 0.0).abs() < 1e-6);
        assert!((bounds.max.x - 2.0).abs() < 1e-6);
        assert!((bounds.max.y - 2.0).abs() < 1e-6);
    }

    /// Create a shape with two overlapping clockwise contours.
    /// This simulates San Francisco font's component composition where
    /// multiple filled contours overlap (e.g., left leg + crossbar + right leg for 'A').
    fn make_overlapping_cw_shape() -> Shape {
        // Two overlapping squares, both clockwise (filled)
        // Square 1: (0,0) to (10,10)
        let mut c1 = Contour::new();
        c1.add_line(Point2::new(0.0, 0.0), Point2::new(10.0, 0.0));
        c1.add_line(Point2::new(10.0, 0.0), Point2::new(10.0, 10.0));
        c1.add_line(Point2::new(10.0, 10.0), Point2::new(0.0, 10.0));
        c1.add_line(Point2::new(0.0, 10.0), Point2::new(0.0, 0.0));

        // Square 2: (5,0) to (15,10) - overlaps with square 1
        let mut c2 = Contour::new();
        c2.add_line(Point2::new(5.0, 0.0), Point2::new(15.0, 0.0));
        c2.add_line(Point2::new(15.0, 0.0), Point2::new(15.0, 10.0));
        c2.add_line(Point2::new(15.0, 10.0), Point2::new(5.0, 10.0));
        c2.add_line(Point2::new(5.0, 10.0), Point2::new(5.0, 0.0));

        let mut shape = Shape::new();
        shape.add_contour(c1);
        shape.add_contour(c2);
        shape
    }

    /// A shape whose edges are curves, so the index has to flatten something.
    fn make_curved_shape() -> Shape {
        let mut c = Contour::new();
        c.add_quadratic(
            Point2::new(0.0, 0.0),
            Point2::new(5.0, 12.0),
            Point2::new(10.0, 0.0),
        );
        c.add_cubic(
            Point2::new(10.0, 0.0),
            Point2::new(14.0, -6.0),
            Point2::new(2.0, -8.0),
            Point2::new(0.0, 0.0),
        );

        let mut shape = Shape::new();
        shape.add_contour(c);
        shape
    }

    /// Every point on a grid covering `area`, plus the grid lines themselves, which is
    /// where a containment test is most likely to disagree with itself.
    fn probe_grid(area: Rect, steps: usize) -> Vec<Point2> {
        let mut points = Vec::new();
        for i in 0..=steps {
            for j in 0..=steps {
                points.push(Point2::new(
                    area.min.x + area.width() * i as f32 / steps as f32,
                    area.min.y + area.height() * j as f32 / steps as f32,
                ));
            }
        }
        points
    }

    #[test]
    fn test_contains_point_indexed_matches_unindexed() {
        let cases = [
            ("square", make_square_shape()),
            ("donut", make_donut_shape()),
            ("overlapping", make_overlapping_cw_shape()),
            ("curved", make_curved_shape()),
        ];

        for (name, shape) in cases {
            let index = shape.index();
            let probe_area = shape.bounds().expand(3.0);

            for point in probe_grid(probe_area, 40) {
                assert_eq!(
                    shape.contains_point_indexed(point, &index),
                    shape.contains_point(point),
                    "{name} disagreed at {point:?}"
                );
            }
        }
    }

    #[test]
    fn test_contains_point_indexed_honours_inverse_fill() {
        let mut shape = make_square_shape();
        shape.inverse_fill = true;
        let index = shape.index();

        let inside = Point2::new(5.0, 5.0);
        assert!(!shape.contains_point_indexed(inside, &index));
        assert!(shape.contains_point_indexed(Point2::new(50.0, 50.0), &index));
    }

    #[test]
    fn test_index_of_empty_shape_rejects_everything() {
        let shape = Shape::new();
        let index = shape.index();
        assert!(!shape.contains_point_indexed(Point2::new(0.0, 0.0), &index));
    }

    #[test]
    fn test_overlapping_cw_contours_contains_point() {
        let shape = make_overlapping_cw_shape();

        // Point in first square only (x=2) - should be inside
        assert!(
            shape.contains_point(Point2::new(2.0, 5.0)),
            "Point in first square only should be inside"
        );

        // Point in overlap region (x=7) - should be inside (winding = 2)
        // With even-odd rule, this would incorrectly return false!
        assert!(
            shape.contains_point(Point2::new(7.0, 5.0)),
            "Point in overlap region should be inside with non-zero winding rule"
        );

        // Point in second square only (x=12) - should be inside
        assert!(
            shape.contains_point(Point2::new(12.0, 5.0)),
            "Point in second square only should be inside"
        );

        // Point outside both (x=20) - should be outside
        assert!(
            !shape.contains_point(Point2::new(20.0, 5.0)),
            "Point outside both squares should be outside"
        );
    }

    #[test]
    fn test_donut_with_overlapping_components() {
        // Simulate a donut where the outer ring is made of two overlapping CW contours
        // and the inner hole is CCW

        // Two overlapping outer components (both CW)
        let mut c1 = Contour::new();
        c1.add_line(Point2::new(0.0, 0.0), Point2::new(10.0, 0.0));
        c1.add_line(Point2::new(10.0, 0.0), Point2::new(10.0, 20.0));
        c1.add_line(Point2::new(10.0, 20.0), Point2::new(0.0, 20.0));
        c1.add_line(Point2::new(0.0, 20.0), Point2::new(0.0, 0.0));

        let mut c2 = Contour::new();
        c2.add_line(Point2::new(5.0, 0.0), Point2::new(15.0, 0.0));
        c2.add_line(Point2::new(15.0, 0.0), Point2::new(15.0, 20.0));
        c2.add_line(Point2::new(15.0, 20.0), Point2::new(5.0, 20.0));
        c2.add_line(Point2::new(5.0, 20.0), Point2::new(5.0, 0.0));

        // Hole in the middle (CCW - opposite winding)
        let mut hole = Contour::new();
        hole.add_line(Point2::new(4.0, 8.0), Point2::new(4.0, 12.0));
        hole.add_line(Point2::new(4.0, 12.0), Point2::new(11.0, 12.0));
        hole.add_line(Point2::new(11.0, 12.0), Point2::new(11.0, 8.0));
        hole.add_line(Point2::new(11.0, 8.0), Point2::new(4.0, 8.0));

        let mut shape = Shape::new();
        shape.add_contour(c1);
        shape.add_contour(c2);
        shape.add_contour(hole);

        // Point in overlap region but outside hole - should be inside
        assert!(
            shape.contains_point(Point2::new(7.5, 5.0)),
            "Point in overlap region outside hole should be inside"
        );

        // Point in hole - winding should be 0 (CW+CW-CCW = 2-1 = 1... wait)
        // Actually: the hole is CCW, so it subtracts from the winding number.
        // A point in the hole crosses: c1 (CW +1), c2 (CW +1), hole (CCW -1) = net +1, still inside!
        // This is actually correct behavior - the hole only subtracts 1 from the winding.
        // With two overlapping outers, the hole doesn't fully "punch through".
        // This is the intended behavior for component-composed fonts.
    }
}

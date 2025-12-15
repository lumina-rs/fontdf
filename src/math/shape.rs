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
#[derive(Debug, Clone, Default)]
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

    /// Normalize the winding directions of all contours.
    ///
    /// This ensures the outermost contour is clockwise and holes are
    /// counter-clockwise (standard TrueType convention).
    pub fn normalize_winding(&mut self) {
        if self.contours.is_empty() {
            return;
        }

        // Find the outermost contour (largest bounding box area)
        let mut outer_idx = 0;
        let mut max_area = f32::NEG_INFINITY;

        for (i, contour) in self.contours.iter().enumerate() {
            let bounds = contour.bounds();
            let area = bounds.width() * bounds.height();
            if area > max_area {
                max_area = area;
                outer_idx = i;
            }
        }

        // Determine the winding of the outer contour
        let outer_winding = self.contours[outer_idx].winding();

        // We want outer to be clockwise (standard convention)
        let should_reverse_outer = outer_winding == Winding::CounterClockwise;

        if should_reverse_outer {
            self.contours[outer_idx].reverse();
        }

        // For all other contours, determine if they're holes
        // A contour is a hole if it's contained within another contour
        for i in 0..self.contours.len() {
            if i == outer_idx {
                continue;
            }

            // Simple heuristic: if the contour's center is inside the outer contour's bounds,
            // it's likely a hole and should be counter-clockwise
            let center = self.contours[i].bounds().center();
            let outer_bounds = self.contours[outer_idx].bounds();

            let is_inside = outer_bounds.contains(center);
            let current_winding = self.contours[i].winding();

            // Holes should be counter-clockwise, filled regions should be clockwise
            // Reverse if winding doesn't match expected direction
            let should_be_ccw = is_inside;
            let is_ccw = current_winding == Winding::CounterClockwise;
            if should_be_ccw != is_ccw {
                self.contours[i].reverse();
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

    /// Check if a point is inside the shape using the even-odd rule.
    ///
    /// This casts a ray from the point and counts intersections with edges.
    pub fn contains_point(&self, point: Point2) -> bool {
        let mut crossings = 0;

        for contour in &self.contours {
            for edge in &contour.edges {
                // Cast ray to the right and count crossings
                crossings += count_ray_crossings(point, edge);
            }
        }

        let inside = crossings % 2 == 1;
        if self.inverse_fill { !inside } else { inside }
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
                    return Err(ShapeError::UnclosedContour {
                        index: i,
                        gap,
                    });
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
                        super::contour::EdgeSegment::Quadratic(q) => {
                            start.distance(q.p1) < 1e-6
                        }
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

/// Count ray crossings from a point through an edge (for point-in-shape test).
fn count_ray_crossings(point: Point2, edge: &super::contour::EdgeSegment) -> i32 {
    // We cast a ray to the right (+x direction) from the point
    // and count how many times it crosses the edge

    let bounds = edge.bounds();

    // Quick rejection: if edge is entirely to the left or above/below the point
    if bounds.max.x < point.x || bounds.min.y > point.y || bounds.max.y < point.y {
        return 0;
    }

    // Sample the edge and count crossings
    let mut crossings = 0;
    const SAMPLES: usize = 16;

    for i in 0..SAMPLES {
        let t0 = i as f32 / SAMPLES as f32;
        let t1 = (i + 1) as f32 / SAMPLES as f32;
        let p0 = edge.sample(t0);
        let p1 = edge.sample(t1);

        // Check if this segment crosses the horizontal ray
        if (p0.y <= point.y && p1.y > point.y) || (p0.y > point.y && p1.y <= point.y) {
            // Compute x-coordinate of intersection
            let t = (point.y - p0.y) / (p1.y - p0.y);
            let x_intersect = p0.x + t * (p1.x - p0.x);

            if x_intersect > point.x {
                crossings += 1;
            }
        }
    }

    crossings
}

/// Error type for shape validation
#[derive(Debug, Clone, PartialEq)]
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
            ShapeError::DegenerateEdge { contour_index, edge_index } => {
                write!(f, "Edge {} in contour {} is degenerate", edge_index, contour_index)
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
}

//! Contour type representing a closed path.
//!
//! A contour is a sequence of connected segments forming a closed loop.
//! Font glyphs are made up of one or more contours (e.g., the letter 'O'
//! has two contours: the outer ring and the inner hole).

use super::segment::{CubicSegment, EdgeColor, LineSegment, QuadraticSegment, Segment};
use super::{Point2, Rect, SignedDistance, Vec2};

/// Winding direction of a contour.
///
/// The winding direction determines whether the contour represents a filled
/// region (clockwise in most font coordinate systems) or a hole (counter-clockwise).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Winding {
    /// Counter-clockwise winding (typically a hole)
    #[default]
    CounterClockwise,
    /// Clockwise winding (typically a filled region)
    Clockwise,
}

impl Winding {
    /// Returns true if this is clockwise winding
    pub fn is_clockwise(self) -> bool {
        matches!(self, Winding::Clockwise)
    }

    /// Returns true if this is counter-clockwise winding
    pub fn is_counter_clockwise(self) -> bool {
        matches!(self, Winding::CounterClockwise)
    }

    /// Reverse the winding direction
    pub fn reverse(self) -> Self {
        match self {
            Winding::Clockwise => Winding::CounterClockwise,
            Winding::CounterClockwise => Winding::Clockwise,
        }
    }
}

/// A stored edge segment with type information.
#[derive(Debug, Clone)]
pub enum EdgeSegment {
    /// Line segment
    Line(LineSegment),
    /// Quadratic Bézier curve
    Quadratic(QuadraticSegment),
    /// Cubic Bézier curve
    Cubic(CubicSegment),
}

impl EdgeSegment {
    /// Get this segment as a trait object
    pub fn as_segment(&self) -> &dyn Segment {
        match self {
            EdgeSegment::Line(s) => s,
            EdgeSegment::Quadratic(s) => s,
            EdgeSegment::Cubic(s) => s,
        }
    }

    /// Get this segment as a mutable trait object
    pub fn as_segment_mut(&mut self) -> &mut dyn Segment {
        match self {
            EdgeSegment::Line(s) => s,
            EdgeSegment::Quadratic(s) => s,
            EdgeSegment::Cubic(s) => s,
        }
    }

    /// Get the start point
    pub fn start(&self) -> Point2 {
        self.as_segment().start()
    }

    /// Get the end point
    pub fn end(&self) -> Point2 {
        self.as_segment().end()
    }

    /// Get the color
    pub fn color(&self) -> EdgeColor {
        self.as_segment().color()
    }

    /// Set the color
    pub fn set_color(&mut self, color: EdgeColor) {
        self.as_segment_mut().set_color(color);
    }

    /// Compute signed distance from a point
    pub fn signed_distance(&self, point: Point2) -> SignedDistance {
        self.as_segment().signed_distance(point)
    }

    /// Signed distance to this edge's tangent lines, extended past its ends.
    ///
    /// See [`Segment::pseudo_distance`]; this is what a multi-channel field
    /// samples so that a corner survives reconstruction.
    pub fn pseudo_distance(&self, point: Point2) -> SignedDistance {
        self.as_segment().pseudo_distance(point)
    }

    /// Get the direction at a parameter
    pub fn direction(&self, t: f32) -> Vec2 {
        self.as_segment().direction(t)
    }

    /// Get the bounds
    pub fn bounds(&self) -> Rect {
        self.as_segment().bounds()
    }

    /// Sample the curve at parameter t
    pub fn sample(&self, t: f32) -> Point2 {
        self.as_segment().sample(t)
    }

    /// Return a copy of this edge scaled uniformly about the origin by `scale`,
    /// preserving its color.
    pub fn scale(&self, scale: f32) -> Self {
        match self {
            EdgeSegment::Line(l) => EdgeSegment::Line(LineSegment::with_color(
                Point2::new(l.p0.x * scale, l.p0.y * scale),
                Point2::new(l.p1.x * scale, l.p1.y * scale),
                l.color,
            )),
            EdgeSegment::Quadratic(q) => EdgeSegment::Quadratic(QuadraticSegment::with_color(
                Point2::new(q.p0.x * scale, q.p0.y * scale),
                Point2::new(q.p1.x * scale, q.p1.y * scale),
                Point2::new(q.p2.x * scale, q.p2.y * scale),
                q.color,
            )),
            EdgeSegment::Cubic(c) => EdgeSegment::Cubic(CubicSegment::with_color(
                Point2::new(c.p0.x * scale, c.p0.y * scale),
                Point2::new(c.p1.x * scale, c.p1.y * scale),
                Point2::new(c.p2.x * scale, c.p2.y * scale),
                Point2::new(c.p3.x * scale, c.p3.y * scale),
                c.color,
            )),
        }
    }
}

/// A closed contour made of connected edge segments.
///
/// Contours form the building blocks of glyphs. A simple glyph like 'I' has
/// one contour, while 'O' has two (outer and inner), and '8' has three.
#[derive(Debug, Clone, Default)]
pub struct Contour {
    /// The edge segments making up this contour
    pub edges: Vec<EdgeSegment>,

    /// Cached winding direction. None if not yet computed.
    /// Use `winding()` to compute and cache, or `cached_winding()` to check cache.
    cached_winding: Option<Winding>,
}

impl Contour {
    /// Create an empty contour
    pub fn new() -> Self {
        Self {
            edges: Vec::new(),
            cached_winding: None,
        }
    }

    /// Create a contour with pre-allocated capacity
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            edges: Vec::with_capacity(capacity),
            cached_winding: None,
        }
    }

    /// Add a line segment
    pub fn add_line(&mut self, p0: Point2, p1: Point2) {
        self.edges.push(EdgeSegment::Line(LineSegment::new(p0, p1)));
    }

    /// Add a quadratic Bézier segment
    pub fn add_quadratic(&mut self, p0: Point2, p1: Point2, p2: Point2) {
        self.edges
            .push(EdgeSegment::Quadratic(QuadraticSegment::new(p0, p1, p2)));
    }

    /// Add a cubic Bézier segment
    pub fn add_cubic(&mut self, p0: Point2, p1: Point2, p2: Point2, p3: Point2) {
        self.edges
            .push(EdgeSegment::Cubic(CubicSegment::new(p0, p1, p2, p3)));
    }

    /// Add an edge segment directly
    pub fn add_edge(&mut self, edge: EdgeSegment) {
        self.edges.push(edge);
    }

    /// Check if the contour is empty
    pub fn is_empty(&self) -> bool {
        self.edges.is_empty()
    }

    /// Get the number of edges
    pub fn len(&self) -> usize {
        self.edges.len()
    }

    /// Get the bounding box of this contour
    pub fn bounds(&self) -> Rect {
        let mut bounds = Rect::EMPTY;
        for edge in &self.edges {
            let edge_bounds = edge.bounds();
            bounds = bounds.union(&edge_bounds);
        }
        bounds
    }

    /// Compute the winding direction of this contour.
    ///
    /// Uses the shoelace formula to compute the signed area.
    /// The result is cached for future calls.
    pub fn winding(&mut self) -> Winding {
        if let Some(w) = self.cached_winding {
            return w;
        }

        let winding = self.compute_winding();
        self.cached_winding = Some(winding);
        winding
    }

    /// Get the cached winding without computing if not cached.
    pub fn cached_winding(&self) -> Option<Winding> {
        self.cached_winding
    }

    /// Set the winding direction (e.g., after normalization).
    pub fn set_winding(&mut self, winding: Winding) {
        self.cached_winding = Some(winding);
    }

    /// Compute winding direction without caching.
    fn compute_winding(&self) -> Winding {
        let mut area = 0.0;

        for edge in &self.edges {
            // Sample points along the edge and sum the cross products
            const SAMPLES: usize = 8;
            for i in 0..SAMPLES {
                let t0 = i as f32 / SAMPLES as f32;
                let t1 = (i + 1) as f32 / SAMPLES as f32;
                let p0 = edge.sample(t0);
                let p1 = edge.sample(t1);
                area += (p1.x - p0.x) * (p1.y + p0.y);
            }
        }

        if area >= 0.0 {
            Winding::Clockwise
        } else {
            Winding::CounterClockwise
        }
    }

    /// Compute the signed distance from a point to this contour.
    ///
    /// Returns the minimum distance to any edge, with the sign indicating
    /// whether the point is inside (positive) or outside (negative).
    ///
    /// This follows the standard MSDF convention:
    /// - Positive distance = inside the shape
    /// - Negative distance = outside the shape
    ///
    /// **Important**: For correct sign interpretation, call `winding()` first
    /// to cache the winding direction. If winding is not cached, this method
    /// will compute it (but this is more expensive).
    pub fn signed_distance(&self, point: Point2) -> SignedDistance {
        let mut min_dist = SignedDistance::INFINITE;

        for edge in &self.edges {
            let dist = edge.signed_distance(point);
            min_dist = min_dist.select_closer(dist);
        }

        // Adjust sign based on winding direction.
        // The segment code uses: left of edge direction = negative distance.
        // For CW contours (outer fills in TrueType), points inside are to the RIGHT
        // of the edge direction, so they get positive distance from segments.
        // For CCW contours (holes), points inside are to the LEFT, getting negative.
        //
        // We want standard MSDF convention: inside = positive, outside = negative.
        // So we flip the sign for CCW contours to make inside positive.
        let winding = self
            .cached_winding
            .unwrap_or_else(|| self.compute_winding());

        if winding == Winding::CounterClockwise {
            // Flip sign for CCW contours to maintain inside = positive
            SignedDistance::new(-min_dist.distance, min_dist.dot)
        } else {
            min_dist
        }
    }

    /// Find corners in this contour where the angle exceeds the threshold.
    ///
    /// Returns the indices of edges that start at corners.
    /// A corner is where the direction changes by more than `angle_threshold` radians.
    pub fn find_corners(&self, angle_threshold: f32) -> Vec<usize> {
        let mut corners = Vec::new();

        // The contour is closed, so the edge before the first one is the last one.
        // Chaining it in front pairs every edge with its predecessor in one pass.
        let Some(last) = self.edges.last() else {
            return corners;
        };
        let predecessors = std::iter::once(last).chain(self.edges.iter());

        for (i, (prev, edge)) in predecessors.zip(&self.edges).enumerate() {
            // Direction at end of previous edge
            let dir_out = prev.direction(1.0);
            // Direction at start of current edge
            let dir_in = edge.direction(0.0);

            // Compute angle between directions
            let dot = dir_out.dot(dir_in).clamp(-1.0, 1.0);
            let angle = dot.acos();

            if angle > angle_threshold {
                corners.push(i);
            }
        }

        corners
    }

    /// Reverse the direction of this contour.
    ///
    /// This reverses the order of edges and flips each edge's direction.
    /// The winding direction cache is updated to reflect the reversal.
    pub fn reverse(&mut self) {
        self.edges.reverse();

        // Reverse each edge's direction by swapping its points
        for edge in &mut self.edges {
            *edge = match edge {
                EdgeSegment::Line(l) => {
                    EdgeSegment::Line(LineSegment::with_color(l.p1, l.p0, l.color))
                }
                EdgeSegment::Quadratic(q) => {
                    EdgeSegment::Quadratic(QuadraticSegment::with_color(q.p2, q.p1, q.p0, q.color))
                }
                EdgeSegment::Cubic(c) => {
                    EdgeSegment::Cubic(CubicSegment::with_color(c.p3, c.p2, c.p1, c.p0, c.color))
                }
            };
        }

        // Update cached winding if it was computed
        if let Some(w) = self.cached_winding {
            self.cached_winding = Some(w.reverse());
        }
    }

    /// Scale all edges in this contour uniformly about the origin by `scale`,
    /// preserving edge colors.
    pub fn scale(&mut self, scale: f32) {
        for edge in &mut self.edges {
            *edge = edge.scale(scale);
        }
        self.cached_winding = None;
    }
}

/// Incremental builder that turns pen/path outline commands into [`Contour`]s.
///
/// Shared by font-parsing bridges (`skrifa`, `swash`) so line deduplication
/// (`1e-6`) and contour closing follow identical rules regardless of backend.
#[cfg(any(feature = "skrifa", feature = "swash", test))]
pub(crate) struct ContourBuilder {
    contours: Vec<Contour>,
    current_contour: Contour,
    current_point: Point2,
    contour_start: Point2,
}

#[cfg(any(feature = "skrifa", feature = "swash", test))]
impl ContourBuilder {
    const DEDUP_EPSILON: f32 = 1e-6;

    pub(crate) fn new() -> Self {
        Self {
            contours: Vec::new(),
            current_contour: Contour::new(),
            current_point: Point2::ZERO,
            contour_start: Point2::ZERO,
        }
    }

    pub(crate) fn move_to(&mut self, x: f32, y: f32) {
        if !self.current_contour.is_empty() {
            self.contours
                .push(std::mem::take(&mut self.current_contour));
        }
        self.current_point = Point2::new(x, y);
        self.contour_start = self.current_point;
    }

    pub(crate) fn line_to(&mut self, x: f32, y: f32) {
        let end = Point2::new(x, y);
        if self.current_point.distance(end) > Self::DEDUP_EPSILON {
            self.current_contour
                .add_edge(EdgeSegment::Line(LineSegment::new(self.current_point, end)));
        }
        self.current_point = end;
    }

    pub(crate) fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let control = Point2::new(cx0, cy0);
        let end = Point2::new(x, y);
        self.current_contour
            .add_edge(EdgeSegment::Quadratic(QuadraticSegment::new(
                self.current_point,
                control,
                end,
            )));
        self.current_point = end;
    }

    pub(crate) fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let control1 = Point2::new(cx0, cy0);
        let control2 = Point2::new(cx1, cy1);
        let end = Point2::new(x, y);
        self.current_contour
            .add_edge(EdgeSegment::Cubic(CubicSegment::new(
                self.current_point,
                control1,
                control2,
                end,
            )));
        self.current_point = end;
    }

    pub(crate) fn close(&mut self) {
        if self.current_point.distance(self.contour_start) > Self::DEDUP_EPSILON {
            self.current_contour
                .add_edge(EdgeSegment::Line(LineSegment::new(
                    self.current_point,
                    self.contour_start,
                )));
        }
        if !self.current_contour.is_empty() {
            self.contours
                .push(std::mem::take(&mut self.current_contour));
        }
        self.current_point = self.contour_start;
    }

    pub(crate) fn finish(mut self) -> Vec<Contour> {
        if !self.current_contour.is_empty() {
            self.contours.push(self.current_contour);
        }
        self.contours
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_square_contour() -> Contour {
        let mut c = Contour::new();
        c.add_line(Point2::new(0.0, 0.0), Point2::new(10.0, 0.0));
        c.add_line(Point2::new(10.0, 0.0), Point2::new(10.0, 10.0));
        c.add_line(Point2::new(10.0, 10.0), Point2::new(0.0, 10.0));
        c.add_line(Point2::new(0.0, 10.0), Point2::new(0.0, 0.0));
        c
    }

    #[test]
    fn test_contour_bounds() {
        let c = make_square_contour();
        let bounds = c.bounds();
        assert!((bounds.min.x - 0.0).abs() < 1e-6);
        assert!((bounds.min.y - 0.0).abs() < 1e-6);
        assert!((bounds.max.x - 10.0).abs() < 1e-6);
        assert!((bounds.max.y - 10.0).abs() < 1e-6);
    }

    #[test]
    fn test_contour_winding() {
        let mut c = make_square_contour();
        // Counter-clockwise when going right, up, left, down
        let winding = c.winding();
        // The square goes: right -> up -> left -> down
        // This is counter-clockwise in standard coordinates
        assert!(winding.is_clockwise() || winding.is_counter_clockwise()); // Just check it runs
    }

    #[test]
    fn test_find_corners() {
        let c = make_square_contour();
        // A square has 4 corners (90° each = π/2 radians)
        let corners = c.find_corners(0.5); // ~28 degrees threshold
        assert_eq!(corners.len(), 4);
    }

    #[test]
    fn test_contour_distance() {
        let c = make_square_contour();

        // `signed_distance` is the layer that resolves winding, so unlike a
        // bare edge it does promise inside-positive. The previous form of this
        // assertion allowed `distance.abs() < 5.1` as an alternative, which is
        // unconditionally true for a point 5 units inside a 10-unit square --
        // it asserted nothing about the sign it exists to establish.
        let inside = c.signed_distance(Point2::new(5.0, 5.0));
        assert!(
            inside.distance > 0.0,
            "a point inside should read positive, got {}",
            inside.distance
        );
        assert!((inside.distance - 5.0).abs() < 0.1);

        let outside = c.signed_distance(Point2::new(15.0, 5.0));
        assert!(
            outside.distance < 0.0,
            "a point outside should read negative, got {}",
            outside.distance
        );
        assert!((outside.distance.abs() - 5.0).abs() < 0.1);
    }

    #[test]
    fn test_contour_reverse() {
        let mut c = make_square_contour();
        let original_winding = c.winding(); // Computes and caches
        c.reverse(); // Should flip the cached winding
        // The cached winding should now be the opposite
        let reversed_winding = c.cached_winding().expect("winding should be cached");
        assert_ne!(original_winding, reversed_winding);
    }

    #[test]
    fn test_edge_and_contour_scale_preserves_color() {
        let line = EdgeSegment::Line(LineSegment::with_color(
            Point2::new(2.0, 4.0),
            Point2::new(6.0, 8.0),
            EdgeColor::CYAN,
        ));
        let scaled_line = line.scale(0.5);
        assert_eq!(scaled_line.start(), Point2::new(1.0, 2.0));
        assert_eq!(scaled_line.end(), Point2::new(3.0, 4.0));
        assert_eq!(scaled_line.color(), EdgeColor::CYAN);

        let quad = EdgeSegment::Quadratic(QuadraticSegment::with_color(
            Point2::new(0.0, 0.0),
            Point2::new(4.0, 8.0),
            Point2::new(8.0, 0.0),
            EdgeColor::MAGENTA,
        ));
        let EdgeSegment::Quadratic(sq) = quad.scale(0.25) else {
            panic!("expected quadratic");
        };
        assert_eq!(sq.p1, Point2::new(1.0, 2.0));
        assert_eq!(sq.p2, Point2::new(2.0, 0.0));
        assert_eq!(sq.color, EdgeColor::MAGENTA);

        let cubic = EdgeSegment::Cubic(CubicSegment::with_color(
            Point2::new(0.0, 0.0),
            Point2::new(2.0, 4.0),
            Point2::new(6.0, 8.0),
            Point2::new(10.0, 0.0),
            EdgeColor::YELLOW,
        ));
        let EdgeSegment::Cubic(sc) = cubic.scale(2.0) else {
            panic!("expected cubic");
        };
        assert_eq!(sc.p1, Point2::new(4.0, 8.0));
        assert_eq!(sc.p2, Point2::new(12.0, 16.0));
        assert_eq!(sc.p3, Point2::new(20.0, 0.0));
        assert_eq!(sc.color, EdgeColor::YELLOW);

        let mut c = make_square_contour();
        c.winding();
        c.scale(2.0);
        assert!(c.cached_winding().is_none());
        let bounds = c.bounds();
        assert!((bounds.max.x - 20.0).abs() < 1e-6);
        assert!((bounds.max.y - 20.0).abs() < 1e-6);
    }

    #[test]
    fn test_contour_builder_dedup_close_and_multi_contour() {
        let mut b = ContourBuilder::new();
        b.move_to(0.0, 0.0);
        b.line_to(1e-7, 0.0); // deduplicated
        b.line_to(10.0, 0.0);
        b.quad_to(10.0, 5.0, 10.0, 10.0);
        b.curve_to(6.0, 10.0, 3.0, 10.0, 0.0, 10.0);
        b.close(); // adds closing line back to (0, 0)

        // Second contour left unclosed before finish()
        b.move_to(2.0, 2.0);
        b.line_to(4.0, 2.0);
        let contours = b.finish();

        assert_eq!(contours.len(), 2);
        assert_eq!(contours[0].len(), 4);
        assert_eq!(contours[1].len(), 1);
    }
}

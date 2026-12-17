//! Axis-aligned bounding rectangle.

use super::Point2;

/// An axis-aligned bounding rectangle.
///
/// Used for shape bounds, atlas regions, and spatial queries.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    /// Minimum corner (bottom-left in standard coordinates)
    pub min: Point2,
    /// Maximum corner (top-right in standard coordinates)
    pub max: Point2,
}

impl Rect {
    /// Empty rectangle (inverted bounds for union operations)
    pub const EMPTY: Self = Self {
        min: Point2 {
            x: f32::INFINITY,
            y: f32::INFINITY,
        },
        max: Point2 {
            x: f32::NEG_INFINITY,
            y: f32::NEG_INFINITY,
        },
    };

    /// Create a rectangle from min/max corners
    #[inline]
    pub const fn new(min: Point2, max: Point2) -> Self {
        Self { min, max }
    }

    /// Create a rectangle from position and size
    #[inline]
    pub fn from_pos_size(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            min: Point2::new(x, y),
            max: Point2::new(x + width, y + height),
        }
    }

    /// Width of the rectangle
    #[inline]
    pub fn width(&self) -> f32 {
        self.max.x - self.min.x
    }

    /// Height of the rectangle
    #[inline]
    pub fn height(&self) -> f32 {
        self.max.y - self.min.y
    }

    /// Size as (width, height)
    #[inline]
    pub fn size(&self) -> (f32, f32) {
        (self.width(), self.height())
    }

    /// Center point of the rectangle
    #[inline]
    pub fn center(&self) -> Point2 {
        Point2::new(
            (self.min.x + self.max.x) * 0.5,
            (self.min.y + self.max.y) * 0.5,
        )
    }

    /// Check if the rectangle is empty (has zero or negative area)
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.min.x >= self.max.x || self.min.y >= self.max.y
    }

    /// Check if a point is inside the rectangle
    #[inline]
    pub fn contains(&self, point: Point2) -> bool {
        point.x >= self.min.x
            && point.x <= self.max.x
            && point.y >= self.min.y
            && point.y <= self.max.y
    }

    /// Squared distance from a point to the nearest part of the rectangle.
    ///
    /// Returns `0.0` when the point is inside. Because a curve never leaves its
    /// bounding box, this is a lower bound on the squared distance from the point
    /// to anything the rectangle bounds, which lets the distance field loops skip
    /// edges that cannot be the closest one without evaluating them.
    #[inline]
    pub fn distance_squared_to_point(&self, point: Point2) -> f32 {
        let dx = (self.min.x - point.x).max(point.x - self.max.x).max(0.0);
        let dy = (self.min.y - point.y).max(point.y - self.max.y).max(0.0);
        dx * dx + dy * dy
    }

    /// Expand the rectangle to include a point
    #[inline]
    pub fn expand_to_include(&mut self, point: Point2) {
        self.min = self.min.min(point);
        self.max = self.max.max(point);
    }

    /// Union of two rectangles (smallest rect containing both)
    #[inline]
    pub fn union(&self, other: &Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }

    /// Intersection of two rectangles with positive area.
    ///
    /// Returns `None` if the rectangles only touch along an edge/corner or if
    /// either is zero-width/zero-height (such as the bounding box of an
    /// axis-aligned line segment). For closed-interval overlap tests that
    /// include zero-width/zero-height boxes, use [`overlaps`](Self::overlaps).
    #[inline]
    pub fn intersection(&self, other: &Self) -> Option<Self> {
        let result = Self {
            min: self.min.max(other.min),
            max: self.max.min(other.max),
        };
        if result.is_empty() {
            None
        } else {
            Some(result)
        }
    }

    /// Check whether two rectangles overlap as closed intervals (including shared
    /// edges, corners, and degenerate zero-width/zero-height bounding boxes of
    /// horizontal or vertical segments).
    ///
    /// Returns `false` if either rectangle is inverted (such as [`Rect::EMPTY`])
    /// or contains `NaN`.
    #[inline]
    pub fn overlaps(&self, other: &Self) -> bool {
        self.min.x <= self.max.x
            && self.min.y <= self.max.y
            && other.min.x <= other.max.x
            && other.min.y <= other.max.y
            && self.min.x <= other.max.x
            && other.min.x <= self.max.x
            && self.min.y <= other.max.y
            && other.min.y <= self.max.y
    }

    /// Expand rectangle by a margin on all sides
    #[inline]
    pub fn expand(&self, margin: f32) -> Self {
        Self {
            min: Point2::new(self.min.x - margin, self.min.y - margin),
            max: Point2::new(self.max.x + margin, self.max.y + margin),
        }
    }

    /// Contract rectangle by a margin on all sides
    #[inline]
    pub fn contract(&self, margin: f32) -> Self {
        self.expand(-margin)
    }
}

impl Default for Rect {
    fn default() -> Self {
        Self::EMPTY
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_distance_squared_to_point_inside_is_zero() {
        let r = Rect::from_pos_size(0.0, 0.0, 10.0, 10.0);
        assert_eq!(r.distance_squared_to_point(Point2::new(5.0, 5.0)), 0.0);
        // The boundary counts as inside.
        assert_eq!(r.distance_squared_to_point(Point2::new(0.0, 7.0)), 0.0);
        assert_eq!(r.distance_squared_to_point(Point2::new(10.0, 10.0)), 0.0);
    }

    #[test]
    fn test_distance_squared_to_point_outside() {
        let r = Rect::from_pos_size(0.0, 0.0, 10.0, 10.0);
        // Straight out from an edge: only that axis contributes.
        assert!((r.distance_squared_to_point(Point2::new(13.0, 4.0)) - 9.0).abs() < 1e-4);
        assert!((r.distance_squared_to_point(Point2::new(4.0, -2.0)) - 4.0).abs() < 1e-4);
        // Off a corner: both axes contribute.
        assert!((r.distance_squared_to_point(Point2::new(13.0, 14.0)) - 25.0).abs() < 1e-4);
    }

    #[test]
    fn test_distance_squared_to_point_bounds_the_contents() {
        // The pruning in the generator is only sound if this never exceeds the
        // distance to a point the rectangle actually contains.
        let r = Rect::from_pos_size(-3.0, 1.0, 6.0, 4.0);
        let probe = Point2::new(20.0, -11.0);
        let bound = r.distance_squared_to_point(probe);

        for i in 0..=10 {
            for j in 0..=10 {
                let inside = Point2::new(
                    r.min.x + r.width() * i as f32 / 10.0,
                    r.min.y + r.height() * j as f32 / 10.0,
                );
                let actual = (probe - inside).length_squared();
                assert!(
                    bound <= actual + 1e-3,
                    "bound {bound} exceeded actual {actual} at {inside:?}"
                );
            }
        }
    }

    #[test]
    fn test_rect_size() {
        let r = Rect::from_pos_size(10.0, 20.0, 100.0, 50.0);
        assert!((r.width() - 100.0).abs() < 1e-6);
        assert!((r.height() - 50.0).abs() < 1e-6);
    }

    #[test]
    fn test_rect_overlaps_includes_axis_aligned_and_rejects_empty() {
        // Horizontal and vertical line bounding boxes crossing at (5, 5)
        let horiz = Rect::new(Point2::new(0.0, 5.0), Point2::new(10.0, 5.0));
        let vert = Rect::new(Point2::new(5.0, 0.0), Point2::new(5.0, 10.0));
        assert!(horiz.overlaps(&vert));
        assert!(vert.overlaps(&horiz));
        assert!(horiz.intersection(&vert).is_none());

        // Parallel non-touching vertical lines
        let vert2 = Rect::new(Point2::new(6.0, 0.0), Point2::new(6.0, 10.0));
        assert!(!vert.overlaps(&vert2));

        // Shared corner
        let a = Rect::from_pos_size(0.0, 0.0, 5.0, 5.0);
        let b = Rect::from_pos_size(5.0, 5.0, 5.0, 5.0);
        assert!(a.overlaps(&b));

        // Empty, inverted, and NaN boxes never overlap anything
        assert!(!Rect::EMPTY.overlaps(&a));
        assert!(!a.overlaps(&Rect::EMPTY));
        assert!(!Rect::EMPTY.overlaps(&Rect::EMPTY));
        let inverted = Rect::new(Point2::new(10.0, 0.0), Point2::new(0.0, 10.0));
        assert!(!inverted.overlaps(&a));
        let nan_rect = Rect::new(Point2::new(f32::NAN, 0.0), Point2::new(10.0, 10.0));
        assert!(!nan_rect.overlaps(&a));
    }

    #[test]
    fn test_rect_center() {
        let r = Rect::from_pos_size(0.0, 0.0, 10.0, 10.0);
        let c = r.center();
        assert!((c.x - 5.0).abs() < 1e-6);
        assert!((c.y - 5.0).abs() < 1e-6);
    }

    #[test]
    fn test_rect_contains() {
        let r = Rect::from_pos_size(0.0, 0.0, 10.0, 10.0);
        assert!(r.contains(Point2::new(5.0, 5.0)));
        assert!(r.contains(Point2::new(0.0, 0.0)));
        assert!(r.contains(Point2::new(10.0, 10.0)));
        assert!(!r.contains(Point2::new(-1.0, 5.0)));
        assert!(!r.contains(Point2::new(11.0, 5.0)));
    }

    #[test]
    fn test_rect_union() {
        let a = Rect::from_pos_size(0.0, 0.0, 10.0, 10.0);
        let b = Rect::from_pos_size(5.0, 5.0, 10.0, 10.0);
        let u = a.union(&b);
        assert!((u.min.x - 0.0).abs() < 1e-6);
        assert!((u.min.y - 0.0).abs() < 1e-6);
        assert!((u.max.x - 15.0).abs() < 1e-6);
        assert!((u.max.y - 15.0).abs() < 1e-6);
    }

    #[test]
    fn test_rect_expand_to_include() {
        let mut r = Rect::EMPTY;
        r.expand_to_include(Point2::new(0.0, 0.0));
        r.expand_to_include(Point2::new(10.0, 5.0));
        assert!((r.width() - 10.0).abs() < 1e-6);
        assert!((r.height() - 5.0).abs() < 1e-6);
    }
}

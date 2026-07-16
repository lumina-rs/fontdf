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

    /// Intersection of two rectangles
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
    fn test_rect_size() {
        let r = Rect::from_pos_size(10.0, 20.0, 100.0, 50.0);
        assert!((r.width() - 100.0).abs() < 1e-6);
        assert!((r.height() - 50.0).abs() < 1e-6);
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

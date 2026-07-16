//! Signed distance type for SDF calculations.
//!
//! The signed distance encodes both the distance to an edge and additional
//! information needed for multi-channel SDF generation.

use std::cmp::Ordering;

/// A signed distance value with pseudo-distance for corner handling.
///
/// The signed distance is positive outside the shape and negative inside.
/// The pseudo-distance component helps handle corners correctly in MSDF generation.
///
/// When comparing distances, we use both the actual distance and the pseudo-distance
/// to determine which edge is "closer" in a way that preserves sharp corners.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SignedDistance {
    /// The actual signed distance to the edge.
    /// Positive = outside, Negative = inside.
    pub distance: f32,

    /// Pseudo-distance based on the dot product of the direction to the
    /// closest point and the edge's direction at that point.
    /// Used for tie-breaking when multiple edges are equidistant.
    pub dot: f32,
}

impl SignedDistance {
    /// Infinite distance (used for initialization)
    pub const INFINITE: Self = Self {
        distance: f32::NEG_INFINITY,
        dot: 1.0,
    };

    /// Zero distance
    pub const ZERO: Self = Self {
        distance: 0.0,
        dot: 0.0,
    };

    /// Create a new signed distance
    #[inline]
    pub const fn new(distance: f32, dot: f32) -> Self {
        Self { distance, dot }
    }

    /// Create a positive (outside) distance
    #[inline]
    pub fn positive(distance: f32) -> Self {
        Self {
            distance: distance.abs(),
            dot: 0.0,
        }
    }

    /// Create a negative (inside) distance
    #[inline]
    pub fn negative(distance: f32) -> Self {
        Self {
            distance: -distance.abs(),
            dot: 0.0,
        }
    }

    /// Absolute distance value
    #[inline]
    pub fn abs(&self) -> f32 {
        self.distance.abs()
    }

    /// Returns true if this represents a point inside the shape
    #[inline]
    pub fn is_inside(&self) -> bool {
        self.distance < 0.0
    }

    /// Returns true if this represents a point outside the shape
    #[inline]
    pub fn is_outside(&self) -> bool {
        self.distance > 0.0
    }

    /// Compare two distances, considering both distance and pseudo-distance.
    ///
    /// Returns the "closer" distance, which for MSDF purposes means:
    /// - If absolute distances differ significantly, use the smaller one
    /// - If absolute distances are similar, use the pseudo-distance (dot) as tie-breaker
    pub fn select_closer(self, other: Self) -> Self {
        if self < other {
            self
        } else {
            other
        }
    }

    /// Compare with tolerance for floating point comparison
    fn compare_with_tolerance(&self, other: &Self) -> Ordering {
        // Compare absolute distances first
        let abs_self = self.distance.abs();
        let abs_other = other.distance.abs();

        // If distances are clearly different, use that
        if (abs_self - abs_other).abs() > 1e-6 {
            return abs_self.partial_cmp(&abs_other).unwrap_or(Ordering::Equal);
        }

        // Distances are similar - use dot product as tie-breaker
        // Higher dot = more perpendicular = better distance estimate
        other
            .dot
            .abs()
            .partial_cmp(&self.dot.abs())
            .unwrap_or(Ordering::Equal)
    }
}

impl Default for SignedDistance {
    fn default() -> Self {
        Self::INFINITE
    }
}

impl PartialOrd for SignedDistance {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.compare_with_tolerance(other))
    }
}

// Note: We intentionally don't implement Ord because floating point
// comparison isn't total, and the comparison semantics are specialized
// for SDF purposes.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_signed_distance_ordering() {
        let close = SignedDistance::new(1.0, 0.5);
        let far = SignedDistance::new(2.0, 0.5);
        assert!(close < far);
    }

    #[test]
    fn test_signed_distance_dot_tiebreaker() {
        let a = SignedDistance::new(1.0, 0.9);
        let b = SignedDistance::new(1.0, 0.1);
        // b has lower dot (less perpendicular), so a should be "less" (better)
        assert!(a < b);
    }

    #[test]
    fn test_signed_distance_inside_outside() {
        let inside = SignedDistance::negative(1.0);
        let outside = SignedDistance::positive(1.0);
        assert!(inside.is_inside());
        assert!(!inside.is_outside());
        assert!(outside.is_outside());
        assert!(!outside.is_inside());
    }

    #[test]
    fn test_select_closer() {
        let a = SignedDistance::new(1.0, 0.5);
        let b = SignedDistance::new(2.0, 0.5);
        assert_eq!(a.select_closer(b), a);
        assert_eq!(b.select_closer(a), a);
    }
}

//! Signed distance type for SDF calculations.
//!
//! The signed distance encodes both the distance to an edge and additional
//! information needed for multi-channel SDF generation.

use std::cmp::Ordering;

/// A distance to one edge, with the alignment needed to break ties between
/// edges that meet at a corner.
///
/// **The sign alone does not say inside or outside.** An edge signs by which
/// side of its own direction the point falls on, so the meaning depends on the
/// contour's winding: inside is positive around a clockwise contour and
/// negative around a counter-clockwise one.
/// [`Contour::signed_distance`](crate::math::Contour::signed_distance) applies
/// the winding and does yield inside-positive, matching the encoded field; the
/// generator instead keeps the raw per-edge values and orients them against one
/// non-zero winding test per pixel, because overlapping contours make
/// per-contour winding the wrong authority. Whichever is in play, it is the
/// caller's to know -- this type only carries the number.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SignedDistance {
    /// Distance to the edge. Its magnitude is how far; its sign is which side
    /// of the edge's own direction, which is not the same as inside or outside.
    pub distance: f32,

    /// |cos| between the edge's direction and the vector to the point, so zero
    /// is square on to the edge and one is pointing straight at it. Used to
    /// choose between edges that are equidistant, which is the pair meeting at
    /// a corner; the squarer one is the one that describes the outline there.
    pub dot: f32,
}

impl SignedDistance {
    /// The starting value for a search for the nearest edge: infinitely far,
    /// and maximally glancing so that it also loses every tie.
    ///
    /// Positive, not negative. Comparison goes through the magnitude, so the
    /// sign never mattered operationally -- but this was `NEG_INFINITY`,
    /// inherited from msdfgen, where it reads "infinitely outside" under that
    /// project's inside-positive convention. Carried across to a type whose
    /// sign means something else entirely, it only read as a side the sentinel
    /// has no business claiming.
    pub const INFINITE: Self = Self {
        distance: f32::INFINITY,
        dot: 1.0,
    };

    /// Create a new signed distance
    #[inline]
    pub const fn new(distance: f32, dot: f32) -> Self {
        Self { distance, dot }
    }

    /// Compare two distances, considering both distance and pseudo-distance.
    ///
    /// Returns the "closer" distance, which for MSDF purposes means:
    /// - If absolute distances differ significantly, use the smaller one
    /// - If absolute distances are similar, prefer the more orthogonal edge
    pub fn select_closer(self, other: Self) -> Self {
        if self < other { self } else { other }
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

        // Distances are similar, which is what happens at a corner: the two
        // edges meeting there are both nearest at the shared vertex. `dot` is
        // |cos| between the edge's direction and the vector to the point, so
        // *lower* is more orthogonal, and the more orthogonal edge is the one
        // whose extension past the vertex describes the outline -- the other is
        // pointing away from the point. Preferring the higher one instead picks
        // the edge that runs alongside the point, and a multi-channel field then
        // reconstructs a spur off the corner rather than the corner.
        self.dot
            .abs()
            .partial_cmp(&other.dot.abs())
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
        // `dot` is |cos| between the edge's direction and the vector to the
        // point: 0 means the point sits square off the edge, 1 means the edge
        // points straight at it. Equidistant edges are the two meeting at a
        // corner, and the one to believe is the orthogonal one -- the other
        // merely runs past the point on its way somewhere else.
        let orthogonal = SignedDistance::new(1.0, 0.1);
        let glancing = SignedDistance::new(1.0, 0.9);
        assert!(orthogonal < glancing);
        assert_eq!(orthogonal.select_closer(glancing), orthogonal);

        // Only a tie hands over to `dot`; a clearly nearer edge wins outright
        // however badly aligned it is.
        let near_but_glancing = SignedDistance::new(1.0, 0.99);
        let far_but_square = SignedDistance::new(2.0, 0.0);
        assert!(near_but_glancing < far_but_square);
    }

    #[test]
    fn infinite_loses_every_comparison() {
        // The only thing the sentinel has to do. It is compared by magnitude,
        // so a real edge must displace it from either side, and `dot` must not
        // let it survive a tie either.
        for candidate in [
            SignedDistance::new(1.0, 0.0),
            SignedDistance::new(-1.0, 0.0),
            SignedDistance::new(f32::MAX, 1.0),
        ] {
            assert_eq!(
                SignedDistance::INFINITE.select_closer(candidate),
                candidate,
                "{candidate:?} should displace the sentinel"
            );
        }
        assert!(SignedDistance::INFINITE.distance.is_sign_positive());
    }

    #[test]
    fn test_select_closer() {
        let a = SignedDistance::new(1.0, 0.5);
        let b = SignedDistance::new(2.0, 0.5);
        assert_eq!(a.select_closer(b), a);
        assert_eq!(b.select_closer(a), a);
    }
}

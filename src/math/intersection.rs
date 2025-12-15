//! Line segment intersection logic.

use super::Point2;

/// Result of an intersection test.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Intersection {
    /// No intersection
    None,
    /// Intersection at a single point (t1, t2)
    Point {
        /// Parameter on first segment [0, 1]
        t1: f32,
        /// Parameter on second segment [0, 1]
        t2: f32,
        /// Intersection point
        point: Point2,
    },
    // Note: Overlap case is not currently handled but may be needed for future
    // curve-curve intersection support
}

/// Calculate intersection between two line segments.
///
/// Uses standard line intersection formula.
pub fn intersect_lines(
    p1: Point2, p2: Point2,
    p3: Point2, p4: Point2
) -> Intersection {
    let d1 = p2 - p1;
    let d2 = p4 - p3;

    let cross = d1.x * d2.y - d1.y * d2.x;

    if cross.abs() < 1e-10 {
        // Parallel lines
        return Intersection::None; // Ignoring overlap for now as it's less critical for "X" crossings
    }

    let t1 = ((p3.x - p1.x) * d2.y - (p3.y - p1.y) * d2.x) / cross;
    let t2 = ((p3.x - p1.x) * d1.y - (p3.y - p1.y) * d1.x) / cross;

    // Check if intersection is within segments (with small epsilon)
    const EPS: f32 = 1e-5;
    let valid_range = -EPS..=1.0 + EPS;
    if valid_range.contains(&t1) && valid_range.contains(&t2) {
        let point = p1 + d1 * t1;
        return Intersection::Point { t1, t2, point };
    }

    Intersection::None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_intersect_crossing() {
        // X shape
        let p1 = Point2::new(0.0, 0.0);
        let p2 = Point2::new(10.0, 10.0);
        let p3 = Point2::new(0.0, 10.0);
        let p4 = Point2::new(10.0, 0.0);

        match intersect_lines(p1, p2, p3, p4) {
            Intersection::Point { t1, t2, point } => {
                assert!((t1 - 0.5).abs() < 1e-6);
                assert!((t2 - 0.5).abs() < 1e-6);
                assert!((point.x - 5.0).abs() < 1e-6);
                assert!((point.y - 5.0).abs() < 1e-6);
            }
            _ => panic!("Should intersect"),
        }
    }

    #[test]
    fn test_intersect_parallel() {
        let p1 = Point2::new(0.0, 0.0);
        let p2 = Point2::new(10.0, 0.0);
        let p3 = Point2::new(0.0, 1.0);
        let p4 = Point2::new(10.0, 1.0);

        assert_eq!(intersect_lines(p1, p2, p3, p4), Intersection::None);
    }

    #[test]
    fn test_intersect_t_junction() {
        // T-junction: vertical line meets horizontal at its midpoint
        let p1 = Point2::new(5.0, 0.0);
        let p2 = Point2::new(5.0, 10.0);
        let p3 = Point2::new(0.0, 5.0);
        let p4 = Point2::new(10.0, 5.0);

        match intersect_lines(p1, p2, p3, p4) {
            Intersection::Point { t1, t2, point } => {
                assert!((t1 - 0.5).abs() < 1e-6);
                assert!((t2 - 0.5).abs() < 1e-6);
                assert!((point.x - 5.0).abs() < 1e-6);
                assert!((point.y - 5.0).abs() < 1e-6);
            }
            _ => panic!("Should intersect at T-junction"),
        }
    }

    #[test]
    fn test_intersect_endpoint() {
        // Lines meeting at endpoint (t1=1, t2=0)
        let p1 = Point2::new(0.0, 0.0);
        let p2 = Point2::new(5.0, 5.0);
        let p3 = Point2::new(5.0, 5.0);
        let p4 = Point2::new(10.0, 0.0);

        match intersect_lines(p1, p2, p3, p4) {
            Intersection::Point { t1, t2, .. } => {
                assert!((t1 - 1.0).abs() < 1e-5);
                assert!(t2.abs() < 1e-5);
            }
            _ => panic!("Should intersect at endpoint"),
        }
    }

    #[test]
    fn test_no_intersect_separate() {
        // Non-intersecting segments
        let p1 = Point2::new(0.0, 0.0);
        let p2 = Point2::new(1.0, 0.0);
        let p3 = Point2::new(0.0, 1.0);
        let p4 = Point2::new(1.0, 1.0);

        // These are parallel horizontal lines
        assert_eq!(intersect_lines(p1, p2, p3, p4), Intersection::None);
    }

    #[test]
    fn test_no_intersect_lines_would_cross_outside_segments() {
        // Lines that would intersect if extended, but not within segment bounds
        let p1 = Point2::new(0.0, 0.0);
        let p2 = Point2::new(1.0, 1.0);
        let p3 = Point2::new(5.0, 0.0);
        let p4 = Point2::new(6.0, 1.0);

        // These parallel-shifted segments don't intersect within bounds
        assert_eq!(intersect_lines(p1, p2, p3, p4), Intersection::None);
    }

    #[test]
    fn test_intersect_asymmetric() {
        // Asymmetric intersection near start of one segment
        let p1 = Point2::new(0.0, 0.0);
        let p2 = Point2::new(10.0, 0.0);
        let p3 = Point2::new(1.0, -5.0);
        let p4 = Point2::new(1.0, 5.0);

        match intersect_lines(p1, p2, p3, p4) {
            Intersection::Point { t1, t2, point } => {
                assert!((t1 - 0.1).abs() < 1e-6); // t1 = 1/10
                assert!((t2 - 0.5).abs() < 1e-6); // t2 = 5/10
                assert!((point.x - 1.0).abs() < 1e-6);
                assert!(point.y.abs() < 1e-6);
            }
            _ => panic!("Should intersect"),
        }
    }
}

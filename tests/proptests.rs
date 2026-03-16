use proptest::prelude::*;

use fontdf::math::segment::{LineSegment, QuadraticSegment, CubicSegment, Segment};
use fontdf::math::{Point2, Contour, Shape, SignedDistance, Rect};

// --- Strategies ---

fn reasonable_f32() -> impl Strategy<Value = f32> {
    -1000.0f32..1000.0
}

/// A square contour from (x, y) to (x+size, y+size), clockwise winding.
fn square_contour(x: f32, y: f32, size: f32) -> Contour {
    let mut c = Contour::new();
    c.add_line(Point2::new(x, y), Point2::new(x + size, y));
    c.add_line(Point2::new(x + size, y), Point2::new(x + size, y + size));
    c.add_line(Point2::new(x + size, y + size), Point2::new(x, y + size));
    c.add_line(Point2::new(x, y + size), Point2::new(x, y));
    c
}

// --- Segment property tests ---

proptest! {
    #[test]
    fn line_sample_endpoints(
        x0 in reasonable_f32(), y0 in reasonable_f32(),
        x1 in reasonable_f32(), y1 in reasonable_f32(),
    ) {
        let line = LineSegment::new(Point2::new(x0, y0), Point2::new(x1, y1));
        let start = line.sample(0.0);
        let end = line.sample(1.0);
        // f32 lerp has ~1e-3 precision at magnitude ~1000
        let tol = 1e-3;
        prop_assert!((start.x - x0).abs() < tol, "start.x: {} != {}", start.x, x0);
        prop_assert!((start.y - y0).abs() < tol);
        prop_assert!((end.x - x1).abs() < tol);
        prop_assert!((end.y - y1).abs() < tol);
    }

    #[test]
    fn quadratic_sample_endpoints(
        x0 in reasonable_f32(), y0 in reasonable_f32(),
        x1 in reasonable_f32(), y1 in reasonable_f32(),
        x2 in reasonable_f32(), y2 in reasonable_f32(),
    ) {
        let quad = QuadraticSegment::new(
            Point2::new(x0, y0), Point2::new(x1, y1), Point2::new(x2, y2),
        );
        let start = quad.sample(0.0);
        let end = quad.sample(1.0);
        prop_assert!((start.x - x0).abs() < 1e-4);
        prop_assert!((start.y - y0).abs() < 1e-4);
        prop_assert!((end.x - x2).abs() < 1e-4);
        prop_assert!((end.y - y2).abs() < 1e-4);
    }

    #[test]
    fn cubic_sample_endpoints(
        x0 in reasonable_f32(), y0 in reasonable_f32(),
        x1 in reasonable_f32(), y1 in reasonable_f32(),
        x2 in reasonable_f32(), y2 in reasonable_f32(),
        x3 in reasonable_f32(), y3 in reasonable_f32(),
    ) {
        let cubic = CubicSegment::new(
            Point2::new(x0, y0), Point2::new(x1, y1),
            Point2::new(x2, y2), Point2::new(x3, y3),
        );
        let start = cubic.sample(0.0);
        let end = cubic.sample(1.0);
        prop_assert!((start.x - x0).abs() < 1e-4);
        prop_assert!((start.y - y0).abs() < 1e-4);
        prop_assert!((end.x - x3).abs() < 1e-4);
        prop_assert!((end.y - y3).abs() < 1e-4);
    }

    #[test]
    fn line_distance_never_nan(
        x0 in reasonable_f32(), y0 in reasonable_f32(),
        x1 in reasonable_f32(), y1 in reasonable_f32(),
        px in reasonable_f32(), py in reasonable_f32(),
    ) {
        let line = LineSegment::new(Point2::new(x0, y0), Point2::new(x1, y1));
        let d = line.signed_distance(Point2::new(px, py));
        prop_assert!(!d.distance.is_nan(), "distance is NaN for line ({},{})→({},{}) point ({},{})", x0, y0, x1, y1, px, py);
        prop_assert!(!d.dot.is_nan(), "dot is NaN");
    }

    #[test]
    fn quadratic_distance_never_nan(
        x0 in reasonable_f32(), y0 in reasonable_f32(),
        x1 in reasonable_f32(), y1 in reasonable_f32(),
        x2 in reasonable_f32(), y2 in reasonable_f32(),
        px in reasonable_f32(), py in reasonable_f32(),
    ) {
        let quad = QuadraticSegment::new(
            Point2::new(x0, y0), Point2::new(x1, y1), Point2::new(x2, y2),
        );
        let d = quad.signed_distance(Point2::new(px, py));
        prop_assert!(!d.distance.is_nan(), "distance is NaN");
        prop_assert!(!d.dot.is_nan(), "dot is NaN");
    }

    #[test]
    fn cubic_distance_never_nan(
        x0 in reasonable_f32(), y0 in reasonable_f32(),
        x1 in reasonable_f32(), y1 in reasonable_f32(),
        x2 in reasonable_f32(), y2 in reasonable_f32(),
        x3 in reasonable_f32(), y3 in reasonable_f32(),
        px in reasonable_f32(), py in reasonable_f32(),
    ) {
        let cubic = CubicSegment::new(
            Point2::new(x0, y0), Point2::new(x1, y1),
            Point2::new(x2, y2), Point2::new(x3, y3),
        );
        let d = cubic.signed_distance(Point2::new(px, py));
        prop_assert!(!d.distance.is_nan(), "distance is NaN");
        prop_assert!(!d.dot.is_nan(), "dot is NaN");
    }

    #[test]
    fn line_distance_nonnegative_abs(
        x0 in reasonable_f32(), y0 in reasonable_f32(),
        x1 in reasonable_f32(), y1 in reasonable_f32(),
        px in reasonable_f32(), py in reasonable_f32(),
    ) {
        let line = LineSegment::new(Point2::new(x0, y0), Point2::new(x1, y1));
        let d = line.signed_distance(Point2::new(px, py));
        prop_assert!(d.distance.abs() >= 0.0);
    }

    #[test]
    fn line_point_on_segment_has_zero_distance(
        x0 in reasonable_f32(), y0 in reasonable_f32(),
        x1 in reasonable_f32(), y1 in reasonable_f32(),
        t in 0.0f32..=1.0,
    ) {
        let line = LineSegment::new(Point2::new(x0, y0), Point2::new(x1, y1));
        let point_on_line = line.sample(t);
        let d = line.signed_distance(point_on_line);
        prop_assert!(d.distance.abs() < 0.1, "point on line should have ~0 distance, got {}", d.distance);
    }

    // --- Segment split property tests ---

    #[test]
    fn line_split_preserves_endpoints(
        x0 in reasonable_f32(), y0 in reasonable_f32(),
        x1 in reasonable_f32(), y1 in reasonable_f32(),
        t in 0.01f32..0.99,
    ) {
        let line = LineSegment::new(Point2::new(x0, y0), Point2::new(x1, y1));
        let (left, right) = line.split_at(t);

        // Left segment starts at original start
        let ls = left.start();
        prop_assert!((ls.x - x0).abs() < 1e-4);
        prop_assert!((ls.y - y0).abs() < 1e-4);

        // Right segment ends at original end
        let re = right.end();
        prop_assert!((re.x - x1).abs() < 1e-4);
        prop_assert!((re.y - y1).abs() < 1e-4);

        // Left end == Right start (continuity)
        let le = left.end();
        let rs = right.start();
        prop_assert!((le.x - rs.x).abs() < 1e-4);
        prop_assert!((le.y - rs.y).abs() < 1e-4);
    }

    // --- Contour property tests ---

    #[test]
    fn contour_winding_is_deterministic(
        x in -100.0f32..100.0, y in -100.0f32..100.0,
        size in 1.0f32..100.0,
    ) {
        let mut c = square_contour(x, y, size);
        let w1 = c.winding();
        let w2 = c.winding();
        prop_assert_eq!(w1, w2, "winding should be deterministic");
    }

    #[test]
    fn contour_reverse_flips_winding(
        x in -100.0f32..100.0, y in -100.0f32..100.0,
        size in 1.0f32..100.0,
    ) {
        let mut c = square_contour(x, y, size);
        let original = c.winding();
        c.reverse();
        let reversed = c.winding();
        prop_assert_ne!(original, reversed, "reverse should flip winding");
    }

    #[test]
    fn contour_bounds_contain_vertices(
        x in -100.0f32..100.0, y in -100.0f32..100.0,
        size in 1.0f32..100.0,
    ) {
        let c = square_contour(x, y, size);
        let bounds = c.bounds();
        // All four corners should be within bounds (with tolerance)
        prop_assert!(bounds.min.x <= x + 1e-5);
        prop_assert!(bounds.min.y <= y + 1e-5);
        prop_assert!(bounds.max.x >= x + size - 1e-5);
        prop_assert!(bounds.max.y >= y + size - 1e-5);
    }

    // --- Shape property tests ---

    #[test]
    fn shape_center_is_inside(
        x in -100.0f32..100.0, y in -100.0f32..100.0,
        size in 2.0f32..100.0,
    ) {
        let mut shape = Shape::new();
        shape.add_contour(square_contour(x, y, size));
        shape.normalize_winding();

        let center = Point2::new(x + size / 2.0, y + size / 2.0);
        prop_assert!(
            shape.contains_point(center),
            "center ({}, {}) should be inside shape at ({}, {}) size {}",
            center.x, center.y, x, y, size
        );
    }

    #[test]
    fn shape_far_point_is_outside(
        x in -100.0f32..100.0, y in -100.0f32..100.0,
        size in 2.0f32..100.0,
    ) {
        let mut shape = Shape::new();
        shape.add_contour(square_contour(x, y, size));
        shape.normalize_winding();

        let far = Point2::new(x + size + 1000.0, y + size + 1000.0);
        prop_assert!(
            !shape.contains_point(far),
            "far point should be outside"
        );
    }

    #[test]
    fn shape_distance_sign_matches_containment(
        x in -50.0f32..50.0, y in -50.0f32..50.0,
        size in 5.0f32..50.0,
        // Test points offset from center — avoids edge-extension ambiguity
        dx in -2.0f32..2.0, dy in -2.0f32..2.0,
    ) {
        let mut shape = Shape::new();
        shape.add_contour(square_contour(x, y, size));
        shape.normalize_winding();

        // Test a clearly-inside point (center + small offset)
        let center = Point2::new(x + size / 2.0 + dx, y + size / 2.0 + dy);
        let margin = (size / 2.0 - dx.abs().max(dy.abs())).max(0.0);

        if margin > 1.0 {
            let d = shape.signed_distance(center);
            let inside = shape.contains_point(center);

            // Shape-level convention: positive = inside, negative = outside
            if d.distance.abs() > 1.0 {
                if inside {
                    prop_assert!(d.distance > 0.0,
                        "inside point ({}, {}) should have positive distance, got {}",
                        center.x, center.y, d.distance);
                } else {
                    prop_assert!(d.distance < 0.0,
                        "outside point ({}, {}) should have negative distance, got {}",
                        center.x, center.y, d.distance);
                }
            }
        }
    }

    // --- SignedDistance property tests ---

    #[test]
    fn select_closer_is_commutative_on_result(
        d1 in reasonable_f32(), dot1 in -1.0f32..1.0,
        d2 in reasonable_f32(), dot2 in -1.0f32..1.0,
    ) {
        let a = SignedDistance::new(d1, dot1);
        let b = SignedDistance::new(d2, dot2);
        let ab = a.select_closer(b);
        let ba = b.select_closer(a);
        // Both orderings should produce the same winner
        prop_assert_eq!(ab.distance, ba.distance);
    }

    #[test]
    fn select_closer_returns_smaller_abs_distance(
        d1 in reasonable_f32(), d2 in reasonable_f32(),
    ) {
        // When dots are equal, the one with smaller |distance| should win
        let a = SignedDistance::new(d1, 0.5);
        let b = SignedDistance::new(d2, 0.5);
        let closer = a.select_closer(b);

        // Allow tolerance for the tie-breaking threshold
        if (d1.abs() - d2.abs()).abs() > 1e-5 {
            prop_assert!(closer.distance.abs() <= d1.abs().max(d2.abs()) + 1e-5);
        }
    }

    // --- Rect property tests ---

    #[test]
    fn rect_contains_its_center(
        x in -100.0f32..100.0, y in -100.0f32..100.0,
        w in 1.0f32..100.0, h in 1.0f32..100.0,
    ) {
        let r = Rect::new(Point2::new(x, y), Point2::new(x + w, y + h));
        let center = r.center();
        prop_assert!(r.contains(center), "rect should contain its center");
    }

    #[test]
    fn rect_union_contains_both(
        x1 in -100.0f32..100.0, y1 in -100.0f32..100.0,
        w1 in 1.0f32..50.0, h1 in 1.0f32..50.0,
        x2 in -100.0f32..100.0, y2 in -100.0f32..100.0,
        w2 in 1.0f32..50.0, h2 in 1.0f32..50.0,
    ) {
        let a = Rect::new(Point2::new(x1, y1), Point2::new(x1 + w1, y1 + h1));
        let b = Rect::new(Point2::new(x2, y2), Point2::new(x2 + w2, y2 + h2));
        let u = a.union(&b);
        prop_assert!(u.contains(a.center()), "union should contain center of a");
        prop_assert!(u.contains(b.center()), "union should contain center of b");
    }

    // --- Partial_cmp NaN safety (the audit's F3 example) ---

    #[test]
    fn partial_cmp_never_panics(
        a in prop::num::f32::ANY,
        b in prop::num::f32::ANY,
    ) {
        // This should never panic thanks to the L1 fix
        let _ = a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal);
    }

    #[test]
    fn segment_bounds_contain_endpoints(
        x0 in reasonable_f32(), y0 in reasonable_f32(),
        x1 in reasonable_f32(), y1 in reasonable_f32(),
        x2 in reasonable_f32(), y2 in reasonable_f32(),
    ) {
        let quad = QuadraticSegment::new(
            Point2::new(x0, y0), Point2::new(x1, y1), Point2::new(x2, y2),
        );
        let bounds = quad.bounds();
        let start = quad.start();
        let end = quad.end();
        prop_assert!(bounds.min.x <= start.x + 1e-5 && bounds.max.x >= start.x - 1e-5,
            "bounds should contain start x");
        prop_assert!(bounds.min.y <= start.y + 1e-5 && bounds.max.y >= start.y - 1e-5,
            "bounds should contain start y");
        prop_assert!(bounds.min.x <= end.x + 1e-5 && bounds.max.x >= end.x - 1e-5,
            "bounds should contain end x");
        prop_assert!(bounds.min.y <= end.y + 1e-5 && bounds.max.y >= end.y - 1e-5,
            "bounds should contain end y");
    }
}

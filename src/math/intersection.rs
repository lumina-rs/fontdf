//! Segment intersection logic for planarization.
//!
//! This module provides intersection detection for all segment type combinations:
//! - Line-Line: Direct algebraic solution
//! - Line-Quadratic: Quadratic equation solving
//! - Line-Cubic: Cubic equation solving (Cardano's formula)
//! - Curve-Curve: Recursive subdivision method

use super::{Point2, Rect, Vec2};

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
}

/// Calculate intersection between two line segments.
///
/// Uses standard line intersection formula.
pub fn intersect_lines(p1: Point2, p2: Point2, p3: Point2, p4: Point2) -> Intersection {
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

// =============================================================================
// Line-Quadratic Intersection
// =============================================================================

/// Find intersections between a line segment and a quadratic Bézier curve.
/// Returns (t_line, t_quad) pairs for each intersection.
pub fn intersect_line_quadratic(
    line_p0: Point2,
    line_p1: Point2,
    q0: Point2,
    q1: Point2,
    q2: Point2,
) -> Vec<(f32, f32)> {
    let d = line_p1 - line_p0;
    let n = Vec2::new(-d.y, d.x); // perpendicular to line

    // Signed distances from quadratic control points to line
    let d0 = n.dot(q0 - line_p0);
    let d1 = n.dot(q1 - line_p0);
    let d2 = n.dot(q2 - line_p0);

    // Quadratic equation: a·t² + b·t + c = 0
    let a = d0 - 2.0 * d1 + d2;
    let b = 2.0 * (d1 - d0);
    let c = d0;

    let t_quads = solve_quadratic(a, b, c);

    let mut results = Vec::new();
    for t_q in t_quads {
        if (0.0..=1.0).contains(&t_q) {
            let p = eval_quadratic(q0, q1, q2, t_q);
            // Find t_line where p lies on the line
            let t_l = if d.x.abs() > d.y.abs() {
                (p.x - line_p0.x) / d.x
            } else {
                (p.y - line_p0.y) / d.y
            };
            if (0.0..=1.0).contains(&t_l) {
                results.push((t_l, t_q));
            }
        }
    }
    results
}

// =============================================================================
// Line-Cubic Intersection
// =============================================================================

/// Find intersections between a line segment and a cubic Bézier curve.
/// Returns (t_line, t_cubic) pairs for each intersection.
pub fn intersect_line_cubic(
    line_p0: Point2,
    line_p1: Point2,
    c0: Point2,
    c1: Point2,
    c2: Point2,
    c3: Point2,
) -> Vec<(f32, f32)> {
    let d = line_p1 - line_p0;
    let n = Vec2::new(-d.y, d.x);

    // Signed distances from cubic control points to line
    let d0 = n.dot(c0 - line_p0);
    let d1 = n.dot(c1 - line_p0);
    let d2 = n.dot(c2 - line_p0);
    let d3 = n.dot(c3 - line_p0);

    // Cubic equation coefficients
    let a = -d0 + 3.0 * d1 - 3.0 * d2 + d3;
    let b = 3.0 * d0 - 6.0 * d1 + 3.0 * d2;
    let c = -3.0 * d0 + 3.0 * d1;
    let d_coef = d0;

    let t_cubics = solve_cubic(a, b, c, d_coef);

    let mut results = Vec::new();
    for t_c in t_cubics {
        if (0.0..=1.0).contains(&t_c) {
            let p = eval_cubic(c0, c1, c2, c3, t_c);
            let t_l = if d.x.abs() > d.y.abs() {
                (p.x - line_p0.x) / d.x
            } else {
                (p.y - line_p0.y) / d.y
            };
            if (0.0..=1.0).contains(&t_l) {
                results.push((t_l, t_c));
            }
        }
    }
    results
}

// =============================================================================
// Curve-Curve Intersection (Subdivision Method)
// =============================================================================

/// Find intersections between two curves using recursive subdivision.
/// Works for any combination of quadratic/cubic Bézier curves.
///
/// # Arguments
/// * `eval1` - Function to evaluate first curve at parameter t
/// * `bounds1` - Bounding box of first curve (or subcurve)
/// * `eval2` - Function to evaluate second curve at parameter t
/// * `bounds2` - Bounding box of second curve (or subcurve)
/// * `t1_range` - Parameter range for first curve
/// * `t2_range` - Parameter range for second curve
/// * `tolerance` - Spatial tolerance for intersection detection
/// * `max_depth` - Maximum recursion depth
#[allow(clippy::too_many_arguments)]
pub fn intersect_curves_subdivision<F1, F2>(
    eval1: &F1,
    bounds1: Rect,
    eval2: &F2,
    bounds2: Rect,
    t1_range: (f32, f32),
    t2_range: (f32, f32),
    tolerance: f32,
    max_depth: u32,
) -> Vec<(f32, f32)>
where
    F1: Fn(f32) -> Point2,
    F2: Fn(f32) -> Point2,
{
    // Early out if bounding boxes don't overlap (closed-interval so flat/axis-aligned
    // subcurves with zero-width or zero-height boxes are not skipped).
    if !bounds1.overlaps(&bounds2) {
        return Vec::new();
    }

    let size1 = bounds1.width().max(bounds1.height());
    let size2 = bounds2.width().max(bounds2.height());

    // Base case: curves are small enough or max depth reached
    if (size1 < tolerance && size2 < tolerance) || max_depth == 0 {
        // If this leaf straddles a shared endpoint of the two full curves,
        // report the exact endpoint parameters rather than the leaf midpoint so
        // callers filtering endpoint touches (t ≈ 0 or t ≈ 1) are not fooled by
        // a subdivision offset near a smooth curve join (e.g. an extremum on 'O').
        for &t1_end in &[0.0f32, 1.0] {
            if (t1_end == 0.0 && t1_range.0 != 0.0) || (t1_end == 1.0 && t1_range.1 != 1.0) {
                continue;
            }
            for &t2_end in &[0.0f32, 1.0] {
                if (t2_end == 0.0 && t2_range.0 != 0.0) || (t2_end == 1.0 && t2_range.1 != 1.0) {
                    continue;
                }
                if (eval1(t1_end) - eval2(t2_end)).length() < tolerance * 2.0 {
                    return vec![(t1_end, t2_end)];
                }
            }
        }

        let t1_mid = (t1_range.0 + t1_range.1) / 2.0;
        let t2_mid = (t2_range.0 + t2_range.1) / 2.0;
        let p1 = eval1(t1_mid);
        let p2 = eval2(t2_mid);

        if (p1 - p2).length() < tolerance * 2.0 {
            return vec![(t1_mid, t2_mid)];
        }
        return Vec::new();
    }

    let mut results = Vec::new();

    // Subdivide the larger curve
    if size1 >= size2 {
        let t1_mid = (t1_range.0 + t1_range.1) / 2.0;
        let bounds1_a = compute_bounds(eval1, t1_range.0, t1_mid);
        let bounds1_b = compute_bounds(eval1, t1_mid, t1_range.1);

        results.extend(intersect_curves_subdivision(
            eval1,
            bounds1_a,
            eval2,
            bounds2,
            (t1_range.0, t1_mid),
            t2_range,
            tolerance,
            max_depth - 1,
        ));
        results.extend(intersect_curves_subdivision(
            eval1,
            bounds1_b,
            eval2,
            bounds2,
            (t1_mid, t1_range.1),
            t2_range,
            tolerance,
            max_depth - 1,
        ));
    } else {
        let t2_mid = (t2_range.0 + t2_range.1) / 2.0;
        let bounds2_a = compute_bounds(eval2, t2_range.0, t2_mid);
        let bounds2_b = compute_bounds(eval2, t2_mid, t2_range.1);

        results.extend(intersect_curves_subdivision(
            eval1,
            bounds1,
            eval2,
            bounds2_a,
            t1_range,
            (t2_range.0, t2_mid),
            tolerance,
            max_depth - 1,
        ));
        results.extend(intersect_curves_subdivision(
            eval1,
            bounds1,
            eval2,
            bounds2_b,
            t1_range,
            (t2_mid, t2_range.1),
            tolerance,
            max_depth - 1,
        ));
    }

    // Deduplicate nearby intersections
    deduplicate_intersections(&mut results, tolerance * 0.1);
    results
}

/// Compute bounding box for a curve segment by sampling.
fn compute_bounds<F: Fn(f32) -> Point2>(eval: &F, t_start: f32, t_end: f32) -> Rect {
    const SAMPLES: usize = 8;
    let mut min = eval(t_start);
    let mut max = min;

    for i in 1..=SAMPLES {
        let t = t_start + (t_end - t_start) * (i as f32 / SAMPLES as f32);
        let p = eval(t);
        min = min.min(p);
        max = max.max(p);
    }

    Rect::new(min, max)
}

/// Remove duplicate intersections that are very close together.
fn deduplicate_intersections(intersections: &mut Vec<(f32, f32)>, tolerance: f32) {
    if intersections.len() <= 1 {
        return;
    }

    intersections.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    let mut i = 0;
    while let Some(&(t1, t2)) = intersections.get(i) {
        let mut j = i + 1;
        while let Some(&(other_t1, other_t2)) = intersections.get(j) {
            let di = (t1 - other_t1).abs();
            let dj = (t2 - other_t2).abs();
            if di < tolerance && dj < tolerance {
                intersections.remove(j);
            } else {
                j += 1;
            }
        }
        i += 1;
    }
}

// =============================================================================
// Polynomial Solvers
// =============================================================================

/// Solve quadratic equation: a·t² + b·t + c = 0
fn solve_quadratic(a: f32, b: f32, c: f32) -> Vec<f32> {
    const EPS: f32 = 1e-8;
    let mut roots = Vec::new();

    if a.abs() < EPS {
        // Linear: b·t + c = 0
        if b.abs() > EPS {
            roots.push(-c / b);
        }
    } else {
        let discriminant = b * b - 4.0 * a * c;
        if discriminant >= 0.0 {
            let sqrt_d = discriminant.sqrt();
            roots.push((-b - sqrt_d) / (2.0 * a));
            if discriminant > EPS {
                roots.push((-b + sqrt_d) / (2.0 * a));
            }
        }
    }
    roots
}

/// Solve cubic equation: a·t³ + b·t² + c·t + d = 0
/// Uses Cardano's formula with trigonometric method for three real roots.
fn solve_cubic(a: f32, b: f32, c: f32, d: f32) -> Vec<f32> {
    const EPS: f32 = 1e-8;

    if a.abs() < EPS {
        return solve_quadratic(b, c, d);
    }

    // Normalize: t³ + pt² + qt + r = 0
    let p = b / a;
    let q = c / a;
    let r = d / a;

    // Depress: substitute t = u - p/3 to get u³ + au + b = 0
    let a_dep = q - p * p / 3.0;
    let b_dep = 2.0 * p * p * p / 27.0 - p * q / 3.0 + r;

    let discriminant = b_dep * b_dep / 4.0 + a_dep * a_dep * a_dep / 27.0;

    let mut roots = Vec::new();

    if discriminant > EPS {
        // One real root
        let sqrt_d = discriminant.sqrt();
        let u = cbrt(-b_dep / 2.0 + sqrt_d);
        let v = cbrt(-b_dep / 2.0 - sqrt_d);
        roots.push(u + v - p / 3.0);
    } else if discriminant.abs() <= EPS {
        // Multiple roots (discriminant ≈ 0)
        if b_dep.abs() < EPS {
            // Triple root
            roots.push(-p / 3.0);
        } else {
            let u = cbrt(-b_dep / 2.0);
            roots.push(2.0 * u - p / 3.0);
            roots.push(-u - p / 3.0);
        }
    } else {
        // Three distinct real roots (use trigonometric method)
        let r_val = (-a_dep * a_dep * a_dep / 27.0).sqrt();
        if r_val.abs() < EPS {
            roots.push(-p / 3.0);
        } else {
            let phi = (-b_dep / (2.0 * r_val)).clamp(-1.0, 1.0).acos();
            let cube_root = 2.0 * (-a_dep / 3.0).sqrt();

            roots.push(cube_root * (phi / 3.0).cos() - p / 3.0);
            roots.push(cube_root * ((phi + 2.0 * std::f32::consts::PI) / 3.0).cos() - p / 3.0);
            roots.push(cube_root * ((phi + 4.0 * std::f32::consts::PI) / 3.0).cos() - p / 3.0);
        }
    }

    roots
}

/// Cube root that handles negative numbers correctly.
#[inline]
fn cbrt(x: f32) -> f32 {
    if x >= 0.0 {
        x.powf(1.0 / 3.0)
    } else {
        -(-x).powf(1.0 / 3.0)
    }
}

// =============================================================================
// Bézier Evaluation Helpers
// =============================================================================

/// Evaluate quadratic Bézier at parameter t.
#[inline]
fn eval_quadratic(p0: Point2, p1: Point2, p2: Point2, t: f32) -> Point2 {
    let mt = 1.0 - t;
    let mt2 = mt * mt;
    let t2 = t * t;
    Point2::new(
        mt2 * p0.x + 2.0 * mt * t * p1.x + t2 * p2.x,
        mt2 * p0.y + 2.0 * mt * t * p1.y + t2 * p2.y,
    )
}

/// Evaluate cubic Bézier at parameter t.
#[inline]
fn eval_cubic(p0: Point2, p1: Point2, p2: Point2, p3: Point2, t: f32) -> Point2 {
    let mt = 1.0 - t;
    let mt2 = mt * mt;
    let mt3 = mt2 * mt;
    let t2 = t * t;
    let t3 = t2 * t;
    Point2::new(
        mt3 * p0.x + 3.0 * mt2 * t * p1.x + 3.0 * mt * t2 * p2.x + t3 * p3.x,
        mt3 * p0.y + 3.0 * mt2 * t * p1.y + 3.0 * mt * t2 * p2.y + t3 * p3.y,
    )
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

    // =========================================================================
    // Line-Quadratic Tests
    // =========================================================================

    #[test]
    fn test_line_quadratic_intersection() {
        // Horizontal line crossing a parabola-like quadratic
        // The quadratic peaks at y=5 (at t=0.5), so we use y=2.5 to get 2 crossings
        let line_p0 = Point2::new(0.0, 2.5);
        let line_p1 = Point2::new(10.0, 2.5);

        // Quadratic that arcs up from (0,0) through control (5,10) to (10,0)
        // Peak is at t=0.5: y = 0.25*0 + 0.5*10 + 0.25*0 = 5.0
        let q0 = Point2::new(0.0, 0.0);
        let q1 = Point2::new(5.0, 10.0);
        let q2 = Point2::new(10.0, 0.0);

        let intersections = intersect_line_quadratic(line_p0, line_p1, q0, q1, q2);

        // Should have 2 intersections (line crosses parabola twice)
        assert_eq!(intersections.len(), 2);

        // Both t_quad values should be in (0, 1)
        for (t_l, t_q) in &intersections {
            assert!(*t_l >= 0.0 && *t_l <= 1.0);
            assert!(*t_q >= 0.0 && *t_q <= 1.0);
        }
    }

    #[test]
    fn test_line_quadratic_no_intersection() {
        // Line below the quadratic
        let line_p0 = Point2::new(0.0, -5.0);
        let line_p1 = Point2::new(10.0, -5.0);

        let q0 = Point2::new(0.0, 0.0);
        let q1 = Point2::new(5.0, 10.0);
        let q2 = Point2::new(10.0, 0.0);

        let intersections = intersect_line_quadratic(line_p0, line_p1, q0, q1, q2);
        assert!(intersections.is_empty());
    }

    #[test]
    fn test_line_quadratic_tangent() {
        // Line tangent to the peak of the quadratic
        let line_p0 = Point2::new(0.0, 5.0);
        let line_p1 = Point2::new(10.0, 5.0);

        // Quadratic with peak at y=5
        let q0 = Point2::new(0.0, 0.0);
        let q1 = Point2::new(5.0, 10.0); // Control point makes peak at y=5 when t=0.5
        let q2 = Point2::new(10.0, 0.0);

        let intersections = intersect_line_quadratic(line_p0, line_p1, q0, q1, q2);
        // Could be 1 or 2 depending on numerical precision
        assert!(!intersections.is_empty());
    }

    // =========================================================================
    // Line-Cubic Tests
    // =========================================================================

    #[test]
    fn test_line_cubic_intersection() {
        // S-curve cubic
        let c0 = Point2::new(0.0, 0.0);
        let c1 = Point2::new(0.0, 10.0);
        let c2 = Point2::new(10.0, -10.0);
        let c3 = Point2::new(10.0, 0.0);

        // Horizontal line through middle
        let line_p0 = Point2::new(-1.0, 0.0);
        let line_p1 = Point2::new(11.0, 0.0);

        let intersections = intersect_line_cubic(line_p0, line_p1, c0, c1, c2, c3);

        // S-curve should cross y=0 at start, middle, and end (3 intersections)
        // But start and end are at t=0 and t=1, which are endpoints
        assert!(!intersections.is_empty());
    }

    #[test]
    fn test_line_cubic_no_intersection() {
        // Cubic entirely above the line
        let c0 = Point2::new(0.0, 10.0);
        let c1 = Point2::new(3.0, 20.0);
        let c2 = Point2::new(7.0, 20.0);
        let c3 = Point2::new(10.0, 10.0);

        let line_p0 = Point2::new(0.0, 0.0);
        let line_p1 = Point2::new(10.0, 0.0);

        let intersections = intersect_line_cubic(line_p0, line_p1, c0, c1, c2, c3);
        assert!(intersections.is_empty());
    }

    // =========================================================================
    // Curve-Curve Subdivision Tests
    // =========================================================================

    #[test]
    fn test_curve_curve_intersection() {
        // Two quadratics that cross in an X pattern
        // q1: arc from bottom-left to bottom-right, peaking in middle
        let q1 = |t: f32| {
            eval_quadratic(
                Point2::new(0.0, 0.0),
                Point2::new(5.0, 10.0), // control point
                Point2::new(10.0, 0.0),
                t,
            )
        };
        // q2: arc from top-left to top-right, dipping in middle
        let q2 = |t: f32| {
            eval_quadratic(
                Point2::new(0.0, 6.0),
                Point2::new(5.0, -4.0), // control point below both endpoints
                Point2::new(10.0, 6.0),
                t,
            )
        };

        // Compute accurate bounds using our helper
        let bounds1 = compute_bounds(&q1, 0.0, 1.0);
        let bounds2 = compute_bounds(&q2, 0.0, 1.0);

        // Debug: verify bounds overlap
        assert!(
            bounds1.intersection(&bounds2).is_some(),
            "Bounds should overlap: bounds1={:?}, bounds2={:?}",
            bounds1,
            bounds2
        );

        let intersections = intersect_curves_subdivision(
            &q1,
            bounds1,
            &q2,
            bounds2,
            (0.0, 1.0),
            (0.0, 1.0),
            0.1, // tolerance in coordinate space
            12,  // enough depth
        );

        // Should find 2 intersections where the curves cross
        assert!(
            intersections.len() >= 2,
            "Expected at least 2 intersections, got {}: {:?}",
            intersections.len(),
            intersections
        );
    }

    #[test]
    fn test_curve_curve_no_intersection() {
        // Two quadratics that don't cross
        let q1 = |t: f32| {
            eval_quadratic(
                Point2::new(0.0, 10.0),
                Point2::new(5.0, 20.0),
                Point2::new(10.0, 10.0),
                t,
            )
        };
        let q2 = |t: f32| {
            eval_quadratic(
                Point2::new(0.0, 0.0),
                Point2::new(5.0, 5.0),
                Point2::new(10.0, 0.0),
                t,
            )
        };

        let bounds1 = Rect::new(Point2::new(0.0, 10.0), Point2::new(10.0, 20.0));
        let bounds2 = Rect::new(Point2::new(0.0, 0.0), Point2::new(10.0, 5.0));

        let intersections = intersect_curves_subdivision(
            &q1,
            bounds1,
            &q2,
            bounds2,
            (0.0, 1.0),
            (0.0, 1.0),
            0.001,
            8,
        );

        assert!(intersections.is_empty());
    }

    // =========================================================================
    // Polynomial Solver Tests
    // =========================================================================

    #[test]
    fn test_solve_quadratic_two_roots() {
        // x² - 5x + 6 = 0 has roots 2 and 3
        let roots = solve_quadratic(1.0, -5.0, 6.0);
        assert_eq!(roots.len(), 2);
        let mut sorted = roots.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert!((sorted[0] - 2.0).abs() < 1e-5);
        assert!((sorted[1] - 3.0).abs() < 1e-5);
    }

    #[test]
    fn test_solve_quadratic_one_root() {
        // x² - 2x + 1 = 0 has double root at 1
        let roots = solve_quadratic(1.0, -2.0, 1.0);
        assert!(!roots.is_empty());
        assert!((roots[0] - 1.0).abs() < 1e-5);
    }

    #[test]
    fn test_solve_quadratic_no_roots() {
        // x² + 1 = 0 has no real roots
        let roots = solve_quadratic(1.0, 0.0, 1.0);
        assert!(roots.is_empty());
    }

    #[test]
    fn test_solve_cubic_one_root() {
        // x³ - 1 = 0 has one real root at 1
        let roots = solve_cubic(1.0, 0.0, 0.0, -1.0);
        assert!(!roots.is_empty());
        // Should contain root at 1
        assert!(roots.iter().any(|&r| (r - 1.0).abs() < 1e-4));
    }

    #[test]
    fn test_solve_cubic_three_roots() {
        // x³ - 6x² + 11x - 6 = 0 has roots 1, 2, 3
        let roots = solve_cubic(1.0, -6.0, 11.0, -6.0);
        assert_eq!(roots.len(), 3);

        let mut sorted = roots.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert!((sorted[0] - 1.0).abs() < 1e-4);
        assert!((sorted[1] - 2.0).abs() < 1e-4);
        assert!((sorted[2] - 3.0).abs() < 1e-4);
    }
}

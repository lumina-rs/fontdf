//! Path segment types with signed distance calculations.
//!
//! These are the building blocks of font outlines: line segments, quadratic
//! Bézier curves, and cubic Bézier curves. Each implements the core operation
//! needed for SDF generation: computing the signed distance from an arbitrary
//! point to the segment.

use super::{Point2, SignedDistance};
use glam::Vec2;

/// Enum wrapper for concrete segment types.
///
/// This allows pattern matching on segment types without dynamic casting.
#[derive(Debug, Clone, PartialEq)]
pub enum TypedSegment {
    /// A straight line segment
    Line(LineSegment),
    /// A quadratic Bézier curve segment
    Quadratic(QuadraticSegment),
    /// A cubic Bézier curve segment
    Cubic(CubicSegment),
}

/// Edge color for multi-channel SDF generation.
///
/// In MSDF, each edge segment is assigned a color (or combination of colors).
/// The signed distance is computed separately for each color channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct EdgeColor {
    /// Include this edge in the red channel
    pub red: bool,
    /// Include this edge in the green channel
    pub green: bool,
    /// Include this edge in the blue channel
    pub blue: bool,
}

impl EdgeColor {
    /// Black (no channels) - used for initialization
    pub const BLACK: Self = Self {
        red: false,
        green: false,
        blue: false,
    };
    /// Red channel only
    pub const RED: Self = Self {
        red: true,
        green: false,
        blue: false,
    };
    /// Green channel only
    pub const GREEN: Self = Self {
        red: false,
        green: true,
        blue: false,
    };
    /// Blue channel only
    pub const BLUE: Self = Self {
        red: false,
        green: false,
        blue: true,
    };
    /// Yellow (red + green)
    pub const YELLOW: Self = Self {
        red: true,
        green: true,
        blue: false,
    };
    /// Cyan (green + blue)
    pub const CYAN: Self = Self {
        red: false,
        green: true,
        blue: true,
    };
    /// Magenta (red + blue)
    pub const MAGENTA: Self = Self {
        red: true,
        green: false,
        blue: true,
    };
    /// White (all channels)
    pub const WHITE: Self = Self {
        red: true,
        green: true,
        blue: true,
    };

    /// Create from RGB booleans
    #[inline]
    pub const fn new(red: bool, green: bool, blue: bool) -> Self {
        Self { red, green, blue }
    }

    /// Check if this color includes a specific channel
    #[inline]
    pub fn includes_channel(&self, channel: usize) -> bool {
        match channel {
            0 => self.red,
            1 => self.green,
            2 => self.blue,
            _ => false,
        }
    }
}

/// Common trait for all segment types.
pub trait Segment {
    /// Sample a point along the segment at parameter t in [0, 1].
    fn sample(&self, t: f32) -> Point2;

    /// Get the tangent direction at parameter t.
    fn direction(&self, t: f32) -> Vec2;

    /// Compute the signed distance from a point to this segment.
    fn signed_distance(&self, point: Point2) -> SignedDistance;

    /// Signed distance to this segment's tangent lines, extended past its ends.
    ///
    /// This is what makes a multi-channel field multi-channel. Two edges meeting
    /// at a corner are assigned different colours; a point in the corner's
    /// shadow is nearest to the shared vertex, so [`signed_distance`] returns
    /// the same value for both edges, every channel agrees, and the median a
    /// shader takes is exactly the plain signed distance -- a rounded corner,
    /// with the three channels bought and paid for but doing nothing.
    ///
    /// Extending each edge to infinity past its endpoints separates them: each
    /// channel sees its own edge's line, the channels disagree in the corner's
    /// neighbourhood, and their median reconstructs the sharp intersection.
    ///
    /// The substitution only applies where the point falls beyond an endpoint
    /// *along the tangent there*, and only when it does not move the edge
    /// further away, so interiors and smooth stretches are untouched.
    ///
    /// [`signed_distance`]: Segment::signed_distance
    fn pseudo_distance(&self, point: Point2) -> SignedDistance {
        let true_distance = self.signed_distance(point);

        // Signed perpendicular distance to the line through `origin` along
        // `dir`, in the convention `signed_distance` uses: a positive cross
        // product puts the point left of the direction, which is the negative
        // side. `dir` is normalised, so the cross product is already a distance.
        let perpendicular = |origin: Point2, dir: Vec2| -> Option<f32> {
            if dir == Vec2::ZERO {
                return None;
            }
            let aq = point - origin;
            Some(-(dir.x * aq.y - dir.y * aq.x))
        };

        // Past exactly one end, or neither -- the tangent tests are mutually
        // exclusive for any sane segment.
        let start_dir = self.direction(0.0).normalize_or_zero();
        let end_dir = self.direction(1.0).normalize_or_zero();
        let candidate = if (point - self.start()).dot(start_dir) < 0.0 {
            perpendicular(self.start(), start_dir)
        } else if (point - self.end()).dot(end_dir) > 0.0 {
            perpendicular(self.end(), end_dir)
        } else {
            None
        };

        match candidate {
            // Never let the extension pull an edge closer than it really is:
            // that would invent coverage where the outline has none.
            Some(pseudo) if pseudo.abs() <= true_distance.distance.abs() => {
                // The orthogonality tie-break is meaningless for a projection
                // onto an extension; zero marks it as fully orthogonal.
                SignedDistance::new(pseudo, 0.0)
            }
            _ => true_distance,
        }
    }

    /// Get the start point of the segment.
    fn start(&self) -> Point2;

    /// Get the end point of the segment.
    fn end(&self) -> Point2;

    /// Get the edge color for multi-channel SDF.
    fn color(&self) -> EdgeColor;

    /// Set the edge color.
    fn set_color(&mut self, color: EdgeColor);

    /// Get the bounding box of the segment.
    fn bounds(&self) -> super::Rect;

    /// Split the segment at parameter t, returning two segments.
    fn split_at(
        &self,
        t: f32,
    ) -> (
        Box<dyn Segment + Send + Sync>,
        Box<dyn Segment + Send + Sync>,
    );

    /// Convert to enum for pattern matching.
    fn to_typed(&self) -> TypedSegment;

    /// Creates a boxed clone of this segment.
    fn clone_box(&self) -> Box<dyn Segment + Send + Sync>;
}

/// A straight line segment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineSegment {
    /// Start point
    pub p0: Point2,
    /// End point
    pub p1: Point2,
    /// Edge color for MSDF
    pub color: EdgeColor,
}

impl LineSegment {
    /// Create a new line segment
    #[inline]
    pub const fn new(p0: Point2, p1: Point2) -> Self {
        Self {
            p0,
            p1,
            color: EdgeColor::WHITE,
        }
    }

    /// Create with explicit color
    #[inline]
    pub const fn with_color(p0: Point2, p1: Point2, color: EdgeColor) -> Self {
        Self { p0, p1, color }
    }

    /// Length of the segment
    #[inline]
    pub fn length(&self) -> f32 {
        self.p0.distance(self.p1)
    }

    /// Direction vector (unnormalized)
    #[inline]
    pub fn direction_vec(&self) -> Vec2 {
        self.p1 - self.p0
    }
}

impl Segment for LineSegment {
    fn sample(&self, t: f32) -> Point2 {
        self.p0.lerp(self.p1, t)
    }

    fn direction(&self, _t: f32) -> Vec2 {
        (self.p1 - self.p0).normalize_or_zero()
    }

    fn signed_distance(&self, point: Point2) -> SignedDistance {
        let aq = point - self.p0;
        let ab = self.p1 - self.p0;
        let ab_len_sq = ab.length_squared();

        if ab_len_sq < 1e-10 {
            // Degenerate line (point)
            return SignedDistance::new(aq.length(), 0.0);
        }

        // Parameter along the line
        let t = aq.dot(ab) / ab_len_sq;
        let t_clamped = t.clamp(0.0, 1.0);

        // Closest point on segment
        let closest = self.p0 + ab * t_clamped;
        let distance_vec = point - closest;
        let distance = distance_vec.length();

        // Determine sign using cross product (perpendicular distance sign)
        // Cross product gives us which side of the edge the point is on:
        // - Positive cross = point is to the left of edge direction
        // - Negative cross = point is to the right of edge direction
        // We use consistent convention: positive cross = negative distance (inside for CCW)
        // The contour-level code will adjust based on actual winding.
        let cross = ab.x * aq.y - ab.y * aq.x;
        let sign = if cross >= 0.0 { -1.0 } else { 1.0 };

        // Compute pseudo-distance (orthogonality measure)
        let ortho = if t_clamped == t {
            // Point projects onto the segment - fully orthogonal
            0.0
        } else {
            // Point projects outside - compute angle
            let endpoint_vec = if t < 0.0 { aq } else { point - self.p1 };
            let ab_normalized = ab.normalize_or_zero();
            ab_normalized.dot(endpoint_vec.normalize_or_zero()).abs()
        };

        SignedDistance::new(sign * distance, ortho)
    }

    fn start(&self) -> Point2 {
        self.p0
    }

    fn end(&self) -> Point2 {
        self.p1
    }

    fn color(&self) -> EdgeColor {
        self.color
    }

    fn set_color(&mut self, color: EdgeColor) {
        self.color = color;
    }

    fn bounds(&self) -> super::Rect {
        super::Rect::new(self.p0.min(self.p1), self.p0.max(self.p1))
    }

    fn split_at(
        &self,
        t: f32,
    ) -> (
        Box<dyn Segment + Send + Sync>,
        Box<dyn Segment + Send + Sync>,
    ) {
        let mid = self.sample(t);
        (
            Box::new(LineSegment::with_color(self.p0, mid, self.color)),
            Box::new(LineSegment::with_color(mid, self.p1, self.color)),
        )
    }

    fn to_typed(&self) -> TypedSegment {
        TypedSegment::Line(*self)
    }

    fn clone_box(&self) -> Box<dyn Segment + Send + Sync> {
        Box::new(*self) // LineSegment is Copy
    }
}

/// A quadratic Bézier curve segment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QuadraticSegment {
    /// Start point
    pub p0: Point2,
    /// Control point
    pub p1: Point2,
    /// End point
    pub p2: Point2,
    /// Edge color for MSDF
    pub color: EdgeColor,
}

impl QuadraticSegment {
    /// Create a new quadratic Bézier
    #[inline]
    pub const fn new(p0: Point2, p1: Point2, p2: Point2) -> Self {
        Self {
            p0,
            p1,
            p2,
            color: EdgeColor::WHITE,
        }
    }

    /// Create with explicit color
    #[inline]
    pub const fn with_color(p0: Point2, p1: Point2, p2: Point2, color: EdgeColor) -> Self {
        Self { p0, p1, p2, color }
    }

    /// Convert to cubic Bézier (useful for uniform handling)
    pub fn to_cubic(&self) -> CubicSegment {
        // Quadratic to cubic: C0 = P0, C1 = P0 + 2/3*(P1-P0), C2 = P2 + 2/3*(P1-P2), C3 = P2
        let c1 = self.p0 + (self.p1 - self.p0) * (2.0 / 3.0);
        let c2 = self.p2 + (self.p1 - self.p2) * (2.0 / 3.0);
        CubicSegment::with_color(self.p0, c1, c2, self.p2, self.color)
    }
}

impl Segment for QuadraticSegment {
    fn sample(&self, t: f32) -> Point2 {
        // B(t) = (1-t)²P0 + 2(1-t)tP1 + t²P2
        let mt = 1.0 - t;
        let mt2 = mt * mt;
        let t2 = t * t;

        Point2::new(
            mt2 * self.p0.x + 2.0 * mt * t * self.p1.x + t2 * self.p2.x,
            mt2 * self.p0.y + 2.0 * mt * t * self.p1.y + t2 * self.p2.y,
        )
    }

    fn direction(&self, t: f32) -> Vec2 {
        // B'(t) = 2(1-t)(P1-P0) + 2t(P2-P1)
        let mt = 1.0 - t;
        let d = Vec2::new(
            2.0 * mt * (self.p1.x - self.p0.x) + 2.0 * t * (self.p2.x - self.p1.x),
            2.0 * mt * (self.p1.y - self.p0.y) + 2.0 * t * (self.p2.y - self.p1.y),
        );
        d.normalize_or_zero()
    }

    fn signed_distance(&self, point: Point2) -> SignedDistance {
        // For quadratic Bézier, we need to solve a cubic equation to find the closest point.
        // We use Newton-Raphson iteration for robustness.
        let qa = self.p1 - self.p0;
        let qb = self.p2 - self.p1 - qa; // = p2 - 2*p1 + p0

        // The distance squared function is: |B(t) - point|²
        // Its derivative with respect to t gives us a cubic equation.
        // Instead of solving analytically, we sample and refine.

        let mut min_dist = f32::INFINITY;
        let mut min_t = 0.0f32;

        // Initial sampling
        const SAMPLES: usize = 32;
        for i in 0..=SAMPLES {
            let t = i as f32 / SAMPLES as f32;
            let p = self.sample(t);
            let dist = point.distance(p);
            if dist < min_dist {
                min_dist = dist;
                min_t = t;
            }
        }

        // Newton-Raphson refinement
        for _ in 0..8 {
            let t = min_t.clamp(0.0, 1.0);

            // B(t) - point
            let p = self.sample(t);
            let d = p - point;

            // B'(t)
            let deriv = Vec2::new(
                2.0 * (1.0 - t) * qa.x + 2.0 * t * (qa.x + qb.x),
                2.0 * (1.0 - t) * qa.y + 2.0 * t * (qa.y + qb.y),
            );

            // B''(t)
            let deriv2 = Vec2::new(2.0 * qb.x, 2.0 * qb.y);

            // f(t) = d · B'(t), we want f(t) = 0
            // f'(t) = |B'(t)|² + d · B''(t)
            let f = d.dot(deriv);
            let f_prime = deriv.length_squared() + d.dot(deriv2);

            if f_prime.abs() < 1e-10 {
                break;
            }

            let new_t = (t - f / f_prime).clamp(0.0, 1.0);
            if (new_t - min_t).abs() < 1e-6 {
                break;
            }
            min_t = new_t;
        }

        // Also check endpoints explicitly
        let dist_start = point.distance(self.p0);
        let dist_end = point.distance(self.p2);
        let dist_curve = point.distance(self.sample(min_t));

        if dist_start < dist_curve && dist_start < dist_end {
            min_t = 0.0;
        } else if dist_end < dist_curve {
            min_t = 1.0;
        }

        // Compute final distance and sign
        let closest = self.sample(min_t);
        let to_point = point - closest;
        let distance = to_point.length();

        // Sign from cross product with tangent
        // Consistent convention: positive cross = inside (for CCW), adjusted at contour level
        let tangent = self.direction(min_t);
        let cross = tangent.x * to_point.y - tangent.y * to_point.x;
        let sign = if cross >= 0.0 { -1.0 } else { 1.0 };

        // Pseudo-distance for endpoints
        let ortho = if min_t > 1e-6 && min_t < 1.0 - 1e-6 {
            0.0
        } else {
            let endpoint_dir = if min_t <= 1e-6 {
                self.direction(0.0)
            } else {
                self.direction(1.0)
            };
            endpoint_dir.dot(to_point.normalize_or_zero()).abs()
        };

        SignedDistance::new(sign * distance, ortho)
    }

    fn start(&self) -> Point2 {
        self.p0
    }

    fn end(&self) -> Point2 {
        self.p2
    }

    fn color(&self) -> EdgeColor {
        self.color
    }

    fn set_color(&mut self, color: EdgeColor) {
        self.color = color;
    }

    fn bounds(&self) -> super::Rect {
        // For quadratic Bézier, extrema occur at t = (P0 - P1) / (P0 - 2*P1 + P2)
        let mut bounds = super::Rect::new(self.p0.min(self.p2), self.p0.max(self.p2));

        // Check for extrema in x
        let denom_x = self.p0.x - 2.0 * self.p1.x + self.p2.x;
        if denom_x.abs() > 1e-10 {
            let t_x = (self.p0.x - self.p1.x) / denom_x;
            if t_x > 0.0 && t_x < 1.0 {
                bounds.expand_to_include(self.sample(t_x));
            }
        }

        // Check for extrema in y
        let denom_y = self.p0.y - 2.0 * self.p1.y + self.p2.y;
        if denom_y.abs() > 1e-10 {
            let t_y = (self.p0.y - self.p1.y) / denom_y;
            if t_y > 0.0 && t_y < 1.0 {
                bounds.expand_to_include(self.sample(t_y));
            }
        }

        bounds
    }

    fn split_at(
        &self,
        t: f32,
    ) -> (
        Box<dyn Segment + Send + Sync>,
        Box<dyn Segment + Send + Sync>,
    ) {
        // De Casteljau subdivision
        let p01 = self.p0.lerp(self.p1, t);
        let p12 = self.p1.lerp(self.p2, t);
        let p012 = p01.lerp(p12, t);

        (
            Box::new(QuadraticSegment::with_color(self.p0, p01, p012, self.color)),
            Box::new(QuadraticSegment::with_color(p012, p12, self.p2, self.color)),
        )
    }

    fn to_typed(&self) -> TypedSegment {
        TypedSegment::Quadratic(*self)
    }

    fn clone_box(&self) -> Box<dyn Segment + Send + Sync> {
        Box::new(*self) // QuadraticSegment is Copy
    }
}

/// A cubic Bézier curve segment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CubicSegment {
    /// Start point
    pub p0: Point2,
    /// First control point
    pub p1: Point2,
    /// Second control point
    pub p2: Point2,
    /// End point
    pub p3: Point2,
    /// Edge color for MSDF
    pub color: EdgeColor,
}

impl CubicSegment {
    /// Create a new cubic Bézier
    #[inline]
    pub const fn new(p0: Point2, p1: Point2, p2: Point2, p3: Point2) -> Self {
        Self {
            p0,
            p1,
            p2,
            p3,
            color: EdgeColor::WHITE,
        }
    }

    /// Create with explicit color
    #[inline]
    pub const fn with_color(
        p0: Point2,
        p1: Point2,
        p2: Point2,
        p3: Point2,
        color: EdgeColor,
    ) -> Self {
        Self {
            p0,
            p1,
            p2,
            p3,
            color,
        }
    }
}

impl Segment for CubicSegment {
    fn sample(&self, t: f32) -> Point2 {
        // B(t) = (1-t)³P0 + 3(1-t)²tP1 + 3(1-t)t²P2 + t³P3
        let mt = 1.0 - t;
        let mt2 = mt * mt;
        let mt3 = mt2 * mt;
        let t2 = t * t;
        let t3 = t2 * t;

        Point2::new(
            mt3 * self.p0.x
                + 3.0 * mt2 * t * self.p1.x
                + 3.0 * mt * t2 * self.p2.x
                + t3 * self.p3.x,
            mt3 * self.p0.y
                + 3.0 * mt2 * t * self.p1.y
                + 3.0 * mt * t2 * self.p2.y
                + t3 * self.p3.y,
        )
    }

    fn direction(&self, t: f32) -> Vec2 {
        // B'(t) = 3(1-t)²(P1-P0) + 6(1-t)t(P2-P1) + 3t²(P3-P2)
        let mt = 1.0 - t;
        let mt2 = mt * mt;
        let t2 = t * t;

        let d = Vec2::new(
            3.0 * mt2 * (self.p1.x - self.p0.x)
                + 6.0 * mt * t * (self.p2.x - self.p1.x)
                + 3.0 * t2 * (self.p3.x - self.p2.x),
            3.0 * mt2 * (self.p1.y - self.p0.y)
                + 6.0 * mt * t * (self.p2.y - self.p1.y)
                + 3.0 * t2 * (self.p3.y - self.p2.y),
        );
        d.normalize_or_zero()
    }

    fn signed_distance(&self, point: Point2) -> SignedDistance {
        // For cubic Bézier, the closest point requires solving a quintic equation.
        // We use sampling + Newton-Raphson refinement.

        // Coefficients for the parametric form
        let a = self.p1 - self.p0;
        let b = self.p2 - self.p1 - a;
        let c = (self.p3 - self.p2) - (self.p2 - self.p1) - b;

        let mut min_dist = f32::INFINITY;
        let mut min_t = 0.0f32;

        // Initial sampling (more samples for cubic)
        const SAMPLES: usize = 64;
        for i in 0..=SAMPLES {
            let t = i as f32 / SAMPLES as f32;
            let p = self.sample(t);
            let dist = point.distance(p);
            if dist < min_dist {
                min_dist = dist;
                min_t = t;
            }
        }

        // Newton-Raphson refinement
        for _ in 0..12 {
            let t = min_t.clamp(0.0, 1.0);

            let p = self.sample(t);
            let d = p - point;

            // B'(t)
            let mt = 1.0 - t;
            let deriv = Vec2::new(
                3.0 * mt * mt * a.x
                    + 6.0 * mt * t * (a.x + b.x)
                    + 3.0 * t * t * (a.x + 2.0 * b.x + c.x),
                3.0 * mt * mt * a.y
                    + 6.0 * mt * t * (a.y + b.y)
                    + 3.0 * t * t * (a.y + 2.0 * b.y + c.y),
            );

            // B''(t)
            let deriv2 = Vec2::new(
                6.0 * mt * b.x + 6.0 * t * (b.x + c.x),
                6.0 * mt * b.y + 6.0 * t * (b.y + c.y),
            );

            let f = d.dot(deriv);
            let f_prime = deriv.length_squared() + d.dot(deriv2);

            if f_prime.abs() < 1e-10 {
                break;
            }

            let new_t = (t - f / f_prime).clamp(0.0, 1.0);
            if (new_t - min_t).abs() < 1e-6 {
                break;
            }
            min_t = new_t;
        }

        // Also check endpoints explicitly
        let dist_start = point.distance(self.p0);
        let dist_end = point.distance(self.p3);
        let dist_curve = point.distance(self.sample(min_t));

        if dist_start < dist_curve && dist_start < dist_end {
            min_t = 0.0;
        } else if dist_end < dist_curve {
            min_t = 1.0;
        }

        // Compute final distance and sign
        let closest = self.sample(min_t);
        let to_point = point - closest;
        let distance = to_point.length();

        // Sign from cross product with tangent
        // Consistent convention: positive cross = inside (for CCW), adjusted at contour level
        let tangent = self.direction(min_t);
        let cross = tangent.x * to_point.y - tangent.y * to_point.x;
        let sign = if cross >= 0.0 { -1.0 } else { 1.0 };

        // Pseudo-distance for endpoints
        let ortho = if min_t > 1e-6 && min_t < 1.0 - 1e-6 {
            0.0
        } else {
            let endpoint_dir = if min_t <= 1e-6 {
                self.direction(0.0)
            } else {
                self.direction(1.0)
            };
            endpoint_dir.dot(to_point.normalize_or_zero()).abs()
        };

        SignedDistance::new(sign * distance, ortho)
    }

    fn start(&self) -> Point2 {
        self.p0
    }

    fn end(&self) -> Point2 {
        self.p3
    }

    fn color(&self) -> EdgeColor {
        self.color
    }

    fn set_color(&mut self, color: EdgeColor) {
        self.color = color;
    }

    fn bounds(&self) -> super::Rect {
        // For cubic Bézier, we need to find roots of the derivative
        let mut bounds = super::Rect::new(self.p0.min(self.p3), self.p0.max(self.p3));

        // Find extrema by solving B'(t) = 0 for each component
        // B'(t) = 3[(1-t)²(P1-P0) + 2(1-t)t(P2-P1) + t²(P3-P2)]
        // This is a quadratic in t

        for coord in 0..2 {
            let (p0, p1, p2, p3) = if coord == 0 {
                (self.p0.x, self.p1.x, self.p2.x, self.p3.x)
            } else {
                (self.p0.y, self.p1.y, self.p2.y, self.p3.y)
            };

            // Derivative coefficients
            let a = 3.0 * (-p0 + 3.0 * p1 - 3.0 * p2 + p3);
            let b = 6.0 * (p0 - 2.0 * p1 + p2);
            let c = 3.0 * (p1 - p0);

            // Solve quadratic at² + bt + c = 0
            if a.abs() < 1e-10 {
                // Linear case
                if b.abs() > 1e-10 {
                    let t = -c / b;
                    if t > 0.0 && t < 1.0 {
                        bounds.expand_to_include(self.sample(t));
                    }
                }
            } else {
                let discriminant = b * b - 4.0 * a * c;
                if discriminant >= 0.0 {
                    let sqrt_d = discriminant.sqrt();
                    let t1 = (-b - sqrt_d) / (2.0 * a);
                    let t2 = (-b + sqrt_d) / (2.0 * a);
                    if t1 > 0.0 && t1 < 1.0 {
                        bounds.expand_to_include(self.sample(t1));
                    }
                    if t2 > 0.0 && t2 < 1.0 {
                        bounds.expand_to_include(self.sample(t2));
                    }
                }
            }
        }

        bounds
    }

    fn split_at(
        &self,
        t: f32,
    ) -> (
        Box<dyn Segment + Send + Sync>,
        Box<dyn Segment + Send + Sync>,
    ) {
        // De Casteljau subdivision
        let p01 = self.p0.lerp(self.p1, t);
        let p12 = self.p1.lerp(self.p2, t);
        let p23 = self.p2.lerp(self.p3, t);
        let p012 = p01.lerp(p12, t);
        let p123 = p12.lerp(p23, t);
        let p0123 = p012.lerp(p123, t);

        (
            Box::new(CubicSegment::with_color(
                self.p0, p01, p012, p0123, self.color,
            )),
            Box::new(CubicSegment::with_color(
                p0123, p123, p23, self.p3, self.color,
            )),
        )
    }

    fn to_typed(&self) -> TypedSegment {
        TypedSegment::Cubic(*self)
    }

    fn clone_box(&self) -> Box<dyn Segment + Send + Sync> {
        Box::new(*self) // CubicSegment is Copy
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_line_sample() {
        let line = LineSegment::new(Point2::new(0.0, 0.0), Point2::new(10.0, 0.0));
        let mid = line.sample(0.5);
        assert!((mid.x - 5.0).abs() < 1e-6);
        assert!(mid.y.abs() < 1e-6);
    }

    #[test]
    fn test_line_distance() {
        let line = LineSegment::new(Point2::new(0.0, 0.0), Point2::new(10.0, 0.0));

        // Point above the middle
        let dist = line.signed_distance(Point2::new(5.0, 3.0));
        assert!((dist.distance.abs() - 3.0).abs() < 1e-6);

        // Point below the middle (should be inside/negative)
        let dist = line.signed_distance(Point2::new(5.0, -3.0));
        assert!((dist.distance.abs() - 3.0).abs() < 1e-6);
    }

    #[test]
    fn test_quadratic_sample() {
        let quad = QuadraticSegment::new(
            Point2::new(0.0, 0.0),
            Point2::new(5.0, 10.0),
            Point2::new(10.0, 0.0),
        );

        let start = quad.sample(0.0);
        assert!((start.x - 0.0).abs() < 1e-6);
        assert!((start.y - 0.0).abs() < 1e-6);

        let end = quad.sample(1.0);
        assert!((end.x - 10.0).abs() < 1e-6);
        assert!((end.y - 0.0).abs() < 1e-6);

        // Peak should be at t=0.5
        let mid = quad.sample(0.5);
        assert!((mid.x - 5.0).abs() < 1e-6);
        assert!((mid.y - 5.0).abs() < 1e-6); // Control point raises it
    }

    #[test]
    fn test_cubic_sample() {
        let cubic = CubicSegment::new(
            Point2::new(0.0, 0.0),
            Point2::new(0.0, 10.0),
            Point2::new(10.0, 10.0),
            Point2::new(10.0, 0.0),
        );

        let start = cubic.sample(0.0);
        assert!((start.x - 0.0).abs() < 1e-6);
        assert!((start.y - 0.0).abs() < 1e-6);

        let end = cubic.sample(1.0);
        assert!((end.x - 10.0).abs() < 1e-6);
        assert!((end.y - 0.0).abs() < 1e-6);
    }

    #[test]
    fn test_line_bounds() {
        let line = LineSegment::new(Point2::new(2.0, 3.0), Point2::new(8.0, 7.0));
        let bounds = line.bounds();
        assert!((bounds.min.x - 2.0).abs() < 1e-6);
        assert!((bounds.min.y - 3.0).abs() < 1e-6);
        assert!((bounds.max.x - 8.0).abs() < 1e-6);
        assert!((bounds.max.y - 7.0).abs() < 1e-6);
    }

    #[test]
    fn test_quadratic_bounds() {
        // Curve that bulges upward
        let quad = QuadraticSegment::new(
            Point2::new(0.0, 0.0),
            Point2::new(5.0, 10.0),
            Point2::new(10.0, 0.0),
        );
        let bounds = quad.bounds();
        assert!(bounds.min.y <= 0.0);
        assert!(bounds.max.y >= 5.0); // Peak is at y=5
    }

    #[test]
    fn test_edge_color() {
        assert!(EdgeColor::RED.includes_channel(0));
        assert!(!EdgeColor::RED.includes_channel(1));
        assert!(!EdgeColor::RED.includes_channel(2));
        assert!(EdgeColor::YELLOW.includes_channel(0));
        assert!(EdgeColor::YELLOW.includes_channel(1));
        assert!(!EdgeColor::YELLOW.includes_channel(2));
    }
}

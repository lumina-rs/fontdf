//! Pure geometry primitives and operations.
//!
//! This module contains the mathematical foundation for distance field generation.
//! All types here are font-agnostic and work on abstract geometric shapes.

mod contour;
mod distance;
mod point;
mod rect;
mod shape;

// Public module for segment types (users may need to construct shapes)
pub mod segment;

// Internal module for intersection calculations (used by planarizer)
pub(crate) mod intersection;

#[cfg(any(feature = "skrifa", feature = "swash"))]
pub(crate) use contour::ContourBuilder;
pub use contour::{Contour, EdgeSegment, Winding};
pub use distance::SignedDistance;
pub use point::{Point2, Vec2};
pub use rect::Rect;
pub use segment::{CubicSegment, EdgeColor, LineSegment, QuadraticSegment, Segment};
pub use shape::{Shape, ShapeError, ShapeIndex};

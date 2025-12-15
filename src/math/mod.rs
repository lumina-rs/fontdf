//! Pure geometry primitives and operations.
//!
//! This module contains the mathematical foundation for distance field generation.
//! All types here are font-agnostic and work on abstract geometric shapes.

mod point;
mod rect;
pub mod segment;
mod contour;
mod shape;
mod distance;

pub use point::Point2;
pub use rect::Rect;
pub use segment::{LineSegment, QuadraticSegment, CubicSegment, Segment, EdgeColor};
pub use contour::{Contour, Winding, EdgeSegment};
pub use shape::{Shape, ShapeError};
pub use distance::SignedDistance;

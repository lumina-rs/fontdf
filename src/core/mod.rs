//! Core MSDF/SDF generation algorithms.
//!
//! This module contains the main distance field generation logic:
//! - Edge coloring for multi-channel SDF
//! - Distance field generation
//! - Output bitmap handling

mod edge_coloring;
mod generator;
mod bitmap;
mod config;

pub use edge_coloring::{color_edges, DEFAULT_ANGLE_THRESHOLD};
pub use generator::{GeneratedBitmap, GeneratedGlyph, MsdfGenerator, PlaneBounds, median, median_u8};
pub use bitmap::Bitmap;
pub use config::{DistanceFieldFormat, MsdfConfig};

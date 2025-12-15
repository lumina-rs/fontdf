//! Core MSDF/SDF generation algorithms.
//!
//! This module contains the main distance field generation logic:
//! - Edge coloring for multi-channel SDF
//! - Distance field generation
//! - Output bitmap handling

mod bitmap;
mod config;
mod edge_coloring;
mod generator;

// Internal module for self-intersection resolution (used by generator/edge_coloring)
pub(crate) mod planarizer;

pub use bitmap::Bitmap;
pub use config::{DistanceFieldFormat, MsdfConfig};
pub use edge_coloring::{color_edges, DEFAULT_ANGLE_THRESHOLD};
pub use generator::{median, median_u8, GeneratedBitmap, GeneratedGlyph, MsdfGenerator, PlaneBounds};

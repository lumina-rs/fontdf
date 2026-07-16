//! Core MSDF/SDF generation algorithms.
//!
//! This module contains the main distance field generation logic:
//! - Edge coloring for multi-channel SDF
//! - Distance field generation
//! - Output bitmap handling
//! - Contour flattening for overlapping same-winding contours
//! - Error correction for MSDF artifacts at sharp inner corners

mod bitmap;
mod config;
mod contour_flattening;
mod edge_coloring;
mod error_correction;
mod generator;

// Internal module for self-intersection resolution (used by generator/edge_coloring)
pub(crate) mod planarizer;

pub use bitmap::Bitmap;
pub use config::{DistanceFieldFormat, MsdfConfig};
pub use contour_flattening::{
    coordinate_cross_contour_colors, find_connected_contour_groups,
    has_overlapping_same_winding_contours,
};
pub use edge_coloring::{color_edges, DEFAULT_ANGLE_THRESHOLD};
pub use error_correction::{apply_error_correction, ErrorCorrectionConfig};
pub use generator::{
    median, median_u8, GeneratedBitmap, GeneratedGlyph, MsdfGenerator, PlaneBounds,
};

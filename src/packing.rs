//! Rectangle packing algorithms for atlas generation.
//!
//! This module provides efficient rectangle packing for generating font atlases
//! with variable-size glyphs. Two algorithms are available:
//!
//! - **Skyline**: Fast algorithm with good packing efficiency (~85-90%)
//! - **MaxRects**: Slower but achieves better packing (~90-95%)
//!
//! # Multi-Page Support
//!
//! The [`MultiPagePacker`] can automatically create new atlas pages when the
//! current page fills up, enabling support for large character sets like CJK.
//!
//! # Example
//!
//! ```
//! use fontdf::packing::{MultiPagePacker, Packing, PackedRect};
//!
//! let mut packer = MultiPagePacker::new(Packing::Skyline, 512, 512, 1);
//!
//! // Pack some rectangles
//! let rect1 = packer.pack(32, 32).expect("should fit");
//! let rect2 = packer.pack(64, 48).expect("should fit");
//!
//! // Get page dimensions
//! let pages = packer.finalize();
//! println!("Used {} pages", pages.len());
//! ```

use crate::error::{Error, Result};

/// Packing strategy for atlas generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum Packing {
    /// Skyline algorithm - good balance of speed and efficiency (~85-90%).
    ///
    /// Maintains a "skyline" of height values across the width and places
    /// rectangles to minimize wasted space. O(n) per insertion.
    #[default]
    Skyline,

    /// MaxRects algorithm - best packing (~90-95%), slower.
    ///
    /// Maintains a list of free rectangles and uses best-fit heuristics.
    /// O(n^2) per insertion but achieves better space utilization.
    MaxRects,
}

/// A packed rectangle with its position and page index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PackedRect {
    /// X position in the atlas page (pixels)
    pub x: u32,
    /// Y position in the atlas page (pixels)
    pub y: u32,
    /// Width in pixels
    pub width: u32,
    /// Height in pixels
    pub height: u32,
    /// Atlas page index (0 for single-page atlases)
    pub page: u32,
}

impl PackedRect {
    /// Get UV coordinates for this rectangle.
    ///
    /// Returns `[u0, v0, u1, v1]` in the range 0.0 to 1.0.
    pub fn uv(&self, atlas_width: u32, atlas_height: u32) -> [f32; 4] {
        if atlas_width == 0 || atlas_height == 0 {
            return [0.0; 4];
        }
        [
            self.x as f32 / atlas_width as f32,
            self.y as f32 / atlas_height as f32,
            self.x.saturating_add(self.width) as f32 / atlas_width as f32,
            self.y.saturating_add(self.height) as f32 / atlas_height as f32,
        ]
    }
}

/// A rectangle packer that can span multiple pages.
///
/// Automatically creates new pages when the current page fills up.
#[derive(Debug)]
pub struct MultiPagePacker {
    strategy: Packing,
    max_width: u32,
    max_height: u32,
    padding: u32,
    pages: Vec<PageState>,
}

#[derive(Debug)]
enum PageState {
    Skyline(SkylinePacker),
    MaxRects(MaxRectsPacker),
}

impl MultiPagePacker {
    /// Create a new multi-page packer.
    ///
    /// # Arguments
    ///
    /// * `strategy` - Packing algorithm to use
    /// * `max_width` - Maximum width of each atlas page
    /// * `max_height` - Maximum height of each atlas page
    /// * `padding` - Padding between packed rectangles
    pub fn new(strategy: Packing, max_width: u32, max_height: u32, padding: u32) -> Self {
        Self {
            strategy,
            max_width,
            max_height,
            padding,
            pages: Vec::new(),
        }
    }

    /// Pack a rectangle, creating new pages as needed.
    ///
    /// Returns the packed rectangle with position and page index.
    ///
    /// # Errors
    ///
    /// Returns an error if the rectangle is larger than the maximum page size.
    pub fn pack(&mut self, width: u32, height: u32) -> Result<PackedRect> {
        // Add padding to the rectangle size using checked arithmetic so huge
        // inputs cannot wrap around and bypass the page-size check.
        let Some(padded_width) = width.checked_add(self.padding) else {
            return Err(Error::atlas_full(width, height));
        };
        let Some(padded_height) = height.checked_add(self.padding) else {
            return Err(Error::atlas_full(width, height));
        };

        // Check if rectangle can ever fit
        if padded_width > self.max_width || padded_height > self.max_height {
            return Err(Error::atlas_full(width, height));
        }

        // Try to pack in existing pages
        for (page_idx, page) in self.pages.iter_mut().enumerate() {
            if let Some((x, y)) = Self::try_pack_in_page(page, padded_width, padded_height) {
                return Ok(PackedRect {
                    x,
                    y,
                    width,
                    height,
                    page: u32::try_from(page_idx).unwrap_or(u32::MAX),
                });
            }
        }

        // Need a new page
        let page_idx = u32::try_from(self.pages.len()).unwrap_or(u32::MAX);
        let mut new_page = self.create_page();

        if let Some((x, y)) = Self::try_pack_in_page(&mut new_page, padded_width, padded_height) {
            self.pages.push(new_page);
            return Ok(PackedRect {
                x,
                y,
                width,
                height,
                page: page_idx,
            });
        }

        // Should never happen if size check above passed
        Err(Error::atlas_full(width, height))
    }

    fn create_page(&self) -> PageState {
        match self.strategy {
            Packing::Skyline => {
                PageState::Skyline(SkylinePacker::new(self.max_width, self.max_height))
            }
            Packing::MaxRects => {
                PageState::MaxRects(MaxRectsPacker::new(self.max_width, self.max_height))
            }
        }
    }

    fn try_pack_in_page(page: &mut PageState, width: u32, height: u32) -> Option<(u32, u32)> {
        match page {
            PageState::Skyline(p) => p.pack(width, height),
            PageState::MaxRects(p) => p.pack(width, height),
        }
    }

    /// Get the number of pages used.
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// Finalize and return page dimensions (trimmed to content).
    ///
    /// Returns a vector of `(width, height)` for each page.
    pub fn finalize(self) -> Vec<(u32, u32)> {
        self.pages
            .into_iter()
            .map(|page| match page {
                PageState::Skyline(p) => p.used_size(),
                PageState::MaxRects(p) => p.used_size(),
            })
            .collect()
    }

    /// Get the used dimensions for each page without consuming the packer.
    pub fn used_sizes(&self) -> Vec<(u32, u32)> {
        self.pages
            .iter()
            .map(|page| match page {
                PageState::Skyline(p) => p.used_size(),
                PageState::MaxRects(p) => p.used_size(),
            })
            .collect()
    }
}

/// Skyline packing algorithm.
///
/// Maintains a "skyline" - a series of horizontal segments at different heights.
/// New rectangles are placed at the lowest valid position.
#[derive(Debug)]
pub struct SkylinePacker {
    width: u32,
    height: u32,
    /// Skyline segments: (x_start, height)
    skyline: Vec<SkylineNode>,
    /// Maximum height used so far
    max_used_height: u32,
    /// Maximum width used so far
    max_used_width: u32,
}

#[derive(Debug, Clone, Copy)]
struct SkylineNode {
    x: u32,
    y: u32,
    width: u32,
}

impl SkylinePacker {
    /// Create a new skyline packer.
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            skyline: vec![SkylineNode { x: 0, y: 0, width }],
            max_used_height: 0,
            max_used_width: 0,
        }
    }

    /// Try to pack a rectangle.
    ///
    /// Returns `Some((x, y))` if successful, `None` if the rectangle doesn't fit.
    pub fn pack(&mut self, width: u32, height: u32) -> Option<(u32, u32)> {
        // Find the best position (lowest y that fits)
        let (best_idx, best_y) = self.find_best_position(width, height)?;

        // Place the rectangle. `find_best_position` returned this index, so the
        // lookup succeeds; `?` says so without a panic if that ever stops holding.
        let x = self.skyline.get(best_idx)?.x;
        let y = best_y;

        // Update skyline
        self.update_skyline(best_idx, x, y, width, height);

        // Track used size
        self.max_used_width = self.max_used_width.max(x + width);
        self.max_used_height = self.max_used_height.max(y + height);

        Some((x, y))
    }

    /// Find the best position for a rectangle of the given size.
    ///
    /// Returns `Some((node_index, y_position))` if found, `None` if it doesn't fit.
    fn find_best_position(&self, width: u32, height: u32) -> Option<(usize, u32)> {
        let mut best_idx = None;
        let mut best_y = u32::MAX;
        let mut best_waste = u32::MAX;

        for (i, node) in self.skyline.iter().enumerate() {
            // Check if rectangle would fit horizontally starting at this node
            if node.x.checked_add(width).is_none_or(|end| end > self.width) {
                continue;
            }

            // Find the maximum height needed to place at this position
            let mut y = node.y;
            let mut remaining_width = width;

            for spanned in self.skyline.iter().skip(i) {
                if remaining_width == 0 {
                    break;
                }
                y = y.max(spanned.y);
                let take = remaining_width.min(spanned.width);
                remaining_width = remaining_width.saturating_sub(take);
            }

            // Check if it fits vertically
            if y.checked_add(height).is_none_or(|end| end > self.height) {
                continue;
            }

            // Calculate waste (area below the rectangle but above the skyline)
            let waste = self.calculate_waste(i, width, y);

            // Use best-fit: prefer lower y, then less waste
            if y < best_y || (y == best_y && waste < best_waste) {
                best_idx = Some(i);
                best_y = y;
                best_waste = waste;
            }
        }

        best_idx.map(|idx| (idx, best_y))
    }

    /// Calculate wasted space when placing at this position.
    fn calculate_waste(&self, start_idx: usize, width: u32, y: u32) -> u32 {
        let mut waste = 0u32;
        let mut remaining_width = width;

        for node in self.skyline.iter().skip(start_idx) {
            if remaining_width == 0 {
                break;
            }
            let take = remaining_width.min(node.width);
            // `y` is the maximum over exactly these nodes, so it is never below
            // `node.y`; saturating keeps an underflow or product overflow from panicking.
            waste = waste.saturating_add(take.saturating_mul(y.saturating_sub(node.y)));
            remaining_width = remaining_width.saturating_sub(take);
        }

        waste
    }

    /// Update the skyline after placing a rectangle.
    fn update_skyline(&mut self, start_idx: usize, x: u32, y: u32, width: u32, height: u32) {
        // Create the new node for this rectangle
        let new_node = SkylineNode {
            x,
            y: y + height,
            width,
        };

        // Remove covered nodes and insert new one
        let mut nodes_to_remove = 0;
        let x_end = x + width;
        let Some(&start_node) = self.skyline.get(start_idx) else {
            return;
        };

        // Find nodes that are completely covered
        let mut i = start_idx;
        for node in self.skyline.iter().skip(start_idx) {
            if node.x >= x_end || node.x + node.width > x_end {
                // Past the rectangle, or only partially covered by it.
                break;
            }
            nodes_to_remove += 1;
            i += 1;
        }

        // Handle partial coverage at the start
        let mut new_nodes = Vec::new();
        if start_node.x < x {
            new_nodes.push(SkylineNode {
                x: start_node.x,
                y: start_node.y,
                width: x - start_node.x,
            });
        }

        // Add the new rectangle's top edge
        new_nodes.push(new_node);

        // Handle partial coverage at the end
        if let Some(node) = self.skyline.get(i) {
            let node_end = node.x + node.width;
            if node.x < x_end && node_end > x_end {
                new_nodes.push(SkylineNode {
                    x: x_end,
                    y: node.y,
                    width: node_end - x_end,
                });
                nodes_to_remove += 1;
            }
        }

        // Replace the covered nodes with new ones
        self.skyline
            .splice(start_idx..start_idx + nodes_to_remove, new_nodes);

        // Merge adjacent nodes with the same height
        self.merge_nodes();
    }

    /// Merge adjacent skyline nodes that have the same height.
    fn merge_nodes(&mut self) {
        let mut i = 0;
        while let Some(&next) = self.skyline.get(i + 1) {
            let Some(node) = self.skyline.get_mut(i) else {
                break;
            };
            if node.y == next.y {
                node.width += next.width;
                self.skyline.remove(i + 1);
            } else {
                i += 1;
            }
        }
    }

    /// Get the used size (width, height) of this page.
    pub fn used_size(&self) -> (u32, u32) {
        (self.max_used_width, self.max_used_height)
    }
}

/// MaxRects packing algorithm.
///
/// Maintains a list of free rectangles and uses best-fit heuristics.
#[derive(Debug)]
pub struct MaxRectsPacker {
    /// List of free rectangles
    free_rects: Vec<FreeRect>,
    /// Maximum width used so far
    max_used_width: u32,
    /// Maximum height used so far
    max_used_height: u32,
}

#[derive(Debug, Clone, Copy)]
struct FreeRect {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl MaxRectsPacker {
    /// Create a new MaxRects packer.
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            free_rects: vec![FreeRect {
                x: 0,
                y: 0,
                width,
                height,
            }],
            max_used_width: 0,
            max_used_height: 0,
        }
    }

    /// Try to pack a rectangle.
    ///
    /// Returns `Some((x, y))` if successful, `None` if the rectangle doesn't fit.
    pub fn pack(&mut self, width: u32, height: u32) -> Option<(u32, u32)> {
        // Find best position using Best Short Side Fit heuristic
        let (_best_idx, best_x, best_y) = self.find_best_position(width, height)?;

        // Place the rectangle
        let x = best_x;
        let y = best_y;

        // Split free rectangles
        self.place_rect(x, y, width, height);

        // Track used size
        self.max_used_width = self.max_used_width.max(x + width);
        self.max_used_height = self.max_used_height.max(y + height);

        Some((x, y))
    }

    /// Find the best position using Best Short Side Fit (BSSF) heuristic.
    fn find_best_position(&self, width: u32, height: u32) -> Option<(usize, u32, u32)> {
        let mut best_idx = None;
        let mut best_x = 0;
        let mut best_y = 0;
        let mut best_short_side = u32::MAX;
        let mut best_long_side = u32::MAX;

        for (i, rect) in self.free_rects.iter().enumerate() {
            // Try placing without rotation
            if rect.width >= width && rect.height >= height {
                let leftover_h = rect.width - width;
                let leftover_v = rect.height - height;
                let short_side = leftover_h.min(leftover_v);
                let long_side = leftover_h.max(leftover_v);

                if short_side < best_short_side
                    || (short_side == best_short_side && long_side < best_long_side)
                {
                    best_idx = Some(i);
                    best_x = rect.x;
                    best_y = rect.y;
                    best_short_side = short_side;
                    best_long_side = long_side;
                }
            }
        }

        best_idx.map(|idx| (idx, best_x, best_y))
    }

    /// Place a rectangle and split affected free rectangles.
    fn place_rect(&mut self, x: u32, y: u32, width: u32, height: u32) {
        let placed = FreeRect {
            x,
            y,
            width,
            height,
        };

        // Split all free rectangles that intersect with the placed rectangle
        let mut i = 0;
        while i < self.free_rects.len() {
            if self.split_free_rect(i, &placed) {
                // Rectangle was split and removed, don't increment i
            } else {
                i += 1;
            }
        }

        // Remove redundant free rectangles (those contained by others)
        self.prune_free_rects();
    }

    /// Split a free rectangle if it intersects with the placed rectangle.
    ///
    /// Returns true if the free rectangle was removed (and split into new ones).
    fn split_free_rect(&mut self, idx: usize, placed: &FreeRect) -> bool {
        let Some(&free) = self.free_rects.get(idx) else {
            return false;
        };

        // Check if they intersect
        let free_x_end = free.x.saturating_add(free.width);
        let free_y_end = free.y.saturating_add(free.height);
        let placed_x_end = placed.x.saturating_add(placed.width);
        let placed_y_end = placed.y.saturating_add(placed.height);

        if placed.x >= free_x_end
            || placed_x_end <= free.x
            || placed.y >= free_y_end
            || placed_y_end <= free.y
        {
            return false;
        }

        // They intersect, remove this free rect and create new ones from the remaining space
        self.free_rects.remove(idx);

        // Left side
        if placed.x > free.x {
            self.free_rects.push(FreeRect {
                x: free.x,
                y: free.y,
                width: placed.x - free.x,
                height: free.height,
            });
        }

        // Right side
        if placed_x_end < free_x_end {
            self.free_rects.push(FreeRect {
                x: placed_x_end,
                y: free.y,
                width: free_x_end - placed_x_end,
                height: free.height,
            });
        }

        // Bottom side
        if placed.y > free.y {
            self.free_rects.push(FreeRect {
                x: free.x,
                y: free.y,
                width: free.width,
                height: placed.y - free.y,
            });
        }

        // Top side
        if placed_y_end < free_y_end {
            self.free_rects.push(FreeRect {
                x: free.x,
                y: placed_y_end,
                width: free.width,
                height: free_y_end - placed_y_end,
            });
        }

        true
    }

    /// Remove free rectangles that are fully contained by other free rectangles.
    fn prune_free_rects(&mut self) {
        let mut i = 0;
        while i < self.free_rects.len() {
            let mut j = i + 1;
            // Both are re-read every pass: removing `i` below shifts a different
            // rectangle into both positions, and the loop carries on from there.
            while let (Some(&ri), Some(&rj)) = (self.free_rects.get(i), self.free_rects.get(j)) {
                // Check if ri contains rj
                if ri.x <= rj.x
                    && ri.y <= rj.y
                    && ri.x + ri.width >= rj.x + rj.width
                    && ri.y + ri.height >= rj.y + rj.height
                {
                    self.free_rects.remove(j);
                    continue;
                }

                // Check if rj contains ri
                if rj.x <= ri.x
                    && rj.y <= ri.y
                    && rj.x + rj.width >= ri.x + ri.width
                    && rj.y + rj.height >= ri.y + ri.height
                {
                    self.free_rects.remove(i);
                    // Start over for this index
                    continue;
                }

                j += 1;
            }
            i += 1;
        }
    }

    /// Get the used size (width, height) of this page.
    pub fn used_size(&self) -> (u32, u32) {
        (self.max_used_width, self.max_used_height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_skyline_basic() {
        let mut packer = SkylinePacker::new(256, 256);

        let pos1 = packer.pack(32, 32);
        assert!(pos1.is_some());
        let (x1, y1) = pos1.unwrap();
        assert_eq!(x1, 0);
        assert_eq!(y1, 0);

        let pos2 = packer.pack(32, 32);
        assert!(pos2.is_some());
        let (x2, y2) = pos2.unwrap();
        // Should be placed next to the first one (same row)
        assert_eq!(x2, 32);
        assert_eq!(y2, 0);
    }

    #[test]
    fn test_skyline_overflow() {
        let mut packer = SkylinePacker::new(64, 64);

        // Fill the packer
        let pos1 = packer.pack(64, 64);
        assert!(pos1.is_some());

        // Should not fit
        let pos2 = packer.pack(32, 32);
        assert!(pos2.is_none());
    }

    #[test]
    fn test_skyline_used_size() {
        let mut packer = SkylinePacker::new(256, 256);

        packer.pack(50, 30).unwrap();
        let (w, h) = packer.used_size();
        assert_eq!(w, 50);
        assert_eq!(h, 30);

        packer.pack(30, 50).unwrap();
        let (w, h) = packer.used_size();
        assert_eq!(w, 80);
        assert_eq!(h, 50);
    }

    #[test]
    fn test_maxrects_basic() {
        let mut packer = MaxRectsPacker::new(256, 256);

        let pos1 = packer.pack(32, 32);
        assert!(pos1.is_some());
        let (x1, y1) = pos1.unwrap();
        assert_eq!(x1, 0);
        assert_eq!(y1, 0);

        let pos2 = packer.pack(32, 32);
        assert!(pos2.is_some());
    }

    #[test]
    fn test_multi_page_packer() {
        let mut packer = MultiPagePacker::new(Packing::Skyline, 64, 64, 0);

        // First rectangle should go on page 0
        let rect1 = packer.pack(64, 64).unwrap();
        assert_eq!(rect1.page, 0);

        // Second rectangle should create page 1
        let rect2 = packer.pack(32, 32).unwrap();
        assert_eq!(rect2.page, 1);

        assert_eq!(packer.page_count(), 2);
    }

    #[test]
    fn test_multi_page_too_large() {
        let mut packer = MultiPagePacker::new(Packing::Skyline, 64, 64, 0);

        // Rectangle too large for any page
        let result = packer.pack(100, 100);
        assert!(result.is_err());
    }

    #[test]
    fn test_packed_rect_uv() {
        let rect = PackedRect {
            x: 64,
            y: 128,
            width: 32,
            height: 64,
            page: 0,
        };

        let uv = rect.uv(512, 512);
        assert!((uv[0] - 0.125).abs() < 1e-6); // 64/512
        assert!((uv[1] - 0.25).abs() < 1e-6); // 128/512
        assert!((uv[2] - 0.1875).abs() < 1e-6); // 96/512
        assert!((uv[3] - 0.375).abs() < 1e-6); // 192/512
    }

    #[test]
    fn test_packing_many_small_rects() {
        let mut packer = MultiPagePacker::new(Packing::Skyline, 256, 256, 1);

        // Pack 100 small rectangles
        for _ in 0..100 {
            let result = packer.pack(16, 16);
            assert!(result.is_ok());
        }

        // Should all fit on one page (100 * 17 * 17 < 256 * 256)
        assert_eq!(packer.page_count(), 1);
    }

    #[test]
    fn test_maxrects_packing_efficiency() {
        let mut packer = MaxRectsPacker::new(256, 256);

        // Pack various sizes
        let sizes = [
            (64, 64),
            (32, 32),
            (48, 24),
            (24, 48),
            (16, 16),
            (32, 16),
            (16, 32),
            (64, 32),
        ];

        for (w, h) in sizes {
            let result = packer.pack(w, h);
            assert!(result.is_some(), "Failed to pack {}x{}", w, h);
        }
    }

    #[test]
    fn test_finalize() {
        let mut packer = MultiPagePacker::new(Packing::Skyline, 256, 256, 0);

        packer.pack(100, 50).unwrap();
        packer.pack(80, 60).unwrap();

        let pages = packer.finalize();
        assert_eq!(pages.len(), 1);
        // Used size should be the bounding box of all packed rects
        assert!(pages[0].0 >= 100);
        assert!(pages[0].1 >= 50);
    }

    #[test]
    fn test_multi_page_with_padding() {
        // With padding=2, a 32x32 rect becomes 34x34 internally
        let mut packer = MultiPagePacker::new(Packing::Skyline, 100, 100, 2);

        // Pack two 32x32 rects - with padding they become 34x34 each
        let rect1 = packer.pack(32, 32).unwrap();
        let rect2 = packer.pack(32, 32).unwrap();

        // First rect at origin
        assert_eq!(rect1.x, 0);
        assert_eq!(rect1.y, 0);

        // Second rect should be offset by padded width (32 + 2 = 34)
        assert_eq!(rect2.x, 34);
        assert_eq!(rect2.y, 0);

        // Original dimensions should be preserved in result
        assert_eq!(rect1.width, 32);
        assert_eq!(rect1.height, 32);
    }
}

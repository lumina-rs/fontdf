//! Integration with the ttf-parser crate for lightweight font parsing.
//!
//! This module provides a minimal bridge between ttf-parser's font handling
//! and fontdf's shape representation. Use this when you don't need the full
//! features of swash/cosmic-text.
//!
//! # Example
//!
//! ```ignore
//! use fontdf::{MsdfGenerator, MsdfConfig, ttf_parser_bridge::TtfShape};
//! use ttf_parser::Face;
//!
//! let font_data = std::fs::read("font.ttf")?;
//! let face = Face::parse(&font_data, 0)?;
//!
//! let glyph_id = face.glyph_index('A')?;
//! let shape = TtfShape::from_glyph(&face, glyph_id)?;
//! let mut shape = shape.into_shape();
//!
//! let generator = MsdfGenerator::new();
//! let config = MsdfConfig::new(48, 48);
//! let result = generator.generate(&mut shape, &config);
//!
//! // Access the bitmap and transform
//! let bitmap = result.bitmap;
//! let origin_x = result.translate_x;
//! ```

use crate::math::segment::{CubicSegment, LineSegment, QuadraticSegment};
use crate::math::{Contour, EdgeSegment, Point2, Shape};
use std::collections::BTreeMap;

use crate::metrics::{FontMetrics, KerningPair, LineMetrics};
use ttf_parser::cmap::Subtable;
use ttf_parser::{Face, GlyphId, OutlineBuilder};

/// A shape extracted from a ttf-parser font glyph.
///
/// This type implements conversion to fontdf's `Shape` type for MSDF generation.
#[derive(Debug, Clone)]
pub struct TtfShape {
    /// The extracted contours
    contours: Vec<Contour>,
    /// Units per em of the source font
    units_per_em: u16,
    /// The glyph's advance width (in font units)
    advance_width: u16,
}

impl TtfShape {
    /// Extract a glyph shape from a ttf-parser face.
    ///
    /// # Arguments
    /// * `face` - The parsed font face
    /// * `glyph_id` - The glyph to extract
    ///
    /// # Returns
    /// `None` if the glyph has no outline (e.g., space character)
    pub fn from_glyph(face: &Face, glyph_id: GlyphId) -> Option<Self> {
        let mut builder = ContourBuilder::new();

        // Get the outline - returns None if glyph has no outline
        face.outline_glyph(glyph_id, &mut builder)?;

        let contours = builder.finish();

        if contours.is_empty() {
            return None;
        }

        let units_per_em = face.units_per_em();
        let advance_width = face.glyph_hor_advance(glyph_id).unwrap_or(0);

        Some(Self {
            contours,
            units_per_em,
            advance_width,
        })
    }

    /// Extract a glyph shape by character.
    ///
    /// # Arguments
    /// * `face` - The parsed font face
    /// * `c` - The character to extract
    ///
    /// # Returns
    /// `None` if the character is not in the font or has no outline
    pub fn from_char(face: &Face, c: char) -> Option<Self> {
        let glyph_id = face.glyph_index(c)?;
        Self::from_glyph(face, glyph_id)
    }

    /// Get the units per em of the source font.
    pub fn units_per_em(&self) -> u16 {
        self.units_per_em
    }

    /// Get the advance width of the glyph (in font units).
    pub fn advance_width(&self) -> u16 {
        self.advance_width
    }

    /// Get the advance width scaled to a specific size.
    pub fn advance_width_scaled(&self, size: f32) -> f32 {
        (self.advance_width as f32 / self.units_per_em as f32) * size
    }

    /// Convert to a fontdf Shape for MSDF generation.
    ///
    /// The shape is in font units. Use `into_shape_scaled` if you need
    /// a specific pixel size.
    pub fn into_shape(self) -> Shape {
        let mut shape = Shape::new();
        for contour in self.contours {
            shape.add_contour(contour);
        }
        shape
    }

    /// Convert to a fontdf Shape scaled to a specific size.
    ///
    /// # Arguments
    /// * `size` - Target size in pixels
    pub fn into_shape_scaled(self, size: f32) -> Shape {
        let scale = size / self.units_per_em as f32;
        let mut shape = Shape::new();

        for contour in self.contours {
            let mut scaled_contour = Contour::new();
            for edge in contour.edges {
                let scaled_edge = scale_edge(&edge, scale);
                scaled_contour.add_edge(scaled_edge);
            }
            shape.add_contour(scaled_contour);
        }

        shape
    }

    /// Get a reference to the contours.
    pub fn contours(&self) -> &[Contour] {
        &self.contours
    }
}

impl From<TtfShape> for Shape {
    fn from(ttf_shape: TtfShape) -> Self {
        ttf_shape.into_shape()
    }
}

/// Scale an edge by a factor.
fn scale_edge(edge: &EdgeSegment, scale: f32) -> EdgeSegment {
    match edge {
        EdgeSegment::Line(l) => EdgeSegment::Line(LineSegment::with_color(
            Point2::new(l.p0.x * scale, l.p0.y * scale),
            Point2::new(l.p1.x * scale, l.p1.y * scale),
            l.color,
        )),
        EdgeSegment::Quadratic(q) => EdgeSegment::Quadratic(QuadraticSegment::with_color(
            Point2::new(q.p0.x * scale, q.p0.y * scale),
            Point2::new(q.p1.x * scale, q.p1.y * scale),
            Point2::new(q.p2.x * scale, q.p2.y * scale),
            q.color,
        )),
        EdgeSegment::Cubic(c) => EdgeSegment::Cubic(CubicSegment::with_color(
            Point2::new(c.p0.x * scale, c.p0.y * scale),
            Point2::new(c.p1.x * scale, c.p1.y * scale),
            Point2::new(c.p2.x * scale, c.p2.y * scale),
            Point2::new(c.p3.x * scale, c.p3.y * scale),
            c.color,
        )),
    }
}

/// Builder that implements ttf-parser's OutlineBuilder trait.
struct ContourBuilder {
    contours: Vec<Contour>,
    current_contour: Contour,
    current_point: Point2,
    contour_start: Point2,
}

impl ContourBuilder {
    fn new() -> Self {
        Self {
            contours: Vec::new(),
            current_contour: Contour::new(),
            current_point: Point2::ZERO,
            contour_start: Point2::ZERO,
        }
    }

    fn finish(mut self) -> Vec<Contour> {
        // Handle any remaining unclosed contour
        if !self.current_contour.is_empty() {
            self.contours.push(self.current_contour);
        }
        self.contours
    }
}

impl OutlineBuilder for ContourBuilder {
    fn move_to(&mut self, x: f32, y: f32) {
        // Start a new contour
        if !self.current_contour.is_empty() {
            self.contours
                .push(std::mem::take(&mut self.current_contour));
        }
        self.current_point = Point2::new(x, y);
        self.contour_start = self.current_point;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let end = Point2::new(x, y);
        if self.current_point.distance(end) > 1e-6 {
            self.current_contour
                .add_edge(EdgeSegment::Line(LineSegment::new(self.current_point, end)));
        }
        self.current_point = end;
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let control = Point2::new(x1, y1);
        let end = Point2::new(x, y);
        self.current_contour
            .add_edge(EdgeSegment::Quadratic(QuadraticSegment::new(
                self.current_point,
                control,
                end,
            )));
        self.current_point = end;
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let control1 = Point2::new(x1, y1);
        let control2 = Point2::new(x2, y2);
        let end = Point2::new(x, y);
        self.current_contour
            .add_edge(EdgeSegment::Cubic(CubicSegment::new(
                self.current_point,
                control1,
                control2,
                end,
            )));
        self.current_point = end;
    }

    fn close(&mut self) {
        // Close the contour by adding a line back to start if needed
        if self.current_point.distance(self.contour_start) > 1e-6 {
            self.current_contour
                .add_edge(EdgeSegment::Line(LineSegment::new(
                    self.current_point,
                    self.contour_start,
                )));
        }
        if !self.current_contour.is_empty() {
            self.contours
                .push(std::mem::take(&mut self.current_contour));
        }
        self.current_point = self.contour_start;
    }
}

/// Extract all printable ASCII glyphs from a font.
///
/// This is useful for pre-generating SDF atlases for common characters.
pub fn extract_ascii_shapes(face: &Face) -> Vec<(char, GlyphId, TtfShape)> {
    let mut shapes = Vec::new();

    for c in ' '..='~' {
        if let Some(glyph_id) = face.glyph_index(c) {
            if let Some(shape) = TtfShape::from_glyph(face, glyph_id) {
                shapes.push((c, glyph_id, shape));
            }
        }
    }

    shapes
}

/// Get glyph metrics for a character.
pub struct GlyphMetrics {
    /// Glyph ID
    pub glyph_id: GlyphId,
    /// Advance width in font units
    pub advance_width: u16,
    /// Left side bearing in font units
    pub left_side_bearing: i16,
    /// Bounding box (if available)
    pub bounds: Option<ttf_parser::Rect>,
}

/// Get metrics for a glyph.
pub fn get_glyph_metrics(face: &Face, glyph_id: GlyphId) -> Option<GlyphMetrics> {
    let advance_width = face.glyph_hor_advance(glyph_id)?;
    let left_side_bearing = face.glyph_hor_side_bearing(glyph_id).unwrap_or(0);
    let bounds = face.glyph_bounding_box(glyph_id);

    Some(GlyphMetrics {
        glyph_id,
        advance_width,
        left_side_bearing,
        bounds,
    })
}

/// A wrapper around ttf-parser's Face providing font-level metrics and kerning.
///
/// This provides convenient access to font metrics and kerning data without
/// needing to understand the underlying OpenType table structures.
///
/// # Example
///
/// ```ignore
/// use fontdf::ttf_parser_bridge::FontFace;
/// use ttf_parser::Face;
///
/// let font_data = std::fs::read("font.ttf")?;
/// let face = Face::parse(&font_data, 0)?;
/// let font_face = FontFace::new(&face);
///
/// let metrics = font_face.metrics();
/// println!("Ascender: {}", metrics.ascender);
///
/// if let Some(kern) = font_face.kerning_for_chars('A', 'V') {
///     println!("AV kerning: {}", kern);
/// }
/// ```
#[derive(Debug, Clone, Copy)]
pub struct FontFace<'a> {
    face: &'a Face<'a>,
}

impl<'a> FontFace<'a> {
    /// Create a new FontFace wrapper.
    pub fn new(face: &'a Face<'a>) -> Self {
        Self { face }
    }

    /// Get the underlying ttf-parser Face.
    pub fn face(&self) -> &Face<'a> {
        self.face
    }

    /// Get font-level metrics.
    pub fn metrics(&self) -> FontMetrics {
        let underline = self.face.underline_metrics().map(|m| LineMetrics {
            position: m.position,
            thickness: m.thickness,
        });

        let strikeout = self.face.strikeout_metrics().map(|m| LineMetrics {
            position: m.position,
            thickness: m.thickness,
        });

        FontMetrics {
            units_per_em: self.face.units_per_em(),
            ascender: self.face.ascender(),
            descender: self.face.descender(),
            line_gap: self.face.line_gap(),
            cap_height: self.face.capital_height(),
            x_height: self.face.x_height(),
            underline,
            strikeout,
        }
    }

    /// Get kerning between two glyphs.
    ///
    /// This checks both the `kern` table (simple kerning) and `GPOS` table
    /// (advanced OpenType kerning). The `kern` table is checked first.
    ///
    /// Returns `None` if no kerning data exists for this pair.
    pub fn kerning(&self, left: GlyphId, right: GlyphId) -> Option<i16> {
        // Try kern table first (simpler, faster)
        if let Some(value) = self.kern_table_kerning(left, right) {
            return Some(value);
        }

        // Fall back to GPOS
        self.gpos_kerning(left, right)
    }

    /// Get kerning between two characters.
    ///
    /// Returns `None` if either character is not in the font or no kerning exists.
    pub fn kerning_for_chars(&self, left: char, right: char) -> Option<i16> {
        let left_id = self.face.glyph_index(left)?;
        let right_id = self.face.glyph_index(right)?;
        self.kerning(left_id, right_id)
    }

    /// Get kerning from the `kern` table only.
    pub fn kern_table_kerning(&self, left: GlyphId, right: GlyphId) -> Option<i16> {
        let kern_table = self.face.tables().kern?;

        for subtable in kern_table.subtables {
            if !subtable.horizontal {
                continue;
            }
            if let Some(value) = subtable.glyphs_kerning(left, right) {
                return Some(value);
            }
        }

        None
    }

    /// Get kerning from the `GPOS` table only.
    ///
    /// This extracts simple pair adjustments from GPOS. More complex
    /// contextual kerning rules are not supported.
    ///
    /// Note: GPOS kerning requires iterating through lookup tables which
    /// can be complex. This implementation handles Format 1 and Format 2
    /// pair adjustment subtables.
    pub fn gpos_kerning(&self, left: GlyphId, right: GlyphId) -> Option<i16> {
        use ttf_parser::gpos::PositioningSubtable;

        let gpos = self.face.tables().gpos.as_ref()?;

        // Iterate through all lookups looking for pair adjustment (type 2)
        for lookup in gpos.lookups {
            for subtable in lookup.subtables.into_iter() {
                match subtable {
                    PositioningSubtable::Pair(pair_adj) => {
                        if let Some(value) = self.extract_gpos_pair_kerning(&pair_adj, left, right)
                        {
                            return Some(value);
                        }
                    }
                    _ => continue,
                }
            }
        }

        None
    }

    /// Extract kerning from a GPOS pair adjustment subtable.
    fn extract_gpos_pair_kerning(
        &self,
        pair_adj: &ttf_parser::gpos::PairAdjustment,
        left: GlyphId,
        right: GlyphId,
    ) -> Option<i16> {
        use ttf_parser::gpos::PairAdjustment;

        match pair_adj {
            PairAdjustment::Format1 { coverage, sets } => {
                // Format 1: Specific glyph pairs
                let left_idx = coverage.get(left)?;
                let pair_set = sets.get(left_idx)?;
                let (record1, _record2) = pair_set.get(right)?;
                // x_advance is the kerning adjustment
                Some(record1.x_advance)
            }
            PairAdjustment::Format2 {
                coverage,
                classes,
                matrix,
            } => {
                // Format 2: Class-based pairs
                coverage.get(left)?; // Check left glyph is covered
                let (class1_def, class2_def) = classes;
                let class1 = class1_def.get(left);
                let class2 = class2_def.get(right);
                let (record1, _record2) = matrix.get((class1, class2))?;
                Some(record1.x_advance)
            }
        }
    }

    /// Extract every pair in the font's `kern` table.
    ///
    /// **This is not all of the font's kerning.** It reads the `kern` table only,
    /// and a font can put all of its kerning in GPOS instead — most modern ones do,
    /// and for those this returns nothing at all. It also ignores the `kern`
    /// state-machine formats, which ttf-parser does not enumerate.
    ///
    /// Use [`kerning_pairs_for`](Self::kerning_pairs_for) for a complete answer over
    /// a set of glyphs, or [`kerning`](Self::kerning) for one pair.
    pub fn kerning_pairs(&self) -> Vec<KerningPair> {
        let mut pairs = Vec::new();

        if let Some(kern_table) = self.face.tables().kern {
            for subtable in kern_table.subtables {
                if !subtable.horizontal {
                    continue;
                }
                self.extract_kern_table_pairs(&subtable, &mut pairs);
            }
        }

        pairs
    }

    /// Extract kerning pairs for a specific set of glyphs.
    ///
    /// Only returns pairs where both glyphs are in the provided set, sorted by
    /// glyph id. Equivalent to calling [`kerning`](Self::kerning) for every
    /// combination and keeping the non-zero answers, but without asking about
    /// combinations no table mentions.
    ///
    /// The two glyphs of a pair are looked up together, so a pair is returned
    /// once even if `glyph_ids` repeats a glyph.
    pub fn kerning_pairs_for(&self, glyph_ids: &[GlyphId]) -> Vec<KerningPair> {
        // Which pairs could carry a non-zero adjustment? A pair only reaches the
        // output if some subtable gives it a non-zero value, so enumerating those
        // is enough -- and then `kerning` decides each one, which keeps the
        // precedence between `kern` and GPOS, and between one subtable and the
        // next, in exactly one place.
        let Some(candidates) = self.kerning_candidates(glyph_ids) else {
            // A table shape we cannot enumerate. Fall back to asking about every
            // combination, which is what this did for every font before.
            return self.kerning_pairs_by_query(glyph_ids);
        };

        let candidates: Vec<(GlyphId, GlyphId)> = candidates.into_iter().collect();
        let resolve = |&(left, right): &(GlyphId, GlyphId)| -> Option<KerningPair> {
            let value = self.kerning(left, right)?;
            (value != 0).then(|| KerningPair::new(left.0, right.0, value))
        };

        // Deciding a candidate means walking the lookups again, so for a font with
        // many pairs this is the expensive half; the candidates are independent.
        #[cfg(feature = "rayon")]
        let mut pairs: Vec<KerningPair> = {
            use rayon::prelude::*;
            candidates.par_iter().filter_map(resolve).collect()
        };
        #[cfg(not(feature = "rayon"))]
        let mut pairs: Vec<KerningPair> = candidates.iter().filter_map(resolve).collect();

        // Candidates come out of a hash set, so sort for a stable result.
        pairs.sort_unstable_by_key(|p| (p.left, p.right));
        pairs
    }

    /// The unconditional O(n²) scan, kept for fonts whose tables cannot be walked.
    fn kerning_pairs_by_query(&self, glyph_ids: &[GlyphId]) -> Vec<KerningPair> {
        let mut unique: Vec<GlyphId> = glyph_ids.to_vec();
        unique.sort_unstable();
        unique.dedup();

        let mut pairs = Vec::new();
        for &left in &unique {
            for &right in &unique {
                if let Some(value) = self.kerning(left, right) {
                    if value != 0 {
                        pairs.push(KerningPair::new(left.0, right.0, value));
                    }
                }
            }
        }
        pairs
    }

    /// Collect every pair among `glyph_ids` that some subtable gives a non-zero
    /// adjustment, without deciding which subtable wins.
    ///
    /// Returns `None` if any table cannot be enumerated, in which case the caller
    /// has to fall back to querying pairs one at a time.
    fn kerning_candidates(
        &self,
        glyph_ids: &[GlyphId],
    ) -> Option<std::collections::HashSet<(GlyphId, GlyphId)>> {
        use ttf_parser::gpos::PositioningSubtable;
        use ttf_parser::kern::Format;

        let mut unique: Vec<GlyphId> = glyph_ids.to_vec();
        unique.sort_unstable();
        unique.dedup();
        let wanted: std::collections::HashSet<GlyphId> = unique.iter().copied().collect();

        let mut candidates = std::collections::HashSet::new();

        if let Some(kern_table) = self.face.tables().kern {
            for subtable in kern_table.subtables {
                if !subtable.horizontal {
                    continue;
                }
                // Format 0 is a flat list of pairs. The state-machine formats are
                // not enumerable through ttf-parser, so give up on the fast path
                // rather than quietly returning fewer pairs than a query would.
                let Format::Format0(format0) = subtable.format else {
                    return None;
                };
                for pair in format0.pairs {
                    if pair.value != 0
                        && wanted.contains(&pair.left())
                        && wanted.contains(&pair.right())
                    {
                        candidates.insert((pair.left(), pair.right()));
                    }
                }
            }
        }

        if let Some(gpos) = self.face.tables().gpos.as_ref() {
            for lookup in gpos.lookups {
                for subtable in lookup.subtables.into_iter() {
                    if let PositioningSubtable::Pair(pair_adj) = subtable {
                        Self::collect_pair_candidates(&pair_adj, &unique, &mut candidates);
                    }
                }
            }
        }

        Some(candidates)
    }

    /// Add every non-zero pair one GPOS pair adjustment subtable defines over
    /// `glyphs` to `candidates`.
    fn collect_pair_candidates(
        pair_adj: &ttf_parser::gpos::PairAdjustment,
        glyphs: &[GlyphId],
        candidates: &mut std::collections::HashSet<(GlyphId, GlyphId)>,
    ) {
        use ttf_parser::gpos::PairAdjustment;

        match pair_adj {
            PairAdjustment::Format1 { coverage, sets } => {
                // Specific pairs, held in a per-left-glyph set that ttf-parser only
                // exposes by lookup. Probing is still far cheaper than a query per
                // pair: it skips uncovered left glyphs, and searches one small set
                // rather than every lookup in the font.
                for &left in glyphs {
                    let Some(index) = coverage.get(left) else {
                        continue;
                    };
                    let Some(set) = sets.get(index) else {
                        continue;
                    };
                    for &right in glyphs {
                        if let Some((record, _)) = set.get(right) {
                            if record.x_advance != 0 {
                                candidates.insert((left, right));
                            }
                        }
                    }
                }
            }
            PairAdjustment::Format2 {
                coverage,
                classes,
                matrix,
            } => {
                // Class-based pairs: the value depends only on the two glyphs'
                // classes, so grouping the glyphs by class turns a query per pair
                // into one per matrix cell. This is the case that makes a large
                // charset tractable -- classes number in the hundreds where glyphs
                // number in the thousands.
                let (class1_def, class2_def) = classes;

                let mut lefts: BTreeMap<u16, Vec<GlyphId>> = BTreeMap::new();
                for &glyph in glyphs {
                    if coverage.get(glyph).is_some() {
                        lefts.entry(class1_def.get(glyph)).or_default().push(glyph);
                    }
                }

                let mut rights: BTreeMap<u16, Vec<GlyphId>> = BTreeMap::new();
                for &glyph in glyphs {
                    rights.entry(class2_def.get(glyph)).or_default().push(glyph);
                }

                for (&class1, left_glyphs) in &lefts {
                    for (&class2, right_glyphs) in &rights {
                        let Some((record, _)) = matrix.get((class1, class2)) else {
                            continue;
                        };
                        if record.x_advance == 0 {
                            continue;
                        }
                        for &left in left_glyphs {
                            for &right in right_glyphs {
                                candidates.insert((left, right));
                            }
                        }
                    }
                }
            }
        }
    }

    /// Extract pairs from a kern subtable.
    fn extract_kern_table_pairs(
        &self,
        subtable: &ttf_parser::kern::Subtable,
        pairs: &mut Vec<KerningPair>,
    ) {
        use ttf_parser::kern::Format;

        // Only Format0 is supported; Format 2 and 3 are less common
        // state machine kerning formats that we skip
        if let Format::Format0(format0) = subtable.format {
            for pair in format0.pairs {
                if pair.value != 0 {
                    pairs.push(KerningPair::new(pair.left().0, pair.right().0, pair.value));
                }
            }
        }
    }
}

// FontSource implementation for ttf-parser

use crate::font::FontSource;
use crate::math::Rect;

/// A ttf-parser font wrapped to implement [`FontSource`].
///
/// This provides a unified interface for atlas generation that works
/// with any font parsing backend.
///
/// # Example
///
/// ```ignore
/// use fontdf::font::FontSource;
/// use fontdf::ttf_parser_bridge::TtfFontSource;
/// use ttf_parser::Face;
///
/// let data = std::fs::read("font.ttf")?;
/// let face = Face::parse(&data, 0)?;
/// let source = TtfFontSource::new(&face);
///
/// let metrics = source.metrics();
/// let advance = source.advance(source.glyph_id('A').unwrap());
/// ```
#[derive(Debug, Clone, Copy)]
pub struct TtfFontSource<'a> {
    face: &'a Face<'a>,
}

impl<'a> TtfFontSource<'a> {
    /// Create a new font source from a ttf-parser Face.
    pub fn new(face: &'a Face<'a>) -> Self {
        Self { face }
    }

    /// Get the underlying ttf-parser Face.
    pub fn face(&self) -> &Face<'a> {
        self.face
    }
}

impl<'a> FontSource for TtfFontSource<'a> {
    fn metrics(&self) -> FontMetrics {
        FontFace::new(self.face).metrics()
    }

    fn units_per_em(&self) -> u16 {
        self.face.units_per_em()
    }

    fn glyph_id(&self, c: char) -> Option<u16> {
        self.face.glyph_index(c).map(|g| g.0)
    }

    fn glyph_count(&self) -> u16 {
        self.face.number_of_glyphs()
    }

    /// Walks the Unicode `cmap` subtables.
    ///
    /// Each codepoint a subtable covers is resolved back through
    /// [`glyph_id`](Self::glyph_id) rather than through the subtable that
    /// produced it, so the labels agree with what the rest of the pipeline would
    /// have looked up: `Face::glyph_index` picks one preferred subtable, and two
    /// subtables may disagree about a codepoint.
    fn cmap_entries(&self) -> Vec<(u32, u16)> {
        let Some(cmap) = self.face.tables().cmap else {
            return Vec::new();
        };

        let mut codepoints: Vec<u32> = Vec::new();
        for subtable in cmap.subtables.into_iter().filter(Subtable::is_unicode) {
            subtable.codepoints(|code_point| codepoints.push(code_point));
        }
        codepoints.sort_unstable();
        codepoints.dedup();

        codepoints
            .into_iter()
            .filter_map(|code_point| {
                let c = char::from_u32(code_point)?;
                Some((code_point, self.face.glyph_index(c)?.0))
            })
            .collect()
    }

    fn advance(&self, glyph_id: u16) -> Option<u16> {
        self.face.glyph_hor_advance(GlyphId(glyph_id))
    }

    fn bounds(&self, glyph_id: u16) -> Option<Rect> {
        let bbox = self.face.glyph_bounding_box(GlyphId(glyph_id))?;
        Some(Rect::new(
            Point2::new(bbox.x_min as f32, bbox.y_min as f32),
            Point2::new(bbox.x_max as f32, bbox.y_max as f32),
        ))
    }

    fn outline(&self, glyph_id: u16) -> Option<Shape> {
        TtfShape::from_glyph(self.face, GlyphId(glyph_id)).map(|s| s.into_shape())
    }

    fn kerning(&self, left: u16, right: u16) -> Option<i16> {
        FontFace::new(self.face).kerning(GlyphId(left), GlyphId(right))
    }

    /// Walks the `kern` and GPOS pair tables instead of asking about every
    /// combination, which is what makes kerning tractable for a large charset.
    fn kerning_pairs(&self, glyphs: &[u16]) -> Vec<KerningPair> {
        let ids: Vec<GlyphId> = glyphs.iter().copied().map(GlyphId).collect();
        FontFace::new(self.face).kerning_pairs_for(&ids)
    }
}

#[cfg(test)]
mod tests {
    // Unit tests for FontFace require font files
    // See tests/integration.rs for tests with real fonts
}

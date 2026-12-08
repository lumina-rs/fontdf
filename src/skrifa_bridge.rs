//! Integration with the [`skrifa`] crate for pure-Rust OpenType/TrueType font parsing.
//!
//! This module bridges `skrifa`'s font loading, metrics, outline extraction, and
//! kerning tables (`kern` and `GPOS`) to `fontdf`'s shape and atlas pipelines.
//!
//! # Example
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! use fontdf::{MsdfGenerator, MsdfConfig, skrifa_bridge::SkrifaShape};
//! use skrifa::{FontRef, MetadataProvider};
//!
//! let font_data = std::fs::read("font.ttf")?;
//! let font = FontRef::new(&font_data)?;
//!
//! let glyph_id = font.charmap().map('A').ok_or("glyph not found")?;
//! let shape = SkrifaShape::from_glyph(&font, glyph_id).ok_or("no outline")?;
//! let mut shape = shape.into_shape();
//!
//! let generator = MsdfGenerator::new();
//! let config = MsdfConfig::new(48, 48);
//! let result = generator.generate(&mut shape, &config);
//!
//! let _bitmap = result.bitmap;
//! let _origin_x = result.translate_x;
//! # Ok(())
//! # }
//! ```

use std::collections::{BTreeMap, HashSet};
use std::fmt;

use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider;
use skrifa::raw::tables::gpos::{PairPos, PositionSubtables, ValueContext};
use skrifa::raw::tables::kern::SubtableKind;
use skrifa::{FontRef, GlyphId, MetadataProvider};

use crate::font::FontSource;
use crate::math::segment::{CubicSegment, LineSegment, QuadraticSegment};
use crate::math::{Contour, EdgeSegment, Point2, Rect, Shape};
use crate::metrics::{FontMetrics, KerningPair, LineMetrics};

/// Round an f32 font-unit measurement into an `i16`, clamping to `i16` bounds.
#[allow(clippy::cast_possible_truncation)]
fn to_i16_font_units(value: f32) -> i16 {
    value
        .round()
        .clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16
}

/// Round a non-negative f32 font-unit measurement into a `u16`, clamping to `u16` bounds.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn to_u16_font_units(value: f32) -> u16 {
    value.round().clamp(0.0, f32::from(u16::MAX)) as u16
}

/// A shape extracted from a `skrifa` font glyph.
///
/// This type implements conversion to `fontdf`'s [`Shape`] type for MSDF generation.
#[derive(Debug, Clone)]
pub struct SkrifaShape {
    /// The extracted contours (in font units, Y-up)
    contours: Vec<Contour>,
    /// Units per em of the source font
    units_per_em: u16,
    /// The glyph's advance width (in font units)
    advance_width: u16,
}

impl SkrifaShape {
    /// Extract a glyph shape from a `skrifa` font reference.
    ///
    /// Returns `None` if the glyph has no outline (e.g., space character).
    pub fn from_glyph(font: &FontRef, glyph_id: GlyphId) -> Option<Self> {
        let outline_glyph = font.outline_glyphs().get(glyph_id)?;
        let mut builder = ContourBuilder::new();
        let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::default());
        outline_glyph.draw(settings, &mut builder).ok()?;

        let contours = builder.finish();
        if contours.is_empty() {
            return None;
        }

        let metrics = font.metrics(Size::unscaled(), LocationRef::default());
        let units_per_em = metrics.units_per_em;
        let advance_width = font
            .glyph_metrics(Size::unscaled(), LocationRef::default())
            .advance_width(glyph_id)
            .map(to_u16_font_units)
            .unwrap_or(0);

        Some(Self {
            contours,
            units_per_em,
            advance_width,
        })
    }

    /// Extract a glyph shape by character.
    ///
    /// Returns `None` if the character is not in the font or has no outline.
    pub fn from_char(font: &FontRef, c: char) -> Option<Self> {
        let glyph_id = font.charmap().map(c)?;
        Self::from_glyph(font, glyph_id)
    }

    /// Get the units per em of the source font.
    pub fn units_per_em(&self) -> u16 {
        self.units_per_em
    }

    /// Get the advance width of the glyph (in font units).
    pub fn advance_width(&self) -> u16 {
        self.advance_width
    }

    /// Get the advance width scaled to a specific pixel size.
    ///
    /// Returns `0.0` if `units_per_em` is zero.
    pub fn advance_width_scaled(&self, size: f32) -> f32 {
        if self.units_per_em == 0 {
            return 0.0;
        }
        (self.advance_width as f32 / self.units_per_em as f32) * size
    }

    /// Convert to a `fontdf` [`Shape`] in font units.
    ///
    /// Use [`into_shape_scaled`](Self::into_shape_scaled) if you need a specific pixel size.
    pub fn into_shape(self) -> Shape {
        let mut shape = Shape::new();
        for contour in self.contours {
            shape.add_contour(contour);
        }
        shape
    }

    /// Convert to a `fontdf` [`Shape`] scaled to a specific pixel size.
    pub fn into_shape_scaled(self, size: f32) -> Shape {
        let scale = if self.units_per_em == 0 {
            0.0
        } else {
            size / self.units_per_em as f32
        };
        let mut shape = Shape::new();

        for contour in self.contours {
            let mut scaled_contour = Contour::new();
            for edge in contour.edges {
                scaled_contour.add_edge(scale_edge(&edge, scale));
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

impl From<SkrifaShape> for Shape {
    fn from(shape: SkrifaShape) -> Self {
        shape.into_shape()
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

/// Pen implementing `skrifa`'s [`OutlinePen`] trait.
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
        if !self.current_contour.is_empty() {
            self.contours.push(self.current_contour);
        }
        self.contours
    }
}

impl OutlinePen for ContourBuilder {
    fn move_to(&mut self, x: f32, y: f32) {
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

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let control = Point2::new(cx0, cy0);
        let end = Point2::new(x, y);
        self.current_contour
            .add_edge(EdgeSegment::Quadratic(QuadraticSegment::new(
                self.current_point,
                control,
                end,
            )));
        self.current_point = end;
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let control1 = Point2::new(cx0, cy0);
        let control2 = Point2::new(cx1, cy1);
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
pub fn extract_ascii_shapes(font: &FontRef) -> Vec<(char, GlyphId, SkrifaShape)> {
    let charmap = font.charmap();
    let mut shapes = Vec::new();

    for c in ' '..='~' {
        if let Some(glyph_id) = charmap.map(c) {
            if let Some(shape) = SkrifaShape::from_glyph(font, glyph_id) {
                shapes.push((c, glyph_id, shape));
            }
        }
    }

    shapes
}

/// Metrics for a single glyph in font units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlyphMetrics {
    /// Glyph ID
    pub glyph_id: GlyphId,
    /// Advance width in font units
    pub advance_width: u16,
    /// Left side bearing in font units
    pub left_side_bearing: i16,
    /// Bounding box in font units (if the glyph has an outline)
    pub bounds: Option<Rect>,
}

/// Get metrics for a glyph.
pub fn get_glyph_metrics(font: &FontRef, glyph_id: GlyphId) -> Option<GlyphMetrics> {
    let gm = font.glyph_metrics(Size::unscaled(), LocationRef::default());
    let advance_width = to_u16_font_units(gm.advance_width(glyph_id)?);
    let left_side_bearing = gm
        .left_side_bearing(glyph_id)
        .map(to_i16_font_units)
        .unwrap_or(0);
    let bounds = gm.bounds(glyph_id).and_then(|b| {
        let rect = Rect::new(Point2::new(b.x_min, b.y_min), Point2::new(b.x_max, b.y_max));
        (!rect.is_empty()).then_some(rect)
    });

    Some(GlyphMetrics {
        glyph_id,
        advance_width,
        left_side_bearing,
        bounds,
    })
}

/// A wrapper around `skrifa`'s [`FontRef`] providing font-level metrics and kerning.
///
/// # Example
///
/// ```no_run
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// use fontdf::skrifa_bridge::FontFace;
/// use skrifa::FontRef;
///
/// let font_data = std::fs::read("font.ttf")?;
/// let font = FontRef::new(&font_data)?;
/// let font_face = FontFace::new(&font);
///
/// let metrics = font_face.metrics();
/// println!("Ascender: {}", metrics.ascender);
///
/// if let Some(kern) = font_face.kerning_for_chars('A', 'V') {
///     println!("AV kerning: {}", kern);
/// }
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Copy)]
pub struct FontFace<'a> {
    font: &'a FontRef<'a>,
}

impl fmt::Debug for FontFace<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let metrics = self.font.metrics(Size::unscaled(), LocationRef::default());
        f.debug_struct("FontFace")
            .field("units_per_em", &metrics.units_per_em)
            .field("glyph_count", &metrics.glyph_count)
            .finish()
    }
}

impl<'a> FontFace<'a> {
    /// Create a new `FontFace` wrapper.
    pub fn new(font: &'a FontRef<'a>) -> Self {
        Self { font }
    }

    /// Get the underlying `skrifa` [`FontRef`].
    pub fn font(&self) -> &FontRef<'a> {
        self.font
    }

    /// Get font-level metrics.
    pub fn metrics(&self) -> FontMetrics {
        let m = self.font.metrics(Size::unscaled(), LocationRef::default());

        let underline = m.underline.map(|u| LineMetrics {
            position: to_i16_font_units(u.offset),
            thickness: to_i16_font_units(u.thickness),
        });
        let strikeout = m.strikeout.map(|s| LineMetrics {
            position: to_i16_font_units(s.offset),
            thickness: to_i16_font_units(s.thickness),
        });

        FontMetrics {
            units_per_em: m.units_per_em,
            ascender: to_i16_font_units(m.ascent),
            descender: to_i16_font_units(m.descent),
            line_gap: to_i16_font_units(m.leading),
            cap_height: m.cap_height.map(to_i16_font_units),
            x_height: m.x_height.map(to_i16_font_units),
            underline,
            strikeout,
        }
    }

    /// Get kerning between two glyphs.
    ///
    /// Checks both the `kern` table (simple kerning) and `GPOS` table (OpenType
    /// pair adjustments). The `kern` table is checked first.
    ///
    /// Returns `None` if no kerning data exists for this pair.
    pub fn kerning(&self, left: GlyphId, right: GlyphId) -> Option<i16> {
        if let Some(value) = self.kern_table_kerning(left, right) {
            return Some(value);
        }
        self.gpos_kerning(left, right)
    }

    /// Get kerning between two characters.
    ///
    /// Returns `None` if either character is not in the font or no kerning exists.
    pub fn kerning_for_chars(&self, left: char, right: char) -> Option<i16> {
        let charmap = self.font.charmap();
        let left_id = charmap.map(left)?;
        let right_id = charmap.map(right)?;
        self.kerning(left_id, right_id)
    }

    /// Get kerning from the `kern` table only.
    pub fn kern_table_kerning(&self, left: GlyphId, right: GlyphId) -> Option<i16> {
        let kern = self.font.kern().ok()?;

        for subtable in kern.subtables().flatten() {
            if !subtable.is_horizontal() {
                continue;
            }
            let Ok(kind) = subtable.kind() else {
                continue;
            };
            let value = match kind {
                SubtableKind::Format0(st) => st.kerning(left, right),
                SubtableKind::Format2(st) => st.kerning(left, right),
                SubtableKind::Format3(st) => st.kerning(left, right),
                SubtableKind::Format1(_) => None,
            };
            if let Some(v) = value {
                return Some(i16::try_from(v).unwrap_or(if v < 0 { i16::MIN } else { i16::MAX }));
            }
        }

        None
    }

    /// Get kerning from the `GPOS` table only.
    ///
    /// Handles Format 1 (specific glyph pairs) and Format 2 (class-based pairs)
    /// pair adjustment subtables, including Extension lookups (type 9).
    pub fn gpos_kerning(&self, left: GlyphId, right: GlyphId) -> Option<i16> {
        let gpos = self.font.gpos().ok()?;
        let lookup_list = gpos.lookup_list().ok()?;
        let context = ValueContext::default();

        for lookup in lookup_list.lookups().iter().flatten() {
            let Ok(PositionSubtables::Pair(subtables)) = lookup.subtables() else {
                continue;
            };
            for subtable in subtables.iter().flatten() {
                if let Some(value) =
                    Self::extract_gpos_pair_kerning(&subtable, left, right, &context)
                {
                    return Some(value);
                }
            }
        }

        None
    }

    /// Extract kerning from a single GPOS pair adjustment subtable.
    fn extract_gpos_pair_kerning(
        pair_pos: &PairPos<'_>,
        left: GlyphId,
        right: GlyphId,
        context: &ValueContext<'_>,
    ) -> Option<i16> {
        match pair_pos {
            PairPos::Format1(subtable) => {
                let coverage = subtable.coverage().ok()?;
                let left_idx = coverage.get(left)?;
                let pair_set = subtable.pair_sets().get(usize::from(left_idx)).ok()?;
                for record in pair_set.pair_value_records().iter().flatten() {
                    if GlyphId::from(record.second_glyph()) == right {
                        return Some(record.value_record1().x_advance().unwrap_or(0));
                    }
                }
                None
            }
            PairPos::Format2(subtable) => {
                let coverage = subtable.coverage().ok()?;
                coverage.get(left)?;
                let class1 = subtable.class_def1().ok()?.get(left);
                let class2 = subtable.class_def2().ok()?.get(right);
                let [val1, _val2] = subtable.values(class1, class2, context).ok()?;
                Some(val1.x_advance)
            }
        }
    }

    /// Extract every pair in the font's `kern` table (Format 0 subtables only).
    ///
    /// **This is not all of the font's kerning.** Most modern fonts store kerning
    /// in `GPOS` rather than `kern`. Use [`kerning_pairs_for`](Self::kerning_pairs_for)
    /// for complete `kern` + `GPOS` extraction over a glyph set.
    pub fn kerning_pairs(&self) -> Vec<KerningPair> {
        let mut pairs = Vec::new();

        if let Ok(kern) = self.font.kern() {
            for subtable in kern.subtables().flatten() {
                if !subtable.is_horizontal() {
                    continue;
                }
                if let Ok(SubtableKind::Format0(st)) = subtable.kind() {
                    for pair in st.pairs() {
                        let value = pair.value();
                        if value != 0 {
                            pairs.push(KerningPair::new(
                                pair.left().to_u16(),
                                pair.right().to_u16(),
                                value,
                            ));
                        }
                    }
                }
            }
        }

        pairs
    }

    /// Extract kerning pairs for a specific set of glyphs.
    ///
    /// Only returns pairs where both glyphs are in `glyph_ids`, sorted by
    /// `(left, right)`. Equivalent to calling [`kerning`](Self::kerning) for
    /// every combination and keeping non-zero answers, without querying pairs
    /// no table mentions.
    pub fn kerning_pairs_for(&self, glyph_ids: &[GlyphId]) -> Vec<KerningPair> {
        // Enumerate candidate pairs that some subtable gives a non-zero value,
        // then re-decide each candidate through `kerning` so precedence across
        // `kern` and GPOS subtables (including an earlier zero suppressing a
        // later non-zero) stays in one place.
        let Some(candidates) = self.kerning_candidates(glyph_ids) else {
            return self.kerning_pairs_by_query(glyph_ids);
        };

        let candidates: Vec<(GlyphId, GlyphId)> = candidates.into_iter().collect();
        let resolve = |&(left, right): &(GlyphId, GlyphId)| -> Option<KerningPair> {
            let value = self.kerning(left, right)?;
            if value == 0 {
                return None;
            }
            let l = u16::try_from(left.to_u32()).ok()?;
            let r = u16::try_from(right.to_u32()).ok()?;
            Some(KerningPair::new(l, r, value))
        };

        #[cfg(feature = "rayon")]
        let mut pairs: Vec<KerningPair> = {
            use rayon::prelude::*;
            candidates.par_iter().filter_map(resolve).collect()
        };
        #[cfg(not(feature = "rayon"))]
        let mut pairs: Vec<KerningPair> = candidates.iter().filter_map(resolve).collect();

        pairs.sort_unstable_by_key(|p| (p.left, p.right));
        pairs
    }

    /// Unconditional O(n²) fallback for fonts with non-enumerable `kern` formats.
    fn kerning_pairs_by_query(&self, glyph_ids: &[GlyphId]) -> Vec<KerningPair> {
        let mut unique: Vec<GlyphId> = glyph_ids.to_vec();
        unique.sort_unstable();
        unique.dedup();

        let mut pairs = Vec::new();
        for &left in &unique {
            let Ok(l) = u16::try_from(left.to_u32()) else {
                continue;
            };
            for &right in &unique {
                let Ok(r) = u16::try_from(right.to_u32()) else {
                    continue;
                };
                if let Some(value) = self.kerning(left, right) {
                    if value != 0 {
                        pairs.push(KerningPair::new(l, r, value));
                    }
                }
            }
        }
        pairs
    }

    /// Collect every pair among `glyph_ids` that some subtable gives a non-zero
    /// adjustment, without deciding which subtable wins.
    ///
    /// Returns `None` if a `kern` subtable cannot be enumerated cleanly.
    fn kerning_candidates(&self, glyph_ids: &[GlyphId]) -> Option<HashSet<(GlyphId, GlyphId)>> {
        let mut unique: Vec<GlyphId> = glyph_ids.to_vec();
        unique.sort_unstable();
        unique.dedup();
        let wanted: HashSet<GlyphId> = unique.iter().copied().collect();

        let mut candidates = HashSet::new();

        if let Ok(kern) = self.font.kern() {
            for subtable in kern.subtables().flatten() {
                if !subtable.is_horizontal() {
                    continue;
                }
                let Ok(kind) = subtable.kind() else {
                    continue;
                };
                let SubtableKind::Format0(st) = kind else {
                    return None;
                };
                for pair in st.pairs() {
                    let left = GlyphId::from(pair.left());
                    let right = GlyphId::from(pair.right());
                    if pair.value() != 0 && wanted.contains(&left) && wanted.contains(&right) {
                        candidates.insert((left, right));
                    }
                }
            }
        }

        if let Ok(gpos) = self.font.gpos() {
            if let Ok(lookup_list) = gpos.lookup_list() {
                let context = ValueContext::default();
                for lookup in lookup_list.lookups().iter().flatten() {
                    let Ok(PositionSubtables::Pair(subtables)) = lookup.subtables() else {
                        continue;
                    };
                    for subtable in subtables.iter().flatten() {
                        Self::collect_pair_candidates(
                            &subtable,
                            &unique,
                            &wanted,
                            &context,
                            &mut candidates,
                        );
                    }
                }
            }
        }

        Some(candidates)
    }

    /// Add every non-zero pair from one GPOS pair adjustment subtable over
    /// `glyphs` into `candidates`.
    fn collect_pair_candidates(
        pair_pos: &PairPos<'_>,
        glyphs: &[GlyphId],
        wanted: &HashSet<GlyphId>,
        context: &ValueContext<'_>,
        candidates: &mut HashSet<(GlyphId, GlyphId)>,
    ) {
        match pair_pos {
            PairPos::Format1(subtable) => {
                let Ok(coverage) = subtable.coverage() else {
                    return;
                };
                let pair_sets = subtable.pair_sets();
                for &left in glyphs {
                    let Some(index) = coverage.get(left) else {
                        continue;
                    };
                    let Ok(pair_set) = pair_sets.get(usize::from(index)) else {
                        continue;
                    };
                    for record in pair_set.pair_value_records().iter().flatten() {
                        let right = GlyphId::from(record.second_glyph());
                        if wanted.contains(&right)
                            && record.value_record1().x_advance().unwrap_or(0) != 0
                        {
                            candidates.insert((left, right));
                        }
                    }
                }
            }
            PairPos::Format2(subtable) => {
                let (Ok(coverage), Ok(class_def1), Ok(class_def2)) = (
                    subtable.coverage(),
                    subtable.class_def1(),
                    subtable.class_def2(),
                ) else {
                    return;
                };

                let mut lefts: BTreeMap<u16, Vec<GlyphId>> = BTreeMap::new();
                for &glyph in glyphs {
                    if coverage.get(glyph).is_some() {
                        lefts.entry(class_def1.get(glyph)).or_default().push(glyph);
                    }
                }

                let mut rights: BTreeMap<u16, Vec<GlyphId>> = BTreeMap::new();
                for &glyph in glyphs {
                    rights.entry(class_def2.get(glyph)).or_default().push(glyph);
                }

                for (&class1, left_glyphs) in &lefts {
                    for (&class2, right_glyphs) in &rights {
                        let Ok([val1, _]) = subtable.values(class1, class2, context) else {
                            continue;
                        };
                        if val1.x_advance == 0 {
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
}

/// A `skrifa` font wrapped to implement [`FontSource`].
///
/// # Example
///
/// ```no_run
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// use fontdf::font::FontSource;
/// use fontdf::skrifa_bridge::SkrifaFontSource;
/// use skrifa::FontRef;
///
/// let data = std::fs::read("font.ttf")?;
/// let font = FontRef::new(&data)?;
/// let source = SkrifaFontSource::new(&font);
///
/// let _metrics = source.metrics();
/// let _advance = source.glyph_id('A').and_then(|id| source.advance(id));
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Copy)]
pub struct SkrifaFontSource<'a> {
    font: &'a FontRef<'a>,
}

impl fmt::Debug for SkrifaFontSource<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let metrics = self.font.metrics(Size::unscaled(), LocationRef::default());
        f.debug_struct("SkrifaFontSource")
            .field("units_per_em", &metrics.units_per_em)
            .field("glyph_count", &metrics.glyph_count)
            .finish()
    }
}

impl<'a> SkrifaFontSource<'a> {
    /// Create a new font source from a `skrifa` [`FontRef`].
    pub fn new(font: &'a FontRef<'a>) -> Self {
        Self { font }
    }

    /// Get the underlying `skrifa` [`FontRef`].
    pub fn font(&self) -> &FontRef<'a> {
        self.font
    }
}

impl FontSource for SkrifaFontSource<'_> {
    fn metrics(&self) -> FontMetrics {
        FontFace::new(self.font).metrics()
    }

    fn units_per_em(&self) -> u16 {
        self.font
            .metrics(Size::unscaled(), LocationRef::default())
            .units_per_em
    }

    fn glyph_id(&self, c: char) -> Option<u16> {
        let gid = self.font.charmap().map(c)?;
        u16::try_from(gid.to_u32()).ok()
    }

    fn glyph_count(&self) -> u16 {
        self.font
            .metrics(Size::unscaled(), LocationRef::default())
            .glyph_count
    }

    /// Walks the selected Unicode `cmap` subtable, resolving each codepoint back
    /// through [`glyph_id`](Self::glyph_id) so labels agree with pipeline lookups.
    fn cmap_entries(&self) -> Vec<(u32, u16)> {
        let charmap = self.font.charmap();
        let mut entries: Vec<(u32, u16)> = charmap
            .mappings()
            .filter_map(|(codepoint, _)| {
                let c = char::from_u32(codepoint)?;
                Some((codepoint, self.glyph_id(c)?))
            })
            .collect();
        entries.sort_unstable_by_key(|&(cp, _)| cp);
        entries.dedup_by_key(|&mut (cp, _)| cp);
        entries
    }

    fn advance(&self, glyph_id: u16) -> Option<u16> {
        let adv = self
            .font
            .glyph_metrics(Size::unscaled(), LocationRef::default())
            .advance_width(GlyphId::from(glyph_id))?;
        Some(to_u16_font_units(adv))
    }

    fn bounds(&self, glyph_id: u16) -> Option<Rect> {
        let b = self
            .font
            .glyph_metrics(Size::unscaled(), LocationRef::default())
            .bounds(GlyphId::from(glyph_id))?;
        let rect = Rect::new(Point2::new(b.x_min, b.y_min), Point2::new(b.x_max, b.y_max));
        (!rect.is_empty()).then_some(rect)
    }

    fn outline(&self, glyph_id: u16) -> Option<Shape> {
        SkrifaShape::from_glyph(self.font, GlyphId::from(glyph_id)).map(SkrifaShape::into_shape)
    }

    fn kerning(&self, left: u16, right: u16) -> Option<i16> {
        FontFace::new(self.font).kerning(GlyphId::from(left), GlyphId::from(right))
    }

    fn kerning_pairs(&self, glyphs: &[u16]) -> Vec<KerningPair> {
        let ids: Vec<GlyphId> = glyphs.iter().copied().map(GlyphId::from).collect();
        FontFace::new(self.font).kerning_pairs_for(&ids)
    }
}

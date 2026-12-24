//! Accidentals and key signatures, detected before the noteheads: the strokes of a sharp look like short stems,
//! and the gap between a sign and its note can look like the hole of a head.
//!
//! See [`crate::shapes`] for the comparison.

use crate::barlines::Barline;
use crate::glyphs;
use crate::heads::NoteHead;
use crate::shapes::{self, Match, Shapes, Symbol};
use crate::symbols::CleanStaff;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccidentalKind {
    Flat,
    Natural,
    Sharp,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Accidental {
    /// Index of the staff.
    pub staff: usize,
    /// Half staff spacings above the middle line.
    pub step: i32,
    pub kind: AccidentalKind,
    /// Center on the page, with `y` at the height of the pitch.
    pub x: f32,
    pub y: f32,
    pub half_width: f32,
    /// Extent above and below `y`.
    pub above: f32,
    pub below: f32,
    /// Box (x0, y0, x1, y1) in the straightened staff.
    pub(crate) view: [f32; 4],
    /// Quality of the match, 0..1.
    pub score: f32,
    /// Set by hand, see [`crate::corrections`].
    pub manual: bool,
}

impl Accidental {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        (x - self.x).abs() <= self.half_width && (self.y - self.above..=self.y + self.below).contains(&y)
    }
}

/// Accidentals of all staves, sorted by staff and from left to right.
pub fn detect_accidentals(staves: &[CleanStaff], barlines: &[Barline]) -> Vec<Accidental> {
    let mut all: Vec<Accidental> = Vec::new();
    let shapes = shapes();
    for (i, staff) in staves.iter().enumerate() {
        let bars: Vec<Barline> = barlines.iter().filter(|b| b.staff == i).copied().collect();
        all.extend(on_staff(staff, &shapes, i, &bars));
    }
    // Signs between two staves show up in both views; the closer staff wins.
    all.sort_by_key(|a| a.step.abs());
    let mut kept: Vec<Accidental> = Vec::new();
    for a in all {
        let same = |k: &Accidental| k.staff != a.staff && (k.contains(a.x, a.y) || a.contains(k.x, k.y));
        if !kept.iter().any(same) {
            kept.push(a);
        }
    }
    kept.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.x.total_cmp(&b.x)));
    kept
}

/// Sets the accidentals of the heads and returns the signs that belong to a note, without those of the key
/// signature. The others are letters of the lyrics, dots and the like, unless they were set by hand.
pub fn assign_accidentals(heads: &mut [NoteHead], signs: Vec<Accidental>, staves: &[CleanStaff]) -> Vec<Accidental> {
    signs
        .into_iter()
        .filter(|a| {
            let s = staves[a.staff].staff.spacing_at(a.x);
            // Signs of a chord can be staggered further to the left.
            let near =
                |h: &&mut NoteHead| h.staff == a.staff && h.step == a.step && (0.7 * s..6.0 * s).contains(&(h.x - a.x));
            let note = heads.iter_mut().filter(near).map(|h| h.x).min_by(f32::total_cmp);
            // Two voices can share a head.
            let Some(x) = note else { return a.manual };
            let own = heads.iter_mut().filter(|h| near(h) && h.x < x + 0.3 * s);
            own.for_each(|h| h.accidental = Some(a.kind));
            true
        })
        .collect()
}

const KINDS: [AccidentalKind; 3] = [AccidentalKind::Flat, AccidentalKind::Natural, AccidentalKind::Sharp];

/// Shapes of flat, natural and sharp.
pub(crate) fn shapes() -> Shapes {
    Shapes::new(&symbols(true))
}

/// `ends`: may nothing go on above and below?
fn symbols(ends: bool) -> [Symbol; 3] {
    KINDS.map(|k| {
        let (origin, rows) = match k {
            AccidentalKind::Flat => (glyphs::FLAT.0, &glyphs::FLAT.1[..]),
            AccidentalKind::Natural => (glyphs::NATURAL.0, &glyphs::NATURAL.1[..]),
            AccidentalKind::Sharp => (glyphs::SHARP.0, &glyphs::SHARP.1[..]),
        };
        // The hole of a flat, the square of a natural or sharp.
        Symbol {
            origin,
            rows,
            open: true,
            ends,
            min: 0.312,
            bonus: 0.0,
            floats: false,
        }
    })
}

fn on_staff(staff: &CleanStaff, shapes: &Shapes, index: usize, bars: &[Barline]) -> Vec<Accidental> {
    let reach = (staff.ink.height() as f32 / staff.spacing) as i32 - 2;
    let found = shapes::find(staff, shapes, -reach..=reach, bars);
    found.into_iter().map(|m| Accidental::new(m, staff, index)).collect()
}

/// Finds the signs of grace notes, which are as small as these. A slur from a grace note can touch the sign of its main
/// note. Their stems are not the stroke of a flat.
pub(crate) fn complete_at_graces(staves: &[CleanStaff], signs: &mut Vec<Accidental>, heads: &[NoteHead]) {
    const SIZES: [f32; 3] = [0.68, 0.75, 0.82];
    const MIN_SURE: f32 = 0.45;
    let is_small = |h: &NoteHead| h.size < 0.9 && h.stem.is_some() && !h.manual;
    if !heads.iter().any(is_small) {
        return;
    }
    let small = Shapes::with_sizes(&symbols(true), 0.75, &SIZES);
    let usual = Shapes::new(&symbols(false));
    for (i, staff) in staves.iter().enumerate() {
        let s = staff.spacing;
        let mut own: Vec<&NoteHead> = heads.iter().filter(|h| h.staff == i).collect();
        own.sort_by(|a, b| a.view.0.total_cmp(&b.view.0));
        let on_stem = |a: &Accidental| {
            let stem = |h: &&&NoteHead| is_small(h) && a.score < MIN_SURE;
            own.iter()
                .filter(stem)
                .filter_map(|h| h.tip.map(|t| (h, t)))
                .any(|(h, tip)| {
                    let (top, bottom) = (tip.1.min(h.view.1), tip.1.max(h.view.1));
                    let middle = (a.view[1] + a.view[3]) / 2.0;
                    (a.view[0]..a.view[2]).contains(&tip.0) && (top..bottom).contains(&middle)
                })
        };
        signs.retain(|a| a.staff != i || a.manual || !on_stem(a));
        for (k, h) in own.iter().enumerate() {
            let x = h.view.0;
            let after_small = k > 0 && is_small(own[k - 1]);
            let (shapes, from, to) = match is_small(h) {
                true => (&small, x - 1.7 * s, x - 0.8 * s),
                false if after_small => (&usual, (x - 2.2 * s).max(own[k - 1].view.0 + 0.9 * s), x - 1.1 * s),
                false => continue,
            };
            let near = |a: &Accidental| {
                a.staff == i && a.step == h.step && (0.7 * s..3.0 * s).contains(&(x - (a.view[0] + a.view[2]) / 2.0))
            };
            if to <= from || signs.iter().any(near) {
                continue;
            }
            let columns = from as i32..to as i32;
            let found = KINDS
                .iter()
                .filter_map(|&k| best_sign(staff, shapes, k, h.step, MIN_SURE, columns.clone()));
            signs.extend(
                found
                    .max_by(|a, b| a.score.total_cmp(&b.score))
                    .map(|a| Accidental { staff: i, ..a }),
            );
        }
    }
}

/// Best place of a sign that is expected at this step and in these columns.
pub(crate) fn best_sign(
    staff: &CleanStaff,
    shapes: &Shapes,
    kind: AccidentalKind,
    step: i32,
    min: f32,
    columns: Range<i32>,
) -> Option<Accidental> {
    let symbol = KINDS.iter().position(|&k| k == kind)?;
    let found = shapes.best_above(min, staff, symbol, step, columns);
    found.map(|m| Accidental::new(m, staff, 0))
}

impl Accidental {
    fn new(m: Match, staff: &CleanStaff, index: usize) -> Self {
        let view = [m.x - m.half_width, m.y - m.above, m.x + m.half_width, m.y + m.below];
        let m = m.to_page(staff);
        Accidental {
            staff: index,
            step: m.step,
            kind: KINDS[m.symbol],
            x: m.x,
            y: m.y,
            half_width: m.half_width,
            above: m.above,
            below: m.below,
            view,
            score: m.score,
            manual: false,
        }
    }

    /// Do both signs have about the same place?
    pub(crate) fn covers(&self, other: &Accidental) -> bool {
        let middle = |a: &Accidental, i: usize| (a.view[i] + a.view[i + 2]) / 2.0;
        let (w, h) = (self.view[2] - self.view[0], self.view[3] - self.view[1]);
        (middle(self, 0) - middle(other, 0)).abs() < 0.5 * w && (middle(self, 1) - middle(other, 1)).abs() < 0.5 * h
    }
}

//! Accidentals and key signatures, detected before the noteheads: the strokes of a sharp look like short stems,
//! and the gap between a sign and its note can look like the hole of a head.
//!
//! See [`crate::shapes`] for the comparison.

use crate::barlines::Barline;
use crate::glyphs;
use crate::heads::NoteHead;
use crate::shapes::{self, Shapes, Symbol};
use crate::symbols::CleanStaff;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccidentalKind {
    Flat,
    Natural,
    Sharp,
}

#[derive(Clone, Copy, Debug)]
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

/// Sets the accidentals of the heads and returns the signs that belong to a note or to a key signature.
/// The others are letters of the lyrics, dots and the like.
pub fn assign_accidentals(heads: &mut [NoteHead], signs: Vec<Accidental>, staves: &[CleanStaff]) -> Vec<Accidental> {
    let first: Vec<f32> = (0..staves.len())
        .map(|i| {
            heads
                .iter()
                .filter(|h| h.staff == i)
                .map(|h| h.x)
                .fold(f32::MAX, f32::min)
        })
        .collect();
    signs
        .into_iter()
        .filter(|a| {
            let s = staves[a.staff].staff.spacing_at(a.x);
            // Signs of a chord can be staggered further to the left.
            let near =
                |h: &&mut NoteHead| h.staff == a.staff && h.step == a.step && (0.7 * s..6.0 * s).contains(&(h.x - a.x));
            let note = heads.iter_mut().filter(near).min_by(|g, h| g.x.total_cmp(&h.x));
            let own = note.is_some();
            if let Some(h) = note {
                h.accidental = Some(a.kind);
            }
            let key = a.step.abs() <= 5 && a.x < first[a.staff] && a.x < staves[a.staff].staff.x0 + 12.0 * s;
            own || key
        })
        .collect()
}

const KINDS: [AccidentalKind; 3] = [AccidentalKind::Flat, AccidentalKind::Natural, AccidentalKind::Sharp];

fn shapes() -> Shapes {
    Shapes::new(&KINDS.map(|k| {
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
            min: 0.312,
            bonus: 0.0,
        }
    }))
}

fn on_staff(staff: &CleanStaff, shapes: &Shapes, index: usize, bars: &[Barline]) -> Vec<Accidental> {
    let reach = (staff.ink.height() as f32 / staff.spacing) as i32 - 2;
    shapes::find(staff, shapes, -reach..=reach, bars)
        .into_iter()
        .map(|m| {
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
            }
        })
        .collect()
}

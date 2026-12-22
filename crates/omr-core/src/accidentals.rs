//! Accidentals and key signatures, detected before the noteheads: the strokes of a sharp look like short stems,
//! and the gap between a sign and its note can look like the hole of a head.
//!
//! The shapes of a music font are compared with the gray image at each step of the staff. Rows at the height of
//! staff and ledger lines do not count. The shape is divided into fields and each of them has to fit: on average
//! any stem would look like a flat.

use crate::barlines::Barline;
use crate::dewarp::DewarpOptions;
use crate::glyphs;
use crate::heads::NoteHead;
use crate::symbols::{CleanStaff, Span, spans};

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
    /// Quality of the match, 0..1.
    pub score: f32,
}

impl Accidental {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        (x - self.x).abs() <= self.half_width && (self.y - self.above..=self.y + self.below).contains(&y)
    }
}

const SIZES: [f32; 4] = [0.88, 0.96, 1.05, 1.15];
/// Minimum quality, first for the coarse search with a single size, then for the best position and size.
const MIN_COARSE: f32 = 0.15;
const MIN_SCORE: f32 = 0.3;
/// Minimum ink in each field of the shape.
const MIN_FIELD: f32 = 0.2;
/// Maximum ink where the strokes would go on.
const MAX_CONTINUED: f32 = 0.45;
/// A clef takes up at least this much of the start of the line.
const CLEF_WIDTH: f32 = 2.6;

/// Shape in one size, relative to its center at the height of the pitch.
struct Shape {
    kind: AccidentalKind,
    half_width: f32,
    above: f32,
    below: f32,
    ink: Fields,
    /// Paper inside and around the shape.
    paper: Fields,
    /// Paper in the middle: the hole of a flat, the square of a natural or sharp.
    hole: Vec<Span>,
    /// Continuation of the strokes above and below. Stems go on there, signs end.
    ends: [Vec<Span>; 2],
}

/// Pixels of a shape, divided into two columns and four rows.
struct Fields {
    all: Vec<Span>,
    parts: Vec<Vec<Span>>,
}

impl Fields {
    fn new(reach: i32, above: f32, below: f32, contains: impl Fn(f32, f32) -> bool) -> Self {
        let quarter = (above + below) / 4.0;
        let part = |x: f32, y: f32| (x > 0.0) as usize + 2 * (((y + above) / quarter).clamp(0.0, 3.0) as usize);
        let parts: Vec<Vec<Span>> = (0..8)
            .map(|i| spans(reach, |x, y| contains(x, y) && part(x, y) == i))
            .collect();
        let size = |p: &[Span]| p.iter().map(|s| s.x1 - s.x0).sum::<i32>();
        let all = spans(reach, contains);
        // Fields with a few pixels only say nothing.
        let min = size(&all) / 25;
        Self {
            parts: parts.into_iter().filter(|p| size(p) > min).collect(),
            all,
        }
    }
}

impl Shape {
    fn new(kind: AccidentalKind, size: f32, spacing: f32) -> Self {
        let (origin, rows) = match kind {
            AccidentalKind::Flat => (glyphs::FLAT.0, &glyphs::FLAT.1[..]),
            AccidentalKind::Natural => (glyphs::NATURAL.0, &glyphs::NATURAL.1[..]),
            AccidentalKind::Sharp => (glyphs::SHARP.0, &glyphs::SHARP.1[..]),
        };
        let k = glyphs::PER_SPACE_FINE / (size * spacing);
        let (w, h) = (rows[0].len() as f32, rows.len() as f32);
        let at = |x: f32, y: f32| {
            let (col, row) = ((x * k + w / 2.0).floor(), (y * k + origin).floor());
            col >= 0.0 && row >= 0.0 && col < w && row < h && rows[row as usize].as_bytes()[col as usize] == b'#'
        };
        let (half_width, above, below) = (w / 2.0 / k, origin / k, (h - origin) / k);
        let margin = 0.15 * spacing;
        let reach = (half_width.max(above).max(below) + margin) as i32 + 1;
        // Fonts differ slightly, so pixels right at the outline do not count. The strokes are thin, though.
        let e = 0.07 * spacing;
        let near = |x: f32, y: f32| {
            [(0.0, 0.0), (e, 0.0), (-e, 0.0), (0.0, e), (0.0, -e)]
                .iter()
                .any(|a| at(x + a.0, y + a.1))
        };
        let boxed = |x: f32, y: f32| x.abs() <= half_width + margin && y >= -above - margin && y <= below + margin;
        let hole = |x: f32, y: f32| {
            let e = 0.03 * spacing;
            let free = [(0.0, 0.0), (e, 0.0), (-e, 0.0), (0.0, e), (0.0, -e)]
                .iter()
                .all(|a| !at(x + a.0, y + a.1));
            free && x.abs() < 0.2 * spacing && y.abs() < 0.3 * spacing
        };
        // Columns with ink close to the upper and lower edge.
        let edge = 0.25 * spacing;
        let stroke = |x: f32, from: f32| (0..=(edge as i32)).any(|i| at(x, from + i as f32));
        let far = (0.12 * spacing, 0.6 * spacing);
        let reach_ends = reach + far.1 as i32 + 1;
        Self {
            kind,
            hole: spans(reach, hole),
            ends: [
                spans(reach_ends, |x, y| {
                    (far.0..far.1).contains(&(-above - y)) && stroke(x, -above)
                }),
                spans(reach_ends, |x, y| {
                    (far.0..far.1).contains(&(y - below)) && stroke(x, below - edge)
                }),
            ],
            half_width,
            above,
            below,
            ink: Fields::new(reach, above, below, at),
            paper: Fields::new(reach, above, below, |x, y| boxed(x, y) && !near(x, y)),
        }
    }

    /// Half average, half the worst fields; 0 if below `min`.
    fn score(&self, staff: &CleanStaff, x: i32, y: i32, min: f32) -> f32 {
        // Signs of very high and low notes are cut off at the edge of the view.
        let h = staff.cover.height() as i32;
        let visible = |p: &[Span]| p.partition_point(|s| y + s.dy < 0)..p.partition_point(|s| y + s.dy < h);
        let mean = |p: &[Span]| staff.cover.mean(x as f32, y as f32, &p[visible(p)]);
        let ink = mean(&self.ink.all);
        if ink < min {
            return 0.0;
        }
        let average = ink - mean(&self.paper.all);
        if average < min {
            return 0.0;
        }
        let shown = |p: &&Vec<Span>| visible(p).len() == p.len();
        let missing = self.ink.parts.iter().filter(shown).map(|p| mean(p)).fold(1.0, f32::min);
        if missing < MIN_FIELD {
            return 0.0;
        }
        let continued = self.ends.iter().map(|p| mean(p)).fold(0.0, f32::max);
        if continued > MAX_CONTINUED {
            return 0.0;
        }
        let extra = self
            .paper
            .parts
            .iter()
            .map(|p| mean(p))
            .fold(mean(&self.hole), f32::max);
        // What is cut off cannot speak against the sign, so the rest has to fit better.
        let cut = if self.ink.parts.iter().all(|p| shown(&p)) {
            0.0
        } else {
            0.1
        };
        (average + missing - extra) / 2.0 - cut
    }
}

/// Accidentals of all staves, sorted by staff and from left to right.
pub fn detect_accidentals(staves: &[CleanStaff], barlines: &[Barline]) -> Vec<Accidental> {
    let mut all: Vec<Accidental> = Vec::new();
    for (i, staff) in staves.iter().enumerate() {
        let bars: Vec<Barline> = barlines.iter().filter(|b| b.staff == i).copied().collect();
        all.extend(on_staff(staff, i, &bars));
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

fn on_staff(staff: &CleanStaff, index: usize, bars: &[Barline]) -> Vec<Accidental> {
    let s = staff.spacing;
    let kinds = [AccidentalKind::Flat, AccidentalKind::Natural, AccidentalKind::Sharp];
    let coarse = kinds.map(|k| Shape::new(k, 1.0, s));
    let fine: Vec<Shape> = SIZES
        .iter()
        .flat_map(|&size| kinds.map(|k| Shape::new(k, size, s)))
        .collect();
    let reach = (staff.ink.height() as f32 / s) as i32 - 2;
    let first = ((DewarpOptions::default().margin_x + CLEF_WIDTH) * s) as i32;
    let mut hits: Vec<Accidental> = Vec::new();
    let columns: Vec<i32> = (first..staff.cover.width() as i32).step_by(2).collect();
    for step in -reach..=reach {
        let y = staff.step_y(step).round() as i32;
        for c in &coarse {
            let scores: Vec<f32> = columns.iter().map(|&x| c.score(staff, x, y, MIN_COARSE)).collect();
            for (i, &x) in columns.iter().enumerate() {
                let around = &scores[i.saturating_sub(3)..(i + 4).min(scores.len())];
                if scores[i] < MIN_COARSE || around.iter().any(|&v| v > scores[i]) {
                    continue;
                }
                let mut best: Option<(f32, i32, i32, &Shape)> = None;
                for f in fine.iter().filter(|f| f.kind == c.kind) {
                    for (dy, dx) in (-2..=2).flat_map(|dy| (-3..=3).map(move |dx| (dy, dx))) {
                        let score = f.score(staff, x + dx, y + dy, MIN_SCORE) - 0.004 * (dx.abs() + dy.abs()) as f32;
                        if score >= best.map_or(MIN_SCORE, |b| b.0) {
                            best = Some((score, x + dx, y + dy, f));
                        }
                    }
                }
                let Some((score, x, y, shape)) = best else { continue };
                hits.push(Accidental {
                    staff: index,
                    step,
                    kind: shape.kind,
                    x: x as f32,
                    y: y as f32,
                    half_width: shape.half_width,
                    above: shape.above,
                    below: shape.below,
                    score,
                });
            }
        }
    }
    let m = 0.1 * s;
    hits.retain(|h| {
        !bars
            .iter()
            .any(|b| h.x + h.half_width > b.u0 - m && h.x - h.half_width < b.u1 + m)
    });
    hits.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Accidental> = Vec::new();
    for h in hits {
        let clash = |k: &Accidental| {
            let vertical = (k.y + k.below).min(h.y + h.below) - (k.y - k.above).max(h.y - h.above);
            (k.x - h.x).abs() < 0.8 * (k.half_width + h.half_width) && vertical > 0.3 * s
        };
        if !kept.iter().any(clash) {
            kept.push(h);
        }
    }
    // Map back to the page only at the end; up to here the coordinates belong to the staff image.
    for a in &mut kept {
        (a.x, a.y) = staff.geometry.to_page(a.x, a.y);
        let zoom = staff.staff.spacing_at(a.x) / s;
        a.half_width *= zoom;
        a.above *= zoom;
        a.below *= zoom;
    }
    kept
}

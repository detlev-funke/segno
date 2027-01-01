//! Accidentals and key signatures, detected before the noteheads: the strokes of a sharp look like short stems,
//! and the gap between a sign and its note can look like the hole of a head.
//!
//! See [`crate::shapes`] for the comparison.

use crate::barlines::Barline;
use crate::glyphs;
use crate::heads::{NoteHead, StemDirection};
use crate::rests::Rest;
use crate::shapes::{self, Match, Shapes, Symbol};
use crate::symbols::{CleanStaff, spans};
use serde::{Deserialize, Serialize};
use std::ops::Range;
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccidentalKind {
    Flat,
    Natural,
    Sharp,
    DoubleSharp,
    DoubleFlat,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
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
/// `old`: the page is an old print.
pub fn detect_accidentals(staves: &[CleanStaff], barlines: &[Barline], old: bool) -> Vec<Accidental> {
    let mut all: Vec<Accidental> = Vec::new();
    let mut shapes = with_ends(true, if old { MIN_SCORE } else { MIN_PALE });
    shapes.slurs = !old;
    if old {
        shapes = shapes.also_with(LARGE);
    }
    for (i, staff) in staves.iter().enumerate() {
        let bars: Vec<Barline> = barlines.iter().filter(|b| b.staff == i).copied().collect();
        let mut found = on_staff(staff, &shapes, i, &bars);
        if !old {
            found.retain_mut(|a| tell_natural(a, staff) || a.score >= MIN_SCORE);
        }
        found.retain(|a| !is_flag(a, staff) && !(is_beyond(a, staff) || !old && is_stroke_before_stem(a, staff)));
        all.extend(found);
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
    const MIN_SURE: f32 = 0.45;
    /// The first ledger line is step 6.
    const FAR: i32 = 7;
    // The stem of a note with its dot looks like a flat.
    let stems: Vec<(usize, f32, [f32; 2])> = heads
        .iter()
        .filter(|h| h.stem == Some(StemDirection::Up))
        .filter_map(|h| h.tip.map(|t| (h.staff, t.0, [t.1, h.view.1])))
        .collect();
    let on_stem = |a: &Accidental| {
        let s = staves[a.staff].spacing;
        let at = |m: &(usize, f32, [f32; 2])| {
            m.0 == a.staff
                && (m.1 - a.view[0]).abs() < 0.35 * s
                && m.2[0] < a.view[1] + s
                && m.2[1] > a.view[3] - 1.5 * s
        };
        a.kind == AccidentalKind::Flat && a.score < MIN_SURE && !a.manual && stems.iter().any(at)
    };
    signs
        .into_iter()
        .filter(|a| !on_stem(a))
        .filter(|a| {
            let s = staves[a.staff].staff.spacing_at(a.x);
            // Signs of a chord can be staggered further to the left.
            let near =
                |h: &&mut NoteHead| h.staff == a.staff && h.step == a.step && (0.7 * s..6.0 * s).contains(&(h.x - a.x));
            let note = heads.iter_mut().filter(near).map(|h| h.x).min_by(f32::total_cmp);
            // Two voices can share a head.
            let Some(x) = note else {
                // Far from the staff, a sign can be a little higher or lower than its head.
                let beside = |h: &&mut NoteHead| {
                    let step = (h.step - a.step).abs() == 1 && h.step.abs().min(a.step.abs()) >= FAR;
                    h.staff == a.staff && step && (0.7 * s..2.0 * s).contains(&(h.x - a.x))
                };
                let fits = a.score >= MIN_SURE && !staves[a.staff].written;
                let own = heads.iter_mut().filter(|h| fits && beside(h));
                let next = own.min_by(|h, k| h.x.total_cmp(&k.x));
                let found = next.map(|h| h.accidental = Some(a.kind)).is_some();
                return found || a.manual;
            };
            let own = heads.iter_mut().filter(|h| near(h) && h.x < x + 0.3 * s);
            own.for_each(|h| h.accidental = Some(a.kind));
            true
        })
        .collect()
}

/// Adds signs where they are expected, just before a note at the same height: flats with a pale stroke, signs that
/// touch something above or below, and blurred or slanted signs. Thin strokes get pale there, but the shape still fits
/// well for its own darkness. In old prints all strokes are black, so the signs have to match as well as elsewhere.
pub(crate) fn add_expected(
    heads: &[NoteHead],
    staves: &[CleanStaff],
    bars: &[Barline],
    signs: &mut Vec<Accidental>,
    old: bool,
) {
    /// Kind, minimum quality and the same in relation to the ink.
    const MIN: [(AccidentalKind, f32, f32); 3] = [
        (AccidentalKind::Flat, 0.2, 0.0),
        (AccidentalKind::Natural, 0.24, 0.55),
        (AccidentalKind::Sharp, 0.24, 0.55),
    ];
    const MIN_SHARP: (AccidentalKind, f32, f32) = (AccidentalKind::Sharp, 0.25, 0.33);
    /// The same without a look at the ends of the strokes, for signs that touch something above or below.
    const MIN_TOUCHED: [(AccidentalKind, f32); 2] = [(AccidentalKind::Sharp, 0.4), (AccidentalKind::Natural, 0.55)];
    /// For flats without a part of the stroke
    const MIN_TORN: f32 = 0.5;
    let mut whole = shapes();
    whole.slurs = true;
    let touched = with_ends(false, MIN_SCORE);
    let torn = torn_flats();
    for h in heads.iter().filter(|h| !h.manual) {
        let (staff, s) = (&staves[h.staff], staves[h.staff].spacing);
        let near =
            |a: &&Accidental| a.staff == h.staff && (0.0..4.0 * staff.staff.spacing_at(h.x)).contains(&(h.x - a.x));
        if signs.iter().filter(near).any(|a| (a.step - h.step).abs() <= 3) {
            continue;
        }
        let (x, _) = staff.geometry.from_page(h.x, h.y);
        let columns = (x - 2.0 * s) as i32..(x - 0.9 * s) as i32;
        let find = |(kind, min, relative)| {
            let symbol = KINDS.iter().position(|&k| k == kind)?;
            let min = if old { MIN_SCORE } else { min };
            let best = whole.best_above(min, staff, symbol, h.step, columns.clone());
            best.filter(|m| old || m.score >= relative * m.ink)
        };
        let blurred = (!old).then_some(MIN_SHARP);
        let own = MIN
            .into_iter()
            .chain(blurred)
            .filter_map(find)
            .map(|m| Accidental::new(m, staff, h.staff));
        let touching = MIN_TOUCHED
            .into_iter()
            .filter(|&(kind, _)| !old || kind == AccidentalKind::Natural)
            .filter_map(|(kind, min)| best_sign(staff, &touched, kind, h.step, min, columns.clone()));
        let sign = own.chain(touching).max_by(|a, b| a.score.total_cmp(&b.score));
        if sign.as_ref().is_some_and(|a| is_two_signs(a, staff)) {
            continue;
        }
        let sign = sign.or_else(|| {
            let torn = || best_sign(staff, &torn, AccidentalKind::Flat, h.step, MIN_TORN, columns.clone());
            let blurred = || blurred_outside(&whole, staff, h, columns.clone());
            (!old).then(|| torn().or_else(blurred)).flatten()
        });
        let Some(mut sign) = sign else {
            continue;
        };
        if !old {
            tell_natural(&mut sign, staff);
        }
        // The stroke is no stem of another note.
        let left = sign.view[0];
        let stem = |o: &NoteHead| {
            o.staff == h.staff
                && o.tip
                    .is_some_and(|(x, _)| (left - 0.3 * s..left + 0.5 * s).contains(&x))
        };
        // Nor the gap between the heads of a chord, or between the ends of ties and whole notes.
        // A flat ends right below its step.
        let below = if sign.kind == AccidentalKind::Flat { 2 } else { 3 };
        let head = |o: &NoteHead| {
            o.staff == h.staff
                && (o.view.0 - (left + sign.view[2]) / 2.0).abs() < 1.0 * s
                && (-below..=3).contains(&(o.step - sign.step))
        };
        let pale = sign.kind == AccidentalKind::Flat && h.stem.is_none();
        // Nor a stroke of a barline.
        // Beyond the staff, only one that goes on to the next staff counts.
        let goes_on = |b: &Barline| {
            let edge = staff.step_y(4 * sign.step.signum());
            let middle = (sign.view[1] + sign.view[3]) / 2.0;
            let rows = edge.min(middle) as i32..edge.max(middle) as i32;
            sign.step.abs() <= 5 || staff.cover.mean_in(b.u0 as i32..b.u1 as i32 + 1, rows) >= 0.5
        };
        let bar = |b: &Barline| b.staff == h.staff && (b.u0 - 0.3 * s..b.u1 + 0.3 * s).contains(&left) && goes_on(b);
        if !pale && !bars.iter().any(bar) && !heads.iter().any(|o| stem(o) || head(o)) && !is_dotted_note(&sign, staff)
        {
            signs.push(Accidental { staff: h.staff, ..sign });
        }
    }
}

/// Far outside of the staff, nothing but a sign stands right before a head. If it is dark enough and one kind fits clearly better
/// than the others, a blurred one counts too.
fn blurred_outside(shapes: &Shapes, staff: &CleanStaff, h: &NoteHead, columns: Range<i32>) -> Option<Accidental> {
    /// In steps from the middle line. The staff ends far below the sign.
    const OUTSIDE: i32 = 8;
    const MIN: f32 = 0.15;
    const MIN_INK: f32 = 0.68;
    /// Largest score of the other kinds in relation to the best one
    const OTHERS: f32 = 0.7;
    if h.step.abs() < OUTSIDE {
        return None;
    }
    let kinds = 0..KINDS.len();
    let mut found: Vec<Match> = kinds
        .filter_map(|k| shapes.best_above(0.0, staff, k, h.step, columns.clone()))
        .collect();
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    let clear = |m: &Match| found.get(1).is_none_or(|o| o.score <= OTHERS * m.score);
    let best = found
        .first()
        .filter(|m| m.score >= MIN && m.ink >= MIN_INK && clear(m))?;
    Some(Accidental::new(*best, staff, h.staff))
}

/// The signs of a chord are placed like stairs. One of them can be fainter than the others or touch a barline.
pub(crate) fn add_in_chords(heads: &mut Vec<NoteHead>, staves: &[CleanStaff], signs: &mut Vec<Accidental>) {
    const MIN: f32 = 0.3;
    const MIN_RELATIVE: f32 = 0.45;
    /// From one sign to the next, in staff spaces
    const STEP: Range<f32> = 0.6..1.7;
    /// From the heads to the nearest one
    const NEAREST: Range<f32> = 1.0..2.2;
    let mut whole = shapes();
    whole.slurs = true;
    let mut parts = Vec::new();
    for h in heads.iter().filter(|h| !h.manual && h.stem.is_some()) {
        let (staff, s) = (&staves[h.staff], staves[h.staff].spacing);
        // Two voices can share the place.
        let above = |o: &NoteHead| (o.view.0 - h.view.0).abs() < 0.4 * s && (o.step - h.step).abs() <= 9;
        let mate = |o: &&NoteHead| o.staff == h.staff && o.step != h.step && (o.tip == h.tip || above(o));
        let mates: Vec<i32> = heads.iter().filter(mate).map(|o| o.step).collect();
        let place = |a: &Accidental| (a.view[0] + a.view[2]) / 2.0;
        let own = |a: &&Accidental| a.staff == h.staff && (0.7 * s..5.0 * s).contains(&(h.view.0 - place(a)));
        if signs.iter().filter(own).any(|a| a.step == h.step) {
            continue;
        }
        let of_mates = signs.iter().filter(own).filter(|a| mates.contains(&a.step));
        let Some(next) = of_mates.min_by(|a, b| place(a).total_cmp(&place(b))).copied() else {
            continue;
        };
        if next.score < MIN_SCORE || (next.step - h.step).abs() > 7 {
            continue;
        }
        let Some(symbol) = KINDS.iter().position(|&k| k == next.kind) else {
            continue;
        };
        let places = [(place(&next), STEP), (h.view.0, NEAREST)];
        let find = |(x, distance): (f32, Range<f32>)| {
            let columns = (x - distance.end * s) as i32..(x - distance.start * s) as i32;
            let best = whole.best_above(MIN, staff, symbol, h.step, columns)?;
            let clear = best.score >= MIN_RELATIVE * best.ink;
            let sign = Accidental::new(best, staff, h.staff);
            let covered = signs.iter().any(|a| a.staff == h.staff && a.covers(&sign));
            (clear && !covered).then_some(sign)
        };
        let found = places.into_iter().filter_map(find);
        let Some(sign) = found.max_by(|a, b| a.score.total_cmp(&b.score)) else {
            continue;
        };
        let on_stroke = |o: &NoteHead| {
            let at = |t: (f32, f32)| (sign.view[0] - 0.2 * s..sign.view[2] + 0.2 * s).contains(&t.0);
            o.staff == h.staff && o.tip.is_some_and(at)
        };
        let taken =
            |o: &NoteHead| o.staff == h.staff && (o.view.0 - place(&sign)).abs() < s && (o.step - sign.step).abs() <= 3;
        // Its bars look like small heads on its strokes.
        let part = |o: &NoteHead| o.size < 0.9 && !o.manual && on_stroke(o) && (o.view.0 - place(&sign)).abs() < s;
        if !heads.iter().any(|o| !part(o) && (taken(o) || on_stroke(o))) {
            parts.extend(heads.iter().filter(|o| part(o)).map(|o| (o.staff, o.view)));
            signs.push(sign);
        }
    }
    heads.retain(|h| !parts.contains(&(h.staff, h.view)));
}

/// Two flats side by side at the same height are a single sign.
pub(crate) fn join_flats(signs: &mut Vec<Accidental>, staves: &[CleanStaff]) {
    const APART: Range<f32> = 0.5..1.15;
    let flats = |a: &Accidental, b: &Accidental| {
        let s = staves[a.staff].staff.spacing_at(a.x);
        let same = a.staff == b.staff && a.step == b.step && !a.manual && !b.manual;
        same && [a, b].iter().all(|f| f.kind == AccidentalKind::Flat) && APART.contains(&((b.x - a.x) / s))
    };
    let mut k = 0;
    while k < signs.len() {
        let first = signs[k];
        if let Some(i) = signs.iter().position(|b| flats(&first, b)) {
            let second = signs[i];
            signs[k] = Accidental {
                kind: AccidentalKind::DoubleFlat,
                x: (first.x + second.x) / 2.0,
                y: (first.y + second.y) / 2.0,
                half_width: first.half_width + (second.x - first.x) / 2.0,
                view: [first.view[0], first.view[1], second.view[2], second.view[3]],
                score: first.score.min(second.score),
                ..first
            };
            signs.remove(i);
            k = 0;
        } else {
            k += 1;
        }
    }
}

/// Adds the double sharps before notes that have no other sign.
pub(crate) fn add_double_sharps(heads: &[NoteHead], staves: &[CleanStaff], signs: &mut Vec<Accidental>) {
    for h in heads.iter().filter(|h| !h.manual && h.size == 1.0) {
        let view = &staves[h.staff];
        let s = view.spacing;
        let (x, y) = h.view;
        let clash = |b: [f32; 4], x: f32, y: f32| {
            (b[0] - 0.4 * s..b[2] + 0.4 * s).contains(&x) && (b[1] - 0.4 * s..b[3] + 0.4 * s).contains(&y)
        };
        let own = |a: &Accidental| {
            let x0 = (a.view[0] + a.view[2]) / 2.0;
            a.staff == h.staff && a.step == h.step && (0.7 * s..3.0 * s).contains(&(x - x0))
        };
        if view.written || signs.iter().any(own) {
            continue;
        }
        let Some((cx, cy, score)) = double_sharp(view, (x - 2.4 * s, x - 1.1 * s), y) else {
            continue;
        };
        let on_sign = signs.iter().any(|a| a.staff == h.staff && clash(a.view, cx, cy));
        let on_head =
            |o: &NoteHead| o.staff == h.staff && (o.view.0 - cx).abs() < 0.9 * s && (o.view.1 - cy).abs() < 0.6 * s;
        if on_sign || heads.iter().any(on_head) {
            continue;
        }
        let (px, py) = view.geometry.to_page(cx, cy);
        let size = 0.5 * view.staff.spacing_at(px);
        signs.push(Accidental {
            staff: h.staff,
            step: h.step,
            kind: AccidentalKind::DoubleSharp,
            x: px,
            y: py,
            half_width: size,
            above: size,
            below: size,
            view: [cx - 0.5 * s, cy - 0.5 * s, cx + 0.5 * s, cy + 0.5 * s],
            score,
            manual: false,
        });
    }
}

/// Best place of a small bold x: ink in its middle and on all four arms, white between them and paper above and below, also in
/// worn prints. With its quality.
fn double_sharp(view: &CleanStaff, (from, to): (f32, f32), y: f32) -> Option<(f32, f32, f32)> {
    const MIN_ARM: f32 = 0.45;
    const MIN_INK: f32 = 0.62;
    const MAX_WEDGE: f32 = 0.35;
    const MIN_CONTRAST: f32 = 0.5;
    const MAX_AROUND: f32 = 0.12;
    let (s, cover) = (view.spacing, &view.cover);
    let square = |x: f32, y: f32, r: f32| {
        let (r, x, y) = ((r * s).max(1.0), x, y);
        let rows = (y - r).round() as i32..(y + r).round() as i32 + 1;
        let known = rows
            .clone()
            .any(|y| y >= 0 && (y as usize) < cover.height() && cover.known(y as usize));
        known.then(|| cover.mean_in((x - r).round() as i32..(x + r).round() as i32 + 1, rows))
    };
    let quality = |x: f32, y: f32, size: f32| {
        let arm = |dx: f32, dy: f32| {
            let ink = [0.16, 0.25, 0.34].map(|t| square(x + dx * t * size * s, y + dy * t * size * s, 0.05));
            let ink: Vec<f32> = ink.into_iter().flatten().collect();
            (ink.len() > 1).then(|| ink.iter().sum::<f32>() / ink.len() as f32)
        };
        let arms = [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)].map(|(dx, dy)| arm(dx, dy));
        let [Some(a), Some(b), Some(c), Some(d)] = arms else {
            return None;
        };
        let ink = (a + b + c + d) / 4.0;
        if a.min(b).min(c).min(d) < MIN_ARM || ink < MIN_INK {
            return None;
        }
        let wedges = [(0.0, -1.0), (0.0, 1.0), (-1.0, 0.0), (1.0, 0.0)];
        let wedges = wedges.map(|(dx, dy)| square(x + dx * 0.4 * size * s, y + dy * 0.4 * size * s, 0.07));
        let wedges: Vec<f32> = wedges.into_iter().flatten().collect();
        let white = wedges.iter().sum::<f32>() / wedges.len().max(1) as f32;
        let clear = wedges.len() >= 2 && wedges.iter().all(|&w| w <= MAX_WEDGE) && ink - white >= MIN_CONTRAST;
        // Stems, barlines and the strokes of other signs go on, and beams are wider.
        let paper = |side: f32| {
            let (a, b) = (y + side * 0.62 * size * s, y + side * 0.8 * size * s);
            let columns = (x - 0.45 * s) as i32..(x + 0.45 * s) as i32 + 1;
            cover.mean_in(columns, a.min(b).round() as i32..a.max(b).round() as i32 + 1) <= MAX_AROUND
        };
        let middle = square(x, y, 0.08).is_none_or(|ink| ink >= MIN_INK);
        (clear && middle && paper(-1.0) && paper(1.0)).then_some(ink - white)
    };
    let near = (0.25 * s) as i32;
    let places = (from as i32..=to as i32).flat_map(|x| (-near..=near).map(move |dy| (x as f32, y + dy as f32)));
    let found = places.flat_map(|(x, y)| [0.9, 1.05, 1.2].map(|size| (x, y, size)));
    let found = found.filter_map(|(x, y, size)| quality(x, y, size).map(|q| (x, y, q)));
    found.max_by(|a, b| a.2.total_cmp(&b.2))
}

/// Brackets around a natural blur its shape until it looks like a sharp. But only its left stroke goes on above the upper
/// bar and only the right one below the lower bar. Is it certainly one? The other way around, a sharp with a bar on a staff
/// line can look like a natural, but both of its strokes go on at both ends.
fn tell_natural(sign: &mut Accidental, view: &CleanStaff) -> bool {
    const BAR: f32 = 0.7;
    const GOES_ON: f32 = 0.25;
    /// The other two ends; the slanted bars reach a little into them.
    const ENDS: f32 = 0.3;
    const MIN_RATIO: f32 = 1.7;
    /// Of the ends that a natural lacks, and of the other two
    const BOTH: f32 = 0.6;
    const BOTH_OTHERS: f32 = 0.45;
    const PALE: f32 = 0.12;
    const NOTHING: f32 = 0.12;
    const CLEAR: f32 = 0.5;
    const CLEAN: f32 = 0.06;
    const MISSING: f32 = 0.1;
    const NO_BOWL: f32 = 0.05;
    const MIN_STROKE: f32 = 0.2;
    const MIN_OTHERS: f32 = 0.35;
    /// Least height of a usual sign, in staff spacings
    const HEIGHT: f32 = 2.2;
    let cover = &view.cover;
    if is_open_natural(sign, view) {
        sign.kind = AccidentalKind::Natural;
        sign.score = sign.score.max(CERTAIN);
        return true;
    }
    if let Some(step) = step_of_box(sign, view) {
        let (x, y) = ((sign.view[0] + sign.view[2]) / 2.0, view.step_y(step));
        let half = 1.4;
        let spacing = view.staff.spacing_at(sign.x);
        (sign.kind, sign.step, sign.score) = (AccidentalKind::Natural, step, CERTAIN);
        (sign.x, sign.y) = view.geometry.to_page(x, y);
        (sign.above, sign.below) = (half * spacing, half * spacing);
        (sign.view[1], sign.view[3]) = (y - half * view.spacing, y + half * view.spacing);
        return true;
    }
    let [left, top, right, bottom] = sign.view;
    // The signs of small notes are smaller.
    let s = view.spacing.min((bottom - top) / HEIGHT);
    let x = ((left + right) / 2.0) as i32;
    let known = |y: &i32| (0..cover.height() as i32).contains(y) && cover.known(*y as usize);
    let bar = |y: &i32| known(y) && cover.mean_in(x - (0.2 * s) as i32..x + (0.2 * s) as i32, *y..*y + 1) >= BAR;
    let rows = top as i32..bottom as i32 + 1;
    let (Some(first), Some(last)) = (rows.clone().find(bar), rows.rev().find(bar)) else {
        return false;
    };
    let (near, far) = ((0.15 * s) as i32, (0.55 * s) as i32);
    let stroke = |side: i32, rows: Range<i32>| {
        let columns = (1..(0.35 * s) as i32).map(|k| x + side * k);
        let ink = columns.map(|x| cover.mean_in(x..x + 1, rows.clone()));
        rows.clone().any(|y| known(&y)).then(|| ink.fold(0.0, f32::max))
    };
    let (above, below) = (first - far..first - near, last + near + 1..last + far + 1);
    let ends = [(-1, &above), (1, &above), (-1, &below), (1, &below)].map(|(side, rows)| stroke(side, rows.clone()));
    let [Some(a), Some(b), Some(c), Some(d)] = ends else {
        return false;
    };
    if sign.kind == AccidentalKind::Natural && b.min(c) >= BOTH && a.min(d) >= BOTH_OTHERS {
        sign.kind = AccidentalKind::Sharp;
        return false;
    }
    // Thin strokes are pale in small photos, but there is nothing at all at the other ends.
    let least = if b.max(c) <= NOTHING { PALE } else { GOES_ON };
    // One end is enough if it is clear, since both strokes of a sharp go on there.
    let lower = if a >= CLEAR && b.max(c) <= CLEAN { CLEAN } else { least };
    let natural = a >= least && d >= lower && b.max(c) <= ENDS && a >= MIN_RATIO * b && d >= MIN_RATIO * c;
    // Of a blurred sign, one end that is missing completely tells enough: a sharp has all four of them, and the bowl of a
    // flat begins at the lower left.
    let blurred = sign.score < CERTAIN
        && match sign.kind {
            AccidentalKind::Sharp => b.min(c) <= MISSING && a.min(d) >= MIN_OTHERS && a > b && d > c,
            AccidentalKind::Flat => b.max(c) <= MISSING && c <= NO_BOWL && a >= MIN_STROKE && d >= BOTH,
            _ => false,
        };
    if blurred {
        sign.kind = AccidentalKind::Natural;
        sign.score = CERTAIN;
        return true;
    }
    if natural && sign.kind != AccidentalKind::Flat {
        sign.kind = AccidentalKind::Natural;
        sign.score = sign.score.max(CERTAIN);
    }
    natural && sign.kind == AccidentalKind::Natural
}

/// Is this flat a natural with pale bars? The stroke at its right side goes on below the left one, while nothing of a
/// flat is there.
fn is_open_natural(sign: &Accidental, view: &CleanStaff) -> bool {
    /// Naturals reach 0.8, flats 0.25.
    const MIN_STROKE: f32 = 0.6;
    const MAX_LEFT: f32 = 0.2;
    const WHITE: f32 = 0.35;
    const MAX_GAP: f32 = 0.12;
    let (s, cover) = (view.spacing, &view.cover);
    let [left, _, right, bottom] = sign.view;
    let row = |k: f32| (bottom + k * s) as i32;
    let ink = |x: i32, rows: Range<i32>| cover.mean_in(x..x + 1, rows);
    // The two dots of a note are above each other as well, but with a gap in between.
    let goes_on = |x: i32| {
        let mut gap = 0;
        (row(-0.95)..row(0.5)).all(|y| {
            // Nobody knows about the rows of staff lines.
            if (0..cover.height() as i32).contains(&y) && cover.known(y as usize) {
                gap = if ink(x, y..y + 1) < WHITE { gap + 1 } else { 0 };
            }
            gap as f32 <= MAX_GAP * s
        })
    };
    let stroke = |x: i32| ink(x, row(-0.8)..row(0.0)).min(ink(x, row(0.1)..row(0.5)));
    let mut beside = (left + 0.4 * s) as i32..=(right + 0.15 * s) as i32;
    let mut own = (left - 0.15 * s) as i32..=(left + 0.25 * s) as i32;
    sign.kind == AccidentalKind::Flat
        && beside.any(|x| stroke(x) >= MIN_STROKE && goes_on(x))
        && own.all(|x| ink(x, row(0.15)..row(0.5)) <= MAX_LEFT)
}

/// The lower bar of a natural whose right stroke is too short looks like the bowl of a flat. But that stroke is straight and
/// ends as far down as the left one, with paper between the two and between the bars. The step of the natural if it is one.
fn step_of_box(sign: &Accidental, view: &CleanStaff) -> Option<i32> {
    const MIN_INK: f32 = 0.6;
    const WHITE: f32 = 0.3;
    const LENGTH: Range<f32> = 1.6..2.6;
    /// How much further down the left stroke may go on
    const PLAY: f32 = 0.15;
    const MIN_BEYOND: f32 = 0.5;
    const MIN_PAPER: f32 = 0.4;
    // Even poorer matches are often no sign at all.
    if sign.kind != AccidentalKind::Flat || !(MIN_SCORE..CERTAIN).contains(&sign.score) {
        return None;
    }
    let (s, cover) = (view.spacing, &view.cover);
    let known = |y: i32| (0..cover.height() as i32).contains(&y) && cover.known(y as usize);
    let rows = (sign.view[1] - 0.5 * s) as i32..(sign.view[3] + s) as i32;
    // Rows of the stroke in these columns, which can be slanted
    let stroke = |from: f32, to: f32| {
        let runs = (from as i32..to as i32).filter_map(|x| {
            let mut best: Option<(i32, i32)> = None;
            let mut run: Option<(i32, i32)> = None;
            for y in rows.clone().filter(|&y| known(y)) {
                run = (cover.mean_in(x..x + 1, y..y + 1) >= MIN_INK).then(|| (run.map_or(y, |r| r.0), y + 1));
                best = best.into_iter().chain(run).max_by_key(|r| r.1 - r.0);
            }
            best
        });
        let runs: Vec<(i32, i32)> = runs.collect();
        let longest = runs.iter().map(|r| r.1 - r.0).max()?;
        let long = || runs.iter().filter(|r| 3 * (r.1 - r.0) >= 2 * longest);
        Some((long().map(|r| r.0).min()?, long().map(|r| r.1).max()?))
    };
    let [x0, _, x1, _] = sign.view;
    let (left, right) = (stroke(x0 - 0.2 * s, x0 + 0.3 * s)?, stroke(x0 + 0.5 * s, x1 + 0.2 * s)?);
    let length = (right.1 - right.0) as f32 / s;
    let paper = (right.0..right.1).filter(|&y| {
        let middle = (x0 + 0.35 * s) as i32..(x0 + 0.5 * s) as i32;
        known(y) && cover.mean_in(middle, y..y + 1) <= WHITE
    });
    // A stem goes on.
    let ends = left.1 <= rows.clone().rev().find(|&y| known(y))?;
    let fits = LENGTH.contains(&length)
        && ends
        && (right.1 - left.1).abs() as f32 <= PLAY * s
        && (right.0 - left.0) as f32 >= MIN_BEYOND * s
        && paper.count() as f32 >= MIN_PAPER * s;
    let middle = (right.0 + right.1) as f32 / 2.0;
    fits.then(|| ((view.step_y(0) - middle) / (0.5 * s)).round() as i32)
}

/// Is this poor sharp or natural two signs above each other, such as the digits for two fingers? The strokes of one go
/// through its middle.
fn is_two_signs(sign: &Accidental, view: &CleanStaff) -> bool {
    /// Height of the gap in staff spacings, and the darkness of its paper
    const GAP: f32 = 0.25;
    const PAPER: f32 = 0.03;
    let [left, top, right, bottom] = sign.view;
    let (middle, reach) = ((top + bottom) / 2.0, 0.2 * (bottom - top));
    let columns = left as i32..right as i32 + 1;
    let inside = |y: &i32| (0..view.cover.height() as i32).contains(y);
    // Is there paper? At the height of a line, nobody knows.
    let rows = ((middle - reach) as i32..(middle + reach) as i32).filter(inside);
    let rows: Vec<Option<bool>> = rows
        .map(|y| {
            let known = view.cover.known(y as usize);
            known.then(|| view.cover.mean_in(columns.clone(), y..y + 1) < PAPER)
        })
        .collect();
    let gap = (GAP * view.spacing).round() as usize;
    let is_gap = |w: &[Option<bool>]| !w.contains(&Some(false)) && 2 * w.iter().flatten().count() > w.len();
    sign.kind != AccidentalKind::Flat && sign.score < CERTAIN && rows.windows(gap).any(is_gap)
}

/// Is this flat the stem of a note with a flag below it? Then a head touches the upper end of the stroke from the right.
fn is_flag(sign: &Accidental, view: &CleanStaff) -> bool {
    const MIN_HEAD: f32 = 0.7;
    let (s, cover) = (view.spacing, &view.cover);
    let [left, top, ..] = sign.view;
    let beside = (left + 0.35 * s) as i32..(left + 0.95 * s) as i32;
    let head = (0..9).any(|k| {
        let y = top - (1.1 - 0.15 * k as f32) * s;
        cover.mean_in(beside.clone(), y as i32..(y + 0.5 * s) as i32) >= MIN_HEAD
    });
    sign.kind == AccidentalKind::Flat && head
}

/// Does this sign reach out of the view, so that nobody knows whether it fits there? Then it belongs to another staff.
fn is_beyond(sign: &Accidental, view: &CleanStaff) -> bool {
    const MAX_BEYOND: f32 = 0.5;
    let beyond = (-sign.view[1]).max(sign.view[3] - view.cover.height() as f32);
    sign.score < CERTAIN && beyond > MAX_BEYOND * view.spacing
}

/// Are the two strokes of this poor natural the right one of a sign and the stem of the note behind it? Then there are
/// no bars between them, and a head at the right side.
fn is_stroke_before_stem(sign: &Accidental, view: &CleanStaff) -> bool {
    const MAX_BARS: f32 = 0.12;
    const MIN_HEAD: f32 = 0.85;
    let s = view.spacing;
    let [left, top, right, bottom] = sign.view;
    let between = (left + 0.3 * s) as i32..(right - 0.2 * s) as i32;
    let empty = || view.cover.mean_in(between, top as i32..bottom as i32) <= MAX_BARS;
    let area = spans((0.3 * s) as i32, |dx, dy| dx.abs() <= 0.3 * s && dy.abs() <= 0.2 * s);
    let head = || {
        let mut middles = (0..).map(|k| top + 0.1 * k as f32 * s).take_while(|y| *y < bottom);
        middles.any(|y| view.cover_solid.mean(right + 0.6 * s, y, &area) >= MIN_HEAD)
    };
    sign.kind == AccidentalKind::Natural && sign.score < CERTAIN && empty() && head()
}

/// Is this poor sharp a head on its stem, whose ledger lines look like the bars of the sign? Nothing in a sharp is as
/// thick as a head.
pub(crate) fn is_head_on_ledgers(sign: &Accidental, view: &CleanStaff) -> bool {
    const MIN_HEAD: f32 = 0.85;
    let (s, cover) = (view.spacing, &view.cover);
    let [left, top, right, bottom] = sign.view;
    let head = || {
        let steps = |from: f32, to: f32| {
            (0..)
                .map(move |k| from + 0.1 * k as f32 * s)
                .take_while(move |v| *v < to)
        };
        steps(left - 0.2 * s, right - 0.4 * s).any(|x| {
            steps(top, bottom).any(|y| {
                let (columns, rows) = (x as i32..(x + 0.6 * s) as i32, y as i32..(y + 0.5 * s) as i32);
                cover.mean_in(columns, rows) >= MIN_HEAD
            })
        })
    };
    let poor = sign.kind == AccidentalKind::Sharp && sign.score < CERTAIN && !sign.manual;
    poor && sign.step.abs() >= 8 && !view.written && !view.is_coarse() && head()
}

/// Drops the poor signs that are a rest: the ink of a blurred quarter rest resembles a sharp.
pub(crate) fn without_rests(signs: &mut Vec<Accidental>, rests: &[Rest]) {
    signs.retain(|a| {
        let is_rest = |r: &Rest| r.staff == a.staff && r.score > a.score && r.contains(a.x, a.y);
        a.manual || a.score >= CERTAIN || !rests.iter().any(is_rest)
    });
}

/// Is this flat the stem of a note followed by its dot? Then a head touches the stroke from the left, and the bowl does
/// not touch it.
pub(crate) fn is_dotted_note(sign: &Accidental, view: &CleanStaff) -> bool {
    const MIN_HEAD: f32 = 0.6;
    const MAX_BOWL: f32 = 0.08;
    let (s, cover) = (view.spacing, &view.cover);
    let [left, _, right, bottom] = sign.view;
    let beside = (left - 0.5 * s) as i32..(left - 0.05 * s) as i32;
    let head = (0..9).any(|k| {
        let y = bottom - (1.4 - 0.15 * k as f32) * s;
        cover.mean_in(beside.clone(), y as i32..(y + 0.5 * s) as i32) >= MIN_HEAD
    });
    let bowl = (bottom - 1.3 * s) as i32..bottom as i32;
    let mut columns = (left + 0.15 * s) as i32..(right - 0.15 * s) as i32;
    sign.kind == AccidentalKind::Flat && head && columns.any(|x| cover.mean_in(x..x + 1, bowl.clone()) <= MAX_BOWL)
}

pub(crate) const KINDS: [AccidentalKind; 3] = [AccidentalKind::Flat, AccidentalKind::Natural, AccidentalKind::Sharp];

/// Shapes of flat, natural and sharp.
/// Minimum quality of a sign, and of one that is certain for another reason.
const MIN_SCORE: f32 = 0.312;
const MIN_PALE: f32 = 0.24;
/// Signs with this quality explain ink beside a head.
pub(crate) const CERTAIN: f32 = 0.45;
/// Old prints have larger signs.
const LARGE: f32 = 1.12;

pub(crate) fn shapes() -> Shapes {
    with_ends(true, MIN_SCORE)
}

/// `ends`: the strokes may not go on above and below.
fn with_ends(ends: bool, min: f32) -> Shapes {
    Shapes::new(&symbols(ends, min))
}

fn symbols(ends: bool, min: f32) -> [Symbol; 3] {
    KINDS.map(|k| {
        let (origin, rows) = match k {
            AccidentalKind::Flat => (glyphs::FLAT.0, &glyphs::FLAT.1[..]),
            AccidentalKind::Natural => (glyphs::NATURAL.0, &glyphs::NATURAL.1[..]),
            _ => (glyphs::SHARP.0, &glyphs::SHARP.1[..]),
        };
        // The hole of a flat, the square of a natural or sharp.
        Symbol {
            origin,
            rows,
            open: true,
            ends,
            min,
            bonus: 0.0,
            floats: false,
        }
    })
}

/// Flats with a shorter stroke, as in some old prints
pub(crate) fn short_flats() -> Shapes {
    /// Rows of the shape that are missing at the upper end
    const MISSING: usize = 11;
    let [flat, ..] = symbols(true, MIN_SCORE);
    Shapes::new(&[Symbol {
        origin: flat.origin - MISSING as f32,
        rows: &flat.rows[MISSING..],
        ..flat
    }])
}

/// Flats without the part of their stroke beside the bowl and the left side of the bowl
fn torn_flats() -> Shapes {
    /// First row without the left half
    const FROM: usize = 23;
    const HALF: usize = 8;
    static ROWS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
        let torn = |r: &str| &*format!("{}{}", ".".repeat(HALF), &r[HALF..]).leak();
        let rows = glyphs::FLAT.1.iter().enumerate();
        rows.map(|(i, r)| if i < FROM { *r } else { torn(r) }).collect()
    });
    let [flat, ..] = symbols(true, MIN_SCORE);
    Shapes::new(&[Symbol { rows: &ROWS, ..flat }])
}

fn on_staff(staff: &CleanStaff, shapes: &Shapes, index: usize, bars: &[Barline]) -> Vec<Accidental> {
    let reach = (staff.ink.height() as f32 / staff.spacing) as i32 - 2;
    let found = shapes::find(staff, shapes, -reach..=reach, bars);
    found.into_iter().map(|m| Accidental::new(m, staff, index)).collect()
}

/// Shapes of the signs of grace notes and cue notes.
pub(crate) fn small_signs() -> Shapes {
    Shapes::with_sizes(&symbols(true, MIN_SCORE), 0.75, &[0.68, 0.75, 0.82])
}

/// Finds the signs of grace notes, which are as small as these. A slur from a grace note can touch the sign of its main
/// note. Their stems are not the stroke of a flat.
pub(crate) fn complete_at_graces(staves: &[CleanStaff], signs: &mut Vec<Accidental>, heads: &[NoteHead]) {
    const MIN_SURE: f32 = 0.45;
    /// A small sharp loses its thin strokes in blurred scans, but nothing else looks like it there.
    const MIN_SHARP: f32 = 0.25;
    /// Largest distance of a sign with another one between it and its head, in staff spacings
    const MAX_FAR: f32 = 3.2;
    let is_small = |h: &NoteHead| h.size < 0.9 && h.stem.is_some() && !h.manual;
    if !heads.iter().any(is_small) {
        return;
    }
    let small = Shapes::with_sizes(&symbols(true, MIN_SCORE), 0.75, &[0.6, 0.68, 0.75, 0.82]);
    let usual = Shapes::new(&symbols(false, MIN_SCORE));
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
            // A slur that touches a sharp makes it look like a natural.
            if to <= from || signs.iter().any(|a| near(a) && (a.manual || a.score >= MIN_SURE)) {
                continue;
            }
            let columns = from as i32..to as i32;
            let found = KINDS
                .iter()
                .filter_map(|&k| best_sign(staff, shapes, k, h.step, MIN_SHARP, columns.clone()));
            let found = found.max_by(|a, b| a.score.total_cmp(&b.score)).filter(|a| {
                let min = match a.kind {
                    AccidentalKind::Sharp if is_small(h) => MIN_SHARP,
                    _ => MIN_SURE,
                };
                a.score >= min
            });
            let found = found.map(|mut a| {
                if is_small(h) && a.kind == AccidentalKind::Natural {
                    tell_natural(&mut a, staff);
                }
                a
            });
            let tiny = || tiny_sharp(staff, h.view, h.step).or_else(|| bars_of_tiny_sharp(staff, h.view, h.step));
            let found = found.or_else(|| is_small(h).then(tiny).flatten());
            // The sign of another voice can stand between them.
            let between = |a: &Accidental| {
                let middle = (a.view[0] + a.view[2]) / 2.0;
                let rows = a.view[1] - 0.5 * s..a.view[3] + 0.5 * s;
                a.staff == i && (0.7 * s..2.2 * s).contains(&(x - middle)) && rows.contains(&h.view.1)
            };
            let found = found.or_else(|| {
                let other = signs.iter().find(|a| is_small(h) && a.step != h.step && between(a))?;
                let columns = (x - MAX_FAR * s) as i32..(other.view[0] - 0.2 * s) as i32;
                let all = KINDS
                    .iter()
                    .filter_map(|&k| best_sign(staff, &small, k, h.step, MIN_SURE, columns.clone()));
                all.max_by(|a, b| a.score.total_cmp(&b.score))
            });
            if let Some(best) = found.filter(|b| !signs.iter().any(|a| near(a) && a.score >= b.score)) {
                signs.retain(|a| !near(a));
                signs.push(Accidental { staff: i, ..best });
            }
        }
    }
}

/// The sharps of the smallest notes are printed much lower than the usual ones, but hardly narrower: two short strokes with
/// two bars across them, right before the head.
fn tiny_sharp(staff: &CleanStaff, (head, middle): (f32, f32), step: i32) -> Option<Accidental> {
    const MIN_STROKE: f32 = 0.85;
    const MIN_BAR: f32 = 0.55;
    const MAX_PAPER: f32 = 0.35;
    let (s, cover) = (staff.spacing, &staff.cover);
    let (width, height) = (cover.width() as i32, cover.height() as i32);
    let rows = |from: f32, to: f32| {
        let rows = ((middle + from * s) as i32).max(0)..((middle + to * s) as i32 + 1).min(height);
        rows.filter(|&y| cover.known(y as usize))
    };
    let row = |x0: f32, x1: f32, y: i32| {
        cover.mean_in(
            x0.round() as i32..(x1.round() as i32).max(x0.round() as i32 + 1),
            y..y + 1,
        )
    };
    let stroke = |x: f32| {
        let dark = |y: &i32| (-1..=1).any(|d| cover.at((x as i32 + d) as usize, *y as usize) >= 0.4);
        let all = rows(-0.7, 0.7).count();
        all > 0 && rows(-0.7, 0.7).filter(dark).count() as f32 >= MIN_STROKE * all as f32
    };
    let fits = |x: f32, gap: f32| -> Option<f32> {
        let (left, right) = (x - gap * s / 2.0, x + gap * s / 2.0);
        if left < 0.4 * s || right + 0.4 * s >= width as f32 || !stroke(left) || !stroke(right) {
            return None;
        }
        let inside = |y: i32| row(left + 2.0, right - 1.0, y);
        // The bars reach beyond the strokes.
        let bar = |y: i32| {
            let ends = [(left - 0.2 * s, left - 1.0), (right + 2.0, right + 0.2 * s)];
            inside(y).min(ends.map(|(a, b)| row(a, b, y)).into_iter().fold(0.0, f32::max))
        };
        let best = |from: f32, to: f32| rows(from, to).map(bar).fold(0.0, f32::max);
        let bars = best(-0.6, -0.1).min(best(0.1, 0.6));
        let hole = rows(-0.25, 0.25).map(inside).fold(1.0, f32::min);
        // The strokes do not go on above and below, unlike stems. A beam there is dark between them as well.
        let goes_on = |x: f32, from: f32, to: f32| {
            let dark = |y: i32| (-1..=1).any(|d| cover.at((x as i32 + d) as usize, y as usize) >= 0.4);
            let all = rows(from, to).count().max(1) as f32;
            rows(from, to).filter(|&y| dark(y) && inside(y) < 0.4).count() as f32 / all
        };
        let ends = [
            (left, -1.7, -1.3),
            (right, -1.7, -1.3),
            (left, 1.3, 1.7),
            (right, 1.3, 1.7),
        ];
        let free = ends
            .map(|(x, from, to)| goes_on(x, from, to))
            .into_iter()
            .fold(0.0, f32::max);
        (bars >= MIN_BAR && hole <= MAX_PAPER && free <= MAX_PAPER).then_some(bars - hole)
    };
    let places = (0..)
        .map(|k| head - (0.65 + 0.05 * k as f32) * s)
        .take_while(|x| *x > head - 1.4 * s);
    let all = places.flat_map(|x| [0.32, 0.36, 0.4, 0.44, 0.48].map(|gap| (x, gap)));
    let found = all.filter_map(|(x, gap)| Some((x, fits(x, gap)?)));
    let (x, _) = found.max_by(|a, b| a.1.total_cmp(&b.1))?;
    sharp_at(staff, (x, middle), step)
}

fn sharp_at(staff: &CleanStaff, (x, y): (f32, f32), step: i32) -> Option<Accidental> {
    const SCORE: f32 = 0.4;
    let s = staff.spacing;
    let sign = Match {
        symbol: KINDS.iter().position(|&k| k == AccidentalKind::Sharp)?,
        step,
        x,
        y,
        half_width: 0.35 * s,
        above: s,
        below: s,
        score: SCORE,
        ink: 1.0,
        small: true,
    };
    Some(Accidental::new(sign, staff, 0))
}

/// The same if hardly more than its two thick bars is left: both are short and rise to the right, with a trace of a stroke
/// between them. No line ends right beside a small head like this.
fn bars_of_tiny_sharp(staff: &CleanStaff, (head, middle): (f32, f32), step: i32) -> Option<Accidental> {
    /// Half the length of the bars, and how much they rise on this way
    const HALF: f32 = 0.22;
    const RISES: [f32; 4] = [0.05, 0.1, 0.15, 0.2];
    const MIN_BAR: f32 = 0.8;
    const MAX_PAPER: f32 = 0.2;
    /// Coverage of the stroke, and how much darker it is than the space beside it
    const MIN_STROKE: f32 = 0.2;
    const CONTRAST: f32 = 0.12;
    let (s, cover) = (staff.spacing, &staff.cover);
    let at = |x: f32, y: f32| {
        let inside = x >= 0.0 && y >= 0.0 && x < cover.width() as f32 && y < cover.height() as f32;
        if inside { cover.at(x as usize, y as usize) } else { 1.0 }
    };
    // Mean coverage of a piece of the line through `x` and `y` that rises like this
    let mean = |piece: Range<f32>, (x, y): (f32, f32), rise: f32| {
        let count = ((piece.end - piece.start) * s).ceil().max(1.0) as usize;
        let columns = (0..count).map(|k| piece.start * s + k as f32);
        columns.map(|d| at(x + d, y - rise / HALF * d)).sum::<f32>() / count as f32
    };
    let bar = |x: f32, y: f32, rise: f32| mean(-HALF..HALF, (x, y), rise);
    // White above and below them and at their ends, even if these rise a little more or less?
    let paper = |x: f32, (upper, lower): (f32, f32), rise: f32| {
        let end = |y: f32| mean(-0.55..-0.45, (x, y), rise).max(mean(0.45..0.55, (x, y), rise));
        let ends = [upper, lower]
            .into_iter()
            .flat_map(|y| (-2..=2).map(move |k| y + 0.075 * k as f32 * s));
        let beyond = bar(x, upper - 0.45 * s, rise).max(bar(x, lower + 0.45 * s, rise));
        ends.map(end).fold(beyond, f32::max)
    };
    let mut best: Option<(f32, f32, (f32, f32), f32)> = None;
    for x in (0..15).map(|k| head - (0.65 + 0.05 * k as f32) * s) {
        for y in (-5..=5).map(|k| middle + 0.05 * k as f32 * s) {
            // Half the distance between the bars
            for half in (0..6).map(|k| (0.275 + 0.025 * k as f32) * s) {
                for rise in RISES {
                    let bars = (y - half, y + half);
                    let dark = bar(x, bars.0, rise).min(bar(x, bars.1, rise));
                    if dark < MIN_BAR || best.is_some_and(|b| b.0 >= dark) {
                        continue;
                    }
                    let white = paper(x, bars, rise);
                    if white <= MAX_PAPER && best.is_none_or(|b| b.0 < dark - white) {
                        best = Some((dark - white, x, bars, rise));
                    }
                }
            }
        }
    }
    let (_, x, bars, rise) = best?;
    // Between them, in columns that lean like them
    let y = (bars.0 + bars.1) / 2.0;
    let column = |d: f32| {
        let rows = [-0.075, -0.025, 0.025, 0.075].map(|k| at(x + d, y + k * s - rise / HALF * d));
        rows.iter().sum::<f32>() / rows.len() as f32
    };
    let columns = (0..(2.0 * HALF * s) as usize).map(|k| column(k as f32 - HALF * s));
    let (least, most) = columns.fold((1.0f32, 0.0f32), |a, v| (a.0.min(v), a.1.max(v)));
    let stroke = most >= MIN_STROKE && most - least >= CONTRAST && least <= MAX_PAPER;
    stroke.then(|| sharp_at(staff, (x, middle), step))?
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
    pub(crate) fn new(m: Match, staff: &CleanStaff, index: usize) -> Self {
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

/// Row of the pitch and shape of a sign.
pub(crate) fn drawing(kind: AccidentalKind) -> (f32, &'static [&'static str]) {
    let symbol = &symbols(true, MIN_SCORE)[kind as usize];
    (symbol.origin, symbol.rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::Drawing;

    #[test]
    fn low_sharp_before_a_tiny_note() {
        use crate::drawing::SPACING;
        let found = |bars: &[f32], length: f32| {
            let mut page = Drawing::staff();
            page.head(700.0, 1, 0.55);
            let (x, y) = (700.0 - 0.95 * SPACING, page.y(1));
            for d in [-0.2, 0.2] {
                let x = x + d * SPACING;
                page.line((x, y - length * SPACING), (x, y + length * SPACING), 1.6);
            }
            for d in bars {
                let (a, b) = (x - 0.42 * SPACING, x + 0.42 * SPACING);
                page.line((a, y + (d + 0.05) * SPACING), (b, y + (d - 0.05) * SPACING), 3.0);
            }
            let view = page.views().remove(0);
            let head = view.geometry.from_page(700.0, y);
            tiny_sharp(&view, head, 1).map(|a| (a.step, a.kind))
        };
        assert_eq!(found(&[-0.32, 0.32], 0.95), Some((1, AccidentalKind::Sharp)));
        // A stroke, two stems and an H
        assert_eq!(found(&[], 0.95), None);
        assert_eq!(found(&[-0.32, 0.32], 3.0), None);
        assert_eq!(found(&[0.0], 0.95), None);
    }

    #[test]
    fn worn_sharp_before_a_tiny_note() {
        use crate::drawing::SPACING;
        let found = |bars: &[f32], rise: f32, half: f32, stroke: bool| {
            let mut page = Drawing::staff();
            page.head(700.0, 5, 0.55);
            let (x, y) = (700.0 - 0.95 * SPACING, page.y(5));
            if stroke {
                let x = x + 0.15 * SPACING;
                page.pale(100, |p| p.line((x, y - 0.3 * SPACING), (x, y + 0.3 * SPACING), 2.0));
            }
            for d in bars {
                let (a, b) = (x - half * SPACING, x + half * SPACING);
                let y = y + d * SPACING;
                page.line((a, y + rise * SPACING), (b, y - rise * SPACING), 4.0);
            }
            let view = page.views().remove(0);
            let head = view.geometry.from_page(700.0, y);
            assert!(tiny_sharp(&view, head, 5).is_none());
            bars_of_tiny_sharp(&view, head, 5).map(|a| (a.step, a.kind))
        };
        let both = [-0.33, 0.33];
        assert_eq!(found(&both, 0.12, 0.27, true), Some((5, AccidentalKind::Sharp)));
        // No trace of a stroke, falling lines, longer lines, a single bar
        assert_eq!(found(&both, 0.12, 0.27, false), None);
        assert_eq!(found(&both, -0.12, 0.27, true), None);
        assert_eq!(found(&both, 0.27, 0.6, true), None);
        assert_eq!(found(&both[..1], 0.12, 0.27, true), None);
    }

    #[test]
    fn sharp_of_a_small_note_with_pale_strokes() {
        use crate::Known;
        use crate::drawing::SPACING;
        let found = |gray: u8, bars: usize| {
            let mut page = Drawing::staff();
            page.head(700.0, -4, 0.7);
            page.stem(700.0, -4, 0.7, page.y(2));
            let views = page.views();
            let heads = crate::heads::detect_heads(&views, &Known::default());
            assert!(heads.len() == 1 && heads[0].size < 0.9);
            let (x, y, s) = (700.0 - 1.1 * SPACING, page.y(-4), SPACING);
            page.pale(gray, |page| {
                for d in [-0.17, 0.17] {
                    page.line((x + d * s, y - 1.1 * s), (x + d * s, y + 1.1 * s), 2.0);
                }
            });
            for d in &[-0.33, 0.33][..bars] {
                let y = y + d * s;
                page.line((x - 0.3 * s, y + 0.05 * s), (x + 0.3 * s, y - 0.05 * s), 0.2 * s);
            }
            let mut signs = Vec::new();
            complete_at_graces(&page.views(), &mut signs, &heads);
            signs.iter().map(|a| (a.kind, a.step)).collect::<Vec<_>>()
        };
        assert_eq!(found(130, 2), [(AccidentalKind::Sharp, -4)]);
        assert_eq!(found(130, 0), []);
    }

    #[test]
    fn flat_right_above_a_lower_note() {
        use crate::Known;
        // The flat of a note far above the staff, whose neighbor stands this many steps lower, below the sign
        let found = |lower: i32| {
            let mut page = Drawing::staff();
            for (x, step) in [(500.0, 6 - lower), (534.0, 6)] {
                page.head(x, step, 1.0);
                page.stem(x, step, 1.0, page.y(step - 8));
            }
            let views = page.views();
            let heads = crate::heads::detect_heads(&views, &Known::default());
            assert_eq!(heads.len(), 2);
            page.sign(AccidentalKind::Flat, 506.0, 6, 1.0);
            let mut signs = Vec::new();
            add_expected(&heads, &page.views(), &[], &mut signs, false);
            signs.iter().map(|a| (a.kind, a.step)).collect::<Vec<_>>()
        };
        assert_eq!(found(3), [(AccidentalKind::Flat, 6)]);
        assert_eq!(found(2), []);
    }

    #[test]
    fn sign_of_a_small_note_before_that_of_another_voice() {
        use crate::drawing::SPACING;
        use crate::heads::Known;
        let found = |distance: f32| {
            let mut page = Drawing::staff();
            page.head(700.0, 1, 1.0);
            page.stem(700.0, 1, 1.0, page.y(8));
            page.head(700.0, -4, 0.75);
            page.stem(700.0, -4, 0.75, page.y(-10));
            let views = page.views();
            let heads = crate::detect_heads(&views, &Known::default());
            page.sign(AccidentalKind::Natural, 700.0 - 1.5 * SPACING, -1, 1.0);
            page.sign(AccidentalKind::Sharp, 700.0 - distance * SPACING, -4, 0.75);
            let views = page.views();
            let mut signs = on_staff(&views[0], &Shapes::new(&symbols(false, MIN_SCORE)), 0, &[]);
            signs.retain(|a| a.kind == AccidentalKind::Natural);
            assert_eq!(signs.len(), 1);
            complete_at_graces(&views, &mut signs, &heads);
            signs
                .iter()
                .filter(|a| a.step == -4)
                .map(|a| a.kind)
                .collect::<Vec<_>>()
        };
        assert_eq!(found(2.6), [AccidentalKind::Sharp]);
        // It belongs to something else.
        assert!(found(4.5).is_empty());
    }

    #[test]
    fn stairs_of_signs_before_a_chord() {
        use crate::drawing::SPACING;
        let found = |faint: bool| {
            let mut page = Drawing::staff();
            for step in [-3, -1, 1] {
                page.head(600.0, step, 1.0);
            }
            page.stem(600.0, -3, 1.0, page.y(8));
            page.sign(AccidentalKind::Sharp, 600.0 - 1.5 * SPACING, 1, 1.0);
            let x = 600.0 - 2.6 * SPACING;
            if faint {
                // A barline right before it
                page.sign(AccidentalKind::Sharp, x, -3, 1.0);
                page.line((x - 14.0, page.y(6)), (x - 14.0, page.y(-6)), 3.0);
            }
            let views = page.views();
            let mut signs = detect_accidentals(&views, &[], false);
            signs.retain(|a| a.step == 1);
            let mut heads = crate::heads::detect_heads(&views, &Default::default());
            add_in_chords(&mut heads, &views, &mut signs);
            signs.iter().map(|a| (a.step, a.kind)).collect::<Vec<_>>()
        };
        let sharp = AccidentalKind::Sharp;
        assert_eq!(found(true), [(1, sharp), (-3, sharp)]);
        assert_eq!(found(false), [(1, sharp)]);
    }

    #[test]
    fn stem_right_behind_a_natural() {
        use crate::drawing::SPACING;
        let mut page = Drawing::staff();
        page.sign(AccidentalKind::Natural, 500.0, 1, 1.0);
        page.head(500.0 + 1.3 * SPACING, 1, 1.0);
        let view = &page.views()[0];
        let sign = Accidental {
            score: 0.38,
            ..fitted(view, AccidentalKind::Natural)
        };
        assert!(!is_stroke_before_stem(&sign, view));
        let above = Accidental {
            view: [100.0, -20.0, 113.0, 30.0],
            ..sign
        };
        assert!(is_beyond(&above, view) && !is_beyond(&sign, view));
        // The right stroke of a sign and a half note
        let mut page = Drawing::staff();
        let x = 500.0;
        page.line((x, page.y(-4)), (x, page.y(-4) + 2.4 * SPACING), 3.0);
        page.hollow_head(x + 1.2 * SPACING, -5);
        page.stem(x + 1.2 * SPACING, -5, 1.0, page.y(-11));
        let view = &page.views()[0];
        let natural = |score: f32| {
            let (x, _) = view.geometry.from_page(x, page.y(-5));
            let (y, s) = (view.step_y(-7), view.spacing);
            Accidental {
                score,
                view: [x, y - 1.45 * s, x + 0.65 * s, y + 1.45 * s],
                ..sign
            }
        };
        assert!(is_stroke_before_stem(&natural(0.38), view));
        assert!(!is_stroke_before_stem(&natural(0.6), view));
    }

    #[test]
    fn double_accidentals() {
        let found = |step: i32, double: bool, flats: bool| {
            let mut page = Drawing::staff();
            page.head(400.0, step, 1.0);
            page.stem(400.0, step, 1.0, page.y(step) - 70.0);
            let (x, y, r) = (365.0, page.y(step), 0.42 * crate::drawing::SPACING);
            if double {
                page.line((x - r, y - r), (x + r, y + r), 5.0);
                page.line((x + r, y - r), (x - r, y + r), 5.0);
            }
            if flats {
                page.sign(AccidentalKind::Flat, 352.0, step, 1.0);
                page.sign(AccidentalKind::Flat, 368.0, step, 1.0);
            }
            let page = crate::recognize(page.image());
            page.heads.iter().map(|h| h.accidental).collect::<Vec<_>>()
        };
        for step in [-3, 0, 4, 5] {
            assert_eq!(
                found(step, true, false),
                [Some(AccidentalKind::DoubleSharp)],
                "step {step}"
            );
        }
        // The end of two beams with a stem encloses paper, too.
        let mut page = Drawing::staff();
        page.head(400.0, 1, 1.0);
        page.stem(400.0, 1, 1.0, page.y(1) - 70.0);
        for step in [2, 0] {
            page.line((300.0, page.y(step)), (372.0, page.y(step)), 9.0);
        }
        page.line((370.0, page.y(2)), (370.0, page.y(-5)), 3.0);
        let mut signs = Vec::new();
        let views = page.views();
        add_double_sharps(
            &crate::heads::detect_heads(&views, &Default::default()),
            &views,
            &mut signs,
        );
        assert_eq!(signs, []);
        assert_eq!(found(1, false, true), [Some(AccidentalKind::DoubleFlat)]);
        assert_eq!(found(1, false, false), [None]);
    }

    #[test]
    fn strokes_of_a_sharp_go_on_at_both_ends() {
        let mut page = Drawing::staff();
        page.sign(AccidentalKind::Sharp, 300.0, 1, 1.0);
        page.sign(AccidentalKind::Natural, 500.0, 1, 1.0);
        let view = &page.views()[0];
        let signs = detect_accidentals(std::slice::from_ref(view), &[], false);
        let kinds = signs.iter().map(|sign| {
            let mut sign = Accidental {
                kind: AccidentalKind::Natural,
                ..*sign
            };
            tell_natural(&mut sign, view);
            sign.kind
        });
        let kinds: Vec<AccidentalKind> = kinds.collect();
        assert_eq!(kinds, [AccidentalKind::Sharp, AccidentalKind::Natural]);
    }

    #[test]
    fn old_prints_have_larger_signs() {
        use AccidentalKind::{Flat, Natural, Sharp};
        let signs = [Flat, Natural, Sharp]
            .map(|k| [-3, 0, 1, 4].map(|step| (k, step)))
            .concat();
        for size in [1.0, 1.13] {
            let mut page = Drawing::staff();
            for (i, &(kind, step)) in signs.iter().enumerate() {
                page.sign(kind, 200.0 + 95.0 * i as f32, step, size);
            }
            let found = detect_accidentals(&page.views(), &[], true);
            let found: Vec<_> = found.iter().map(|a| (a.kind, a.step)).collect();
            assert_eq!(found, signs, "size {size}");
        }
    }

    /// This kind of sign at step 1 of the page, as well as it fits.
    fn fitted(view: &CleanStaff, kind: AccidentalKind) -> Accidental {
        let size = view.staff.spacing_at(400.0) / crate::drawing::SPACING;
        let column = |x: f32| view.geometry.from_page(x * size, 300.0 * size).0 as i32;
        let columns = column(480.0)..column(520.0);
        let m = shapes().best_above(0.0, view, kind as usize, 1, columns);
        Accidental::new(m.unwrap(), view, 0)
    }

    #[test]
    fn expected_sharp_is_no_pair_of_signs() {
        // A pale sharp in front of a note, whole or with a gap in its middle
        let found = |gap: f32| {
            let mut page = Drawing::staff();
            page.head(500.0, 1, 1.0);
            page.stem(500.0, 1, 1.0, page.y(1) - 65.0);
            page.pale_symbol(drawing(AccidentalKind::Sharp), 471.0, 1, 1.0, 100);
            if gap > 0.0 {
                let y = page.y(1);
                page.pale(255, |page| page.line((460.0, y), (482.0, y), gap));
            }
            let views = page.views();
            let heads = crate::heads::detect_heads(&views, &crate::Known::default());
            let mut signs = Vec::new();
            add_expected(&heads, &views, &[], &mut signs, false);
            signs.iter().map(|a| a.kind).collect::<Vec<_>>()
        };
        assert_eq!(found(0.0), [AccidentalKind::Sharp]);
        assert_eq!(found(8.0), []);
    }

    #[test]
    fn two_digits_are_no_sharp() {
        const HEIGHT: f32 = 17.0;
        let mut page = Drawing::staff();
        let digits = &crate::letters::fonts()[0];
        for (char, d) in [('4', -0.65), ('2', 0.65)] {
            let digit = digits.iter().find(|l| l.char == char).expect("a digit");
            page.print(digit, (500.0, page.y(1) + d * HEIGHT), HEIGHT);
        }
        for kind in [AccidentalKind::Sharp, AccidentalKind::Natural] {
            let mut own = Drawing::staff();
            own.pale_symbol(drawing(kind), 500.0, 1, 1.0, 100);
            let view = &own.views()[0];
            let sign = Accidental {
                score: CERTAIN - 0.01,
                ..fitted(view, kind)
            };
            assert!(!is_two_signs(&sign, view));
            assert!(is_two_signs(&sign, &page.views()[0]));
        }
    }

    #[test]
    fn natural_that_looks_like_a_flat() {
        for kind in [AccidentalKind::Natural, AccidentalKind::Flat] {
            let mut page = Drawing::staff();
            page.sign(kind, 500.0, 1, 1.0);
            let view = &page.views()[0];
            let mut sign = fitted(view, AccidentalKind::Flat);
            tell_natural(&mut sign, view);
            assert_eq!(sign.kind, kind);
        }
        // The stem of a note with the dots of two voices
        let mut page = Drawing::staff();
        page.line((490.0, page.y(6)), (490.0, page.y(0)), 3.0);
        for step in [-1, 1] {
            page.line((504.0, page.y(step)), (504.0, page.y(step)), 8.0);
        }
        let view = &page.views()[0];
        let mut sign = fitted(view, AccidentalKind::Flat);
        assert!(!tell_natural(&mut sign, view));
    }

    #[test]
    fn natural_with_a_short_right_stroke() {
        use crate::drawing::SPACING;
        // A natural whose right stroke ends so far below its middle, taken for a flat one step lower. The strokes of
        // something else go on.
        let read = |end: f32| {
            let mut page = Drawing::staff();
            let (x, y, side) = (500.0, page.y(2), 0.38 * SPACING);
            let begin = if end > 1.0 { 0.2 } else { 0.8 };
            page.line(
                (x - side, y - 1.9 * SPACING),
                (x - side, y + end.max(0.9) * SPACING),
                4.0,
            );
            page.line((x + side, y - begin * SPACING), (x + side, y + end * SPACING), 4.0);
            for y in [y - 0.6 * SPACING, y + end.min(0.6) * SPACING] {
                page.line((x - side, y), (x + side, y), 0.35 * SPACING);
            }
            let mut flat = Drawing::staff();
            flat.sign(AccidentalKind::Flat, x, 1, 1.0);
            let mut sign = fitted(&flat.views()[0], AccidentalKind::Flat);
            let view = &page.views()[0];
            sign.score = 0.39;
            tell_natural(&mut sign, view);
            (sign.kind, sign.step)
        };
        assert_eq!(read(0.9), (AccidentalKind::Natural, 2));
        assert_eq!(read(0.3), (AccidentalKind::Flat, 1));
        assert_eq!(read(3.0), (AccidentalKind::Flat, 1));
    }

    #[test]
    fn natural_with_a_worn_lower_end() {
        use crate::drawing::SPACING;
        // How far each stroke goes on above and below the middle
        let kind = |left: [f32; 2], right: [f32; 2]| {
            let mut page = Drawing::staff();
            let (x, y, side) = (500.0, page.y(1), 0.3 * SPACING);
            for (x, [above, below]) in [(x - side, left), (x + side, right)] {
                page.line((x, y - above * SPACING), (x, y + below * SPACING), 3.0);
            }
            for y in [y - 0.5 * SPACING, y + 0.5 * SPACING] {
                page.line((x - side, y), (x + side, y), 0.35 * SPACING);
            }
            let view = &page.views_with(11.4)[0];
            let mut sign = fitted(view, AccidentalKind::Sharp);
            tell_natural(&mut sign, view);
            sign.kind
        };
        assert_eq!(kind([1.4, 0.5], [0.4, 0.9]), AccidentalKind::Natural);
        assert_eq!(kind([1.4, 0.5], [0.4, 0.5]), AccidentalKind::Sharp);
        assert_eq!(kind([1.4, 0.9], [1.4, 0.9]), AccidentalKind::Sharp);
    }

    #[test]
    fn one_end_of_a_blurred_sign_tells_enough() {
        use crate::drawing::SPACING;
        use AccidentalKind::{Flat, Natural, Sharp};
        // How far each stroke goes on above and below the middle, where the right one has a gap
        let kind = |read: AccidentalKind, score: f32, left: [f32; 2], right: [f32; 2]| {
            let mut page = Drawing::staff();
            let (x, y, side) = (500.0, page.y(1), 0.3 * SPACING);
            for (x, gap, [above, below]) in [(x - side, 0.0, left), (x + side, 0.2 * SPACING, right)] {
                page.line((x, y - above * SPACING), (x, y - gap), 3.0);
                page.line((x, y + gap), (x, y + below * SPACING), 3.0);
            }
            for y in [y - 0.5 * SPACING, y + 0.5 * SPACING] {
                page.line((x - side, y), (x + side, y), 0.35 * SPACING);
            }
            let view = &page.views()[0];
            let mut sign = Accidental {
                score,
                ..fitted(view, read)
            };
            tell_natural(&mut sign, view);
            sign.kind
        };
        assert_eq!(kind(Sharp, 0.35, [1.4, 0.5], [1.0, 1.4]), Natural);
        assert_eq!(kind(Sharp, 0.35, [1.4, 1.4], [1.4, 1.4]), Sharp);
        assert_eq!(kind(Flat, 0.35, [1.4, 0.5], [0.5, 1.1]), Natural);
        // The sign fits better.
        assert_eq!(kind(Sharp, 0.6, [1.4, 0.5], [1.0, 1.4]), Sharp);
        assert_eq!(kind(Flat, 0.6, [1.4, 0.5], [0.5, 1.1]), Flat);
    }

    #[test]
    fn flat_without_a_part_of_its_stroke() {
        use crate::Known;
        let expected = |missing: std::ops::Range<usize>, step: i32| {
            let mut page = Drawing::staff();
            let (origin, rows) = drawing(AccidentalKind::Flat);
            let torn: Vec<String> = (rows.iter().enumerate())
                .map(|(i, r)| {
                    let half = if missing.contains(&i) { 8 } else { 0 };
                    format!("{}{}", ".".repeat(half), &r[half..])
                })
                .collect();
            let torn: Vec<&str> = torn.iter().map(String::as_str).collect();
            page.symbol((origin, &torn), 505.0, step, 1.0);
            page.head(540.0, 1, 1.0);
            page.stem(540.0, 1, 1.0, page.y(-6));
            let views = page.views();
            let heads = crate::heads::detect_heads(&views, &Known::default());
            assert_eq!(heads.len(), 1);
            let mut signs = Vec::new();
            add_expected(&heads, &views, &[], &mut signs, false);
            signs.iter().map(|a| (a.kind, a.step)).collect::<Vec<_>>()
        };
        assert_eq!(expected(24..51, 1), [(AccidentalKind::Flat, 1)]);
        assert_eq!(expected(0..51, 1), []);
        assert_eq!(expected(24..51, 4), []);
    }

    #[test]
    fn blurred_sharp_before_its_note() {
        use crate::Known;
        let expected = |gray: u8, stem: bool| {
            let mut page = Drawing::staff();
            let y = page.y(-3);
            page.pale(150, |page| page.line((505.0, y - 30.0), (505.0, y + 30.0), 26.0));
            page.pale_symbol(drawing(AccidentalKind::Sharp), 505.0, -3, 1.0, gray);
            page.head(540.0, -3, 1.0);
            page.stem(540.0, -3, 1.0, page.y(4));
            let views = page.views();
            let mut heads = crate::heads::detect_heads(&views, &Known::default());
            assert_eq!(heads.len(), 1);
            heads[0].stem = heads[0].stem.filter(|_| stem);
            let mut signs = Vec::new();
            add_expected(&heads, &views, &[], &mut signs, false);
            signs.iter().map(|a| (a.kind, a.step)).collect::<Vec<_>>()
        };
        for stem in [true, false] {
            assert_eq!(expected(52, stem), [(AccidentalKind::Sharp, -3)]);
            assert_eq!(expected(100, stem), []);
        }
    }

    #[test]
    fn blurred_sign_far_outside_of_the_staff() {
        use crate::Known;
        use AccidentalKind::{Natural, Sharp};
        let expected = |kinds: &[AccidentalKind], step: i32, gray: u8| {
            let mut page = Drawing::staff();
            let y = page.y(step);
            page.pale(145, |page| page.line((505.0, y - 30.0), (505.0, y + 30.0), 26.0));
            for &kind in kinds {
                page.pale_symbol(drawing(kind), 505.0, step, 1.0, gray);
            }
            page.head(540.0, step, 1.0);
            page.stem(540.0, step, 1.0, page.y(step - 7));
            let views = page.views();
            let heads = crate::heads::detect_heads(&views, &Known::default());
            assert_eq!(heads.len(), 1);
            let mut signs = Vec::new();
            add_expected(&heads, &views, &[], &mut signs, false);
            signs.iter().map(|a| (a.kind, a.step)).collect::<Vec<_>>()
        };
        assert_eq!(expected(&[Natural], 9, 62), [(Natural, 9)]);
        // In the staff, too pale, could be another kind
        assert_eq!(expected(&[Natural], -3, 62), []);
        assert_eq!(expected(&[Natural], 9, 80), []);
        assert_eq!(expected(&[Natural, Sharp], 9, 62), []);
    }

    #[test]
    fn small_sharp_that_looks_like_a_natural() {
        use AccidentalKind::{Natural, Sharp};
        for (kind, size) in [(Sharp, 0.6), (Natural, 0.82)] {
            let mut page = Drawing::staff();
            page.sign(kind, 500.0, 7, size);
            let view = &page.views()[0];
            let x = view.geometry.from_page(500.0, page.y(7)).0 as i32;
            let found = small_signs().best_above(0.0, view, Sharp as usize, 7, x - 8..x + 8);
            let mut sign = Accidental {
                kind: Natural,
                ..Accidental::new(found.unwrap(), view, 0)
            };
            tell_natural(&mut sign, view);
            assert_eq!(sign.kind, kind);
        }
    }

    #[test]
    fn blurred_rest_is_no_sharp() {
        let mut page = Drawing::staff();
        let (origin, rows) = glyphs::REST_QUARTER;
        page.symbol((origin, &rows), 500.0, 0, 1.0);
        let rests = crate::rests::detect_rests(&page.views(), &[], false);
        assert_eq!(rests.len(), 1);
        let mut page = Drawing::staff();
        page.sign(AccidentalKind::Sharp, 500.0, 0, 1.0);
        let signs = detect_accidentals(&page.views(), &[], false);
        let left = |sign: Accidental| {
            let mut signs = vec![sign];
            without_rests(&mut signs, &rests);
            signs.len()
        };
        let poor = Accidental { score: 0.4, ..signs[0] };
        assert_eq!(left(poor), 0);
        // A clear sign, one that was set by hand and one beside the rest
        assert_eq!(left(signs[0]), 1);
        assert_eq!(left(Accidental { manual: true, ..poor }), 1);
        let x = poor.x + 2.0 * crate::drawing::SPACING;
        assert_eq!(left(Accidental { x, ..poor }), 1);
    }

    #[test]
    fn sign_one_step_beside_its_head_far_from_the_staff() {
        use crate::Known;
        let read = |head: i32, sign: i32| {
            let mut page = Drawing::staff();
            page.head(540.0, head, 1.0);
            for step in (6..=head.abs()).step_by(2).map(|k| k * head.signum()) {
                page.line((525.0, page.y(step)), (555.0, page.y(step)), 2.0);
            }
            page.stem(540.0, head, 1.0, page.y(head - 7 * head.signum()));
            let views = page.views();
            let mut heads = crate::heads::detect_heads(&views, &Known::default());
            assert_eq!(heads.len(), 1);
            let mut page = Drawing::staff();
            page.sign(AccidentalKind::Sharp, 505.0, sign, 1.0);
            let signs = detect_accidentals(&page.views(), &[], false);
            assert_eq!(signs.len(), 1);
            let kept = assign_accidentals(&mut heads, signs, &views).len();
            (heads[0].accidental, kept)
        };
        let sharp = (Some(AccidentalKind::Sharp), 1);
        assert_eq!((read(-9, -9), read(-9, -10), read(9, 8)), (sharp, sharp, sharp));
        assert_eq!((read(-9, -11), read(-3, -4)), ((None, 0), (None, 0)));
    }

    #[test]
    fn sign_below_the_end_of_a_barline() {
        use crate::Known;
        use crate::drawing::SPACING;
        let expected = |end: i32| {
            let mut page = Drawing::staff();
            page.line((493.0, page.y(4)), (493.0, page.y(end)), 3.0);
            page.sign(AccidentalKind::Sharp, 507.0, -7, 1.0);
            page.head(542.0, -7, 1.0);
            page.line((527.0, page.y(-6)), (557.0, page.y(-6)), 2.0);
            page.stem(542.0, -7, 1.0, page.y(0));
            let views = page.views();
            let heads = crate::heads::detect_heads(&views, &Known::default());
            assert_eq!(heads.len(), 1);
            let bar = Barline {
                staff: 0,
                x: 493.0,
                y: page.y(0),
                kind: crate::barlines::BarlineKind::Single,
                u0: views[0].geometry.from_page(491.5, page.y(0)).0,
                u1: views[0].geometry.from_page(494.5, page.y(0)).0,
            };
            assert!(bar.u1 - bar.u0 < 0.5 * SPACING);
            let mut signs = Vec::new();
            add_expected(&heads, &views, &[bar], &mut signs, false);
            signs.iter().map(|a| (a.kind, a.step)).collect::<Vec<_>>()
        };
        assert_eq!(expected(-4), [(AccidentalKind::Sharp, -7)]);
        assert_eq!(expected(-12), []);
    }
}

//! Accidentals and key signatures, detected before the noteheads: the strokes of a sharp look like short stems,
//! and the gap between a sign and its note can look like the hole of a head.
//!
//! See [`crate::shapes`] for the comparison.

use crate::barlines::Barline;
use crate::glyphs;
use crate::heads::{NoteHead, StemDirection};
use crate::shapes::{self, Match, Shapes, Symbol};
use crate::symbols::CleanStaff;
use serde::{Deserialize, Serialize};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccidentalKind {
    Flat,
    Natural,
    Sharp,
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
        found.retain(|a| !is_flag(a, staff));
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
            let Some(x) = note else { return a.manual };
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
    /// The same without a look at the ends of the strokes, for signs that touch something above or below.
    const MIN_TOUCHED: [(AccidentalKind, f32); 2] = [(AccidentalKind::Sharp, 0.4), (AccidentalKind::Natural, 0.55)];
    let mut whole = shapes();
    whole.slurs = true;
    let touched = with_ends(false, MIN_SCORE);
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
        let own = MIN
            .into_iter()
            .filter_map(find)
            .map(|m| Accidental::new(m, staff, h.staff));
        let touching = MIN_TOUCHED
            .into_iter()
            .filter(|&(kind, _)| !old || kind == AccidentalKind::Natural)
            .filter_map(|(kind, min)| best_sign(staff, &touched, kind, h.step, min, columns.clone()));
        let sign = own.chain(touching).max_by(|a, b| a.score.total_cmp(&b.score));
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
        let head = |o: &NoteHead| {
            o.staff == h.staff
                && (o.view.0 - (left + sign.view[2]) / 2.0).abs() < 1.0 * s
                && (o.step - sign.step).abs() <= 3
        };
        let pale = sign.kind == AccidentalKind::Flat && h.stem.is_none();
        // Nor a stroke of a barline.
        let bar = |b: &Barline| b.staff == h.staff && (b.u0 - 0.3 * s..b.u1 + 0.3 * s).contains(&left);
        if !pale && !bars.iter().any(bar) && !heads.iter().any(|o| stem(o) || head(o)) && !is_dotted_note(&sign, staff)
        {
            signs.push(Accidental { staff: h.staff, ..sign });
        }
    }
}

/// Brackets around a natural blur its shape until it looks like a sharp. But only its left stroke goes on above the upper
/// bar and only the right one below the lower bar. Is it certainly one?
fn tell_natural(sign: &mut Accidental, view: &CleanStaff) -> bool {
    const BAR: f32 = 0.7;
    const GOES_ON: f32 = 0.25;
    /// The other two ends; the slanted bars reach a little into them.
    const ENDS: f32 = 0.3;
    const MIN_RATIO: f32 = 1.7;
    const PALE: f32 = 0.12;
    const NOTHING: f32 = 0.12;
    let (s, cover) = (view.spacing, &view.cover);
    let [left, top, right, bottom] = sign.view;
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
    // Thin strokes are pale in small photos, but there is nothing at all at the other ends.
    let least = if b.max(c) <= NOTHING { PALE } else { GOES_ON };
    let natural = a.min(d) >= least && b.max(c) <= ENDS && a >= MIN_RATIO * b && d >= MIN_RATIO * c;
    if natural && sign.kind != AccidentalKind::Flat {
        sign.kind = AccidentalKind::Natural;
        sign.score = sign.score.max(CERTAIN);
    }
    natural && sign.kind == AccidentalKind::Natural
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

const KINDS: [AccidentalKind; 3] = [AccidentalKind::Flat, AccidentalKind::Natural, AccidentalKind::Sharp];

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
            AccidentalKind::Sharp => (glyphs::SHARP.0, &glyphs::SHARP.1[..]),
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
    /// A small sharp loses its thin strokes in blurred scans, but nothing else looks like it there.
    const MIN_SHARP: f32 = 0.28;
    let is_small = |h: &NoteHead| h.size < 0.9 && h.stem.is_some() && !h.manual;
    if !heads.iter().any(is_small) {
        return;
    }
    let small = Shapes::with_sizes(&symbols(true, MIN_SCORE), 0.75, &SIZES);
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
            if let Some(best) = found.filter(|b| !signs.iter().any(|a| near(a) && a.score >= b.score)) {
                signs.retain(|a| !near(a));
                signs.push(Accidental { staff: i, ..best });
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::symbols::clean_staves;
    use crate::{Binarization, BinaryImage, detect_staves, level};
    use image::{GrayImage, Luma};

    const SPACING: f32 = 20.0;

    /// Empty staff with signs of a size at the given steps, from left to right.
    fn staff_with(signs: &[(AccidentalKind, i32)], size: f32) -> GrayImage {
        let mut page = GrayImage::from_pixel(1400, 400, Luma([255]));
        for (k, x) in (0..5).flat_map(|k| (40..1360).map(move |x| (k, x))) {
            (0..2).for_each(|dy| page.put_pixel(x, 160 + 20 * k + dy, Luma([0])));
        }
        for (i, &(kind, step)) in signs.iter().enumerate() {
            let symbol = &symbols(true, MIN_SCORE)[kind as usize];
            let (left, y) = (190.0 + 95.0 * i as f32, 201.0 - step as f32 * SPACING / 2.0);
            let k = glyphs::PER_SPACE_FINE / (size * SPACING);
            let (w, h) = (symbol.rows[0].len() as f32 / k, symbol.rows.len() as f32 / k);
            for (dx, dy) in (0..h as u32).flat_map(|dy| (0..w as u32).map(move |dx| (dx, dy))) {
                let (col, row) = ((dx as f32 * k) as usize, (dy as f32 * k) as usize);
                if symbol.rows[row].as_bytes()[col] == b'#' {
                    page.put_pixel(left as u32 + dx, (y - symbol.origin / k) as u32 + dy, Luma([0]));
                }
            }
        }
        page
    }

    fn views(page: &GrayImage) -> Vec<CleanStaff> {
        let leveled = level(page, Binarization::Auto);
        let staves = detect_staves(&BinaryImage::from_level(&leveled));
        assert_eq!(staves.len(), 1);
        clean_staves(&leveled, &staves)
    }

    #[test]
    fn old_prints_have_larger_signs() {
        use AccidentalKind::{Flat, Natural, Sharp};
        let signs = [Flat, Natural, Sharp]
            .map(|k| [-3, 0, 1, 4].map(|step| (k, step)))
            .concat();
        for size in [1.0, 1.13] {
            let found = detect_accidentals(&views(&staff_with(&signs, size)), &[], true);
            let found: Vec<_> = found.iter().map(|a| (a.kind, a.step)).collect();
            assert_eq!(found, signs, "size {size}");
        }
    }
}

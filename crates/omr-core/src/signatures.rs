//! Clefs, key signatures and time signatures, detected before the noteheads.
//!
//! All of them have a fixed place: they follow each other at the start of the line, and clefs and digits are at
//! known heights. The staves of a system support each other.

use std::ops::Range;

use crate::accidentals::{Accidental, AccidentalKind, best_sign, shapes, short_flats};
use crate::barlines::Barline;
use crate::components::{Component, components};
use crate::glyphs;
use crate::samples::Sample;
use crate::shapes::{Match, Shapes, Symbol, find};
use crate::symbols::CleanStaff;
use crate::systems::{System, continued};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClefKind {
    G,
    F,
    C,
    /// For sounds without a pitch, in staves of a single line
    Percussion,
}

/// Kind, step and octave of a clef
pub type ClefSign = (ClefKind, i32, i32);

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clef {
    pub staff: usize,
    pub kind: ClefKind,
    /// Step of the line whose pitch the clef fixes (half staff spacings above the middle line).
    pub step: i32,
    /// -1 for a clef with a small 8 below, whose notes sound an octave lower.
    #[serde(default)]
    pub octave: i32,
    /// Center on the page, at the height of that line, and half the width; 0 if the clef was not found.
    pub x: f32,
    pub y: f32,
    pub half_width: f32,
    /// Quality of the match, 0..1; 0 if it was taken from the other systems.
    pub score: f32,
    /// Shape of old prints, which also have other rests.
    pub(crate) old: bool,
    /// Right edge in the straightened staff.
    pub(crate) end: f32,
    /// Upper and lower edge on the page.
    pub(crate) rows: [f32; 2],
}

impl Clef {
    /// Diatonic number (7 * octave + step from C) of the pitch on the middle line.
    pub fn middle(&self) -> i32 {
        let pitch = match self.kind {
            ClefKind::G => 32,
            ClefKind::F => 24,
            ClefKind::C => 28,
            // They are written like the lowest line with a treble clef.
            ClefKind::Percussion => 30,
        };
        pitch - self.step + 7 * self.octave
    }

    /// What tells it from other clefs
    pub(crate) fn sign(&self) -> ClefSign {
        (self.kind, self.step, self.octave)
    }

    /// Is the point on the printed clef?
    pub fn contains(&self, x: f32, y: f32) -> bool {
        (x - self.x).abs() <= self.half_width && (self.rows[0]..=self.rows[1]).contains(&y)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MeterSymbol {
    Common,
    Cut,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Meter {
    pub beats: u32,
    pub beat_type: u32,
    /// Printed as a C instead of digits.
    pub symbol: Option<MeterSymbol>,
    /// Where it is printed: staff, center on the page, half width and half height.
    pub places: Vec<(usize, [f32; 4])>,
    pub score: f32,
}

impl Meter {
    /// Length of a measure in 768ths of a whole note.
    pub fn length(&self) -> u32 {
        crate::rhythm::WHOLE * self.beats / self.beat_type
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.places
            .iter()
            .any(|(_, p)| (x - p[0]).abs() <= p[2] && (y - p[1]).abs() <= p[3])
    }
}

/// Kind, step and index of the shape.
const CLEFS: [(ClefKind, i32, usize); 5] = [
    (ClefKind::G, -2, 0),
    (ClefKind::F, 2, 1),
    (ClefKind::C, 0, 2),
    (ClefKind::C, 2, 2),
    (ClefKind::F, 2, OLD_F),
];
const OLD_F: usize = 3;
/// Sizes of the 8 below a clef, compared with the digits of a time signature
const EIGHT_SIZES: [f32; 5] = [0.46, 0.5, 0.55, 0.6, 0.66];
/// Clefs differ most between fonts, but there is nothing to confuse them with.
const MIN_CLEF: f32 = 0.12;
const MIN_C_CLEF: f32 = 0.22;
/// The same for one that is blurred, and how well the other clefs may fit then, compared with it.
const MIN_BLOCK: f32 = 0.08;
const MAX_OTHER: f32 = 0.3;
/// Minimum of a single digit and of a whole time signature, averaged over the system.
const MIN_DIGIT: f32 = 0.15;
const MIN_METER: f32 = 0.3;
/// The same for the time signature of another system, if it is repeated.
const MIN_REPEATED: f32 = 0.22;
const METERS: [(u32, u32); 14] = [
    (2, 2),
    (3, 2),
    (4, 2),
    (2, 4),
    (3, 4),
    (4, 4),
    (5, 4),
    (6, 4),
    (7, 4),
    (3, 8),
    (6, 8),
    (7, 8),
    (9, 8),
    (12, 8),
];

/// Clefs within the lines, which are smaller. Each of them changes the clef that is valid there.
pub fn detect_clef_changes(
    staves: &[CleanStaff],
    systems: &[System],
    barlines: &[Barline],
    clefs: &[Clef],
) -> Vec<Clef> {
    const SIZES: [f32; 5] = [0.66, 0.73, 0.8, 0.88, 0.97];
    const KINDS: [(ClefKind, i32); 2] = [(ClefKind::G, -2), (ClefKind::F, 2)];
    /// Unlike at the start of the line, there are many other symbols.
    const MIN_CHANGE: f32 = 0.3;
    const MIN_SAMPLE: f32 = 0.2;
    let shapes: [(f32, &'static [&'static str]); 2] = [
        (glyphs::CLEF_G.0, &glyphs::CLEF_G.1),
        (glyphs::CLEF_F.0, &glyphs::CLEF_F.1),
    ];
    let shapes = shapes.map(|(origin, rows)| {
        let symbol = Symbol {
            origin,
            rows,
            open: false,
            ends: true,
            min: MIN_CHANGE,
            bonus: 0.0,
            floats: false,
        };
        Shapes::with_sizes(&[symbol], 0.78, &SIZES)
    });
    // The clefs at the start of the lines show what they look like in this print.
    // C clefs differ so much between prints that only those are found that look like one at the start of a line.
    let printed = [(ClefKind::C, 0), (ClefKind::C, 2)];
    let samples = KINDS.into_iter().chain(printed).filter_map(|(kind, step)| {
        let min = if kind == ClefKind::C { 0.0 } else { MIN_SAMPLE };
        let own = clefs
            .iter()
            .filter(|c| c.kind == kind && c.step == step && !c.old && c.score > min);
        let best = own.max_by(|a, b| a.score.total_cmp(&b.score))?;
        // Clef changes are smaller.
        const SIZES: [f32; 6] = [0.66, 0.71, 0.76, 0.81, 0.86, 0.92];
        Some(((kind, step), sample_of(best, staves, &SIZES)))
    });
    let samples: Vec<((ClefKind, i32), Sample)> = samples.collect();
    let mut out = Vec::new();
    const MIN_LIKENESS: f32 = 0.68;
    /// The same where other clefs show that there is a change
    const MIN_EXPECTED: f32 = 0.6;
    for (i, staff) in staves.iter().enumerate() {
        let bars: Vec<Barline> = barlines.iter().filter(|b| b.staff == i).copied().collect();
        let places = shapes.iter().zip(KINDS).flat_map(|(shape, (kind, step))| {
            let found = find(staff, shape, std::iter::once(step), &bars);
            found.into_iter().map(move |m| (kind, m))
        });
        let mut places: Vec<(ClefKind, Match)> = places.collect();
        for (kind, sample) in &samples {
            for m in sample.find(staff, kind.1, clefs[i].end, MIN_LIKENESS, &bars) {
                let clash = |o: &Match| (o.x - m.x).abs() < o.half_width + m.half_width;
                if !places.iter().any(|(_, o)| clash(o)) {
                    places.push((kind.0, m));
                }
            }
        }
        places.retain(|(_, m)| m.x - m.half_width > clefs[i].end);
        places.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
        // Another change that has to be in these columns, although it is less clear
        let missed = |wanted: &dyn Fn((ClefKind, i32)) -> bool, columns: Range<f32>| {
            let own = samples.iter().filter(|(kind, _)| wanted(*kind));
            let found = own.flat_map(|(kind, sample)| {
                let found = sample.find(staff, kind.1, columns.start, MIN_EXPECTED, &bars);
                found.into_iter().map(|m| (kind.0, m))
            });
            let within = found.filter(|(_, m)| m.x + m.half_width < columns.end);
            within.max_by(|a, b| a.1.score.total_cmp(&b.1.score))
        };
        let mut valid = (clefs[i].kind, clefs[i].step);
        let mut end = clefs[i].end;
        for (kind, m) in places {
            if (kind, m.step) == valid {
                // Nobody prints a clef that is valid already, so there was another one in between.
                let Some((kind, m)) = missed(&|k| k != valid, end..m.x - m.half_width) else {
                    continue;
                };
                out.push(clef(staff, i, kind, &m));
            }
            valid = (kind, m.step);
            end = m.x + m.half_width;
            out.push(clef(staff, i, kind, &m));
        }
        // The next line begins with the clef that is valid at the end of this one.
        let next = next_line(i, systems).map(|n| &clefs[n]).filter(|c| c.score > 0.0);
        let next = next.map(|c| (c.kind, c.step)).filter(|&n| n != valid);
        if let Some((kind, m)) = next.and_then(|n| missed(&|k| k == n, end..f32::MAX)) {
            out.push(clef(staff, i, kind, &m));
        }
    }
    let eight = small_eights();
    for c in out.iter_mut().filter(|c| c.kind == ClefKind::G) {
        // The voice keeps that of the start of the line, or of the other lines.
        let first = Some(&clefs[c.staff]).filter(|f| f.kind == c.kind).map(|f| f.octave);
        let own = systems.iter().find(|s| s.staves.contains(&c.staff));
        let voice = || own.and_then(|s| octave_of_voice(clefs, systems, s, c.staff - s.staves.start));
        let read = || {
            let height = (c.rows[1] - c.rows[0]) / staves[c.staff].staff.spacing_at(c.x);
            let size = height * glyphs::PER_SPACE_FINE / glyphs::CLEF_G.1.len() as f32;
            -i32::from(has_eight_below(&staves[c.staff], c, size, &eight))
        };
        c.octave = first.or_else(voice).unwrap_or_else(read);
    }
    out
}

fn sample_of(clef: &Clef, staves: &[CleanStaff], sizes: &[f32]) -> Sample {
    let staff = &staves[clef.staff];
    let view = |y: f32| staff.geometry.from_page(clef.x, y).1;
    let y = staff.step_y(clef.step);
    let start = staff.geometry.from_page(clef.x - clef.half_width, clef.y).0;
    let (above, below) = (y - view(clef.rows[0]), view(clef.rows[1]) - y);
    let center = ((start + clef.end) / 2.0, clef.step);
    Sample::new(staff, center, (clef.end - start) / 2.0, above, below, sizes)
}

/// The clef in these columns that looks like one of the others, for a print whose clefs differ from our shapes.
fn clef_like_others(staves: &[CleanStaff], i: usize, columns: Range<i32>, found: &[Option<Clef>]) -> Option<Clef> {
    /// The same clefs of a print reach 0.64, others 0.42.
    const MIN_LIKENESS: f32 = 0.55;
    const REACH: i32 = 3;
    let staff = &staves[i];
    if staff.written || staff.is_coarse() || staff.staff.single {
        return None;
    }
    let others = found.iter().flatten().filter(|c| !c.old);
    let likeness = |c: &Clef| {
        let sample = sample_of(c, staves, &[0.95, 1.0, 1.05]);
        let m = sample.best(staff, c.step, columns.clone(), REACH, MIN_LIKENESS)?;
        Some((*c, m))
    };
    let (model, m) = others
        .filter_map(likeness)
        .max_by(|a, b| a.1.score.total_cmp(&b.1.score))?;
    // It is as readable as the other one.
    let m = Match {
        score: model.score,
        ..m
    };
    Some(clef(staff, i, model.kind, &m))
}

/// The staff with the same place in the next system, if that has as many staves.
fn next_line(staff: usize, systems: &[System]) -> Option<usize> {
    let own = systems.iter().position(|s| s.staves.contains(&staff))?;
    let (own, next) = (&systems[own].staves, &systems.get(own + 1)?.staves);
    (own.len() == next.len()).then(|| next.start + staff - own.start)
}

fn clef(staff: &CleanStaff, index: usize, kind: ClefKind, m: &Match) -> Clef {
    let page = m.to_page(staff);
    Clef {
        staff: index,
        kind,
        step: m.step,
        octave: 0,
        x: page.x,
        y: page.y,
        half_width: page.half_width,
        score: m.score,
        old: false,
        end: m.x + m.half_width,
        rows: [page.y - page.above, page.y + page.below],
    }
}

/// The clef at the start of each staff. A staff without a readable one takes over that of the other systems.
pub fn detect_clefs(staves: &[CleanStaff], systems: &[System]) -> Vec<Clef> {
    let symbol = |(origin, rows): (f32, &'static [&'static str])| Symbol {
        origin,
        rows,
        open: false,
        ends: true,
        min: MIN_CLEF,
        bonus: 0.0,
        floats: false,
    };
    let shapes = Shapes::new(&[
        symbol((glyphs::CLEF_G.0, &glyphs::CLEF_G.1)),
        symbol((glyphs::CLEF_F.0, &glyphs::CLEF_F.1)),
        symbol((glyphs::CLEF_C.0, &glyphs::CLEF_C.1)),
        symbol((glyphs::OLD_CLEF_F.0, &glyphs::OLD_CLEF_F.1)),
    ]);
    let columns = |i: usize| (1.2 * staves[i].spacing) as i32..(5.0 * staves[i].spacing) as i32;
    let find = |i: usize| -> Option<Clef> {
        let staff = &staves[i];
        if staff.staff.single {
            return None;
        }
        let columns = columns(i);
        let best = |&(kind, step, shape): &(ClefKind, i32, usize)| {
            Some((kind, shapes.best(staff, shape, step, columns.clone())?))
        };
        // C clefs are rare and consist of strokes that other shapes have as well.
        let sure = |(kind, m): &(ClefKind, Match)| *kind != ClefKind::C || m.score >= MIN_C_CLEF;
        let hits = CLEFS.iter().filter_map(best).filter(sure);
        let best = hits.max_by(|a, b| a.1.score.total_cmp(&b.1.score));
        // Blurred ones are hardly more than a block, but nothing else fits there at all.
        let block = || {
            let fits = |&(kind, step, shape): &(ClefKind, i32, usize)| {
                Some((kind, shapes.best_above(0.0, staff, shape, step, columns.clone())?))
            };
            let all: Vec<(ClefKind, Match)> = CLEFS.iter().filter_map(fits).collect();
            let others = all
                .iter()
                .filter(|(kind, _)| *kind != ClefKind::C)
                .map(|(_, m)| m.score);
            let others = others.fold(0.0, f32::max);
            let best = all.iter().max_by(|a, b| a.1.score.total_cmp(&b.1.score)).copied();
            best.filter(|(_, m)| !staff.written && m.score >= MIN_BLOCK && others <= MAX_OTHER * m.score)
        };
        let (kind, m) = best.or_else(block)?;
        Some(Clef {
            old: m.symbol == OLD_F,
            ..clef(staff, i, kind, &m)
        })
    };
    let found: Vec<Option<Clef>> = (0..staves.len()).map(find).collect();
    let alike = |i: usize| found[i].or_else(|| clef_like_others(staves, i, columns(i), &found));
    let mut found: Vec<Option<Clef>> = (0..staves.len()).map(alike).collect();
    let eight = small_eights();
    for clef in found.iter_mut().flatten().filter(|c| c.kind == ClefKind::G) {
        clef.octave = -i32::from(has_eight_below(&staves[clef.staff], clef, 1.0, &eight));
    }
    agree_on_octaves(&mut found, systems);
    (0..staves.len())
        .map(|i| {
            found[i].unwrap_or_else(|| {
                let model = clef_of_others(i, systems, &found);
                let (kind, step, octave) = model.filter(|_| !staves[i].staff.single).map_or_else(
                    || {
                        if staves[i].staff.single {
                            return (ClefKind::Percussion, 0, 0);
                        }
                        let bass = staves[i].written && !below_staff(&staves[i]);
                        let (kind, step) = if bass { (ClefKind::F, 2) } else { (ClefKind::G, -2) };
                        (kind, step, 0)
                    },
                    |c| (c.kind, c.step, c.octave),
                );
                let staff = &staves[i].staff;
                Clef {
                    staff: i,
                    kind,
                    step,
                    octave,
                    x: staff.x0,
                    y: staff.center_y(staff.x0),
                    half_width: 0.0,
                    score: 0.0,
                    old: false,
                    end: 4.0 * staves[i].spacing,
                    rows: [0.0; 2],
                }
            })
        })
        .collect()
}

/// The 8 below a clef
fn small_eights() -> Shapes {
    let eight = Symbol {
        origin: glyphs::DIGIT_8.0,
        rows: &glyphs::DIGIT_8.1,
        open: false,
        ends: false,
        min: MIN_CLEF,
        bonus: 0.0,
        floats: false,
    };
    Shapes::with_sizes(&[eight], EIGHT_SIZES[1], &EIGHT_SIZES)
}

/// Is there a small 8 right below a G clef, so that the notes sound an octave lower? It can touch the tail of the clef.
/// `size` of the clef compared with those at the start of a line
fn has_eight_below(staff: &CleanStaff, clef: &Clef, size: f32, eight: &Shapes) -> bool {
    /// Those touching the tail reach 0.19, bits of other things 0.08.
    const MIN_EIGHT: f32 = 0.14;
    /// Its middle, measured from the step of the clef
    const ROWS: Range<f32> = 2.9..3.8;
    const MAX_ASIDE: f32 = 0.6;
    /// Ink beside and below it, where words and numbers go on
    const MAX_AROUND: f32 = 0.15;
    let s = staff.spacing;
    let x = staff.geometry.from_page(clef.x, clef.y).0;
    let y = staff.step_y(clef.step);
    let columns = (x - MAX_ASIDE * s) as i32..(x + MAX_ASIDE * s) as i32;
    let rows = (y + ROWS.start * size * s) as i32..=(y + ROWS.end * size * s) as i32;
    let Some(m) = eight.best_in(MIN_EIGHT, staff, 0, clef.step, (columns, rows)) else {
        return false;
    };
    let (left, right) = (m.x - m.half_width, m.x + m.half_width);
    let (top, bottom) = (m.y - m.above, m.y + m.below);
    let ink = |x0: f32, x1: f32, y0: f32, y1: f32| staff.cover.mean_in(x0 as i32..x1 as i32, y0 as i32..y1 as i32);
    let (near, far) = (0.15 * s, 0.4 * s);
    let around = [
        ink(left - far, left - near, top + near, bottom),
        ink(right + near, right + far, top + near, bottom),
        ink(left, right, bottom + near, bottom + far),
    ];
    around.iter().all(|&a| a <= MAX_AROUND)
}

/// A voice has the 8 in all systems: one that cannot be read there would move it by an octave.
fn agree_on_octaves(found: &mut [Option<Clef>], systems: &[System]) {
    let before: Vec<Clef> = found.iter().flatten().copied().collect();
    for own in systems {
        for (place, i) in own.staves.clone().enumerate() {
            if let Some(clef) = found[i].as_mut().filter(|c| c.kind == ClefKind::G) {
                clef.octave = octave_of_voice(&before, systems, own, place).unwrap_or(clef.octave);
            }
        }
    }
}

/// Octave of the G clefs at the start of a voice in all systems with as many staves. `place`: its staff within the system
fn octave_of_voice(clefs: &[Clef], systems: &[System], own: &System, place: usize) -> Option<i32> {
    let same = systems.iter().filter(|s| s.staves.len() == own.staves.len());
    let starts: Vec<usize> = same.map(|s| s.staves.start + place).collect();
    let all = clefs
        .iter()
        .filter(|c| c.kind == ClefKind::G && starts.contains(&c.staff));
    let octaves: Vec<i32> = all.map(|c| c.octave).collect();
    let lower = octaves.iter().filter(|&&o| o < 0).count();
    (!octaves.is_empty()).then(|| -i32::from(lower > 0 && 2 * lower >= octaves.len()))
}

/// The clearest clef at the same place in other systems. Those with as many staves come first, because others can have more
/// voices or no accompaniment.
fn clef_of_others(staff: usize, systems: &[System], found: &[Option<Clef>]) -> Option<Clef> {
    let own = systems.iter().find(|s| s.staves.contains(&staff));
    let (place, size) = own.map_or((0, 0), |s| (staff - s.staves.start, s.staves.len()));
    let same = |s: &System| Some((s.staves.len() == size, found[s.staves.clone().nth(place)?]?));
    let others = systems.iter().filter_map(same);
    let best = others.max_by(|a, b| a.0.cmp(&b.0).then(a.1.score.total_cmp(&b.1.score)));
    best.map(|b| b.1)
}

/// What follows the clefs is printed in line in all staves of a system. In a small staff, it is therefore as far away as
/// the larger clefs of the other staves take: moves the end of its clef there.
fn aligned(clefs: &[Clef], staves: &[CleanStaff], systems: &[System]) -> Vec<Clef> {
    const MIN_RATIO: f32 = 1.25;
    /// Between a clef and the next sign, in staff spacings
    const GAP: f32 = 0.7;
    let size = |i: usize| staves[i].staff.spacing_at(staves[i].staff.x0);
    let end = |i: usize| {
        let own = systems.iter().find(|s| s.staves.contains(&i))?.staves.clone();
        let large = own.max_by(|&a, &b| size(a).total_cmp(&size(b)))?;
        let ratio = size(large) / size(i);
        let g = &staves[large].geometry;
        let (x, y) = g.to_page(clefs[large].end, staves[large].step_y(0));
        let (x, _) = continued(staves, large, (x, y), i);
        let u = staves[i].geometry.from_page(x, staves[i].staff.center_y(x)).0;
        (ratio > MIN_RATIO).then_some(u + GAP * (ratio - 1.0) * staves[i].spacing)
    };
    let moved = |(i, c): (usize, &Clef)| Clef {
        end: end(i).map_or(c.end, |u| u.max(c.end)),
        ..*c
    };
    clefs.iter().enumerate().map(moved).collect()
}

/// The staves of a system that tell its key and its time signature, which are often missing at a single line for clapping.
pub(crate) fn with_signature(system: &System, staves: &[CleanStaff]) -> Vec<usize> {
    let all = system.staves.clone();
    if all.clone().all(|i| staves[i].staff.single) {
        return all.collect();
    }
    all.filter(|&i| !staves[i].staff.single).collect()
}

/// Key signature of each system as the number of sharps, negative for flats. The signs that belong to it are
/// moved from `signs` to the second list. `fixed`: keys that are already known.
pub fn detect_keys(
    staves: &[CleanStaff],
    systems: &[System],
    clefs: &[Clef],
    signs: &mut Vec<Accidental>,
    fixed: &[Option<i32>],
) -> (Vec<i32>, Vec<Accidental>) {
    let clefs = &aligned(clefs, staves, systems);
    let chains = |gap: f32| -> Vec<Vec<Accidental>> {
        let of = |i: usize| chain(&staves[i], &clefs[i], i, signs, gap);
        (0..staves.len()).map(of).collect()
    };
    // Signs of the first note must not count, but once the key is known, a missing sign may leave a gap.
    let (close, all) = (chains(0.8), chains(1.6));
    let (shapes, short) = (shapes(), short_flats());
    let places: Vec<[KeyPlaces; 2]> = (0..staves.len())
        .map(|i| [true, false].map(|flat| KeyPlaces::new(&staves[i], &shapes, &clefs[i], i, flat)))
        .collect();
    // Another sign that fits better there belongs to the first note.
    let mut places = places;
    for (i, own) in places.iter_mut().enumerate() {
        for place in own.iter_mut().flat_map(|p| &mut p.signs) {
            let better = |m: &Accidental| {
                let beats = |a: &Accidental| a.kind != m.kind && a.score > m.score && m.covers(a);
                close[i].iter().any(beats)
            };
            *place = place.filter(|m| !better(m));
        }
    }
    // A weak match can be chance, unless most lines have one in the same place.
    for (kind, n) in (0..2).flat_map(|kind| (0..7).map(move |n| (kind, n))) {
        let found = places.iter().filter(|p| p[kind].signs[n].is_some()).count();
        if 2 * found < places.len() {
            for p in &mut places {
                p[kind].signs[n] = p[kind].signs[n].filter(|m| m.score >= SURE_SIGN);
            }
        }
    }
    let places_of = |i: usize, kind: usize| &places[i][kind];
    let places = |i: usize, key: i32| places_of(i, (key > 0) as usize);
    let digits = meter_shapes();
    const KEYS: std::ops::RangeInclusive<i32> = -7..=7;
    const SURE_SIGN: f32 = 0.25;
    const MIN_ALIKE: f32 = 0.15;
    // Support of each system for each key, averaged over its staves.
    let support = |system: &System| -> Vec<f32> {
        let own = with_signature(system, staves);
        let n = own.len() as f32;
        let sum = |key: i32| {
            own.iter()
                .map(|&i| agreement(&close[i], places(i, key), &clefs[i], key))
                .sum::<f32>()
        };
        KEYS.map(|key| sum(key) / n).collect()
    };
    // The lines of a page begin alike. Where a line has no sign yet, it is sought where the others have it.
    let alike = |i: usize, key: i32, found: &[Accidental]| -> Vec<Accidental> {
        const MIN_LINES: usize = 2;
        const HAND_SIZES: [f32; 4] = [0.8, 0.9, 1.0, 1.1];
        const MIN_HAND: f32 = 0.6;
        const MIN_SHORT: f32 = 0.45;
        let (flat, s) = (key < 0, staves[i].spacing);
        let kind = kind_of(key);
        let sign = |n: usize| {
            let step = key_step(&clefs[i], flat, n);
            // Clefs written by hand are often not found, but the lines still begin alike.
            let sure = |j: usize| clefs[j].score > 0.0;
            if !(sure(i) || staves[i].written) || found.iter().any(|a| a.step == step) {
                return None;
            }
            let center = |m: &Accidental| (m.view[0] + m.view[2]) / 2.0;
            let offset = |j: usize| {
                let m = places(j, key).signs[n].filter(|_| sure(j) == sure(i))?;
                Some((center(&m) - clefs[j].end) / staves[j].spacing)
            };
            let mut offsets: Vec<f32> = (0..staves.len()).filter_map(offset).collect();
            offsets.sort_by(f32::total_cmp);
            let usual = *offsets.get(offsets.len() / 2).filter(|_| offsets.len() >= MIN_LINES)?;
            let columns = |a: f32| (clefs[i].end + (usual + a) * s) as i32;
            let hit = best_sign(&staves[i], &shapes, kind, step, MIN_ALIKE, columns(-0.5)..columns(0.5));
            // Everybody writes the signs in an own way and not exactly at their height, but alike in all lines.
            let by_hand = || {
                let own = (0..staves.len())
                    .filter(|&j| staves[j].written)
                    .filter_map(|j| places(j, key).signs[n]);
                let model = own
                    .max_by(|a, b| a.score.total_cmp(&b.score))
                    .filter(|m| m.score >= SURE_SIGN)?;
                let [u0, v0, u1, v1] = model.view;
                let y = staves[model.staff].step_y(model.step);
                let middle = ((u0 + u1) / 2.0, model.step);
                let sample = Sample::new(
                    &staves[model.staff],
                    middle,
                    (u1 - u0) / 2.0,
                    y - v0,
                    v1 - y,
                    &HAND_SIZES,
                );
                let reach = (0.25 * s) as i32;
                let found = sample.best(&staves[i], step, columns(-0.7)..columns(0.7), reach, MIN_HAND)?;
                Some(Accidental {
                    kind,
                    ..Accidental::new(found, &staves[i], i)
                })
            };
            let short = || best_sign(&staves[i], &short, kind, step, MIN_SHORT, columns(-0.5)..columns(0.5));
            let hit = hit.or_else(|| match staves[i].written {
                true => by_hand(),
                false => flat.then(short).flatten(),
            })?;
            Some(Accidental { staff: i, ..hit })
        };
        (0..key.unsigned_abs() as usize).filter_map(sign).collect()
    };
    // Signs stand at even distances. One between or beside clear ones can be blurred, but there has to be something.
    let beside = |i: usize, key: i32, found: &[Accidental]| -> Vec<Accidental> {
        const MIN_LIKE: f32 = 0.6;
        const REACH: f32 = 0.35;
        const DISTANCE: std::ops::Range<f32> = 0.7..1.5;
        let (flat, s) = (key < 0, staves[i].spacing);
        let count = key.unsigned_abs() as usize;
        let at = |n: usize| {
            let step = key_step(&clefs[i], flat, n);
            let own = found.iter().find(|a| a.step == step && a.score >= MIN_ALIKE);
            own.map(|a| (a.view[0] + a.view[2]) / 2.0)
        };
        let known: Vec<(usize, f32)> = (0..count).filter_map(|n| Some((n, at(n)?))).collect();
        let (Some(first), Some(last)) = (known.first(), known.last()) else {
            return Vec::new();
        };
        let distance = (last.1 - first.1) / (last.0 - first.0).max(1) as f32;
        if known.len() + 1 != count || count < 3 || !DISTANCE.contains(&(distance / s)) {
            return Vec::new();
        }
        let missing = (0..count).filter(|n| known.iter().all(|k| k.0 != *n));
        let missing = missing.filter(|&n| {
            let step = key_step(&clefs[i], flat, n);
            found.iter().all(|a| a.step != step)
        });
        let sign = |n: usize| {
            let x = first.1 + (n as f32 - first.0 as f32) * distance;
            let columns = (x - REACH * s) as i32..(x + REACH * s) as i32;
            let step = key_step(&clefs[i], flat, n);
            // Its neighbors show how the signs of this line are printed.
            let like = |m: &Accidental| {
                let [u0, v0, u1, v1] = m.view;
                let y = staves[i].step_y(m.step);
                let middle = ((u0 + u1) / 2.0, m.step);
                let sample = Sample::new(&staves[i], middle, (u1 - u0) / 2.0, y - v0, v1 - y, &[1.0]);
                let found = sample.best(&staves[i], step, columns.clone(), (0.2 * s) as i32, MIN_LIKE)?;
                Some(Accidental {
                    kind: m.kind,
                    score: m.score * found.score,
                    ..Accidental::new(found, &staves[i], i)
                })
            };
            let alike = found.iter().filter(|a| a.kind == kind_of(key)).filter_map(like);
            alike.max_by(|a, b| a.score.total_cmp(&b.score))
        };
        missing.filter_map(sign).collect()
    };
    let supports: Vec<Vec<f32>> = systems.iter().map(support).collect();
    let page = |k: usize| supports.iter().map(|s| s[k]).sum::<f32>() / supports.len().max(1) as f32;
    let mut own = Vec::new();
    // Signs of the key that seem to be a step too high or too low
    let mut shifted: Vec<Accidental> = Vec::new();
    let mut previous: Option<i32> = None;
    let keys: Vec<i32> = systems
        .iter()
        .zip(&supports)
        .enumerate()
        .map(|(n, (system, support))| {
            // Usually the key stays the same; that decides if a sign is missing.
            let rank = |k: usize| support[k] + page(k);
            let best = (0..support.len())
                .max_by(|&a, &b| rank(a).total_cmp(&rank(b)))
                .unwrap_or(7);
            // Lines without a clef go on in the same key.
            let bare = system
                .staves
                .clone()
                .all(|i| clefs[i].score == 0.0 && close[i].is_empty());
            // Clear clefs without any sign behind them: a key signature is never left out, whatever the others show.
            let none = system.staves.clone().all(|i| {
                let clear = clefs[i].score > 0.0 && !staves[i].written && close[i].is_empty();
                clear && (0..2).all(|kind| places_of(i, kind).signs.iter().all(Option::is_none))
            });
            let blank = |i: usize| (0..2).all(|kind| !places_of(i, kind).ink[0]);
            let none = none && (system.staves.clone().all(blank) || meter_at_clefs(staves, system, clefs, &digits));
            let found = previous
                .filter(|_| bare)
                .unwrap_or(if none { 0 } else { best as i32 - 7 });
            let key = fixed.get(n).copied().flatten().unwrap_or(found);
            previous = Some(key);
            for i in system.staves.clone() {
                let found = matching(&all[i], &clefs[i], key);
                let expected = places(i, key).signs.iter().take(key.unsigned_abs() as usize);
                let missed = expected.flatten().filter(|m| !found.iter().any(|a| a.step == m.step));
                let mut found: Vec<Accidental> = missed.copied().chain(found.iter().copied()).collect();
                found.extend(alike(i, key, &found));
                found.extend(beside(i, key, &found));
                let kind = kind_of(key);
                let off = |(n, a): &(usize, &Accidental)| {
                    a.kind == kind && (a.step - key_step(&clefs[i], key < 0, *n)).abs() == 1
                };
                let near = close[i]
                    .iter()
                    .enumerate()
                    .take(key.unsigned_abs() as usize)
                    .filter(off);
                shifted.extend(near.map(|(_, a)| *a));
                own.extend(found);
            }
            key
        })
        .collect();
    signs.retain(|a| {
        !own.iter()
            .chain(&shifted)
            .any(|o: &Accidental| o.staff == a.staff && o.covers(a))
    });
    (keys, own)
}

/// Does the time signature follow the clef at once in all staves of a system? The key signature would stand before it.
fn meter_at_clefs(staves: &[CleanStaff], system: &System, clefs: &[Clef], shapes: &Shapes) -> bool {
    /// Largest distance from the clef to the middle of the digits, in staff spacings. One sign alone needs more room.
    const REACH: f32 = 2.2;
    let mut all: Vec<Vec<Reading>> = Vec::new();
    for i in system.staves.clone() {
        let (s, end) = (staves[i].spacing, clefs[i].end);
        all.push(read(&staves[i], shapes, end as i32..(end + REACH * s) as i32));
    }
    let score = |k: usize| all.iter().map(|r| r[k].score).fold(f32::MAX, f32::min);
    (0..all.first().map_or(0, Vec::len)).any(|k| score(k) >= MIN_METER)
}

/// The signs that a key signature consists of
fn kind_of(key: i32) -> AccidentalKind {
    if key < 0 {
        AccidentalKind::Flat
    } else {
        AccidentalKind::Sharp
    }
}

/// Does the clef reach below the staff? Only the treble clef does.
fn below_staff(staff: &CleanStaff) -> bool {
    /// In square staff spacings
    const MIN_INK: f32 = 0.15;
    let s = staff.spacing;
    let columns = (1.5 * s) as i32..(4.5 * s) as i32;
    let rows = (staff.step_y(-4) + 0.25 * s) as i32..(staff.step_y(-4) + 1.2 * s) as i32;
    staff.cover.total(columns, rows) >= MIN_INK * s * s
}

/// Step of the `n`th sign of a key signature.
pub(crate) fn key_step(clef: &Clef, flat: bool, n: usize) -> i32 {
    /// With a treble clef.
    const FLATS: [i32; 7] = [0, 3, -1, 2, -2, 1, -3];
    const SHARPS: [i32; 7] = [4, 1, 5, 2, -1, 3, 0];
    // In other clefs the whole pattern is moved.
    let shift = (34 - clef.middle() + 3).rem_euclid(7) - 3;
    shift + if flat { FLATS[n] } else { SHARPS[n] }
}

/// Letters (0 = C) of the signs of a key in their printed order.
pub(crate) fn key_letters(key: i32) -> impl Iterator<Item = i32> {
    let order = move |i: i32| if key < 0 { (6 + 3 * i) % 7 } else { (3 + 4 * i) % 7 };
    (0..key.abs()).map(order)
}

/// Accidentals that follow the clef and each other closely. `gap`: largest gap between them in staff spacings.
fn chain(staff: &CleanStaff, clef: &Clef, index: usize, signs: &[Accidental], gap: f32) -> Vec<Accidental> {
    const AFTER_CLEF: f32 = 1.8;
    let s = staff.spacing;
    let mut own: Vec<Accidental> = signs
        .iter()
        .filter(|a| a.staff == index && a.step.abs() <= 6)
        .copied()
        .collect();
    own.sort_by(|a, b| a.view[0].total_cmp(&b.view[0]));
    let mut end = clef.end;
    let mut out: Vec<Accidental> = Vec::new();
    for a in own {
        if a.view[2] < clef.end {
            continue;
        }
        if a.view[0] > end + if out.is_empty() { AFTER_CLEF } else { gap } * s {
            break;
        }
        end = a.view[2];
        out.push(a);
    }
    out
}

/// Signs of the chain that belong to the key.
fn matching(chain: &[Accidental], clef: &Clef, key: i32) -> Vec<Accidental> {
    let kind = if key < 0 {
        AccidentalKind::Flat
    } else {
        AccidentalKind::Sharp
    };
    let mut from = 0;
    let find = |letter: i32| {
        let fits = |a: &Accidental| a.kind == kind && (clef.middle() + a.step).rem_euclid(7) == letter;
        let i = from + chain[from..].iter().position(fits)?;
        from = i + 1;
        Some(chain[i])
    };
    key_letters(key).filter_map(find).collect()
}

/// The signs of a key have fixed places, so weaker matches are enough there.
struct KeyPlaces {
    /// Best match for each sign in the printed order.
    signs: [Option<Accidental>; 7],
    /// Is there any ink where the sign would be?
    ink: [bool; 7],
}

impl KeyPlaces {
    fn new(staff: &CleanStaff, shapes: &Shapes, clef: &Clef, index: usize, flat: bool) -> Self {
        const MIN_SIGN: f32 = 0.12;
        const INK: f32 = 0.35;
        /// Usual distance between two signs in staff spacings.
        const DISTANCE: f32 = 1.0;
        let s = staff.spacing;
        let mut out = Self {
            signs: [None; 7],
            ink: [false; 7],
        };
        let kind = if flat {
            AccidentalKind::Flat
        } else {
            AccidentalKind::Sharp
        };
        let mut last = clef.end;
        let mut missing = 0;
        for n in 0..7 {
            let step = key_step(clef, flat, n);
            let first = out.signs.iter().all(Option::is_none);
            let (from, to) = if first { (0.1, 2.2) } else { (0.5, 1.6) };
            let columns = (last + from * s) as i32..(last + to * s) as i32;
            let y = staff.step_y(step);
            let hit = best_sign(staff, shapes, kind, step, MIN_SIGN, columns.clone());
            // Columns with ink between two heights
            let dark = |from: f32, to: f32| {
                let rows = from.max(0.0) as usize..(to.max(0.0) as usize).min(staff.cover.height());
                let dark = |x: usize| {
                    let known = rows.clone().filter(|&y| staff.cover.known(y));
                    known.map(|y| staff.cover.at(x, y)).fold(0.0, f32::max) > INK
                };
                let columns = columns.clone().filter(|&x| x >= 0);
                columns
                    .filter(|&x| dark((x as usize).min(staff.cover.width() - 1)))
                    .count() as f32
            };
            // The number of the measure only reaches the upper half of a sign above the staff.
            out.ink[n] = dark(y - 1.5 * s, y + 0.7 * s) > 0.4 * s && dark(y + 0.1 * s, y + 0.7 * s) > 0.1 * s;
            match hit {
                Some(m) => {
                    out.signs[n] = Some(Accidental { staff: index, ..m });
                    last = (m.view[0] + m.view[2]) / 2.0;
                    missing = 0;
                }
                None => {
                    last += DISTANCE * s;
                    missing += 1;
                }
            }
            if missing > 1 {
                break;
            }
        }
        out
    }
}

/// Does the first sign of all keys stand behind the one that always follows it? Then they belong to a chord, whose signs are
/// often placed like stairs.
fn is_reversed(chain: &[Accidental], clef: &Clef, flat: bool) -> bool {
    let kind = if flat {
        AccidentalKind::Flat
    } else {
        AccidentalKind::Sharp
    };
    let place = |n: usize| {
        let step = key_step(clef, flat, n);
        chain.iter().position(|a| a.kind == kind && a.step == step)
    };
    matches!((place(0), place(1)), (Some(first), Some(second)) if second < first)
}

/// Number of signs that speak for the key minus those that are missing or too much.
fn agreement(chain: &[Accidental], places: &KeyPlaces, clef: &Clef, key: i32) -> f32 {
    /// Something is there, but it is not clear what.
    const UNCLEAR: f32 = 0.2;
    let own = matching(chain, clef, key);
    if key != 0 && is_reversed(chain, clef, key < 0) {
        return -((key.unsigned_abs() as usize + chain.len()) as f32);
    }
    let sign = |n: usize| {
        let flat = key < 0;
        if own.iter().any(|a| a.step == key_step(clef, flat, n)) || places.signs[n].is_some() {
            1.0
        } else if places.ink[n] {
            -UNCLEAR
        } else {
            -1.0
        }
    };
    let signs: f32 = (0..key.unsigned_abs() as usize).map(sign).sum();
    // A match in the right place counts more than a sign at another step in the same place.
    let known = |a: &&Accidental| {
        let same = |o: &Accidental| o.covers(a);
        own.iter().any(same) || places.signs[..key.unsigned_abs() as usize].iter().flatten().any(same)
    };
    signs - chain.iter().filter(|a| !known(a)).count() as f32
}

/// The digits from 0 to 9, C and C|.
fn meter_shapes() -> Shapes {
    let symbol = |(origin, rows): (f32, &'static [&'static str])| Symbol {
        origin,
        rows,
        open: false,
        // The digits touch each other.
        ends: false,
        min: MIN_DIGIT,
        bonus: 0.0,
        floats: false,
    };
    Shapes::new(&[
        symbol((glyphs::DIGIT_0.0, &glyphs::DIGIT_0.1)),
        symbol((glyphs::DIGIT_1.0, &glyphs::DIGIT_1.1)),
        symbol((glyphs::DIGIT_2.0, &glyphs::DIGIT_2.1)),
        symbol((glyphs::DIGIT_3.0, &glyphs::DIGIT_3.1)),
        symbol((glyphs::DIGIT_4.0, &glyphs::DIGIT_4.1)),
        symbol((glyphs::DIGIT_5.0, &glyphs::DIGIT_5.1)),
        symbol((glyphs::DIGIT_6.0, &glyphs::DIGIT_6.1)),
        symbol((glyphs::DIGIT_7.0, &glyphs::DIGIT_7.1)),
        symbol((glyphs::DIGIT_8.0, &glyphs::DIGIT_8.1)),
        symbol((glyphs::DIGIT_9.0, &glyphs::DIGIT_9.1)),
        symbol((glyphs::COMMON.0, &glyphs::COMMON.1)),
        symbol((glyphs::CUT.0, &glyphs::CUT.1)),
    ])
}

/// Time signature of the page. All staves of a system have to agree on it.
pub fn detect_meter(
    staves: &[CleanStaff],
    systems: &[System],
    clefs: &[Clef],
    keys: &[Accidental],
    barlines: &[Barline],
) -> Option<Meter> {
    /// Where there is no time signature, hardly anything is found at all, so a blurred one is certain if all staves agree.
    const MIN_AGREEING: f32 = 0.2;
    const MIN_FIRST: f32 = 0.7;
    let clefs = &aligned(clefs, staves, systems);
    let shapes = meter_shapes();
    // Index in the order of `meter` and score.
    let mut found: Vec<(usize, f32)> = Vec::new();
    let mut all: Vec<Vec<Vec<Reading>>> = Vec::new();
    let mean = |system: &System, readings: &[Vec<Reading>], k: usize| {
        let own = with_signature(system, staves);
        let score = |i: &usize| readings[i - system.staves.start][k].score;
        own.iter().map(score).sum::<f32>() / own.len() as f32
    };
    for system in systems {
        let readings: Vec<Vec<Reading>> = system
            .staves
            .clone()
            .map(|i| {
                let s = staves[i].spacing;
                // Right after the clef and the key signature.
                let signs = keys.iter().filter(|a| a.staff == i).map(|a| a.view[2]);
                let from = signs.fold(clefs[i].end, f32::max) + 0.3 * s;
                let bars = barlines.iter().filter(|b| b.staff == i).map(|b| b.u0);
                let to = bars.fold(from + 4.5 * s, f32::min);
                read(&staves[i], &shapes, from as i32..to as i32)
            })
            .collect();
        let own = with_signature(system, staves);
        let each = |k: usize| own.iter().map(move |i| (i - system.staves.start, k));
        let agree = |k: usize| own.len() > 1 && each(k).all(|(i, k)| readings[i][k].score >= MIN_AGREEING);
        let scores = (0..readings.first().map_or(0, Vec::len)).map(|k| (k, mean(system, &readings, k)));
        let certain = scores.filter(|&(k, score)| score >= MIN_METER || agree(k));
        found.extend(certain.max_by(|a, b| a.1.total_cmp(&b.1)));
        all.push(readings);
    }
    // The next piece on the page can begin with a clearer one.
    let best = found.iter().map(|f| f.1).fold(0.0, f32::max);
    let (k, score) = *found.iter().find(|f| f.1 >= MIN_FIRST * best)?;
    // Another verse or section can repeat it, and there it must not be read as notes.
    let mut places = Vec::new();
    for (system, readings) in systems.iter().zip(&all) {
        if mean(system, readings, k) < MIN_REPEATED {
            continue;
        }
        for (i, r) in system.staves.clone().zip(readings).filter(|(_, r)| r[k].score > 0.0) {
            let staff = &staves[i];
            let (x, y) = staff.geometry.to_page(r[k].x, staff.step_y(0));
            let zoom = staff.staff.spacing_at(x);
            places.push((i, [x, y, r[k].half_width / staff.spacing * zoom, 2.1 * zoom]));
        }
    }
    let (beats, beat_type, symbol) = meter(k);
    Some(Meter {
        beats,
        beat_type,
        symbol,
        places,
        score,
    })
}

/// Another time signature within the piece.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeterChange {
    pub system: usize,
    /// First measure in the system; after the last barline it holds for the next system.
    pub measure: usize,
    pub meter: Meter,
}

/// The time signature of the page and the changes. A page from the middle of a piece often has only changes, and the first
/// one says nothing about the measures before it.
pub(crate) fn detect_meters(
    staves: &[CleanStaff],
    systems: &[System],
    clefs: &[Clef],
    keys: &[Accidental],
    barlines: &[Barline],
) -> (Option<Meter>, Vec<MeterChange>) {
    let main = detect_meter(staves, systems, clefs, keys, barlines);
    let changes = |main: Option<&Meter>| detect_meter_changes(staves, systems, clefs, keys, barlines, main);
    let first = systems.first().map_or(0..0, |s| s.staves.clone());
    let begins = |m: &Meter| m.places.first().is_none_or(|p| first.contains(&p.0));
    if main.as_ref().is_some_and(begins) {
        let found = changes(main.as_ref());
        return (main, found);
    }
    let found = changes(None);
    let value = |m: &Meter| (m.beats, m.beat_type, m.symbol);
    match main {
        Some(m) if !found.iter().any(|c| c.measure == 0 && value(&c.meter) == value(&m)) => {
            let found = changes(Some(&m));
            (Some(m), found)
        }
        _ => (None, found),
    }
}

/// Time signatures after barlines, and other ones at the beginning of a line. All staves have to agree on them. `main`: that
/// of the page, which is not repeated on the later pages of a piece.
pub(crate) fn detect_meter_changes(
    staves: &[CleanStaff],
    systems: &[System],
    clefs: &[Clef],
    keys: &[Accidental],
    barlines: &[Barline],
    main: Option<&Meter>,
) -> Vec<MeterChange> {
    /// Notes can look a little like digits, but not in all staves.
    const MIN_CHANGE: f32 = 0.35;
    const MIN_SINGLE: f32 = 0.55;
    const MIN_EACH: f32 = 0.2;
    /// Notes hardly look like the same two digits in more than two staves, so blurred digits are still sure there.
    const MIN_DIGITS: f32 = 0.3;
    let shapes = meter_shapes();
    let mut out = Vec::new();
    for (index, system) in systems.iter().enumerate() {
        let lines = with_signature(system, staves);
        let own: Vec<Vec<&Barline>> = lines
            .iter()
            .map(|&i| barlines.iter().filter(|b| b.staff == i).collect())
            .collect();
        let count = own.iter().map(Vec::len).min().unwrap_or(0);
        for measure in 0..=count {
            let mut readings: Vec<Vec<Reading>> = Vec::new();
            for (&i, bars) in lines.iter().zip(&own) {
                let s = staves[i].spacing;
                let from = match measure {
                    0 => {
                        let signs = keys.iter().filter(|a| a.staff == i).map(|a| a.view[2]);
                        signs.fold(clefs[i].end, f32::max) + 0.3 * s
                    }
                    m => bars[m - 1].u1 + 0.2 * s,
                };
                let to = bars.get(measure).map_or(f32::MAX, |b| b.u0).min(from + 3.5 * s);
                let to = to.min(staves[i].cover.width() as f32 - 1.0);
                if to - from < 1.5 * s {
                    break;
                }
                let found = read(&staves[i], &shapes, from as i32..to as i32);
                // No other staff can make up for this one.
                if found.iter().all(|r| r.score < MIN_EACH) {
                    break;
                }
                readings.push(found);
            }
            if readings.len() < lines.len() {
                continue;
            }
            let mean = |k: usize| {
                let all = readings.iter().map(|r| r[k].score);
                if all.clone().any(|v| v < MIN_EACH) {
                    return 0.0;
                }
                all.sum::<f32>() / readings.len() as f32
            };
            let Some(k) = (0..=METERS.len() + 1).max_by(|&a, &b| mean(a).total_cmp(&mean(b))) else {
                continue;
            };
            let score = mean(k);
            let (beats, beat_type, symbol) = meter(k);
            let same = main.is_some_and(|m| (beats, beat_type, symbol) == (m.beats, m.beat_type, m.symbol));
            let min = match readings.len() {
                1 => MIN_SINGLE,
                2 => MIN_CHANGE,
                _ if symbol.is_none() => MIN_DIGITS,
                _ => MIN_CHANGE,
            };
            if score < min || measure == 0 && same {
                continue;
            }
            let places = lines.iter().zip(&readings).map(|(&i, r)| {
                let staff = &staves[i];
                let (x, y) = staff.geometry.to_page(r[k].x, staff.step_y(0));
                let zoom = staff.staff.spacing_at(x);
                (i, [x, y, r[k].half_width / staff.spacing * zoom, 2.1 * zoom])
            });
            out.push(MeterChange {
                system: index,
                measure,
                meter: Meter {
                    beats,
                    beat_type,
                    symbol,
                    places: places.collect(),
                    score,
                },
            });
        }
    }
    out
}

/// Kind of a time signature written by hand
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum WrittenMeter {
    /// Two numbers. They look too different from printed ones to tell which.
    Numbers,
    Symbol(MeterSymbol),
}

/// Staff, and center, half width and half height on the page
type MeterPlace = (usize, [f32; 4]);

/// A time signature written by hand between the key signature and the first note of a system, and its places. All staves
/// have to agree. `taken`: places of notes and rests.
pub(crate) fn written_meter(
    staves: &[CleanStaff],
    system: &System,
    clefs: &[Clef],
    keys: &[Accidental],
    taken: &[(usize, f32)],
) -> Option<(WrittenMeter, Vec<MeterPlace>)> {
    /// Largest distance from the key signature, in staff spacings
    const REACH: f32 = 5.0;
    /// Smallest height of a digit and that of a C with a stroke, in steps
    const DIGIT: f32 = 2.5;
    const STROKE: f32 = 5.0;
    let mut kind = None;
    let mut places = Vec::new();
    for i in system.staves.clone() {
        let staff = &staves[i];
        let s = staff.spacing;
        let signs = keys.iter().filter(|a| a.staff == i).map(|a| a.view[2]);
        let from = signs.fold(clefs[i].end, f32::max) + 0.3 * s;
        let first = taken.iter().filter(|t| t.0 == i).map(|t| t.1);
        let to = first.fold(from + REACH * s, f32::min) - 0.7 * s;
        let step = |y: f32| 2.0 * (staff.step_y(0) - y) / s;
        let all = components(staff, staff.step_y(6)..staff.step_y(-6));
        let high = |c: &&Component| step(c.top) - step(c.bottom) >= DIGIT;
        let own = |c: &&Component| c.left >= from && c.right <= to;
        let own: Vec<&Component> = all.iter().filter(own).filter(high).collect();
        let middle = |c: &Component| (step(c.top) + step(c.bottom)) / 2.0;
        let found = match own[..] {
            [c] if middle(c).abs() < 1.5 => {
                let cut = step(c.top) - step(c.bottom) >= STROKE;
                WrittenMeter::Symbol(if cut { MeterSymbol::Cut } else { MeterSymbol::Common })
            }
            [a, b] if a.left < b.right && b.left < a.right => {
                let (low, high) = (middle(a).min(middle(b)), middle(a).max(middle(b)));
                (low < -1.5 && high > 0.5).then_some(WrittenMeter::Numbers)?
            }
            _ => return None,
        };
        if *kind.get_or_insert(found) != found {
            return None;
        }
        let left = own.iter().map(|c| c.left).fold(f32::MAX, f32::min);
        let right = own.iter().map(|c| c.right).fold(0.0, f32::max);
        let (x, y) = staff.geometry.to_page((left + right) / 2.0, staff.step_y(0));
        let zoom = staff.staff.spacing_at(x);
        places.push((i, [x, y, (right - left) / 2.0 / s * zoom, 2.1 * zoom]));
    }
    Some((kind?, places))
}

fn meter(k: usize) -> (u32, u32, Option<MeterSymbol>) {
    match METERS.get(k) {
        Some(&(beats, beat_type)) => (beats, beat_type, None),
        None if k == METERS.len() => (4, 4, Some(MeterSymbol::Common)),
        None => (2, 2, Some(MeterSymbol::Cut)),
    }
}

/// How well a time signature fits on a staff, and where.
#[derive(Clone, Copy, Default)]
struct Reading {
    score: f32,
    x: f32,
    half_width: f32,
}

/// All time signatures in the order of [`meter`].
fn read(staff: &CleanStaff, shapes: &Shapes, columns: std::ops::Range<i32>) -> Vec<Reading> {
    /// So much the upper digit has to look like the lower one to be the same.
    const MIN_TWIN: f32 = 0.65;
    let s = staff.spacing;
    let digit = |d: usize, step: i32| shapes.best(staff, d, step, columns.clone());
    let mut upper: Vec<Option<Match>> = (0..10).map(|d| digit(d, 2)).collect();
    let lower: Vec<Option<Match>> = (0..10)
        .map(|d| [2, 4, 8].contains(&d).then(|| digit(d, -2)).flatten())
        .collect();
    // In an unusual font, a 4 can look like a 7, but the same digit twice looks alike.
    let best = |all: &[Option<Match>]| {
        let known = all.iter().enumerate().filter_map(|(d, m)| Some((d, (*m)?)));
        known.max_by(|a, b| a.1.score.total_cmp(&b.1.score))
    };
    if let (Some((d @ 4, below)), Some((other, _))) = (best(&lower), best(&upper))
        && other != d
    {
        let half = (below.x, -2);
        let sample = Sample::new(staff, half, below.half_width, 0.9 * s, 0.9 * s, &[1.0]);
        let columns = (below.x - 0.15 * s) as i32..(below.x + 0.15 * s) as i32 + 1;
        if let Some(twin) = sample.best(staff, 2, columns, (0.45 * s) as i32, MIN_TWIN) {
            let score = upper[d].map_or(0.0, |m| m.score).max(below.score);
            upper = vec![None; 10];
            upper[d] = Some(Match { score, ..twin });
        }
    }
    let fraction = |&(beats, beat_type): &(u32, u32)| -> Option<Reading> {
        let below = lower[beat_type as usize]?;
        let (x, half_width, score) = if beats < 10 {
            let m = upper[beats as usize]?;
            (m.x, m.half_width, m.score)
        } else {
            let (a, b) = (upper[beats as usize / 10]?, upper[beats as usize % 10]?);
            let width = b.x + b.half_width - (a.x - a.half_width);
            let adjacent = (0.7 * s..2.2 * s).contains(&(b.x - a.x));
            adjacent.then_some((a.x - a.half_width + width / 2.0, width / 2.0, (a.score + b.score) / 2.0))?
        };
        let centered = (x - below.x).abs() < 0.6 * s;
        centered.then_some(Reading {
            score: (score + below.score) / 2.0,
            x,
            half_width: half_width.max(below.half_width),
        })
    };
    let letter = |k: usize| {
        let m = shapes.best(staff, k, 0, columns.clone())?;
        Some(Reading {
            score: m.score,
            x: m.x,
            half_width: m.half_width,
        })
    };
    let fractions = METERS.iter().map(|m| fraction(m).unwrap_or_default());
    fractions
        .chain([10, 11].map(|k| letter(k).unwrap_or_default()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreadable_clefs_follow_systems_of_the_same_size() {
        use crate::corrections::Joint;
        let clef = |staff: usize, kind: ClefKind, score: f32| Clef {
            staff,
            kind,
            step: 0,
            octave: 0,
            x: 0.0,
            y: 0.0,
            half_width: 1.0,
            score,
            old: false,
            end: 0.0,
            rows: [0.0; 2],
        };
        // Two systems with three staves and one with two of them
        let joint = |k: usize| {
            if [2, 5].contains(&k) {
                Joint::Separate
            } else {
                Joint::System
            }
        };
        let systems = System::from_joints(&(0..7).map(joint).collect::<Vec<_>>());
        let mut found = vec![None; 8];
        found[1] = Some(clef(1, ClefKind::G, 0.2));
        found[7] = Some(clef(7, ClefKind::F, 0.9));
        let kind = |found: &[Option<Clef>]| clef_of_others(4, &systems, found).map(|c| c.kind);
        assert_eq!(kind(&found), Some(ClefKind::G));
        found[1] = None;
        assert_eq!(kind(&found), Some(ClefKind::F));
    }

    #[test]
    fn blurred_digits_in_all_staves_are_a_meter() {
        use crate::drawing::Drawing;
        use crate::symbols::clean_staves;
        let mut page = Drawing::staff();
        page.symbol((glyphs::CLEF_G.0, &glyphs::CLEF_G.1), 100.0, -2, 1.0);
        page.line((600.0, page.y(4)), (600.0, page.y(-4)), 6.0);
        for step in [2, -2] {
            page.symbol((glyphs::DIGIT_2.0, &glyphs::DIGIT_2.1), 640.0, step, 1.0);
        }
        let main = Meter {
            beats: 3,
            beat_type: 2,
            symbol: None,
            places: Vec::new(),
            score: 1.0,
        };
        let found = |blur: f32, staves: usize, main: Option<&Meter>| {
            // Only the digits, or the staff gets lost first.
            let (mut image, blurred) = (page.image().clone(), image::imageops::blur(page.image(), blur));
            for (x, y, pixel) in image.enumerate_pixels_mut().filter(|p| (616..676).contains(&p.0)) {
                let is_line = (-4..=4).step_by(2).any(|step| (y as f32 - page.y(step)).abs() < 2.0);
                if !is_line {
                    *pixel = *blurred.get_pixel(x, y);
                }
            }
            let level = crate::level(&image, crate::Binarization::Auto);
            let lines = crate::detect_staves(&crate::BinaryImage::from_level(&level));
            let views: Vec<CleanStaff> = (0..staves).flat_map(|_| clean_staves(&level, &lines)).collect();
            let systems = System::from_joints(&vec![crate::corrections::Joint::System; staves - 1]);
            let (clefs, bars) = (detect_clefs(&views, &systems), crate::barlines::detect_barlines(&views));
            let mut all = detect_meter_changes(&views, &systems, &clefs, &[], &bars, main);
            all.pop()
                .map(|m| ((m.measure, m.meter.beats, m.meter.beat_type), m.meter.score))
        };
        // So blurred that the score alone says too little
        let blurs = (10..60).map(|k| 0.1 * k as f32);
        let vague = |blur: &f32| found(*blur, 3, Some(&main)).is_some_and(|(_, score)| score < 0.35);
        let blur = blurs.into_iter().find(vague).unwrap();
        assert_eq!(found(blur, 3, Some(&main)).map(|m| m.0), Some((1, 2, 2)));
        assert_eq!(found(blur, 2, Some(&main)), None);
        // On a later page, which does not repeat the one of the piece
        assert_eq!(found(blur, 3, None).map(|m| m.0), Some((1, 2, 2)));
    }

    /// The digits of an old print, which lie between a 4 and a 7
    #[test]
    fn digit_that_looks_like_the_one_below_it() {
        use crate::drawing::Drawing;
        let shapes = meter_shapes();
        let columns = 560..640;
        let page = |gray: u8| {
            let mut page = Drawing::staff();
            for step in [2, -2] {
                page.pale_symbol((glyphs::DIGIT_4.0, &glyphs::DIGIT_4.1), 600.0, step, 1.0, gray);
                page.symbol((glyphs::DIGIT_7.0, &glyphs::DIGIT_7.1), 600.0, step, 1.0);
            }
            page.views().remove(0)
        };
        let score = |view: &CleanStaff, digit: usize, step: i32| {
            let found = shapes.best(view, digit, step, columns.clone());
            found.map_or(0.0, |m| m.score)
        };
        let like_seven = |v: &CleanStaff| score(v, 7, 2) > score(v, 4, 2) && score(v, 4, -2) > score(v, 2, -2);
        let view = (0..25).map(|k| page(10 * k)).find(like_seven).unwrap();
        let all = read(&view, &shapes, columns.clone());
        let best = (0..all.len()).max_by(|&a, &b| all[a].score.total_cmp(&all[b].score));
        assert_eq!(best.map(meter), Some((4, 4, None)));
    }

    #[test]
    fn number_of_the_measure_is_no_sharp() {
        use crate::drawing::Drawing;
        // The next line has another key, which the unclear one could share.
        let staff = |sharps: usize| {
            let mut page = Drawing::staff();
            page.symbol((glyphs::CLEF_G.0, &glyphs::CLEF_G.1), 80.0, -2, 1.0);
            for (n, step) in [4, 1, 5, 2, -1].into_iter().enumerate().take(sharps) {
                page.sign(AccidentalKind::Sharp, 130.0 + 20.0 * n as f32, step, 1.0);
            }
            for x in [168.0, 178.0].into_iter().filter(|_| sharps == 2) {
                page.line((x, page.y(7)), (x, page.y(6)), 6.0);
            }
            page.views().remove(0)
        };
        let views = vec![staff(2), staff(5), staff(5)];
        let systems = System::from_joints(&[crate::corrections::Joint::Separate; 2]);
        let clefs = detect_clefs(&views, &systems);
        let mut signs = crate::accidentals::detect_accidentals(&views, &[], false);
        assert_eq!(
            detect_keys(&views, &systems, &clefs, &mut signs, &[None; 3]).0,
            [2, 5, 5]
        );
    }

    #[test]
    fn meter_at_the_beginning() {
        use crate::drawing::Drawing;
        use crate::symbols::clean_staves;
        let staff = |digits: [(f32, [&'static str; 40]); 2], blur: f32| {
            let mut page = Drawing::staff();
            page.symbol((glyphs::CLEF_G.0, &glyphs::CLEF_G.1), 100.0, -2, 1.0);
            page.line((600.0, page.y(4)), (600.0, page.y(-4)), 6.0);
            for ((origin, rows), step) in digits.into_iter().zip([2, -2]) {
                page.symbol((origin, &rows), 170.0, step, 1.0);
            }
            let (mut image, blurred) = (page.image().clone(), image::imageops::blur(page.image(), blur));
            for (x, y, pixel) in image.enumerate_pixels_mut().filter(|p| (146..196).contains(&p.0)) {
                let is_line = (-4..=4).step_by(2).any(|step| (y as f32 - page.y(step)).abs() < 2.0);
                if !is_line {
                    *pixel = *blurred.get_pixel(x, y);
                }
            }
            let level = crate::level(&image, crate::Binarization::Auto);
            let lines = crate::detect_staves(&crate::BinaryImage::from_level(&level));
            clean_staves(&level, &lines).remove(0)
        };
        let found = |views: &[CleanStaff], joint: crate::corrections::Joint| {
            let systems = System::from_joints(&vec![joint; views.len() - 1]);
            let (clefs, bars) = (detect_clefs(views, &systems), crate::barlines::detect_barlines(views));
            detect_meter(views, &systems, &clefs, &[], &bars).map(|m| ((m.beats, m.beat_type), m.score))
        };
        use crate::corrections::Joint;
        let (two, three, four) = (glyphs::DIGIT_2, glyphs::DIGIT_3, glyphs::DIGIT_4);
        let pair = |blur: f32| [staff([two, two], blur), staff([two, two], blur)];
        // So blurred that a single one says too little
        let mut blurs = (10..60).map(|k| 0.1 * k as f32);
        let blur = blurs.find(|&b| found(&pair(b)[..1], Joint::System).is_none()).unwrap();
        let score = found(&pair(blur), Joint::System).unwrap();
        assert!(score.0 == (2, 2) && score.1 < MIN_METER, "{score:?}");
        // The next piece begins with a clearer one.
        let mut blurs = (0..60).map(|k| 0.1 * k as f32);
        let blurred = |b: f32| found(&pair(b)[..1], Joint::System).is_some_and(|m| m.1 < 0.6);
        let first = staff([two, two], blurs.find(|&b| blurred(b)).unwrap());
        let views = [first, staff([three, four], 0.0)];
        assert_eq!(found(&views, Joint::Separate).map(|m| m.0), Some((2, 2)));
    }

    #[test]
    fn page_from_the_middle_of_a_piece_has_only_changes_of_the_meter() {
        use crate::drawing::Drawing;
        type Digits = (f32, [(f32, [&'static str; 40]); 2]);
        let staff = |signs: &[Digits]| {
            let mut page = Drawing::staff();
            page.symbol((glyphs::CLEF_G.0, &glyphs::CLEF_G.1), 100.0, -2, 1.0);
            page.line((600.0, page.y(4)), (600.0, page.y(-4)), 6.0);
            for (x, digits) in signs {
                for ((origin, rows), step) in digits.iter().zip([2, -2]) {
                    page.symbol((*origin, rows), *x, step, 1.0);
                }
            }
            page.views().remove(0)
        };
        let found = |first: &[Digits], second: &[Digits]| {
            let views = [staff(first), staff(second)];
            let systems = System::from_joints(&[crate::corrections::Joint::Separate]);
            let (clefs, bars) = (detect_clefs(&views, &systems), crate::barlines::detect_barlines(&views));
            let (main, changes) = detect_meters(&views, &systems, &clefs, &[], &bars);
            let changes = changes.iter().map(|c| (c.system, c.measure, c.meter.beats));
            (main.map(|m| m.beats), changes.collect::<Vec<_>>())
        };
        let (two, three) = (glyphs::DIGIT_2, glyphs::DIGIT_3);
        let (start, later) = ((170.0, [two, two]), (640.0, [three, two]));
        assert_eq!(found(&[later], &[start]), (None, vec![(0, 1, 3), (1, 0, 2)]));
        assert_eq!(found(&[later], &[]), (None, vec![(0, 1, 3)]));
        assert_eq!(found(&[start, later], &[start]).0, Some(2));
    }

    #[test]
    fn small_eight_below_a_clef() {
        use crate::drawing::Drawing;
        let eight = |page: &mut Drawing, x: f32, step: i32| {
            page.symbol((glyphs::DIGIT_8.0, &glyphs::DIGIT_8.1), x, step, 0.55);
        };
        let octave = |draw: &dyn Fn(&mut Drawing)| {
            let mut page = Drawing::staff();
            page.symbol((glyphs::CLEF_G.0, &glyphs::CLEF_G.1), 100.0, -2, 1.0);
            draw(&mut page);
            let clef = detect_clefs(&page.views(), &System::from_joints(&[])).remove(0);
            assert_eq!((clef.kind, clef.step), (ClefKind::G, -2));
            (clef.octave, clef.middle())
        };
        let (_, usual) = octave(&|_| ());
        assert_eq!(octave(&|_| ()), (0, usual));
        assert_eq!(octave(&|page| eight(page, 98.0, -9)), (-1, usual - 7));
        // Part of a number, and further down
        let number = |page: &mut Drawing| (0..3).for_each(|k| eight(page, 98.0 + 18.0 * k as f32, -9));
        assert_eq!(octave(&number), (0, usual));
        assert_eq!(octave(&|page| eight(page, 98.0, -13)), (0, usual));
    }

    #[test]
    fn a_voice_keeps_its_octave() {
        use crate::corrections::Joint;
        let clef = |staff: usize, octave: i32| {
            Some(Clef {
                staff,
                kind: ClefKind::G,
                step: -2,
                octave,
                x: 0.0,
                y: 0.0,
                half_width: 1.0,
                score: 1.0,
                old: false,
                end: 0.0,
                rows: [0.0; 2],
            })
        };
        // Three systems of two staves
        let joint = |k: usize| if k % 2 == 1 { Joint::Separate } else { Joint::System };
        let systems = System::from_joints(&(0..5).map(joint).collect::<Vec<_>>());
        let octaves = |read: [i32; 6]| -> Vec<i32> {
            let mut found: Vec<Option<Clef>> = (0..6).map(|i| clef(i, read[i])).collect();
            agree_on_octaves(&mut found, &systems);
            found.iter().flatten().map(|c| c.octave).collect()
        };
        assert_eq!(octaves([0, -1, 0, 0, 0, -1]), [0, -1, 0, -1, 0, -1]);
        assert_eq!(octaves([0, 0, 0, -1, 0, 0]), [0; 6]);
    }

    #[test]
    fn small_eight_below_a_clef_within_the_line() {
        use crate::corrections::Joint;
        use crate::drawing::Drawing;
        // The first of two lines begins with an F clef or with a G clef, with or without the 8.
        let octaves = |first: (ClefKind, bool), eight: bool| -> Vec<i32> {
            const SIZE: f32 = 0.8;
            let digit = (glyphs::DIGIT_8.0, &glyphs::DIGIT_8.1[..]);
            let (g, f) = (
                (glyphs::CLEF_G.0, &glyphs::CLEF_G.1[..]),
                (glyphs::CLEF_F.0, &glyphs::CLEF_F.1[..]),
            );
            let mut page = Drawing::staff();
            if first.0 == ClefKind::G {
                page.symbol(g, 100.0, -2, 1.0);
                page.symbol(f, 400.0, 2, SIZE);
            } else {
                page.symbol(f, 100.0, 2, 1.0);
            }
            if first.1 {
                page.symbol(digit, 98.0, -9, 0.55);
            }
            page.symbol(g, 700.0, -2, SIZE);
            if eight {
                page.symbol(digit, 698.5, -7, 0.55 * SIZE);
            }
            let mut next = Drawing::staff();
            next.symbol(f, 100.0, 2, 1.0);
            let staves = [page.views().remove(0), next.views().remove(0)];
            let systems = System::from_joints(&[Joint::Separate]);
            let clefs = detect_clefs(&staves, &systems);
            let found = detect_clef_changes(&staves, &systems, &[], &clefs);
            found
                .iter()
                .filter(|c| c.kind == ClefKind::G)
                .map(|c| c.octave)
                .collect()
        };
        assert_eq!(octaves((ClefKind::F, false), true), [-1]);
        assert_eq!(octaves((ClefKind::F, false), false), [0]);
        // It is the clef of the same voice.
        assert_eq!(octaves((ClefKind::G, true), false), [-1]);
        assert_eq!(octaves((ClefKind::G, false), false), [0]);
    }

    /// Two systems of one staff each with these clefs: line, column and size
    fn changes(clefs: &[(ClefKind, usize, f32, f32)]) -> Vec<(usize, ClefKind, i32)> {
        use crate::corrections::Joint;
        use crate::drawing::Drawing;
        let staff = |line: usize| {
            let mut page = Drawing::staff();
            for &(kind, _, x, size) in clefs.iter().filter(|c| c.1 == line) {
                let (step, origin, rows): (i32, f32, &[&str]) = match kind {
                    ClefKind::G => (-2, glyphs::CLEF_G.0, &glyphs::CLEF_G.1),
                    ClefKind::F => (2, glyphs::CLEF_F.0, &glyphs::CLEF_F.1),
                    ClefKind::C => (2, glyphs::CLEF_C.0, &glyphs::CLEF_C.1),
                    ClefKind::Percussion => unreachable!(),
                };
                page.symbol((origin, rows), x, step, size);
            }
            page.views().remove(0)
        };
        let staves = [staff(0), staff(1)];
        let systems = System::from_joints(&[Joint::Separate]);
        let clefs = detect_clefs(&staves, &systems);
        let found = detect_clef_changes(&staves, &systems, &[], &clefs);
        found.iter().map(|c| (c.staff, c.kind, c.step)).collect()
    }

    #[test]
    fn c_clef_that_is_hardly_more_than_a_block() {
        use crate::drawing::Drawing;
        const SIZE: f32 = 0.85;
        // How far each clef is smeared to both sides, in pixels
        const SMEARED: i32 = 12;
        let clef = |(origin, rows): (f32, &[&str]), step: i32| {
            let mut page = Drawing::staff();
            for dx in -SMEARED..=SMEARED {
                page.symbol((origin, rows), 100.0 + dx as f32, step, SIZE);
            }
            detect_clefs(&page.views(), &System::from_joints(&[])).remove(0)
        };
        let c = clef((glyphs::CLEF_C.0, &glyphs::CLEF_C.1), 2);
        assert_eq!((c.kind, c.step), (ClefKind::C, 2));
        assert!(c.score > 0.0 && c.score < MIN_C_CLEF, "{}", c.score);
        assert_eq!(clef((glyphs::CLEF_F.0, &glyphs::CLEF_F.1), 2).kind, ClefKind::F);
    }

    #[test]
    fn changes_to_a_c_clef() {
        let (c, f) = (ClefKind::C, ClefKind::F);
        // The next line shows what it looks like.
        assert_eq!(
            changes(&[(f, 0, 80.0, 1.0), (c, 0, 700.0, 0.8), (c, 1, 80.0, 1.0)]),
            [(0, c, 2)]
        );
        assert_eq!(
            changes(&[
                (f, 0, 80.0, 1.0),
                (c, 0, 500.0, 0.8),
                (f, 0, 900.0, 0.8),
                (c, 1, 80.0, 1.0)
            ]),
            [(0, c, 2), (0, f, 2)]
        );
        assert_eq!(changes(&[(f, 0, 80.0, 1.0), (c, 1, 80.0, 1.0)]), []);
        // Another size makes it less clear, but the clefs around it show that there has to be one.
        let doubtful = (c, 0, 500.0, 0.6);
        assert_eq!(changes(&[(f, 0, 80.0, 1.0), doubtful, (c, 1, 80.0, 1.0)]), [(0, c, 2)]);
        assert_eq!(
            changes(&[(f, 0, 80.0, 1.0), doubtful, (f, 0, 900.0, 0.8), (c, 1, 80.0, 1.0)]),
            [(0, c, 2), (0, f, 2)]
        );
    }

    #[test]
    fn line_without_a_key_signature_below_others_with_one() {
        use crate::corrections::Joint;
        use crate::drawing::Drawing;
        // Three lines in E flat major, then a new piece without signs
        let staff = |flats: bool, meter: bool| {
            let mut page = Drawing::staff();
            page.symbol((glyphs::CLEF_G.0, &glyphs::CLEF_G.1), 80.0, -2, 1.0);
            for (n, step) in [0, 3, -1].into_iter().enumerate().filter(|_| flats) {
                page.sign(AccidentalKind::Flat, 130.0 + 22.0 * n as f32, step, 1.0);
            }
            for step in [2, -2].into_iter().filter(|_| meter) {
                page.symbol((glyphs::DIGIT_4.0, &glyphs::DIGIT_4.1), 140.0, step, 1.0);
            }
            page.views().remove(0)
        };
        let keys = |last: &[bool]| {
            let mut staves: Vec<CleanStaff> = (0..3).map(|_| staff(true, false)).collect();
            staves.extend(last.iter().map(|&meter| staff(false, meter)));
            let systems = System::from_joints(&vec![Joint::Separate; staves.len() - 1]);
            let clefs = detect_clefs(&staves, &systems);
            let mut signs = crate::accidentals::detect_accidentals(&staves, &[], false);
            detect_keys(&staves, &systems, &clefs, &mut signs, &vec![None; systems.len()]).0
        };
        assert_eq!(keys(&[true, false]), [-3, -3, -3, 0, 0]);
    }

    #[test]
    fn flat_of_a_key_with_a_short_stroke() {
        use crate::drawing::Drawing;
        let flat = |page: &mut Drawing, x: f32, step: i32, rows: usize| {
            let shape = (glyphs::FLAT.0 - rows as f32, &glyphs::FLAT.1[rows..]);
            // Bold
            for (dx, dy) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                page.symbol((shape.0 - dy, shape.1), x + dx, step, 1.0);
            }
        };
        let staff = |rows: usize| {
            let mut page = Drawing::staff();
            page.symbol((glyphs::CLEF_G.0, &glyphs::CLEF_G.1), 80.0, -2, 1.0);
            flat(&mut page, 130.0, 0, 0);
            flat(&mut page, 158.0, 3, 0);
            flat(&mut page, 186.0, -1, rows);
            page.views().remove(0)
        };
        let staves = [staff(0), staff(0), staff(17)];
        let systems = System::from_joints(&[crate::corrections::Joint::Separate; 2]);
        let clefs = detect_clefs(&staves, &systems);
        let mut signs = crate::accidentals::detect_accidentals(&staves, &[], false);
        let (keys, own) = detect_keys(&staves, &systems, &clefs, &mut signs, &[None; 3]);
        assert_eq!(keys, [-3; 3]);
        let last: Vec<&Accidental> = own.iter().filter(|a| a.staff == 2).collect();
        assert_eq!(last.len(), 3);
    }

    #[test]
    fn signs_of_a_key_are_at_their_letters() {
        for (kind, step) in [(ClefKind::G, -2), (ClefKind::F, 2), (ClefKind::C, 0)] {
            let clef = Clef {
                staff: 0,
                kind,
                step,
                octave: 0,
                x: 0.0,
                y: 0.0,
                half_width: 0.0,
                score: 1.0,
                old: false,
                end: 0.0,
                rows: [0.0; 2],
            };
            for key in [-7, 7] {
                let letter = |n| (clef.middle() + key_step(&clef, key < 0, n)).rem_euclid(7);
                assert_eq!(
                    (0..7).map(letter).collect::<Vec<_>>(),
                    key_letters(key).collect::<Vec<_>>()
                );
            }
        }
    }

    #[test]
    fn signs_of_a_chord_right_behind_the_clef_are_no_key() {
        use crate::accidentals::detect_accidentals;
        use crate::drawing::{Drawing, SPACING};
        let key = |order: [usize; 2]| {
            let mut page = Drawing::staff();
            page.symbol((glyphs::CLEF_G.0, &glyphs::CLEF_G.1), 80.0, -2, 1.0);
            // Upright strokes, as on every real page
            for x in [400.0, 600.0, 800.0, 1000.0] {
                page.line((x, page.y(4)), (x, page.y(-4)), 3.0);
            }
            let clef = detect_clefs(&page.views(), &System::from_joints(&[]))[0];
            for (k, n) in order.into_iter().enumerate() {
                let x = 80.0 + (2.5 + 1.1 * k as f32) * SPACING;
                page.sign(AccidentalKind::Sharp, x, key_step(&clef, false, n), 1.0);
            }
            let views = page.views();
            let systems = System::from_joints(&[]);
            let clefs = detect_clefs(&views, &systems);
            let mut signs = detect_accidentals(&views, &[], false);
            assert_eq!(signs.len(), 2);
            detect_keys(&views, &systems, &clefs, &mut signs, &[]).0
        };
        assert_eq!(key([0, 1]), [2]);
        assert_eq!(key([1, 0]), [0]);
    }

    #[test]
    fn keys_follow_the_circle_of_fifths() {
        let letters = |key| {
            key_letters(key)
                .map(|l| b"CDEFGAB"[l as usize] as char)
                .collect::<String>()
        };
        assert_eq!(
            (letters(4), letters(-3), letters(0)),
            ("FCGD".into(), "BEA".into(), String::new())
        );
    }

    /// Too smeared for the shapes, but still like the clef of the other line
    #[test]
    fn smeared_clef_like_the_one_of_the_next_line() {
        use crate::corrections::Joint;
        use crate::drawing::Drawing;
        let staff = |clef: bool, smeared: bool| {
            let mut page = Drawing::staff();
            if clef {
                page.symbol((glyphs::CLEF_C.0, &glyphs::CLEF_C.1), 100.0, 2, 0.9);
            }
            if smeared {
                page.line((112.0, page.y(6)), (112.0, page.y(2)), 23.0);
            }
            page.views().remove(0)
        };
        let score = |staves: &[CleanStaff]| {
            let joints = vec![Joint::Separate; staves.len() - 1];
            let clef = detect_clefs(staves, &System::from_joints(&joints)).remove(0);
            (clef.score > 0.0).then_some((clef.kind, clef.step))
        };
        assert_eq!(score(&[staff(true, true)]), None);
        assert_eq!(score(&[staff(true, true), staff(true, false)]), Some((ClefKind::C, 2)));
        assert_eq!(score(&[staff(false, true), staff(true, false)]), None);
    }
}

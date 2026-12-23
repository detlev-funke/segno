//! Clefs, key signatures and time signatures, detected before the noteheads.
//!
//! All of them have a fixed place: they follow each other at the start of the line, and clefs and digits are at
//! known heights. The staves of a system support each other.

use crate::accidentals::{Accidental, AccidentalKind, best_sign, shapes};
use crate::barlines::Barline;
use crate::glyphs;
use crate::shapes::{Match, Shapes, Symbol, find};
use crate::symbols::CleanStaff;
use crate::systems::System;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClefKind {
    G,
    F,
    C,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clef {
    pub staff: usize,
    pub kind: ClefKind,
    /// Step of the line whose pitch the clef fixes (half staff spacings above the middle line).
    pub step: i32,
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
        };
        pitch - self.step
    }

    /// Is the point on the printed clef?
    pub fn contains(&self, x: f32, y: f32) -> bool {
        (x - self.x).abs() <= self.half_width && (self.rows[0]..=self.rows[1]).contains(&y)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeterSymbol {
    Common,
    Cut,
}

#[derive(Clone, Debug, PartialEq)]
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
/// Clefs differ most between fonts, but there is nothing to confuse them with.
const MIN_CLEF: f32 = 0.12;
const MIN_C_CLEF: f32 = 0.22;
/// Minimum of a single digit and of a whole time signature, averaged over the system.
const MIN_DIGIT: f32 = 0.15;
const MIN_METER: f32 = 0.3;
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

/// Image of a clef in smaller sizes, to be found again.
struct Sample {
    step: i32,
    sizes: Vec<SampleSize>,
}

struct SampleSize {
    /// Offset from the center at the height of the line, and the coverage there.
    points: Vec<(i32, i32, f32)>,
    half_width: f32,
    above: f32,
    below: f32,
}

impl Sample {
    const SIZES: [f32; 6] = [0.66, 0.71, 0.76, 0.81, 0.86, 0.92];

    fn new(staff: &CleanStaff, clef: &Clef) -> Self {
        let cover = &staff.cover;
        let geometry = &staff.geometry;
        let y0 = staff.step_y(clef.step);
        let start = geometry.from_page(clef.x - clef.half_width, clef.y).0;
        let (x0, half) = ((start + clef.end) / 2.0, (clef.end - start) / 2.0);
        let above = y0 - geometry.from_page(clef.x, clef.rows[0]).1;
        let below = geometry.from_page(clef.x, clef.rows[1]).1 - y0;
        // Rows at line height say nothing, so they take the mean of their neighbors.
        let at = |x: f32, y: f32| {
            let (x, y) = (x.round() as i32, y.round() as i32);
            let known = |y: i32| y >= 0 && y < cover.height() as i32 && cover.known(y as usize);
            let value = |y: i32| {
                if x >= 0 && x < cover.width() as i32 {
                    cover.at(x as usize, y as usize)
                } else {
                    0.0
                }
            };
            let up = (0..8).map(|d| y - d).find(|&y| known(y)).map(value);
            let down = (0..8).map(|d| y + d).find(|&y| known(y)).map(value);
            match (up, down) {
                (Some(a), Some(b)) => (a + b) / 2.0,
                (a, b) => a.or(b).unwrap_or(0.0),
            }
        };
        let margin = 0.2 * staff.spacing;
        let size = |r: f32| {
            let columns = (-(half * r + margin) as i32..=(half * r + margin) as i32).step_by(2);
            let rows = (-(above * r + margin) as i32..=(below * r + margin) as i32).step_by(2);
            let points = rows.flat_map(|dy| columns.clone().map(move |dx| (dx, dy)));
            SampleSize {
                points: points
                    .map(|(dx, dy)| (dx, dy, at(x0 + dx as f32 / r, y0 + dy as f32 / r)))
                    .collect(),
                half_width: half * r,
                above: above * r,
                below: below * r,
            }
        };
        Self {
            step: clef.step,
            sizes: Self::SIZES.map(size).into(),
        }
    }

    /// Places behind `from` that look like the sample.
    fn find(&self, staff: &CleanStaff, from: f32, bars: &[Barline]) -> Vec<Match> {
        const MIN_COARSE: f32 = 0.45;
        const MIN_LIKENESS: f32 = 0.68;
        let y = staff.step_y(self.step).round() as i32;
        let mut hits: Vec<Match> = Vec::new();
        for size in &self.sizes {
            let first = (from + size.half_width) as i32;
            for x in (first..(staff.cover.width() as f32 - size.half_width) as i32).step_by(4) {
                if size.likeness(staff, x, y, 5) < MIN_COARSE {
                    continue;
                }
                let near = (-2..=2).flat_map(|dy| (-4..=4).step_by(2).map(move |dx| (x + dx, y + dy)));
                let scored = near.map(|(x, y)| (x, y, size.likeness(staff, x, y, 1)));
                let Some((x, y, score)) = scored.max_by(|a, b| a.2.total_cmp(&b.2)) else {
                    continue;
                };
                if score >= MIN_LIKENESS {
                    hits.push(Match {
                        symbol: 0,
                        step: self.step,
                        x: x as f32,
                        y: y as f32,
                        half_width: size.half_width,
                        above: size.above,
                        below: size.below,
                        score,
                    });
                }
            }
        }
        hits.retain(|h| {
            !bars
                .iter()
                .any(|b| h.x + h.half_width > b.u0 && h.x - h.half_width < b.u1)
        });
        hits.sort_by(|a, b| b.score.total_cmp(&a.score));
        let mut kept: Vec<Match> = Vec::new();
        for h in hits {
            if !kept.iter().any(|k| (k.x - h.x).abs() < k.half_width + h.half_width) {
                kept.push(h);
            }
        }
        kept
    }
}

impl SampleSize {
    /// Correlation between the sample and the staff, using every `skip`th point.
    fn likeness(&self, staff: &CleanStaff, x: i32, y: i32, skip: usize) -> f32 {
        let cover = &staff.cover;
        let (mut n, mut a, mut b, mut aa, mut bb, mut ab) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
        for &(dx, dy, v) in self.points.iter().step_by(skip) {
            let (x, y) = (x + dx, y + dy);
            let inside = x >= 0 && y >= 0 && (x as usize) < cover.width() && (y as usize) < cover.height();
            if !inside || !cover.known(y as usize) {
                continue;
            }
            let w = cover.at(x as usize, y as usize);
            n += 1.0;
            a += v;
            b += w;
            aa += v * v;
            bb += w * w;
            ab += v * w;
        }
        let spread = (aa - a * a / n) * (bb - b * b / n);
        if n < 10.0 || spread <= 0.0 {
            0.0
        } else {
            (ab - a * b / n) / spread.sqrt()
        }
    }
}

/// Clefs within the lines, which are smaller. Each of them changes the clef that is valid there.
pub fn detect_clef_changes(staves: &[CleanStaff], barlines: &[Barline], clefs: &[Clef]) -> Vec<Clef> {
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
    let samples = KINDS.into_iter().filter_map(|(kind, step)| {
        let own = clefs
            .iter()
            .filter(|c| c.kind == kind && c.step == step && !c.old && c.score > MIN_SAMPLE);
        let best = own.max_by(|a, b| a.score.total_cmp(&b.score))?;
        Some((kind, Sample::new(&staves[best.staff], best)))
    });
    let samples: Vec<(ClefKind, Sample)> = samples.collect();
    let mut out = Vec::new();
    for (i, staff) in staves.iter().enumerate() {
        let bars: Vec<Barline> = barlines.iter().filter(|b| b.staff == i).copied().collect();
        let places = shapes.iter().zip(KINDS).flat_map(|(shape, (kind, step))| {
            let found = find(staff, shape, std::iter::once(step), &bars);
            found.into_iter().map(move |m| (kind, m))
        });
        let mut places: Vec<(ClefKind, Match)> = places.collect();
        for (kind, sample) in &samples {
            for m in sample.find(staff, clefs[i].end, &bars) {
                let clash = |o: &Match| (o.x - m.x).abs() < o.half_width + m.half_width;
                if !places.iter().any(|(_, o)| clash(o)) {
                    places.push((*kind, m));
                }
            }
        }
        places.retain(|(_, m)| m.x - m.half_width > clefs[i].end);
        places.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
        let mut valid = (clefs[i].kind, clefs[i].step);
        for (kind, m) in places {
            if (kind, m.step) != valid {
                valid = (kind, m.step);
                out.push(clef(staff, i, kind, &m));
            }
        }
    }
    out
}

fn clef(staff: &CleanStaff, index: usize, kind: ClefKind, m: &Match) -> Clef {
    let page = m.to_page(staff);
    Clef {
        staff: index,
        kind,
        step: m.step,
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
    let find = |i: usize| -> Option<Clef> {
        let staff = &staves[i];
        let s = staff.spacing;
        let columns = (1.2 * s) as i32..(5.0 * s) as i32;
        let best = |&(kind, step, shape): &(ClefKind, i32, usize)| {
            Some((kind, shapes.best(staff, shape, step, columns.clone())?))
        };
        // C clefs are rare and consist of strokes that other shapes have as well.
        let sure = |(kind, m): &(ClefKind, Match)| *kind != ClefKind::C || m.score >= MIN_C_CLEF;
        let hits = CLEFS.iter().filter_map(best).filter(sure);
        let (kind, m) = hits.max_by(|a, b| a.1.score.total_cmp(&b.1.score))?;
        Some(Clef {
            old: m.symbol == OLD_F,
            ..clef(staff, i, kind, &m)
        })
    };
    let found: Vec<Option<Clef>> = (0..staves.len()).map(find).collect();
    (0..staves.len())
        .map(|i| {
            found[i].unwrap_or_else(|| {
                let place = systems
                    .iter()
                    .find(|s| s.staves.contains(&i))
                    .map_or(0, |s| i - s.staves.start);
                let others = systems
                    .iter()
                    .filter_map(|s| found.get(s.staves.start + place).copied()?);
                let model = others.max_by(|a, b| a.score.total_cmp(&b.score));
                let (kind, step) = model.map_or((ClefKind::G, -2), |c| (c.kind, c.step));
                let staff = &staves[i].staff;
                Clef {
                    staff: i,
                    kind,
                    step,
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

/// Key signature of each system as the number of sharps, negative for flats. The signs that belong to it are
/// moved from `signs` to the second list. `fixed`: keys that are already known.
pub fn detect_keys(
    staves: &[CleanStaff],
    systems: &[System],
    clefs: &[Clef],
    signs: &mut Vec<Accidental>,
    fixed: &[Option<i32>],
) -> (Vec<i32>, Vec<Accidental>) {
    let chains = |gap: f32| -> Vec<Vec<Accidental>> {
        let of = |i: usize| chain(&staves[i], &clefs[i], i, signs, gap);
        (0..staves.len()).map(of).collect()
    };
    // Signs of the first note must not count, but once the key is known, a missing sign may leave a gap.
    let (close, all) = (chains(0.8), chains(1.6));
    let shapes = shapes();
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
    let places = |i: usize, key: i32| &places[i][(key > 0) as usize];
    const KEYS: std::ops::RangeInclusive<i32> = -7..=7;
    const SURE_SIGN: f32 = 0.25;
    // Support of each system for each key, averaged over its staves.
    let support = |system: &System| -> Vec<f32> {
        let n = system.staves.len() as f32;
        let sum = |key: i32| {
            system
                .staves
                .clone()
                .map(|i| agreement(&close[i], places(i, key), &clefs[i], key))
                .sum::<f32>()
        };
        KEYS.map(|key| sum(key) / n).collect()
    };
    let supports: Vec<Vec<f32>> = systems.iter().map(support).collect();
    let page = |k: usize| supports.iter().map(|s| s[k]).sum::<f32>() / supports.len().max(1) as f32;
    let mut own = Vec::new();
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
            let found = previous.filter(|_| bare).unwrap_or(best as i32 - 7);
            let key = fixed.get(n).copied().flatten().unwrap_or(found);
            previous = Some(key);
            for i in system.staves.clone() {
                let found = matching(&all[i], &clefs[i], key);
                let expected = places(i, key).signs.iter().take(key.unsigned_abs() as usize);
                let missed = expected.flatten().filter(|m| !found.iter().any(|a| a.step == m.step));
                own.extend(missed.copied().collect::<Vec<_>>());
                own.extend(found);
            }
            key
        })
        .collect();
    signs.retain(|a| !own.iter().any(|o: &Accidental| o.staff == a.staff && o.covers(a)));
    (keys, own)
}

/// Step of the `n`th sign of a key signature.
fn key_step(clef: &Clef, flat: bool, n: usize) -> i32 {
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
            let hit = best_sign(staff, shapes, kind, step, MIN_SIGN, columns.clone());
            let y = staff.step_y(step);
            let rows = (y - 1.5 * s).max(0.0) as usize..((y + 0.7 * s) as usize).min(staff.cover.height());
            let dark = |x: usize| {
                let known = rows.clone().filter(|&y| staff.cover.known(y));
                known.map(|y| staff.cover.at(x, y)).fold(0.0, f32::max) > INK
            };
            out.ink[n] = columns
                .filter(|&x| x >= 0 && dark((x as usize).min(staff.cover.width() - 1)))
                .count() as f32
                > 0.4 * s;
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

/// Number of signs that speak for the key minus those that are missing or too much.
fn agreement(chain: &[Accidental], places: &KeyPlaces, clef: &Clef, key: i32) -> f32 {
    /// Something is there, but it is not clear what.
    const UNCLEAR: f32 = 0.2;
    let own = matching(chain, clef, key);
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

/// Time signature of the page. All staves of a system have to agree on it.
pub fn detect_meter(
    staves: &[CleanStaff],
    systems: &[System],
    clefs: &[Clef],
    keys: &[Accidental],
    barlines: &[Barline],
) -> Option<Meter> {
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
    let shapes = Shapes::new(&[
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
    ]);
    let mut best: Option<Meter> = None;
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
        let n = readings.len() as f32;
        for k in 0..readings.first().map_or(0, Vec::len) {
            let score = readings.iter().map(|r| r[k].score).sum::<f32>() / n;
            if score < best.as_ref().map_or(MIN_METER, |b| b.score) {
                continue;
            }
            let (beats, beat_type, symbol) = meter(k);
            let place = |(i, r): (usize, &Vec<Reading>)| {
                let staff = &staves[i];
                let (x, y) = staff.geometry.to_page(r[k].x, staff.step_y(0));
                let zoom = staff.staff.spacing_at(x);
                (r[k].score > 0.0).then_some((i, [x, y, r[k].half_width / staff.spacing * zoom, 2.1 * zoom]))
            };
            best = Some(Meter {
                beats,
                beat_type,
                symbol,
                places: system.staves.clone().zip(&readings).filter_map(place).collect(),
                score,
            });
        }
    }
    best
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
    let s = staff.spacing;
    let digit = |d: usize, step: i32| shapes.best(staff, d, step, columns.clone());
    let upper: Vec<Option<Match>> = (0..10).map(|d| digit(d, 2)).collect();
    let lower: Vec<Option<Match>> = (0..10)
        .map(|d| [2, 4, 8].contains(&d).then(|| digit(d, -2)).flatten())
        .collect();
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
    fn signs_of_a_key_are_at_their_letters() {
        for (kind, step) in [(ClefKind::G, -2), (ClefKind::F, 2), (ClefKind::C, 0)] {
            let clef = Clef {
                staff: 0,
                kind,
                step,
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
}

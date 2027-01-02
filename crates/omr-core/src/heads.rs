//! Noteheads and their step in the staff.
//!
//! Heads with a stem are searched starting from the stem. It fixes the x position and the side (stem up:
//! head on the left, stem down: head on the right), and the staff lines fix the possible heights. What is left
//! is to check for each step whether a head fits there. Whole notes have no stem and are searched separately.

#[path = "handwriting.rs"]
mod handwriting;
#[path = "torn_wholes.rs"]
mod torn_wholes;
pub(crate) use torn_wholes::wholes_in_empty_measures;

use crate::accidentals::{Accidental, AccidentalKind, CERTAIN, KINDS, best_sign, small_signs};
use crate::articulations::Articulation;
use crate::barlines::{Barline, measure_index};
use crate::dewarp::DewarpOptions;
use crate::dynamics::Dynamic;
use crate::fingerings::Fingering;
use crate::graces::Grace;
use crate::rests::Rest;
use crate::rhythm::sections;
use crate::signatures::{Clef, Meter, MeterChange};
use crate::symbols::{CleanStaff, Span, floor, spans};
use crate::systems::System;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

/// Possible value with its probability; decisions are left to the rhythm solver.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Candidate<T> {
    pub value: T,
    pub p: f32,
}

/// Another possible note value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alternative {
    pub value: u32,
    pub dots: u32,
    /// The higher, the less likely it is, from 1.
    pub cost: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HeadKind {
    /// Quarter and shorter.
    Filled,
    /// Half.
    Hollow,
    Whole,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StemDirection {
    Up,
    Down,
}

impl StemDirection {
    pub fn opposite(self) -> Self {
        match self {
            Self::Up => Self::Down,
            Self::Down => Self::Up,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NoteHead {
    /// Index of the staff.
    pub staff: usize,
    /// The staff with the beam if the stem leads into the neighboring one, see [`crate::cross_staff`].
    pub voice_staff: Option<usize>,
    /// Direction of the stems in the voice of the note if its own stem ends at a beam between two staves.
    pub(crate) voice_stem: Option<StemDirection>,
    /// Measure within the staff, from 0 (number of barlines to the left).
    pub measure: usize,
    /// Half staff spacings above the middle line.
    pub step: i32,
    /// Center of the head on the page.
    pub x: f32,
    pub y: f32,
    /// Size relative to a normal head (1.0 or cue size).
    pub size: f32,
    /// By descending probability, unless the length of the measure speaks for another one.
    pub kind: Vec<Candidate<HeadKind>>,
    /// The head is an x: a spoken or clapped note.
    pub cross: bool,
    pub stem: Option<StemDirection>,
    /// Printed accidental, see [`crate::accidentals::assign_accidentals`].
    pub accidental: Option<AccidentalKind>,
    /// Note value (4 = quarter), dots and whether a beam leads to the next note,
    /// see [`crate::durations::detect_durations`].
    pub value: u32,
    pub dots: u32,
    /// Middle of its first dot on the page, see [`crate::dot_places`].
    pub dot: Option<(f32, f32)>,
    pub beam: bool,
    /// Other possible values, for measures that do not add up otherwise.
    pub alternatives: Vec<Alternative>,
    /// One of three notes in the time of two, see [`crate::rhythm`].
    pub triplet: bool,
    /// Grace notes take no time in the measure, see [`crate::graces`].
    pub grace: Option<Grace>,
    /// Number of the group if a bracket with a 3 connects the note with others, otherwise 0.
    pub(crate) bracket: u32,
    /// Looks like a cue note, but the image is too small to tell.
    pub(crate) small: bool,
    /// Center and free end of the stem in the straightened staff.
    pub(crate) view: (f32, f32),
    pub(crate) tip: Option<(f32, f32)>,
    /// Free end of the recognized stem on the page.
    pub stem_end: Option<(f32, f32)>,
    /// Quality of the match, 0..1.
    pub score: f32,
    /// Set by hand, so its value is not measured, see [`crate::corrections`].
    pub manual: bool,
}

/// Half axes of a normal head in staff spacings.
const HEAD: (f32, f32) = (0.62, 0.46);
const WHOLE: (f32, f32) = (0.85, 0.48);
/// Some fonts have larger whole notes, which nearly reach the next lines.
const LARGE_WHOLE: (f32, f32) = (1.0, 0.57);
pub(crate) const CUE_SIZE: f32 = 0.75;
/// Size of the second voice in some piano reductions.
const TINY_SIZE: f32 = 0.64;
/// Staff spacing in pixels of the image below which thin lines are often broken.
pub(crate) const COARSE: f32 = 8.0;
/// Old prints have half notes as wide as whole notes.
const WIDE_HALF: (f32, f32) = (0.88, 0.47);
/// Half notes of older engravings are narrow ovals that rise steeply.
const STEEP_HALF: (f32, f32) = (0.72, 0.42);
const STEEP_TILT: f32 = 32.0;
/// Share of white pixels in the core from which a head counts as hollow.
const MIN_HOLE: f32 = 0.1;
/// The same compared with the rim. Pale filled heads reach 0.17, the smallest holes 0.25.
const MIN_BRIGHTER: f32 = 0.2;
/// Only clearly hollow heads are wide.
const MIN_WIDE_HOLE: f32 = 0.4;
const MIN_LEDGER_HOLE: f32 = 0.33;
/// Clef at the start of the line; no note can come before it.
const CLEF_WIDTH: f32 = 3.6;

/// Measures how large the noteheads are printed compared with [`HEAD`].
/// Also tells whether they are written by hand.
pub(crate) fn head_size(staves: &[CleanStaff]) -> (f32, bool) {
    const SIZES: [f32; 5] = [0.86, 0.91, 0.96, 1.01, 1.06];
    /// Fewer heads than this say nothing about the print.
    const MIN_HEADS: usize = 8;
    /// Handwritten heads are as small as those of cue notes.
    const MIN_WRITTEN: usize = 20;
    const MIN_SMALL: f32 = 0.5;
    /// If all of them are small, it is a print with small heads.
    const MAX_SMALL: f32 = 0.92;
    /// How well the heads fit that are not small: 0.82 to 0.84 by hand, but 0.93 in a print, whether its font has rather small
    /// heads or there are as many cue notes.
    const MAX_FIT: f32 = 0.885;
    let mut small = 0;
    let mut usual = Vec::new();
    let mut sums = [0.0f32; SIZES.len()];
    let mut heads = 0;
    // Staves of a single line can be printed smaller.
    for staff in staves.iter().filter(|v| !v.staff.single) {
        let nothing = Known::default();
        // Only heads that are beyond doubt
        let finder = StaffFinder {
            coarse: false,
            ..StaffFinder::new(staff, 0, Vec::new(), &nothing)
        };
        let edges = SIZES.map(|size| Edge::new(size * staff.spacing));
        for stem in without_accidentals(&finder.strokes(), staff.spacing, true) {
            for h in finder.heads_on(&stem) {
                let sharpness = |e: &Edge| (-2..=2).map(|dy| e.sharpness(staff, h.x, h.y, dy)).fold(-1.0, f32::max);
                sums.iter_mut().zip(&edges).for_each(|(sum, e)| *sum += sharpness(e));
                heads += 1;
                if h.kind[0].value == HeadKind::Filled {
                    if h.size < 1.0 {
                        small += 1;
                    } else {
                        usual.push(h.score);
                    }
                }
            }
        }
    }
    let best = (0..SIZES.len()).max_by(|&a, &b| sums[a].total_cmp(&sums[b])).unwrap();
    // The usual outline is a bit larger than the template, which leaves room for small gaps in the ink.
    let coarse = staves
        .iter()
        .filter(|v| !v.staff.single)
        .any(|v| v.staff.spacing_at((v.staff.x0 + v.staff.x1) / 2.0) < COARSE);
    let filled = small + usual.len();
    let share = small as f32 / filled.max(1) as f32;
    usual.sort_by(f32::total_cmp);
    let fits = usual.get(usual.len() / 2).is_some_and(|&score| score > MAX_FIT);
    let written = !coarse && filled >= MIN_WRITTEN && (MIN_SMALL..MAX_SMALL).contains(&share) && !fits;
    let size = if heads < MIN_HEADS {
        1.0
    } else {
        SIZES[best] / SIZES[SIZES.len() - 1]
    };
    (size, written)
}

/// Outline of a head: dark just inside, white just outside.
struct Edge {
    inside: Vec<Span>,
    outside: Vec<Span>,
}

impl Edge {
    fn new(spacing: f32) -> Self {
        let ring = |from: f32, to: f32| {
            let (sin, cos) = 22f32.to_radians().sin_cos();
            let d = move |x: f32, y: f32| {
                ((x * cos - y * sin) / (HEAD.0 * spacing)).hypot((x * sin + y * cos) / (HEAD.1 * spacing))
            };
            spans((1.5 * spacing) as i32, move |x, y| (from..to).contains(&d(x, y)))
        };
        Self {
            inside: ring(0.8, 1.0),
            outside: ring(1.0, 1.2),
        }
    }

    /// The best of a few neighboring columns in row `dy`.
    fn sharpness(&self, staff: &CleanStaff, x: f32, y: f32, dy: i32) -> f32 {
        let (x0, y) = (floor(x - 3.0), floor(y + dy as f32));
        let inside: [f32; 8] = staff.cover.means(x0, y, &self.inside);
        let outside: [f32; 8] = staff.cover.means(x0, y, &self.outside);
        let columns = (-3..=3).map(|dx| (floor(x + dx as f32) - x0) as usize);
        columns.map(|i| inside[i] - outside[i]).fold(-1.0, f32::max)
    }
}

/// Symbols that are detected before the heads. No head is searched inside of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Known {
    pub barlines: Vec<Barline>,
    pub dynamics: Vec<Dynamic>,
    pub accidentals: Vec<Accidental>,
    pub rests: Vec<Rest>,
    pub meter: Option<Meter>,
    pub meter_changes: Vec<MeterChange>,
    pub clefs: Vec<Clef>,
    /// Other clefs within the lines.
    pub clef_changes: Vec<Clef>,
    /// Found when the heads are known.
    pub articulations: Vec<Articulation>,
    /// Found after everything else.
    pub(crate) fingerings: Vec<Fingering>,
    /// Old print, with other clefs and rests and often with broken stems.
    pub(crate) old: bool,
    /// Copy of a copy, whose black heads had pores before they were filled, and have ragged edges.
    pub(crate) worn: bool,
    /// The same, or a copy with black heads whose thin strokes are broken.
    pub(crate) broken: bool,
}

impl Known {
    /// Symbols that can be in the view of a staff, which includes a part of its neighbors.
    pub(crate) fn around(&self, staff: usize) -> Known {
        let near = |i: usize| i.abs_diff(staff) <= 1;
        Known {
            barlines: self.barlines.iter().filter(|b| b.staff == staff).copied().collect(),
            dynamics: self.dynamics.iter().filter(|d| near(d.staff)).cloned().collect(),
            accidentals: self.accidentals.iter().filter(|a| near(a.staff)).copied().collect(),
            rests: self.rests.iter().filter(|r| near(r.staff)).copied().collect(),
            meter: self.meter.clone(),
            meter_changes: self.meter_changes.clone(),
            clefs: self.clefs.iter().filter(|c| c.staff == staff).copied().collect(),
            clef_changes: self.clef_changes.iter().filter(|c| near(c.staff)).copied().collect(),
            articulations: Vec::new(),
            fingerings: Vec::new(),
            old: self.old,
            worn: self.worn,
            broken: self.broken,
        }
    }

    fn on_accidental(&self, (x, y): (f32, f32)) -> bool {
        self.accidentals.iter().any(|a| a.contains(x, y))
    }

    /// Between the beam and the sign of notes in the next staff, the paper is enclosed like the hole of a hollow head. There
    /// is never a sign right above or below a real one.
    fn closes_ring(&self, (x, y): (f32, f32), spacing: f32) -> bool {
        let reach = 0.6 * spacing;
        [-reach, reach].iter().any(|dy| self.on_accidental((x, y + dy)))
    }

    /// Is the point on an accidental, a rest or the time signature?
    fn on_sign(&self, (x, y): (f32, f32)) -> bool {
        self.on_accidental((x, y))
            || self.rests.iter().any(|r| r.contains(x, y))
            || self.meter.iter().any(|m| m.contains(x, y))
            || self.meter_changes.iter().any(|m| m.meter.contains(x, y))
            || self.clef_changes.iter().any(|c| c.contains(x, y))
    }
}

/// Stems written by hand can run through the whole staff like a barline, and so can the C of the time signature.
/// A real barline is in the other staves of the system as well.
pub(crate) fn without_written_stems(staves: &[CleanStaff], systems: &[System], barlines: &mut Vec<Barline>) {
    /// Clef, key and time signature
    const START: f32 = 9.0;
    let nothing = Known::default();
    let all = barlines.clone();
    barlines.retain(|b| {
        let staff = &staves[b.staff];
        let spacing = staff.staff.spacing_at(b.x);
        let confirmed = |o: &Barline| {
            let system = systems.iter().find(|s| s.staves.contains(&b.staff));
            o.staff != b.staff
                && system.is_some_and(|s| s.staves.contains(&o.staff))
                && (o.x - b.x).abs() < 1.2 * spacing
        };
        if !staff.written || all.iter().any(confirmed) {
            return true;
        }
        let finder = StaffFinder::new(staff, b.staff, Vec::new(), &nothing);
        b.x - staff.staff.x0 > START * spacing && !finder.has_written_head((b.u0 + b.u1) / 2.0)
    });
    let mut added = Vec::new();
    for system in systems {
        for i in system.staves.clone().filter(|&i| staves[i].written) {
            let near = |o: &Barline, b: &Barline| (o.x - b.x).abs() < 1.5 * staves[i].staff.spacing_at(b.x);
            let others = barlines
                .iter()
                .filter(|b| b.staff != i && system.staves.contains(&b.staff));
            let missing = others.filter(|b| !barlines.iter().any(|o| o.staff == i && near(o, b)));
            let finder = StaffFinder::new(&staves[i], i, Vec::new(), &nothing);
            added.extend(missing.filter_map(|b| finder.written_barline(b.x)));
        }
    }
    barlines.extend(added);
    barlines.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.x.total_cmp(&b.x)));
}

/// Capital letters of the lyrics written by hand look like a head with a stem that goes down.
pub(crate) fn without_written_lyrics(heads: &mut Vec<NoteHead>, staves: &[CleanStaff], systems: &[System]) {
    const MIN_SURE: f32 = 0.93;
    let all = heads.clone();
    heads.retain(|h| {
        let last = systems.iter().any(|s| s.staves.end == h.staff + 1);
        if !staves[h.staff].written || !last || h.step > -5 || h.stem != Some(StemDirection::Down) {
            return true;
        }
        let s = staves[h.staff].staff.spacing_at(h.x);
        let above = |o: &NoteHead| {
            o.staff == h.staff && o.step > h.step && o.stem != Some(StemDirection::Up) && (o.x - h.x).abs() < 1.3 * s
        };
        (h.step == -5 || h.score >= MIN_SURE) && !all.iter().any(above)
    });
}

/// The time signature at the start of a piece written by hand looks like one or two notes, but a larger space follows.
pub(crate) fn without_written_meter(
    heads: &mut Vec<NoteHead>,
    staves: &[CleanStaff],
    systems: &[System],
    barlines: &[Barline],
) {
    /// Where the time signature ends at the latest, and the space behind it, in staff spacings
    const END: f32 = 7.6;
    const SPACE: f32 = 2.0;
    let pieces = sections(staves.len(), systems, barlines, heads);
    let has_notes = |s: &&System| heads.iter().any(|h| s.staves.contains(&h.staff));
    let first = pieces.iter().filter_map(|p| {
        let mut own = systems.iter().filter(|s| p.contains(&s.staves.start));
        own.find(has_notes)
    });
    let mut signs = Vec::new();
    for system in first {
        let place = |h: &NoteHead| (h.x - staves[h.staff].staff.x0) / staves[h.staff].staff.spacing_at(h.x);
        let own = |h: &&NoteHead| staves[h.staff].written && system.staves.contains(&h.staff);
        let first: Vec<&NoteHead> = heads.iter().filter(own).filter(|h| place(h) < END).collect();
        let last = first.iter().map(|h| place(h)).fold(0.0, f32::max);
        let next = heads
            .iter()
            .filter(own)
            .map(place)
            .filter(|&x| x >= END)
            .fold(f32::MAX, f32::min);
        if next - last >= SPACE {
            signs.extend(first.iter().map(|h| (h.staff, h.x)));
        }
    }
    heads.retain(|h| !signs.contains(&(h.staff, h.x)));
}

/// Adds the sharps and naturals written by hand, which look different from printed ones.
pub(crate) fn add_written_signs(staves: &[CleanStaff], signs: &mut Vec<Accidental>) {
    let nothing = Known::default();
    // Only the flat is similar in both.
    signs.retain(|a| !staves[a.staff].written || a.kind == AccidentalKind::Flat);
    for (i, staff) in staves.iter().enumerate().filter(|(_, s)| s.written) {
        let found = StaffFinder::new(staff, i, Vec::new(), &nothing).written_signs();
        for a in found {
            if !signs.iter().any(|o| o.contains(a.x, a.y) || a.contains(o.x, o.y)) {
                signs.push(a);
            }
        }
    }
}

/// Signs written by hand are not exactly in front of their note.
/// Without one, they are something else, for example the digit of a time signature.
pub(crate) fn move_to_heads(staves: &[CleanStaff], signs: &mut Vec<Accidental>, heads: &[NoteHead]) {
    signs.retain_mut(|a| {
        if !staves[a.staff].written || a.manual {
            return true;
        }
        let s = staves[a.staff].staff.spacing_at(a.x);
        let behind = |h: &&NoteHead| h.staff == a.staff && (0.7 * s..3.0 * s).contains(&(h.x - a.x));
        let distance = |h: &NoteHead| (h.y - a.y).abs() + 0.3 * (h.x - a.x);
        let near = heads.iter().filter(behind).filter(|h| (h.y - a.y).abs() < 1.3 * s);
        let own = near.min_by(|a, b| distance(a).total_cmp(&distance(b)));
        a.step = own.map_or(a.step, |h| h.step);
        own.is_some()
    });
}

/// Searches the heads between the symbols that are already known.
pub fn detect_heads(staves: &[CleanStaff], known: &Known) -> Vec<NoteHead> {
    let found = (0..staves.len()).map(|i| heads_on_staff(staves, i, &known.around(i)));
    merge_heads(found.collect(), staves, &known.barlines, known.old)
}

/// Heads in the view of one staff. `known`: see [`Known::around`].
/// On pages written by hand, a clear head is more certain than the accidental whose shape it resembles.
fn outdoes(h: &NoteHead, a: &Accidental, s: f32) -> bool {
    const MIN_STEMMED: f32 = 0.85;
    const MIN_WHOLE: f32 = 0.85;
    match h.stem_end {
        Some((_, y)) => h.score >= MIN_STEMMED && (y < a.y - a.above - 0.6 * s || y > a.y + a.below + 0.6 * s),
        None => h.score >= MIN_WHOLE,
    }
}

/// Removes the accidentals that turned out to be heads.
pub(crate) fn without_written_heads(staves: &[CleanStaff], signs: &mut Vec<Accidental>, heads: &[NoteHead]) {
    let is_head = |a: &Accidental| heads.iter().any(|h| h.staff == a.staff && a.contains(h.x, h.y));
    signs.retain(|a| !staves[a.staff].written || a.manual || !is_head(a));
}

pub(crate) fn heads_on_staff(staves: &[CleanStaff], i: usize, known: &Known) -> Vec<NoteHead> {
    /// How far the middle of a head can be beyond the end of the staff lines
    const MAX_BEYOND: f32 = 0.7;
    let bars = known.barlines.iter().filter(|b| b.staff == i).copied().collect();
    let mut finder = StaffFinder::new(&staves[i], i, bars, known);
    let clef = known.clefs.iter().map(|c| c.end + 0.5 * finder.s);
    finder.first_x = if !known.old && !known.clefs.is_empty() && known.clefs.iter().all(|c| c.score == 0.0) {
        // Not every line begins with a clef.
        (DewarpOptions::default().margin_x + 0.5) * finder.s
    } else {
        clef.fold(finder.first_x, f32::max)
    };
    let mut found = finder.find();
    // The holes of a binding are dark in a copy and can be right beside the staff.
    let end = staves[i].staff.x1 + MAX_BEYOND * staves[i].staff.spacing_at(staves[i].staff.x1);
    found.retain(|h| h.x < end);
    // The stem of a flat above a head looks like a second stem.
    let spacing = |x: f32| staves[i].staff.spacing_at(x);
    let twin = |a: &NoteHead| found.iter().any(|b| a.stem != b.stem && unison(a, b, spacing(a.x)));
    let from_sign = |h: &NoteHead| {
        let end = h.stem_end.unwrap_or((h.x, h.y));
        // On a turned page, the end of the stroke is only inside the sign once the staff is straight.
        let (left, k) = (0.2 * staves[i].spacing, 0.4 * staves[i].spacing);
        let straight = |a: &Accidental, (x, y): (f32, f32)| {
            let v = a.view;
            a.staff == i && (v[0] - left..v[2]).contains(&x) && (v[1] - k..v[3]).contains(&y)
        };
        let on_stroke = || {
            h.tip
                .is_some_and(|tip| known.accidentals.iter().any(|a| straight(a, tip)))
        };
        twin(h)
            && !known.accidentals.iter().any(|a| is_flag_above(&staves[i], a, h))
            && ([0.0, 0.5]
                .iter()
                .any(|d| known.on_sign((end.0, end.1 + d * spacing(h.x))))
                || !known.old && on_stroke())
    };
    let from_sign: Vec<bool> = found.iter().map(from_sign).collect();
    let mut signs = from_sign.into_iter();
    found.retain(|_| !signs.next().unwrap());
    let written = |h: &NoteHead| {
        let mut signs = known.accidentals.iter().filter(|a| a.contains(h.x, h.y));
        staves[i].written && signs.all(|a| outdoes(h, a, spacing(h.x)))
    };
    // A clear half note and the letter below it can look like a flat far above the next staff.
    let of_other = |h: &NoteHead| {
        let mut signs = known.accidentals.iter().filter(|a| a.contains(h.x, h.y)).peekable();
        let far = |a: &Accidental| a.staff != i && a.step.abs() > h.step.abs() && a.kind == AccidentalKind::Flat;
        !known.old
            && h.size == 1.0
            && signs.peek().is_some()
            && signs.all(|a| far(a) && !a.manual && outdoes(h, a, spacing(h.x)))
    };
    // Half notes in thirds, crossed by staff lines or ledger lines, look a little like a sharp.
    let stacked = |h: &NoteHead| {
        const MIN_STACKED: f32 = 0.88;
        const MAX_SIGN: f32 = 0.4;
        let clear = |n: &&NoteHead| n.score >= MIN_STACKED && n.kind[0].value == HeadKind::Hollow && n.size == 1.0;
        let chord = found
            .iter()
            .filter(clear)
            .filter(|n| n.tip.is_some() && n.tip == h.tip)
            .count();
        let mut signs = known.accidentals.iter().filter(|a| a.contains(h.x, h.y));
        !known.old && clear(&h) && chord >= 3 && signs.all(|a| a.score < MAX_SIGN && !a.manual)
    };
    let on_sign = |h: &NoteHead| known.on_sign((h.x, h.y)) && !written(h) && !of_other(h) && !stacked(h);
    // Two notes on ledger lines look a little like letters, but not the other way round.
    let beats = |h: &NoteHead, d: &Dynamic| {
        let clear = h.score >= 0.95 && h.kind[0].value == HeadKind::Filled && h.step.abs() >= 7;
        let stem = h.tip.is_some_and(|t| (t.1 - h.view.1).abs() >= 2.5 * staves[i].spacing);
        !known.old && clear && stem && h.size == 1.0 && d.can_be_notes()
    };
    let on_letter = |h: &NoteHead| {
        let mut letters = known.dynamics.iter().filter(|d| d.contains(h.x, h.y));
        letters.any(|d| !beats(h, d))
    };
    let chords: Vec<&Accidental> = known.accidentals.iter().filter(|a| is_chord(a, &found)).collect();
    let in_chord = |h: &NoteHead| chords.iter().any(|a| a.contains(h.x, h.y));
    let free = |h: &NoteHead| in_chord(h) || !on_sign(h);
    let keep: Vec<bool> = found.iter().map(|h| free(h) && !on_letter(h)).collect();
    let mut keep = keep.into_iter();
    found.retain(|_| keep.next() == Some(true));
    found
}

/// Small heads on a stem, or one with its flag, look a bit like a sharp, but fit much better.
fn is_chord(sign: &Accidental, heads: &[NoteHead]) -> bool {
    const MIN_SCORE: f32 = 0.75;
    const CLEARER: f32 = 0.3;
    /// The same for a single head
    const MIN_SINGLE: f32 = 0.9;
    const CLEAR_SMALL: f32 = 0.95;
    const MAX_DOUBTFUL: f32 = 0.45;
    let min = MIN_SCORE.max(sign.score + CLEARER);
    let inside = |h: &&NoteHead| {
        let own = h.staff == sign.staff && sign.contains(h.x, h.y);
        own && h.kind[0].value == HeadKind::Filled && h.score >= min
    };
    // The strokes of a sharp end inside it. The flag of a very clear small note makes it look larger than it is.
    let beyond = |h: &&NoteHead| {
        let end = h.stem_end.map_or(sign.y, |e| e.1);
        let reach = if h.size < 1.0 && h.score >= CLEAR_SMALL {
            0.9
        } else {
            1.2
        };
        end < sign.y - reach * sign.above || end > sign.y + reach * sign.below
    };
    let inside: Vec<&NoteHead> = heads.iter().filter(inside).filter(beyond).collect();
    let chord = |a: &NoteHead, b: &NoteHead| a.tip == b.tip && a.stem == b.stem && a.step > b.step + 1;
    let single = sign.score < MAX_DOUBTFUL && inside.iter().any(|h| h.score >= MIN_SINGLE);
    !sign.manual && (single || inside.iter().any(|a| inside.iter().any(|b| chord(a, b))))
}

/// Removes the signs that are small notes, see [`is_chord`].
pub(crate) fn without_chords(signs: &mut Vec<Accidental>, heads: &[NoteHead]) {
    signs.retain(|a| !is_chord(a, heads));
}

/// Notes with a clear x as head that a page has to have.
const MIN_CROSSES: usize = 3;
const CLEAR_CROSS: f32 = 0.85;
/// Two of them are enough if they leave no doubt.
const SURE_CROSS: f32 = 0.95;

/// A few vague ones are more likely parts of something else.
pub(crate) fn has_crosses<'a>(heads: impl IntoIterator<Item = &'a NoteHead>) -> bool {
    let clear: Vec<&NoteHead> = heads
        .into_iter()
        .filter(|h| h.cross && h.score >= CLEAR_CROSS)
        .collect();
    let alike = |a: &NoteHead, b: &NoteHead| (a.staff, a.step, a.stem) == (b.staff, b.step, b.stem);
    let sure = |h: &NoteHead| {
        h.score >= SURE_CROSS && clear.iter().filter(|c| c.score >= SURE_CROSS && alike(c, h)).count() >= 2
    };
    clear.len() >= MIN_CROSSES || clear.iter().any(|h| sure(h))
}

/// Where all chords of a staff have a small head, the narrower heads in the few chords of the other staves are small as well.
fn small_as_elsewhere(heads: &mut [NoteHead], staves: &[CleanStaff]) {
    let narrow = |h: &&mut NoteHead| h.small && !staves[h.staff].is_coarse();
    let clear = heads.iter_mut().filter(narrow).any(|h| h.size < 1.0);
    for h in heads.iter_mut().filter(narrow) {
        h.small = false;
        if clear {
            h.size = CUE_SIZE;
        }
    }
}

pub(crate) fn merge_heads(
    found: Vec<Vec<NoteHead>>,
    staves: &[CleanStaff],
    barlines: &[Barline],
    old: bool,
) -> Vec<NoteHead> {
    let all = found.into_iter().flatten().collect();
    let mut heads = resolve_neighbours(all, staves);
    small_as_elsewhere(&mut heads, staves);
    if !old {
        without_whites_at_beams(&mut heads, staves);
    }
    if !has_crosses(&heads) {
        heads.retain(|h| !h.cross);
    }
    for h in &mut heads {
        h.measure = measure_index(barlines, h.staff, h.x);
    }
    drop_flag_loops(&mut heads, staves, old);
    heads
}

/// Notes stand behind the key signature. On a staff where it was not found, it can look like a whole note, but the other
/// staves of the system show where it is.
pub(crate) fn without_unread_keys(
    heads: &mut Vec<NoteHead>,
    key_signs: &[Accidental],
    staves: &[CleanStaff],
    systems: &[System],
) {
    const MIN_STAVES: usize = 2;
    const BEHIND: f32 = 0.5;
    let end_on = |staff: usize| {
        let own = key_signs.iter().filter(|k| k.staff == staff).map(|k| k.x);
        own.max_by(f32::total_cmp).map(|x| x - staves[staff].staff.x0)
    };
    heads.retain(|h| {
        let Some(system) = systems.iter().find(|s| s.staves.contains(&h.staff)) else {
            return true;
        };
        let staff = &staves[h.staff].staff;
        let within = |end: &f32| h.x - staff.x0 <= end + BEHIND * staff.spacing_at(h.x);
        let ends: Vec<f32> = system.staves.clone().filter_map(end_on).collect();
        h.stem.is_some() || end_on(h.staff).is_some() || ends.len() < MIN_STAVES || !ends.iter().all(within)
    });
}

/// The touching rims of half notes in thirds look like black heads between them on the stem of the voice above.
fn without_edges_of_halves(chords: &mut [Chord], s: f32) {
    const SURE: f32 = 0.9;
    let hollow = |h: &NoteHead| h.kind[0].value == HeadKind::Hollow;
    let clear = |c: &&Chord| c.1.len() >= 2 && c.1.iter().all(|h| hollow(h) && h.size == 1.0 && h.score >= SURE);
    let halves: Vec<Vec<NoteHead>> = chords.iter().filter(clear).map(|c| c.1.clone()).collect();
    let between = |h: &NoteHead| {
        let next = |o: &NoteHead| (o.step - h.step).abs() == 1 && (o.view.0 - h.view.0).abs() < 0.3 * s;
        let own = |c: &Vec<NoteHead>| c.iter().any(|o| next(o) && o.stem != h.stem);
        !hollow(h) && halves.iter().any(own)
    };
    for (_, heads) in chords.iter_mut().filter(|c| c.1.len() >= 2) {
        if !heads.iter().all(between) {
            heads.retain(|h| !between(h));
        }
    }
}

/// A half note right beside a black head belongs to its own stem if it has one, not to that of the black head.
fn without_halves_of_next_stem(chords: &mut [Chord], s: f32) {
    let half = |h: &NoteHead, d: StemDirection| h.kind[0].value == HeadKind::Hollow && h.stem == Some(d);
    let (up, down) = (StemDirection::Up, StemDirection::Down);
    let own: Vec<NoteHead> = chords
        .iter()
        .flat_map(|c| &c.1)
        .filter(|h| half(h, up))
        .cloned()
        .collect();
    for (_, heads) in chords.iter_mut() {
        let same = |h: &NoteHead, o: &NoteHead| h.step == o.step && (h.view.0 - o.view.0).abs() < 0.4 * s;
        let black = |h: &NoteHead| h.kind[0].value == HeadKind::Filled && h.stem == Some(up);
        if heads.iter().any(black) {
            heads.retain(|h| !(half(h, down) && own.iter().any(|o| same(h, o))));
        }
    }
}

/// Close together under a beam, the head of the next stem touches this one and looks like a second at its other side.
fn without_heads_of_next_stem(chords: &mut [Chord], s: f32) {
    const SAME_HEIGHT: f32 = 0.8;
    const SAME_PLACE: f32 = 0.5;
    // Heads are to the left of a stem that goes up.
    let usual = |stem: &Stem, h: &NoteHead| (h.view.0 < stem.x) == (h.stem == Some(StemDirection::Up));
    let heads = chords
        .iter()
        .flat_map(|(stem, heads)| heads.iter().map(move |h| (*stem, h)));
    let own: Vec<(Stem, NoteHead)> = heads
        .filter(|(m, h)| usual(m, h))
        .map(|(m, h)| (m, h.clone()))
        .collect();
    for (stem, heads) in chords.iter_mut() {
        let next = |h: &NoteHead| {
            let end = |m: &Stem| {
                if h.stem == Some(StemDirection::Up) {
                    m.top
                } else {
                    m.bottom
                }
            };
            own.iter().any(|(m, o)| {
                let same = (o.stem, o.step) == (h.stem, h.step) && (o.view.0 - h.view.0).abs() < SAME_PLACE * s;
                same && m.x != stem.x && (end(m) - end(stem)).abs() < SAME_HEIGHT * s
            })
        };
        if heads.iter().any(|h| usual(stem, h)) {
            heads.retain(|h| usual(stem, h) || !next(h));
        }
    }
}

/// The flag of a lower voice that ends at its head closes the space below it, so that a head on that stem seems to be one step
/// off. But two voices never have heads of neighboring steps right above each other, so it is the clear one of the upper voice.
fn share_head_above_flag(chords: &mut [Chord], s: f32) {
    const CLEAR: f32 = 0.9;
    let filled = |h: &NoteHead| h.size == 1.0 && h.kind[0].value == HeadKind::Filled;
    let clear = |h: &&NoteHead| filled(h) && h.stem == Some(StemDirection::Up) && h.score >= CLEAR;
    let upper: Vec<NoteHead> = chords.iter().flat_map(|c| &c.1).filter(clear).cloned().collect();
    for (stem, heads) in chords.iter_mut() {
        let [h] = heads.as_mut_slice() else { continue };
        if !filled(h) || h.stem != Some(StemDirection::Down) || h.score >= CLEAR {
            continue;
        }
        let same = |u: &&NoteHead| {
            let place = (u.step - h.step).abs() == 1 && (u.x - h.x).abs() < 0.3 * s;
            place && (stem.top - u.y).abs() < 0.8 * s
        };
        if let Some(u) = upper.iter().find(same) {
            *h = NoteHead {
                tip: h.tip,
                stem: h.stem,
                ..u.clone()
            };
        }
    }
}

/// The space between a flag and its stem can look like a hollow head, but notes on a stem are either all hollow or
/// all filled. If the filled head was taken for a part of the other voice, it gets the stem.
fn drop_flag_loops(heads: &mut Vec<NoteHead>, staves: &[CleanStaff], old: bool) {
    let filled = |h: &NoteHead| h.kind[0].value == HeadKind::Filled;
    let near = |a: Option<(f32, f32)>, b: Option<(f32, f32)>, d: f32| match (a, b) {
        (Some(a), Some(b)) => (a.0 - b.0).abs() < d && (a.1 - b.1).abs() < 1.0,
        _ => false,
    };
    let mut loops = Vec::new();
    for i in 0..heads.len() {
        let h = &heads[i];
        let Some(tip) = h.tip.filter(|_| !filled(h)) else {
            continue;
        };
        let s = staves[h.staff].spacing;
        // A real half note has room for more than the narrow gap at a flag.
        let (rx, ry) = ((0.36 * s) as i32, (0.2 * s) as i32);
        let hole: Vec<Span> = (-ry..=ry).map(|dy| Span { dy, x0: -rx, x1: rx }).collect();
        let open = !old && staves[h.staff].cover.mean(h.view.0, h.view.1, &hole) < 0.2;
        let from_tip = |o: &NoteHead| (o.view.1 - tip.1).abs();
        let behind = |o: &NoteHead| o.staff == h.staff && filled(o) && from_tip(o) > from_tip(h);
        if heads
            .iter()
            .any(|o| behind(o) && o.stem == h.stem && near(o.tip, h.tip, 1.0))
        {
            loops.push(i);
            continue;
        }
        let others = heads.iter().enumerate().filter(|(_, o)| {
            let other_voice = o.stem.is_some() && o.stem != h.stem && o.size == h.size;
            behind(o) && other_voice && (o.view.0 - h.view.0).abs() < 0.4 * s
        });
        let Some((k, next)) = others.min_by(|a, b| from_tip(a.1).total_cmp(&from_tip(b.1))) else {
            continue;
        };
        let chord = heads
            .iter()
            .filter(|o| o.staff == next.staff && o.stem == next.stem && near(o.tip, next.tip, 1.0));
        if !open && chord.count() > 1 && from_tip(next) - from_tip(h) < 1.8 * s {
            let (stem, stem_end) = (h.stem, h.stem_end);
            (heads[k].stem, heads[k].tip, heads[k].stem_end) = (stem, Some(tip), stem_end);
            loops.push(i);
        }
    }
    let mut i = 0;
    heads.retain(|_| {
        i += 1;
        !loops.contains(&(i - 1))
    });
}

/// Makes a hollow head a whole note.
fn without_stem(h: &mut NoteHead) {
    (h.stem, h.tip) = (None, None);
    h.kind = vec![Candidate {
        value: HeadKind::Whole,
        p: 1.0,
    }];
}

/// A head with a stem up and another one down stands for the notes of two voices.
pub(crate) fn unison(a: &NoteHead, b: &NoteHead, spacing: f32) -> bool {
    let voices = a.stem.is_some() && b.stem.is_some() && a.stem != b.stem;
    voices && a.step == b.step && a.size == b.size && (a.x - b.x).abs() < 0.3 * spacing
}

/// Is the poor flat only the upper end of the stem of a clear head with its flag? The stem goes on below it.
fn is_flag_above(staff: &CleanStaff, a: &Accidental, h: &NoteHead) -> bool {
    const MAX_SIGN: f32 = 0.4;
    const MIN_HEAD: f32 = 0.9;
    const MIN_BELOW: f32 = 1.0;
    const MIN_DARK: f32 = 0.9;
    let (s, cover, v) = (staff.spacing, &staff.cover, a.view);
    let poor = a.kind == AccidentalKind::Flat && a.score < MAX_SIGN && !a.manual && a.staff == h.staff;
    let Some((x, top)) = h
        .tip
        .filter(|_| poor && h.score >= MIN_HEAD && h.stem == Some(StemDirection::Up))
    else {
        return false;
    };
    let begins = (v[0] - 0.2 * s..v[2]).contains(&x) && (v[1] - 0.4 * s..v[3]).contains(&top);
    let rows = v[3].max(0.0) as usize..(h.view.1 - 0.4 * s).max(0.0) as usize;
    let all = rows.len() as f32;
    let columns = (x - 2.0).max(0.0) as usize..=((x + 2.0) as usize).min(cover.width() - 1);
    let dark = rows.filter(|&y| columns.clone().any(|x| cover.at(x, y) >= 0.5));
    begins && all >= MIN_BELOW * s && dark.count() as f32 >= MIN_DARK * all
}

/// The stroke of a sign that was not known before can look like the stem of a second voice.
pub(crate) fn without_sign_stems(heads: &mut Vec<NoteHead>, signs: &[Accidental], staves: &[CleanStaff]) {
    let in_sign = |h: &NoteHead| {
        let k = staves[h.staff].spacing;
        let within = |a: &Accidental, (x, y): (f32, f32)| {
            let v = a.view;
            a.staff == h.staff
                && (v[0] - 0.2 * k..v[2] + 0.1 * k).contains(&x)
                && (v[1] - 0.4 * k..v[3] + 0.6 * k).contains(&y)
                && !is_flag_above(&staves[h.staff], a, h)
        };
        !h.manual && h.tip.is_some_and(|tip| signs.iter().any(|a| within(a, tip)))
    };
    let all = heads.clone();
    let twin = |h: &NoteHead| {
        let spacing = staves[h.staff].staff.spacing_at(h.x);
        all.iter()
            .any(|o| o.staff == h.staff && unison(o, h, spacing) && !in_sign(o))
    };
    heads.retain(|h| !(in_sign(h) && twin(h)));
}

/// Seen from the staff above, the white between the beam of a black note and its staff looks like a half note at the other
/// end of its stem.
fn without_whites_at_beams(heads: &mut Vec<NoteHead>, staves: &[CleanStaff]) {
    const SURE: f32 = 0.85;
    let all = heads.clone();
    heads.retain(|w| {
        let Some(end) = w.stem_end.filter(|_| w.kind[0].value == HeadKind::Hollow && !w.manual) else {
            return true;
        };
        let s = staves[w.staff].staff.spacing_at(w.x);
        let owner = |h: &NoteHead| {
            let black =
                h.staff != w.staff && h.kind[0].value == HeadKind::Filled && h.score >= SURE && h.stem != w.stem;
            let same = |tip: (f32, f32)| (tip.0 - end.0).abs() < 0.3 * s && (tip.1 - w.y).abs() < s;
            black && h.stem_end.is_some_and(same) && (h.y - end.1).abs() < 1.2 * s
        };
        !all.iter().any(owner)
    });
}

/// Notes between two staves show up in both staff images; the one with fewer ledger lines wins.
fn resolve_neighbours(mut heads: Vec<NoteHead>, staves: &[CleanStaff]) -> Vec<NoteHead> {
    heads.sort_by_key(|h| h.step.abs());
    let mut kept: Vec<NoteHead> = Vec::new();
    for h in heads {
        let s = staves[h.staff].staff.spacing_at(h.x);
        if !kept
            .iter()
            .any(|k| k.staff != h.staff && (k.x - h.x).abs() < 0.8 * s && (k.y - h.y).abs() < 0.8 * s)
        {
            kept.push(h);
        }
    }
    kept.sort_by(|a, b| {
        a.staff
            .cmp(&b.staff)
            .then(a.x.total_cmp(&b.x))
            .then(a.step.cmp(&b.step))
    });
    kept
}

/// Vertical stroke in the normalized image.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stem {
    x: f32,
    top: f32,
    bottom: f32,
}

/// Areas of a head and its surroundings as rows of pixels.
pub(crate) struct Template {
    /// Of a narrow half note that rises steeply.
    steep: bool,
    /// 1, less for cue notes
    size: f32,
    /// Width compared with a normal head of this size.
    width: f32,
    pub inside: Vec<Span>,
    core: Vec<Span>,
    rim: Vec<Span>,
    /// Hollow heads can be printed larger than the filled ones.
    wide_rim: Vec<Span>,
    /// To the left and right of the head.
    pub left: Vec<Span>,
    pub right: Vec<Span>,
    /// Corners of the bounding box that an oval leaves empty.
    pub left_corners: Vec<Span>,
    pub right_corners: Vec<Span>,
}

/// Heads are printed a little above or below their step, for example those that sit on a ledger line. Moves the ones without
/// neighbors in a chord on the page to the middle of their ink, and the ones on a ledger line to its row.
pub(crate) fn settle(heads: &mut [NoteHead], staves: &[CleanStaff]) {
    const MIN_MOVE: f32 = 0.2;
    const MIN_NEXT: f32 = 0.4;
    let alone = |h: &NoteHead| {
        let s = staves[h.staff].spacing;
        !heads.iter().any(|o| {
            let (dx, dy) = ((o.view.0 - h.view.0).abs(), (o.view.1 - h.view.1).abs());
            o.staff == h.staff && dx < 1.4 * s && (0.3 * s..1.6 * s).contains(&dy)
        })
    };
    let moved = |h: &NoteHead| {
        let staff = &staves[h.staff];
        if h.cross || h.manual || staff.written {
            return None;
        }
        let ink = alone(h).then(|| middle_of_ink(h, staff)).flatten();
        let ink = ink.filter(|dy| dy.abs() >= MIN_MOVE * staff.spacing);
        let line = || own_ledger_line(h, staff);
        if let Some(dy) = ink.is_none().then(line).flatten().filter(|dy| !crosses(h, staff, *dy)) {
            // The head is only above or below the line.
            let next = dy.abs() >= MIN_NEXT * staff.spacing;
            return next.then(|| (h.y, h.step + dy.signum() as i32));
        }
        let dy = ink.or_else(line)?;
        let y = || staff.geometry.to_page(h.view.0, h.view.1 + dy).1;
        (dy.abs() >= MIN_MOVE * staff.spacing).then(|| (y(), h.step))
    };
    let places: Vec<Option<(f32, i32)>> = heads.iter().map(moved).collect();
    for (h, place) in heads.iter_mut().zip(places) {
        (h.y, h.step) = place.unwrap_or((h.y, h.step));
    }
}

/// Letters right behind the end of a stem make it too long. Only for notes without flags and beams, whose stems end somewhere
/// around the usual length.
pub(crate) fn end_stems_at_letters(heads: &mut [NoteHead], staves: &[CleanStaff]) {
    let end = |h: &NoteHead| {
        let plain = matches!(h.value, 2 | 4) && !h.beam && !h.cross && !h.manual && h.grace.is_none();
        let (x, tip) = h.tip.filter(|_| plain && h.voice_staff.is_none())?;
        let up = h.stem? == StemDirection::Up;
        let chord = heads
            .iter()
            .filter(|o| o.staff == h.staff && o.stem == h.stem && o.tip == h.tip);
        let ys = chord.map(|o| o.view.1);
        let last = if up {
            ys.fold(f32::MAX, f32::min)
        } else {
            ys.fold(f32::MIN, f32::max)
        };
        let y = end_before_letters(&staves[h.staff], x, last, tip)?;
        Some(((x, y), staves[h.staff].geometry.to_page(x, y)))
    };
    let ends: Vec<_> = heads.iter().map(end).collect();
    for (h, end) in heads.iter_mut().zip(ends) {
        if let Some((tip, on_page)) = end {
            (h.tip, h.stem_end) = (Some(tip), Some(on_page));
        }
    }
}

/// Where the stem from `last` to `tip` meets something wider or stops for a moment, if it does not go on alone after that
fn end_before_letters(staff: &CleanStaff, x: f32, last: f32, tip: f32) -> Option<f32> {
    const USUAL: f32 = 3.5;
    const MIN_BEYOND: f32 = 0.4;
    const MIN_LENGTH: f32 = 2.4;
    /// So many rows in staff spacings that are not a lonely line are the end.
    const MIN_ROWS: f32 = 0.1;
    const MAX_LONELY: f32 = 0.4;
    const MAX_WIDTH: f32 = 0.5;
    /// White on both sides of the stem
    const ROOM: f32 = 0.65;
    const MAX_GAP: f32 = 0.5;
    const MIN_ASIDE: f32 = 0.12;
    /// Height of the part of a letter above the others
    const TALL: f32 = 1.3;
    let (s, cover) = (staff.spacing, &staff.cover);
    let sign = (tip - last).signum();
    let usual = (sign * (staff.step_y(0) - last)).max(USUAL * s);
    let outside = |y: f32| y < staff.step_y(4) - 0.2 * s || y > staff.step_y(-4) + 0.2 * s;
    if (tip - last).abs() < usual + MIN_BEYOND * s || !outside(tip) {
        return None;
    }
    let far = (0..=((tip - last).abs() - MIN_LENGTH * s) as i32).map(|d| last + sign * (MIN_LENGTH * s + d as f32));
    let rows = far.filter(|&y| y >= 0.0 && (y as usize) < cover.height() && cover.known(y as usize) && outside(y));
    let rows: Vec<usize> = rows.map(|y| y as usize).collect();
    // Is there a single thin line in the row? Some lean a little.
    let mut x = x as i32;
    let mut line = |y: usize| {
        let dark = |x: i32| x >= 0 && (x as usize) < cover.width() && cover.at(x as usize, y) >= 0.5;
        let end = |from: i32, side: i32| (0..).map(|k| from + side * k).find(|&x| !dark(x + side));
        let nearest = (0..=(0.15 * s) as i32).flat_map(|d| [x - d, x + d]).find(|&x| dark(x));
        let (left, right) = nearest.and_then(|x| end(x, -1).zip(end(x, 1)))?;
        let free = (2..=(ROOM * s) as i32).all(|d| !dark(left - d) && !dark(right + d));
        let middle = (left + right) / 2;
        let lonely = free && (right - left + 1) as f32 <= MAX_WIDTH * s;
        lonely.then(|| x = middle);
        lonely.then_some((left + right) as f32 / 2.0)
    };
    let lines: Vec<Option<f32>> = rows.iter().map(|&y| line(y)).collect();
    let least = (MIN_ROWS * s).ceil() as usize;
    let end = (0..rows.len().saturating_sub(least)).find(|&k| lines[k..k + least].iter().all(|l| l.is_none()))?;
    let alone = lines[end..].iter().flatten().count();
    let letters = (rows.len() - end) as f32 >= MIN_BEYOND * s && alone as f32 <= MAX_LONELY * (rows.len() - end) as f32;
    // The stroke of a letter can begin right below the stem, but a little beside it.
    let jumps = |k: &usize| {
        let aside = |j: usize| {
            let near = rows[*k].abs_diff(rows[j]) as f32 <= MAX_GAP * s;
            near && lines[*k]
                .zip(lines[j])
                .is_some_and(|(a, b)| (a - b).abs() >= MIN_ASIDE * s)
        };
        let tall = rows[*k].abs_diff(rows[end]) as f32 <= TALL * s;
        tall && (k.saturating_sub(5)..*k).any(aside)
    };
    let end = (1..end).find(jumps).unwrap_or(end);
    letters.then(|| rows[end.saturating_sub(1)] as f32)
}

/// Is there ink of the head beyond the line at this distance from its center, too?
fn crosses(head: &NoteHead, staff: &CleanStaff, line: f32) -> bool {
    const MIN_DARK: f32 = 0.5;
    let s = staff.spacing;
    let middle = [Span {
        dy: 0,
        x0: (-0.25 * s) as i32,
        x1: (0.25 * s) as i32,
    }];
    ((0.2 * s) as i32..=(0.45 * s) as i32).any(|d| {
        let y = (head.view.1 + line) as i32 + line.signum() as i32 * d;
        staff.cover.mean_all(head.view.0 as i32, y, &middle) >= MIN_DARK
    })
}

/// Distance from the center of a head to the ends of its ledger line on both sides, if it lies clearly beside it
fn own_ledger_line(head: &NoteHead, staff: &CleanStaff) -> Option<f32> {
    const MIN_DARK: f32 = 0.4;
    const MAX_THICK: f32 = 0.35;
    const MAX_SLOPE: f32 = 0.15;
    const AWAY: std::ops::Range<f32> = 0.2..0.6;
    if head.size != 1.0 || head.step.abs() < 6 || head.step % 2 != 0 {
        return None;
    }
    let (s, x, y) = (staff.spacing, head.view.0 as i32, head.view.1 as i32);
    // The next line can be as close to a head that was read between both.
    let expected = staff.step_y(head.step) - head.view.1;
    let reach = (0.8 * s) as i32;
    let lines = |from: f32, to: f32| {
        let area = [Span {
            dy: 0,
            x0: (from * s) as i32,
            x1: (to * s) as i32,
        }];
        let dark: Vec<bool> = (-reach..=reach)
            .map(|dy| staff.cover.mean_all(x, y + dy, &area) >= MIN_DARK)
            .collect();
        // What reaches beyond the range is something else.
        let starts = (1..dark.len()).filter(|&k| dark[k] && !dark[k - 1]);
        let lines = starts.filter_map(|first| {
            let last = (first..dark.len() - 1).find(|&k| !dark[k + 1])?;
            ((last - first + 1) as f32 <= MAX_THICK * s).then_some((first + last) as f32 / 2.0 - reach as f32)
        });
        lines.collect::<Vec<f32>>()
    };
    // One end can be short.
    let end = |side: f32| {
        let area = |near: f32| {
            if side < 0.0 {
                lines(-near - 0.2, -near)
            } else {
                lines(near, near + 0.2)
            }
        };
        let away = |y: &f32| (y - expected).abs();
        [0.8, 0.7]
            .into_iter()
            .flat_map(area)
            .min_by(|a, b| away(a).total_cmp(&away(b)))
    };
    let (left, right) = (end(-1.0)?, end(1.0)?);
    let middle = (left + right) / 2.0;
    ((left - right).abs() <= MAX_SLOPE * s && AWAY.contains(&(middle.abs() / s))).then_some(middle)
}

/// Distance from the center of a head to the middle of the ink above and below it, if that is as high as a head
fn middle_of_ink(head: &NoteHead, staff: &CleanStaff) -> Option<f32> {
    const HEIGHT: std::ops::Range<f32> = 0.75..1.35;
    const MIN_DARK: f32 = 0.5;
    const MAX_BESIDE: f32 = 0.3;
    let (s, x, y) = (staff.spacing, head.view.0 as i32, head.view.1 as i32);
    let columns = |from: f32, to: f32| {
        [Span {
            dy: 0,
            x0: (from * s) as i32,
            x1: (to * s) as i32,
        }]
    };
    let row = columns(-0.25, 0.25);
    let beside = [columns(-0.8, -0.66), columns(0.66, 0.8)];
    let end = |side: i32| {
        let on_line = |k: &i32| {
            let ink = beside.iter().map(|area| staff.cover.mean_all(x, y + side * k, area));
            ink.sum::<f32>() >= 2.0 * MAX_BESIDE
        };
        let filled = |k: &i32| staff.cover_solid.mean_all(x, y + side * k, &row) >= MIN_DARK;
        // The paper between the stem and its flag is no part of the head, and neither is its ledger line.
        let dark = |k: &i32| staff.cover.mean_all(x, y + side * k, &row) >= MIN_DARK && !on_line(k);
        let inside = (0..=(1.2 * s) as i32).take_while(filled);
        inside.filter(dark).last()
    };
    let (above, below) = (end(-1)?, end(1)?);
    let fits = HEIGHT.contains(&((above + below) as f32 / (s * head.size)));
    fits.then_some((below - above) as f32 / 2.0)
}

/// Is the head hollow, and not a black one with many pores?
pub(crate) fn is_open(head: &NoteHead, others: &[NoteHead], view: &CleanStaff) -> bool {
    const MIN_WHITE: f32 = 0.55;
    /// Two half notes a third apart make the holes of each other smaller.
    const MIN_TOUCHED: f32 = 0.4;
    let core = Template::normal(view.spacing * view.head_size).core;
    let open = |h: &NoteHead, min: f32| {
        h.kind[0].value != HeadKind::Filled && 1.0 - view.cover.mean(h.view.0, h.view.1, &core) >= min
    };
    let touches =
        |o: &&NoteHead| (o.step - head.step).abs() == 2 && (o.view.0 - head.view.0).abs() < 0.3 * view.spacing;
    open(head, MIN_WHITE) || open(head, MIN_TOUCHED) && others.iter().filter(touches).any(|o| open(o, MIN_WHITE))
}

impl Template {
    pub fn normal(spacing: f32) -> Self {
        Self::new(HEAD, 1.0, 22.0, spacing)
    }

    fn new((a, b): (f32, f32), size: f32, tilt: f32, spacing: f32) -> Self {
        let (rx, ry) = (a * size * spacing, b * size * spacing);
        let (sin, cos) = tilt.to_radians().sin_cos();
        // Image y points down: heads rise to the right.
        let d = move |x: f32, y: f32| ((x * cos - y * sin) / rx).hypot((x * sin + y * cos) / ry);
        let side = move |x: f32, y: f32| (1.25 * rx..1.65 * rx).contains(&x) && y.abs() <= 0.8 * ry;
        let corner = move |x: f32, y: f32| d(x, y) > 1.25 && (0.3 * rx..rx).contains(&x.abs()) && y.abs() <= 1.05 * ry;
        let reach = (1.8 * rx) as i32 + 1;
        Self {
            size,
            steep: tilt >= STEEP_TILT,
            width: if a > HEAD.0 && b < WHOLE.1 { a / HEAD.0 } else { 1.0 },
            inside: spans(reach, |x, y| d(x, y) <= 0.9),
            core: spans(reach, |x, y| d(x, y) <= 0.65),
            rim: spans(reach, |x, y| (0.75..=1.0).contains(&d(x, y))),
            wide_rim: spans(reach, |x, y| (0.82..=1.08).contains(&d(x, y))),
            left: spans(reach, |x, y| side(-x, y)),
            right: spans(reach, side),
            left_corners: spans(reach, |x, y| x < 0.0 && corner(x, y)),
            right_corners: spans(reach, |x, y| x > 0.0 && corner(x, y)),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Hit {
    step: i32,
    x: f32,
    y: f32,
    score: f32,
}

/// Stem with its heads.
type Chord = (Stem, Vec<NoteHead>);

struct StaffFinder<'a> {
    staff: &'a CleanStaff,
    known: &'a Known,
    bars: Vec<Barline>,
    index: usize,
    s: f32,
    normal: Template,
    cue: Template,
    wide: Template,
    steep: Template,
    whole: Template,
    small_whole: Template,
    large_whole: Template,
    steps: std::ops::RangeInclusive<i32>,
    first_x: f32,
    /// Small photo, in which thin lines are often broken.
    coarse: bool,
    /// Width of the dark horizontal run at each pixel, 0 on paper.
    runs: Cow<'a, [u16]>,
    /// See [`Self::oval_parts`]: for each radius in twentieths and each angle.
    oval: Vec<[f32; 4]>,
    /// Stems of two voices with heads between them: the one that points down and the one that points up.
    pairs: std::sync::OnceLock<Vec<[Stem; 2]>>,
}

/// Radii that are searched for the rim of an oval, in twentieths of the usual one.
const FIRST_RADIUS: usize = 15;
const LAST_RADIUS: usize = 24;

/// Minimum quality of a head on a stem and of a whole note.
const MIN_SCORE: f32 = 0.72;
/// The same in small photos, where heads are ragged.
const MIN_COARSE: f32 = 0.67;
const MIN_DAMAGED: f32 = 0.68;
const MIN_WHOLE: f32 = 0.74;
const MIN_OLD_WHOLE: f32 = 0.8;
/// Cue size is rare and easily confused with parts of other symbols.
const MIN_CUE: f32 = 0.86;
/// Longest stem of a note that is small in spite of its blurred head.
const SMALL_STEM: f32 = 3.2;
/// Minimum ink coverage of the rim around the hole of half and whole notes.
const MIN_RIM: f32 = 0.7;
const MIN_STEEP_RIM: f32 = 0.65;
/// The hole of a whole note has a thicker rim on the sides than above and below.
const MIN_WHOLE_RIM: f32 = 0.6;
/// Number of directions in which the rim of an oval is searched.
const ANGLES: usize = 24;
/// Quality of the rim of a whole note that is seen without doubt.
const SURE_RING: f32 = 0.83;
/// Quality of a whole note of which only the sides can be seen.
const OPEN_WHOLE: f32 = 0.9;
/// Minimum ink coverage of the rim of one that does not enclose its hole, right outside the staff and on a line.
const MIN_TORN_RIM: f32 = 0.84;
const MIN_TORN_RIM_ON_LINE: f32 = 0.56;
/// Coverage from which a pixel can belong to a stem. Thin strokes are pale in blurred photos.
const MIN_INK: f32 = 0.3;
/// Largest width of a stem.
const MAX_STEM: f32 = 0.32;
/// In old prints, the stems of low bass notes are thicker.
const MAX_THICK_STEM: f32 = 0.55;

impl<'a> StaffFinder<'a> {
    fn new(staff: &'a CleanStaff, index: usize, bars: Vec<Barline>, known: &'a Known) -> Self {
        let s = staff.spacing;
        let reach = (staff.ink.height() as f32 / s) as i32 - 1;
        let first_x = (DewarpOptions::default().margin_x + CLEF_WIDTH) * s;
        Self {
            normal: Template::normal(s * staff.head_size),
            cue: Template::new(HEAD, CUE_SIZE, 22.0, s * staff.head_size),
            wide: Template::new(WIDE_HALF, 1.0, 14.0, s * staff.head_size),
            steep: Template::new(STEEP_HALF, 1.0, STEEP_TILT, s * staff.head_size),
            whole: Template::new(WHOLE, 1.0, 0.0, s * staff.head_size),
            small_whole: Template::new(WHOLE, CUE_SIZE, 0.0, s * staff.head_size),
            large_whole: Template::new(LARGE_WHOLE, 1.0, 0.0, s * staff.head_size),
            steps: -reach..=reach,
            staff,
            bars,
            index,
            s,
            first_x,
            coarse: staff.staff.spacing_at((staff.staff.x0 + staff.staff.x1) / 2.0) < COARSE,
            runs: run_widths(staff, &known.dynamics),
            oval: (FIRST_RADIUS..=LAST_RADIUS)
                .flat_map(|r| (0..ANGLES).map(move |k| Self::oval_parts(staff, k, 0.05 * r as f32)))
                .collect(),
            pairs: std::sync::OnceLock::new(),
            known,
        }
    }

    fn find(&self) -> Vec<NoteHead> {
        if self.staff.written {
            return self.written_heads();
        }
        let known = self.known;
        let mut found: Vec<NoteHead> = Vec::new();
        let strokes = self.strokes();
        if !known.old && !self.coarse {
            let _ = self.pairs.set(self.pairs_of_stems(&strokes, 6.0));
        }
        let mut stems = without_accidentals(&strokes, self.s, known.old);
        if known.old {
            // The thick rim of a half note runs beside its stem like the second stroke of an accidental.
            let half = |m: &&Stem| {
                let clear = |h: &NoteHead| h.kind[0].value == HeadKind::Hollow && (h.x - m.x).abs() > 0.8 * self.s;
                !stems
                    .iter()
                    .any(|o| (o.x - m.x).abs() < self.s && o.top < m.bottom && m.top < o.bottom)
                    && self.heads_on(m).iter().any(clear)
            };
            let halves: Vec<Stem> = strokes.iter().filter(half).copied().collect();
            stems.extend(halves);
            stems.sort_by(|a, b| a.x.total_cmp(&b.x));
        }
        // The flag of a grace note runs beside its stem like the second stroke of an accidental, and the accidental of
        // the main note can be close to it.
        let mut small: Vec<Stem> = strokes.iter().filter(|m| self.is_small_note(m)).copied().collect();
        if !known.old {
            // So does the flag of the note before it.
            let long = |m: &&Stem| m.bottom - m.top > 3.2 * self.s && self.is_flagged_note(m, known);
            small.extend(strokes.iter().filter(long));
            small.retain(|m| !self.on_rest(m, known));
            small.extend(strokes.iter().filter(|m| self.is_small_note_above(m, &strokes)));
            small.extend(strokes.iter().filter(|m| self.is_note_right_behind_a_sign(m, &strokes)));
        }
        stems.extend(small.iter().filter(|m| !stems.contains(m)).copied().collect::<Vec<_>>());
        stems.sort_by(|a, b| a.x.total_cmp(&b.x));
        stems.retain(|m| {
            let usual = !self.in_sign(m, known) || self.is_flagged_note(m, known) || small.contains(m);
            !self.on_barline(m.x) && usual
        });
        let wholes = self.whole_notes(&strokes);
        if known.old {
            // See there: sides of whole notes
            let beside = |m: &Stem| {
                let own =
                    |h: &&NoteHead| (h.x - m.x).abs() < 1.1 * self.s && h.y > m.top - self.s && h.y < m.bottom + self.s;
                wholes.iter().filter(own).count() > 1
            };
            stems.retain(|m| !beside(m));
        }
        let on_stem = |stem: &Stem| {
            self.whole_stack(stem, &stems, &wholes)
                .unwrap_or_else(|| self.heads_on(stem))
        };
        let mut chords: Vec<Chord> = stems.iter().map(|&stem| (stem, on_stem(&stem))).collect();
        let mut settled = Vec::new();
        if !known.old && !self.coarse {
            self.complete_broken_stems(&mut chords);
            settled = self.half_notes_below_black_ones(&mut chords);
        }
        for (stem, heads) in chords.iter_mut().filter(|(_, heads)| heads.is_empty() && !known.old) {
            heads.extend(self.cross_on(stem));
        }
        if !known.old {
            self.without_heads_in_flags(&mut chords);
            self.without_whites_before_dots(&mut chords);
            self.without_dots_as_stems(&mut chords);
        }
        if self.coarse {
            self.without_edges_of_chords(&mut chords);
        }
        let mut beside_signs = Vec::new();
        if !known.old && !self.coarse {
            beside_signs = self.without_signs_as_seconds(&mut chords, &strokes);
            without_edges_of_halves(&mut chords, self.s);
            without_heads_of_next_stem(&mut chords, self.s);
        }
        self.thirds_not_seconds(&mut chords);
        self.thirds_not_fourths(&mut chords);
        self.divide_voices(&mut chords);
        let mut wholes = wholes;
        if !known.old {
            self.without_strokes_of_naturals(&mut chords);
            self.without_strokes_of_flats(&mut chords);
            self.drop_flags_at_heads(&mut chords);
            self.halves_of_other_voice(&mut chords);
            self.halves_below_black(&mut chords);
            for (stem, heads) in &mut chords {
                if let Some((whole, black)) = self.whole_at_quarter(stem, heads) {
                    *heads = vec![black];
                    wholes.push(whole);
                }
            }
        }
        if !known.old && !self.coarse {
            self.halves_beside_black(&mut chords);
            self.small_above_shared(&mut chords);
            self.lowest_beside_second(&mut chords);
            for (stem, heads) in chords.iter_mut().filter(|(_, heads)| heads.is_empty()) {
                heads.extend(self.chord_below_voice(stem));
            }
            self.small_beside_ink(&mut chords);
        }
        // Seconds between two voices replace whatever else was seen on their common stem.
        for (stem, heads) in chords
            .iter_mut()
            .filter(|c| !beside_signs.contains(&c.0) && !settled.contains(&c.0))
        {
            if let Some(pair) = self.second_between_voices(stem) {
                *heads = pair;
            }
        }
        if !known.old && !self.coarse {
            without_halves_of_next_stem(&mut chords, self.s);
        }
        if known.old {
            self.cut_at_text(&mut chords);
            self.blurred_on_beam(&mut chords);
            for (stem, heads) in &mut chords {
                self.without_false_stem(stem, heads);
                if heads.is_empty() {
                    *heads = self.black_and_hollow(stem);
                }
            }
        }
        if self.coarse {
            self.without_letters(&mut chords);
        }
        let mut small_voices = Vec::new();
        if !known.old {
            self.small_on_beam(&mut chords, StemDirection::Up);
            if !self.coarse {
                share_head_above_flag(&mut chords, self.s);
                share_head_beside_ring(&mut chords, &wholes, self.s);
            }
            self.without_double_bars(&mut chords, &strokes);
            if !self.coarse {
                small_voices = self.small_voice(&strokes, &mut chords);
                self.small_on_beam(&mut chords, StemDirection::Down);
            }
        }
        if !known.old {
            if known.worn {
                self.ragged_on_beam(&mut chords);
            }
            self.head_beyond_a_gap(&mut chords);
        }
        if !known.old && !self.coarse {
            self.heads_at_ledgers(&mut chords, &wholes);
        }
        let empty = |c: &&Chord| c.1.iter().all(|h| h.cross);
        let unused: Vec<Stem> = chords.iter().filter(empty).map(|c| c.0).collect();
        for head in chords.into_iter().flat_map(|(_, heads)| heads) {
            self.merge(&mut found, head);
        }
        // Whole notes of another voice right above or below a black head
        let sure = |h: &&NoteHead| known.old && h.score >= SURE_RING;
        let rings: Vec<NoteHead> = wholes.iter().filter(sure).cloned().collect();
        let is_ring = |w: &NoteHead| {
            rings
                .iter()
                .any(|r| r.step == w.step && (r.x - w.x).abs() < 0.3 * self.s)
        };
        let between_beams = |w: &NoteHead| !known.old && self.is_between_beams(w, &found);
        let wholes: Vec<NoteHead> = wholes.into_iter().filter(|w| !between_beams(w)).collect();
        for head in wholes {
            // The outer half note of an octave, whose stem is broken between the two
            let half = |h: &NoteHead| h.kind[0].value == HeadKind::Hollow && h.score >= 0.9;
            let octave = |h: &NoteHead| {
                let own = h.step == head.step && (h.view.0 - head.view.0).abs() < 0.3 * self.s;
                let aligned = |o: &NoteHead| match (h.tip, o.tip) {
                    (Some(a), Some(b)) => (a.0 - b.0).abs() < 0.2 * self.s && (o.step - h.step).abs() == 7,
                    _ => false,
                };
                known.old && half(h) && own && found.iter().any(|o| half(o) && o.stem == h.stem && aligned(o))
            };
            if !found.iter().any(octave) {
                self.merge(&mut found, head);
            }
        }
        if known.old {
            // The white between a head and its dot
            let all = found.clone();
            found.retain(|w| {
                let left = |h: &NoteHead| {
                    let beside = (0.9 * self.s..1.6 * self.s).contains(&(w.x - h.x));
                    // A black one at the same height can belong to the other voice.
                    let other = h.kind[0].value == HeadKind::Filled && h.step == w.step;
                    h.stem.is_some() && beside && (h.step - w.step).abs() <= 1 && !other
                };
                w.stem.is_some() || !all.iter().any(left)
            });
            self.without_rims(&mut found);
            let beside: Vec<NoteHead> = unused
                .iter()
                .filter_map(|m| self.black_beside_whole(m, &found))
                .collect();
            for head in beside {
                self.merge(&mut found, head);
            }
            self.share_stems(&mut found, 2);
        }
        // A white area on the stem of a black head.
        let black = |h: &NoteHead| h.kind[0].value == HeadKind::Filled;
        let hollow = |h: &NoteHead| h.kind[0].value == HeadKind::Hollow;
        // Flags are on the side of the stem.
        let apart = |w: &NoteHead, h: &NoteHead| h.tip.is_none_or(|t| (t.1 - h.y) * (w.y - h.y) < 0.0);
        let between = |w: &NoteHead, h: &NoteHead| {
            black(h) && (h.x - w.x).abs() < 0.8 * self.s && (h.y - w.y).abs() < 3.0 * self.s
        };
        if known.old {
            self.halves_with_short_stem(&mut found);
            // A head that fits badly on the stem of its chord looks like a whole note.
            let halves: Vec<NoteHead> = found.iter().filter(|h| h.tip.is_some() && !black(h)).cloned().collect();
            for w in found.iter_mut().filter(|w| w.stem.is_none()) {
                let shares = |h: &&NoteHead| {
                    let tip = h.tip.map_or(h.y, |t| t.1);
                    let along = if tip < h.y { w.y - tip } else { tip - w.y };
                    let near = (h.x - w.x).abs() < 0.35 * self.s && (h.y - w.y).abs() < 4.5 * self.s;
                    near && along > 1.2 * self.s && self.is_joined(h, w)
                };
                let nearest = halves.iter().filter(shares);
                let nearest = nearest.min_by(|a, b| (a.y - w.y).abs().total_cmp(&(b.y - w.y).abs()));
                if let Some(h) = nearest {
                    (w.stem, w.tip) = (h.stem, h.tip);
                    w.kind = vec![Candidate {
                        value: HeadKind::Hollow,
                        p: 1.0,
                    }];
                }
            }
            let sure = found.clone();
            found.retain(|w| w.stem.is_some() || !sure.iter().any(|h| between(w, h) && !(is_ring(w) && apart(w, h))));
            let sure = found.clone();
            let near = |a: &NoteHead, b: &NoteHead| (a.x - b.x).abs() < self.s && (a.y - b.y).abs() < 0.8 * self.s;
            // No chord reaches the free end of its stem, but flags do.
            let flag = |h: &NoteHead, o: &NoteHead| {
                let end = |t: &(f32, f32)| (o.y - t.1).abs() < 2.0 * self.s && (h.y - o.y) * (h.y - t.1) > 0.0;
                let beside = |t: (f32, f32)| (-0.3 * self.s..1.2 * self.s).contains(&(o.x - t.0));
                h.tip.filter(end).is_some_and(beside)
            };
            for mut head in self.with_broken_stem() {
                self.follow_stroke(&mut head, &unused);
                if !sure.iter().any(|h| near(h, &head) || flag(h, &head)) {
                    self.merge(&mut found, head);
                }
            }
            // Flags can look like a second head.
            self.share_stems(&mut found, 3);
            // Two notes of one voice cannot have the same pitch at the same time.
            let all = found.clone();
            found.retain(|h| {
                let better = |o: &NoteHead| {
                    let same = o.step == h.step && o.stem == h.stem && hollow(o) && o.score > h.score;
                    same && (o.x - h.x).abs() < 1.7 * self.s
                };
                !hollow(h) || h.stem.is_none() || !all.iter().any(better)
            });
        }
        if known.old {
            let short = |h: &NoteHead| h.tip.is_some_and(|t| (t.1 - h.y).abs() < 1.2 * self.s);
            found
                .iter_mut()
                .filter(|h| hollow(h) && short(h))
                .for_each(without_stem);
            // Two flags, whose stem goes on in the text below, look like two more heads of a chord.
            let all = found.clone();
            let flagged: Vec<bool> = all.iter().map(|h| self.is_flag_in_chord(h, &all)).collect();
            let mut flagged = flagged.into_iter();
            found.retain(|_| flagged.next() != Some(true));
            // A flag, whose stem goes on in the text below.
            let sure = found.clone();
            found.retain(|h| !black(h) || !sure.iter().any(|n| black(n) && self.is_flag_of(h, n)));
            self.join_broken_stems(&mut found);
            self.next_on_broken_stem(&mut found);
            self.without_letters_as_stems(&mut found);
            self.without_parts_of_signs(&mut found);
            self.divide_stacked_halves(&mut found);
            self.without_rims_as_stems(&mut found);
            self.complete_chords(&mut found);
            // The gap between two flags.
            let sure = found.clone();
            found.retain(|w| w.stem.is_some() || !sure.iter().any(|h| between(w, h) && !(is_ring(w) && apart(w, h))));
            self.complete_whole_stacks(&mut found);
            found
                .iter_mut()
                .filter(|h| h.kind[0].value == HeadKind::Filled)
                .for_each(|h| self.reach_beam(h));
            // Those beside others are searched less strictly.
            for min_score in [0.8, 0.72] {
                let small = self.small_with_broken_stem(&found, min_score);
                found.extend(small);
            }
            let between = self.small_between_others(&found);
            found.extend(between);
        }
        if !known.old && !self.staff.written && (self.coarse || self.staff.is_small()) {
            let near =
                |a: &NoteHead, b: &NoteHead| (a.x - b.x).abs() < 1.5 * self.s && (a.y - b.y).abs() < 1.2 * self.s;
            // The end of a beam looks like a head at the other side of its stem.
            let shares_stem = |a: &NoteHead, b: &NoteHead| {
                let within = |x: f32, tip: f32, of: (f32, f32)| {
                    let rows = b.view.1.min(tip)..b.view.1.max(tip);
                    (x - of.0).abs() < 0.3 * self.s && rows.contains(&a.view.1)
                };
                let other = a.stem.is_some() && b.stem.is_some() && a.stem != b.stem;
                other && a.tip.zip(b.tip).is_some_and(|(a, b)| within(b.0, b.1, a))
            };
            for head in self.with_broken_stem() {
                let other = |h: &NoteHead| near(h, &head) || shares_stem(&head, h) || is_in_flag(&head, h, self.s);
                if !found.iter().any(other) {
                    self.merge(&mut found, head);
                }
            }
        }
        if !known.old && !self.staff.written {
            self.on_pale_stems(&mut found, &strokes);
        }
        if !known.old {
            // One side of a marcato right above a half note looks like the stem of a second voice.
            const SHORT: f32 = 1.8;
            const LONG: f32 = 2.9;
            let length = |h: &NoteHead| h.tip.map_or(0.0, |t| (t.1 - h.view.1).abs() / self.s);
            let all = found.clone();
            let twin = |h: &NoteHead| all.iter().any(|o| unison(o, h, self.s) && length(o) >= LONG);
            found.retain(|h| !(hollow(h) && length(h) < SHORT && twin(h)));
        }
        // Letters above a pale half note look like a cross at the other end of its stem.
        let letters = |h: &NoteHead, half: &NoteHead| {
            h.cross && (h.x - half.x).abs() < 2.0 * self.s && (h.y - half.y).abs() > 1.5 * self.s
        };
        if !known.old {
            let lost = |m: &Stem| {
                if self.coarse {
                    self.torn_half(m)
                } else {
                    self.pale_half(m)
                }
            };
            for head in unused.iter().filter_map(lost) {
                let beside = |h: &NoteHead| (h.x - head.x).abs() < 2.0 * self.s && (h.y - head.y).abs() < 5.0 * self.s;
                if !found.iter().any(|h| beside(h) && !letters(h, &head)) {
                    found.retain(|h| !letters(h, &head));
                    self.merge(&mut found, head);
                }
            }
        }
        if !known.old && !self.coarse {
            for head in self.on_short_stems(&stems, &found) {
                self.merge(&mut found, head);
            }
            self.divide_seconds(&stems, &mut found);
            let tiny = self.tiny_graces(&strokes, &found);
            for head in tiny {
                let same = |h: &NoteHead| match (h.tip, head.tip) {
                    (Some(a), Some(b)) => (a.0 - b.0).abs() < 0.3 * self.s && (a.1 - b.1).abs() < 1.5 * self.s,
                    _ => false,
                };
                found.retain(|h| !same(h));
                self.merge(&mut found, head);
            }
            let small = self.small_beside_others(&strokes, &found);
            for head in small {
                found.retain(|h| h.tip != head.tip);
                self.merge(&mut found, head);
            }
        }
        if known.old {
            self.move_from_second(&mut found);
            let all = found.clone();
            found.retain(|h| !self.is_letter_o(h, &all));
        }
        if !known.old && !self.coarse {
            self.complete_stacks(&mut found);
            let measure = |x: f32| self.bars.iter().filter(|b| b.u0 < x).count();
            let mut lost: Vec<NoteHead> = stems.iter().filter_map(|m| self.palest_half(m)).collect();
            lost.retain(|h| {
                let at = self.staff.geometry.to_page(h.x, h.y);
                !known.closes_ring(at, self.staff.staff.spacing_at(at.0))
            });
            // Another voice begins exactly above or below, with the stem to the other side.
            let second = |head: &NoteHead, found: &[NoteHead]| {
                let near = |h: &&NoteHead| (h.x - head.x).abs() < 2.0 * self.s && !letters(h, head);
                let other = |h: &NoteHead| {
                    let away = match h.stem {
                        Some(StemDirection::Up) => h.y < head.y,
                        Some(StemDirection::Down) => h.y > head.y,
                        None => false,
                    };
                    away && h.stem != head.stem && (h.x - head.x).abs() < 0.4 * self.s
                };
                let apart = |h: &NoteHead| (h.y - head.y).abs() > 3.0 * self.s;
                found.iter().filter(near).all(apart) && found.iter().filter(near).any(other)
            };
            for head in lost {
                let first = !found
                    .iter()
                    .any(|h| measure(h.x) == measure(head.x) && !letters(h, &head));
                if first || second(&head, &found) {
                    found.retain(|h| !letters(h, &head));
                    self.merge(&mut found, head);
                }
            }
            let clear = |h: &&NoteHead| h.kind[0].value == HeadKind::Hollow && h.size == 1.0;
            let more = found
                .iter()
                .filter(clear)
                .filter_map(|h| self.pale_head_above(h, &found));
            for head in more.collect::<Vec<_>>() {
                self.merge(&mut found, head);
            }
        }
        if !known.old && !self.coarse {
            for (k, half) in self.half_beside_black(&found) {
                found[k] = half;
            }
        }
        found.retain(|h| !self.on_barline(h.x));
        found.retain(|h| {
            let up = h.stem == Some(StemDirection::Up) && (h.score < 0.9 || h.size < 1.0);
            !(up && h.tip.is_some_and(|tip| self.begins_in_sign(tip)))
        });
        let hollow = |h: &NoteHead| h.score < 0.9 && h.kind[0].value == HeadKind::Hollow;
        let small: Vec<(f32, f32)> = found.iter().filter(|h| h.size < 1.0).filter_map(|h| h.tip).collect();
        found.retain(|h| !hollow(h) || !self.inside_sign(h.x, h.y, &small));
        // Only where nothing else has found a head
        if self.coarse || known.broken {
            let lost = self.heads_at_beam_ends(&found);
            found.extend(lost);
        }
        if !known.old {
            if !self.coarse {
                self.complete_black_chords(&mut found);
            }
            self.join_parts_of_stems(&mut found);
            self.divide_mixed_chords(&mut found);
            // Only now: the dot shows that the chord is hollow.
            found.retain(|h| !self.is_dot_of_half(h));
        }
        let flags: Vec<bool> = found
            .iter()
            .map(|h| found.iter().any(|n| self.between_flags(h, n)))
            .collect();
        let mut flags = flags.into_iter();
        found.retain(|_| flags.next() != Some(true));
        self.without_single_small(&mut found, &small_voices);
        if !known.old && !self.coarse {
            self.small_in_chords(&mut found);
        }
        self.leave_paper_at_flags(&mut found);
        for h in found.iter_mut().filter(|h| h.stem.is_some() && !h.cross) {
            h.step = self.step_on_line(h);
        }
        for k in 0..found.len() {
            if let Some(step) = self.step_across_line(&found[k], &found) {
                (found[k].step, found[k].size) = (step, found[k].size.max(1.0));
            }
            if let Some(step) = self.step_on_last_line(&found[k], &found) {
                found[k].step = step;
                found.extend(self.third_before_last_line(&found[k], &found));
            }
        }
        // Map back to the page only at the end; up to here the coordinates belong to the staff image.
        for h in &mut found {
            (h.x, h.y) = self.staff.geometry.to_page(h.x, h.y);
            h.stem_end = h.tip.map(|(x, y)| self.staff.geometry.to_page(x, y));
        }
        found
    }

    /// Three or more whole notes in thirds, whose holes are not closed: their rims are exactly on top of each other.
    fn stacked_rims(&self, strokes: &[Stem]) -> Vec<NoteHead> {
        const MIN_RIM: f32 = 0.8;
        const MAX_CORE: f32 = 0.25;
        const SCORE: f32 = 0.85;
        let (s, t) = (self.s, &self.wide);
        let cover = &self.staff.cover;
        // Neighboring columns are measured together.
        const COLUMNS: usize = 8;
        let rims_at = |x: i32, step: i32| -> [Option<f32>; COLUMNS] {
            let y = self.staff.step_y(step);
            if y < s || y > cover.height() as f32 - s {
                return [None; COLUMNS];
            }
            let cores: [f32; COLUMNS] = cover.means(x, floor(y), &t.core);
            if cores.iter().all(|&c| c > MAX_CORE) {
                return [None; COLUMNS];
            }
            let rims: [f32; COLUMNS] = cover.means(x, floor(y), &t.rim);
            std::array::from_fn(|i| Some(rims[i]).filter(|&r| cores[i] <= MAX_CORE && r >= MIN_RIM))
        };
        let held = |x: f32, top: f32, bottom: f32| {
            strokes.iter().any(|m| {
                let touches = m.top < bottom + 0.5 * s && m.bottom > top - 0.5 * s;
                (m.x - x).abs() < 1.1 * s && touches && (top - m.top > 1.2 * s || m.bottom - bottom > 1.2 * s)
            })
        };
        let mut best: Vec<(f32, f32, Vec<i32>)> = Vec::new();
        // The steps of a stack can go on above the usual ones.
        let lowest = self.steps.clone().min().unwrap_or(0) - 2;
        let mut known: Vec<[Option<f32>; COLUMNS]> = Vec::new();
        for (i, x) in (self.first_x as i32..(cover.width() as f32 - s) as i32).enumerate() {
            if i % COLUMNS == 0 {
                let steps = (lowest..).take_while(|&k| self.staff.step_y(k) >= s);
                known = steps.map(|k| rims_at(x, k)).collect();
            }
            let rim = |step: i32| known.get((step - lowest) as usize)?[i % COLUMNS];
            let x = x as f32;
            for step in self.steps.clone() {
                if rim(step - 2).is_some() {
                    continue;
                }
                let rims = (0..).map(|k| step + 2 * k).map_while(|k| Some((k, rim(k)?)));
                let rims: Vec<(i32, f32)> = rims.collect();
                let (Some(low), Some(high)) = (rims.first(), rims.last()) else {
                    continue;
                };
                if rims.len() < 3 || held(x, self.staff.step_y(high.0), self.staff.step_y(low.0)) {
                    continue;
                }
                let score = rims.iter().map(|r| r.1).sum::<f32>();
                let steps = rims.iter().map(|r| r.0).collect();
                match best.iter_mut().find(|b| (b.1 - x).abs() < s) {
                    Some(b) if b.0 >= score => {}
                    Some(b) => *b = (score, x, steps),
                    None => best.push((score, x, steps)),
                }
            }
        }
        let note = |x: f32, step: i32| {
            let y = self.staff.step_y(step);
            let h = Hit {
                step,
                x,
                y,
                score: SCORE,
            };
            self.note(&h, &self.whole, None)
        };
        let stacks = best.iter();
        stacks
            .flat_map(|(_, x, steps)| steps.iter().map(|&k| note(*x, k)))
            .collect()
    }

    /// A black head that touches a whole note of the other voice or a sign, with its stem on the other side.
    fn black_beside_whole(&self, stem: &Stem, found: &[NoteHead]) -> Option<NoteHead> {
        const MIN_INSIDE: f32 = 0.88;
        const MIN_ALONE: f32 = 0.95;
        const MIN_FREE: f32 = 1.5;
        const MIN_LONG: f32 = 3.2;
        let (s, t) = (self.s, &self.normal);
        let offset = 0.55 * t.width * s * self.staff.head_size;
        let steps = self.steps.clone();
        let hits = steps
            .flat_map(|step| [(step, 1.0), (step, -1.0)])
            .filter_map(|(step, side)| {
                let (x, y) = (stem.x + side * offset, self.staff.step_y(step));
                let end = if side > 0.0 { stem.bottom } else { stem.top };
                let start = if side > 0.0 { stem.top } else { stem.bottom };
                let free = side * (end - y);
                if x < self.first_x || free < MIN_FREE * s || (start - y).abs() > s {
                    return None;
                }
                let whole = |w: &&NoteHead| {
                    let apart = side * (w.x - x) / s;
                    w.stem.is_none() && (0.9..1.7).contains(&apart) && (w.y - y).abs() < 0.8 * s
                };
                let long = stem.bottom - stem.top >= MIN_LONG * s && (end - y).abs() >= MIN_LONG * s;
                let beside = found.iter().any(|w| whole(&w));
                if !long && !beside {
                    return None;
                }
                let score = self.staff.cover_solid.mean(x, y, &t.inside);
                let h = Hit { step, x, y, score };
                let direction = if side > 0.0 {
                    StemDirection::Down
                } else {
                    StemDirection::Up
                };
                let min = if beside { MIN_INSIDE } else { MIN_ALONE };
                (score >= min && self.white(&h, t) <= MIN_HOLE).then_some((h, direction, end))
            });
        let (h, direction, end) = hits.max_by(|a, b| a.0.score.total_cmp(&b.0.score))?;
        Some(NoteHead {
            tip: Some((stem.x, end)),
            ..self.note(&h, t, Some(direction))
        })
    }

    /// Lyrics of old prints touch the notes above, so that a stem seems to go on below its head.
    fn cut_at_text(&self, chords: &mut [Chord]) {
        const MIN_SCORE: f32 = 0.95;
        let below = self.staff.step_y(-5);
        let mut cut: Vec<Chord> = Vec::new();
        for (stem, _) in chords.iter().filter(|c| c.1.is_empty() && c.0.bottom > below + self.s) {
            let x = stem.x - 0.55 * self.s * self.staff.head_size;
            let hits = self.steps.clone().map(|k| self.match_step(&self.normal, k, x, true));
            let sure = |h: &Hit| {
                h.score >= MIN_SCORE
                    && h.y - stem.top >= 1.4 * self.s
                    && h.y + self.s < stem.bottom
                    && h.y > below - self.s
            };
            let best = hits.filter(sure).max_by(|a, b| a.score.total_cmp(&b.score));
            let Some(h) = best else { continue };
            let stem = Stem {
                bottom: h.y + 0.1 * self.s,
                ..*stem
            };
            let mut heads = self.heads_on(&stem);
            if !heads.iter().any(|h| h.stem == Some(StemDirection::Up)) {
                // Thick flags hide the upper part of the stem, so it seems too short.
                let cover = &self.staff.cover;
                let x = stem.x as usize;
                let dark = |y: usize| !cover.known(y) || (x - 1..=x + 3).any(|x| cover.at(x, y) >= 0.5);
                let rows = (0..stem.top as usize).rev().take_while(|&y| dark(y));
                let top = rows.filter(|&y| cover.known(y)).last().map_or(stem.top, |y| y as f32);
                heads = vec![NoteHead {
                    tip: Some((stem.x, top.max(h.y - 3.5 * self.s))),
                    ..self.note(&h, &self.normal, Some(StemDirection::Up))
                }];
            }
            cut.push((stem, heads));
        }
        for (stem, heads) in cut {
            // The letter itself looks like a stem that goes down.
            let same = |h: &NoteHead| {
                heads
                    .iter()
                    .any(|n| n.step == h.step && (n.x - h.x).abs() < 0.5 * self.s)
            };
            for c in chords.iter_mut().filter(|c| c.0.bottom > below + self.s) {
                c.1.retain(|h| h.stem != Some(StemDirection::Down) || !same(h));
            }
            if let Some(c) = chords.iter_mut().find(|c| c.0.x == stem.x && c.1.is_empty()) {
                *c = (stem, heads);
            }
        }
    }

    /// A stem that ends at the beam of its neighbors has a head, even if that is badly printed.
    fn blurred_on_beam(&self, chords: &mut [Chord]) {
        const MIN_SCORE: f32 = 0.78;
        const MIN_LENGTH: f32 = 2.5;
        let up = |c: &Chord| c.1.iter().any(|h| h.stem == Some(StemDirection::Up));
        let tips: Vec<Stem> = chords.iter().filter(|c| up(c)).map(|c| c.0).collect();
        for (stem, heads) in chords.iter_mut().filter(|c| c.1.is_empty()) {
            let near = |sign: f32| {
                let dx = |m: &Stem| (m.x - stem.x) * sign;
                let mut own = tips.iter().filter(|m| (0.6 * self.s..4.0 * self.s).contains(&dx(m)));
                own.any(|m| (m.top - stem.top).abs() < 0.4 * self.s)
            };
            if stem.bottom - stem.top < MIN_LENGTH * self.s || !(near(1.0) || near(-1.0)) {
                continue;
            }
            let x = stem.x - 0.55 * self.s * self.staff.head_size;
            let shapes = [&self.normal, &self.wide, &self.steep];
            let all = shapes.iter().flat_map(|t| self.steps.clone().map(move |k| (*t, k)));
            let hits = all.map(|(t, k)| (t, self.match_step(t, k, x, true)));
            let fits = |h: &Hit| h.score >= MIN_SCORE && (h.y - stem.bottom).abs() < 0.6 * self.s;
            let best = hits
                .filter(|(_, h)| fits(h))
                .max_by(|a, b| a.1.score.total_cmp(&b.1.score));
            if let Some((t, h)) = best {
                heads.push(NoteHead {
                    tip: Some((stem.x, stem.top)),
                    ..self.note(&h, t, Some(StemDirection::Up))
                });
            }
        }
    }

    /// In worn copies, two heads can be so ragged that only the beam proves them.
    fn ragged_on_beam(&self, chords: &mut [Chord]) {
        const MIN_SCORE: f32 = 0.64;
        const MAX_WHITE: f32 = 0.32;
        const MIN_LENGTH: f32 = 2.5;
        let s = self.s;
        let own = |c: &&Chord| !c.1.is_empty();
        let with_heads: Vec<Chord> = chords.iter().filter(own).cloned().collect();
        for (stem, heads) in chords.iter_mut().filter(|c| c.1.is_empty()) {
            for direction in [StemDirection::Up, StemDirection::Down] {
                let on_beam = |(m, heads): &Chord| {
                    let near = (0.6 * s..4.0 * s).contains(&(m.x - stem.x).abs());
                    near && heads[0].stem == Some(direction) && self.is_beam_between(stem, m, direction)
                };
                if stem.bottom - stem.top >= MIN_LENGTH * s && with_heads.iter().any(on_beam) {
                    *heads = self.ragged_pair(stem, &[direction], MIN_SCORE, MAX_WHITE);
                }
                if !heads.is_empty() {
                    break;
                }
            }
        }
    }

    /// The rest of a torn stem on a beam: the clear black head beyond the gap belongs to it.
    fn head_beyond_a_gap(&self, chords: &mut [Chord]) {
        const MIN_SCORE: f32 = 0.88;
        const MAX_WHITE: f32 = 0.15;
        let s = self.s;
        let t = &self.normal;
        let own = |c: &&Chord| !c.1.is_empty();
        let with_heads: Vec<Chord> = chords.iter().filter(own).cloned().collect();
        for (stem, heads) in chords.iter_mut().filter(|c| c.1.is_empty()) {
            for direction in [StemDirection::Up, StemDirection::Down] {
                let up = direction == StemDirection::Up;
                let on_beam = |(m, heads): &&Chord| {
                    let near = (0.6 * s..4.0 * s).contains(&(m.x - stem.x).abs());
                    near && heads[0].stem == Some(direction) && self.is_beam_between(stem, m, direction)
                };
                if !with_heads.iter().any(|c| on_beam(&c)) {
                    continue;
                }
                let offset = 0.55 * t.width * t.size * s * self.staff.head_size;
                let x = stem.x + if up { -offset } else { offset };
                let beyond = |h: &Hit| if up { h.y - stem.bottom } else { stem.top - h.y };
                let taken = |h: &Hit| {
                    let same = |o: &NoteHead| (o.x - h.x).abs() < 0.8 * s && (o.y - h.y).abs() < 0.8 * s;
                    with_heads.iter().flat_map(|c| &c.1).any(same)
                };
                let hits = self.steps.clone().map(|k| self.match_step(t, k, x, up));
                let fits = |h: &Hit| {
                    h.score >= MIN_SCORE
                        && (0.8 * s..2.4 * s).contains(&beyond(h))
                        && self.white(h, t) <= MAX_WHITE
                        && self.has_ledgers(h, t)
                        && !taken(h)
                };
                if let Some(h) = hits.filter(fits).max_by(|a, b| a.score.total_cmp(&b.score)) {
                    let tip = Some((stem.x, if up { stem.top } else { stem.bottom }));
                    heads.push(NoteHead {
                        tip,
                        ..self.note(&h, t, Some(direction))
                    });
                    break;
                }
            }
        }
    }

    /// Are the free ends of two stems connected? A thin beam can lie at the height of a ledger line for the most part: these
    /// rows only count beside others.
    fn is_beam_between(&self, a: &Stem, b: &Stem, direction: StemDirection) -> bool {
        const MIN_BEAM: f32 = 0.85;
        const MIN_INK: f32 = 0.7;
        let (s, cover) = (self.s, &self.staff.cover);
        let (from, to) = (a.x.min(b.x) + 0.2 * s, a.x.max(b.x) - 0.2 * s);
        let on_beam = |x: usize| {
            let (y0, y1, above, below) = match direction {
                StemDirection::Up => (a.top, b.top, 0.2, 0.5),
                StemDirection::Down => (a.bottom, b.bottom, 0.5, 0.2),
            };
            let y = y0 + (y1 - y0) * (x as f32 - a.x) / (b.x - a.x);
            let end = ((y + below * s) as usize).min(cover.height());
            let rows = ((y - above * s).max(0.0) as usize..end).filter(|&y| cover.at(x, y) >= MIN_INK);
            let rows: Vec<usize> = rows.collect();
            let known = |rows: &[usize]| rows.iter().filter(|&&y| cover.known(y)).count();
            let whole = |run: &[usize]| known(run) >= 2 && run.len() >= 5;
            known(&rows) >= 3 || rows.chunk_by(|a, b| b - a == 1).any(whole)
        };
        let all = from as usize..(to as usize).min(cover.width());
        let n = all.len();
        n > 0 && all.filter(|&x| on_beam(x)).count() as f32 >= MIN_BEAM * n as f32
    }

    /// A second voice in small notes stands right above or below the large ones. Its stems can touch their heads, and where
    /// other notes prove the voice, blurred heads will do. Returns the directions of the stems of such voices.
    fn small_voice(&self, strokes: &[Stem], chords: &mut Vec<Chord>) -> Vec<StemDirection> {
        const MIN_NOTES: usize = 3;
        /// Those that stand above or below a large note
        const MIN_BESIDE: usize = 2;
        const MIN_CERTAIN: f32 = 0.9;
        const MIN_BLURRED: f32 = 0.86;
        const MIN_BETTER: f32 = 0.1;
        const CLEAR: f32 = 0.88;
        const MIN_BEST: f32 = 0.82;
        const MIN_OTHER: f32 = 0.75;
        /// A ledger line through a blurred head leaves some white.
        const MAX_WHITE: f32 = 0.15;
        /// How much better the usual size may fit a small one that is blurred
        const USUAL: f32 = 0.04;
        const MIN_LENGTH: f32 = 1.6;
        /// Between the last head and the free end of the stem
        const MIN_FREE: f32 = 1.1;
        let (s, t) = (self.s, &self.cue);
        let offset = 0.55 * t.size * s * self.staff.head_size;
        let tiny = Template::new(HEAD, TINY_SIZE, 22.0, s * self.staff.head_size);
        let filled = |h: &NoteHead| h.kind[0].value == HeadKind::Filled;
        let mut out = Vec::new();
        for direction in [StemDirection::Up, StemDirection::Down] {
            let up = direction == StemDirection::Up;
            let heads: Vec<&NoteHead> = chords.iter().flat_map(|c| &c.1).collect();
            let main = heads
                .iter()
                .filter(|h| h.size == 1.0 && h.stem.is_some_and(|d| d != direction));
            let main: Vec<(f32, f32)> = main.map(|h| (h.x, h.y)).collect();
            // In a blurred print, none fits exactly, but the usual shape fits much worse.
            let is_small = |h: &NoteHead| {
                let usual = || self.match_step(&self.normal, h.step, h.view.0, up).score;
                h.score >= MIN_CERTAIN || h.score >= MIN_BLURRED && usual() <= h.score - MIN_BETTER
            };
            // The main voice can have a rest there.
            let beside = |h: &NoteHead| main.iter().any(|m| (m.0 - h.x).abs() < 0.7 * s);
            let certain = |c: &Chord, all: bool| {
                let own = |h: &NoteHead| h.size < 1.0 && h.stem == Some(direction) && is_small(h);
                c.1.iter().any(|h| own(h) && (all || beside(h)))
            };
            let count = |all: bool| chords.iter().filter(|c| certain(c, all)).count();
            if count(true) < MIN_NOTES || count(false) < MIN_BESIDE {
                continue;
            }
            for stem in strokes.iter().filter(|m| m.bottom - m.top >= MIN_LENGTH * s) {
                let x = stem.x + if up { -offset } else { offset };
                let (end, free) = if up {
                    (stem.bottom, stem.top)
                } else {
                    (stem.top, stem.bottom)
                };
                if x < self.first_x || self.on_barline(stem.x) {
                    continue;
                }
                let taken = |x: f32, y: f32| {
                    main.iter()
                        .any(|m| (m.0 - x).abs() < 0.9 * s && (m.1 - y).abs() < 0.8 * s)
                };
                let fits = |step: i32, x: f32, far_left: bool| {
                    let y = self.staff.step_y(step);
                    let on_stem =
                        y > stem.top - 0.7 * s && y < stem.bottom + 0.7 * s && (y - free).abs() >= MIN_FREE * s;
                    if !on_stem || taken(x, y) {
                        return None;
                    }
                    let mut h = self.match_step(t, step, x, far_left);
                    if h.score < MIN_CERTAIN {
                        let closer = (t.size - tiny.size) * 0.55 * s * self.staff.head_size;
                        let x = if up { x + closer } else { x - closer };
                        // Below the staff of a photo, the places of the steps are less exact.
                        let shifts = if step.abs() > 4 { &[0.0, -0.2, 0.2][..] } else { &[0.0] };
                        let all = shifts
                            .iter()
                            .map(|d| self.match_shifted(&tiny, step, x, far_left, d * s));
                        let best = all.max_by(|a, b| a.score.total_cmp(&b.score));
                        h = best.filter(|o| o.score >= MIN_CERTAIN).unwrap_or(h);
                    }
                    let clear = h.score >= MIN_OTHER && self.white(&h, t) <= MAX_WHITE && self.has_ledgers(&h, t);
                    let usual = || self.match_step(&self.normal, step, x, far_left).score;
                    (clear && h.score > usual() - USUAL).then_some(h)
                };
                let hits: Vec<Option<Hit>> = self.steps.clone().map(|step| fits(step, x, up)).collect();
                let hits = independent(&hits);
                // The stroke begins at one of the heads, or at one of the other voice.
                let begins = |y: f32, reach: f32| (y - end).abs() <= reach * s;
                // The end of a slur above that one prolongs the stroke.
                let at_main = |m: &(f32, f32)| (m.0 - x).abs() < 0.9 * s && begins(m.1, 1.2);
                let at_end = hits.iter().any(|h| begins(h.y, 0.85)) || main.iter().any(at_main);
                let best = hits.iter().map(|h| h.score).fold(0.0, f32::max);
                let chord = chords.iter_mut().find(|c| c.0 == *stem);
                let known = |h: &&NoteHead| h.size < 1.0 && h.stem == Some(direction);
                let before = chord.as_ref().map_or(0, |c| c.1.iter().filter(known).count());
                // A small head also fits between two usual ones that touch each other.
                let clear = |h: &&NoteHead| h.size == 1.0 && filled(h) && h.score >= CLEAR && h.stem == Some(direction);
                let usual = chord.as_ref().map_or(0, |c| c.1.iter().filter(clear).count());
                if best < MIN_BEST || !at_end || hits.len() <= before || usual > hits.len() {
                    continue;
                }
                let tip = Some((stem.x, free));
                let notes = hits.iter().map(|h| NoteHead {
                    tip,
                    ..self.note(h, t, Some(direction))
                });
                let mut notes: Vec<NoteHead> = notes.collect();
                match chord {
                    Some(chord) => {
                        let apart =
                            |o: &NoteHead, h: &NoteHead| (o.x - h.x).abs() > 1.2 * s || (o.y - h.y).abs() > 0.9 * s;
                        chord.1.retain(|o| {
                            o.size == 1.0 && filled(o) && !taken(o.x, o.y) && notes.iter().all(|h| apart(o, h))
                        });
                        chord.1.append(&mut notes);
                    }
                    None => chords.push((*stem, notes)),
                }
            }
            // Without any clear large note in this voice, the blurred ones are small as well.
            let usual = |h: &NoteHead| h.size == 1.0 && filled(h) && h.stem == Some(direction);
            let all = || chords.iter().flat_map(|c| &c.1);
            if !all().any(|h| usual(h) && h.score >= CLEAR) {
                let blurred = chords.iter_mut().flat_map(|c| &mut c.1).filter(|h| usual(h));
                blurred.for_each(|h| h.size = t.size);
            }
            out.push(direction);
        }
        out
    }

    /// A head in the space beyond a ledger line ends there. One that stands on the line has its other half between the line and
    /// the staff.
    fn goes_on_beyond(&self, h: &NoteHead, line: f32) -> bool {
        const MIN_HALF: f32 = 0.68;
        const MAX_NEXT: f32 = 0.72;
        const MIN_OFF: f32 = 0.1;
        let (size, inward) = (h.size * self.s, h.step.signum() as f32);
        if !(MIN_OFF * size..0.5 * size).contains(&((line - h.view.1) * inward)) {
            return false;
        }
        let ink = |from: f32, to: f32| {
            let (a, b) = (line + inward * from * size, line + inward * to * size);
            let rows = a.min(b).round() as i32..a.max(b).round() as i32 + 1;
            let columns = (h.view.0 - 0.2 * size) as i32..(h.view.0 + 0.2 * size) as i32 + 1;
            self.staff.cover.mean_in(columns, rows)
        };
        ink(0.3, 0.5) >= MIN_HALF && ink(0.65, 0.7) <= MAX_NEXT
    }

    /// Small notes stand so close that signs touch their heads. A stem below the beam of other small notes has one, too.
    fn small_on_beam(&self, chords: &mut [Chord], direction: StemDirection) {
        const MIN_SCORE: f32 = 0.68;
        let s = self.s;
        let t = &self.cue;
        let small = |c: &Chord| !c.1.is_empty() && c.1.iter().all(|h| h.size < 0.9 && h.stem == Some(direction));
        let up = direction == StemDirection::Up;
        // Beside a voice of large notes they have more space.
        let reach = if up { 3.0 } else { 4.0 };
        let free = |m: &Stem| if up { m.top } else { m.bottom };
        let end = |m: &Stem| if up { m.bottom } else { m.top };
        let tips: Vec<Stem> = chords.iter().filter(|c| small(c)).map(|c| c.0).collect();
        for (stem, heads) in chords.iter_mut().filter(|c| c.1.is_empty()) {
            let near = |m: &&Stem| {
                (0.6 * s..reach * s).contains(&(m.x - stem.x).abs()) && (free(m) - free(stem)).abs() < 0.8 * s
            };
            if !tips
                .iter()
                .filter(near)
                .any(|m| self.is_beam_between(stem, m, direction))
            {
                continue;
            }
            let offset = 0.55 * t.width * t.size * s * self.staff.head_size;
            let x = stem.x + if up { -offset } else { offset };
            let hits = self.steps.clone().map(|k| self.match_step(t, k, x, up));
            let fits = |h: &Hit| {
                h.score >= MIN_SCORE
                    && (h.y - end(stem)).abs() < 0.8 * s
                    && self.white(h, t) <= 0.05
                    && self.has_ledgers(h, t)
            };
            if let Some(h) = hits.filter(fits).max_by(|a, b| a.score.total_cmp(&b.score)) {
                heads.push(NoteHead {
                    tip: Some((stem.x, free(stem))),
                    ..self.note(&h, t, Some(direction))
                });
            }
        }
    }

    /// Small heads on the stem of a usual one, for a voice that not all singers have: either such a head fits the small shape
    /// clearly better, or all chords of the staff have one that is narrower to the same degree.
    fn small_in_chords(&self, found: &mut [NoteHead]) {
        const MIN_SMALL: f32 = 0.88;
        const BETTER: f32 = 0.1;
        const MAX_SHARE: f32 = 0.8;
        /// Widths in staff spacings of heads that are only a little smaller
        const NARROW: f32 = 1.28;
        const USUAL: f32 = 1.35;
        const MIN_CLEAR: f32 = 0.84;
        const MIN_CHORDS: usize = 3;
        let usual = |h: &NoteHead| h.size == 1.0 && h.kind[0].value == HeadKind::Filled && h.tip.is_some();
        let mut chords: Vec<Vec<usize>> = Vec::new();
        for k in (0..found.len()).filter(|&k| usual(&found[k])) {
            let same = |c: &&mut Vec<usize>| found[c[0]].tip == found[k].tip && found[c[0]].stem == found[k].stem;
            match chords.iter_mut().find(same) {
                Some(c) => c.push(k),
                None => chords.push(vec![k]),
            }
        }
        chords.retain(|c| c.len() >= 2);
        let score = |k: usize, t: &Template| {
            let up = found[k].stem == Some(StemDirection::Up);
            let all = (-3..=3).map(|d| self.match_step(t, found[k].step, found[k].x + d as f32, up).score);
            all.fold(-1.0, f32::max)
        };
        let widths: Vec<Vec<f32>> = chords
            .iter()
            .map(|c| c.iter().map(|&k| self.width_of(&found[k]) / self.s).collect())
            .collect();
        let mut small: Vec<usize> = Vec::new();
        let mut narrow: Vec<usize> = Vec::new();
        for (chord, widths) in chords.iter().zip(&widths) {
            let widest = widths.iter().copied().fold(0.0, f32::max);
            for (&k, &w) in chord.iter().zip(widths) {
                let cue = score(k, &self.cue);
                if widest >= USUAL && w <= MAX_SHARE * widest && cue >= MIN_SMALL.max(score(k, &self.normal) + BETTER) {
                    small.push(k);
                }
            }
            let least = (0..chord.len()).min_by(|&a, &b| widths[a].total_cmp(&widths[b]));
            let clear = || chord.iter().all(|&k| score(k, &self.normal) >= MIN_CLEAR);
            narrow.extend(
                least
                    .filter(|&i| widths[i] <= NARROW && widest >= USUAL && clear())
                    .map(|i| chord[i]),
            );
        }
        if narrow.len() == chords.len() {
            // A few chords need those of other staves, see `small_as_elsewhere`.
            narrow.iter().for_each(|&k| found[k].small = true);
            if narrow.len() >= MIN_CHORDS {
                small.extend(narrow);
            }
        }
        for k in small {
            found[k].size = CUE_SIZE;
        }
    }

    /// Width of a black head along its tilted axis
    fn width_of(&self, h: &NoteHead) -> f32 {
        const TILT: (f32, f32) = (0.93, -0.37);
        const REACH: f32 = 1.5;
        let cover = &self.staff.cover;
        let dark = |x: f32, y: f32| {
            let inside = x >= 0.0 && y >= 0.0 && (x as usize) < cover.width() && (y as usize) < cover.height();
            inside && cover.at(x as usize, y as usize) >= 0.5
        };
        let ray = |y: f32, side: f32| {
            let steps = (0..(2.0 * REACH * self.s) as i32).map(|k| 0.5 * k as f32);
            let mut inside = steps.take_while(|r| dark(h.x + side * r * TILT.0, y + side * r * TILT.1));
            inside.by_ref().last().map_or(0.0, |r| r + 0.5)
        };
        let mut all: Vec<f32> = (-3..=3)
            .map(|d| ray(h.y + d as f32, -1.0) + ray(h.y + d as f32, 1.0))
            .collect();
        all.sort_by(f32::total_cmp);
        all[all.len() / 2]
    }

    /// Heads that could be large as well are only small beside others, or in a small voice with this direction of the stems.
    fn without_single_small(&self, found: &mut [NoteHead], voices: &[StemDirection]) {
        const VOICE: f32 = 8.0;
        const SHORT: f32 = 3.2;
        // Small voices have black heads, too. Without any, the half notes only have a thin rim.
        let black = |h: &NoteHead| h.kind[0].value == HeadKind::Filled;
        let any_black = found
            .iter()
            .any(|h| black(h) && h.size < 1.0 && !self.is_usual_size(h) && !self.known.on_sign((h.x, h.y)));
        let is_small = |h: &NoteHead| h.size < 1.0 && !self.is_usual_size(h) && (any_black || black(h));
        let small: Vec<(f32, f32)> = found.iter().filter(|h| is_small(h)).map(|h| (h.x, h.y)).collect();
        // The other notes of a small voice are further away, but their stems are just as short.
        let length = |h: &NoteHead| h.tip.map(|t| (t.1 - h.y) / self.s);
        let sure = found.iter().filter(|h| is_small(h));
        let stems: Vec<(f32, f32)> = sure.filter_map(|h| Some((h.x, length(h)?))).collect();
        let in_voice = |h: &NoteHead| {
            let same = |&(x, l): &(f32, f32), own: f32| {
                (h.x - x).abs() < VOICE * self.s && (l - own).abs() < 0.25 && l.abs().max(own.abs()) < SHORT
            };
            length(h).is_some_and(|own| stems.iter().any(|s| same(s, own)))
        };
        for h in found.iter_mut().filter(|h| h.size < 1.0) {
            let near = |&(x, y): &(f32, f32)| (h.x - x).abs() < 3.0 * self.s && (h.y - y).abs() < 1.5 * self.s;
            let small = small.iter().any(near) || in_voice(h);
            if !small && !h.stem.is_some_and(|d| voices.contains(&d)) {
                h.size = 1.0;
                // The hole can be around what fits a small head.
                if black(h) && !self.known.old && !self.coarse {
                    let t = &self.normal;
                    let hit = self.match_step(t, h.step, h.x, h.stem == Some(StemDirection::Up));
                    if hit.score >= MIN_SCORE {
                        h.kind = self.note(&hit, t, h.stem).kind;
                    }
                }
            }
        }
    }

    /// Heads that fit the usual shape nearly as well as the small one are only printed a little smaller.
    fn is_usual_size(&self, h: &NoteHead) -> bool {
        if h.kind[0].value != HeadKind::Filled {
            // Small notes have short stems.
            let long = h.tip.is_some_and(|t| (t.1 - h.y).abs() > SMALL_STEM * self.s);
            return self.known.old || long;
        }
        let up = h.stem == Some(StemDirection::Up);
        // See `small_instead`
        let tip = h.tip.map_or(h.y, |t| t.1);
        if !self.known.old && up && h.y - tip <= SMALL_STEM * self.s && self.ends_at(h.x, h.y, 1.35) {
            return false;
        }
        self.fits_usual_size(h)
    }

    fn fits_usual_size(&self, h: &NoteHead) -> bool {
        let max_loss = if self.known.old { 0.13 } else { 0.09 };
        let up = h.stem == Some(StemDirection::Up);
        let score = |t: &Template| {
            let all = (-3..=3).map(|d| self.match_step(t, h.step, h.x + d as f32, up).score);
            all.fold(-1.0, f32::max)
        };
        score(&self.normal) > score(&self.cue) - max_loss
    }

    /// Grace notes of old prints: small black ovals right before another note, with parts of a stem above them.
    fn small_with_broken_stem(&self, found: &[NoteHead], min_score: f32) -> Vec<NoteHead> {
        const MIN_ALONE: f32 = 0.8;
        const MIN_STEM: f32 = 0.4;
        const MIN_LENGTH: f32 = 2.0;
        const SMALLEST: f32 = 0.64;
        /// Distance to the main note. There can be a few other small notes between them.
        const REACH: std::ops::Range<f32> = 0.9..4.6;
        // Holes and lost edges make them even smaller than usual cue notes.
        let t = &Template::new(HEAD, SMALLEST, 22.0, self.s * self.staff.head_size);
        let s = self.s;
        let cover = &self.staff.cover;
        let offset = 0.55 * t.width * t.size * s * self.staff.head_size;
        // Share of the rows with a stroke, and its last row.
        let stem = |x: f32, y: f32| {
            let near = |d: i32| (x + offset + d as f32).max(0.0) as usize;
            let rows = (0.5 * s) as i32..(2.4 * s) as i32;
            let rows = rows
                .map(|d| y - d as f32)
                .filter(|&y| y >= 0.0 && cover.known(y as usize));
            let (mut n, mut dark, mut last) = (0, 0, y);
            for row in rows {
                n += 1;
                if (-2..=4).any(|d| near(d) < cover.width() && cover.at(near(d), row as usize) >= MIN_INK) {
                    dark += 1;
                    last = row;
                }
            }
            (dark as f32 / n.max(1) as f32, last)
        };
        let is_free = |x: f32, y: f32| {
            let beside = |h: &NoteHead| {
                let (width, height) = if h.size < 1.0 { (0.95, 1.0) } else { (1.3, 3.0) };
                (h.x - x).abs() < width * s && (h.y - y).abs() < height * s
            };
            let main = |h: &NoteHead| REACH.contains(&((h.x - x) / s)) && (h.y - y).abs() < 3.0 * s && h.size == 1.0;
            let bar = |b: &Barline| x > b.u0 - s && x < b.u1 + s;
            // Flags hang beside the stem of their note.
            let flag = |h: &NoteHead| {
                let along = |t: &(f32, f32)| (t.1.min(h.y) - 0.5 * s..t.1.max(h.y) + 0.5 * s).contains(&y);
                h.tip
                    .filter(|t| h.size == 1.0 && along(t))
                    .is_some_and(|t| (-0.4 * s..1.2 * s).contains(&(x - t.0)))
            };
            !found.iter().any(beside) && found.iter().any(main) && !found.iter().any(flag) && !self.bars.iter().any(bar)
        };
        let in_group = |x: f32, y: f32| {
            let near = |h: &NoteHead| h.size < 1.0 && (h.x - x).abs() < 2.0 * s && (h.y - y).abs() < 1.5 * s;
            found.iter().any(near)
        };
        let mut out = Vec::new();
        for step in self.steps.clone() {
            let center = self.staff.step_y(step);
            if center < 1.2 * s || center > cover.height() as f32 - 1.2 * s {
                continue;
            }
            let columns = self.first_x as i32..(cover.width() as f32 - s) as i32;
            let shift = (0.17 * s) as i32;
            let heights = (-shift..=shift).map(|dy| center + dy as f32);
            // Neighboring columns are measured together.
            const COLUMNS: usize = 8;
            let inside_at = |x: i32| -> Vec<[f32; COLUMNS]> {
                let cover = &self.staff.cover_solid;
                heights.clone().map(|y| cover.means(x, floor(y), &t.inside)).collect()
            };
            let mut insides = Vec::new();
            let places = columns
                .enumerate()
                .flat_map(|(i, x)| heights.clone().enumerate().map(move |(k, y)| (i, x, k, y)));
            for (i, x, k, y) in places {
                if i % COLUMNS == 0 && k == 0 {
                    insides = inside_at(x);
                }
                let (x, inside) = (x as f32, insides[k][i % COLUMNS]);
                if inside < min_score || !is_free(x, y) {
                    continue;
                }
                let sides = cover.mean(x, y, &t.left).max(cover.mean(x, y, &t.right));
                let corners = cover
                    .mean(x, y, &t.left_corners)
                    .max(cover.mean(x, y, &t.right_corners));
                let score = inside - 0.6 * sides - 0.35 * corners;
                let h = Hit { step, x, y, score };
                if score < MIN_ALONE && !in_group(x, y)
                    || score < min_score
                    || !self.has_ledgers(&h, t)
                    || self.white(&h, t) > MIN_HOLE
                {
                    continue;
                }
                let (share, tip) = stem(x, y);
                let page = self.staff.geometry.to_page(x, y);
                if share < MIN_STEM
                    || y - tip < MIN_LENGTH * s
                    || self.known.on_sign(page)
                    || self.known.dynamics.iter().any(|d| d.contains(page.0, page.1))
                {
                    continue;
                }
                let head = NoteHead {
                    tip: Some((x + offset, tip)),
                    ..self.note(&h, t, Some(StemDirection::Up))
                };
                self.merge(&mut out, head);
            }
        }
        out
    }

    /// A small black head in the middle between two others under one beam. Its own stem can be missing in old prints.
    fn small_between_others(&self, found: &[NoteHead]) -> Vec<NoteHead> {
        const SMALLEST: f32 = 0.64;
        const APART: std::ops::Range<f32> = 2.2..4.0;
        const MIN_BEAM: f32 = 0.9;
        const MIN_SCORE: f32 = 0.55;
        let (s, cover) = (self.s, &self.staff.cover);
        let t = &Template::new(HEAD, SMALLEST, 22.0, s * self.staff.head_size);
        let small = |h: &&NoteHead| h.size < 1.0 && h.stem == Some(StemDirection::Up);
        let has_beam = |a: (f32, f32), b: (f32, f32)| {
            let columns = (a.0 + 0.2 * s) as i32..(b.0 - 0.2 * s) as i32;
            let dark = |x: &i32| {
                let y = a.1 + (b.1 - a.1) * (*x as f32 - a.0) / (b.0 - a.0);
                let rows = (y - 0.2 * s).max(0.0) as usize..((y + 0.4 * s).max(0.0) as usize).min(cover.height());
                rows.into_iter().any(|y| cover.at(*x as usize, y) >= 0.5)
            };
            columns.clone().filter(dark).count() as f32 >= MIN_BEAM * columns.len().max(1) as f32
        };
        let mut out = Vec::new();
        for a in found.iter().filter(small) {
            for b in found.iter().filter(small) {
                let (Some(p), Some(q)) = (a.tip, b.tip) else { continue };
                let (x, y) = ((a.view.0 + b.view.0) / 2.0, (a.view.1 + b.view.1) / 2.0);
                let inside = |h: &NoteHead| {
                    let (d, e) = (h.view.0 - a.view.0, b.view.0 - h.view.0);
                    d.min(e) > 0.3 * s && (h.view.1 - y).abs() < 3.0 * s
                };
                if !APART.contains(&((q.0 - p.0) / s)) || found.iter().any(inside) || !has_beam(p, q) {
                    continue;
                }
                let steps = self
                    .steps
                    .clone()
                    .filter(|&k| (self.staff.step_y(k) - y).abs() <= 0.6 * s);
                let hits = steps.map(|k| self.match_step(t, k, x, true));
                let best = hits.max_by(|a, b| a.score.total_cmp(&b.score));
                let black = |h: &Hit| h.score >= MIN_SCORE && self.white(h, t) <= MIN_HOLE && self.has_ledgers(h, t);
                if let Some(hit) = best.filter(black) {
                    let x = hit.x + 0.55 * t.width * t.size * s * self.staff.head_size;
                    out.push(NoteHead {
                        tip: Some((x, p.1 + (q.1 - p.1) * (x - p.0) / (q.0 - p.0))),
                        ..self.note(&hit, t, Some(StemDirection::Up))
                    });
                }
            }
        }
        out
    }

    /// Stems of old prints have gaps. If the pieces beyond the end lead to a beam, the stem ends there.
    fn reach_beam(&self, head: &mut NoteHead) {
        const MAX_LENGTH: f32 = 8.5;
        const MAX_GAP: f32 = 1.2;
        const MIN_SHARE: f32 = 0.5;
        const BEAM: f32 = 0.3;
        let (Some((x, tip)), Some(direction)) = (head.tip, head.stem) else {
            return;
        };
        let (s, cover) = (self.s, &self.staff.cover);
        let sign = if direction == StemDirection::Up { -1.0 } else { 1.0 };
        let dark = |x: f32, y: f32| {
            let inside = x >= 0.0 && (x as usize) < cover.width();
            inside && cover.at(x as usize, y as usize) >= MIN_INK
        };
        let (mut seen, mut ink, mut gap, mut thick) = (0, 0, 0, 0);
        for d in 1..(MAX_LENGTH * s) as i32 {
            let y = tip + sign * d as f32;
            if y < 0.0 || y as usize >= cover.height() || (y - head.y).abs() > MAX_LENGTH * s {
                return;
            }
            // Behind the staff lines, a beam goes on, but nothing can be said about a stem.
            let beside = [-1.0, 1.0]
                .iter()
                .any(|side| (4..=12).all(|k| dark(x + side * k as f32 * s / 20.0, y)));
            if cover.known(y as usize) {
                seen += 1;
                let on_stem = (-2..=2).any(|k| dark(x + k as f32, y));
                ink += on_stem as i32;
                gap = if on_stem { 0 } else { gap + 1 };
                thick = if beside { thick + 1 } else { 0 };
            } else if beside && thick > 0 {
                thick += 1;
            }
            if gap as f32 > MAX_GAP * s {
                return;
            }
            if thick as f32 >= BEAM * s {
                if ink as f32 >= MIN_SHARE * seen as f32 {
                    head.tip = Some((x, y));
                }
                return;
            }
        }
    }

    fn follow_stroke(&self, head: &mut NoteHead, strokes: &[Stem]) {
        const MAX_GAP: f32 = 1.2;
        const MAX_LENGTH: f32 = 8.5;
        let (Some((x, end)), Some(direction)) = (head.tip, head.stem) else {
            return;
        };
        let s = self.s;
        let ends = strokes.iter().filter(|m| (m.x - x).abs() < 0.3 * s).filter_map(|m| {
            // Measured away from the head
            let (near, far) = match direction {
                StemDirection::Up => (end - m.bottom, head.y - m.top),
                StemDirection::Down => (m.top - end, m.bottom - head.y),
            };
            let longer = far > (end - head.y).abs() && far < MAX_LENGTH * s;
            (near < MAX_GAP * s && longer).then_some(if direction == StemDirection::Up {
                m.top
            } else {
                m.bottom
            })
        });
        if let Some(y) = ends.max_by(|a, b| (a - head.y).abs().total_cmp(&(b - head.y).abs())) {
            head.tip = Some((x, y));
        }
    }

    /// Whole notes with a stem: in old prints, those of the lower voice can be so short and thick that they are not found as
    /// strokes, and beside the heads of a chord they look like the sides of whole notes.
    fn halves_with_short_stem(&self, found: &mut [NoteHead]) {
        let all = found.to_vec();
        for h in found.iter_mut().filter(|h| h.stem.is_none() && h.size == 1.0) {
            let directions = [StemDirection::Down, StemDirection::Up];
            let Some((direction, tip)) = directions.into_iter().find_map(|d| {
                let sign = if d == StemDirection::Up { -1.0 } else { 1.0 };
                // The rims of the next one, or a stem that has its own head
                let other = |o: &NoteHead| {
                    let next = (o.x - h.x).abs() < 1.3 * self.s && (0.1..2.6).contains(&(sign * (o.y - h.y) / self.s));
                    next || o.tip.is_some_and(|t| {
                        let within = (o.y.min(t.1)..o.y.max(t.1)).contains(&(h.y + sign * self.s));
                        within && (t.0 - h.x).abs() < 1.3 * self.s
                    })
                };
                // The rim of a white head on the other side of the stroke
                let rim = |o: &NoteHead, (x, end): (f32, f32)| {
                    let along = (sign * (o.y - h.y) / self.s, sign * (o.y - end) / self.s);
                    o.kind[0].value != HeadKind::Filled && (o.x - x).abs() < self.s && along.0 > 0.1 && along.1 < 0.7
                };
                let tip = self
                    .short_stem((h.x, h.y), d, 0.6..1.35)
                    .filter(|&t| !all.iter().any(|o| other(o) || rim(o, t)));
                tip.map(|t| (d, t))
            }) else {
                continue;
            };
            (h.stem, h.tip) = (Some(direction), Some(tip));
            h.kind = vec![Candidate {
                value: HeadKind::Hollow,
                p: 1.0,
            }];
        }
    }

    /// Free end of the stroke that begins at the side of a hollow head and stands alone beyond it. `near`: distance from the
    /// center of the head in which it has to be visible.
    fn short_stem(
        &self,
        (x, y): (f32, f32),
        direction: StemDirection,
        near: std::ops::Range<f32>,
    ) -> Option<(f32, f32)> {
        const LONGEST: f32 = 4.0;
        /// Ink spreads most around the end of a short stem.
        const MAX_WIDTH: f32 = 0.65;
        const MIN_DARK: f32 = 0.85;
        const MAX_GAP: f32 = 0.35;
        let (s, cover) = (self.s, &self.staff.cover);
        let sign = if direction == StemDirection::Up { -1.0 } else { 1.0 };
        let row = |d: f32| {
            let y = (y + sign * d * s).max(0.0) as usize;
            (y < cover.height() && cover.known(y)).then_some(y)
        };
        let dark = |x: f32, y: usize| x >= 0.0 && (x as usize) < cover.width() && cover.at(x as usize, y) >= 0.5;
        // A narrow run of ink in this row
        let stroke = |x: f32, y: usize| {
            let reach = 1..=(MAX_WIDTH * s) as i32 + 1;
            let side = |k: f32| reach.clone().find(|&d| !dark(x + k * d as f32, y));
            let width = side(-1.0).zip(side(1.0)).map(|(a, b)| (a + b - 1) as f32);
            dark(x, y) && width.is_some_and(|w| w <= MAX_WIDTH * s)
        };
        let distances = |from: f32| (0..).map(move |i| from + i as f32 / s);
        let rows: Vec<usize> = distances(near.start)
            .take_while(|&d| d < near.end)
            .filter_map(row)
            .collect();
        if (rows.len() as f32) < 0.4 * s {
            return None;
        }
        let columns = (0..=(0.7 * s) as i32).map(|d| x - sign * (0.45 * s + d as f32));
        let share = |x: f32| rows.iter().filter(|&&y| stroke(x, y)).count() as f32 / rows.len() as f32;
        let best = columns.map(|x| (share(x), x)).max_by(|a, b| a.0.total_cmp(&b.0));
        let (_, x) = best.filter(|b| b.0 >= MIN_DARK)?;
        let (mut end, mut gap) = (y, 0.0);
        for d in distances(near.start).take_while(|&d| d < LONGEST) {
            let Some(y) = row(d) else { continue };
            if (-2..=2).any(|k| stroke(x + k as f32, y)) {
                (end, gap) = (y as f32, 0.0);
            } else {
                gap += 1.0;
            }
            if gap > MAX_GAP * s {
                break;
            }
        }
        Some((x, end))
    }

    /// Does the stem of the first head go on to the second one?
    fn is_joined(&self, h: &NoteHead, w: &NoteHead) -> bool {
        const MIN_INK: f32 = 0.5;
        let Some((x, _)) = h.tip else { return false };
        let (from, to) = (h.y.min(w.y) + 0.55 * self.s, h.y.max(w.y) - 0.55 * self.s);
        let cover = &self.staff.cover;
        let rows = (from as usize..to.max(from) as usize).filter(|&y| y < cover.height() && cover.known(y));
        let ink = |y: usize| {
            let columns = (x - 0.2 * self.s) as usize..=(x + 0.2 * self.s) as usize;
            columns
                .filter(|&x| x < cover.width())
                .map(|x| cover.at(x, y))
                .fold(0.0, f32::max)
        };
        let ink: Vec<f32> = rows.map(ink).collect();
        ink.len() < 4 || ink.iter().sum::<f32>() / ink.len() as f32 > MIN_INK
    }

    /// Whole notes on top of each other, whose sides look like a stem without a free end.
    fn whole_stack(&self, stem: &Stem, stems: &[Stem], wholes: &[NoteHead]) -> Option<Vec<NoteHead>> {
        const MIN_SCORE: f32 = 0.8;
        const MIN_WHITE: f32 = 0.6;
        const MAX_FREE: f32 = 1.0;
        if !self.known.old {
            return self.stack_at_whole(stem, stems, wholes);
        }
        let (s, t) = (self.s, &self.wide);
        let stack = |side: f32| {
            let x = stem.x + side * 0.55 * t.width * s * self.staff.head_size;
            let hits = self.steps.clone().filter_map(|step| {
                let y = self.staff.step_y(step);
                let along = x >= self.first_x && y > stem.top - s && y < stem.bottom + s;
                let h = along.then(|| self.match_step(t, step, x, side < 0.0))?;
                (h.score >= MIN_SCORE && self.white(&h, t) >= MIN_WHITE && self.has_ledgers(&h, t)).then_some(h)
            });
            let hits: Vec<Hit> = hits.collect();
            let apart = hits.windows(2).all(|w| w[1].step - w[0].step >= 2);
            let top = hits.iter().map(|h| h.y).fold(f32::MAX, f32::min);
            let bottom = hits.iter().map(|h| h.y).fold(f32::MIN, f32::max);
            let closed = top - stem.top <= MAX_FREE * s && stem.bottom - bottom <= MAX_FREE * s;
            // A real stem on either side of the heads
            let held = |m: &Stem| {
                let beside = ((m.x - x).abs() / s - 0.55 * t.width * self.staff.head_size).abs() < 0.35;
                let touches = m.top < bottom + 0.5 * s && m.bottom > top - 0.5 * s;
                beside && touches && (top - m.top > 1.5 * s || m.bottom - bottom > 1.5 * s)
            };
            (hits.len() > 1 && apart && closed && !stems.iter().any(held)).then_some(hits)
        };
        let hits = stack(-1.0).or_else(|| stack(1.0))?;
        Some(hits.iter().map(|h| self.note(h, &self.whole, None)).collect())
    }

    /// In a large chord of whole notes that touch each other, only the outer ones are free enough to be sure.
    fn stack_at_whole(&self, stem: &Stem, stems: &[Stem], wholes: &[NoteHead]) -> Option<Vec<NoteHead>> {
        const MIN_SCORE: f32 = 0.74;
        const MIN_WHITE: f32 = 0.3;
        let (s, t) = (self.s, &self.normal);
        let near = |w: &&NoteHead| {
            let beside = ((w.x - stem.x).abs() / s - 0.5 * self.staff.head_size).abs() < 0.25;
            beside && w.y > stem.top - 3.0 * s && w.y < stem.bottom + 3.0 * s
        };
        let whole = wholes.iter().find(near)?;
        let candidates = self.steps.clone().map(|step| {
            let y = self.staff.step_y(step);
            let along = y > stem.top - 1.5 * s && y < stem.bottom + 1.5 * s;
            let beside = stem.x + (whole.x - stem.x).signum() * 0.55 * s * self.staff.head_size;
            let at = |x: f32| self.match_step(t, step, x, true);
            let h = along.then(|| [at(whole.x), at(beside)])?;
            let h = if h[0].score >= h[1].score { h[0] } else { h[1] };
            (h.score >= MIN_SCORE && self.white(&h, t) >= MIN_WHITE && self.has_ledgers(&h, t)).then_some(h)
        });
        let hits = independent(&candidates.collect::<Vec<_>>());
        let top = hits.iter().map(|h| h.y).fold(f32::MAX, f32::min);
        let bottom = hits.iter().map(|h| h.y).fold(f32::MIN, f32::max);
        // The sides of the heads do not reach beyond them, as a stem would.
        let held = |m: &Stem| {
            let beside = (m.x - whole.x).abs() < 0.9 * s && m.top < bottom && m.bottom > top;
            beside && (top - m.top > 1.2 * s || m.bottom - bottom > 1.2 * s)
        };
        let stacked = hits.len() > 1 && !stems.iter().any(held);
        stacked.then(|| hits.iter().map(|h| self.note(h, &self.whole, None)).collect())
    }

    /// Whole notes on top of each other: the side of one looks like the stem of the other.
    fn without_rims(&self, found: &mut [NoteHead]) {
        let s = self.s;
        let hollow = |h: &NoteHead| h.kind[0].value == HeadKind::Hollow;
        let all = found.to_vec();
        let ends_inside = |h: &NoteHead| {
            let Some(tip) = h.tip.filter(|t| hollow(h) && (t.1 - h.y).abs() < 1.7 * s) else {
                return false;
            };
            let on = |o: &&NoteHead| {
                let other = o.step != h.step && (o.x - h.x).abs() < 0.6 * s;
                other && (o.y - tip.1).abs() < 0.7 * s && (o.y - h.y).abs() < 2.5 * s
            };
            all.iter()
                .filter(|o| !hollow(o) || o.tip != h.tip)
                .any(|o| on(&o) && o.kind[0].value != HeadKind::Filled)
        };
        found.iter_mut().filter(|h| ends_inside(h)).for_each(without_stem);
    }

    /// The heads of a chord whose stem is broken seem to have several stems, one after another.
    fn share_stems(&self, found: &mut [NoteHead], min_heads: usize) {
        let s = self.s;
        for direction in [StemDirection::Up, StemDirection::Down] {
            let mut own: Vec<usize> = (0..found.len())
                .filter(|&i| found[i].stem == Some(direction) && found[i].size >= 1.0)
                .collect();
            // From the free end on
            let sign = if direction == StemDirection::Up { 1.0 } else { -1.0 };
            own.sort_by(|&a, &b| (sign * found[a].y).total_cmp(&(sign * found[b].y)));
            let mut chords: Vec<Vec<usize>> = Vec::new();
            for i in own {
                let b = &found[i];
                let fits = |chord: &&mut Vec<usize>| {
                    let a = &found[chord[chord.len() - 1]];
                    let apart = (a.y - b.y).abs();
                    let close = apart < 2.7 * s || apart < 4.5 * s && self.is_joined(a, b);
                    a.kind[0].value == b.kind[0].value && (a.x - b.x).abs() < 0.3 * s && close
                };
                match chords.iter_mut().find(fits) {
                    Some(chord) => chord.push(i),
                    None => chords.push(vec![i]),
                }
            }
            for chord in chords.iter().filter(|c| c.len() >= min_heads) {
                // Whichever reaches further
                let ends = chord.iter().filter_map(|&i| found[i].tip);
                let end = ends.min_by(|a, b| (sign * a.1).total_cmp(&(sign * b.1)));
                chord.iter().for_each(|&i| found[i].tip = end);
            }
        }
    }

    /// The heads of a chord whose stem is broken at each of them: every part reaches the next head on the way to the end.
    fn join_parts_of_stems(&self, found: &mut [NoteHead]) {
        const REACH: f32 = 0.8;
        let s = self.s;
        for direction in [StemDirection::Up, StemDirection::Down] {
            let sign = if direction == StemDirection::Up { 1.0 } else { -1.0 };
            let mut own: Vec<usize> = (0..found.len())
                .filter(|&i| found[i].stem == Some(direction) && found[i].size == 1.0)
                .collect();
            // From the free end on
            own.sort_by(|&a, &b| (sign * found[a].y).total_cmp(&(sign * found[b].y)));
            for k in 1..own.len() {
                let head = &found[own[k]];
                let next = |&&i: &&usize| {
                    let other = &found[i];
                    let (Some(end), Some(tip)) = (other.tip, head.tip) else {
                        return false;
                    };
                    let same = other.kind[0].value == head.kind[0].value && (end.0 - tip.0).abs() < 0.2 * s;
                    let beyond = (0.8 * s..5.0 * s).contains(&(sign * (head.y - other.y)));
                    let reaches = sign * (tip.1 - other.y) <= REACH * s && sign * (tip.1 - end.1) > 0.1 * s;
                    // The stem may be pale between the two if it goes on beside the other head.
                    let passes = sign * (tip.1 - other.y) <= 0.0;
                    same && beyond && reaches && (passes || self.is_joined(head, other))
                };
                if let Some(&i) = own[..k].iter().rev().find(next) {
                    found[own[k]].tip = found[i].tip;
                }
            }
        }
    }

    /// Two slanted beams and the stems at both sides enclose a white area like the hole of a whole note.
    fn is_between_beams(&self, whole: &NoteHead, found: &[NoteHead]) -> bool {
        const BESIDE: std::ops::Range<f32> = 0.5..1.4;
        const MARGIN: f32 = 0.3;
        let (s, (x, y)) = (self.s, whole.view);
        let passes = |side: f32, direction: StemDirection| {
            found.iter().filter(|h| h.stem == Some(direction)).any(|h| {
                h.tip.is_some_and(|tip| {
                    let (top, bottom) = (tip.1.min(h.view.1), tip.1.max(h.view.1));
                    let beside = BESIDE.contains(&(side * (tip.0 - x) / s));
                    beside && top < y + MARGIN * s && bottom > y - MARGIN * s && (h.view.1 - y).abs() > s
                })
            })
        };
        let both = |direction: StemDirection| passes(-1.0, direction) && passes(1.0, direction);
        whole.stem.is_none() && (both(StemDirection::Up) || both(StemDirection::Down))
    }

    /// The dots of a chord are one below the other, like a short stem on the other side of its heads.
    fn without_dots_as_stems(&self, chords: &mut Vec<Chord>) {
        const SHORT: f32 = 2.2;
        const LONG: f32 = 3.0;
        let length = |c: &Chord| (c.0.bottom - c.0.top) / self.s;
        let of_other = |c: &Chord, all: &[Chord]| {
            let held = |h: &NoteHead| {
                let same = |o: &NoteHead| o.step == h.step && o.stem != h.stem && (o.x - h.x).abs() < 0.3 * self.s;
                all.iter().any(|o| length(o) > LONG && o.1.iter().any(same))
            };
            length(c) < SHORT && !c.1.is_empty() && c.1.iter().all(held)
        };
        let all = chords.clone();
        chords.retain(|c| !of_other(c, &all));
    }

    /// A flag at a stem down encloses white areas, and its outer side looks like the stem of another chord there. The end
    /// of a flag at a stem up can enclose one with the barline behind it.
    fn without_heads_in_flags(&self, chords: &mut [Chord]) {
        const MIN_BLACK: f32 = 0.85;
        /// From the stem to the outer side of its flag
        const BESIDE: std::ops::Range<f32> = 0.5..1.4;
        let s = self.s;
        // Stem, height of the head next to the flag, and end
        let flagged = |direction: StemDirection| -> Vec<(f32, f32, f32)> {
            let sign = if direction == StemDirection::Down { 1.0 } else { -1.0 };
            let black = |h: &NoteHead| {
                let own = h.stem == Some(direction) && h.size >= 1.0;
                own && h.kind[0].value == HeadKind::Filled && h.score >= MIN_BLACK
            };
            let own = chords
                .iter()
                .filter(|(_, heads)| !heads.is_empty() && heads.iter().all(black));
            own.map(|(stem, heads)| {
                let last = sign * heads.iter().map(|h| sign * h.y).fold(f32::MIN, f32::max);
                let end = if direction == StemDirection::Down {
                    stem.bottom
                } else {
                    stem.top
                };
                (stem.x, last, end)
            })
            .collect()
        };
        let (down, up) = (flagged(StemDirection::Down), flagged(StemDirection::Up));
        for (stem, heads) in chords.iter_mut() {
            let beside = |x: f32| BESIDE.contains(&((stem.x - x) / s));
            let inside = |h: &NoteHead| {
                let hollow = h.kind[0].value == HeadKind::Hollow;
                let flag = |&(x, last, end): &(f32, f32, f32)| {
                    // Where two flags begin, it is black, but the outer side of a flag does not go on beyond the head.
                    let short = stem.top > last - 0.6 * s;
                    let weak = hollow || h.score < MIN_BLACK || short;
                    weak && beside(x) && h.y > last + 0.8 * s && h.y < end + 0.3 * s
                };
                h.stem == Some(StemDirection::Up) && down.iter().any(flag)
            };
            let behind = |h: &NoteHead| {
                let short = stem.bottom - h.y < 2.2 * s || h.score < MIN_BLACK;
                let flag =
                    |&(x, first, end): &(f32, f32, f32)| beside(x) && stem.top > end && stem.bottom < first + 0.6 * s;
                let white = h.kind[0].value == HeadKind::Hollow && h.stem == Some(StemDirection::Down);
                white && short && up.iter().any(flag)
            };
            heads.retain(|h| !inside(h) && !behind(h));
        }
    }

    /// Between a black head and its dot, there is a white area. With the flag as its stem, it looks like a half note. Two notes
    /// so close to each other with the same direction would share their stem.
    fn without_whites_before_dots(&self, chords: &mut [Chord]) {
        const MIN_BLACK: f32 = 0.85;
        const APART: std::ops::Range<f32> = 0.4..1.1;
        let hollow = |h: &NoteHead| h.kind[0].value == HeadKind::Hollow;
        let black = |h: &&NoteHead| !hollow(h) && h.score >= MIN_BLACK && h.size == 1.0;
        let all: Vec<NoteHead> = chords.iter().flat_map(|c| c.1.iter().filter(black).cloned()).collect();
        let is_white = |h: &NoteHead| {
            let before = |o: &NoteHead| {
                let next = (o.step - h.step).abs() <= 1 && o.stem == h.stem && o.tip != h.tip;
                next && APART.contains(&((h.x - o.x) / self.s))
            };
            hollow(h) && all.iter().any(before)
        };
        for (_, heads) in chords.iter_mut() {
            heads.retain(|h| !is_white(h));
        }
    }

    /// The stem of a black head can touch a half note below or above it, which has its own stem in the other direction.
    fn divide_mixed_chords(&self, found: &mut [NoteHead]) {
        let hollow = |h: &NoteHead| h.kind[0].value == HeadKind::Hollow;
        let all = found.to_vec();
        for h in found.iter_mut().filter(|h| hollow(h) && h.tip.is_some()) {
            let near = |o: &&NoteHead, dy: f32| (o.x - h.x).abs() < 0.6 * self.s && (o.y - h.y).abs() < dy * self.s;
            // The black head is between the half note and the free end of the stem.
            let towards_tip = |o: &NoteHead| h.tip.is_some_and(|t| (h.y - o.y) * (o.y - t.1) > 0.0);
            let mixed = all
                .iter()
                .any(|o| !hollow(o) && o.tip == h.tip && near(&o, 1.7) && towards_tip(o));
            let own = all
                .iter()
                .find(|o| hollow(o) && o.tip.is_some() && o.stem != h.stem && near(o, 2.7));
            if let (true, Some(own)) = (mixed, own) {
                (h.stem, h.tip) = (own.stem, own.tip);
            }
        }
    }

    /// A whole note can touch the quarter of the other voice, so that its side seems to belong to the stem.
    fn whole_at_quarter(&self, stem: &Stem, heads: &[NoteHead]) -> Option<(NoteHead, NoteHead)> {
        let [only] = heads else { return None };
        let (direction, tip) = (only.stem?, only.tip?);
        let t = &self.normal;
        let wide = only.kind[0].value == HeadKind::Hollow && only.score >= 0.9;
        let up = direction == StemDirection::Up;
        let side = if up { -1.0 } else { 1.0 };
        let x = stem.x + side * 0.55 * self.s * self.staff.head_size;
        // The hole of a whole note is in the middle, so it fits the shape of whole notes.
        let whole = self.match_step(&self.wide, only.step, only.x, up);
        let black = self.match_step(t, only.step + if up { 2 } else { -2 }, x, up);
        let free = (black.y - tip.1).abs() >= 1.6 * self.s;
        let clear = black.score >= 0.9 && self.white(&black, t) <= 0.05 && self.has_ledgers(&black, t);
        (wide && whole.score >= 0.95 && self.white(&whole, &self.wide) >= 0.5 && free && clear).then(|| {
            let black = NoteHead {
                tip: only.tip,
                ..self.note(&black, t, Some(direction))
            };
            (self.note(&whole, &self.whole, None), black)
        })
    }

    /// The tip of a flag that reaches back to its own head is not the stem of a second voice.
    fn drop_flags_at_heads(&self, chords: &mut Vec<Chord>) {
        let s = self.s;
        let flag = |(stem, heads): &Chord| {
            let [head] = heads.as_slice() else { return false };
            let runs_on = match head.stem {
                Some(StemDirection::Up) => stem.bottom - head.y,
                Some(StemDirection::Down) => head.y - stem.top,
                None => return false,
            };
            let better = |o: &NoteHead| {
                o.stem.is_some()
                    && o.stem != head.stem
                    && o.step == head.step
                    && (o.x - head.x).abs() < 0.5 * s
                    && o.score > head.score
            };
            head.score < 0.88 && runs_on > 1.8 * s && chords.iter().any(|c| c.1.iter().any(better))
        };
        let flags: Vec<bool> = chords.iter().map(flag).collect();
        let mut flags = flags.into_iter();
        chords.retain(|_| !flags.next().unwrap_or(false));
        // The right ends of two heads and the flag below them form a stroke that begins at the upper one.
        let good = |h: &NoteHead| h.kind[0].value == HeadKind::Filled && h.score >= 0.85;
        let chord = |(_, heads): &&Chord| {
            heads.len() > 1 && heads.iter().all(|h| h.stem == Some(StemDirection::Down) && good(h))
        };
        let down: Vec<(f32, f32, f32)> = chords
            .iter()
            .filter(chord)
            .map(|(stem, heads)| {
                let top = heads.iter().map(|h| h.y).fold(f32::MAX, f32::min);
                (stem.x, top, stem.bottom)
            })
            .collect();
        chords.retain(|(stem, heads)| {
            let within = |&(x, top, bottom): &(f32, f32, f32)| {
                (0.5 * s..1.2 * s).contains(&(stem.x - x))
                    && stem.top > top - 1.2 * s
                    && stem.bottom <= bottom + 0.3 * s
            };
            let up = !heads.is_empty() && heads.iter().all(|h| h.stem == Some(StemDirection::Up));
            !up || !down.iter().any(within)
        });
    }

    /// Between the black head of one voice and the half note of the other one, there seems to be another black head.
    fn halves_below_black(&self, chords: &mut [Chord]) {
        const MIN_HALF: f32 = 0.9;
        const MIN_STEEP: f32 = 0.81;
        const MAX_BESIDE_STEEP: f32 = 0.8;
        /// Enough for a steep one with a clean hole, whose rim has gaps
        const MIN_TORN: f32 = 0.75;
        const MIN_CLEAN: f32 = 0.9;
        const MIN_WHITE: f32 = 0.6;
        let s = self.s;
        let black = |h: &NoteHead| h.kind[0].value == HeadKind::Filled;
        let mut changes = Vec::new();
        for (k, (stem, heads)) in chords.iter().enumerate() {
            let [head] = heads.as_slice() else { continue };
            let Some(direction) = head
                .stem
                .filter(|_| black(head) && head.size >= 1.0 && head.score < MIN_HALF)
            else {
                continue;
            };
            let up = direction == StemDirection::Up;
            let beyond = if up { 1 } else { -1 };
            let other = |o: &NoteHead| {
                let near = o.step == head.step - beyond && (o.x - head.x).abs() < 0.5 * s;
                near && black(o) && o.stem.is_some() && o.stem != head.stem && o.score > head.score
            };
            if !chords.iter().any(|c| c.1.iter().any(other)) {
                continue;
            }
            let half = |t: &Template| {
                let x = stem.x - beyond as f32 * 0.55 * t.width * s * self.staff.head_size;
                self.match_step(t, head.step + beyond, x, up)
            };
            // Steep ones match less well, but so does what is left of the black head.
            let (normal, steep) = (half(&self.normal), half(&self.steep));
            let torn = !self.known.old && !self.coarse && self.white(&steep, &self.steep) >= MIN_CLEAN;
            let min_steep = if torn { MIN_TORN } else { MIN_STEEP };
            let is_steep = normal.score < MIN_HALF && steep.score >= min_steep && head.score < MAX_BESIDE_STEEP;
            let (t, half) = if is_steep {
                (&self.steep, steep)
            } else {
                (&self.normal, normal)
            };
            if half.score >= if is_steep { min_steep } else { MIN_HALF }
                && self.white(&half, t) >= MIN_WHITE
                && self.has_ledgers(&half, t)
            {
                let half = NoteHead {
                    tip: head.tip,
                    ..self.note(&half, t, Some(direction))
                };
                changes.push((k, half));
            }
        }
        for (k, half) in changes {
            chords[k].1 = vec![half];
        }
    }

    /// A black head can touch the stem of a half note in the other voice, which then seems to belong to it. If the
    /// black head has a stem of its own, the other stem is that of the half note.
    fn halves_of_other_voice(&self, chords: &mut [Chord]) {
        const MIN_HALF: f32 = 0.88;
        const MIN_WHITE: f32 = 0.45;
        const MIN_BEYOND: f32 = 0.45;
        const MIN_PALE: f32 = 0.7;
        const MIN_CLEAN: f32 = 0.7;
        let s = self.s;
        let black = |h: &NoteHead| h.kind[0].value == HeadKind::Filled;
        let near = |a: &NoteHead, b: &NoteHead| a.step == b.step && (a.x - b.x).abs() < 0.5 * s;
        let t = &self.normal;
        let mut changes = Vec::new();
        for (k, (stem, heads)) in chords.iter().enumerate() {
            let [head] = heads.as_slice() else { continue };
            let Some(direction) = head.stem.filter(|_| black(head) && head.size >= 1.0) else {
                continue;
            };
            // The other stroke can run on beyond the black head, as the edge of a half note or of a flag.
            let runs_on = |m: &Stem| {
                let end = match direction {
                    StemDirection::Up => head.y - m.top,
                    StemDirection::Down => m.bottom - head.y,
                };
                end > 1.4 * s
            };
            let other = |(_, o): &&Chord| o.iter().any(|o| o.stem != head.stem && black(o) && near(o, head));
            let others: Vec<&Chord> = chords.iter().filter(other).collect();
            if others.is_empty() {
                continue;
            }
            let runs_on = others.iter().any(|c| runs_on(&c.0));
            let up = direction == StemDirection::Up;
            let side = if up { -1.0 } else { 1.0 };
            let x = stem.x + side * 0.55 * s * self.staff.head_size;
            let free = if up { stem.top } else { stem.bottom };
            // The half note lies between the black head and the free end.
            let beyond = |&step: &i32| {
                let y = self.staff.step_y(step);
                let inside = y > stem.top - 0.5 * s && y < stem.bottom + 0.5 * s && (y - free).abs() >= 1.6 * s;
                inside && (y - head.y) * (free - head.y) > 0.0 && (step - head.step).abs() >= 2
            };
            let hits = self
                .steps
                .clone()
                .filter(beyond)
                .map(|step| self.match_step(t, step, x, up));
            // A stem that only begins below the black head proves a paler half note right there.
            let end = if up { stem.bottom } else { stem.top };
            let begins_beyond = !self.known.old && !self.coarse && (end - head.y) * side >= MIN_BEYOND * s;
            let half = |h: &Hit| {
                let pale = begins_beyond && (h.step - head.step).abs() == 2 && self.white(h, t) >= MIN_CLEAN;
                let min_score = if pale { MIN_PALE } else { MIN_HALF };
                h.score >= min_score && self.white(h, t) >= MIN_WHITE && self.has_ledgers(h, t)
            };
            let halves: Vec<NoteHead> = hits
                .filter(half)
                .map(|h| NoteHead {
                    tip: head.tip,
                    ..self.note(&h, t, Some(direction))
                })
                .collect();
            // The loop of a flag is a little further away than the next head of a chord.
            let flag = matches!(halves.as_slice(), [h] if runs_on && (h.step - head.step).abs() == 3);
            if !halves.is_empty() && !flag {
                changes.push((k, halves));
            }
        }
        for (k, halves) in changes {
            chords[k].1 = halves;
        }
    }

    /// The x at the end of the stem of a spoken note.
    fn cross_on(&self, stem: &Stem) -> Option<NoteHead> {
        /// Half the size of the x in staff spacings.
        const ARM: (f32, f32) = (0.42, 0.45);
        const MIN_LENGTH: f32 = 2.0;
        const MIN_CONTRAST: f32 = 0.25;
        const MIN_CIRCLE: f32 = 0.27;
        /// So close to the staff, those of claps are often written without ledger lines.
        const FREE: i32 = 8;
        const MIN_FREE: f32 = 0.55;
        let s = self.s;
        if stem.bottom - stem.top < MIN_LENGTH * s {
            return None;
        }
        let cover = &self.staff.cover;
        // Mean coverage at points given in units of the arms; rows at line height say nothing.
        let mean = |x: f32, y: f32, points: &[(f32, f32)]| {
            let at = |&(dx, dy): &(f32, f32)| {
                let (x, y) = (x + dx * ARM.0 * s, y + dy * ARM.1 * s);
                let inside = x >= 0.0 && y >= 0.0 && (x as usize) < cover.width() && (y as usize) < cover.height();
                (inside && cover.known(y as usize)).then(|| cover.at(x as usize, y as usize))
            };
            let values: Vec<f32> = points.iter().filter_map(at).collect();
            (!values.is_empty()).then(|| values.iter().sum::<f32>() / values.len() as f32)
        };
        let along = |dx: f32, dy: f32| [0.3, 0.4, 0.5, 0.6, 0.7, 0.8].map(|k| (k * dx, k * dy));
        let arms = [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)].map(|(dx, dy)| along(dx, dy));
        let gaps = [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)]
            .map(|(dx, dy)| [0.5, 0.6, 0.7, 0.8].map(|k| (k * dx, k * dy)));
        let quality = |x: f32, y: f32| {
            let arms = arms.iter().filter_map(|a| mean(x, y, a));
            let gaps = gaps.iter().filter_map(|g| mean(x, y, g));
            arms.fold(1.0, f32::min) - gaps.fold(0.0, f32::max)
        };
        let mut best: Option<(Hit, StemDirection)> = None;
        for direction in [StemDirection::Up, StemDirection::Down] {
            let (end, side) = match direction {
                StemDirection::Up => (stem.bottom, -1.0),
                StemDirection::Down => (stem.top, 1.0),
            };
            let near = self.steps.clone().filter(|&k| (self.staff.step_y(k) - end).abs() < s);
            for step in near {
                for dx in (0.2 * s) as i32..=(0.6 * s) as i32 {
                    for dy in -2..=2 {
                        let (x, y) = (stem.x + side * dx as f32, self.staff.step_y(step) + dy as f32);
                        let score = quality(x, y);
                        if score >= MIN_CONTRAST && best.as_ref().is_none_or(|(b, _)| score > b.score) {
                            best = Some((Hit { step, x, y, score }, direction));
                        }
                    }
                }
            }
        }
        let free = |h: &Hit| h.step.abs() <= FREE && h.score >= MIN_FREE;
        let placed = |h: &Hit| free(h) || self.has_ledgers(h, &self.normal);
        let (hit, direction) = best.filter(|(h, _)| h.x >= self.first_x && placed(h))?;
        let tip = if direction == StemDirection::Up {
            stem.top
        } else {
            stem.bottom
        };
        // A circle around the x stands for a half note. It shows best halfway between two arms.
        let ring = |(dx, dy): (f32, f32)| {
            let darkest = |k: f32| {
                let radii = [1.0f32, 1.1, 1.2, 1.3, 1.4, 1.5].iter();
                let values = radii.filter_map(|r| mean(hit.x, hit.y, &[(r * dx + k * dy, r * dy + k * dx)]));
                values.max_by(f32::total_cmp)
            };
            let seen: Vec<f32> = [-0.3, 0.0, 0.3].into_iter().filter_map(darkest).collect();
            (seen.len() == 3).then(|| seen.into_iter().fold(1.0, f32::min))
        };
        let sides = [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)].into_iter();
        let ring: Vec<f32> = sides.filter_map(ring).collect();
        let circled = !ring.is_empty() && ring.iter().all(|&v| v >= MIN_CIRCLE);
        Some(NoteHead {
            kind: vec![Candidate {
                value: if circled { HeadKind::Hollow } else { HeadKind::Filled },
                p: 1.0,
            }],
            cross: true,
            tip: Some((stem.x, tip)),
            score: (hit.score + 0.4).min(1.0),
            ..self.note(&hit, &self.normal, Some(direction))
        })
    }

    /// Two voices a second apart: the upper head left of the stem that goes up, the lower one right of the stem that
    /// goes down. Both stems look like a single stroke with the heads in the middle.
    /// A black head at the left with its stem up, and half notes at the right with their stem down, on one long stroke.
    fn black_and_hollow(&self, stem: &Stem) -> Vec<NoteHead> {
        const MIN_FREE: f32 = 2.2;
        /// Below the last head
        const MIN_BELOW: f32 = 1.5;
        const MIN_BLACK: f32 = 0.88;
        const MIN_HALF: f32 = 0.68;
        const MIN_WHITE: f32 = 0.6;
        /// A clear half note shows that there are two voices. Then the others can be more blurred.
        const CLEAR: (f32, f32) = (0.94, 0.7);
        const MIN_BLURRED: (f32, f32) = (0.8, 0.65);
        /// Further down at the end of the stem
        const MIN_LAST: (f32, f32) = (0.86, 0.7);
        let s = self.s;
        let offset = |t: &Template| 0.55 * t.width * s * self.staff.head_size;
        if stem.x - offset(&self.normal) < self.first_x {
            return Vec::new();
        }
        let t = &self.wide;
        let right = |step: i32| self.match_step(t, step, stem.x + offset(t), false);
        let is_free = |step: i32, below: f32| {
            let y = self.staff.step_y(step);
            y - stem.top >= MIN_FREE * s && stem.bottom - y >= below * s
        };
        let is_clear = |step: i32| {
            let h = is_free(step, MIN_BELOW).then(|| right(step));
            h.is_some_and(|h| h.score >= CLEAR.0 && self.white(&h, t) >= CLEAR.1 && self.has_ledgers(&h, t))
        };
        let (min_black, min_half) = match self.steps.clone().any(is_clear) {
            true => MIN_BLURRED,
            false => (MIN_BLACK, MIN_HALF),
        };
        let left = self.steps.clone().filter_map(|step| {
            let h = is_free(step, MIN_FREE)
                .then(|| self.match_step(&self.normal, step, stem.x - offset(&self.normal), true))?;
            (h.score >= min_black && self.white(&h, &self.normal) <= MIN_HOLE && self.has_ledgers(&h, &self.normal))
                .then_some(h)
        });
        let Some(black) = left.max_by(|a, b| a.score.total_cmp(&b.score)) else {
            return Vec::new();
        };
        let halves = self.steps.clone().filter_map(|step| {
            let near = (black.step - 3..=black.step).contains(&step);
            let last = step < black.step - 3 && is_free(step, MIN_BELOW);
            let (min, white) = if near { (min_half, MIN_WHITE) } else { MIN_LAST };
            let h = (near || last).then(|| right(step))?;
            (h.score >= min && self.white(&h, t) >= white && self.has_ledgers(&h, t)).then_some(h)
        });
        let halves: Vec<Hit> = halves.collect();
        if halves.iter().all(|h| h.step < black.step - 3) {
            return Vec::new();
        }
        let note = |h: &Hit, t: &Template, direction: StemDirection, tip: f32| NoteHead {
            tip: Some((stem.x, tip)),
            ..self.note(h, t, Some(direction))
        };
        let mut out = vec![note(&black, &self.normal, StemDirection::Up, stem.top)];
        out.extend(halves.iter().map(|h| note(h, t, StemDirection::Down, stem.bottom)));
        out
    }

    /// Heads of cue notes that touch something: their own sign on the left, or a note of the main voice below the last
    /// head of a chord. Only on a staff that has others without any doubt.
    fn small_beside_ink(&self, chords: &mut [Chord]) {
        const MIN_CERTAIN: f32 = 0.9;
        const MIN_TOUCHED: f32 = 0.75;
        const MIN_REST: f32 = 1.6;
        let (s, t) = (self.s, &self.cue);
        let certain = |h: &NoteHead| h.size < 1.0 && h.score >= MIN_CERTAIN;
        if self.staff.written || chords.iter().filter(|c| c.1.iter().any(certain)).count() < 2 {
            return;
        }
        let mut signs = None;
        // Without a head at the end of the stem, others are only a part of the chord.
        let incomplete = |c: &&mut Chord| c.1.iter().all(|h| h.size < 1.0 && c.0.bottom - h.y > s);
        for (stem, heads) in chords.iter_mut().filter(incomplete) {
            let x0 = stem.x - 0.55 * t.width * t.size * s * self.staff.head_size;
            if x0 < self.first_x || stem.bottom - stem.top < MIN_REST * s {
                continue;
            }
            let black = |h: &Hit| self.white(h, t) <= MIN_HOLE && self.has_ledgers(h, t);
            let steps = self.steps.clone().filter(|&k| {
                let y = self.staff.step_y(k);
                y - stem.top >= MIN_REST * s && y <= stem.bottom + 0.6 * s
            });
            let at_end = |y: f32| (y - stem.bottom).abs() <= 0.6 * s;
            let hits: Vec<Hit> = steps
                .clone()
                .map(|k| self.match_step(t, k, x0, true))
                .filter(black)
                .collect();
            let last = hits.iter().filter(|h| at_end(h.y) && h.score >= MIN_TOUCHED);
            let last = last.max_by(|a, b| a.score.total_cmp(&b.score));
            let first = hits
                .iter()
                .filter(|h| last.is_some_and(|l| h.step >= l.step + 2) && h.score >= MIN_CERTAIN);
            let mut found: Vec<Hit> = first.copied().collect();
            if !found.is_empty() {
                found.extend(last);
            } else if heads.is_empty() {
                let signs = signs.get_or_insert_with(small_signs);
                let beside_sign = |&step: &i32| {
                    let columns = (x0 - 1.5 * s) as i32..(x0 - 0.7 * s) as i32;
                    KINDS
                        .iter()
                        .any(|&k| best_sign(self.staff, signs, k, step, CERTAIN, columns.clone()).is_some())
                };
                let near = steps.filter(|&k| at_end(self.staff.step_y(k))).filter(beside_sign);
                let own = near
                    .map(|k| self.match_beside_sign(t, k, x0))
                    .filter(|h| h.score >= MIN_CUE && black(h));
                found.extend(own.max_by(|a, b| a.score.total_cmp(&b.score)));
            }
            if !found.is_empty() {
                let note = |h: &Hit| NoteHead {
                    tip: Some((stem.x, stem.top)),
                    ..self.note(h, t, Some(StemDirection::Up))
                };
                *heads = found.iter().map(note).collect();
            }
        }
    }

    /// Like `match_step`, without a look at the left side.
    fn match_beside_sign(&self, t: &Template, step: i32, x: f32) -> Hit {
        let (jx, jy) = ((0.18 * self.s) as i32, (0.12 * self.s) as i32);
        let y = self.staff.step_y(step);
        let places = (-jy..=jy).flat_map(|dy| (-jx..=jx).map(move |dx| (dx, dy)));
        let hits = places.map(|(dx, dy)| {
            let (x, y) = (x + dx as f32, y + dy as f32);
            let score = self.staff.cover_solid.mean(x, y, &t.inside) - 0.004 * (dx.abs() + dy.abs()) as f32;
            Hit { step, x, y, score }
        });
        let best = hits.max_by(|a, b| a.score.total_cmp(&b.score));
        best.unwrap_or(Hit { step, x, y, score: 0.0 })
    }

    /// The stem of a small note of the other voice ends at the head of the main voice right below it, which seems to be on
    /// both stems.
    fn small_above_shared(&self, chords: &mut [Chord]) {
        const MIN_SCORE: f32 = 0.77;
        const MAX_WHITE: f32 = 0.1;
        /// Between the small head and the free end of the stem
        const FREE: std::ops::Range<f32> = 1.4..3.4;
        let (s, t) = (self.s, &self.cue);
        let black = |h: &NoteHead| h.kind[0].value == HeadKind::Filled && h.size == 1.0;
        let down: Vec<(i32, f32)> = chords
            .iter()
            .filter_map(|c| match c.1.as_slice() {
                [h] if black(h) && h.stem == Some(StemDirection::Down) => Some((h.step, h.view.0)),
                _ => None,
            })
            .collect();
        for (stem, heads) in chords.iter_mut() {
            let [h] = heads.as_slice() else { continue };
            let shared = |d: &(i32, f32)| d.0 == h.step && (d.1 - h.view.0).abs() < 0.3 * s;
            if !black(h) || h.stem != Some(StemDirection::Up) || !down.iter().any(shared) {
                continue;
            }
            let x = stem.x - 0.55 * t.size * s * self.staff.head_size;
            let hits = (h.step + 2..=h.step + 4).map(|step| self.match_step(t, step, x, true));
            let clear = |o: &Hit| {
                o.score >= MIN_SCORE
                    && self.white(o, t) <= MAX_WHITE
                    && self.has_ledgers(o, t)
                    && FREE.contains(&((o.y - stem.top) / s))
            };
            if let Some(hit) = hits.filter(clear).max_by(|a, b| a.score.total_cmp(&b.score)) {
                *heads = vec![NoteHead {
                    tip: h.tip,
                    ..self.note(&hit, t, Some(StemDirection::Up))
                }];
            }
        }
    }

    /// The black head that belongs to another stem hides that this one has hollow heads.
    fn halves_beside_black(&self, chords: &mut [Chord]) {
        const MIN_HALF: f32 = 0.8;
        let black = |h: &NoteHead| h.kind[0].value == HeadKind::Filled;
        let mut changes = Vec::new();
        for (k, (stem, heads)) in chords.iter().enumerate() {
            let [head] = heads.as_slice() else { continue };
            let Some((direction, tip)) = head.stem.zip(head.tip).filter(|_| black(head)) else {
                continue;
            };
            let other = |o: &NoteHead| {
                let near = o.step == head.step && (o.x - head.x).abs() < 0.3 * self.s;
                near && black(o) && o.stem.is_some_and(|d| d != direction) && o.score >= head.score - 0.05
            };
            if !chords.iter().any(|c| c.1.iter().any(other)) {
                continue;
            }
            for t in [&self.normal, &self.steep] {
                let hits = self.chord(stem, direction, t);
                let good = |h: &Hit| h.score >= MIN_HALF && self.white(h, t) >= 0.3 && h.step != head.step;
                if hits.len() > 1 && hits.iter().all(good) {
                    let note = |h: &Hit| NoteHead {
                        tip: Some(tip),
                        ..self.note(h, t, Some(direction))
                    };
                    changes.push((k, hits.iter().map(note).collect::<Vec<_>>()));
                    break;
                }
            }
        }
        for (k, halves) in changes {
            chords[k].1 = halves;
        }
    }

    /// The stem of a chord goes on to a lower head that touches a note of the other voice on its left.
    fn lowest_beside_second(&self, chords: &mut [Chord]) {
        const MIN_INSIDE: f32 = 0.9;
        const MAX_CORNERS: f32 = 0.3;
        let (s, t) = (self.s, &self.normal);
        let black = |h: &NoteHead| h.kind[0].value == HeadKind::Filled && h.size == 1.0;
        let lower: Vec<NoteHead> = chords
            .iter()
            .flat_map(|c| &c.1)
            .filter(|h| h.stem == Some(StemDirection::Down) && black(h))
            .cloned()
            .collect();
        for (stem, heads) in chords.iter_mut() {
            let up = !heads.is_empty() && heads.iter().all(|h| h.stem == Some(StemDirection::Up) && black(h));
            let last = heads.iter().map(|h| h.y).fold(f32::MIN, f32::max);
            if !up || stem.bottom - last < 0.8 * s {
                continue;
            }
            let x0 = stem.x - 0.55 * s * self.staff.head_size;
            let beside = |h: &&NoteHead| (0.9 * s..1.7 * s).contains(&(x0 - h.x)) && h.y > last + 0.8 * s;
            let Some(step) = lower.iter().filter(beside).map(|h| h.step + 1).max() else {
                continue;
            };
            if (self.staff.step_y(step) - stem.bottom).abs() > 0.6 * s {
                continue;
            }
            // The lower voice can have both.
            let known = |h: &NoteHead| h.step == step && (h.x - x0).abs() < 0.5 * s;
            if lower.iter().any(known) {
                continue;
            }
            let reach = (0.18 * s) as i32;
            let shifts = (-reach..=reach).flat_map(|dy| (-reach..=reach).map(move |dx| (dx as f32, dy as f32)));
            let inside = |x: f32, y: f32| self.staff.cover_solid.mean(x, y, &t.inside);
            let places = shifts.map(|(dx, dy)| (x0 + dx, self.staff.step_y(step) + dy));
            let Some((x, y)) = places.max_by(|a, b| inside(a.0, a.1).total_cmp(&inside(b.0, b.1))) else {
                continue;
            };
            let corners = self.staff.cover.mean(x, y, &t.left_corners);
            let score = inside(x, y);
            let h = Hit { step, x, y, score };
            if score >= MIN_INSIDE && corners <= MAX_CORNERS && self.white(&h, t) <= MIN_HOLE && self.has_ledgers(&h, t)
            {
                let tip = heads[0].tip;
                heads.push(NoteHead {
                    tip,
                    ..self.note(&h, t, Some(StemDirection::Up))
                });
            }
        }
    }

    /// One stroke for two voices: a black head on the left with its stem up, and to the right a chord with its stem
    /// down that begins one step below.
    fn chord_below_voice(&self, stem: &Stem) -> Vec<NoteHead> {
        const MIN_BLACK: f32 = 0.85;
        const MIN_FREE: f32 = 2.2;
        let (s, t) = (self.s, &self.normal);
        let offset = 0.55 * s * self.staff.head_size;
        if stem.bottom - stem.top < (2.0 * MIN_FREE + 1.0) * s || stem.x - offset < self.first_x {
            return Vec::new();
        }
        let good = |h: &Hit| h.score >= MIN_BLACK && self.white(h, t) <= 0.05 && self.has_ledgers(h, t);
        let hits = |x: f32, left: bool| -> Vec<Hit> {
            let steps = self.steps.clone().filter(|&k| {
                let y = self.staff.step_y(k);
                y - stem.top >= MIN_FREE * s && y < stem.bottom + 0.5 * s
            });
            let all: Vec<Option<Hit>> = steps
                .map(|k| Some(self.match_step(t, k, x, left)).filter(good))
                .collect();
            independent(&all)
        };
        let (upper, lower) = (hits(stem.x - offset, true), hits(stem.x + offset, false));
        let [upper] = upper.as_slice() else {
            return Vec::new();
        };
        let highest = lower.iter().map(|h| h.step).max();
        let lowest = lower.iter().map(|h| h.y).fold(f32::MIN, f32::max);
        if highest != Some(upper.step - 1) || lower.len() < 2 || stem.bottom - lowest < 1.4 * s {
            return Vec::new();
        }
        let note = |h: &Hit, direction: StemDirection, tip: f32| NoteHead {
            tip: Some((stem.x, tip)),
            ..self.note(h, t, Some(direction))
        };
        let mut out = vec![note(upper, StemDirection::Up, stem.top)];
        out.extend(lower.iter().map(|h| note(h, StemDirection::Down, stem.bottom)));
        out
    }

    fn second_between_voices(&self, stem: &Stem) -> Option<Vec<NoteHead>> {
        const MIN_MORE: f32 = 0.85;
        const MIN_FREE: f32 = 2.2;
        let (s, t) = (self.s, &self.normal);
        let offset = 0.55 * s * self.staff.head_size;
        if stem.bottom - stem.top < (2.0 * MIN_FREE + 0.5) * s || stem.x - offset < self.first_x {
            return None;
        }
        let good = |h: &Hit| h.score >= MIN_SCORE && self.has_ledgers(h, t);
        let places = self.steps.clone().flat_map(|step| [(step, step - 1), (step, step)]);
        let pairs = places.filter_map(|(step, below)| {
            let (upper, lower) = (self.staff.step_y(step), self.staff.step_y(below));
            if upper - stem.top < MIN_FREE * s || stem.bottom - lower < MIN_FREE * s {
                return None;
            }
            let left = Some(self.match_step(t, step, stem.x - offset, true)).filter(good)?;
            // The stroke of a natural next to it can be that stem.
            if self.white(&left, t) > MIN_HOLE && self.inside_sign(left.x, left.y, &[]) {
                return None;
            }
            let right = Some(self.match_step(t, below, stem.x + offset, false)).filter(good)?;
            // Two voices only need two heads on the same step if one is black and the other one hollow.
            let differ = (self.white(&left, t) - self.white(&right, t)).abs() >= 0.45;
            if step == below && !(differ && left.score.min(right.score) >= 0.85) {
                return None;
            }
            // A chord has heads on further steps, and a beam or slur is wider than two heads.
            let alone = |x: f32, far_left: bool, step: i32| self.match_step(t, step, x, far_left).score < MIN_SCORE;
            if step == below {
                let sides = [(stem.x - offset, true), (stem.x + offset, false)];
                let other = |d: i32| sides.iter().all(|&(x, left)| alone(x, left, step + d));
                let mut others = (2..=9).flat_map(|d| [d, -d]);
                if !others.all(other) {
                    return None;
                }
            }
            // The lowest head of a chord in octaves is far away, at the end of the stem.
            let ends = (step - 9..step - 3).filter(|&k| (self.staff.step_y(k) - stem.bottom).abs() < 0.8 * s);
            let mut ends = ends.map(|k| self.match_step(t, k, stem.x - offset, true));
            let free = !ends.any(|h| good(&h));
            let single = free && alone(stem.x - offset, true, step + 2) && alone(stem.x + offset, false, below - 2);
            single.then_some((left, right))
        });
        let (left, right) = pairs.max_by(|a, b| (a.0.score + a.1.score).total_cmp(&(b.0.score + b.1.score)))?;
        let note = |h: &Hit, direction: StemDirection, tip: f32| NoteHead {
            tip: Some((stem.x, tip)),
            ..self.note(h, t, Some(direction))
        };
        let mut out = vec![
            note(&left, StemDirection::Up, stem.top),
            note(&right, StemDirection::Down, stem.bottom),
        ];
        // The chords go on away from each other.
        let black = |h: &Hit| self.white(h, t) <= MIN_HOLE || self.is_dull(h, self.white(h, t));
        if !self.known.old && !self.coarse && black(&left) && black(&right) {
            let more = |h: &Hit| h.score >= MIN_MORE && black(h) && self.has_ledgers(h, t);
            let above = (left.step + 2..=left.step + 8).map(|k| self.match_step(t, k, stem.x - offset, true));
            let above: Vec<Option<Hit>> = above
                .map(|h| Some(h).filter(|h| more(h) && h.y - stem.top >= MIN_FREE * s))
                .collect();
            let below = (right.step - 8..=right.step - 2).map(|k| self.match_step(t, k, stem.x + offset, false));
            let below: Vec<Option<Hit>> = below
                .map(|h| Some(h).filter(|h| more(h) && stem.bottom - h.y >= MIN_FREE * s))
                .collect();
            let above = independent(&above).into_iter();
            out.extend(above.map(|h| note(&h, StemDirection::Up, stem.top)));
            let below = independent(&below).into_iter();
            out.extend(below.map(|h| note(&h, StemDirection::Down, stem.bottom)));
        }
        Some(out)
    }

    /// Blurred heads a third apart look like a single one in between that both voices share, but they are higher.
    fn third_not_unison(&self, up: &Stem, down: &Stem, only: &NoteHead) -> Option<[NoteHead; 2]> {
        const MAX_WORSE: f32 = 0.1;
        if self.known.old || self.coarse || only.size < 1.0 || only.kind[0].value != HeadKind::Filled {
            return None;
        }
        let best = |step: i32| self.black_between(up, down, step);
        let (upper, lower) = (best(only.step + 1)?, best(only.step - 1)?);
        // One that fits much better is a single head indeed.
        if upper.score.min(lower.score) < only.score - MAX_WORSE {
            return None;
        }
        let head = |h: Hit, direction: StemDirection, tip: (f32, f32)| NoteHead {
            tip: Some(tip),
            ..self.note(&h, &self.normal, Some(direction))
        };
        Some([
            head(upper, StemDirection::Up, (up.x, up.top)),
            head(lower, StemDirection::Down, (down.x, down.bottom)),
        ])
    }

    /// The same for a single head of two voices, unless it is much more like a small one.
    fn single_heads_agree_on_size(&self, chords: &mut [Chord]) {
        const MIN_LENGTH: f32 = 2.5;
        let s = self.s;
        if self.known.old || self.coarse {
            return;
        }
        let single = |c: &Chord| (c.1.len() == 1).then(|| c.1[0].clone());
        let usual: Vec<NoteHead> = chords.iter().filter_map(single).filter(|h| h.size == 1.0).collect();
        for (stem, heads) in chords.iter_mut().filter(|c| c.1.len() == 1) {
            let h = &mut heads[0];
            let same = |o: &NoteHead| {
                let near = o.step == h.step && (o.x - h.x).abs() < 0.3 * s;
                near && o.stem != h.stem && o.kind[0].value == HeadKind::Filled && o.score >= h.score
            };
            // A digit above or below the head does not reach it.
            let side = if h.stem == Some(StemDirection::Up) { -1.0 } else { 1.0 };
            let joined = (4..=16).all(|k| {
                let y = (h.y + side * 0.1 * k as f32 * s).max(0.0) as usize;
                !self.staff.cover.known(y) || (-2..=2).any(|d| self.ink_at(stem.x + d as f32, y as f32))
            });
            let reaches = joined && stem.bottom - stem.top >= MIN_LENGTH * s;
            if h.size < 1.0 && reaches && usual.iter().any(same) && self.fits_usual_size(h) {
                h.size = 1.0;
            }
        }
    }

    /// Is there a black head at the lower end of a stem that goes up? A beam is no head.
    fn is_black_head_at(&self, stem: &Stem) -> bool {
        const MIN_SCORE: f32 = 0.85;
        let t = &self.normal;
        let x = stem.x - 0.55 * t.width * self.s * self.staff.head_size;
        let near = |step: &i32| (self.staff.step_y(*step) - stem.bottom).abs() < 0.6 * self.s;
        let mut hits = self
            .steps
            .clone()
            .filter(near)
            .map(|step| self.match_step(t, step, x, true));
        hits.any(|h| h.score >= MIN_SCORE && self.white(&h, t) <= 0.1)
    }

    /// Best black head at a step between the stems of two voices
    fn black_between(&self, up: &Stem, down: &Stem, step: i32) -> Option<Hit> {
        const MIN_SCORE: f32 = 0.8;
        let ways = [&self.normal, &self.wide, &self.steep].into_iter().flat_map(|t| {
            let offset = 0.55 * t.width * self.s * self.staff.head_size;
            [(t, up.x - offset, true), (t, down.x + offset, false)]
        });
        let hits = ways.map(|(t, x, left)| (self.match_step(t, step, x, left), t));
        let hits = hits.filter(|(h, t)| h.score >= MIN_SCORE && self.white(h, t) <= 0.05 && self.has_ledgers(h, t));
        hits.map(|h| h.0).max_by(|a, b| a.score.total_cmp(&b.score))
    }

    /// The heads of a second are beside each other. If they seem to be right above each other, those of two voices are a
    /// third apart, and the less clear one was matched in between.
    fn thirds_not_seconds(&self, chords: &mut [Chord]) {
        let s = self.s;
        if self.known.old || self.coarse {
            return;
        }
        let black = |h: &NoteHead| h.size == 1.0 && h.kind[0].value == HeadKind::Filled && !h.cross;
        let place = |heads: &[NoteHead], direction: StemDirection| {
            let own = heads.iter().enumerate().filter(|(_, h)| h.stem == Some(direction));
            own.max_by_key(|(_, h)| {
                if direction == StemDirection::Up {
                    -h.step
                } else {
                    h.step
                }
            })
            .map(|(k, _)| k)
        };
        for i in 0..chords.len() {
            let Some(a) = place(&chords[i].1, StemDirection::Up) else {
                continue;
            };
            let upper = chords[i].1[a].clone();
            let below = |c: &Chord| {
                let b = place(&c.1, StemDirection::Down)?;
                let lower = &c.1[b];
                let same = lower.step == upper.step - 1 && (lower.x - upper.x).abs() < 0.5 * s;
                (same && black(lower) && black(&upper)).then_some(b)
            };
            let Some((k, b)) = (0..chords.len()).find_map(|k| below(&chords[k]).map(|b| (k, b))) else {
                continue;
            };
            let lower = chords[k].1[b].clone();
            let (up, down) = (chords[i].0, chords[k].0);
            let (chord, at, step) = if lower.score <= upper.score {
                (k, b, lower.step - 1)
            } else {
                (i, a, upper.step + 1)
            };
            if chords[chord]
                .1
                .iter()
                .any(|h| (h.step - step).abs() < 2 && h.step != chords[chord].1[at].step)
            {
                continue;
            }
            if let Some(hit) = self.black_between(&up, &down, step) {
                let old = &chords[chord].1[at];
                chords[chord].1[at] = NoteHead {
                    tip: old.tip,
                    ..self.note(&hit, &self.normal, old.stem)
                };
            }
        }
    }

    /// Three heads in thirds that run into each other: one was matched in the middle of two, a fourth away from the third one.
    fn thirds_not_fourths(&self, chords: &mut [Chord]) {
        const MIN_INSIDE: f32 = 0.88;
        const MIN_SCORE: f32 = 0.45;
        if self.known.old || self.coarse {
            return;
        }
        let t = &self.normal;
        let black = |h: &NoteHead| h.size == 1.0 && h.kind[0].value == HeadKind::Filled && !h.cross;
        for (stem, heads) in chords {
            let up = heads.first().is_some_and(|h| h.stem == Some(StemDirection::Up));
            let x = stem.x + if up { -0.55 } else { 0.55 } * self.s * self.staff.head_size;
            // Between two heads of a fourth there is paper, and beyond them, too.
            let full = |step: i32| {
                let h = Some(self.match_step(t, step, x, up)).filter(|h| self.has_ledgers(h, t))?;
                let inside = self.staff.cover.mean(h.x, h.y, &t.inside);
                (inside >= MIN_INSIDE && h.score >= MIN_SCORE).then_some(h)
            };
            let pair = |k: usize| {
                let h = &heads[k];
                let fourth = |d: i32| heads.iter().any(|o| o.step == h.step + 3 * d && black(o));
                // A head that is close to another one is right as it is, such as one on the other side of the stem.
                let alone = heads.iter().all(|o| o.step == h.step || (o.step - h.step).abs() >= 3);
                let mut sides = [-1, 1].into_iter().filter(|&d| black(h) && alone && fourth(d));
                sides.find_map(|d| Some((k, full(h.step - d)?, full(h.step + d)?)))
            };
            if let Some((k, a, b)) = (0..heads.len()).find_map(pair) {
                let old = heads.remove(k);
                heads.extend([a, b].map(|hit| NoteHead {
                    tip: old.tip,
                    ..self.note(&hit, t, old.stem)
                }));
            }
        }
    }

    /// Where two voices sing together, the stem of the upper voice also touches the head of the lower one and the
    /// other way round. The upper heads belong to the stem that goes up.
    fn divide_voices(&self, chords: &mut [Chord]) {
        const CLEAR: f32 = 0.9;
        let s = self.s;
        let goes = |c: &Chord, d: StemDirection| c.1.first().is_some_and(|h| h.stem == Some(d));
        // A lower stem that goes on beyond its highest head, up to one of the upper stem, belongs to that one as well. But the
        // edge of a half note above a black head looks like such a stem, too.
        let is_half = |h: &NoteHead| h.kind[0].value == HeadKind::Hollow && h.score >= CLEAR;
        let goes_on = |(down, own): &Chord, others: &[NoteHead]| {
            let beside = |h: &NoteHead| (h.x - down.x - 0.55 * s * self.staff.head_size).abs() < 0.3 * s;
            let at_end = |h: &NoteHead| (h.y - down.top).abs() < 0.45 * s && h.size == own[0].size && beside(h);
            let alike = |h: &NoteHead| !is_half(h) || own.iter().all(is_half);
            !self.known.old
                && own.iter().all(|h| h.y - down.top > 1.2 * s)
                && others.iter().any(|h| at_end(h) && alike(h))
        };
        agree_on_size(chords, s);
        self.single_heads_agree_on_size(chords);
        for i in 0..chords.len() {
            if !goes(&chords[i], StemDirection::Up) {
                continue;
            }
            let shared =
                |a: &NoteHead, b: &NoteHead| a.step == b.step && a.size == b.size && (a.x - b.x).abs() < 0.5 * s;
            let other = (0..chords.len()).find(|&k| {
                let (up, down) = (&chords[i], &chords[k]);
                goes(down, StemDirection::Down)
                    && (down.0.x - up.0.x).abs() < 1.8 * s
                    && (up.1.iter().any(|a| down.1.iter().any(|b| shared(a, b))) || goes_on(down, &up.1))
            });
            let Some(k) = other else { continue };
            let twice = |a: usize, b: usize| {
                let (own, all): (&[NoteHead], &[NoteHead]) = (&chords[a].1, &chords[b].1);
                own.iter().all(|h| all.iter().any(|o| shared(h, o)))
            };
            let pencil = [(k, i), (i, k)].into_iter();
            let mut pencil = pencil.filter(|&(a, b)| twice(a, b));
            if let Some((line, _)) = pencil.find(|&(a, _)| self.is_pencil_line(&chords[a])) {
                chords[line].1.clear();
                continue;
            }
            if self.is_flag_below_mark(&chords[i]) {
                for h in std::mem::take(&mut chords[i].1) {
                    if !chords[k].1.iter().any(|b| shared(&h, b)) {
                        let (stem, tip) = (chords[k].1[0].stem, chords[k].1[0].tip);
                        chords[k].1.push(NoteHead { stem, tip, ..h });
                    }
                }
                continue;
            }
            let mut all = chords[i].1.clone();
            all.extend(
                chords[k]
                    .1
                    .iter()
                    .filter(|b| !chords[i].1.iter().any(|a| shared(a, b)))
                    .cloned(),
            );
            all.sort_by(|a, b| a.y.total_cmp(&b.y));
            let (up, down) = (chords[i].0, chords[k].0);
            if let [only] = all.as_slice() {
                if let Some([upper, lower]) = self.third_not_unison(&up, &down, only) {
                    chords[i].1 = vec![upper];
                    chords[k].1 = vec![lower];
                }
                continue;
            }
            // Both stems start at the heads of their own voice.
            let distance = |cut: usize| (up.bottom - all[cut - 1].y).abs() + (down.top - all[cut].y).abs();
            let gap = |cut: usize| all[cut].y - all[cut - 1].y;
            // A stem fills the corners that the ovals leave free next to it.
            let corner = |x: f32, k: usize, side: f32| {
                let y = (all[k - 1].y + all[k].y) / 2.0 + side * 0.25 * s;
                let (x, y) = (x as i32, y as i32);
                // Not on a staff line, where nothing is known.
                let known = |y: &i32| self.staff.cover.known((*y).max(0) as usize);
                let y = (0..5).flat_map(|d| [y - d, y + d]).find(known).unwrap_or(y);
                let at = |x: i32| self.staff.cover.mean_in(x..x + 2, y - 1..y + 2).min(1.0);
                (x - 3..=x + 2).map(at).fold(0.0, f32::max)
            };
            let misfit = |cut: usize| -> f32 {
                if self.known.old || self.coarse {
                    return 0.0;
                }
                let (up, down) = (|k| corner(up.x, k, -1.0), |k| corner(down.x, k, 1.0));
                let above: f32 = (1..cut).map(|k| 1.0 - up(k)).sum();
                let below: f32 = (cut + 1..all.len()).map(|k| 1.0 - down(k)).sum();
                above + below + 0.5 * (up(cut) + down(cut))
            };
            let cost = |cut: usize| distance(cut) - 0.5 * gap(cut) + 1.5 * s * misfit(cut);
            let cut = (1..all.len()).min_by(|&a, &b| cost(a).total_cmp(&cost(b))).unwrap();
            if self.known.old {
                // The sides of half notes on top of each other look like a stem, but it has no free end.
                const MIN_FREE: f32 = 1.2;
                let free = |heads: &[NoteHead], end: f32| {
                    heads.iter().map(|h| (h.y - end).abs()).fold(f32::MAX, f32::min) >= MIN_FREE * s
                };
                let hollow = all.iter().all(|h| h.kind[0].value == HeadKind::Hollow);
                match (free(&all, up.top), free(&all, down.bottom)) {
                    (true, false) if hollow => {
                        chords[k].1.clear();
                        continue;
                    }
                    (false, true) if hollow => {
                        chords[i].1.clear();
                        continue;
                    }
                    _ => {}
                }
            }
            let own = |heads: &[NoteHead], direction: StemDirection, tip: (f32, f32)| -> Vec<NoteHead> {
                let own = heads.iter().cloned();
                own.map(|h| NoteHead {
                    stem: Some(direction),
                    tip: Some(tip),
                    ..h
                })
                .collect()
            };
            // Both voices can also share a note; the lower stem then reaches up to it, though a stem never goes on beyond the
            // last head on its other side.
            let last = &all[cut - 1];
            let both = self.known.old
                && all[cut].y - last.y >= 2.0 * s
                && (down.top - last.y).abs() < 0.6 * s
                && (up.bottom - last.y).abs() < 0.8 * s;
            chords[i].1 = own(&all[..cut], StemDirection::Up, (up.x, up.top));
            let lower = if both { cut - 1 } else { cut };
            chords[k].1 = own(&all[lower..], StemDirection::Down, (down.x, down.bottom));
        }
    }

    /// The flag of the stem at the other side below the heads, and a mark or slur above them, look like a stem that goes up.
    fn is_flag_below_mark(&self, (stem, heads): &Chord) -> bool {
        const MAX_LENGTH: f32 = 2.2;
        const MIN_GAPS: f32 = 0.2;
        const MIN_FLAG: f32 = 2.0;
        let s = self.s;
        let first = heads.iter().map(|h| h.y).fold(f32::MAX, f32::min);
        let last = heads.iter().map(|h| h.y).fold(f32::MIN, f32::max);
        if first - stem.top > MAX_LENGTH * s || stem.bottom - last < MIN_FLAG * s {
            return false;
        }
        self.gaps(stem.x, stem.top, first - 0.6 * s) > MIN_GAPS
    }

    /// A short pale line through a head, drawn with a pencil, is no stem of a second voice.
    fn is_pencil_line(&self, (stem, heads): &Chord) -> bool {
        const MAX_LENGTH: f32 = 2.2;
        const MIN_GAPS: f32 = 0.8;
        let s = self.s;
        let up = heads.first().is_some_and(|h| h.stem == Some(StemDirection::Up));
        let ys = heads.iter().map(|h| h.y);
        let (from, to) = if up {
            (stem.top, ys.fold(f32::MAX, f32::min) - 0.6 * s)
        } else {
            (ys.fold(f32::MIN, f32::max) + 0.6 * s, stem.bottom)
        };
        to - from <= (MAX_LENGTH - 0.6) * s && self.gaps(stem.x, from, to) > MIN_GAPS
    }

    /// Share of the rows without dark ink near a column.
    fn gaps(&self, x: f32, from: f32, to: f32) -> f32 {
        const MIN_INK: f32 = 0.35;
        let cover = &self.staff.cover;
        let rows = from.max(0.0) as usize..(to.max(0.0) as usize).min(cover.height());
        let rows: Vec<usize> = rows.filter(|&y| cover.known(y)).collect();
        let near = (x as usize).saturating_sub(3)..(x as usize + 4).min(cover.width());
        let gaps = rows.iter().filter(|&&y| near.clone().all(|x| cover.at(x, y) < MIN_INK));
        gaps.count() as f32 / rows.len().max(1) as f32
    }

    /// The stem of a chord can be broken between its heads.
    fn join_broken_stems(&self, found: &mut [NoteHead]) {
        const MAX_GAP: f32 = 2.0;
        const MIN_PIECE: f32 = 1.5;
        let s = self.s;
        let all = found.to_vec();
        for h in found.iter_mut() {
            let Some((x, tip)) = h.tip else { continue };
            let sign = (tip - h.view.1).signum();
            let goes_on = |o: &&NoteHead| {
                let Some((other, end)) = o.tip else { return false };
                o.stem == h.stem
                    && o.kind[0].value == h.kind[0].value
                    && o.size == h.size
                    && (other - x).abs() < 0.3 * s
                    && (o.view.0 - h.view.0).abs() < 0.4 * s
                    && (0.0..MAX_GAP * s).contains(&((o.view.1 - tip) * sign))
                    && (tip - h.view.1).abs() >= MIN_PIECE * s
                    && (end - o.view.1) * sign >= 2.0 * s
            };
            if let Some(o) = all.iter().find(goes_on) {
                h.tip = o.tip;
            }
        }
    }

    /// A clear head right behind the end of a stem that goes on beyond it belongs to the chord.
    fn next_on_broken_stem(&self, found: &mut Vec<NoteHead>) {
        const MIN_SCORE: f32 = 0.92;
        const MIN_STEM: f32 = 0.7;
        let (s, t) = (self.s, &self.normal);
        let cover = &self.staff.cover;
        let offset = 0.55 * s * self.staff.head_size;
        let mut more: Vec<NoteHead> = Vec::new();
        for i in 0..found.len() {
            let h = &found[i];
            let (Some((x, tip)), Some(direction)) = (h.tip, h.stem) else {
                continue;
            };
            if h.kind[0].value != HeadKind::Filled || h.size != 1.0 || (tip - h.view.1).abs() < 1.5 * s {
                continue;
            }
            let up = direction == StemDirection::Up;
            let sign = if up { -1.0 } else { 1.0 };
            let near = |y: f32| (0.3 * s..1.4 * s).contains(&((y - tip) * sign));
            let goes_on = |y: f32| {
                let rows: Vec<usize> = ((0.7 * s) as i32..(2.0 * s) as i32)
                    .map(|d| (y + sign * d as f32).max(0.0) as usize)
                    .filter(|&row| row < cover.height() && cover.known(row))
                    .collect();
                let dark =
                    |row: &&usize| (x as usize - 2..=x as usize + 2).any(|x| x < cover.width() && self.thin(x, **row));
                !rows.is_empty() && rows.iter().filter(dark).count() as f32 >= MIN_STEM * rows.len() as f32
            };
            for step in self.steps.clone() {
                let y = self.staff.step_y(step);
                if !near(y) || !goes_on(y) {
                    continue;
                }
                let hit = self.match_step(t, step, if up { x - offset } else { x + offset }, up);
                let new = |o: &NoteHead| (o.view.0 - hit.x).abs() > s || (o.view.1 - hit.y).abs() > 0.8 * s;
                if hit.score >= MIN_SCORE
                    && self.white(&hit, t) <= MIN_HOLE
                    && self.has_ledgers(&hit, t)
                    && found.iter().chain(&more).all(new)
                {
                    let end = Some((x, y + sign * 2.0 * s));
                    more.push(NoteHead {
                        tip: end,
                        ..self.note(&hit, t, Some(direction))
                    });
                    found[i].tip = end;
                    break;
                }
            }
        }
        found.extend(more);
    }

    /// A letter above or below a note can look like the stem of a second voice, but it is too short, and like
    /// another half note next to it.
    fn without_letters_as_stems(&self, found: &mut Vec<NoteHead>) {
        const SHORT: f32 = 2.7;
        const LONG: f32 = 2.9;
        let s = self.s;
        let length = |h: &NoteHead| h.tip.map_or(0.0, |t| (t.1 - h.view.1).abs() / s);
        let hollow = |h: &NoteHead| h.kind[0].value == HeadKind::Hollow;
        // A letter below a note, whose own stem is only visible where the flags are
        let all = found.clone();
        for h in found.iter_mut() {
            let below = h.tip.is_some_and(|t| t.1 > self.staff.step_y(-7));
            if hollow(h) && h.stem == Some(StemDirection::Down) && h.step <= -5 && below && length(h) < LONG {
                let other = |o: &NoteHead| o.stem == Some(StemDirection::Up) && (o.x - h.x).abs() < 1.3 * s;
                // It can be broken where it leaves the ledger line.
                let stem = self.short_stem((h.x, h.y), StemDirection::Up, 1.0..2.4);
                if let Some(tip) = stem.filter(|t| h.y - t.1 >= SHORT * s && !all.iter().any(other)) {
                    (h.stem, h.tip) = (Some(StemDirection::Up), Some(tip));
                }
                continue;
            }
            if hollow(h) || h.stem != Some(StemDirection::Down) || h.step > -5 || !below || length(h) >= SHORT {
                continue;
            }
            let x = h.view.0 + 0.55 * s;
            let other = |o: &NoteHead| o.tip.is_some_and(|t| (t.0 - x).abs() < 0.4 * s) && o.stem != h.stem;
            let rows = || (0..(2.4 * s) as usize).map(|i| h.view.1 - 0.8 * s - i as f32);
            let dark = rows().filter(|&y| self.ink_at(x, y)).count();
            if dark as f32 > 0.6 * rows().count() as f32 && !all.iter().any(other) {
                h.stem = Some(StemDirection::Up);
                h.tip = Some((x, h.view.1 - 3.2 * s));
            }
        }
        let all = found.clone();
        found.retain(|h| {
            // There is no text within the staff.
            let inside = self.staff.step_y(5)..self.staff.step_y(-5);
            let outside = h.tip.is_some_and(|t| !inside.contains(&t.1)) && (hollow(h) || h.step.abs() >= 7);
            // Broken stems continue behind a gap.
            let broken = || {
                h.tip.is_some_and(|t| {
                    let side = if t.1 > h.view.1 { 1.0 } else { -1.0 };
                    let rows = (0..(1.5 * s) as usize).map(|i| t.1 + side * (s + i as f32));
                    let dark = rows.clone().filter(|&y| self.ink_at(t.0, y)).count();
                    dark as f32 > 0.8 * rows.count() as f32
                })
            };
            let twin = |o: &NoteHead| outside && unison(o, h, s) && length(h) < SHORT && length(o) >= LONG && !broken();
            let beside = |o: &NoteHead| {
                let apart = match (h.tip, o.tip) {
                    (Some(a), Some(b)) => (a.0 - b.0).abs() > 0.5 * s,
                    _ => false,
                };
                let near = (h.view.0 - o.view.0).abs() < 1.2 * s;
                hollow(h) && hollow(o) && h.stem == o.stem && apart && near && o.score > h.score && length(o) >= LONG
            };
            h.stem.is_none() || !all.iter().any(|o| twin(o) || beside(o))
        });
    }

    /// Drops heads that are parts of beams, letters and rests: their stem is too short or belongs to another note.
    fn without_parts_of_signs(&self, found: &mut Vec<NoteHead>) {
        const SURE: f32 = 0.92;
        const SHORT: f32 = 1.8;
        const LONG: f32 = 2.4;
        let s = self.s;
        let filled = |h: &NoteHead| h.kind[0].value == HeadKind::Filled;
        let length = |h: &NoteHead| h.tip.map_or(0.0, |t| (t.1 - h.view.1).abs() / s);
        let all = found.clone();
        found.retain(|h| {
            if h.stem.is_none() {
                return true;
            }
            // Part of a beam or flag on the stem of another note
            let on_stem = |n: &NoteHead| {
                let Some((x, tip)) = n.tip else { return false };
                let sign = (tip - n.view.1).signum();
                let away = (h.view.1 - n.view.1) * sign;
                let along = away > 0.8 * s && away < (tip - n.view.1).abs() + 0.3 * s;
                filled(n) && n.score > h.score && n.stem != h.stem && (h.view.0 - x).abs() < 0.9 * s && along
            };
            // Part of a letter above a half note, or a tie at its rim
            let above = |n: &NoteHead| {
                let near = (n.view.0 - h.view.0).abs() < 0.7 * s && (n.view.1 - h.view.1).abs() < 5.0 * s;
                !filled(n) && near && n.tip != h.tip && length(n) >= LONG
            };
            let beam = filled(h) && h.score < SURE && all.iter().any(on_stem);
            let letter = !filled(h) && length(h) < SHORT && all.iter().any(above);
            // The hook of a quarter rest
            let hook = h.size < 1.0 && h.stem == Some(StemDirection::Down);
            let rest = hook && h.score < SURE && length(h) < SHORT;
            !beam && !letter && !rest
        });
    }

    /// Two half notes a third apart, whose rims merge, look like a single bad head between them.
    fn divide_stacked_halves(&self, found: &mut Vec<NoteHead>) {
        const BAD: f32 = 0.8;
        const MIN_CLOSED: f32 = 0.85;
        const MIN_RIM: f32 = 0.7;
        let s = self.s;
        let mut more: Vec<NoteHead> = Vec::new();
        found.retain(|h| {
            if h.stem.is_none() || h.score >= BAD || h.size < 1.0 {
                return true;
            }
            let ring = |step: i32| {
                let y = self.staff.step_y(step);
                let places = (-8..=8).map(|d| h.view.0 + 0.05 * d as f32 * s);
                let rated = places.filter_map(|x| {
                    let (closed, rim, _) = self.ring(x, y);
                    let score = 0.5 * (closed + rim);
                    (closed >= MIN_CLOSED && rim >= MIN_RIM).then_some(Hit { step, x, y, score })
                });
                rated.max_by(|a, b| a.score.total_cmp(&b.score))
            };
            let (Some(low), Some(high)) = (ring(h.step - 1), ring(h.step + 1)) else {
                return true;
            };
            more.extend([low, high].iter().map(|hit| NoteHead {
                tip: h.tip,
                ..self.note(hit, &self.wide, h.stem)
            }));
            false
        });
        found.extend(more);
    }

    /// The rim of the next half note of a chord can look like a very short stem that goes the other way.
    fn without_rims_as_stems(&self, found: &mut Vec<NoteHead>) {
        const MAX_LENGTH: f32 = 2.4;
        const MIN_CLOSED: f32 = 0.85;
        const MIN_RIM: f32 = 0.7;
        let s = self.s;
        let hollow = |h: &NoteHead| h.kind[0].value == HeadKind::Hollow;
        for i in 0..found.len() {
            let h = &found[i];
            let Some(tip) = h.tip.filter(|t| hollow(h) && (t.1 - h.view.1).abs() < MAX_LENGTH * s) else {
                continue;
            };
            let up = if tip.1 < h.view.1 { 1 } else { -1 };
            let chord = |o: &&NoteHead| {
                let behind = (h.step - o.step) * up > 0 && (h.step - o.step).abs() <= 4;
                hollow(o) && o.stem.is_some() && o.stem != h.stem && behind && (o.view.0 - h.view.0).abs() < 0.35 * s
            };
            let Some(other) = found.iter().find(chord) else {
                continue;
            };
            let rings = [2, 3, 4].iter().flat_map(|d| {
                let step = h.step + d * up;
                let y = self.staff.step_y(step);
                (-8..=8).map(move |d| (step, h.view.0 + 0.05 * d as f32 * s, y))
            });
            let rated = rings.filter(|r| (r.2 - tip.1).abs() < s).filter_map(|(step, x, y)| {
                let (closed, rim, _) = self.ring(x, y);
                let score = 0.5 * (closed + rim);
                (closed >= MIN_CLOSED && rim >= MIN_RIM).then_some(Hit { step, x, y, score })
            });
            let Some(hit) = rated.max_by(|a, b| a.score.total_cmp(&b.score)) else {
                continue;
            };
            let (stem, tip) = (other.stem, other.tip);
            let head = NoteHead {
                tip,
                ..self.note(&hit, &self.wide, stem)
            };
            (found[i].stem, found[i].tip) = (stem, tip);
            if !found
                .iter()
                .any(|o| o.step == head.step && (o.view.0 - head.view.0).abs() < s)
            {
                found.push(head);
            }
        }
    }

    /// Adds whole notes a third above or below others: the sides of a stack look like a stem there.
    fn complete_whole_stacks(&self, found: &mut Vec<NoteHead>) {
        const MIN_CLOSED: f32 = 0.95;
        const MIN_RIM: f32 = 0.9;
        let s = self.s;
        let whole = |h: &&NoteHead| h.kind[0].value != HeadKind::Filled && h.stem.is_none();
        let mut next: Vec<NoteHead> = found.iter().filter(whole).cloned().collect();
        while let Some(h) = next.pop() {
            for step in [h.step - 2, h.step + 2] {
                let taken = |o: &NoteHead| (o.view.0 - h.view.0).abs() < s && (o.step - step).abs() < 2;
                if !self.steps.contains(&step) || found.iter().any(taken) {
                    continue;
                }
                let y = self.staff.step_y(step);
                let places = (-6..=6).map(|d| h.view.0 + 0.05 * d as f32 * s);
                let rated = places.filter_map(|x| {
                    let (closed, rim, _) = self.ring(x, y);
                    let score = 0.5 * (closed + rim);
                    (closed >= MIN_CLOSED && rim >= MIN_RIM).then_some(Hit { step, x, y, score })
                });
                let best = rated.max_by(|a, b| a.score.total_cmp(&b.score));
                if let Some(hit) = best.filter(|hit| self.has_ledgers(hit, &self.wide)) {
                    let head = self.note(&hit, &self.whole, None);
                    next.push(head.clone());
                    found.push(head);
                }
            }
        }
    }

    /// Adds the whole notes a third or a fourth above or below others, whose sides look like the stem of one another. Heads
    /// of the usual size in good print are compared with their shape as well, so that no text is taken for a note.
    fn complete_stacks(&self, found: &mut Vec<NoteHead>) {
        const MIN_CLOSED: f32 = 0.95;
        const MIN_SCORE: f32 = 0.7;
        const MIN_WHITE: f32 = 0.6;
        let whole = |h: &&NoteHead| h.kind[0].value != HeadKind::Filled && h.stem.is_none() && h.size == 1.0;
        let mut next: Vec<NoteHead> = found.iter().filter(whole).cloned().collect();
        while let Some(h) = next.pop() {
            for step in [-3, -2, 2, 3].map(|d| h.step + d) {
                let taken = |o: &NoteHead| (o.view.0 - h.view.0).abs() < self.s && (o.step - step).abs() < 2;
                if !self.steps.contains(&step) || found.iter().any(taken) {
                    continue;
                }
                let y = self.staff.step_y(step);
                let rated = (-6..=6).filter_map(|d| {
                    let x = h.view.0 + 0.05 * d as f32 * self.s;
                    let hit = self.match_step(&self.normal, step, x, true);
                    let clear = hit.score >= MIN_SCORE && self.white(&hit, &self.normal) >= MIN_WHITE;
                    (clear && self.ring(x, y).0 >= MIN_CLOSED).then_some(hit)
                });
                let best = rated.max_by(|a, b| a.score.total_cmp(&b.score));
                if let Some(hit) = best.filter(|hit| self.has_ledgers(hit, &self.whole)) {
                    let head = self.note(&hit, &self.whole, None);
                    next.push(head.clone());
                    found.push(head);
                }
            }
        }
    }

    /// The stem of a chord can be lost between its heads. A clear black head without a stem that is right above or below the
    /// others belongs to them.
    fn complete_black_chords(&self, found: &mut Vec<NoteHead>) {
        const MIN_SCORE: f32 = 0.7;
        /// The same for the better one of both sizes: in small scans, the heads are narrow.
        const MIN_BEST: f32 = 0.8;
        const MAX_WHITE: f32 = 0.15;
        let (s, t) = (self.s, &self.normal);
        let offset = 0.55 * t.width * s * self.staff.head_size;
        let black = |h: &&NoteHead| h.kind[0].value == HeadKind::Filled && h.stem.is_some() && !h.cross;
        let mut next: Vec<NoteHead> = found.iter().filter(black).cloned().collect();
        while let Some(h) = next.pop() {
            let Some((tip, way)) = h.tip.zip(h.stem) else { continue };
            let free = if way == StemDirection::Up { 1 } else { -1 };
            let x = tip.0 - free as f32 * offset;
            for step in [-3, -2, 2, 3].map(|d| h.step + d) {
                let near = |o: &NoteHead| (o.view.0 - x).abs() < s && (o.step - step).abs() < 2;
                // A poor whole note is the white beside a black head.
                let poor = |o: &NoteHead| o.stem.is_none() && o.score < MIN_BEST;
                let taken = |o: &NoteHead| near(o) && !poor(o);
                // Flags and beams follow on the last head.
                let same = |o: &NoteHead| o.stem == h.stem && o.tip.is_some_and(|t| (t.0 - tip.0).abs() < 0.3 * s);
                let inside = |o: &NoteHead| same(o) && (o.step - step) * free > 0 && (o.step - step).abs() <= 3;
                let beyond = (step - h.step) * free < 0;
                if !self.steps.contains(&step) || found.iter().any(taken) || !beyond && !found.iter().any(inside) {
                    continue;
                }
                let best = |t: &Template| {
                    let all = (-4..=4).map(|d| self.match_step(t, step, x + 0.05 * d as f32 * s, free == 1));
                    all.max_by(|a, b| a.score.total_cmp(&b.score))
                };
                let fits = |hit: &Hit| {
                    let black = self.white(hit, t) <= MAX_WHITE && self.has_ledgers(hit, t);
                    let small = || best(&self.cue).map_or(0.0, |h| h.score);
                    black && hit.score >= MIN_SCORE && (hit.score >= MIN_BEST || small() >= MIN_BEST)
                };
                if let Some(hit) = best(t).filter(fits) {
                    let head = NoteHead {
                        tip: h.tip,
                        ..self.note(&hit, t, h.stem)
                    };
                    next.push(head.clone());
                    found.retain(|o| !(near(o) && poor(o)));
                    found.push(head);
                }
            }
        }
        // All of them have the same stem, which can begin anew at each head.
        for way in [StemDirection::Up, StemDirection::Down] {
            let free = if way == StemDirection::Up { 1 } else { -1 };
            let mut own: Vec<usize> = (0..found.len())
                .filter(|&i| black(&&found[i]) && found[i].stem == Some(way))
                .collect();
            own.sort_by_key(|&i| -free * found[i].step);
            for k in 1..own.len() {
                let Some(tip) = found[own[k]].tip else { continue };
                let longer = own[..k].iter().filter_map(|&i| {
                    let next = (2..=3).contains(&(free * (found[i].step - found[own[k]].step)));
                    let beyond =
                        |t: &(f32, f32)| (t.0 - tip.0).abs() < 0.3 * s && free as f32 * (tip.1 - t.1) > 0.1 * s;
                    found[i].tip.filter(|t| next && beyond(t))
                });
                if let Some(longest) = longer.min_by(|a, b| (free as f32 * a.1).total_cmp(&(free as f32 * b.1))) {
                    found[own[k]].tip = Some(longest);
                }
            }
        }
    }

    /// How far a wide oval is closed around a place, the ink on its rim, and the number of angles that are not on a
    /// staff line.
    fn ring(&self, x: f32, y: f32) -> (f32, f32, usize) {
        const DARK: f32 = 0.5;
        let cover = &self.staff.cover;
        if y < self.s || y > cover.height() as f32 - self.s {
            return (0.0, 0.0, 0);
        }
        let at = |(x, y): (f32, f32)| {
            let within = x >= 0.0 && y >= 0.0 && (x as usize) < cover.width() && (y as usize) < cover.height();
            if within { cover.at(x as usize, y as usize) } else { 0.0 }
        };
        // Staff lines close the gap between any two spots.
        let on_oval = |k: usize, r: usize| {
            let [a_cos, b_sin, a_sin, b_cos] = self.oval[(r - FIRST_RADIUS) * ANGLES + k];
            (x + a_cos + b_sin, y - a_sin + b_cos)
        };
        let on_paper = |k: &usize| cover.known(on_oval(*k, 20).1.max(0.0) as usize);
        let angles: Vec<usize> = (0..ANGLES).filter(on_paper).collect();
        let dark = |k: &&usize| (FIRST_RADIUS..=LAST_RADIUS).any(|r| at(on_oval(**k, r)) >= DARK);
        let closed = angles.iter().filter(dark).count() as f32 / angles.len().max(1) as f32;
        (closed, cover.mean(x, y, &self.wide.wide_rim), angles.len())
    }

    /// Point of a wide, slightly tilted oval at an angle, `r` times as large.
    fn on_oval(&self, x: f32, y: f32, angle: usize, r: f32) -> (f32, f32) {
        let [a_cos, b_sin, a_sin, b_cos] = Self::oval_parts(self.staff, angle, r);
        (x + a_cos + b_sin, y - a_sin + b_cos)
    }

    fn oval_parts(staff: &CleanStaff, angle: usize, r: f32) -> [f32; 4] {
        const TILT: f32 = 14.0;
        let (rx, ry) = (
            WIDE_HALF.0 * staff.spacing * staff.head_size,
            WIDE_HALF.1 * staff.spacing * staff.head_size,
        );
        let (sin, cos) = TILT.to_radians().sin_cos();
        let (b, a) = (angle as f32 / ANGLES as f32 * std::f32::consts::TAU).sin_cos();
        let (a, b) = (r * rx * a, r * ry * b);
        [a * cos, b * sin, a * sin, b * cos]
    }

    /// Adds clear heads that are still missing in a chord: half notes further down on the stem, and seconds on its
    /// other side.
    fn complete_chords(&self, found: &mut Vec<NoteHead>) {
        const MIN_HALF: f32 = 0.93;
        const MIN_WHITE: f32 = 0.6;
        const MIN_SECOND: f32 = 0.9;
        const MIN_BLACK_SECOND: f32 = 0.68;
        const MIN_OPEN: f32 = 0.64;
        const OPEN_WHITE: f32 = 0.9;
        const MIN_FREE: f32 = 1.5;
        /// The second on the other side does not always touch the stem.
        const GAPS: [f32; 4] = [0.0, 0.25, 0.45, 0.65];
        /// Some old prints have mirrored heads on the other side of the stem. They fit much better then.
        const MIN_MIRRORED: f32 = 0.78;
        /// The same with a large hole
        const MIN_OPEN_MIRRORED: f32 = 0.7;
        const BETTER: f32 = 0.1;
        const MIN_CLOSED: f32 = 0.85;
        let s = self.s;
        let mirrored = |shape, tilt: f32| Template::new(shape, 1.0, -tilt, s * self.staff.head_size);
        let mirrored = [mirrored(WIDE_HALF, 14.0), mirrored(HEAD, 22.0)];
        let mut candidates: Vec<(NoteHead, bool)> = Vec::new();
        for h in found.iter().filter(|h| h.size >= 1.0) {
            let (Some((x, tip)), Some(direction)) = (h.tip, h.stem) else {
                continue;
            };
            let up = direction == StemDirection::Up;
            let hollow = h.kind[0].value == HeadKind::Hollow;

            for (t, step, gap) in self.steps.clone().flat_map(|step| {
                let second = (step - h.step).abs() == 1;
                let gaps: &[f32] = if second { &GAPS } else { &[0.0] };
                // Wholes and heads on the other side of their stem can lean to the left.
                let shapes = [&self.wide, &self.normal, &self.whole].into_iter();
                let shapes = shapes.chain(mirrored.iter().filter(move |_| second));
                shapes.flat_map(move |t| gaps.iter().map(move |&gap| (t, step, gap * s)))
            }) {
                let second = (step - h.step).abs() == 1;
                let y = self.staff.step_y(step);
                let free = if up { y - tip } else { tip - y };
                if free < MIN_FREE * s || !hollow && !second {
                    continue;
                }
                // Heads are left of a stem up, except for the upper one of a second.
                let left = up != second;
                let offset = gap + 0.55 * t.width * s * self.staff.head_size;
                let at = if left { x - offset } else { x + offset };
                let hit = self.match_step(t, step, at, left);
                let white = self.white(&hit, t);
                let other = mirrored.iter().any(|m| std::ptr::eq(m, t));
                let closed = || self.staff.cover_solid.mean(hit.x, hit.y, &t.inside);
                let min_mirrored = if white >= 0.8 { MIN_OPEN_MIRRORED } else { MIN_MIRRORED };
                let usual = || self.match_step(if t.width > 1.0 { &self.wide } else { &self.normal }, step, at, left);
                let fits = match (second, hollow) {
                    _ if other && (hit.score < min_mirrored || hit.score < usual().score + BETTER) => false,
                    // Paper between other symbols is open at one side.
                    (true, true) if other => white >= MIN_WHITE && closed() >= MIN_CLOSED,
                    // Paper between other symbols is whiter than the narrow hole of such a head.
                    (true, true) => {
                        (0.8..0.9).contains(&hit.score) && (MIN_WHITE..0.9).contains(&white)
                            || hit.score >= MIN_SECOND && white >= MIN_WHITE
                    }
                    (true, false) => hit.score >= MIN_BLACK_SECOND && white <= MIN_HOLE,
                    _ => {
                        // Between two lines, only the side away from the stem can be told from them.
                        let open = step.abs() <= 3 && step % 2 != 0 && hit.score >= MIN_OPEN && white >= OPEN_WHITE;
                        hit.score >= MIN_HALF && white >= MIN_WHITE || open && self.has_walls(hit.x, hit.y, t)
                    }
                };
                if !fits || !self.has_ledgers(&hit, t) {
                    continue;
                }
                let head = NoteHead {
                    tip: h.tip,
                    ..self.note(&hit, t, Some(direction))
                };
                if self.is_joined(h, &head) {
                    candidates.push((head, second));
                }
            }
        }
        candidates.sort_by(|a, b| b.0.score.total_cmp(&a.0.score));
        for (head, second) in candidates {
            let ((x, y), step) = (head.view, head.step);
            let taken = |o: &NoteHead| (o.view.0 - x).abs() < 1.1 * s && (o.view.1 - y).abs() < 0.8 * s;
            let close = |o: &NoteHead| o.tip == head.tip && (o.step - step).abs() < 2 && !second;
            if !found.iter().any(|o| taken(o) || close(o)) {
                found.push(head);
            }
        }
    }

    /// Is the head really a flag of the note? Two stems cannot be one below the other.
    fn is_flag_of(&self, head: &NoteHead, note: &NoteHead) -> bool {
        const DISTANCE: std::ops::Range<f32> = 1.4..4.0;
        let (Some((x, own)), Some((stem, tip))) = (head.tip, note.tip) else {
            return false;
        };
        let sign = (tip - note.view.1).signum();
        let away = (head.view.1 - note.view.1) * sign;
        let reaches = (tip - head.view.1) * sign > -0.6 * self.s;
        head.stem == note.stem
            && (x - stem).abs() < if head.size < 0.9 { 0.55 } else { 0.35 } * self.s
            && (own - tip).abs() > 0.1 * self.s
            && head.view.0 > stem
            && DISTANCE.contains(&(away / self.s))
            && reaches
    }

    /// A black head with a pale spot, unlike the space between flags
    fn is_dull(&self, h: &Hit, white: f32) -> bool {
        const REACH: f32 = 0.25;
        let hole = || self.hole(h, &self.normal);
        // Share of white in each row of the middle
        let rows = || {
            let (reach, half) = ((REACH * self.s) as i32, (0.4 * self.s) as i32);
            let cover = &self.staff.cover;
            let ink = |dx: i32, dy: i32| {
                let (x, y) = ((h.x + dx as f32) as usize, (h.y + dy as f32) as usize);
                cover.at(x.min(cover.width() - 1), y.min(cover.height() - 1))
            };
            let row = |dy: i32| 1.0 - (-half..=half).map(|dx| ink(dx, dy)).sum::<f32>() / (2 * half + 1) as f32;
            (-reach..=reach).map(row).collect::<Vec<_>>()
        };
        !self.known.old && !self.coarse && is_black_enough(h.score, white, hole, rows, self.known.worn)
    }

    /// Has the head an upright stroke on its left side like the bowl of a flat? A pale flat is only found later.
    fn is_bowl_of_flat(&self, h: &Hit) -> bool {
        const MIN_ROWS: f32 = 0.7;
        const INK: f32 = 0.35;
        let (cover, s) = (&self.staff.cover, self.s);
        let columns = (h.x - 0.7 * s).max(0.0) as usize..=((h.x - 0.1 * s).max(0.0) as usize).min(cover.width() - 1);
        let rows = (h.y - 1.7 * s).max(0.0) as usize..(h.y - 0.7 * s).max(0.0) as usize;
        let all = rows.len().max(1) as f32;
        let dark = rows.filter(|&y| columns.clone().any(|x| cover.at(x, y) >= INK));
        dark.count() as f32 >= MIN_ROWS * all
    }

    /// Is the head really the gap between two flags of the note? The curve of the flag passes for its stem.
    fn between_flags(&self, head: &NoteHead, note: &NoteHead) -> bool {
        let (Some((_, own)), Some((x, tip))) = (head.tip, note.tip) else {
            return false;
        };
        let (hy, ny) = (head.view.1, note.view.1);
        let hit = Hit {
            step: head.step,
            x: head.view.0,
            y: head.view.1,
            score: head.score,
        };
        // The usual shape reaches beyond the rim of a small head. Below a head of usual size, it is rather the root of a flag.
        let small = head.size.max(note.size) < 1.0 && !self.known.old && !self.coarse;
        let white = self.white(&hit, if small { &self.cue } else { &self.normal });
        // A black head of the same chord that lets a little light through.
        if self.is_dull(&hit, white) && head.kind[0].value == HeadKind::Filled && head.tip == note.tip {
            return false;
        }
        // The same in a pale print, where the note itself is just as light.
        let all_light = || {
            let own = Hit {
                step: note.step,
                x: note.view.0,
                y: note.view.1,
                score: note.score,
            };
            white <= self.white(&own, &self.normal) + 0.05
        };
        let filled = head.kind[0].value == HeadKind::Filled;
        if !self.known.old && filled && head.tip == note.tip && head.size == note.size && all_light() {
            return false;
        }
        let kinds = white > MIN_HOLE && note.kind[0].value == HeadKind::Filled;
        // There is no room for a head of usual size between the flags of a small note.
        let kinds = kinds && (note.size >= 0.9 || head.size < 0.9);
        let shorter = (own - hy).abs() < (tip - ny).abs();
        let beside = (0.0..1.3 * self.s).contains(&(head.view.0 - x));
        let between = (hy - tip) * (hy - ny) < 0.0 && (hy - ny).abs() > 0.9 * self.s;
        kinds && shorter && beside && between
    }

    /// Stroke of an accidental or rest: hardly longer than the sign itself.
    fn in_sign(&self, stem: &Stem, known: &Known) -> bool {
        // Generous, because the edge of a neighboring head can prolong the stroke.
        let margin = 0.9 * self.s;
        let on_sign = |y: f32| known.on_sign(self.staff.geometry.to_page(stem.x, y));
        if on_sign((stem.top + margin).min(stem.bottom)) && on_sign((stem.bottom - margin).max(stem.top)) {
            return true;
        }
        self.on_rest(stem, known)
    }

    /// A rest just below or above a head of the other voice looks like its stem.
    fn on_rest(&self, stem: &Stem, known: &Known) -> bool {
        let points = (0..=10).map(|k| stem.top + (stem.bottom - stem.top) * k as f32 / 10.0);
        let points = points.map(|y| self.staff.geometry.to_page(stem.x, y));
        let points: Vec<(f32, f32)> = points.collect();
        let spacing = self.staff.staff.spacing_at(points[0].0);
        known.rests.iter().any(|r| {
            let on = |p: &&(f32, f32)| {
                (p.0 - r.x).abs() <= r.half_width + 0.2 * spacing && (p.1 - r.y).abs() <= r.half_height
            };
            r.value >= 4 && points.iter().filter(on).count() >= 6
        })
    }

    /// A stem with its flag can look like a flat, but only a poor one, and it has a head.
    fn is_flagged_note(&self, stem: &Stem, known: &Known) -> bool {
        const MAX_SIGN: f32 = 0.4;
        const MIN_HEAD: f32 = 0.9;
        let middle = self.staff.geometry.to_page(stem.x, (stem.top + stem.bottom) / 2.0);
        let mut signs = known.accidentals.iter().filter(|a| a.contains(middle.0, middle.1));
        let sure = |h: &NoteHead| h.score >= MIN_HEAD && h.kind[0].value == HeadKind::Filled;
        signs.all(|a| a.kind == AccidentalKind::Flat && a.score < MAX_SIGN && !a.manual)
            && !known.rests.iter().any(|r| r.contains(middle.0, middle.1))
            && self.heads_on(stem).iter().any(sure)
    }

    /// The right stroke of a natural close to a black head looks like a stem on the wrong side, but it is short and goes
    /// on beyond the head.
    fn without_strokes_of_naturals(&self, chords: &mut [Chord]) {
        const LONG: f32 = 3.2;
        const MIN_BEYOND: f32 = 0.6;
        let s = self.s;
        let black = |h: &NoteHead| h.size == 1.0 && h.kind[0].value == HeadKind::Filled;
        let single = |c: &Chord, way: StemDirection| match c.1.as_slice() {
            [h] if black(h) && h.stem == Some(way) => Some((c.0, h.step, h.y)),
            _ => None,
        };
        let up: Vec<_> = chords.iter().filter_map(|c| single(c, StemDirection::Up)).collect();
        for c in chords.iter_mut() {
            let Some((m, step, y)) = single(c, StemDirection::Down) else {
                continue;
            };
            let own = |u: &&(Stem, i32, f32)| {
                u.1 == step && (1.0 * s..2.0 * s).contains(&(u.0.x - m.x)) && u.0.bottom - u.0.top >= LONG * s
            };
            let short = m.bottom - m.top < LONG * s && y - m.top >= MIN_BEYOND * s;
            if short && up.iter().any(|u| own(&u)) {
                c.1.clear();
            }
        }
    }

    /// The flat of the next note can begin right behind a head, which then seems to have stems in both directions.
    fn without_strokes_of_flats(&self, chords: &mut [Chord]) {
        const MIN_FLAT: f32 = 0.24;
        let s = self.s;
        let single = |c: &Chord, way: StemDirection| match c.1.as_slice() {
            [h] if h.kind[0].value == HeadKind::Filled && h.stem == Some(way) => Some((h.step, h.view.0)),
            _ => None,
        };
        let down: Vec<_> = chords.iter().filter_map(|c| single(c, StemDirection::Down)).collect();
        let all: Vec<(i32, f32)> = chords.iter().flat_map(|c| &c.1).map(|h| (h.step, h.view.0)).collect();
        let shapes = std::cell::OnceCell::new();
        for (stem, heads) in chords.iter_mut() {
            let Some((step, x)) = single(&(*stem, heads.clone()), StemDirection::Up) else {
                continue;
            };
            if !down.iter().any(|d| d.0 == step && (d.1 - x).abs() < 0.3 * s) {
                continue;
            }
            let shapes = shapes.get_or_init(crate::accidentals::shapes);
            let columns = (stem.x - 0.2 * s) as i32..(stem.x + 0.8 * s) as i32;
            let flat = |k: i32| best_sign(self.staff, shapes, AccidentalKind::Flat, k, MIN_FLAT, columns.clone());
            // Dots, ties and flags at a real stem look similar, but no other note follows at that height.
            let on_stroke = |a: Accidental| {
                let same = (a.view[0] - stem.x).abs() <= 0.35 * s && (a.view[1] - stem.top).abs() <= 0.5 * s;
                let before = |h: &(i32, f32)| h.0 == a.step && (1.0 * s..2.5 * s).contains(&(h.1 - stem.x));
                same && all.iter().any(before)
            };
            if (step + 1..=step + 4).filter_map(flat).any(on_stroke) {
                heads.clear();
            }
        }
    }

    /// Blurred small heads look like usual ones, but end earlier.
    fn small_instead(&self, stem: &Stem, heads: &mut [NoteHead]) {
        let [h] = heads else { return };
        let filled = h.kind[0].value == HeadKind::Filled;
        let short = h.tip.is_some_and(|t| h.y - t.1 <= SMALL_STEM * self.s);
        if h.size < 1.0 || !filled || !short || h.stem != Some(StemDirection::Up) {
            return;
        }
        let x = stem.x - 0.55 * CUE_SIZE * self.s * self.staff.head_size;
        let small = self.match_step(&self.cue, h.step, x, true);
        if small.score > h.score && self.ends_at(small.x, small.y, 1.35) {
            *h = NoteHead {
                tip: h.tip,
                ..self.note(&small, &self.cue, h.stem)
            };
        }
    }

    /// Is there white right on the far side of a small head on an upward stem? `reach`: how far, in halves of its width.
    fn ends_at(&self, x: f32, y: f32, reach: f32) -> bool {
        const MAX_INK: f32 = 0.4;
        let size = CUE_SIZE * self.s * self.staff.head_size;
        let (rx, ry) = (HEAD.0 * size, HEAD.1 * size);
        let cover = &self.staff.cover;
        let column = |d: i32| {
            let rows = -(0.7 * ry) as i32..=(0.7 * ry) as i32;
            let rows = rows.map(|dy| (y + dy as f32) as usize).filter(|&y| cover.known(y));
            let ink: Vec<f32> = rows.map(|y| cover.at((x - d as f32).max(0.0) as usize, y)).collect();
            ink.iter().sum::<f32>() / ink.len().max(1) as f32
        };
        ((1.05 * rx) as i32..=(reach * rx) as i32).any(|d| column(d) <= MAX_INK)
    }

    /// Small heads that the search on their stem missed, because an accidental, another small note or a slur is close to
    /// them. White on their far side shows that they end there.
    fn small_beside_others(&self, strokes: &[Stem], found: &[NoteHead]) -> Vec<NoteHead> {
        const MIN_INSIDE: f32 = 0.92;
        const MIN_SCORE: f32 = 0.84;
        const MIN_LENGTH: f32 = 1.6;
        /// How far a slur makes the stem longer.
        const BEYOND: f32 = 1.5;
        /// Distance to the main note. There can be a few other small notes between them.
        const REACH: std::ops::Range<f32> = 0.9..4.6;
        let (s, t) = (self.s, &self.cue);
        let cover = &self.staff.cover;
        let on = |m: &Stem, h: &NoteHead| h.tip.is_some_and(|tip| (tip.0 - m.x).abs() < 0.3 * s);
        // A blurred black head can look hollow.
        let doubtful = |h: &NoteHead| h.kind[0].value == HeadKind::Hollow && h.score < 0.8;
        let is_free = |m: &Stem, x: f32, y: f32| {
            let beside = |h: &NoteHead| {
                let width = if h.size < 1.0 { 0.8 } else { 1.05 };
                (h.x - x).abs() < width * s && (h.y - y).abs() < s
            };
            let main = |h: &NoteHead| REACH.contains(&((h.x - x) / s)) && (h.y - y).abs() < 3.0 * s && h.size == 1.0;
            !found.iter().any(|h| beside(h) && !(on(m, h) && doubtful(h))) && found.iter().any(main)
        };
        let used = |m: &Stem| found.iter().any(|h| on(m, h) && !doubtful(h));
        // The strokes of a sharp or natural; flags are on the right.
        let second = |m: &Stem| {
            strokes.iter().any(|o| {
                let overlap = o.bottom.min(m.bottom) - o.top.max(m.top);
                (0.25 * s..0.8 * s).contains(&(m.x - o.x)) && overlap > s
            })
        };
        let offset = 0.55 * t.size * s * self.staff.head_size;
        let mut out = Vec::new();
        for m in strokes
            .iter()
            .filter(|m| !used(m) && !second(m) && !self.begins_in_sign((m.x, m.top)) && !self.on_barline(m.x))
        {
            let x = m.x - offset;
            let steps = self.steps.clone().filter(|&k| {
                let y = self.staff.step_y(k);
                y - m.top >= MIN_LENGTH * s && (-BEYOND * s..0.7 * s).contains(&(y - m.bottom))
            });
            let hits = steps.filter_map(|step| {
                if x < self.first_x {
                    return None;
                }
                let h = self.match_step(t, step, x, true);
                if h.score < 0.6 {
                    return None;
                }
                let inside = self.staff.cover_solid.mean(h.x, h.y, &t.inside);
                let corners = cover.mean(h.x, h.y, &t.left_corners);
                let score = inside - 0.35 * corners;
                let page = self.staff.geometry.to_page(h.x, h.y);
                let fits = inside >= MIN_INSIDE && score >= MIN_SCORE && self.ends_at(h.x, h.y, 1.75);
                let clear = self.white(&h, t) <= MIN_HOLE && self.has_ledgers(&h, t) && !self.known.on_sign(page);
                (fits && clear && is_free(m, h.x, h.y)).then_some(Hit { score, ..h })
            });
            if let Some(h) = hits.max_by(|a, b| a.score.total_cmp(&b.score)) {
                // The other way round, a pale ledger line can speak against a usual head.
                let usual = self.match_step(&self.normal, h.step, m.x - offset / t.size, true);
                let (h, t) = if usual.score > h.score {
                    (usual, &self.normal)
                } else {
                    (h, t)
                };
                out.push(NoteHead {
                    tip: Some((m.x, m.top)),
                    ..self.note(&h, t, Some(StemDirection::Up))
                });
            }
        }
        out
    }

    /// Is the upper part of this stem a stroke of a clear sign? Above the start of a beam, both together look like a note.
    fn begins_in_sign(&self, tip: (f32, f32)) -> bool {
        const MIN_SIGN: f32 = 0.45;
        let points = [0.4, 1.0, 1.6].map(|d| self.staff.geometry.to_page(tip.0, tip.1 + d * self.s));
        let mut clear = self.known.accidentals.iter().filter(|a| a.score >= MIN_SIGN);
        clear.any(|a| points.iter().all(|p| a.contains(p.0, p.1)))
    }

    /// Does the head belong to the stem?
    fn is_on(&self, stem: &Stem, h: &NoteHead) -> bool {
        let at = |tip: (f32, f32)| {
            let along = tip.1 > stem.top - self.s && tip.1 < stem.bottom + self.s;
            along && (tip.0 - stem.x).abs() < 0.3 * self.s
        };
        h.tip.is_some_and(at)
    }

    /// Is a hollow head to the right of its stem only a dot? Between them there is a gap where the lower rim of a head
    /// would reach the stem.
    fn is_dot_of_half(&self, h: &NoteHead) -> bool {
        const MIN_INK: f32 = 0.3;
        const ROW: f32 = 0.12;
        let Some((stem_x, _)) = h.tip else {
            return false;
        };
        let hollow = h.kind[0].value == HeadKind::Hollow && h.size == 1.0;
        if !hollow || h.stem != Some(StemDirection::Up) || h.x < stem_x {
            return false;
        }
        let s = self.s;
        let columns = (stem_x + 0.15 * s) as i32..(stem_x + 0.4 * s) as i32;
        (0..5).all(|k| {
            let y = h.y + (0.05 + ROW * k as f32) * s;
            let rows = y as i32..(y + ROW * s) as i32;
            self.staff.cover.mean_in(columns.clone(), rows) < MIN_INK
        })
    }

    /// Some prints have very short stems where two voices share a staff. There, a clear black head at the end of the stem will
    /// do, if the other voice has a note with the opposite stem at the same place, or both share the head.
    fn on_short_stems(&self, stems: &[Stem], found: &[NoteHead]) -> Vec<NoteHead> {
        const LENGTH: std::ops::Range<f32> = 1.6..2.6;
        const MIN_SCORE: f32 = 0.9;
        const MAX_WHITE: f32 = 0.02;
        const MIN_FREE: f32 = 1.6;
        /// The black one touches its other side.
        const MIN_HALF: f32 = 0.55;
        const MIN_WHITE: f32 = 0.35;
        let s = self.s;
        let used = |m: &&Stem| found.iter().any(|h| self.is_on(m, h));
        let short = |m: &&Stem| LENGTH.contains(&((m.bottom - m.top) / s)) && !self.on_barline(m.x);
        let black = |h: &&NoteHead| h.kind[0].value == HeadKind::Filled && h.size == 1.0;
        let head = |m: &Stem| {
            let ways = [
                (StemDirection::Up, m.bottom, m.top),
                (StemDirection::Down, m.top, m.bottom),
            ];
            let hits = ways.into_iter().flat_map(|(direction, end, free)| {
                let up = direction == StemDirection::Up;
                let x = m.x + if up { -0.55 } else { 0.55 } * s * self.staff.head_size;
                let near = move |k: &i32| (self.staff.step_y(*k) - end).abs() <= 0.6 * s;
                let hits = self.steps.clone().filter(near);
                let hits = hits.map(move |k| self.match_step(&self.normal, k, x, up));
                let clear = move |h: &Hit| {
                    h.score >= MIN_SCORE
                        && self.white(h, &self.normal) <= MAX_WHITE
                        && (h.y - free).abs() >= MIN_FREE * s
                        && self.has_ledgers(h, &self.normal)
                };
                // The other voice is on the side away from the stem.
                let other = move |h: &Hit| {
                    found.iter().filter(black).any(|o| {
                        let away = if up { h.step - o.step } else { o.step - h.step };
                        o.stem.is_some_and(|d| d != direction)
                            && (o.view.0 - h.x).abs() < 0.4 * s
                            && (away >= 2 || away == 0 && self.is_line(m.x, h.y, free))
                    })
                };
                hits.filter(clear).filter(other).map(move |h| (h, direction, free))
            });
            let (hit, direction, free) = hits.max_by(|a, b| a.0.score.total_cmp(&b.0.score))?;
            Some(NoteHead {
                tip: Some((m.x, free)),
                ..self.note(&hit, &self.normal, Some(direction))
            })
        };
        // Half notes right beside a black head of the same pitch, whose own stem goes up as well
        let half = |m: &Stem| {
            let x = m.x - 0.55 * s * self.staff.head_size;
            let near = |k: &i32| (self.staff.step_y(*k) - m.bottom).abs() <= 0.8 * s;
            let hits = self.steps.clone().filter(near);
            let hits = hits.map(|k| self.match_step(&self.normal, k, x, true));
            let clear = |h: &Hit| {
                let twin = |o: &NoteHead| {
                    let beside = (1.0..1.8).contains(&((h.x - o.view.0) / s));
                    o.step == h.step && beside && o.stem == Some(StemDirection::Up)
                };
                h.score >= MIN_HALF
                    && self.white(h, &self.normal) >= MIN_WHITE
                    && h.y - m.top >= MIN_FREE * s
                    && self.has_ledgers(h, &self.normal)
                    && found.iter().filter(black).any(twin)
            };
            let hit = hits.filter(clear).max_by(|a, b| a.score.total_cmp(&b.score))?;
            Some(NoteHead {
                tip: Some((m.x, m.top)),
                ..self.note(&hit, &self.normal, Some(StemDirection::Up))
            })
        };
        stems
            .iter()
            .filter(short)
            .filter(|m| !used(m))
            .filter_map(|m| head(m).or_else(|| half(m)))
            .collect()
    }

    /// Grace notes with a flag or in pairs on a beam, whose head is only half as large as that of the main note.
    fn tiny_graces(&self, strokes: &[Stem], found: &[NoteHead]) -> Vec<NoteHead> {
        const SIZE: f32 = 0.55;
        const LENGTH: std::ops::Range<f32> = 1.7..3.2;
        const MIN_SCORE: f32 = 0.8;
        const MAX_WHITE: f32 = 0.05;
        /// If the middle is nearly all black, a ragged rim will do.
        const MIN_RAGGED: f32 = 0.77;
        const BLACK: f32 = 0.045;
        /// In a blurred print, it can be paler, but then nothing else may be there.
        const MAX_PALE_WHITE: f32 = 0.14;
        const MAX_BESIDE: f32 = 0.2;
        const REACH: std::ops::Range<f32> = 0.9..3.2;
        const MIN_FLAG: f32 = 0.7;
        const MAX_BELOW: f32 = 0.3;
        /// The slur to the main note can begin right below a clear head.
        const CLEAR: f32 = 0.92;
        const MAX_SLUR: f32 = 0.45;
        /// Between the stems of a pair
        const PAIR: std::ops::Range<f32> = 1.0..2.6;
        const PAIR_LENGTH: std::ops::Range<f32> = 1.6..3.5;
        let (s, cover) = (self.s, &self.staff.cover);
        let t = Template::new(HEAD, SIZE, 22.0, s * self.staff.head_size);
        // The barline on its left and its own rim look like a pale half note.
        let pale = |h: &NoteHead| h.kind[0].value == HeadKind::Hollow && h.score < 0.8 && !self.known.old;
        let alone = |m: &&Stem| LENGTH.contains(&((m.bottom - m.top) / s)) && !self.on_barline(m.x);
        let has_flag = |m: &&Stem| {
            let rows = (m.top + 0.3 * s) as usize..(m.top + 1.3 * s) as usize;
            let rows: Vec<usize> = rows.filter(|&y| y < cover.height() && cover.known(y)).collect();
            let columns = (m.x + 0.15 * s) as usize..((m.x + 0.75 * s) as usize).min(cover.width());
            let dark = |y: &&usize| columns.clone().any(|x| cover.at(x, **y) >= 0.5);
            rows.iter().filter(dark).count() as f32 >= MIN_FLAG * rows.len().max(1) as f32
        };
        // Half notes have no flags, so the white between such a small head and its accidental is none.
        let between = |m: &Stem, o: &NoteHead| {
            const MIN_SMALL: f32 = 0.85;
            let x = m.x - 0.55 * SIZE * s * self.staff.head_size;
            let hollow = o.kind[0].value == HeadKind::Hollow && o.stem == Some(StemDirection::Up);
            hollow && self.is_on(m, o) && has_flag(&m) && {
                let h = self.match_step(&t, o.step, x, true);
                (h.y - m.bottom).abs() <= 0.6 * s && h.score >= MIN_SMALL && self.white(&h, &t) <= MAX_WHITE
            }
        };
        let used = |m: &&Stem| found.iter().any(|h| self.is_on(m, h) && !pale(h) && !between(m, h));
        let head = |m: &Stem, paired: bool| {
            let x = m.x - 0.55 * SIZE * s * self.staff.head_size;
            let near = |k: &i32| (self.staff.step_y(*k) - m.bottom).abs() <= 0.6 * s;
            let hits = self.steps.clone().filter(near).map(|k| self.match_step(&t, k, x, true));
            let no_half = found.iter().any(|o| between(m, o));
            let clear = |h: &Hit| {
                let (w, d) = (HEAD.0 * SIZE * s, HEAD.1 * SIZE * s);
                let columns = (h.x - 0.8 * w).max(0.0) as i32..(h.x + 0.5 * w) as i32;
                let below = cover.mean_in(columns, (h.y + 1.35 * d) as i32..(h.y + 2.1 * d) as i32);
                let white = self.white(h, &t);
                h.score >= if white <= BLACK { MIN_RAGGED } else { MIN_SCORE }
                    && (white <= MAX_WHITE
                        || !paired
                            && white <= MAX_PALE_WHITE
                            && below <= MAX_BESIDE
                            && !self.inside_sign(h.x, h.y, &[]))
                    && below
                        <= if h.score >= CLEAR || no_half {
                            MAX_SLUR
                        } else {
                            MAX_BELOW
                        }
                    && h.x >= self.first_x
                    && self.has_ledgers(h, &t)
            };
            let free = |h: &Hit| {
                let beside = |o: &NoteHead| {
                    let better = if paired {
                        o.score >= h.score
                    } else {
                        !pale(o) && !between(m, o)
                    };
                    better && (o.view.0 - h.x).abs() < 0.8 * s && (o.view.1 - h.y).abs() < 0.8 * s
                };
                let main = |o: &NoteHead| {
                    let after = REACH.contains(&((o.view.0 - h.x) / s));
                    after && (o.view.1 - h.y).abs() < 3.0 * s && o.size == 1.0
                };
                let page = self.staff.geometry.to_page(h.x, h.y);
                !found.iter().any(beside)
                    && (paired || found.iter().any(|o| main(o) || between(m, o)))
                    && !self.known.on_sign(page)
            };
            let hits = hits.filter(clear).filter(free);
            let hit = hits.max_by(|a, b| a.score.total_cmp(&b.score))?;
            Some(NoteHead {
                tip: Some((m.x, m.top)),
                size: CUE_SIZE,
                // Smaller than any cue note
                grace: (!paired).then_some(Grace::Plain),
                ..self.note(&hit, &t, Some(StemDirection::Up))
            })
        };
        let single = strokes.iter().filter(alone).filter(|m| !used(m));
        let mut out: Vec<NoteHead> = single.filter(has_flag).filter_map(|m| head(m, false)).collect();
        // Pairs can also follow a trill, right before the next measure.
        let has_beam_at = |a: &Stem, b: &Stem, down: (f32, f32)| {
            let columns = a.x as usize + 3..(b.x as usize).saturating_sub(2).min(cover.width());
            let thick = |x: &usize| {
                let (left, right) = (a.top + down.0, b.top + down.1);
                let y = left + (right - left) * (*x as f32 - a.x) / (b.x - a.x);
                let rows = (y - 0.3 * s).max(0.0) as usize..((y + 0.5 * s) as usize).min(cover.height());
                rows.into_iter().filter(|&y| cover.at(*x, y) >= 0.5).count() as f32 >= 0.12 * s
            };
            columns.clone().filter(thick).count() as f32 >= 0.9 * columns.len() as f32
        };
        // Other strokes can touch the beam from above, so that a stem seems to begin there.
        let has_beam = |a: &Stem, b: &Stem| {
            let longer = [0.0, 0.4, 0.8, 1.2].map(|d| d * s);
            let mut both = longer.iter().flat_map(|&d| [(d, 0.0), (0.0, d)]);
            both.find(|d| has_beam_at(a, b, *d))
        };
        let short = |m: &&Stem| PAIR_LENGTH.contains(&((m.bottom - m.top) / s)) && !self.on_barline(m.x);
        let better = |m: &Stem, n: &NoteHead| found.iter().all(|h| !self.is_on(m, h) || h.score < n.score);
        let short: Vec<&Stem> = strokes.iter().filter(short).collect();
        for (a, b) in short.iter().flat_map(|a| short.iter().map(move |b| (a, b))) {
            if PAIR.contains(&((b.x - a.x) / s))
                && (a.top - b.top).abs() <= 1.1 * s
                && let Some(down) = has_beam(a, b)
            {
                let pair = [head(a, true), head(b, true)];
                let fits = |(n, m): (&Option<NoteHead>, &Stem)| n.as_ref().is_some_and(|n| better(m, n));
                if pair.iter().zip([**a, **b].iter()).all(fits) {
                    // The stems only go up to the beam.
                    let ends = [a.top + down.0, b.top + down.1];
                    let heads = pair.into_iter().flatten().zip(ends);
                    out.extend(heads.map(|(h, y)| NoteHead {
                        tip: h.tip.map(|t| (t.0, y)),
                        // Their beams are as thin as they are small.
                        size: SIZE,
                        ..h
                    }));
                }
            }
        }
        out
    }

    /// Hollow heads keep more distance to an accidental. The stem of a small note and the rim of the head after it look
    /// like a flat.
    fn inside_sign(&self, x: f32, y: f32, small: &[(f32, f32)]) -> bool {
        const MIN_SURE: f32 = 0.45;
        let is_stem = |a: &Accidental| {
            let at = |t: &(f32, f32)| (t.0 - a.view[0]).abs() < 0.35 * self.s && t.1 < a.view[3];
            a.score < MIN_SURE && a.kind == AccidentalKind::Flat && !a.manual && small.iter().any(at)
        };
        let (x, y) = self.staff.geometry.to_page(x, y);
        let s = self.staff.staff.spacing_at(x);
        let near = |a: &Accidental| (a.x - x).abs() < 0.8 * s && (a.y - y).abs() < 0.8 * s;
        !self.staff.written && self.known.accidentals.iter().any(|a| near(a) && !is_stem(a))
    }

    fn on_barline(&self, u: f32) -> bool {
        let m = 0.2 * self.s;
        self.bars.iter().any(|b| (b.u0 - m..b.u1 + m).contains(&u))
    }

    /// Adds a head unless there already is a better one in the same place.
    /// Whether there is ink at the height `y` of a stem at `x`
    fn ink_at(&self, x: f32, y: f32) -> bool {
        let cover = &self.staff.cover;
        let inside = y >= 0.0 && (y as usize) < cover.height() && x >= 1.0;
        let columns = (x as usize).saturating_sub(1)..(x as usize + 3).min(cover.width());
        inside && columns.into_iter().any(|x| cover.at(x, y as usize) >= 0.5)
    }

    fn merge(&self, found: &mut Vec<NoteHead>, head: NoteHead) {
        let s = self.s;
        let clash = |k: &NoteHead| {
            // Two heads on the same step do not overlap; a head and its dot can look like a second, hollow one.
            let reach = if k.step == head.step { 1.0 } else { 0.7 };
            let near = (k.x - head.x).abs() < reach * s * k.size.min(head.size) && (k.step - head.step).abs() <= 1;
            near && !unison(k, &head, s)
        };
        if found.iter().any(|k| clash(k) && k.score >= head.score) {
            return;
        }
        found.retain(|k| !clash(k));
        found.push(head);
    }

    /// Long, thin vertical strokes, usually stems.
    fn strokes(&self) -> Vec<Stem> {
        /// Thin part of the stroke. Two flags leave little of a stem.
        const MIN_THIN: f32 = 0.6;
        const MAX_WRITTEN: f32 = 0.45;
        let mut stems = self.strokes_with(MIN_THIN, if self.staff.written { MAX_WRITTEN } else { MAX_STEM });
        if self.known.old {
            let below = self.staff.step_y(-5);
            let new = |m: &Stem| {
                let near = |o: &Stem| (o.x - m.x).abs() < 0.7 * self.s && o.top < m.bottom && m.top < o.bottom;
                m.bottom > below + 2.0 * self.s && !stems.iter().any(near)
            };
            let thick = self.strokes_with(MIN_THIN, MAX_THICK_STEM);
            let thick: Vec<Stem> = thick.into_iter().filter(new).collect();
            // The heads are at the right side of such a stem.
            let left = |m: &Stem| thick.iter().any(|o| (0.1..0.6 * self.s).contains(&(o.x - m.x)));
            let thick: Vec<Stem> = thick.iter().filter(|m| !left(m)).copied().collect();
            stems.extend(thick);
            stems.sort_by(|a, b| a.x.total_cmp(&b.x));
        }
        stems
    }

    /// `min_thin`: length of the part that is thinner than `max_width`
    fn strokes_with(&self, min_thin: f32, max_width: f32) -> Vec<Stem> {
        const MIN_STROKE: f32 = 1.6;
        /// Largest gap in staff spacings; stems of old prints often come in pieces.
        const MAX_GAP: f32 = 0.2;
        const MAX_OLD_GAP: f32 = 0.35;
        // Far from the staff, the next stroke is often a letter or a note of the neighboring staff.
        let staff = self.staff.step_y(9)..self.staff.step_y(-9);
        let max_gap = |y: usize| {
            let old = self.known.old && staff.contains(&(y as f32));
            (if old { MAX_OLD_GAP } else { MAX_GAP } * self.s) as usize
        };
        let cover = &self.staff.cover;
        let (w, h) = (cover.width(), cover.height());
        struct Column {
            stem: Stem,
            weight: usize,
        }
        // Outside the staff, there is only a line if it can be seen.
        let lines = self.staff.step_y(5)..self.staff.step_y(-5);
        let no_ledger = |x: usize, y: usize| {
            let white = || (x - 1..=x + 1).all(|x| cover.at(x, y) < 0.15);
            !self.known.old && !lines.contains(&(y as f32)) && white()
        };
        let mut columns: Vec<Column> = Vec::new();
        for x in 1..w - 1 {
            // Slightly slanted stems: neighboring columns count too.
            let black = |y: usize| self.runs[y * w + x - 1..=y * w + x + 1].iter().any(|&n| n > 0);
            let mut y = 0;
            while y < h {
                if !black(y) || !cover.known(y) {
                    y += 1;
                    continue;
                }
                // At line height it is always dark, so a stroke can neither start, end nor break there.
                let (start, mut end, mut gap) = (y, y, 0);
                while y < h && gap <= max_gap(y) {
                    if cover.known(y) || no_ledger(x, y) {
                        if black(y) {
                            (end, gap) = (y, 0);
                        } else {
                            gap += 1;
                        }
                    }
                    y += 1;
                }
                // Strokes ending at a line reach at least into it.
                let band = (0.15 * self.s) as usize;
                let (mut start, mut end) = (start, end);
                if start > band && !cover.known(start - 1) {
                    start -= band;
                }
                if end + band < h - 1 && !cover.known(end + 1) {
                    end += band;
                }
                let thin_rows = (start..=end)
                    .filter(|&y| (x - 1..=x + 1).any(|x| self.is_thin(x, y, max_width)))
                    .count();
                if (end - start) as f32 >= MIN_STROKE * self.s && thin_rows as f32 >= min_thin * self.s {
                    let thin = (start..=end).filter(|&y| self.is_thin(x, y, max_width));
                    // Pale pixels count less, but the darkest ones must not outweigh the length.
                    let weight = thin.map(|y| (100.0 * cover.at(x, y).min(0.5)) as usize).sum();
                    columns.push(Column {
                        stem: Stem {
                            x: x as f32 + 0.5,
                            top: start as f32,
                            bottom: end as f32 + 1.0,
                        },
                        weight,
                    });
                }
            }
        }
        // Adjacent columns belong to the same stroke; the one with the most ink represents it.
        columns.sort_by_key(|c| std::cmp::Reverse(c.weight));
        let mut stems: Vec<Stem> = Vec::new();
        for Column { stem: c, .. } in columns {
            let same = |s: &Stem| (s.x - c.x).abs() < 0.35 * self.s && s.top < c.bottom && c.top < s.bottom;
            if !stems.iter().any(same) {
                stems.push(c);
            }
        }
        stems.sort_by(|a, b| a.x.total_cmp(&b.x));
        stems
    }

    /// White share in the middle of a head.
    fn white(&self, h: &Hit, t: &Template) -> f32 {
        1.0 - self.staff.cover.mean(h.x, h.y, &t.core)
    }

    /// How much brighter is the middle of a head than its rim? Filled heads are pale all over in some scans.
    fn hole(&self, h: &Hit, t: &Template) -> f32 {
        const MIN_INK: f32 = 0.85;
        let rim = [&t.rim, &t.wide_rim].map(|area| self.staff.cover.mean(h.x, h.y, area));
        let paper = 1.0 - self.staff.cover.mean(h.x, h.y, &t.core) / rim[0].max(rim[1]).max(MIN_INK);
        paper.min(self.white(h, t)).max(0.0)
    }

    /// The hole of a head on a staff line, above and below that line: in small scans, it takes most of a narrow one.
    fn hole_beside_line(&self, h: &Hit, t: &Template) -> f32 {
        const LINE: f32 = 0.16;
        if self.known.old || self.coarse || !self.staff.is_small() || h.step.abs() > 4 || h.step % 2 != 0 {
            return 0.0;
        }
        let line = self.staff.step_y(h.step) - h.y;
        let beside = |p: &&Span| (p.dy as f32 - line).abs() > LINE * self.s;
        let core: Vec<Span> = t.core.iter().filter(beside).copied().collect();
        1.0 - self.staff.cover.mean(h.x, h.y, &core)
    }

    /// Two long strokes side by side look like a hollow head on a stem, but are a double barline.
    fn without_double_bars(&self, chords: &mut [Chord], strokes: &[Stem]) {
        const MIN_COMMON: f32 = 3.0;
        const SURE: f32 = 0.9;
        const EDGE: f32 = 0.8;
        const MIN_BEYOND: f32 = 1.5;
        let s = self.s;
        // The stem of a black note of the voice above can go on along the rims of the half notes below it.
        let voices: Vec<Stem> = chords
            .iter()
            .filter(|c| !self.known.old && !self.coarse && !self.on_barline(c.0.x))
            .filter(|c| {
                let black = |h: &NoteHead| h.kind[0].value == HeadKind::Filled && h.size == 1.0 && h.score >= SURE;
                c.1.iter().any(|h| black(h) && h.stem == Some(StemDirection::Up))
            })
            .map(|c| c.0)
            .collect();
        for (stem, heads) in chords {
            let hollow = |h: &NoteHead| h.kind[0].value == HeadKind::Hollow;
            let beside = |h: &NoteHead, o: &Stem| {
                let distance = (o.x - stem.x) * (h.view.0 - stem.x).signum();
                let common = stem.bottom.min(o.bottom) - stem.top.max(o.top);
                (0.5 * s..1.3 * s).contains(&distance) && common >= MIN_COMMON * s
            };
            let chord = heads.len() >= 2
                && heads
                    .iter()
                    .all(|h| hollow(h) && h.score >= SURE && h.stem == Some(StemDirection::Down));
            let is_voice = |o: &Stem| chord && voices.contains(o) && o.top < stem.top - s;
            // The edges of half notes on top of each other form a stroke, too, but the stem goes on beyond them.
            let ys = || heads.iter().map(|h| h.view.1);
            let (highest, lowest) = (ys().fold(f32::MAX, f32::min), ys().fold(f32::MIN, f32::max));
            let is_edge = |o: &Stem| {
                let within = o.top > highest - EDGE * s && o.bottom < lowest + EDGE * s;
                heads.len() >= 2 && within && (o.top - stem.top).max(stem.bottom - o.bottom) >= MIN_BEYOND * s
            };
            let is_double = |h: &NoteHead| strokes.iter().any(|o| beside(h, o) && !is_voice(o) && !is_edge(o));
            // Between a stem with clear black heads and its flag there is only paper.
            const MIN_BLACK: f32 = 0.8;
            if heads.iter().any(|h| hollow(h) && is_double(h)) {
                heads.retain(|h| !hollow(h) && h.score >= MIN_BLACK);
            }
        }
    }

    /// The blurred edges of two heads on top of each other form a stroke at the side without the stem. It is no longer than the
    /// two together, while the stem at the other side goes on.
    fn without_edges_of_chords(&self, chords: &mut [Chord]) {
        const CLEAR: f32 = 0.9;
        const MARGIN: f32 = 1.5;
        const MIN_STEM: f32 = 2.0;
        let s = self.s;
        let all = chords.to_vec();
        for (edge, heads) in chords.iter_mut().filter(|c| !c.1.is_empty()) {
            let side = |(stem, own): &Chord| {
                let clear = own.len() >= 2
                    && own
                        .iter()
                        .all(|h| h.score >= CLEAR && h.kind[0].value == HeadKind::Filled);
                let (top, bottom) = own
                    .iter()
                    .fold((f32::MAX, f32::MIN), |r, h| (r.0.min(h.y), r.1.max(h.y)));
                let middle = own.iter().map(|h| h.x).sum::<f32>() / own.len().max(1) as f32;
                let across = (edge.x - middle) * (stem.x - middle) < 0.0 && (edge.x - middle).abs() < 0.9 * s;
                let within = edge.top > top - MARGIN * s && edge.bottom < bottom + MARGIN * s;
                let goes_on = top - stem.top > MIN_STEM * s || stem.bottom - bottom > MIN_STEM * s;
                clear && across && within && goes_on
            };
            if all.iter().any(side) {
                heads.clear();
            }
        }
    }

    /// In small photos letters of the lyrics run into the heads above them and look like a second stem. They are only
    /// kept as such if there are other notes of a second voice nearby.
    fn without_letters(&self, chords: &mut [Chord]) {
        const NEARBY: f32 = 8.0;
        /// A second stem at the same head does not make it fit better.
        const ALIKE: f32 = 0.1;
        const LONG: f32 = 2.4;
        let s = self.s;
        let all: Vec<NoteHead> = chords.iter().flat_map(|c| c.1.iter().cloned()).collect();
        let twins = |a: &NoteHead, b: &NoteHead| {
            let opposite = a.stem.is_some() && b.stem.is_some() && a.stem != b.stem;
            opposite && (a.x - b.x).abs() < s && (a.y - b.y).abs() < 0.6 * s
        };
        let is_twin = |h: &NoteHead| all.iter().any(|o| twins(h, o));
        let second_voice = |h: &NoteHead| {
            let near = |o: &NoteHead| o.stem == h.stem && (o.x - h.x).abs() < NEARBY * s;
            all.iter().any(|o| near(o) && !is_twin(o))
        };
        // The lyrics are below the staff, so a stroke that runs through half of it is a stem.
        let long = |stem: &Stem, h: &NoteHead| stem.bottom.min(self.staff.step_y(-4)) - h.y >= LONG * s;
        let better = |h: &NoteHead| all.iter().all(|o| !twins(h, o) || h.score >= o.score + ALIKE);
        let letter = |h: &NoteHead| h.stem == Some(StemDirection::Down) && is_twin(h) && !second_voice(h) && !better(h);
        for (stem, heads) in chords {
            heads.retain(|h| !letter(h) || long(stem, h) || self.stands_alone(stem, h.y));
        }
    }

    /// Is the part of the stem below a head a line of its own? Next to a stroke of a letter there is more ink. The slur of
    /// the voice may begin at one side.
    fn stands_alone(&self, stem: &Stem, y: f32) -> bool {
        const MIN_LENGTH: f32 = 2.3;
        const MAX_DARK: f32 = 0.1;
        const MAX_SLUR: f32 = 0.65;
        let (s, cover) = (self.s, &self.staff.cover);
        let rows = (y + 0.9 * s) as usize..((stem.bottom + 0.3 * s) as usize).min(cover.height());
        let rows: Vec<usize> = rows.filter(|&y| cover.known(y)).collect();
        let dark = |side: f32| {
            let columns = (3..=11).map(|k| (stem.x + side * 0.1 * k as f32 * s).max(0.0) as usize);
            let columns: Vec<usize> = columns.filter(|&x| x < cover.width()).collect();
            let ink = rows.iter().filter(|&&y| columns.iter().any(|&x| cover.at(x, y) >= 0.5));
            ink.count() as f32 / rows.len().max(1) as f32
        };
        let (left, right) = (dark(-1.0), dark(1.0));
        stem.bottom - y >= MIN_LENGTH * s && left.min(right) <= MAX_DARK && left.max(right) <= MAX_SLUR
    }

    /// Extra tolerance for blurred images, in staff spacings.
    fn play(&self) -> f32 {
        (0.6 * (self.staff.line_widths[0] / self.s - 0.25)).clamp(0.0, 0.12)
    }

    /// Is the dark run at this pixel narrow enough for a stem?
    fn thin(&self, x: usize, y: usize) -> bool {
        let thick = self.known.old && y as f32 > self.staff.step_y(-5);
        self.is_thin(x, y, if thick { MAX_THICK_STEM } else { MAX_STEM })
    }

    fn is_thin(&self, x: usize, y: usize, max_width: f32) -> bool {
        /// Compared with the staff lines, which are blurred just as much.
        const MAX_RATIO: f32 = 1.5;
        let n = self.runs[y * self.staff.cover.width() + x] as f32;
        n > 0.0 && n <= (max_width * self.s).max(MAX_RATIO * self.staff.line_widths[0] + 1.0)
    }

    /// Next to the last head, a stem is a thin line. Rests and letters are thick there.
    fn leaves_head_thin(&self, stem: &Stem, y: f32, size: f32, up: bool, clear: bool) -> bool {
        const CLEARANCE: f32 = 0.7;
        const LENGTH: f32 = 0.6;
        const MIN_THIN: f32 = 0.6;
        let s = self.s;
        let sign = if up { -1.0 } else { 1.0 };
        let x = stem.x as usize;
        let (mut thin, mut n) = (0, 0);
        for d in 0..(LENGTH * s) as i32 {
            let y = y + sign * (CLEARANCE * size * s + d as f32);
            if y < 0.0 || y as usize >= self.staff.cover.height() || !self.staff.cover.known(y as usize) {
                continue;
            }
            let free = (x - 1..=x + 1).any(|x| self.thin(x, y as usize));
            // The beam of small notes can follow right away.
            if clear && size < 1.0 && !free && n > 0 && thin == n {
                break;
            }
            n += 1;
            thin += free as i32;
        }
        // In small photos, the stroke through a grace note starts right above the head. Beyond it, the stem is thin again.
        let crossed = || {
            const STROKE: f32 = 0.25;
            let rows = (0..(LENGTH * s) as i32).map(|d| y + sign * (CLEARANCE * size * s + d as f32));
            let known = |y: &f32| *y >= 0.0 && (*y as usize) < self.staff.cover.height();
            let rows = rows.filter(known).map(|y| y as usize);
            let free: Vec<bool> = rows
                .filter(|&y| self.staff.cover.known(y))
                .map(|y| (x - 1..=x + 1).any(|x| self.thin(x, y)))
                .collect();
            let beyond = free.iter().position(|&f| f).unwrap_or(free.len());
            let least = (STROKE * s) as usize;
            beyond <= least && free.len() >= beyond + least && free[beyond..].iter().all(|&f| f)
        };
        thin as f32 >= MIN_THIN * n as f32 || self.coarse && clear && size < 1.0 && crossed()
    }

    /// Does an accidental end right before the head at this place?
    fn behind_sign(&self, x: f32, y: f32, min_score: f32) -> bool {
        let s = self.s;
        let own = self.known.accidentals.iter().filter(|a| a.staff == self.index);
        own.filter(|a| a.score >= min_score || a.manual).any(|a| {
            let [_, top, right, bottom] = a.view;
            (x - 1.2 * s..x - 0.4 * s).contains(&right) && top < y + 0.5 * s && bottom > y - 0.5 * s
        })
    }

    /// Black head of one voice right above a chord of half notes of the other one: where the half notes touch each other,
    /// they look like more black heads on the stem of the first voice.
    /// Returns the stems of the half notes.
    fn half_notes_below_black_ones(&self, chords: &mut [Chord]) -> Vec<Stem> {
        const MIN_SCORE: f32 = 0.85;
        const MIN_WHITE: f32 = 0.45;
        const SURE: f32 = 0.9;
        /// The stem of the black head goes on beside all of the half notes.
        const LONGEST: f32 = 9.0;
        let mut settled = Vec::new();
        let stems: Vec<Stem> = chords.iter().map(|c| c.0).collect();
        for [down, up] in self.pairs_of_stems(&stems, LONGEST) {
            let of = |stem: Stem| chords.iter().position(|c| c.0 == stem);
            let (Some(down), Some(up)) = (of(down), of(up)) else {
                continue;
            };
            let halves = [&self.steep, &self.wide].into_iter().find_map(|t| {
                let hits = self.chord(&chords[down].0, StemDirection::Down, t);
                let clear = |h: &Hit| h.score >= MIN_SCORE && self.white(h, t) >= MIN_WHITE;
                let tip = (chords[down].0.x, chords[down].0.bottom);
                let note = |h: &Hit| NoteHead {
                    tip: Some(tip),
                    ..self.note(h, t, Some(StemDirection::Down))
                };
                let notes = || hits.iter().map(note);
                (hits.len() > 1 && hits.iter().all(clear)).then(|| notes().collect::<Vec<_>>())
            });
            let Some(halves) = halves else {
                continue;
            };
            let top = halves.iter().map(|h| h.step).max().unwrap_or(0);
            let black = |h: &NoteHead| h.kind[0].value == HeadKind::Filled;
            let own = |h: &NoteHead| h.stem == Some(StemDirection::Up);
            let (mut above, below): (Vec<_>, Vec<_>) = chords[up].1.iter().cloned().partition(|h| h.step > top);
            let part = |h: &NoteHead| {
                let reach = if black(h) { 1 } else { 0 };
                halves.iter().any(|o| (o.step - h.step).abs() == reach)
            };
            if above.is_empty() {
                // It can be missing because the stem goes on beside the half notes.
                let (stem, t) = (chords[up].0, &self.normal);
                let x = stem.x - 0.55 * t.width * self.s * self.staff.head_size;
                let hits = (top + 2..=top + 5).map(|k| self.match_step(t, k, x, true));
                let clear = |h: &Hit| h.score >= SURE && self.white(h, t) <= MIN_HOLE && h.y > stem.top + 1.6 * self.s;
                above.extend(
                    hits.filter(clear)
                        .max_by(|a, b| a.score.total_cmp(&b.score))
                        .map(|h| NoteHead {
                            tip: Some((stem.x, stem.top)),
                            ..self.note(&h, t, Some(StemDirection::Up))
                        }),
                );
            }
            let sure = above.iter().all(|h| black(h) && own(h)) && above.iter().any(|h| h.score >= SURE);
            if sure && below.iter().all(|h| own(h) && part(h)) {
                chords[down].1 = halves;
                chords[up].1 = above;
                settled.push(chords[down].0);
            }
        }
        settled
    }

    /// See [`Self::pairs`]. `longest`: length in staff spacings
    fn pairs_of_stems(&self, strokes: &[Stem], longest: f32) -> Vec<[Stem; 2]> {
        const DISTANCE: std::ops::Range<f32> = 0.9..1.4;
        let s = self.s;
        let stem = |m: &&Stem| {
            (2.0..longest).contains(&((m.bottom - m.top) / s)) && !self.on_barline(m.x) && !self.in_sign(m, self.known)
        };
        let stems: Vec<&Stem> = strokes.iter().filter(stem).collect();
        let pair = |a: &Stem, b: &Stem| {
            let common = a.bottom.min(b.bottom) - a.top.max(b.top);
            DISTANCE.contains(&((b.x - a.x) / s)) && b.top < a.top - s && b.bottom < a.bottom && common > s
        };
        let all = stems.iter().flat_map(|a| stems.iter().map(move |b| [**a, **b]));
        all.filter(|[a, b]| pair(a, b)).collect()
    }

    /// Does the stem of the other voice pass right beside a small head at this place?
    fn beside_stem(&self, x: f32, y: f32, left: bool) -> bool {
        let s = self.s;
        // The black edges of touching heads look like a stem as well, but there is no paper between them.
        let free = |other: &Stem| {
            let from = other.x + if left { 0.2 } else { -0.45 } * s;
            let paper = |dy: f32| {
                let (x, y) = (floor(from), floor(y + dy * s));
                self.staff.cover.total(x..x + (0.25 * s) as i32, y - 1..y + 2) < 0.3 * 0.75 * s
            };
            // Where two hollow heads touch, the ink goes from stem to stem, between their holes.
            let hole = |dy: f32| {
                let (y, r) = (y + dy * s, 0.15 * s);
                self.staff
                    .cover
                    .mean_in((x - r) as i32..(x + r) as i32, (y - r) as i32..(y + r) as i32)
                    < 0.5
            };
            (paper(0.0) || !hole(-0.5) || !hole(0.5)) && (paper(-0.7) || paper(0.7))
        };
        self.pairs.get().is_some_and(|pairs| {
            pairs.iter().any(|[down, up]| {
                let (own, other) = if left { (up, down) } else { (down, up) };
                // Where both stems go on beside both heads, the upper head belongs to the stem that points up.
                let middle = (down.top + up.bottom) / 2.0;
                let in_place = if left {
                    y < middle + 0.2 * s || up.bottom < y + 0.25 * s
                } else {
                    y > middle - 0.2 * s || down.top > y - 0.25 * s
                };
                in_place
                    && x > down.x + 0.3 * s
                    && x < up.x - 0.3 * s
                    && free(other)
                    && [own, other]
                        .iter()
                        .all(|m| m.top < y + 0.4 * s && m.bottom > y - 0.4 * s)
            })
        })
    }

    /// Best head on a step near `x`. `far_left`: the left side has to be white.
    /// The stem at the end of a beam can be missing altogether in small photos. The beam still ends right above or below its
    /// head.
    fn heads_at_beam_ends(&self, found: &[NoteHead]) -> Vec<NoteHead> {
        const MIN_SCORE: f32 = 0.85;
        const MIN_BAND: f32 = 0.6;
        let s = self.s;
        let cover = &self.staff.cover;
        let (w, h) = (cover.width() as i32, cover.height() as i32);
        let half = (0.13 * s) as i32;
        // Mean ink of a piece of a beam
        let band = |x0: f32, x1: f32, y: f32| {
            let columns = (x0 as i32).clamp(0, w)..(x1 as i32).clamp(0, w);
            let rows: Vec<i32> = (y as i32 - half..=y as i32 + half).collect();
            let known = rows.iter().filter(|&&y| y >= 0 && y < h && cover.known(y as usize));
            let area = known.count() as f32 * (x1 - x0);
            let ink = cover.total(columns, rows[0]..rows[rows.len() - 1] + 1);
            // Too much of it can be hidden by a staff line.
            if area < 0.5 * rows.len() as f32 * (x1 - x0) {
                0.0
            } else {
                ink / area
            }
        };
        let beam_at = |x: f32, y: f32, up: bool| {
            let sign = if up { -1.0 } else { 1.0 };
            // Left and right end of a beam
            let ends = |y: f32| {
                [1.0, -1.0].into_iter().any(|side| {
                    let part = |from: f32, to: f32| {
                        let (a, b) = (x + side * from * s, x + side * to * s);
                        band(a.min(b), a.max(b), y)
                    };
                    let goes_on = [0.2, 0.6, 1.0].iter().all(|&d| part(d, d + 0.4) >= MIN_BAND);
                    goes_on && part(-0.8, -0.3) < 0.15
                })
            };
            let rows = (2.2 * s) as i32..(4.2 * s) as i32;
            // The outermost row first
            rows.rev().map(|d| y + sign * d as f32).find(|&y| ends(y))
        };
        let taken = |x: f32, y: f32| {
            let close = |(u, v): (f32, f32)| (u - x).abs() < 1.3 * s && (v - y).abs() < 1.5 * s;
            // The end of a beam looks like a head, too.
            let near = |h: &NoteHead| close((h.x, h.y)) || h.tip.is_some_and(close);
            found.iter().any(near) || self.known.on_sign(self.staff.geometry.to_page(x, y))
        };
        let mut hits: Vec<(Hit, StemDirection, (f32, f32))> = Vec::new();
        let first = self.staff.geometry.left_edge() + 3.0 * s;
        for step in -8..=8 {
            let y = self.staff.step_y(step);
            for x in (first as i32..w).step_by((0.3 * s) as usize) {
                let near = x as f32 - 0.7 * s..x as f32 + 0.7 * s;
                let ink = cover.total(
                    near.start as i32..near.end as i32,
                    (y - 0.4 * s) as i32..(y + 0.4 * s) as i32,
                );
                if ink < 0.2 * s * s || self.on_barline(x as f32) || taken(x as f32, y) {
                    continue;
                }
                let hit = self.match_step(&self.normal, step, x as f32, true);
                if hit.score < MIN_SCORE {
                    continue;
                }
                for up in [true, false] {
                    let (direction, aside, away) = if up {
                        (StemDirection::Up, 0.55, &self.normal.right)
                    } else {
                        (StemDirection::Down, -0.55, &self.normal.left)
                    };
                    let stem = hit.x + aside * s;
                    let free = cover.mean(hit.x, hit.y, away) < 0.3;
                    if let Some(end) = beam_at(stem, hit.y, up).filter(|_| free) {
                        hits.push((hit, direction, (stem, end)));
                    }
                }
            }
        }
        // A hollow head can interrupt a blurred staff line, which then ends like a beam. But a beam has another note.
        if !self.coarse {
            let own = hits.iter().map(|h| (h.1, h.2));
            let others = found.iter().filter_map(|h| h.stem.zip(h.tip));
            let ends: Vec<(StemDirection, (f32, f32))> = own.chain(others).collect();
            hits.retain(|(_, direction, tip)| {
                ends.iter().any(|(other, (x, y))| {
                    let (dx, dy) = ((x - tip.0).abs(), (y - tip.1).abs());
                    other == direction && (1.3 * s..8.0 * s).contains(&dx) && dy <= 0.4 * s + 0.3 * dx
                })
            });
        }
        hits.sort_by(|a, b| b.0.score.total_cmp(&a.0.score));
        let mut out: Vec<NoteHead> = Vec::new();
        for (hit, direction, tip) in hits {
            if out.iter().all(|o| (o.x - hit.x).abs() > 1.3 * s) {
                let note = self.note(&hit, &self.normal, Some(direction));
                out.push(NoteHead { tip: Some(tip), ..note });
            }
        }
        out
    }

    /// Is there a line without gaps between two heights? The sides of heads can look like a part of it, and a slur bends away.
    fn is_line(&self, x: f32, a: f32, b: f32) -> bool {
        const MIN_INK: f32 = 0.9;
        let cover = &self.staff.cover;
        let black = |y: i32| (-2..=2).any(|d| cover.mean_in(x as i32 + d..x as i32 + d + 1, y..y + 1) > 0.5);
        let rows = a.min(b) as i32..a.max(b) as i32;
        let rows: Vec<i32> = rows.filter(|&y| y >= 0 && cover.known(y as usize)).collect();
        rows.iter().filter(|&&y| black(y)).count() as f32 >= MIN_INK * rows.len() as f32
    }

    /// The other head of a second belongs to the other voice if the stroke at its side goes on to the other direction and
    /// has no head yet.
    fn divide_seconds(&self, stems: &[Stem], found: &mut [NoteHead]) {
        const MAX_DISTANCE: f32 = 0.45;
        const MIN_LENGTH: f32 = 2.3;
        const MAX_BEYOND: f32 = 1.2;
        let s = self.s;
        let unused = |m: &&Stem| !found.iter().any(|h| self.is_on(m, h)) && !self.on_barline(m.x);
        let unused: Vec<&Stem> = stems.iter().filter(unused).collect();
        for m in unused {
            let other = |h: &&NoteHead| {
                let (Some(tip), Some(direction)) = (h.tip, h.stem) else {
                    return false;
                };
                // Direction from the stem to a head on its other side; the free end of the new stem is there as well.
                let side = if direction == StemDirection::Up { 1.0 } else { -1.0 };
                let (start, end) = if side > 0.0 {
                    (m.top, m.bottom)
                } else {
                    (m.bottom, m.top)
                };
                let main = |o: &NoteHead| o.tip == h.tip && (o.x - tip.0) * side < 0.0 && (o.step - h.step).abs() == 1;
                let edge = h.x - side * 0.55 * s * self.staff.head_size;
                (h.x - tip.0) * side > 0.0
                    && h.size == 1.0
                    && (m.x - edge).abs() <= MAX_DISTANCE * s
                    && (end - h.y) * side >= MIN_LENGTH * s
                    && (h.y - start) * side <= MAX_BEYOND * s
                    && self.is_line(m.x, h.y + 0.7 * s * side, h.y + 2.1 * s * side)
                    && found.iter().any(main)
            };
            if let Some(k) = found.iter().position(|h| other(&h)) {
                let up = found[k].stem == Some(StemDirection::Up);
                found[k].stem = Some(if up { StemDirection::Down } else { StemDirection::Up });
                found[k].tip = Some((m.x, if up { m.bottom } else { m.top }));
            }
        }
    }

    /// A half note next to one of the other voice can seem to be a step closer to it, because the ink of that one
    /// counts for it. The step further away is right if it fits as well.
    fn move_from_second(&self, found: &mut [NoteHead]) {
        const MAX_LOSS: f32 = 0.1;
        let half = |h: &NoteHead| h.kind[0].value == HeadKind::Hollow && h.stem.is_some();
        for i in 0..found.len() {
            let h = &found[i];
            let beside = |o: &&NoteHead| {
                let apart = (0.5 * self.s..1.3 * self.s).contains(&(o.x - h.x).abs());
                half(o) && o.stem != h.stem && (o.step - h.step).abs() == 1 && apart
            };
            let Some(step) = found.iter().find(beside).map(|o| 2 * h.step - o.step) else {
                continue;
            };
            let taken =
                |o: &NoteHead| (o.x - h.x).abs() < 1.3 * self.s && (o.step - step).abs() <= 1 && o.stem == h.stem;
            if !half(h) || found.iter().enumerate().any(|(k, o)| k != i && taken(o)) {
                continue;
            }
            let up = h.stem == Some(StemDirection::Up);
            let best = [&self.normal, &self.wide]
                .map(|t| self.match_step(t, step, h.x, up))
                .into_iter()
                .max_by(|a, b| a.score.total_cmp(&b.score));
            if let Some(hit) = best.filter(|b| b.score >= h.score - MAX_LOSS) {
                (found[i].step, found[i].x, found[i].y) = (hit.step, hit.x, hit.y);
            }
        }
    }

    fn match_step(&self, t: &Template, step: i32, x: f32, far_left: bool) -> Hit {
        self.match_shifted(t, step, x, far_left, 0.0)
    }

    /// The same around a place that much below the step
    fn match_shifted(&self, t: &Template, step: i32, x: f32, far_left: bool, shift: f32) -> Hit {
        if self.coarse {
            self.match_columns::<16>(t, step, x, far_left, shift)
        } else {
            self.match_columns::<8>(t, step, x, far_left, shift)
        }
    }

    /// Is the ink beside a head on a ledger line only the end of that line, which lies a little beside its step?
    fn is_ledger_end(&self, t: &Template, step: i32, (x, y): (f32, f32), left: bool) -> bool {
        const MAX_LINE: f32 = 0.35;
        if t.size < 1.0 || step.abs() < 6 || step % 2 != 0 {
            return false;
        }
        let area = if left { &t.left } else { &t.right };
        let (x0, x1) = area
            .iter()
            .fold((i32::MAX, i32::MIN), |(a, b), p| (a.min(p.x0), b.max(p.x1)));
        let reach = (0.6 * self.s) as i32;
        let dark = |dy: &i32| {
            self.staff
                .cover
                .mean_all(floor(x), floor(y) + dy, &[Span { dy: 0, x0, x1 }])
                >= 0.3
        };
        let rows: Vec<i32> = (-reach..=reach).filter(dark).collect();
        let (Some(first), Some(last)) = (rows.first(), rows.last()) else {
            return false;
        };
        ((last - first + 1) as f32) <= MAX_LINE * self.s && first.abs().max(last.abs()) as f32 <= 0.45 * self.s
    }

    /// `REACH`: enough columns for all positions that are tried.
    fn match_columns<const REACH: usize>(&self, t: &Template, step: i32, x: f32, far_left: bool, shift: f32) -> Hit {
        let y0 = self.staff.step_y(step) + shift;
        let mut best = Hit {
            step,
            x,
            y: y0,
            score: -1.0,
        };
        // Heads of small photos are wider and not exactly beside their stem.
        let jx = if self.coarse { 0.3 } else { 0.18 };
        let (jx, jy) = ((jx * self.s) as i32, (0.12 * self.s) as i32);
        let x0 = floor(x - jx as f32);
        for dy in -jy..=jy {
            let row = floor(y0 + dy as f32);
            let all: [f32; REACH] = self.staff.cover_solid.means(x0, row, &t.inside);
            let cores: [f32; REACH] = self.staff.cover.means(x0, row, &t.core);
            let mut rims: Option<[[f32; REACH]; 2]> = None;
            let mut sides: Option<[[f32; REACH]; 2]> = None;
            for dx in -jx..=jx {
                let (x, y) = (x + dx as f32, y0 + dy as f32);
                let i = (floor(x) - x0) as usize;
                let mut inside = all[i];
                // Small gaps in the rim let the hole leak, so that it is not filled. Then the rim alone counts.
                if 1.0 - cores[i] > 0.35 {
                    let rims =
                        rims.get_or_insert_with(|| [&t.rim, &t.wide_rim].map(|r| self.staff.cover.means(x0, row, r)));
                    let rim = rims[0][i].max(rims[1][i]);
                    inside = inside.max(rim + 0.1);
                    // Gaps between other symbols can be filled as well, but have no rim. The lines cut off the ends of
                    // steep heads.
                    let on_line = step.abs() <= 4 && step % 2 == 0 && inside >= 0.9;
                    let closed = all[i] >= 0.85;
                    let steep = t.steep && !self.known.old && (1.0 - cores[i] >= 0.9 || on_line || closed);
                    let min_rim = match (steep, on_line) {
                        (false, _) => MIN_RIM,
                        (true, false) => MIN_STEEP_RIM,
                        (true, true) => 0.5,
                    };
                    if rim < min_rim {
                        continue;
                    }
                }
                let distance = 0.004 * (dx.abs() + dy.abs()) as f32;
                // Ink beside the head can only make it worse.
                if inside < 0.6 || inside - distance <= best.score {
                    continue;
                }
                let (far, corners) = if far_left {
                    (&t.left, &t.left_corners)
                } else {
                    (&t.right, &t.right_corners)
                };
                // Not `cover_solid`: the gap between a head and an accidental can be filled like a hole.
                let means = || [far, corners].map(|area| self.staff.cover.means(x0, row, area));
                // Beams and thick strokes also fill the corners next to the oval.
                let [mut far, mut corners] = sides.get_or_insert_with(means).map(|all| all[i]);
                // The accidental of the note may touch it.
                // In front of a clear head, a blurred sign will do.
                let clear = !self.known.old && !self.coarse && inside >= 0.9 && cores[i] >= 0.9 && corners < 0.15;
                let min_sign = if clear { 0.0 } else { CERTAIN };
                if far_left && far > 0.0 && self.behind_sign(x, y, min_sign) {
                    far = 0.0;
                    corners *= 0.5;
                }
                if t.size < 1.0 && far > 0.0 && cores[i] >= 0.9 && self.beside_stem(x, y, far_left) {
                    far = 0.0;
                    corners *= 0.5;
                }
                if far > 0.3 && clear && self.is_ledger_end(t, step, (x, y), far_left) {
                    far = 0.0;
                }
                let score = inside - 0.6 * far - 0.7 * corners - distance;
                if score > best.score {
                    best = Hit { step, x, y, score };
                }
            }
        }
        best
    }

    /// If only one head of a chord of half notes has the usual shape, the others may be steeper.
    fn complete_with_steep(&self, stem: &Stem, best: &mut (f32, Vec<NoteHead>)) {
        let (mean, heads) = best;
        let hollow = |h: &NoteHead| h.kind[0].value == HeadKind::Hollow;
        let [only] = heads.as_slice() else { return };
        let (Some(direction), true) = (only.stem, hollow(only) && only.size >= 1.0) else {
            return;
        };
        let hits = self.chord(stem, direction, &self.steep);
        let steep = hits.iter().map(|h| h.score).sum::<f32>() / hits.len().max(1) as f32;
        let all: Vec<NoteHead> = hits
            .iter()
            .map(|h| NoteHead {
                tip: only.tip,
                ..self.note(h, &self.steep, Some(direction))
            })
            .collect();
        if hits.len() > 1 && steep > *mean && all.iter().all(hollow) && hits.iter().any(|h| h.step == only.step) {
            (*mean, *heads) = (steep, all);
        }
    }

    /// Is there without doubt a small black head at the lower end of the stem, and no other one?
    fn is_small_note(&self, stem: &Stem) -> bool {
        const SURE: f32 = 0.88;
        self.is_small_note_of(stem, SURE)
    }

    /// The stem of a note right behind a sign runs beside its strokes like another one.
    fn is_note_right_behind_a_sign(&self, m: &Stem, strokes: &[Stem]) -> bool {
        const MIN_SCORE: f32 = 0.9;
        let s = self.s;
        let sign = strokes.iter().any(|right| {
            let left = |o: &Stem| o.x < right.x && o.top < right.bottom && right.top < o.bottom;
            let near = |o: &Stem| (0.3 * s..0.8 * s).contains(&(right.x - o.x));
            right.x < m.x && are_twins(m, right, s, false) && strokes.iter().any(|o| left(o) && near(o))
        });
        let own = |h: &NoteHead| h.stem == Some(StemDirection::Down) && h.score >= MIN_SCORE && h.view.0 > m.x;
        sign && self.heads_on(m).iter().any(own)
    }

    /// The same for a more blurred one right above a clear head of the other voice, whose stem points down.
    fn is_small_note_above(&self, stem: &Stem, strokes: &[Stem]) -> bool {
        const MIN_SCORE: f32 = 0.82;
        const SURE: f32 = 0.9;
        const BELOW: std::ops::Range<f32> = 1.4..4.5;
        let s = self.s;
        let near =
            |o: &&Stem| (0.0..1.8 * s).contains(&(stem.x - o.x)) && BELOW.contains(&((o.top - stem.bottom) / s + 0.5));
        let main = |o: &Stem| {
            let clear = |h: &NoteHead| h.score >= SURE && h.size == 1.0 && h.stem == Some(StemDirection::Down);
            let heads = self.heads_on(o);
            !heads.is_empty() && heads.iter().all(clear)
        };
        !self.coarse && self.is_small_note_of(stem, MIN_SCORE) && strokes.iter().filter(near).any(main)
    }

    fn is_small_note_of(&self, stem: &Stem, min_score: f32) -> bool {
        const LENGTH: std::ops::Range<f32> = 1.7..2.9;
        if self.known.old {
            return false;
        }
        match self.heads_on(stem).as_slice() {
            [h] => {
                let filled = h.kind[0].value == HeadKind::Filled;
                // In small photos, accidentals look similar.
                let own = || LENGTH.contains(&((h.view.1 - stem.top) / self.s)) && !self.in_sign(stem, self.known);
                let small = if self.coarse { h.small && own() } else { h.size < 1.0 };
                small && filled && h.score >= min_score && h.stem == Some(StemDirection::Up)
            }
            _ => false,
        }
    }

    /// In a blurred print, the stem between a black head and the next staff line can be lost. Only heads without another stem
    /// are considered.
    fn complete_broken_stems(&self, chords: &mut [Chord]) {
        const MAX_GAP: f32 = 1.25;
        const LENGTH: std::ops::Range<f32> = 2.5..4.0;
        const SURE: f32 = 0.85;
        const MIN_STROKE: f32 = 1.6;
        let (s, t) = (self.s, &self.normal);
        let known: Vec<NoteHead> = chords.iter().flat_map(|c| &c.1).cloned().collect();
        let offset = 0.55 * t.width * s * self.staff.head_size;
        for (stem, heads) in chords.iter_mut().filter(|c| c.1.is_empty()) {
            if stem.bottom - stem.top < MIN_STROKE * s {
                continue;
            }
            let longer = |up: bool| {
                let (end, free) = if up {
                    (stem.bottom, stem.top)
                } else {
                    (stem.top, stem.bottom)
                };
                let x = if up { stem.x - offset } else { stem.x + offset };
                let gap = |y: f32| if up { y - end } else { end - y } / s;
                let near = |k: &i32| (0.0..MAX_GAP).contains(&gap(self.staff.step_y(*k)));
                let fits = |h: &Hit| {
                    let line = (end.min(h.y) as usize..end.max(h.y) as usize).any(|y| !self.staff.cover.known(y));
                    let black = h.score >= SURE && self.white(h, t) <= 0.15 && self.has_ledgers(h, t);
                    let other = |o: &NoteHead| (o.x - h.x).abs() < s && (o.step - h.step).abs() <= 1;
                    line && black && LENGTH.contains(&((h.y - free).abs() / s)) && !known.iter().any(other)
                };
                let all = self.steps.clone().filter(near).map(|k| self.match_step(t, k, x, up));
                let head = all.filter(fits).max_by(|a, b| a.score.total_cmp(&b.score))?;
                Some(match up {
                    true => Stem {
                        bottom: head.y,
                        ..*stem
                    },
                    false => Stem { top: head.y, ..*stem },
                })
            };
            if let Some(whole) = longer(false).or_else(|| longer(true)) {
                (*stem, *heads) = (whole, self.heads_on(&whole));
            }
        }
    }

    /// The end of a wide half note at its stem looks like a small head, but one with a large hole.
    fn half_instead_of_small(&self, stem: &Stem, best: &mut (f32, Vec<NoteHead>)) {
        const MIN_HOLE: f32 = 0.25;
        let [head] = &best.1[..] else { return };
        let Some(direction) = head.stem.filter(|_| head.size < 1.0) else {
            return;
        };
        let (step, x, y, score) = (head.step, head.x, head.y, head.score);
        if self.white(&Hit { step, x, y, score }, &self.cue) < MIN_HOLE {
            return;
        }
        let hits = self.chord(stem, direction, &self.wide);
        if let [hit] = &hits[..]
            && hit.step == step
            && hit.score > score
        {
            let half = NoteHead {
                tip: head.tip,
                ..self.note(hit, &self.wide, Some(direction))
            };
            *best = (hit.score, vec![half]);
        }
    }

    /// The hole of a steep half note and the line through it look like a small head, mostly only in one of a chord.
    fn steep_instead_of_small(&self, stem: &Stem, best: &mut (f32, Vec<NoteHead>)) {
        const MIN_HOLE: f32 = 0.25;
        const MIN_MEAN: f32 = 0.82;
        const MIN_WHITE: f32 = 0.7;
        let white = |h: &NoteHead| {
            let (step, x, y, score) = (h.step, h.x, h.y, h.score);
            self.white(&Hit { step, x, y, score }, &self.cue)
        };
        let small = |h: &NoteHead| h.size < 1.0 && white(h) >= MIN_HOLE;
        let Some(first) = best.1.first().filter(|_| !self.known.old && !self.coarse) else {
            return;
        };
        let (Some(direction), tip) = (first.stem, first.tip) else {
            return;
        };
        if !best.1.iter().all(small) {
            return;
        }
        let hits = self.chord(stem, direction, &self.steep);
        let mean = hits.iter().map(|h| h.score).sum::<f32>() / hits.len().max(1) as f32;
        let same = |h: &NoteHead| hits.iter().any(|o| (o.step - h.step).abs() <= 1);
        let open = hits.iter().all(|h| self.white(h, &self.steep) >= MIN_WHITE);
        if mean >= MIN_MEAN && open && hits.len() >= best.1.len() && best.1.iter().all(same) {
            let note = |h: &Hit| NoteHead {
                tip,
                ..self.note(h, &self.steep, Some(direction))
            };
            *best = (mean, hits.iter().map(note).collect());
        }
    }

    fn heads_on(&self, stem: &Stem) -> Vec<NoteHead> {
        const SURE: f32 = 0.88;
        const VAGUE: f32 = 0.76;
        const CLEAR: f32 = 0.95;
        const MIN_OWN: f32 = 0.8;
        const MIN_BEYOND: f32 = 0.7;
        let mut best: (f32, Vec<NoteHead>) = (0.0, Vec::new());
        // Flags look like steep hollow heads, so the usual shape comes first in both directions.
        for shapes in [[&self.normal, &self.cue], [&self.wide, &self.steep]] {
            // A blurred black one can be the edge of the next head below a hollow one.
            let vague = !self.known.old && !self.coarse && best.1.len() == 1 && best.0 < VAGUE;
            if best.0 > 0.0 && !vague {
                self.complete_with_steep(stem, &mut best);
                break;
            }
            let ways = [StemDirection::Up, StemDirection::Down].into_iter();
            for (direction, t) in ways.flat_map(|d| shapes.map(|t| (d, t))) {
                let hits = self.chord(stem, direction, t);
                if hits.is_empty() {
                    continue;
                }
                let mean = hits.iter().map(|h| h.score).sum::<f32>() / hits.len() as f32;
                // In blurred photos, a small head fits between two steps as well as a usual one on the right step.
                let between =
                    |n: &NoteHead| n.stem == Some(direction) && n.size == 1.0 && (n.step - hits[0].step).abs() == 1;
                let usual = self.staff.is_small() && t.size < 1.0 && hits.len() == 1 && best.1.len() == 1;
                if usual && best.0 >= mean - 0.06 && between(&best.1[0]) {
                    continue;
                }
                // A small head of the staff above or below at the end of a long stem does not outweigh a chord.
                let single_cue = t.size < 1.0 && hits.len() == 1 && best.1.len() > 1;
                // The white between a beam and a slur looks like a half note at the other end of the stem.
                let filled = |k: HeadKind| best.1.iter().all(|h| h.kind[0].value == k);
                let hollow = hits.iter().all(|h| self.white(h, t) > MIN_HOLE);
                let beam = self.known.old && best.0 >= 0.9 && filled(HeadKind::Filled) && hollow;
                // A stem cannot go on beyond a head at its end, so the direction with one more head there is right.
                let more = hits.len() > best.1.len() && !best.1.is_empty() && best.1.iter().all(|h| h.score >= SURE);
                let whole = !self.known.old
                    && more
                    && hits.iter().all(|h| h.score >= SURE)
                    && best.1.iter().all(|b| hits.iter().any(|h| h.step == b.step));
                let fewer = !self.known.old
                    && hits.len() < best.1.len()
                    && best.1.iter().all(|h| h.score >= SURE && h.stem != Some(direction))
                    && hits.iter().all(|h| best.1.iter().any(|b| h.step == b.step));
                if fewer {
                    continue;
                }
                // The white between two beams looks like a half note at the other end of the stem of a small note.
                let printed = !self.known.old && !self.coarse;
                let sure = best.0 >= SURE && best.1.iter().all(|h| h.size < 1.0 && h.stem != Some(direction));
                if printed && sure && filled(HeadKind::Filled) && !best.1.is_empty() && t.size == 1.0 && hollow {
                    continue;
                }
                let single = hits.iter().all(|h| h.step == hits[0].step);
                // A flag looks like a small black head, but the stem goes on beyond it to its own end.
                let is_flag = |h: &Hit| {
                    let [own] = &best.1[..] else { return false };
                    let black = own.kind[0].value == HeadKind::Filled && own.size == 1.0 && own.score >= MIN_OWN;
                    let usual = black && own.stem == Some(StemDirection::Up) && direction == StemDirection::Down;
                    usual && h.y - stem.top >= MIN_BEYOND * self.s
                };
                if printed && t.size < 1.0 && single && !hollow && is_flag(&hits[0]) {
                    continue;
                }
                let small = printed
                    && t.size < 1.0
                    && mean >= SURE
                    && !hollow
                    && filled(HeadKind::Hollow)
                    && best.1.iter().all(|h| h.stem != Some(direction));
                // Neither does it because of a doubtful second beside the clear black head.
                let clear = !self.coarse
                    && hollow
                    && filled(HeadKind::Filled)
                    && best.1.iter().all(|h| h.stem != Some(direction));
                let clearest = best.1.iter().map(|h| h.score).filter(|_| clear).fold(0.0, f32::max);
                if clearest >= CLEAR && clearest > mean && t.size == 1.0 {
                    continue;
                }
                if whole || small || mean > best.0 + if single_cue { 0.1 } else { 0.0 } + if beam { 0.05 } else { 0.0 }
                {
                    let tip = match direction {
                        StemDirection::Up => stem.top,
                        StemDirection::Down => stem.bottom,
                    };
                    let note = |h: &Hit| NoteHead {
                        tip: Some((stem.x, tip)),
                        ..self.note(h, t, Some(direction))
                    };
                    best = (mean, hits.iter().map(note).collect());
                }
            }
        }
        self.half_instead_of_small(stem, &mut best);
        self.steep_instead_of_small(stem, &mut best);
        if self.coarse {
            // The size of such small heads says nothing.
            for h in &mut best.1 {
                h.small = h.size < 1.0;
                h.size = 1.0;
            }
        } else {
            self.add_other_size(stem, &mut best.1);
        }
        if !self.known.old {
            self.steep_instead(stem, &mut best);
            if !self.coarse {
                self.small_instead(stem, &mut best.1);
            }
        }
        // In small photos, no pores can be seen.
        if self.known.worn || self.coarse {
            if best.1.is_empty() {
                best.1 = self.ragged_third(stem);
            }
            self.add_ragged(stem, &mut best.1);
        }
        if self.known.old {
            self.wide_instead(stem, &mut best.1);
            self.add_wide(stem, &mut best.1);
        } else if !self.coarse {
            self.add_shifted(stem, &mut best.1);
            self.agree_on_kind(stem, &mut best.1);
            self.add_other_voice(stem, &mut best.1);
            self.add_before_ledger(stem, &mut best.1);
        }
        best.1
    }

    /// A black head at the end of the stem whose own ledger line is too pale, while there is another one on the next line
    /// further out.
    fn add_before_ledger(&self, stem: &Stem, heads: &mut Vec<NoteHead>) {
        const CLEAR: f32 = 0.88;
        const MAX_WHITE: f32 = 0.05;
        let (s, t) = (self.s, &self.normal);
        let [h] = heads.as_slice() else { return };
        let (Some(direction), Some(tip)) = (h.stem, h.tip) else {
            return;
        };
        let clear = h.kind[0].value == HeadKind::Filled && h.size == 1.0 && h.score >= CLEAR;
        let step = h.step - 2 * h.step.signum();
        if !clear || step.abs() < 6 || step % 2 != 0 {
            return;
        }
        let up = direction == StemDirection::Up;
        let (x, end) = if up {
            (stem.x - 0.55 * s * self.staff.head_size, stem.bottom)
        } else {
            (stem.x + 0.55 * s * self.staff.head_size, stem.top)
        };
        let hit = self.match_step(t, step, x, up);
        if hit.score >= CLEAR && self.white(&hit, t) <= MAX_WHITE && (hit.y - end).abs() <= 0.5 * s {
            heads.push(NoteHead {
                tip: Some(tip),
                ..self.note(&hit, t, Some(direction))
            });
        }
    }

    /// Further black heads of a chord whose clear heads are all a little above or below their steps, as the lines are not
    /// followed exactly there.
    fn add_shifted(&self, stem: &Stem, heads: &mut Vec<NoteHead>) {
        const CLEAR: f32 = 0.88;
        const MIN_FREE: f32 = 2.0;
        let (s, t) = (self.s, &self.normal);
        let Some(first) = heads.first() else { return };
        let (direction, tip) = (first.stem, first.tip);
        let shift = |h: &NoteHead| h.view.1 - self.staff.step_y(h.step);
        let own = shift(first);
        let clear = |h: &NoteHead| h.kind[0].value == HeadKind::Filled && h.size == 1.0 && h.score >= CLEAR;
        let shifted = |h: &NoteHead| (shift(h) - own).abs() <= 1.0;
        if own.abs() < 0.08 * s || !heads.iter().all(|h| clear(h) && shifted(h)) {
            return;
        }
        let (Some(direction), Some(tip)) = (direction, tip) else {
            return;
        };
        let up = direction == StemDirection::Up;
        let x = stem.x + if up { -0.55 } else { 0.55 } * s * self.staff.head_size;
        let free = |step: &i32| {
            let y = self.staff.step_y(*step);
            let inside = y > stem.top - 0.5 * s && y < stem.bottom + 0.5 * s;
            inside && (y - tip.1).abs() >= MIN_FREE * s && !heads.iter().any(|h| (h.step - step).abs() < 2)
        };
        let shifts = [own, own * 1.6];
        let hits = self.steps.clone().filter(free).filter_map(|step| {
            let all = shifts.map(|d| self.match_shifted(t, step, x, up, d));
            let best = all.into_iter().max_by(|a, b| a.score.total_cmp(&b.score))?;
            let black = best.score >= CLEAR && self.white(&best, t) <= 0.08;
            (black && self.has_ledgers(&best, t)).then_some(best)
        });
        let more: Vec<NoteHead> = hits
            .map(|h| NoteHead {
                tip: Some(tip),
                ..self.note(&h, t, Some(direction))
            })
            .collect();
        for h in more {
            if heads.iter().all(|o| (o.step - h.step).abs() >= 2) {
                heads.push(h);
            }
        }
    }

    /// Ledger lines are only drawn for a head on or beyond them. If the chord has none there, one is damaged, or it does
    /// not stand exactly in its place.
    fn heads_at_ledgers(&self, chords: &mut [Chord], wholes: &[NoteHead]) {
        const MIN_SCORE: f32 = 0.6;
        const MIN_KNOWN: f32 = 0.8;
        const MIN_FREE: f32 = 2.0;
        let (s, t) = (self.s, &self.normal);
        let all: Vec<(f32, i32)> = chords
            .iter()
            .flat_map(|c| &c.1)
            .chain(wholes)
            .map(|h| (h.view.0, h.step))
            .collect();
        for (stem, heads) in chords.iter_mut() {
            let Some(first) = heads.first() else { continue };
            let (Some(direction), Some(tip)) = (first.stem, first.tip) else {
                continue;
            };
            let known = |h: &NoteHead| h.size == 1.0 && !h.cross && h.score >= MIN_KNOWN;
            if !heads.iter().all(known) {
                continue;
            }
            let up = direction == StemDirection::Up;
            let x = stem.x + if up { -0.55 } else { 0.55 } * s * self.staff.head_size;
            let hollow = heads.iter().all(|h| h.kind[0].value == HeadKind::Hollow);
            for sign in [-1, 1] {
                let last = (6..=12).step_by(2).take_while(|k| self.is_ledger(x, k * sign)).last();
                let Some(last) = last else { continue };
                let beyond = |&(at, step): &(f32, i32)| (at - x).abs() < 1.6 * s && step * sign >= last;
                if all.iter().any(beyond) {
                    continue;
                }
                // The head beyond the line can stand a little farther away from it.
                let tried = [(last, 0.0), (last + 1, 0.0), (last + 1, 0.2), (last + 1, 0.4)];
                let hits = tried.into_iter().filter_map(|(step, farther)| {
                    let hit = self.match_shifted(t, step * sign, x, up, -farther * s * sign as f32);
                    let on_stem = hit.y > stem.top - 0.7 * s
                        && hit.y < stem.bottom + 0.7 * s
                        && (hit.y - tip.1).abs() >= MIN_FREE * s;
                    let alike = if hollow {
                        self.white(&hit, t) >= 0.5
                    } else {
                        self.white(&hit, t) <= MIN_HOLE
                    };
                    let apart = heads.iter().all(|h| (h.view.1 - hit.y).abs() >= 0.8 * s);
                    (hit.score >= MIN_SCORE && on_stem && alike && apart).then_some(hit)
                });
                if let Some(hit) = hits.max_by(|a, b| a.score.total_cmp(&b.score)) {
                    heads.push(NoteHead {
                        tip: Some(tip),
                        ..self.note(&hit, t, Some(direction))
                    });
                }
            }
        }
    }

    /// Is there a ledger line at this step that ends right beside a head at `x`?
    fn is_ledger(&self, x: f32, step: i32) -> bool {
        const DARK: f32 = 0.4;
        const PALE: f32 = 0.25;
        let (s, cover) = (self.s, &self.staff.cover);
        let y = self.staff.step_y(step);
        let at = |dx: f32, dy: f32| {
            let (x, y) = (x + dx * s, y + dy * s);
            let inside = x >= 0.0 && y >= 0.0 && (x as usize) < cover.width() && (y as usize) < cover.height();
            if inside { cover.at(x as usize, y as usize) } else { 0.0 }
        };
        let darkest =
            |dx: f32, rows: std::ops::RangeInclusive<i32>| rows.map(|k| at(dx, 0.05 * k as f32)).fold(0.0, f32::max);
        let end = |side: f32| {
            let line = [0.66, 0.72, 0.78]
                .into_iter()
                .all(|d| darkest(side * d, -4..=4) >= DARK);
            let thin = [0.72, 0.78]
                .into_iter()
                .any(|d| darkest(side * d, 6..=9).max(darkest(side * d, -9..=-6)) <= PALE);
            let ends = (0..6).any(|k| darkest(side * (1.0 + 0.08 * k as f32), -4..=4) <= PALE);
            [line && thin && ends, line]
        };
        // Handwriting can run through one of the ends.
        let (left, right) = (end(-1.0), end(1.0));
        left[0] && right[1] || left[1] && right[0]
    }

    /// The strokes and bars of a sharp close to a chord look like heads a second away on the other side of its stem. But no
    /// stroke runs through a head. Returns the stems of these chords.
    fn without_signs_as_seconds(&self, chords: &mut [Chord], strokes: &[Stem]) -> Vec<Stem> {
        const SURE: f32 = 0.9;
        const BEYOND: f32 = 0.6;
        const BESIDE: std::ops::Range<f32> = 0.35..1.3;
        let s = self.s;
        let mut out = Vec::new();
        for (stem, heads) in chords.iter_mut() {
            // Heads are to the left of a stem that goes up.
            let usual = |h: &NoteHead| (h.view.0 < stem.x) == (h.stem == Some(StemDirection::Up));
            let crossed = |h: &NoteHead| {
                let side = (h.view.0 - stem.x).signum();
                strokes.iter().any(|o| {
                    let through = o.top <= h.view.1 - BEYOND * s && o.bottom >= h.view.1 + BEYOND * s;
                    through && BESIDE.contains(&((o.x - stem.x) * side / s))
                })
            };
            let (own, seconds): (Vec<&NoteHead>, Vec<&NoteHead>) = heads.iter().partition(|h| usual(h));
            let sure = own.iter().any(|h| h.score >= SURE);
            if sure && !seconds.is_empty() && seconds.iter().all(|h| crossed(h)) {
                heads.retain(|h| usual(h));
                out.push(*stem);
            }
        }
        out
    }

    /// Two voices with heads side by side can share one straight stroke: up from the left head, down from the right one,
    /// which is hollow.
    fn add_other_voice(&self, stem: &Stem, heads: &mut Vec<NoteHead>) {
        const SURE: f32 = 0.9;
        const MIN_STEM: f32 = 2.2;
        const MIN_WHITE: f32 = 0.35;
        // Near an end of the stroke, a flag looks like a hollow head.
        let long = MIN_STEM * self.s;
        let inside = |y: f32| (stem.top + long..=stem.bottom - long).contains(&y);
        let [head] = &heads[..] else {
            return;
        };
        if head.score < SURE || head.size != 1.0 || !inside(head.view.1) {
            return;
        }
        let up = head.stem == Some(StemDirection::Up) && head.kind[0].value == HeadKind::Filled;
        if !up {
            if head.stem == Some(StemDirection::Down) && head.kind[0].value == HeadKind::Hollow {
                heads.extend(self.black_beside_half(stem, head.step));
            }
            return;
        }
        let x = stem.x + 0.55 * self.normal.width * self.s * self.staff.head_size;
        let hits = (head.step - 1..=head.step + 1).map(|k| self.match_step(&self.normal, k, x, false));
        let fits = |h: &Hit| h.score >= SURE && self.white(h, &self.normal) >= MIN_WHITE && inside(h.y);
        let best = hits.filter(fits).max_by(|a, b| a.score.total_cmp(&b.score));
        heads.extend(best.map(|h| NoteHead {
            tip: Some((stem.x, stem.bottom)),
            ..self.note(&h, &self.normal, Some(StemDirection::Down))
        }));
    }

    /// The black head left of a stroke that goes on beyond the half note on its right. The two stems can be a little apart.
    fn black_beside_half(&self, stem: &Stem, step: i32) -> Option<NoteHead> {
        const MIN_SCORE: f32 = 0.86;
        const MAX_APART: f32 = 0.35;
        let x = stem.x - 0.55 * self.normal.width * self.s * self.staff.head_size;
        let places = (0..=(MAX_APART * self.s) as i32).flat_map(|d| (step - 1..=step + 1).map(move |k| (k, d as f32)));
        let hits = places.map(|(k, d)| self.match_step(&self.normal, k, x - d, true));
        let fits = |h: &Hit| h.score >= MIN_SCORE && self.white(h, &self.normal) <= MIN_HOLE;
        let best = hits.filter(fits).max_by(|a, b| a.score.total_cmp(&b.score))?;
        Some(NoteHead {
            tip: Some((stem.x, stem.top)),
            ..self.note(&best, &self.normal, Some(StemDirection::Up))
        })
    }

    /// Two black heads that touch each other look like a single one between them.
    fn third_for_single(&self, stem: &Stem, direction: StemDirection, step: i32) -> Option<[Hit; 2]> {
        const MIN_BOTH: f32 = 0.86;
        let up = direction == StemDirection::Up;
        let side = if up { -1.0 } else { 1.0 };
        let best = |k: i32| {
            let shapes: &[&Template] = match self.known.old || self.coarse {
                true => &[&self.steep],
                false => &[&self.steep, &self.normal, &self.wide],
            };
            let hits = shapes.iter().map(|t| {
                let x = stem.x + side * 0.55 * t.width * self.s * self.staff.head_size;
                (self.match_step(t, k, x, up), *t)
            });
            let sure =
                |(h, t): &(Hit, &Template)| h.score >= MIN_BOTH && self.white(h, t) < 0.2 && self.has_ledgers(h, t);
            let hits = hits.filter(sure).map(|h| h.0);
            hits.max_by(|a, b| a.score.total_cmp(&b.score))
        };
        Some([best(step - 1)?, best(step + 1)?])
    }

    /// The touching rims of two half notes a third apart look like a black head between them that fits worse. Returns those on
    /// this stem, as each of them can also belong to a voice of its own.
    fn halves_around(&self, stem: &Stem, direction: StemDirection, black: &NoteHead) -> Option<Vec<NoteHead>> {
        const MIN_SCORE: f32 = 0.83;
        const MIN_WHITE: f32 = 0.5;
        if self.known.old || self.coarse || black.size != 1.0 {
            return None;
        }
        let up = direction == StemDirection::Up;
        let (side, end) = if up { (-1.0, stem.bottom) } else { (1.0, stem.top) };
        let best = |k: i32| {
            let hits = [&self.steep, &self.normal, &self.wide].map(|t| {
                let x = stem.x + side * 0.55 * t.width * self.s * self.staff.head_size;
                (self.match_step(t, k, x, up), t)
            });
            let open = |(h, t): &(Hit, &Template)| {
                h.score >= MIN_SCORE.max(black.score) && self.white(h, t) >= MIN_WHITE && self.has_ledgers(h, t)
            };
            hits.into_iter()
                .filter(open)
                .max_by(|a, b| a.0.score.total_cmp(&b.0.score))
        };
        let both = [best(black.step - 1)?, best(black.step + 1)?];
        // The stem begins at the first one.
        let own = |h: &Hit| {
            if up {
                h.y < end + 0.5 * self.s
            } else {
                h.y > end - 0.5 * self.s
            }
        };
        let note = |(h, t): &(Hit, &Template)| NoteHead {
            tip: black.tip,
            ..self.note(h, t, Some(direction))
        };
        let found: Vec<NoteHead> = both.iter().filter(|b| own(&b.0)).map(note).collect();
        (!found.is_empty()).then_some(found)
    }

    /// Between the heads of a chord of steep half notes, the usual shape finds others that do not exist.
    fn steep_instead(&self, stem: &Stem, best: &mut (f32, Vec<NoteHead>)) {
        const MIN_MEAN: f32 = 0.86;
        const MIN_WHITE: f32 = 0.7;
        let (mean, heads) = best;
        let Some((direction, tip)) = heads.first().and_then(|h| Some((h.stem?, h.tip?))) else {
            return;
        };
        let hollow = |h: &NoteHead| h.kind[0].value == HeadKind::Hollow;
        if let [head] = heads.as_mut_slice()
            && !hollow(head)
        {
            // Its ledger line divides the hole.
            if head.step.abs() >= 6 && head.step % 2 == 0 && head.size == 1.0 {
                let half = self.chord(stem, direction, &self.steep);
                let clear = |h: &Hit| h.step == head.step && h.score >= head.score + 0.03;
                if let [h] = half.as_slice()
                    && clear(h)
                {
                    head.kind = vec![Candidate {
                        value: HeadKind::Hollow,
                        p: 1.0,
                    }];
                    return;
                }
            }
            if let Some(halves) = self.halves_around(stem, direction, head) {
                *heads = halves;
                return;
            }
            self.third_for_single(stem, direction, head.step)
                .into_iter()
                .for_each(|third| {
                    let note = |h: &Hit| NoteHead {
                        tip: Some(tip),
                        ..self.note(h, &self.steep, Some(direction))
                    };
                    *heads = third.iter().map(note).collect();
                });
            return;
        }
        if !heads.iter().any(hollow) || heads.iter().any(|h| h.size < 1.0) {
            return;
        }
        let steep = self.chord(stem, direction, &self.steep);
        let new = steep.iter().map(|h| h.score).sum::<f32>() / steep.len().max(1) as f32;
        let open = |h: &Hit| self.white(h, &self.steep) >= MIN_WHITE;
        // One more head, right where the stem begins
        let (up, s) = (direction == StemDirection::Up, self.s);
        let end = if up { stem.bottom } else { stem.top };
        let apart = |h: &Hit| heads.iter().all(|o| (o.step - h.step).abs() >= 2);
        let first = |h: &&Hit| (h.y - end).abs() < 0.5 * s && h.score >= 0.8 && open(h) && apart(h);
        if heads.iter().all(hollow)
            && let Some(first) = steep.iter().find(first)
        {
            // Together with its second on the other side of the stem
            let second = |h: &&Hit| {
                let other = (h.x - stem.x) * (first.x - stem.x) < 0.0;
                other
                    && (h.step - first.step).abs() == 1
                    && h.score >= 0.8
                    && open(h)
                    && heads.iter().all(|o| o.step != h.step)
            };
            // And those between it and the others
            let between = |h: &&Hit| {
                let same = (h.x - stem.x) * (first.x - stem.x) > 0.0;
                same && (h.step - first.step).abs() >= 2 && h.score >= 0.8 && open(h) && apart(h)
            };
            let second = steep.iter().find(second);
            let new = std::iter::once(first).chain(second).chain(steep.iter().filter(between));
            let new: Vec<&Hit> = new.collect();
            heads.extend(new.into_iter().map(|h| NoteHead {
                tip: Some(tip),
                ..self.note(h, &self.steep, Some(direction))
            }));
            return;
        }
        let same = steep.len() == heads.len() && steep.iter().all(|h| heads.iter().any(|o| o.step == h.step));
        if steep.len() > 1
            && steep.len() >= heads.len()
            && !same
            && new >= MIN_MEAN
            && new > *mean
            && steep.iter().all(open)
        {
            *mean = new;
            let note = |h: &Hit| NoteHead {
                tip: Some(tip),
                ..self.note(h, &self.steep, Some(direction))
            };
            *heads = steep.iter().map(note).collect();
        }
    }

    /// Half notes of old prints are wide: several that fit well outweigh a single normal one that does not.
    fn wide_instead(&self, stem: &Stem, heads: &mut Vec<NoteHead>) {
        const MIN_SCORE: f32 = 0.9;
        const MIN_WHITE: f32 = 0.6;
        let [only] = heads.as_slice() else { return };
        let (Some(direction), Some(tip)) = (only.stem, only.tip) else {
            return;
        };
        if only.kind[0].value != HeadKind::Hollow || only.score >= MIN_SCORE {
            return;
        }
        let wide = self.chord(stem, direction, &self.wide);
        if wide.len() > 1
            && wide
                .iter()
                .all(|h| h.score >= MIN_SCORE && self.white(h, &self.wide) >= MIN_WHITE)
        {
            *heads = wide
                .iter()
                .map(|h| NoteHead {
                    tip: Some(tip),
                    ..self.note(h, &self.wide, Some(direction))
                })
                .collect();
        }
    }

    /// The heads of a chord of half notes differ in width in old prints.
    fn add_wide(&self, stem: &Stem, heads: &mut Vec<NoteHead>) {
        const MIN_SCORE: f32 = 0.9;
        let [only] = heads.as_slice() else { return };
        let (Some(direction), Some(tip)) = (only.stem, only.tip) else {
            return;
        };
        if only.kind[0].value != HeadKind::Hollow || only.size != 1.0 {
            return;
        }
        let step = only.step;
        let more = self.chord(stem, direction, &self.wide);
        let fits = |h: &Hit| h.score >= MIN_SCORE && (h.step - step).abs() > 1 && self.white(h, &self.wide) > MIN_HOLE;
        if more.iter().all(fits) {
            heads.extend(more.iter().map(|h| NoteHead {
                tip: Some(tip),
                ..self.note(h, &self.wide, Some(direction))
            }));
        }
    }

    /// Small and normal heads can share a stem, for instance if a note is optional.
    /// The heads on a stem are either all hollow or all black. A ledger line through a hole makes it smaller.
    fn agree_on_kind(&self, stem: &Stem, heads: &mut Vec<NoteHead>) {
        const MIN_STEEP: f32 = 0.8;
        const MIN_CLEAR: f32 = 0.4;
        const MIN_WHITE: f32 = 0.2;
        let hollow = |h: &NoteHead| h.kind[0].value == HeadKind::Hollow;
        let mixed = heads.iter().any(hollow) && !heads.iter().all(hollow);
        let Some((direction, tip)) = heads.first().and_then(|h| Some((h.stem?, h.tip?))) else {
            return;
        };
        if !mixed || heads.iter().any(|h| h.size < 1.0) {
            return;
        }
        let half = |h: NoteHead| NoteHead {
            tip: Some(tip),
            kind: vec![Candidate {
                value: HeadKind::Hollow,
                p: 1.0,
            }],
            ..h
        };
        let steep = self.chord(stem, direction, &self.steep);
        let clear = |h: &Hit| h.score >= MIN_STEEP && self.white(h, &self.steep) >= MIN_WHITE;
        let better = |h: &Hit| self.white(h, &self.steep) >= MIN_CLEAR;
        if steep.len() >= heads.len() && steep.iter().all(clear) && steep.iter().any(better) {
            *heads = steep
                .iter()
                .map(|h| half(self.note(h, &self.steep, Some(direction))))
                .collect();
            return;
        }
        let white = |h: &NoteHead| 1.0 - self.staff.cover.mean(h.x, h.y, &self.normal.core);
        let clear = |h: &NoteHead| hollow(h) && h.score >= MIN_STEEP && white(h) >= MIN_CLEAR;
        if heads.iter().any(clear) && heads.iter().all(|h| white(h) >= MIN_WHITE) {
            *heads = heads.drain(..).map(half).collect();
        }
    }

    /// In worn copies, two ragged heads right at the end of a stem prove each other.
    fn ragged_third(&self, stem: &Stem) -> Vec<NoteHead> {
        let both = [StemDirection::Up, StemDirection::Down];
        self.ragged_pair(stem, &both, 0.8, 0.15)
    }

    fn ragged_pair(&self, stem: &Stem, ways: &[StemDirection], min_score: f32, max_white: f32) -> Vec<NoteHead> {
        /// One of them can be paler if it fits better.
        const MIN_PALE: f32 = 0.84;
        const MAX_PALE: f32 = 0.24;
        /// The stem ends in the outer head, and is this long beyond the inner one.
        const MAX_END: f32 = 0.6;
        const MIN_FREE: f32 = 2.0;
        let s = self.s;
        if self.coarse {
            return Vec::new();
        }
        let ways = ways
            .iter()
            .map(|&d| (d, if d == StemDirection::Up { -1.0 } else { 1.0 }));
        let pair = |(direction, side): (StemDirection, f32), step: i32| {
            let up = direction == StemDirection::Up;
            let (tip, end) = if up {
                (stem.top, stem.bottom)
            } else {
                (stem.bottom, stem.top)
            };
            let best = |step: i32| {
                let hits = [&self.normal, &self.steep, &self.wide].map(|t| {
                    let x = stem.x + side * 0.55 * t.width * s * self.staff.head_size;
                    (self.match_step(t, step, x, up), t)
                });
                let fits = |(h, t): &(Hit, &Template)| {
                    let max = if h.score >= MIN_PALE {
                        MAX_PALE.max(max_white)
                    } else {
                        max_white
                    };
                    h.score >= min_score && self.white(h, t) <= max && self.has_ledgers(h, t)
                };
                let hits = hits.into_iter().filter(fits);
                hits.max_by(|a, b| a.0.score.total_cmp(&b.0.score))
            };
            let inner = step + if up { 2 } else { -2 };
            let (outer_y, inner_y) = (self.staff.step_y(step), self.staff.step_y(inner));
            if (outer_y - end).abs() > MAX_END * s || (inner_y - tip).abs() < MIN_FREE * s {
                return None;
            }
            let pair = [best(step)?, best(inner)?];
            if pair.iter().all(|(h, t)| self.white(h, t) > max_white) {
                return None;
            }
            let note = |(h, t): &(Hit, &Template)| NoteHead {
                tip: Some((stem.x, tip)),
                kind: vec![Candidate {
                    value: HeadKind::Filled,
                    p: 1.0,
                }],
                ..self.note(h, t, Some(direction))
            };
            Some((pair[0].0.score + pair[1].0.score, pair.iter().map(note).collect()))
        };
        let pairs = ways
            .flat_map(|way| self.steps.clone().map(move |step| (way, step)))
            .filter_map(|(way, step)| pair(way, step));
        pairs
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map_or_else(Vec::new, |(_, heads)| heads)
    }

    /// In worn copies, the heads of a chord differ more. Next to a clear one, a ragged one will do.
    fn add_ragged(&self, stem: &Stem, heads: &mut Vec<NoteHead>) {
        const MIN_SCORE: f32 = 0.74;
        const MAX_WHITE: f32 = 0.22;
        /// Heads that fit better can have larger pores. Those of half notes are still whiter.
        const MIN_CLEAR: f32 = 0.79;
        const MAX_PORES: f32 = 0.34;
        /// A head in the middle of a third covers parts of both.
        const MIN_THIRD: [f32; 2] = [0.8, 0.68];
        /// Both neighbors in the chord prove the head between them.
        const MIN_BETWEEN: f32 = 0.67;
        const MAX_WHITE_BETWEEN: f32 = 0.3;
        /// Flags are closer to the free end of the stem.
        const MIN_FREE: f32 = 2.0;
        let s = self.s;
        let filled = |h: &NoteHead| h.kind[0].value == HeadKind::Filled && h.size == 1.0;
        let Some((direction, tip)) = heads.first().and_then(|h| Some((h.stem?, h.tip?))) else {
            return;
        };
        if !heads.iter().all(filled) {
            return;
        }
        let up = direction == StemDirection::Up;
        let side = if up { -1.0 } else { 1.0 };
        let steps: Vec<i32> = heads.iter().map(|h| h.step).collect();
        let between = |step: i32| steps.contains(&(step - 2)) && steps.contains(&(step + 2));
        let best = |step: i32| {
            let hits = [&self.normal, &self.steep, &self.wide].map(|t| {
                let x = stem.x + side * 0.55 * t.width * s * self.staff.head_size;
                (self.match_step(t, step, x, up), t)
            });
            let fits = |(h, t): &(Hit, &Template)| {
                let max = match h.score {
                    MIN_CLEAR.. => MAX_PORES,
                    _ if between(step) => MAX_WHITE_BETWEEN,
                    _ => MAX_WHITE,
                };
                self.white(h, t) <= max && self.has_ledgers(h, t)
            };
            let hits = hits.into_iter().filter(fits);
            hits.max_by(|a, b| a.0.score.total_cmp(&b.0.score))
        };
        let note = |(h, t): &(Hit, &Template)| NoteHead {
            tip: Some(tip),
            kind: vec![Candidate {
                value: HeadKind::Filled,
                p: 1.0,
            }],
            ..self.note(h, t, Some(direction))
        };
        if let [only] = heads.as_slice() {
            let (x, y) = only.view;
            let hit = Hit {
                step: only.step,
                x,
                y,
                score: only.score,
            };
            if self.white(&hit, &self.normal) > MIN_HOLE
                && let (Some(a), Some(b)) = (best(only.step - 1), best(only.step + 1))
                && a.0.score.max(b.0.score) >= MIN_THIRD[0]
                && a.0.score.min(b.0.score) >= MIN_THIRD[1]
            {
                *heads = vec![note(&a), note(&b)];
            }
        }
        for step in self.steps.clone() {
            let y = self.staff.step_y(step);
            let on_stem = y > stem.top - 0.7 * s && y < stem.bottom + 0.7 * s && (y - tip.1).abs() >= MIN_FREE * s;
            if on_stem
                && heads.iter().all(|h| (h.step - step).abs() >= 2)
                && let Some(more) =
                    best(step).filter(|m| m.0.score >= if between(step) { MIN_BETWEEN } else { MIN_SCORE })
            {
                // The better one of two neighbors
                let next = best(step + 1).is_some_and(|n| n.0.score > more.0.score);
                if !next || heads.iter().any(|h| (h.step - step - 1).abs() < 2) {
                    heads.push(note(&more));
                }
            }
        }
    }

    fn add_other_size(&self, stem: &Stem, heads: &mut Vec<NoteHead>) {
        /// Parts of other symbols often look like a small head.
        const MIN_SMALL: f32 = 0.93;
        const MIN_NORMAL: f32 = 0.8;
        const MIN_PROVEN: f32 = 0.82;
        /// Free stem beyond the heads.
        const MIN_FREE: f32 = 1.6;
        let s = self.s;
        let Some(first) = heads.first() else { return };
        let (Some(direction), Some(tip)) = (first.stem, first.tip) else {
            return;
        };
        let filled = heads.iter().all(|h| h.kind[0].value == HeadKind::Filled);
        let small = first.size == CUE_SIZE;
        if self.known.old || !filled || !small && first.size != 1.0 || stem.bottom - stem.top < 2.5 * s {
            return;
        }
        let (t, min) = if small {
            (&self.normal, MIN_NORMAL)
        } else {
            (&self.cue, MIN_SMALL)
        };
        let up = direction == StemDirection::Up;
        let offset = 0.55 * t.width * t.size * s * self.staff.head_size;
        let x = if up { stem.x - offset } else { stem.x + offset };
        let end = if up { stem.bottom } else { stem.top };
        let small_too = !small && !self.coarse;
        for step in self.steps.clone() {
            let y = self.staff.step_y(step);
            let on_stem = y > stem.top - 0.7 * s && y < stem.bottom + 0.7 * s && (y - tip.1).abs() >= MIN_FREE * s;
            if !on_stem || heads.iter().any(|h| (h.step - step).abs() < 2) {
                continue;
            }
            let h = self.match_step(t, step, x, up);
            // The stem goes on beyond the other heads until this one.
            let at_end = |y: f32| (y - end).abs() < 0.5 * s;
            let proven = small_too && at_end(h.y) && !heads.iter().any(|o| (o.y - end).abs() < 0.9 * s);
            let min = if proven { MIN_PROVEN } else { min };
            if h.score >= min && self.white(&h, t) <= MIN_HOLE && self.has_ledgers(&h, t) {
                heads.push(NoteHead {
                    tip: Some(tip),
                    ..self.note(&h, t, Some(direction))
                });
            }
        }
    }

    /// Heads of a chord on a stem with the given direction.
    /// The short second beam of a dotted rhythm looks like a black head. The long beam runs past it at the end of the
    /// stem.
    fn is_short_beam(&self, h: &Hit, stem: &Stem) -> bool {
        const DISTANCE: std::ops::Range<f32> = 0.7..1.9;
        const LENGTH: f32 = 3.0;
        const MAX_SLOPE: f32 = 0.3;
        const HALF: f32 = 0.18;
        const MIN_SHARE: f32 = 0.95;
        let s = self.s;
        let cover = &self.staff.cover;
        let side = (h.x - stem.x).signum();
        let dark = |x: f32, y: f32| {
            x >= 0.0
                && (x as usize) < cover.width()
                && y >= 0.0
                && (y as usize) < cover.height()
                && cover.at(x as usize, y as usize) >= 0.5
        };
        let columns: Vec<f32> = (4..=(LENGTH * s) as i32).step_by(2).map(|d| d as f32).collect();
        let beam = |y: f32, slope: f32| {
            let band = |d: &&f32| {
                let y = y + slope * **d;
                [-HALF, -0.5 * HALF, 0.0, 0.5 * HALF, HALF]
                    .iter()
                    .all(|k| dark(stem.x + side * **d, y + k * s))
            };
            columns.iter().filter(band).count() as f32 >= MIN_SHARE * columns.len() as f32
        };
        [(stem.top, 1.0), (stem.bottom, -1.0)]
            .into_iter()
            .any(|(end, inwards)| {
                let mut starts = (0..=6).map(|k| end + inwards * k as f32 * 0.1 * s);
                DISTANCE.contains(&((h.y - end) * inwards / s))
                    && starts.any(|y| (-6..=6).any(|k| beam(y, k as f32 * MAX_SLOPE / 6.0)))
            })
    }

    fn chord(&self, stem: &Stem, direction: StemDirection, t: &Template) -> Vec<Hit> {
        const END_TOLERANCE: f32 = 0.85;
        const COARSE_TOLERANCE: f32 = 1.05;
        const SURE_TOLERANCE: f32 = 3.0;
        const THICK_TOLERANCE: f32 = 1.15;
        const SURE: f32 = 0.85;
        const SURE_LENGTH: f32 = 2.5;
        const MIN_TOUCHED: f32 = 0.66;
        const MIN_SMALL_HALF: f32 = 2.2;
        let s = self.s;
        let up = direction == StemDirection::Up;
        // Cue notes have shorter stems, but have to match better in return.
        let (min_score, min_length, min_free) = if t.size < 1.0 {
            (MIN_CUE, 1.6, 1.1)
        } else if self.coarse {
            (MIN_COARSE, 1.6, 1.3)
        } else {
            (MIN_SCORE, 1.6, 1.3)
        };
        if stem.bottom - stem.top < min_length * s {
            return Vec::new();
        }
        let wide = t.width > 1.0;
        let offset = 0.55 * t.width * t.size * s * self.staff.head_size;
        let (main_x, other_x) = if up {
            (stem.x - offset, stem.x + offset)
        } else {
            (stem.x + offset, stem.x - offset)
        };
        if main_x < self.first_x {
            return Vec::new();
        }
        // The first head sits at the end of the stem, further ones follow towards the free end.
        let (end, free) = if up {
            (stem.bottom, stem.top)
        } else {
            (stem.top, stem.bottom)
        };
        // The best position can be a little beside the middle of the step.
        let reach = if self.coarse { THICK_TOLERANCE + 0.12 } else { 0.7 };
        let usable = |step: i32, reach: f32| {
            let reach = (reach + 2.0 * self.play()) * s;
            let y = self.staff.step_y(step);
            y > stem.top - reach && y < stem.bottom + reach && (y - free).abs() >= min_free * s
        };
        let mut steps: Vec<i32> = self.steps.clone().filter(|&k| usable(k, reach)).collect();
        // Several rules look at the same places.
        let first = *self.steps.start() - 5;
        let tried = std::cell::RefCell::new(vec![None; (self.steps.end() + 6 - first) as usize]);
        let at_stem = |step: i32| -> Hit {
            let known = tried.borrow()[(step - first) as usize];
            known.unwrap_or_else(|| {
                let hit = self.match_step(t, step, main_x, up);
                tried.borrow_mut()[(step - first) as usize] = Some(hit);
                hit
            })
        };
        // A pale stem can end a little earlier.
        let fits = |&k: &i32| {
            let h = at_stem(k);
            h.score >= SURE && self.has_ledgers(&h, t)
        };
        if reach < END_TOLERANCE && !self.known.old && !steps.iter().any(fits) {
            steps = self.steps.clone().filter(|&k| usable(k, END_TOLERANCE)).collect();
        }
        // Stems of old prints are often broken. Behind a gap, the clear head one step further is meant, and not the part of it
        // that lies closer.
        // In other prints, a stem can end at the ledger line below or above such a head.
        let last = if up { steps.first() } else { steps.last() };
        if let Some(&last) = last.filter(|_| !self.coarse && t.size == 1.0 && !wide) {
            const CLEAR: f32 = 0.95;
            const BETTER: f32 = 0.1;
            let (near, next) = (at_stem(last), at_stem(last + if up { -1 } else { 1 }));
            let on_line = last.abs() >= 6 && last % 2 == 0;
            let black = self.white(&next, t) <= 0.05 && (!self.known.old || self.white(&near, t) <= 0.2);
            let proven = if self.known.old {
                near.score >= min_score
            } else {
                on_line
            };
            let better = proven && next.score >= CLEAR.max(near.score + BETTER);
            if black && better && self.has_ledgers(&next, t) {
                let at = if up { 0 } else { steps.len() };
                steps.insert(at, next.step);
            }
        }
        // The sign of the next note is so close to a black head that there is no paper between them.
        let touched = |h: &Hit| {
            let next = self.staff.geometry.to_page(h.x + s, h.y);
            let printed = !self.known.old && !self.coarse && t.size == 1.0 && !wide;
            printed && h.score < min_score && self.white(h, t) <= 0.02 && self.known.on_accidental(next)
        };
        let score = |x: f32, far_left: bool| {
            steps
                .iter()
                .map(|&k| {
                    // Small heads high above the staff are drawn through by their ledger line.
                    let min_score = if t.size < 1.0 && k.abs() >= 8 {
                        min_score - 0.02
                    } else {
                        min_score
                    };
                    let hit = if (x, far_left) == (main_x, up) {
                        at_stem(k)
                    } else {
                        self.match_step(t, k, x, far_left)
                    };
                    let h = Some(hit).filter(|h| self.has_ledgers(h, t))?;
                    let min_score = if touched(&h) { MIN_TOUCHED } else { min_score };
                    (h.score >= min_score - if t.size < 1.0 && !self.known.old { 0.05 } else { 0.0 })
                        .then_some((h, h.score >= min_score))
                })
                .collect::<Vec<_>>()
        };
        // The further heads of a small chord do not have to match as well as the best one.
        let score = |x: f32, far_left: bool| -> Vec<Option<Hit>> {
            let all = score(x, far_left);
            let good = all.iter().flatten().any(|h| h.1);
            all.into_iter().map(|h| h.filter(|_| good).map(|h| h.0)).collect()
        };
        // A black head at the end of the stem fits better than the white areas that a flag encloses next to it.
        let mut candidates = score(main_x, up);
        // In old prints, a clear hollow head proves the stem, so that a damaged one at its end will do.
        let clear = |h: &Hit| self.known.old && wide && h.score >= 0.9 && self.white(h, t) >= 0.6;
        if candidates.iter().flatten().any(clear) {
            for (hit, &step) in candidates.iter_mut().zip(&steps).filter(|(h, _)| h.is_none()) {
                let h = at_stem(step);
                let at_end = (h.y - end).abs() <= 0.5 * s && h.score >= MIN_DAMAGED && self.white(&h, t) >= 0.6;
                *hit = Some(h).filter(|h| at_end && self.has_ledgers(h, t));
            }
        }
        // The paper between the stem and its flag looks like a hollow head, more than the flat black one right at the end does.
        if let Some(head) = self.beside_flag(stem, direction, t, &candidates) {
            for (hit, &step) in candidates.iter_mut().zip(&steps) {
                *hit = hit.filter(|h| self.white(h, t) <= 0.15);
                if step == head.step {
                    *hit = Some(head);
                }
            }
        }
        let black = |h: &Hit| self.white(h, t) <= 0.15;
        for hit in &mut candidates {
            *hit = hit.filter(|h| !(black(h) && self.is_short_beam(h, stem)));
        }
        // A clear black head right below a ledger line needs the same lines as the poor one on it, which has less paper to
        // show between their pieces.
        if !self.coarse && t.size == 1.0 && !wide {
            const CLEAR: f32 = 0.95;
            const BETTER: f32 = 0.15;
            for hit in &mut candidates {
                let Some(h) = hit.filter(|h| h.step.abs() >= 6 && h.step % 2 == 0) else {
                    continue;
                };
                let next = h.step + h.step.signum();
                let better = steps.contains(&next).then(|| at_stem(next));
                let better = better.filter(|o| o.score >= CLEAR.max(h.score + BETTER) && self.white(o, t) <= 0.02);
                *hit = better.or(Some(h));
            }
        }
        // Two hollow heads a third apart are black in between as well.
        let between = |h: &Hit| {
            let sure = |o: &Hit| o.score >= 0.7 || o.score >= h.score - 0.1;
            let at = |step: i32| {
                candidates
                    .iter()
                    .flatten()
                    .any(|o| o.step == step && !black(o) && sure(o))
            };
            // Of a clearly black head, a flag begins on one side only.
            let clear = !self.known.old && self.white(h, t) <= 0.02 && h.score >= 0.9;
            let beyond = if up { -1 } else { 1 };
            at(h.step + beyond) && (!clear || at(h.step - beyond))
        };
        // The white area next to a flag is longer than a hollow head.
        let flag = |h: &Hit| {
            let beyond = if up { 1 } else { -1 };
            (3..=5)
                .map(|k| at_stem(h.step + beyond * k))
                .any(|o| o.score >= 0.6 && self.white(&o, t) >= 0.55)
        };
        // Nothing white at all, and the white area starts right below it.
        let solid = |h: &Hit| {
            let beyond = h.step + if up { 1 } else { -1 };
            let next = |o: &Hit| o.step == beyond && !black(o) && o.score <= h.score + 0.03;
            self.white(h, t) <= 0.02 && candidates.iter().flatten().any(next)
        };
        // Right at the end of the stem, where the center of its first head belongs, a blurred one will do.
        let sure = |h: &Hit| {
            let distance = (h.y - end).abs() / s;
            let blurred = || h.score >= 0.8 && distance <= 0.35 && (flag(h) || solid(h));
            let fits = h.score >= SURE && distance <= END_TOLERANCE || blurred();
            black(h) && fits && !between(h)
        };
        // The same where the stem runs on into the flag of the other voice: the white areas lie beyond the black heads.
        // One that fits as well as a head is the half note of the other voice.
        const MAX_AREA: f32 = 0.95;
        let runs_on = |h: &Hit| {
            let beyond = |o: &&Hit| !black(o) && (o.y - end).abs() < (h.y - end).abs();
            let mut whites = candidates.iter().flatten().filter(beyond).peekable();
            let fits = black(h) && h.score >= 0.8 && !between(h) && whites.peek().is_some();
            fits && whites.all(|o| o.score <= h.score.min(MAX_AREA))
        };
        if !self.known.old && candidates.iter().flatten().any(|h| sure(h) || runs_on(h)) {
            for hit in &mut candidates {
                *hit = hit.filter(|h| black(h) || t.size == 1.0 && self.is_dull(h, self.white(h, t)));
            }
        }
        if !self.known.old && t.size == 1.0 {
            without_shifted(&mut candidates, |h| (h.y - self.staff.step_y(h.step)).abs() / s, black);
        }
        let mut main = independent(&candidates);
        // In blurred scans, the outer head of a third melts into the other one, but its shape is black and the stem ends there.
        if !self.known.old && !self.coarse && t.size == 1.0 && !wide {
            const MIN_FIRST: f32 = 0.88;
            const BLURRED: f32 = 0.6;
            const MIN_INSIDE: f32 = 0.92;
            const PAPER: f32 = 0.5;
            let away = if up { -2 } else { 2 };
            let first = main
                .iter()
                .copied()
                .min_by(|a, b| (a.y - end).abs().total_cmp(&(b.y - end).abs()));
            let first = first.filter(|h| h.score >= MIN_FIRST && self.white(h, t) <= 0.05);
            let outer = first
                .map(|h| h.step + away)
                .filter(|k| self.steps.contains(k) && main.iter().all(|h| h.step != *k))
                .map(at_stem);
            main.extend(outer.filter(|h| {
                let black = self.staff.cover_solid.mean(h.x, h.y, &t.inside) >= MIN_INSIDE && self.white(h, t) <= 0.05;
                let ends = (h.y - end).abs() <= END_TOLERANCE * s;
                let paper = self.white(&at_stem(h.step + away.signum()), t) >= PAPER;
                h.score >= BLURRED && black && ends && paper && self.has_ledgers(h, t)
            }));
        }
        // A blurred head on a ledger line looks like two with the line between them, but fits better as a single one.
        if !self.known.old && t.size == 1.0 && !wide {
            const VAGUE: f32 = 0.8;
            const BETTER: f32 = 0.08;
            let single = |a: &Hit, b: &Hit| {
                let middle = a.step.midpoint(b.step);
                let h = at_stem(middle);
                let on_ledger = (a.step - b.step).abs() == 2 && middle.abs() >= 6 && middle % 2 == 0;
                let vague = a.score.min(b.score);
                let better = vague < VAGUE && h.score >= vague + BETTER && self.has_ledgers(&h, t);
                (on_ledger && better && black(a) && black(b) && black(&h)).then_some(h)
            };
            if let [a, b] = main.as_slice()
                && let Some(h) = single(a, b)
            {
                main = vec![h];
            }
        }
        // Every normal head also contains a cue head.
        let normal = |h: &Hit| {
            let reach = (0.4 * s) as i32;
            (-reach..=reach).step_by(2).any(|dy| {
                (-4..=4).step_by(2).any(|dx| {
                    self.staff
                        .cover_solid
                        .mean(h.x + dx as f32, h.y + dy as f32, &self.normal.inside)
                        >= 0.93
                })
            })
        };
        if t.size < 1.0 && main.iter().any(normal) {
            return Vec::new();
        }
        // The ledger line on both sides of a further small head makes it fit worse, but its middle is all black.
        if t.size < 1.0 && !self.known.old && !self.coarse {
            const MIN_FIT: f32 = 0.7;
            const MIN_CORE: f32 = 0.95;
            const BLACK: f32 = 0.03;
            const BLACK_OTHERS: f32 = 0.05;
            let on_ledger = |k: &i32| k.abs() >= 6 && k % 2 == 0;
            for h in steps.iter().filter(|k| on_ledger(k)).map(|&k| at_stem(k)) {
                let core = self.staff.cover_solid.mean(h.x, h.y, &t.core);
                let full = core >= MIN_CORE && self.white(&h, t) <= BLACK;
                let apart = |m: &Hit| (m.step - h.step).abs() >= 2 && self.white(m, t) <= BLACK_OTHERS;
                let apart = main.iter().all(apart);
                let fits = h.score >= MIN_FIT && full && !normal(&h) && self.has_ledgers(&h, t);
                if fits && apart && !main.is_empty() && !self.is_short_beam(&h, stem) {
                    main.push(h);
                }
            }
        }
        // The gap between two flags looks like a hollow head at the wrong end of the stem.
        let white = |h: &Hit| self.white(h, t);
        if wide {
            // A ledger line through the hole makes it smaller.
            let on_ledger = |h: &Hit| !self.known.old && h.step.abs() >= 6 && h.step % 2 == 0;
            main.retain(|h| white(h) >= if on_ledger(h) { MIN_LEDGER_HOLE } else { MIN_WIDE_HOLE });
        }
        let far = |h: &&Hit| (h.y - end).abs();
        let filled = main
            .iter()
            .min_by(|a, b| far(a).total_cmp(&far(b)))
            .is_some_and(|h| white(h) <= MIN_HOLE);
        main.retain(|h| !filled || white(h) <= MIN_HOLE || t.size == 1.0 && self.is_dull(h, white(h)));
        // The end of a slur at the head makes the stroke longer, so a head that fits well may be further from its end.
        let at_end = |h: &Hit| {
            let sure = t.size == 1.0 && h.score >= SURE && (h.y - free).abs() >= SURE_LENGTH * s;
            // The thick rim of old prints reaches beyond the head.
            let thick = self.known.old && wide && h.score >= SURE && white(h) >= 0.6;
            // In small photos the stem can fade before it reaches the head.
            let fades = self.coarse && t.size == 1.0 && h.score >= 0.75;
            // There the lyrics can touch it.
            let touches = fades && up && h.score >= 0.8 && h.step < -3;
            // An accent right above a half note looks like the rest of its stem.
            let accent = !self.known.old && !self.coarse && t.size == 1.0 && h.score >= 0.8 && white(h) >= 0.6;
            let accent =
                accent && (h.y - free).abs() >= SURE_LENGTH * s && (1.1 * s..1.45 * s).contains(&(h.y - end).abs());
            let tolerance = match (sure || touches || accent, thick || fades) {
                (true, _) => SURE_TOLERANCE,
                (_, true) => THICK_TOLERANCE,
                // One pixel of the photo is a lot here.
                _ if self.coarse && t.size == 1.0 => COARSE_TOLERANCE,
                _ => END_TOLERANCE,
            };
            (h.y - end).abs() <= (tolerance + 2.0 * self.play()) * s
        };
        // Of a small chord, a sign can touch the last head on its outer side.
        let mut complete = false;
        if t.size < 1.0 && !self.known.old && !self.coarse && !main.iter().any(at_end) {
            const MIN_OTHER: f32 = 0.9;
            const MIN_INSIDE: f32 = 0.92;
            let clear = |h: &Hit| h.score >= MIN_OTHER && white(h) <= 0.05;
            let last = self.steps.clone().map(at_stem).filter(|h| {
                let full = self.staff.cover_solid.mean(h.x, h.y, &t.inside) >= MIN_INSIDE && white(h) <= 0.03;
                (h.y - end).abs() <= 1.2 * s && h.score >= 0.5 && full && !normal(h) && self.has_ledgers(h, t)
            });
            let last = last.min_by(|a, b| (a.y - end).abs().total_cmp(&(b.y - end).abs()));
            if let (true, Some(last)) = (!main.is_empty() && main.iter().all(clear), last) {
                // A slur that begins below it makes the stem longer.
                complete = true;
                main.push(last);
            }
        }
        if !complete && !main.iter().any(at_end) {
            return Vec::new();
        }
        // The sides of hollow heads on top of each other form a stroke as well, but it ends at the last head. In old
        // prints it is the only trace of some whole notes.
        if !self.known.old && !filled && main.iter().all(|h| white(h) > MIN_HOLE) {
            let at_tip = self.steps.clone().filter(|&k| {
                let y = self.staff.step_y(k);
                (y - free).abs() < min_free * s && y > stem.top - 0.3 * s && y < stem.bottom + 0.3 * s
            });
            let mut at_tip = at_tip.map(at_stem);
            if at_tip.any(|h| h.score >= SURE && white(&h) > 0.35) {
                return Vec::new();
            }
        }
        // The loops of a "pp" on a staff line look like small half notes with short stems.
        if t.size < 1.0
            && !self.coarse
            && stem.bottom - stem.top < MIN_SMALL_HALF * s
            && main.iter().all(|h| white(h) > MIN_HOLE)
        {
            return Vec::new();
        }
        let min_stem = if self.coarse { 2.0 } else { 2.3 };
        let short = |h: &Hit| stem.bottom - stem.top < min_stem * s || (h.y - free).abs() < 1.6 * s;
        // A broken or cramped stem is only trusted next to a head that clearly is one.
        // Heads keep a distance to accidentals, but the space between a sign and a parenthesis looks like a hollow one.
        let at_sign = |h: &Hit| self.known.on_sign(self.staff.geometry.to_page(h.x - 0.45 * s, h.y));
        let clear = |h: &Hit| h.score >= 0.8 && white(h) > 0.3 && (self.known.old || !at_sign(h));
        // Of a chord whose other heads are beyond doubt, it is the flag.
        let beyond_doubt = |h: &&Hit| h.score >= 0.9 && white(h) <= 0.05;
        if self.coarse && filled && main.iter().filter(|h| !short(h)).filter(beyond_doubt).count() >= 2 {
            main.retain(|h| !short(h) || clear(h));
        }
        if !self.known.old && filled && t.size == 1.0 {
            main = without_flag(main, free, s);
        }
        if t.size == 1.0 && main.iter().any(|h| short(h) && !clear(h)) {
            return Vec::new();
        }
        // Seconds: the neighboring head is on the other side of the stem.
        let is_dull =
            |h: &Hit| filled && t.size == 1.0 && self.is_dull(h, white(h)) && (up || !self.is_bowl_of_flat(h));
        let is_black = |h: &Hit| white(h) <= MIN_HOLE || is_dull(h);
        let mut hits = main.clone();
        for h in score(other_x, !up)
            .into_iter()
            .flatten()
            .filter(|h| !filled || is_black(h))
            .filter(|h| !wide || white(h) >= MIN_WIDE_HOLE)
            // The white between a stem and a dot looks similar.
            .filter(|h| !(self.known.old && wide) || h.score >= 0.85)
        {
            // Flags end next to black heads.
            let alike = |m: &Hit| is_black(m) == is_black(&h);
            if main.iter().any(|m| (m.step - h.step).abs() == 1 && alike(m)) && !main.iter().any(|m| m.step == h.step) {
                hits.push(h);
            }
        }
        // Two small heads that touch each other are a little less clear.
        if t.size < 1.0 && !self.known.old && !self.coarse && hits.len() == main.len() {
            const MIN_FIRST: f32 = 0.9;
            const MIN_SECOND: f32 = 0.8;
            let next = main.iter().filter(|m| m.score >= MIN_FIRST);
            let next = next.flat_map(|m| [m.step - 1, m.step + 1]);
            let next = next.filter(|k| !main.iter().any(|m| m.step == *k));
            let second = next.map(|k| self.match_step(t, k, other_x, !up));
            let second = second.filter(|h| h.score >= MIN_SECOND && white(h) <= 0.03 && self.has_ledgers(h, t));
            hits.extend(second.max_by(|a, b| a.score.total_cmp(&b.score)));
        }
        // The other head of a second between half notes can be printed wider.
        if !self.known.old
            && !self.coarse
            && t.size == 1.0
            && main.iter().all(|h| white(h) >= 0.6)
            && hits.len() == main.len()
        {
            const MIN_SECOND: f32 = 0.78;
            let x = if up { 1.0 } else { -1.0 } * 0.55 * self.wide.width * s * self.staff.head_size + stem.x;
            let next = main.iter().flat_map(|m| [m.step - 1, m.step + 1]);
            let next = next.filter(|k| !main.iter().any(|m| m.step == *k));
            let second = next.map(|k| self.match_step(&self.wide, k, x, !up)).filter(|h| {
                h.score >= MIN_SECOND && self.white(h, &self.wide) >= 0.6 && self.has_ledgers(h, &self.wide)
            });
            hits.extend(second.max_by(|a, b| a.score.total_cmp(&b.score)));
        }
        // In a damaged print, the stem of a chord can end in its last head.
        if !self.known.old && !self.coarse && t.size == 1.0 && !wide && main.len() >= 2 && filled {
            const MIN_LAST: f32 = 0.9;
            let within = |k: &i32| (self.staff.step_y(*k) - free).abs() <= 0.6 * s;
            let near = self.steps.clone().filter(within).map(at_stem);
            let last = near.max_by(|a, b| a.score.total_cmp(&b.score));
            let clear = |h: &Hit| {
                h.score >= MIN_LAST && white(h) <= 0.03 && self.has_ledgers(h, t) && !self.is_short_beam(h, stem)
            };
            let whole = main.iter().all(|h| h.score >= SURE);
            hits.extend(last.filter(|h| whole && clear(h)));
        }
        let last = hits
            .iter()
            .min_by(|a, b| (a.y - free).abs().total_cmp(&(b.y - free).abs()));
        let long = stem.bottom - stem.top >= 3.0 * s;
        // The stems of old prints are thick; a hollow head that fits this well needs no other proof.
        let sure = |h: &Hit| h.score >= 0.9 && white(h) >= 0.6 || h.score >= 0.8 && white(h) >= 0.8;
        let sure = self.known.old && wide && hits.iter().all(sure);
        // A pale stem that ends just before a clearly black head.
        let faded = |h: &Hit| black(h) && h.score >= 0.75 && (h.y - end) * if up { 1.0 } else { -1.0 } >= 0.3 * s;
        let sure = sure || self.coarse && hits.iter().all(faded);
        // The same in larger scans if the head is beyond doubt.
        let clear = |h: &Hit| h.score >= 0.88 && white(h) <= 0.02 && (h.y - free).abs() >= SURE_LENGTH * s;
        let sure = sure || !self.known.old && t.size == 1.0 && !wide && hits.iter().all(clear);
        if !long
            && !sure
            && !last.is_some_and(|h| self.leaves_head_thin(stem, h.y, t.size, up, h.score >= 0.94 && !self.known.old))
        {
            return Vec::new();
        }
        hits
    }

    /// The flat black head at the end of the stem if the best candidate is only the paper between the stem and its flag.
    fn beside_flag(
        &self,
        stem: &Stem,
        direction: StemDirection,
        t: &Template,
        candidates: &[Option<Hit>],
    ) -> Option<Hit> {
        const MIN_INSIDE: f32 = 0.93;
        const MAX_WHITE: f32 = 0.06;
        const MIN_FLAT: f32 = 0.84;
        const BETTER: f32 = 0.03;
        if self.known.old || self.coarse || t.size < 1.0 || t.width > 1.0 || t.steep {
            return None;
        }
        let (side, end) = match direction {
            StemDirection::Up => (-1.0, stem.bottom),
            StemDirection::Down => (1.0, stem.top),
        };
        let flat = |step: i32| {
            let x = stem.x + side * 0.55 * self.steep.width * self.s * self.staff.head_size;
            self.match_step(&self.steep, step, x, direction == StemDirection::Up)
        };
        let hollow = candidates.iter().flatten().filter(|h| self.white(h, t) > 0.15);
        let head = hollow.filter_map(|h| {
            let step = h.step + side as i32;
            let head = flat(step);
            let inside = self.staff.cover_solid.mean(head.x, head.y, &t.inside);
            let fits = head.score >= MIN_FLAT && head.score >= flat(h.step).score + BETTER;
            let black = inside >= MIN_INSIDE && self.white(&head, t) <= MAX_WHITE;
            let at_end = (self.staff.step_y(step) - end).abs() <= 0.6 * self.s;
            (fits && black && at_end && self.has_ledgers(&head, t)).then_some(head)
        });
        head.max_by(|a, b| a.score.total_cmp(&b.score))
    }

    /// A hollow head in a blurred print, whose rim is too pale for [`Self::match_step`], but with white all around.
    fn pale_ring(&self, step: i32, stem_x: f32, up: bool, min_rim: f32) -> Option<(Hit, &Template)> {
        const MIN_HOLE: f32 = 0.6;
        /// The rim closes the hole, unlike the space between a head and a stem.
        const MIN_CLOSED: f32 = 0.67;
        const MAX_FAR: f32 = 0.2;
        const MAX_CORNERS: f32 = 0.32;
        let cover = &self.staff.cover;
        let (jx, jy) = ((0.2 * self.s) as i32, (0.15 * self.s) as i32);
        let mut best: Option<(Hit, &Template)> = None;
        for t in [&self.normal, &self.steep] {
            let offset = 0.55 * t.width * self.s * self.staff.head_size;
            let x0 = stem_x + if up { -offset } else { offset };
            let (far, corners) = if up {
                (&t.left, &t.left_corners)
            } else {
                (&t.right, &t.right_corners)
            };
            for (dy, dx) in (-jy..=jy).flat_map(|dy| (-jx..=jx).map(move |dx| (dy, dx))) {
                let (x, y) = (x0 + dx as f32, self.staff.step_y(step) + dy as f32);
                let rim = cover.mean(x, y, &t.rim).max(cover.mean(x, y, &t.wide_rim));
                let closed = self.staff.cover_solid.mean(x, y, &t.inside) >= MIN_CLOSED;
                if rim < min_rim || !closed || 1.0 - cover.mean(x, y, &t.core) < MIN_HOLE {
                    continue;
                }
                let (far, corners) = (cover.mean(x, y, far), cover.mean(x, y, corners));
                let score = rim - 0.3 * far - 0.3 * corners;
                if far <= MAX_FAR && corners <= MAX_CORNERS && best.as_ref().is_none_or(|(b, _)| score > b.score) {
                    best = Some((Hit { step, x, y, score }, t));
                }
            }
        }
        best.filter(|(h, t)| h.x >= self.first_x && self.has_ledgers(h, t))
    }

    /// The hollow head with a pale rim at the end of a lonely stem in a blurred print.
    fn pale_half(&self, stem: &Stem) -> Option<NoteHead> {
        const MIN_LENGTH: f32 = 2.8;
        const MAX_LENGTH: f32 = 4.6;
        const MIN_SCORE: f32 = 0.64;
        const MAX_DISTANCE: f32 = 0.6;
        if !(MIN_LENGTH * self.s..MAX_LENGTH * self.s).contains(&(stem.bottom - stem.top)) {
            return None;
        }
        let ways = [
            (StemDirection::Up, stem.bottom, stem.top),
            (StemDirection::Down, stem.top, stem.bottom),
        ];
        let hits = ways.into_iter().flat_map(|(direction, end, tip)| {
            let up = direction == StemDirection::Up;
            [&self.normal, &self.wide, &self.steep].into_iter().flat_map(move |t| {
                let offset = 0.55 * t.width * self.s * self.staff.head_size;
                let x = stem.x + if up { -offset } else { offset };
                let near = move |k: &i32| (self.staff.step_y(*k) - end).abs() <= MAX_DISTANCE * self.s;
                let hits = self
                    .steps
                    .clone()
                    .filter(near)
                    .map(move |k| self.match_step(t, k, x, up));
                let hits =
                    hits.filter(move |h| h.score >= MIN_SCORE && self.white(h, t) >= 0.3 && self.has_ledgers(h, t));
                hits.map(move |h| (h, t, direction, tip))
            })
        });
        let (hit, t, direction, tip) = hits.max_by(|a, b| a.0.score.total_cmp(&b.0.score))?;
        if hit.x < self.first_x {
            return None;
        }
        Some(NoteHead {
            tip: Some((stem.x, tip)),
            ..self.note(&hit, t, Some(direction))
        })
    }

    /// The stem of a half note that begins right at a black head of the other voice, a third away from its own hollow one.
    /// With the index of the black head that was found on it instead.
    fn half_beside_black(&self, found: &[NoteHead]) -> Vec<(usize, NoteHead)> {
        const MIN_SCORE: f32 = 0.74;
        const MIN_WHITE: f32 = 0.6;
        const MIN_FREE: f32 = 2.0;
        let half = |h: &NoteHead| {
            let ((x, tip), direction) = (h.tip?, h.stem?);
            let up = direction == StemDirection::Up;
            let black = |o: &NoteHead| o.kind[0].value == HeadKind::Filled && o.size == 1.0;
            let shared = |o: &NoteHead| black(o) && o.score >= h.score && unison(o, h, self.s);
            let alone = found.iter().filter(|o| o.tip == h.tip).count() == 1;
            if !black(h) || !alone || !found.iter().any(shared) {
                return None;
            }
            let step = h.step + if up { 2 } else { -2 };
            if (self.staff.step_y(step) - tip).abs() < MIN_FREE * self.s {
                return None;
            }
            let hits = [&self.normal, &self.steep, &self.wide].map(|t| {
                let side = if up { -0.55 } else { 0.55 };
                let x = x + side * t.width * self.s * self.staff.head_size;
                (self.match_step(t, step, x, up), t)
            });
            let clear = |(h, t): &(Hit, &Template)| h.score >= MIN_SCORE && self.white(h, t) >= MIN_WHITE;
            let hits = hits.into_iter().filter(clear);
            let (hit, t) = hits.max_by(|a, b| a.0.score.total_cmp(&b.0.score))?;
            Some(NoteHead {
                tip: h.tip,
                ..self.note(&hit, t, h.stem)
            })
        };
        let all = found.iter().enumerate();
        all.filter_map(|(k, h)| Some((k, half(h)?))).collect()
    }

    /// The same as [`Self::pale_half`] in a measure where nothing else was found: there the rim can be paler still.
    fn palest_half(&self, stem: &Stem) -> Option<NoteHead> {
        const MIN_LENGTH: f32 = 2.5;
        const MAX_LENGTH: f32 = 5.6;
        const MIN_RIM: f32 = 0.5;
        const MAX_DISTANCE: f32 = 0.6;
        if !(MIN_LENGTH * self.s..MAX_LENGTH * self.s).contains(&(stem.bottom - stem.top)) {
            return None;
        }
        let ways = [
            (StemDirection::Up, stem.bottom, stem.top),
            (StemDirection::Down, stem.top, stem.bottom),
        ];
        let hits = ways.into_iter().flat_map(|(direction, end, tip)| {
            let near = move |k: &i32| (self.staff.step_y(*k) - end).abs() <= MAX_DISTANCE * self.s;
            let up = direction == StemDirection::Up;
            let hits = self.steps.clone().filter(near);
            hits.filter_map(move |k| Some((self.pale_ring(k, stem.x, up, MIN_RIM)?, direction, tip)))
        });
        let ((hit, t), direction, tip) = hits.max_by(|a, b| a.0.0.score.total_cmp(&b.0.0.score))?;
        Some(NoteHead {
            tip: Some((stem.x, tip)),
            ..self.note(&hit, t, Some(direction))
        })
    }

    /// Another head with a pale rim on the stem of a half note.
    fn pale_head_above(&self, h: &NoteHead, found: &[NoteHead]) -> Option<NoteHead> {
        const MIN_RIM: f32 = 0.55;
        const MIN_FREE: f32 = 2.2;
        let ((x, tip), direction) = (h.tip?, h.stem?);
        let up = direction == StemDirection::Up;
        let beyond = |k: i32| if up { k - h.step } else { h.step - k };
        let free = |k: &i32| beyond(*k) >= 2 && (self.staff.step_y(*k) - tip).abs() >= MIN_FREE * self.s;
        let taken = |k: &i32| {
            let near = |o: &NoteHead| (o.x - h.x).abs() < 1.3 * self.s && (o.step - k).abs() < 2;
            found.iter().any(near)
        };
        // Not beyond the free end
        let along = |k: &i32| (self.staff.step_y(*k) - tip) * (h.y - tip) > 0.0;
        let steps = self.steps.clone().filter(|k| free(k) && along(k) && !taken(k));
        let hits = steps.filter_map(|k| self.pale_ring(k, x, up, MIN_RIM));
        let (hit, t) = hits.max_by(|a, b| a.0.score.total_cmp(&b.0.score))?;
        Some(NoteHead {
            tip: h.tip,
            ..self.note(&hit, t, h.stem)
        })
    }

    /// The hollow head at the end of a stem that has none, in photos that are too small for its usual shape: a wall on the
    /// side away from the stem, white in between, and nothing above and below.
    fn torn_half(&self, stem: &Stem) -> Option<NoteHead> {
        const MIN_LENGTH: f32 = 3.0;
        const MAX_WIDTH: f32 = 1.6;
        const MIN_ROWS: f32 = 0.75;
        let (s, cover) = (self.s, &self.staff.cover);
        if stem.bottom - stem.top < MIN_LENGTH * s {
            return None;
        }
        let at = |x: f32, y: f32| {
            let inside = x >= 0.0 && y >= 0.0 && (x as usize) < cover.width() && (y as usize) < cover.height();
            if inside { cover.at(x as usize, y as usize) } else { 0.0 }
        };
        let rows = |from: f32, to: f32| {
            let rows = (from as i32..to as i32).filter(|&y| y >= 0 && (y as usize) < cover.height());
            rows.filter(|&y| cover.known(y as usize)).map(|y| y as f32)
        };
        let ways = [
            (StemDirection::Up, stem.bottom, stem.top, -1.0),
            (StemDirection::Down, stem.top, stem.bottom, 1.0),
        ];
        let found = ways.into_iter().find_map(|(direction, end, tip, side)| {
            let close = |k: &i32| (self.staff.step_y(*k) - end).abs();
            let step = self.steps.clone().min_by(|a, b| close(a).total_cmp(&close(b)))?;
            let y = self.staff.step_y(step);
            // Distance of the outer wall from the stem in a row. The inner one bends away from the stem.
            let wall = |y: f32| {
                let dark = |d: &i32| at(stem.x + side * *d as f32, y) >= 0.5;
                let inner = (-2..(0.8 * s) as i32).find(dark)?;
                let white = |d: &i32| at(stem.x + side * *d as f32, y) < 0.4;
                let mut hole = 0.0;
                for d in inner..(MAX_WIDTH * s) as i32 {
                    if dark(&d) && hole >= 0.25 * s {
                        return Some(d as f32);
                    }
                    // Its edges are gray.
                    hole += white(&d) as i32 as f32;
                }
                None
            };
            let all: Vec<f32> = rows(y - 0.4 * s, y + 0.4 * s).collect();
            let walls: Vec<f32> = all.iter().filter_map(|&y| wall(y)).collect();
            if all.len() < 6 || (walls.len() as f32) < MIN_ROWS * all.len() as f32 {
                return None;
            }
            let ink = |from: f32, to: f32, x0: f32, x1: f32| {
                let columns = (x0 * s) as i32..(x1 * s) as i32;
                let all = rows(from, to).flat_map(|y| columns.clone().map(move |d| at(stem.x + side * d as f32, y)));
                let (sum, n) = all.fold((0.0, 0), |a, c| (a.0 + c, a.1 + 1));
                sum / n.max(1) as f32
            };
            let clear = ink(y - 1.4 * s, y - 0.65 * s, 0.35, 1.6) < 0.12
                && ink(y + 0.65 * s, y + 1.4 * s, -0.3, 1.6) < 0.12
                && ink(y - 0.4 * s, y + 0.4 * s, -0.9, -0.3) < 0.12;
            let width = walls.iter().sum::<f32>() / walls.len() as f32;
            clear.then_some((direction, tip, step, stem.x + side * width / 2.0, y))
        });
        let (direction, tip, step, x, y) = found?;
        let hit = Hit { step, x, y, score: 0.6 };
        if x < self.first_x || !self.has_ledgers(&hit, &self.normal) {
            return None;
        }
        Some(NoteHead {
            kind: vec![Candidate {
                value: HeadKind::Hollow,
                p: 1.0,
            }],
            tip: Some((stem.x, tip)),
            ..self.note(&hit, &self.normal, Some(direction))
        })
    }

    /// Outside the staff there has to be a ledger line at every line position up to the head.
    fn has_ledgers(&self, h: &Hit, t: &Template) -> bool {
        const MIN_SHARE: f32 = 0.75;
        /// Thin lines are pale in blurred photos; this much ink counts as a complete line.
        const FULL: f32 = 0.4;
        const CLEAR: f32 = 0.84;
        const PALE: f32 = 0.7;
        let size = t.size * t.width;
        let half = (0.75 * size * self.s) as i32;
        let sign = h.step.signum();
        // In old prints one side is enough if the head leaves no doubt.
        let sure = self.known.old && t.width > 1.0 && h.score >= 0.9 && h.step % 2 == 0;
        let black = || self.white(h, t) <= MIN_HOLE;
        (6..=h.step.abs()).step_by(2).all(|k| {
            let y = self.staff.step_y(k * sign);
            let on_head = k == h.step.abs();
            // The hole of a whole note of normal size below a small one leaves a gap.
            let behind = !self.known.old && t.size < 1.0 && t.width == 1.0 && k + 3 < h.step.abs();
            let covered = (-half..=half)
                // If the head is on the line, only the protruding ends count.
                .filter(|dx| !on_head || dx.abs() as f32 > 0.62 * size * self.s)
                .map(|dx| {
                    let x = (h.x as i32 + dx).clamp(0, self.staff.ink.width() as i32 - 1) as usize;
                    let reach = (0.16 * self.s) as i32;
                    (-reach..=reach)
                        .map(|dy| y as i32 + dy)
                        .filter(|&y| y >= 0 && (y as usize) < self.staff.cover.height())
                        .fold(0.0f32, |m, y| m.max(self.staff.cover.at(x, y as usize)))
                        .min(1.0)
                })
                .collect::<Vec<_>>();
            // The ends of short pale lines fade.
            let clear = !self.known.old && t.size == 1.0 && t.width == 1.0 && h.score >= CLEAR && black();
            // At one side, there can be the stem.
            let pale = || clear && 3 * covered.iter().filter(|&&c| c < PALE).count() >= 2 * covered.len();
            let min_share = match (on_head, behind) {
                (true, _) if sure => 0.45,
                (_, true) => 0.45,
                (true, _) if pale() => 0.6,
                _ => MIN_SHARE,
            };
            covered.iter().map(|c| (c / FULL).min(1.0)).sum::<f32>() >= min_share * covered.len() as f32
                || on_head && t.width > 1.0 && self.has_thin_ends(h, k * sign)
        }) && !self.hangs_below_ledger(h, t)
    }

    /// Does a short ledger line, the one at this step, come out of both sides of a wide head? It can end closer to it than in
    /// most prints.
    fn has_thin_ends(&self, h: &Hit, line: i32) -> bool {
        const DARK: f32 = 0.5;
        const PALE: f32 = 0.2;
        const MAX_LINE: f32 = 0.3;
        const MIN_END: f32 = 0.12;
        const REACH: f32 = 1.3;
        if self.known.old || self.coarse {
            return false;
        }
        let (s, cover) = (self.s, &self.staff.cover);
        let y = self.staff.step_y(line);
        let at = |x: f32, dy: i32| {
            let (x, y) = (x as i32, y as i32 + dy);
            let inside = x >= 0 && y >= 0 && (x as usize) < cover.width() && (y as usize) < cover.height();
            if inside { cover.at(x as usize, y as usize) } else { 0.0 }
        };
        let near = (0.16 * s) as i32;
        // Height of the ink at the line, 0 on paper
        let height = |x: f32| {
            let line = (-near..=near)
                .max_by(|a, b| at(x, *a).total_cmp(&at(x, *b)))
                .unwrap_or(0);
            match at(x, line) {
                c if c <= PALE => Some(0.0),
                c if c < DARK => None,
                _ => {
                    let run = |side: i32| (1..s as i32).take_while(|d| at(x, line + side * d) >= DARK).count();
                    Some((1 + run(-1) + run(1)) as f32 / s)
                }
            }
        };
        [-1.0, 1.0].into_iter().all(|side| {
            let columns = (0..(REACH * s) as i32).map(|d| height(h.x + side * d as f32));
            let mut columns = columns.skip_while(|c| *c == Some(0.0) || c.is_some_and(|c| c <= MAX_LINE));
            let mut thin = 0;
            let paper = columns.any(|c| {
                thin = match c {
                    Some(c) if c > MAX_LINE => 0,
                    Some(c) if c > 0.0 => thin + 1,
                    _ => thin,
                };
                c == Some(0.0)
            });
            paper && thin as f32 >= MIN_END * s
        })
    }

    /// Does the last ledger line reach beyond the head at both sides, but nothing at the line position where the head
    /// seems to be? Then its blurred edges were taken for a line, and the head is between the two.
    fn hangs_below_ledger(&self, h: &Hit, t: &Template) -> bool {
        const MIN_LINE: f32 = 0.4;
        const MAX_BLUR: f32 = 0.2;
        if self.known.old || t.size < 1.0 || t.width > 1.0 || h.step.abs() < 8 || h.step % 2 != 0 {
            return false;
        }
        let cover = &self.staff.cover;
        let reach = (0.16 * self.s) as i32;
        let end = |step: i32, side: f32| {
            let y = self.staff.step_y(step) as i32;
            let columns = (0..5).map(|k| (h.x + side * (0.8 + 0.05 * k as f32) * self.s).max(0.0) as usize);
            let line = |x: usize| {
                let rows = (y - reach..=y + reach).filter(|&y| y >= 0 && (y as usize) < cover.height());
                rows.map(|y| cover.at(x.min(cover.width() - 1), y as usize))
                    .fold(0.0, f32::max)
            };
            columns.map(line).sum::<f32>() / 5.0
        };
        let last = h.step - 2 * h.step.signum();
        [-1.0, 1.0]
            .iter()
            .all(|&side| end(last, side) >= MIN_LINE && end(h.step, side) <= MAX_BLUR)
    }

    /// The outermost head of a chord can match better right before the last ledger line. If its ink goes on beyond the line, it
    /// is the head on it.
    fn step_on_last_line(&self, h: &NoteHead, all: &[NoteHead]) -> Option<i32> {
        const MIN_LINE: f32 = 0.6;
        /// The ink beyond the middle of the line, in staff spacings
        const PART: std::ops::Range<f32> = 0.32..0.7;
        let (s, cover, out) = (self.s, &self.staff.cover, h.step.signum());
        if self.known.old || h.step % 2 == 0 || h.step.abs() < 5 || h.stem.is_none() || h.size < 1.0 || h.cross {
            return None;
        }
        let beyond =
            |o: &NoteHead| (o.view.0 - h.view.0).abs() < 1.6 * s && (1..=4).contains(&((o.step - h.step) * out));
        if all.iter().any(beyond) {
            return None;
        }
        let ink = |from: f32, to: f32, y: i32| {
            let columns = (h.view.0 + from * s) as i32..(h.view.0 + to * s) as i32;
            let inside = columns.filter(|&x| (0..cover.width() as i32).contains(&x));
            let all: Vec<f32> = inside.map(|x| cover.at(x as usize, y as usize)).collect();
            all.iter().sum::<f32>() / all.len().max(1) as f32
        };
        let middle = self.staff.step_y(h.step + out) as i32;
        let near = (0.16 * s) as i32;
        if middle - s as i32 <= 0 || middle + s as i32 >= cover.height() as i32 {
            return None;
        }
        let line = |&y: &i32| ink(-0.9, -0.7, y).min(ink(0.7, 0.9, y));
        let y = (middle - near..=middle + near).max_by(|a, b| line(a).total_cmp(&line(b)))?;
        if line(&y) < MIN_LINE {
            return None;
        }
        let part = (0..s as i32)
            .take_while(|d| ink(-0.25, 0.25, y - out * d) >= 0.5)
            .count();
        PART.contains(&(part as f32 / s)).then_some(h.step + out)
    }

    /// The head on the ledger line before the last one. As long as the last head seemed to be right between the two lines, there
    /// was no room for it.
    fn third_before_last_line(&self, last: &NoteHead, all: &[NoteHead]) -> Option<NoteHead> {
        const MIN_SCORE: f32 = 0.74;
        const MAX_WHITE: f32 = 0.05;
        let (s, t, step) = (self.s, &self.normal, last.step - 2 * last.step.signum());
        let (direction, black) = (last.stem?, |h: &NoteHead| h.kind[0].value == HeadKind::Filled);
        let near = |o: &NoteHead| (o.view.0 - last.view.0).abs() < 1.6 * s && (o.step - step).abs() < 2;
        if step.abs() < 6 || !black(last) || all.iter().any(near) {
            return None;
        }
        let hit = self.match_step(t, step, last.view.0, direction == StemDirection::Up);
        let fits = hit.score >= MIN_SCORE && self.white(&hit, t) <= MAX_WHITE && self.has_ledgers(&hit, t);
        let head = NoteHead {
            tip: last.tip,
            ..self.note(&hit, t, Some(direction))
        };
        (fits && self.is_joined(last, &head)).then_some(head)
    }

    /// Half notes on a line lose a part of their rim, and what is left fits the space beside the line, too. But no head in a
    /// space goes on beyond the line.
    fn step_across_line(&self, h: &NoteHead, all: &[NoteHead]) -> Option<i32> {
        /// How far the ink goes on beyond the line, in staff spacings
        const PART: std::ops::Range<f32> = 0.2..0.55;
        const GAP: f32 = 0.15;
        /// The columns beside the middle, without those of the stem
        const COLUMNS: (f32, f32) = (-0.45, 0.25);
        let (s, cover) = (self.s, &self.staff.cover);
        let hollow = h.kind[0].value == HeadKind::Hollow;
        if !hollow || h.cross || h.stem.is_none() || h.step % 2 == 0 || h.step.abs() > 5 {
            return None;
        }
        let up = h.stem == Some(StemDirection::Up);
        let (a, b) = if up { COLUMNS } else { (-COLUMNS.1, -COLUMNS.0) };
        let columns = (h.view.0 + a * s) as i32..(h.view.0 + b * s) as i32;
        let is_dark = |y: i32| {
            let inside = |x: &i32| (0..cover.width() as i32).contains(x);
            columns
                .clone()
                .filter(inside)
                .any(|x| cover.at(x as usize, y as usize) > 0.5)
        };
        // Beyond the rows of the next line: the ink and whether it ends there
        let beyond = |direction: i32| {
            let rows = (0..(1.3 * s) as i32).map(|d| h.view.1 as i32 + direction * d);
            let rows = rows.filter(|y| (0..cover.height() as i32).contains(y));
            let known = |y: &i32| cover.known(*y as usize);
            let dark: Vec<bool> = rows.skip_while(known).skip_while(|y| !known(y)).map(is_dark).collect();
            let ink = dark.iter().take_while(|&&d| d).count();
            let gap = dark.get(ink..ink + (GAP * s) as usize);
            let ends = gap.is_some_and(|gap| !gap.contains(&true));
            (ink as f32 / s, ends)
        };
        let (above, below) = (beyond(-1), beyond(1));
        let direction = match (above, below) {
            ((ink, true), (0.0, true)) if PART.contains(&ink) => 1,
            ((0.0, true), (ink, true)) if PART.contains(&ink) => -1,
            _ => return None,
        };
        // The ink of another head of the chord says nothing.
        let taken = all
            .iter()
            .any(|o| (o.view.0 - h.view.0).abs() < 1.6 * s && (1..=3).contains(&((o.step - h.step) * direction)));
        (!taken).then_some(h.step + direction)
    }

    /// Ledger lines are not always printed at the right distance. If one goes through the middle of a head between two
    /// line positions, the head is on that line.
    fn step_on_line(&self, h: &NoteHead) -> i32 {
        /// Where the line reaches beyond the head or its stem, in staff spacings from its middle
        const ENDS: [f32; 5] = [0.7, 0.76, 0.82, 0.88, 0.94];
        const WIDTH: f32 = 0.1;
        /// How far the line can be away from the middle of the head
        const OFF: f32 = 0.28;
        const THICK: f32 = 0.35;
        /// How even the parts of the head above and below the line are
        const MIN_EVEN: f32 = 0.6;
        let s = self.s;
        if h.step.abs() < 7 || h.step % 2 == 0 {
            return h.step;
        }
        let cover = &self.staff.cover;
        // Average ink of some columns beside the middle of the head
        let ink = |columns: std::ops::RangeInclusive<i32>, y: f32| -> f32 {
            let (n, y) = (columns.clone().count(), y.max(0.0) as usize);
            let columns = columns.map(|dx| (h.view.0 as i32 + dx).max(0) as usize);
            let inside = columns.filter(|&x| x < cover.width() && y < cover.height());
            inside.map(|x| cover.at(x, y)).sum::<f32>() / n as f32
        };
        // The middle of the line at one side
        let end_at = |side: f32, from: f32| -> Option<f32> {
            let (a, b) = (side * from * h.size * s, side * (from + WIDTH) * h.size * s);
            let columns = a.min(b) as i32..=a.max(b) as i32;
            let reach = (0.6 * s) as i32;
            let rows = -reach..=reach;
            let dark: Vec<i32> = rows
                .filter(|&dy| ink(columns.clone(), h.view.1 + dy as f32) >= 0.4)
                .collect();
            let (first, last) = (*dark.first()?, *dark.last()?);
            let whole = (last - first) as usize + 1 == dark.len() && (dark.len() as f32) < THICK * s;
            whole.then_some((first + last) as f32 / 2.0 + 0.5)
        };
        let end = |side: f32| ENDS.iter().find_map(|&from| end_at(side, from));
        let ends: Vec<f32> = [-1.0, 1.0].into_iter().filter_map(end).collect();
        if ends.is_empty() {
            return h.step;
        }
        let line = h.view.1 + ends.iter().sum::<f32>() / ends.len() as f32;
        if self.goes_on_beyond(h, line) {
            return h.step - h.step.signum();
        }
        if ends.iter().any(|e| e.abs() > OFF * s) {
            return h.step;
        }
        // A head right above or below the line touches it, too, but does not reach to its other side.
        let middle = (-0.25 * s) as i32..=(0.25 * s) as i32;
        let half = |direction: f32| {
            let dark = |d: &i32| ink(middle.clone(), line + direction * *d as f32) >= 0.5;
            (0..s as i32).take_while(dark).count() as f32
        };
        let (above, below) = (half(-1.0), half(1.0));
        if above.min(below) < MIN_EVEN * above.max(below) {
            return h.step;
        }
        let off = |step: i32| (self.staff.step_y(step) - line).abs();
        [h.step - 1, h.step + 1]
            .into_iter()
            .min_by(|&a, &b| off(a).total_cmp(&off(b)))
            .unwrap_or(h.step)
    }

    fn note(&self, h: &Hit, t: &Template, stem: Option<StemDirection>) -> NoteHead {
        let white = self.hole(h, t).max(self.hole_beside_line(h, t));
        // Filled heads have a few white pixels at most, hollow ones a clear hole.
        let hollow = 1.0 / (1.0 + (-(white - MIN_BRIGHTER) / 0.025).exp());
        let mut kind = match stem {
            Some(_) => vec![
                Candidate {
                    value: HeadKind::Hollow,
                    p: hollow,
                },
                Candidate {
                    value: HeadKind::Filled,
                    p: 1.0 - hollow,
                },
            ],
            None => vec![Candidate {
                value: HeadKind::Whole,
                p: 1.0,
            }],
        };
        kind.sort_by(|a, b| b.p.total_cmp(&a.p));
        NoteHead {
            staff: self.index,
            voice_staff: None,
            voice_stem: None,
            measure: 0,
            step: h.step,
            x: h.x,
            y: h.y,
            size: t.size,
            kind,
            cross: false,
            stem,
            accidental: None,
            value: 4,
            dots: 0,
            dot: None,
            beam: false,
            alternatives: Vec::new(),
            triplet: false,
            grace: None,
            bracket: 0,
            small: false,
            view: (h.x, h.y),
            tip: None,
            stem_end: None,
            score: h.score.clamp(0.0, 1.0),
            manual: false,
        }
    }

    /// A stem goes on far beyond its heads. If this one does not, it consists of the sides of whole notes.
    fn without_false_stem(&self, stem: &Stem, heads: &mut [NoteHead]) {
        const MIN_FREE: f32 = 1.6;
        let free = heads.iter().filter_map(|h| Some((h.tip?.1 - h.y).abs()));
        let hollow = heads.iter().all(|h| h.kind[0].value == HeadKind::Hollow);
        if heads.len() < 2 || !hollow || free.fold(f32::MAX, f32::min) >= MIN_FREE * self.s {
            return;
        }
        if stem.bottom - stem.top > (heads.len() as f32 + 1.5) * self.s {
            return;
        }
        heads.iter_mut().for_each(without_stem);
    }

    /// Heads whose stem, or a part of it, is so pale that only its length tells it from the paper. Here, a stem that was
    /// found gets its whole length, and a new one its heads.
    fn on_pale_stems(&self, found: &mut Vec<NoteHead>, strokes: &[Stem]) {
        const MIN_NEW: f32 = 0.8;
        const CLEAR: f32 = 0.4;
        const DARK: f32 = 0.6;
        const MAX_LENGTH: f32 = 5.0;
        const MIN_INK_BEYOND: f32 = 0.05;
        /// Rows
        const GAP: usize = 4;
        const MIN_FREE: f32 = 1.6;
        const MIN_SCORE: f32 = 0.88;
        /// The same for the other heads of a chord
        const MIN_BESIDE: f32 = 0.8;
        let s = self.s;
        let w = self.staff.cover.width();
        let on_dynamic = |x: usize, y: usize| {
            let (x, y) = self.staff.geometry.to_page(x as f32 + 0.5, y as f32 + 0.5);
            self.known.dynamics.iter().any(|d| d.contains(x, y))
        };
        let mut runs = self.runs.to_vec();
        for (x, y) in pale_strokes(self.staff) {
            if runs[y * w + x] == 0 && !on_dynamic(x, y) {
                runs[y * w + x] = 1;
            }
        }
        let mut pale = Self::new(self.staff, self.index, self.bars.clone(), self.known);
        (pale.runs, pale.first_x) = (Cow::Owned(runs), self.first_x);
        let is_new = |m: &Stem| {
            let same = strokes.iter().filter(|o| (o.x - m.x).abs() < 0.35 * s);
            let seen = same.map(|o| (o.bottom.min(m.bottom) - o.top.max(m.top)).max(0.0));
            m.bottom - m.top - seen.sum::<f32>() >= MIN_NEW * s
        };
        let sides = |x: f32, y: usize| {
            [-0.3, 0.0, 0.3].map(|d| {
                let x = (x + d * s).clamp(0.0, w as f32 - 1.0);
                self.staff.cover.at(x as usize, y)
            })
        };
        let rows = |from: f32, to: f32| {
            let rows = from.min(to).max(0.0) as usize..(from.max(to) as usize).min(self.staff.cover.height());
            rows.filter(|&y| self.staff.cover.known(y))
        };
        // A clear stem is as long as it was found, and one with a beam ends there.
        let is_pale = |x: f32, from: f32, to: f32| {
            let mut contrast: Vec<f32> = rows(from, to)
                .map(|y| sides(x, y))
                .map(|[left, own, right]| own - left.max(right))
                .collect();
            contrast.sort_by(f32::total_cmp);
            contrast.get(contrast.len() / 2).is_none_or(|&c| c < CLEAR)
        };
        // Behind bare paper, something else begins, such as a bracket.
        let has_gap = |x: f32, from: f32, to: f32| {
            let mut bare: Vec<bool> = rows(from, to).map(|y| sides(x, y)[1] < MIN_INK_BEYOND).collect();
            if to < from {
                bare.reverse();
            }
            let last = bare.iter().rposition(|b| !b).unwrap_or(0);
            bare[..last].windows(GAP).any(|w| w.iter().all(|&b| b))
        };
        let on_beam =
            |x: f32, y: f32| rows(y - 0.3 * s, y + 0.3 * s).any(|y| sides(x, y)[0].max(sides(x, y)[2]) >= DARK);
        let mut stems = without_accidentals(&pale.strokes(), s, false);
        stems.retain(|m| is_new(m) && !self.on_barline(m.x) && !self.in_sign(m, self.known));
        for stem in stems {
            let rows = stem.top - 0.5 * s..stem.bottom + 0.5 * s;
            let on_stem =
                |h: &NoteHead| rows.contains(&h.view.1) && h.tip.is_some_and(|tip| (tip.0 - stem.x).abs() < 0.3 * s);
            if found.iter().any(|h| h.cross && on_stem(h)) {
                continue;
            }
            for h in found.iter_mut().filter(|h| on_stem(h)) {
                let up = h.stem == Some(StemDirection::Up);
                let end = if up { stem.top } else { stem.bottom };
                let length = |y: f32| if up { h.view.1 - y } else { y - h.view.1 };
                let Some(seen) = h.tip.map(|tip| tip.1) else { continue };
                let new = length(end) - length(seen);
                let begin = if up { h.view.1 - 0.7 * s } else { h.view.1 + 0.7 * s };
                let is_open = is_pale(stem.x, begin, seen) && !on_beam(stem.x, seen);
                if new >= MIN_NEW * s && length(end) < MAX_LENGTH * s && is_open && !has_gap(stem.x, seen, end) {
                    h.tip = Some((stem.x, end));
                }
            }
            // An arpeggio looks like the edge of half notes.
            let mut heads = pale.heads_on(&stem);
            heads.retain(|h| h.kind[0].value == HeadKind::Filled);
            let near = |a: &NoteHead, b: &NoteHead| (a.x - b.x).abs() < 1.5 * s && (a.y - b.y).abs() < 1.2 * s;
            // The head of a note with another stem does not prove this one, which can be the side of its flags.
            let of_other = |h: &NoteHead| found.iter().any(|o| near(o, h) && !on_stem(o));
            let sure = heads.iter().any(|h| h.score >= MIN_SCORE && !of_other(h));
            for mut head in heads {
                let other = |h: &NoteHead| near(h, &head) && !(on_stem(h) && (h.step - head.step).abs() >= 2);
                let chord = found.iter().find(|h| on_stem(h) && h.stem == head.stem);
                // Right before the free end of the stem, there are flags.
                let is_flag = chord.and_then(|h| h.tip).is_some_and(|tip| {
                    let up = head.stem == Some(StemDirection::Up);
                    let free = if up { head.view.1 - tip.1 } else { tip.1 - head.view.1 };
                    (0.0..MIN_FREE * s).contains(&free)
                });
                if sure && head.score >= MIN_BESIDE && !is_flag && !found.iter().any(other) {
                    head.tip = chord.map_or(head.tip, |h| h.tip);
                    found.push(head);
                }
            }
        }
    }

    /// Black heads whose stem is so broken that it is not found as a stroke, but only next to the head.
    fn with_broken_stem(&self) -> Vec<NoteHead> {
        const MIN_INSIDE: f32 = 0.88;
        let min_alone = 0.85;
        let min_stem = if self.known.old { 0.1 } else { 0.4 };
        let length = if self.known.old { 3.2 } else { 3.9 };
        let (s, t) = (self.s, &self.normal);
        let cover = &self.staff.cover;
        let offset = 0.55 * s * self.staff.head_size;
        // Flags hang to the right of the stem.
        let begins_flag = |x: usize, row: usize| {
            let left = x.saturating_sub((0.25 * s) as usize);
            cover.at(x, row) >= MIN_INK && cover.at(left, row) < 0.3
        };
        // Share of the rows with a stroke, and its last row.
        let stem = |x: f32, y: f32, up: bool| {
            let (x, sign) = if up { (x + offset, -1.0) } else { (x - offset, 1.0) };
            let (mut n, mut dark, mut last) = (0, 0, y);
            for d in (0.6 * s) as i32..(length * s) as i32 {
                let row = y + sign * d as f32;
                if row < 0.0 || row as usize >= cover.height() || !cover.known(row as usize) {
                    continue;
                }
                n += 1;
                let x = x as usize;
                let stroke = |x: usize| self.thin(x, row as usize) || self.known.old && begins_flag(x, row as usize);
                if (x.saturating_sub(2)..=x + 2).any(|x| x < cover.width() && stroke(x)) {
                    dark += 1;
                    last = row;
                }
            }
            (dark as f32 / n.max(1) as f32, last)
        };
        let mut all: Vec<(f32, NoteHead)> = Vec::new();
        for step in self.steps.clone() {
            let y = self.staff.step_y(step);
            if y < s || y > cover.height() as f32 - s {
                continue;
            }
            let mut row = [0.0; 8];
            for (i, x) in (self.first_x as i32..(cover.width() as f32 - s) as i32).enumerate() {
                if i % row.len() == 0 {
                    row = self.staff.cover_solid.means(x, floor(y), &t.inside);
                }
                let (inside, x) = (row[i % row.len()], x as f32);
                if inside < MIN_INSIDE {
                    continue;
                }
                let sides = cover.mean(x, y, &t.left).max(cover.mean(x, y, &t.right));
                let corners = cover
                    .mean(x, y, &t.left_corners)
                    .min(cover.mean(x, y, &t.right_corners));
                let score = inside - 0.6 * sides - 0.7 * corners;
                let h = Hit { step, x, y, score };
                if score < min_alone || !self.has_ledgers(&h, t) || self.white(&h, t) > MIN_HOLE {
                    continue;
                }
                let (up, down) = (stem(x, y, true), stem(x, y, false));
                let (direction, sign, found) = if up.0 >= down.0 {
                    (StemDirection::Up, 1.0, up)
                } else {
                    (StemDirection::Down, -1.0, down)
                };
                // Within the staff, there are no letters, so a clear head needs no stem.
                let clear = self.known.old && score >= 0.95 && step.abs() <= 4;
                if found.0 < min_stem && !clear && !(self.coarse && score >= 0.85 && found.0 >= 0.28)
                    || self.known.on_sign(self.staff.geometry.to_page(x, y))
                {
                    continue;
                }
                let head = NoteHead {
                    tip: Some((x + sign * offset, found.1)),
                    ..self.note(&h, t, Some(direction))
                };
                all.push((found.0, head));
            }
        }
        // Only the clearest stem of a head counts.
        let mut out: Vec<NoteHead> = Vec::new();
        for (share, head) in &all {
            let other = |(o, h): &(f32, NoteHead)| {
                h.stem != head.stem && h.step == head.step && (h.x - head.x).abs() < 0.5 * s && o > share
            };
            if !all.iter().any(other) {
                self.merge(&mut out, head.clone());
            }
        }
        out
    }

    /// Ovals with a hole, without a stem and with free space around them.
    fn whole_notes(&self, strokes: &[Stem]) -> Vec<NoteHead> {
        let s = self.s;
        let mut out = Vec::new();
        if self.known.old {
            // The sides of whole notes on top of each other look like a stem, which has to go on beyond the heads.
            let hits = self.whole_hits(&self.wide, &[]);
            let stems: Vec<Stem> = strokes
                .iter()
                .filter(|m| {
                    let own = hits.iter().map(|h| h.0).filter(|h| (h.x - m.x).abs() < 1.1 * s);
                    let own: Vec<f32> = own
                        .map(|h| h.y)
                        .filter(|&y| y > m.top - s && y < m.bottom + s)
                        .collect();
                    let top = own.iter().copied().fold(f32::MAX, f32::min);
                    let bottom = own.iter().copied().fold(f32::MIN, f32::max);
                    own.is_empty() || m.top < top - 1.2 * s || m.bottom > bottom + 1.2 * s
                })
                .copied()
                .collect();
            self.select_wholes(&self.whole_hits(&self.wide, &stems), &self.wide, &mut out);
            for head in self.stacked_rims(strokes) {
                self.merge(&mut out, head);
            }
        }
        self.select_wholes(&self.whole_hits(&self.whole, strokes), &self.whole, &mut out);
        if !self.known.old && !self.coarse {
            // Of small notes, only those between ledger lines are not confused with letters.
            let mut small = Vec::new();
            self.select_wholes(
                &self.whole_hits(&self.small_whole, strokes),
                &self.small_whole,
                &mut small,
            );
            let beside = |h: &NoteHead| {
                out.iter()
                    .any(|o| (o.x - h.x).abs() < 1.2 * s && (o.y - h.y).abs() < 0.8 * s)
            };
            small.retain(|h| !beside(h));
            out.extend(small);
            // The rim of a large one is beside that of the usual shape, where nothing should be.
            let mut large = self.whole_hits(&self.large_whole, strokes);
            large.retain(|(h, _)| self.is_clear_ring(h, &self.large_whole));
            let mut found = Vec::new();
            self.select_wholes(&large, &self.large_whole, &mut found);
            let beside = |h: &NoteHead| {
                out.iter()
                    .any(|o| (o.x - h.x).abs() < 1.2 * s && (o.y - h.y).abs() < 0.8 * s)
            };
            found.retain(|h| !beside(h));
            out.extend(found);
        }
        if self.known.old {
            for head in self.broken_wholes(strokes) {
                let beside = |h: &NoteHead| h.step == head.step && (h.x - head.x).abs() < 1.2 * s;
                if !out.iter().any(beside) {
                    self.merge(&mut out, head);
                }
            }
        }
        out
    }

    /// Is the whole rim there, with a hole inside and nothing but paper around it?
    fn is_clear_ring(&self, h: &Hit, t: &Template) -> bool {
        const MIN_RIM: f32 = 0.86;
        const MIN_WHITE: f32 = 0.5;
        const MAX_CORNER: f32 = 0.08;
        let mean = |area: &[Span]| self.staff.cover.mean(h.x, h.y, area);
        let corner = |area: &[Span]| self.staff.cover_solid.mean(h.x, h.y, area);
        mean(&t.rim) >= MIN_RIM
            && 1.0 - mean(&t.core) >= MIN_WHITE
            && corner(&t.left_corners).max(corner(&t.right_corners)) <= MAX_CORNER
            && (self.has_walls(h.x, h.y, t) || self.has_walls_beside_line(h.x, h.y, t))
    }

    /// Places where a whole note fits, away from the strokes. Score with and without the ink above and below, which
    /// can belong to another whole note.
    fn whole_hits(&self, t: &Template, strokes: &[Stem]) -> Vec<(Hit, f32)> {
        const MIN_STROKE: f32 = 3.0;
        let s = self.s;
        let min_whole = if self.known.old { MIN_OLD_WHOLE } else { MIN_WHOLE };
        // A whole note of the other voice can be right below the stem of a chord.
        let beyond = if self.known.old { 0.1 * s } else { 0.5 * s };
        let middle = spans((0.4 * s) as i32, |x, y| (x / 0.35).hypot(y / 0.25) <= s);
        let mut hits: Vec<(Hit, f32)> = Vec::new();
        let small = t.size < 1.0;
        for step in self.steps.clone().filter(|step| !small || step.abs() >= 7) {
            let y = self.staff.step_y(step);
            if y < s || y > self.staff.ink.height() as f32 - s {
                continue;
            }
            let mut row = [0.0; 8];
            for (i, x) in (self.first_x as i32..(self.staff.ink.width() as f32 - s) as i32).enumerate() {
                if i % row.len() == 0 {
                    row = self.staff.cover_solid.means(x, floor(y), &t.inside);
                }
                let (mut inside, x) = (row[i % row.len()], x as f32);
                let mean = |area: &[Span]| self.staff.cover.mean(x, y, area);
                // A black head of another voice right before it, whose stem goes up between them
                let voice = |m: &Stem| {
                    let stands =
                        (0.85 * s..1.15 * s).contains(&(x - m.x)) && m.top < y - 2.0 * s && m.bottom > y - 0.5 * s;
                    stands && self.is_black_head_at(m)
                };
                let voice = |m: &Stem| !self.known.old && !self.coarse && !small && voice(m);
                let beside_voice = || strokes.iter().any(voice);
                // Between two lines, the hole is open above and below, so it is not filled.
                let further = Hit {
                    step: step + step.signum(),
                    x,
                    y,
                    score: 0.0,
                };
                let ledger = || !self.known.old && !self.coarse && step.abs() == 5 && self.has_ledgers(&further, t);
                let space = step % 2 != 0 && (step.abs() <= 3 || ledger());
                let open = inside < min_whole && space && self.has_walls(x, y, t);
                let (max_white, min_rim) = match (open, self.known.old) {
                    (true, true) => (0.98, 0.5),
                    (true, false) => (0.98, 0.8),
                    (false, _) => (0.8, MIN_WHOLE_RIM),
                };
                // Right outside the staff, the line itself closes the hole.
                let at_line = !self.known.old && !self.coarse && step.abs() == 5 && inside < min_whole;
                let sides = || mean(&t.left).max(mean(&t.right));
                let corners = || {
                    let all = [&t.left_corners, &t.right_corners].map(|c| self.staff.cover_solid.mean(x, y, c));
                    all[0].max(all[1])
                };
                let clean = || corners() < 0.05 && (sides() < 0.06 || mean(&t.right) < 0.06 && beside_voice());
                let below_line = at_line && mean(&t.rim) >= MIN_TORN_RIM && clean() && self.has_walls(x, y, t);
                // A gap in the rim opens the hole of one on a line, whose sides are still there above and below the line.
                let torn = || {
                    let on_line = !self.known.old && !self.coarse && !small && step % 2 == 0 && step.abs() <= 4;
                    on_line
                        && mean(&t.rim) >= MIN_TORN_RIM_ON_LINE
                        && 1.0 - mean(&t.core) >= 0.88
                        && clean()
                        && self.has_walls_beside_line(x, y, t)
                };
                let torn = torn();
                if open || below_line || torn && inside < min_whole {
                    inside = OPEN_WHOLE;
                }
                // A line through the middle leaves less of a thin rim.
                let pale = self.known.old && step.abs() <= 4 && step % 2 == 0 && inside >= 0.7;
                if inside < min_whole && !pale {
                    continue;
                }
                let mut sides = [mean(&t.left), mean(&t.right)];
                if sides[0] > sides[1] && beside_voice() {
                    sides[0] = sides[1];
                }
                let (free, crowded) = (sides[0].min(sides[1]), sides[0].max(sides[1]));
                let corners = [&t.left_corners, &t.right_corners].map(|c| self.staff.cover_solid.mean(x, y, c));
                if pale && crowded <= 0.15 && corners[0].max(corners[1]) <= 0.15 {
                    inside = inside.max(OPEN_WHOLE);
                }
                if inside < min_whole
                    || small && (inside < 0.85 || corners[0].max(corners[1]) > 0.08 || !self.has_walls(x, y, t))
                {
                    continue;
                }
                // A tie can begin right at an open one.
                let ring = !self.known.old && !self.coarse && inside >= 0.94 && mean(&t.rim) >= 0.85;
                let alone = inside
                    - if open {
                        0.4 * free + 0.2 * crowded
                    } else if ring && free < 0.05 && corners[0].max(corners[1]) < 0.12 {
                        // An accidental right before it
                        0.25 * crowded
                    } else {
                        0.6 * crowded
                    };
                let white = 1.0 - mean(&t.core);
                // Some prints have a large hole.
                let clear = !self.known.old && inside >= 0.9 && mean(&t.rim) >= 0.65;
                let max_white = if clear || torn { 0.98 } else { max_white };
                // The staff line and the ledger line above and below take a part of the rim.
                let framed = ledger() && inside >= 0.85 && crowded < 0.08 && corners[0].max(corners[1]) < 0.05;
                // In small scans, the heads are blurred and rather narrow, so that only a part of their rim is in its place.
                let closed = !open && !below_line && !torn;
                let lonely = || {
                    let printed = !self.known.old && !self.coarse && !small && closed && self.staff.is_small();
                    printed
                        && inside >= 0.84
                        && white >= 0.35
                        && crowded <= 0.04
                        && corners[0].max(corners[1]) <= 0.03
                        && self.has_leaning_hole(x, y, t)
                        && self.has_tall_sides(x, y)
                };
                let min_rim = match framed || torn {
                    _ if lonely() => 0.36,
                    true => 0.55,
                    false => min_rim,
                };
                if alone < min_whole || !(0.12..max_white).contains(&white) || mean(&t.rim) < min_rim {
                    continue;
                }
                // The space between other symbols and a barline is less clear.
                let free_ring = crowded < 0.03 && corners[0].max(corners[1]) < 0.03 && mean(&t.rim) >= 0.84;
                let min_white = if free_ring { 0.68 } else { 0.82 };
                if open && !self.known.old && (white < min_white || corners[0].max(corners[1]) > 0.1) {
                    continue;
                }
                let score = alone - 0.4 * corners[0].max(corners[1]);
                let h = Hit { step, x, y, score };
                // Heads are beside their stem, so one below the end of a stem belongs to another voice.
                let below = |m: &Stem| open && (m.x - x).abs() < 0.4 * s && (m.bottom - y).abs() < 0.7 * s;
                let on_stroke =
                    |m: &Stem| !below(m) && (m.x - x).abs() < 1.1 * s && m.top - beyond < y && m.bottom + beyond > y;
                // The stem of a black head or a rest right above or below a clear one can include its edge.
                let clear = !self.known.old && !self.coarse && alone >= 0.85 && mean(&t.rim) >= 0.8;
                let touches = |m: &Stem| {
                    let side = if m.bottom - y > y - m.top { 1.0 } else { -1.0 };
                    let reaches = |edge: f32| (edge - y).abs() < 0.7 * s;
                    let black = || self.staff.cover.mean(x, y + side * s, &middle) >= 0.85;
                    let rest = || {
                        self.known.rests.iter().any(|r| {
                            let (u, v) = self.staff.geometry.from_page(r.x, r.y);
                            (u - m.x).abs() < s && (m.top..m.bottom).contains(&v)
                        })
                    };
                    clear && (reaches(m.top) || reaches(m.bottom)) && (black() || rest())
                };
                // Nor does the stem of a black head above it belong to it, or of one below: only the other half of a half note
                // would be so far from its stem.
                let other = |m: &Stem| {
                    let black = |x: f32, y: f32| self.staff.cover.mean(x, y, &middle) >= 0.9;
                    let up = m.top < y - 0.8 * s && black(m.x + 0.55 * s, m.top + 0.1 * s);
                    let down = m.bottom > y + 0.8 * s && black(m.x - 0.55 * s, m.bottom - 0.1 * s);
                    !self.known.old && !self.coarse && alone >= 0.8 && (m.x - x).abs() >= 0.85 * s && (up || down)
                };
                // A stem goes up at the right side of its head and down at the left one. The stroke of a flat is shorter,
                // and between stem and beam there is less white.
                let wrong_side = |m: &Stem| {
                    let (up, down) = (y - m.top, m.bottom - y);
                    let beside = if up > down { x - m.x } else { m.x - x };
                    clear
                        && white >= 0.5
                        && beside >= 0.35 * s
                        && up.min(down) < 0.7 * s
                        && up.max(down) >= MIN_STROKE * s
                };
                // The sides of whole notes above each other are two strokes that begin and end together.
                let are_sides = |m: &Stem| {
                    let other = |o: &Stem| {
                        let ends = (m.top - o.top).abs().max((m.bottom - o.bottom).abs());
                        (0.7 * s..1.2 * s).contains(&(m.x - o.x).abs())
                            && (m.x + o.x - 2.0 * x).abs() < 0.25 * s
                            && ends < 0.3 * s
                    };
                    let printed = !self.known.old && !self.coarse && !small;
                    printed
                        && alone >= 0.85
                        && white >= 0.5
                        && corners[0].max(corners[1]) < 0.05
                        && strokes.iter().any(other)
                };
                let blocks =
                    |m: &Stem| on_stroke(m) && !(touches(m) || other(m) || wrong_side(m) || voice(m) || are_sides(m));
                if !strokes.iter().any(blocks) && self.has_ledgers(&h, t) {
                    hits.push((h, alone));
                }
            }
        }
        hits
    }

    /// A whole note above the staff with letters next to it, and nothing above or below it.
    fn is_letter_o(&self, head: &NoteHead, found: &[NoteHead]) -> bool {
        const MIN_STEP: i32 = 6;
        const MIN_INK: f32 = 0.2;
        let (s, cover) = (self.s, &self.staff.cover);
        let near = |o: &&NoteHead| (o.x - head.x).abs() < 1.5 * s && (o.y - head.y).abs() < 3.0 * s;
        if head.stem.is_some() || head.step < MIN_STEP || found.iter().filter(near).count() > 1 {
            return false;
        }
        let (x, y, r) = ((head.x - 2.8 * s) as i32, (head.y - 0.5 * s) as i32, s as i32);
        let area = (y..y + r).flat_map(|y| (x..x + 6 * r / 5).map(move |x| (x, y)));
        let inside = area.filter(|&(x, y)| x >= 0 && y >= 0 && (y as usize) < cover.height());
        inside.map(|(x, y)| cover.at(x as usize, y as usize)).sum::<f32>() > MIN_INK * (r * 6 * r / 5) as f32
    }

    /// A black head with the paper that a flag encloses right beside it fits half a space too far on the way to the flag.
    fn leave_paper_at_flags(&self, found: &mut [NoteHead]) {
        const MIN_DARK: f32 = 0.95;
        const MIN_MORE: f32 = 0.2;
        let s = self.s;
        let j = (0.15 * s) as i32;
        let dark = |step: i32, x: f32| {
            let y = self.staff.step_y(step);
            let at = |(dx, dy): (i32, i32)| {
                let (x, y) = (x + dx as f32, y + dy as f32);
                (self.staff.cover.mean(x, y, &self.normal.inside), x, y)
            };
            let places = (-j..=j).flat_map(|dy| (-j..=j).map(move |dx| (dx, dy)));
            places.map(at).fold((0.0, x, y), |a, b| if b.0 > a.0 { b } else { a })
        };
        let all = found.to_vec();
        for h in found.iter_mut() {
            if h.size != 1.0 || h.cross || h.stem.is_none() || h.kind[0].value != HeadKind::Filled {
                continue;
            }
            let near = |o: &NoteHead| (o.view.0 - h.view.0).abs() < 1.5 * s && (o.view.1 - h.view.1).abs() < 1.7 * s;
            if all.iter().any(|o| o.step != h.step && near(o)) {
                continue;
            }
            let own = dark(h.step, h.view.0).0;
            let other = [h.step - 1, h.step + 1].map(|k| (k, dark(k, h.view.0)));
            let (step, (most, x, y)) = if other[0].1.0 > other[1].1.0 {
                other[0]
            } else {
                other[1]
            };
            if most >= MIN_DARK && most >= own + MIN_MORE {
                (h.step, h.x, h.y, h.view) = (step, x, y, (x, y));
            }
        }
    }

    /// Is this one of two flags a third apart at the end of a stem that points down, of which one fits badly?
    fn is_flag_in_chord(&self, head: &NoteHead, found: &[NoteHead]) -> bool {
        const BADLY: f32 = 0.85;
        const MIN_STEM: f32 = 0.85;
        const MAX_BESIDE: f32 = 0.25;
        let own = |o: &&NoteHead| o.stem == Some(StemDirection::Down) && o.stem == head.stem && o.tip == head.tip;
        let mut chord: Vec<&NoteHead> = found.iter().filter(own).collect();
        chord.sort_by_key(|h| h.step);
        // The lower flag can be torn.
        let (low, high, top) = match chord[..] {
            [low, high, .., top] => (low, high, top),
            [low, top] => (low, low, top),
            _ => return false,
        };
        let black = chord.iter().all(|h| h.kind[0].value == HeadKind::Filled);
        let badly = || high.step - low.step == 2 && low.score.min(high.score) < BADLY;
        let flags = top.score > BADLY && (badly() || chord.len() == 2 && top.step <= low.step + 4);
        let ends = head.tip.is_some_and(|t| t.1 > self.staff.step_y(-5) + self.s);
        // Below a chord, there is only the stem, which goes on. Flags curl beside it or end it.
        let goes_on = |tip: (f32, f32)| {
            let cover = &self.staff.cover;
            let rows = (low.view.1 + 0.9 * self.s) as usize..(tip.1 as usize).min(cover.height());
            let beside = (tip.0 + 0.3 * self.s) as i32..(tip.0 + 0.9 * self.s) as i32;
            let free = cover.mean_in(beside, rows.start as i32..rows.end as i32) <= MAX_BESIDE;
            let rows: Vec<usize> = rows.filter(|&y| cover.known(y)).collect();
            let columns = (tip.0 as usize).max(1) - 1..=(tip.0 as usize + 1).min(cover.width() - 1);
            let dark = |y: &&usize| columns.clone().any(|x| cover.at(x, **y) >= 0.5);
            free && rows.iter().filter(dark).count() as f32 > MIN_STEM * rows.len() as f32
        };
        let flags = flags && !head.tip.is_some_and(goes_on);
        black && flags && ends && top.step >= high.step + 2 && head.step <= high.step
    }

    /// Whole notes with gaps in their rim, which do not enclose their hole.
    fn broken_wholes(&self, strokes: &[Stem]) -> Vec<NoteHead> {
        const DARK: f32 = 0.5;
        const MIN_CLOSED: f32 = 0.79;
        const MAX_CORE: f32 = 0.2;
        /// If the rim leaves no doubt
        const MAX_SURE_CORE: f32 = 0.3;
        const SURE_RIM: f32 = 0.85;
        /// The sides of neighbouring whole notes look like a shorter stem.
        const MIN_LONG: f32 = 2.6;
        let s = self.s;
        let cover = &self.staff.cover;
        let at = |x: f32, y: f32| {
            let within = x >= 0.0 && y >= 0.0 && (x as usize) < cover.width() && (y as usize) < cover.height();
            if within { cover.at(x as usize, y as usize) } else { 0.0 }
        };

        let mut hits: Vec<Hit> = Vec::new();
        for step in self.steps.clone() {
            let y = self.staff.step_y(step);
            if y < s || y > cover.height() as f32 - s {
                continue;
            }
            let mut cores = [0.0; 8];
            for (i, x) in (self.first_x as i32..(cover.width() as f32 - 1.5 * s) as i32).enumerate() {
                if i % cores.len() == 0 {
                    cores = cover.means(x, floor(y), &self.wide.core);
                }
                let (core, x) = (cores[i % cores.len()], x as f32);
                // Most places are empty, which the rim shows faster than the whole ring.
                if core > MAX_SURE_CORE || cover.mean(x, y, &self.wide.wide_rim) < MIN_WHOLE_RIM {
                    continue;
                }
                let (closed, rim, angles) = self.ring(x, y);
                let sure = closed >= 1.0 && rim >= SURE_RIM;
                let (max_core, min_angles) = if sure {
                    (MAX_SURE_CORE, ANGLES / 3)
                } else {
                    (MAX_CORE, ANGLES / 2)
                };
                if closed < MIN_CLOSED || rim < MIN_WHOLE_RIM || angles < min_angles || core > max_core {
                    continue;
                }
                // Both sides are thick, but no black heads.
                let thick = |k: usize| {
                    let is_dark = |r: &usize| {
                        let p = self.on_oval(x, y, k, 0.05 * *r as f32);
                        at(p.0, p.1) >= DARK
                    };
                    (15..=24).filter(is_dark).count() >= 3 && !(22..=32).all(|r| is_dark(&r))
                };
                let sides = [[ANGLES - 1, 0, 1], [ANGLES / 2 - 1, ANGLES / 2, ANGLES / 2 + 1]];
                let score = 0.5 * (closed + rim);
                let h = Hit { step, x, y, score };
                let black_below = (-4..=1).any(|d| {
                    let x = x + 0.05 * d as f32 * s;
                    cover.mean(x, y + s, &self.normal.inside) > 0.8
                });
                let on_stroke = |m: &Stem| {
                    let near = (m.x - x).abs() < 1.1 * s && m.top - 0.1 * s < y && m.bottom + 0.1 * s > y;
                    // The stem of a black head below can touch the rim.
                    let of_other = m.x < x && m.top > y - 0.4 * s && black_below;
                    near && m.bottom - m.top > MIN_LONG * s && !of_other
                };
                let clear = |area: &[Span]| cover.mean(x, y, area) <= 0.35;
                if sides.iter().all(|k| k.iter().filter(|&&k| thick(k)).count() >= 2)
                    && (clear(&self.wide.left) || clear(&self.wide.right))
                    && !strokes.iter().any(on_stroke)
                    && self.has_ledgers(&h, &self.wide)
                {
                    hits.push(h);
                }
            }
        }
        hits.sort_by(|a, b| b.score.total_cmp(&a.score));
        let mut best: Vec<Hit> = Vec::new();
        for h in hits {
            let near = |o: &Hit| (o.x - h.x).abs() < 1.2 * s && (o.step - h.step).abs() < 2;
            if !best.iter().any(near) {
                best.push(h);
            }
        }
        best.iter().map(|h| self.note(h, &self.whole, None)).collect()
    }

    /// Is there ink on the left and right of the place, but none in the middle?
    fn has_walls(&self, x: f32, y: f32, t: &Template) -> bool {
        self.has_walls_at(&[-0.15, 0.0, 0.15], x, y, t)
    }

    /// The same for a hole that is divided by a staff line.
    fn has_walls_beside_line(&self, x: f32, y: f32, t: &Template) -> bool {
        self.has_walls_at(&[-0.2, 0.2], x, y, t)
    }

    /// The same for the hole of a whole note, which can lean to one side.
    fn has_leaning_hole(&self, x: f32, y: f32, t: &Template) -> bool {
        [0.0, 0.075, 0.15].iter().any(|u| {
            [(-u, -0.15), (0.0, 0.0), (*u, 0.15)]
                .iter()
                .all(|&(u, v)| self.has_walls_at(&[v], x + u * self.s, y, t))
        })
    }

    /// Unlike the white between two dots
    fn has_tall_sides(&self, x: f32, y: f32) -> bool {
        const DARK: f32 = 0.5;
        let (s, cover) = (self.s, &self.staff.cover);
        let dark = |u: f32, v: f32| {
            let inside = u >= 0.0 && v >= 0.0 && (u as usize) < cover.width() && (v as usize) < cover.height();
            inside && cover.at(u as usize, v as usize) >= DARK
        };
        let side = |k: f32, v: f32| (6..=17).any(|d| dark(x + k * 0.05 * d as f32 * s, y + v * s));
        [-0.25, 0.25].iter().all(|&v| side(-1.0, v) && side(1.0, v))
    }

    /// Is there white at these heights (in staff spaces), with ink to the left and right of it?
    fn has_walls_at(&self, heights: &[f32], x: f32, y: f32, t: &Template) -> bool {
        const DARK: f32 = 0.5;
        let cover = &self.staff.cover;
        let radius = 0.5 * WIDE_HALF.0 * t.size * self.s * self.staff.head_size;
        let at = |x: f32, y: f32| match x >= 0.0 && y >= 0.0 && (x as usize) < cover.width() {
            true if (y as usize) < cover.height() => cover.at(x as usize, y as usize),
            _ => 0.0,
        };
        let wall = |side: f32, y: f32| {
            (0..=(radius * 1.1) as i32).any(|d| at(x + side * (radius * 0.9 + d as f32), y) >= DARK)
        };
        heights.iter().all(|d| {
            let y = y + d * self.s;
            wall(-1.0, y) && wall(1.0, y) && at(x, y) < DARK
        })
    }

    /// Does the ledger line next to a whole note reach beyond it on both sides? Letters have none.
    fn has_ledger_ends(&self, h: &Hit, t: &Template) -> bool {
        const MIN_COVER: f32 = 0.35;
        if h.step.abs() < 6 || self.known.old || self.coarse {
            return true;
        }
        let cover = &self.staff.cover;
        let y = self.staff.step_y(h.step / 2 * 2) as i32;
        let half = WHOLE.0 * t.size * self.s;
        let darkest = |x: f32| {
            let rows = (y - 4).max(0) as usize..((y + 5).max(0) as usize).min(cover.height());
            let x = (x.max(0.0) as usize).min(cover.width() - 1);
            rows.map(|y| cover.at(x, y)).fold(0.0, f32::max)
        };
        let end = |first: i32, side: f32| {
            let all = (first..first + 5).map(|d| darkest(h.x + side * (half + 0.05 * self.s * d as f32)));
            all.sum::<f32>() / 5.0
        };
        let beyond = |first: i32| end(first, -1.0).min(end(first, 1.0)) >= MIN_COVER;
        // Right outside the only ledger line, the head is so narrow at the line that this shows earlier, and ends there.
        // Nor is the number of a measure a head, whose hole goes from one side to the other.
        let short = || {
            let ends = || end(10, -1.0).max(end(10, 1.0)) <= 0.2;
            h.step.abs() == 7 && beyond(-2) && ends() && self.has_walls(h.x, h.y, t)
        };
        // Or there is another ledger line, with nothing but paper around it.
        let another = || {
            let (r, s) = ((0.8 * half) as i32, self.s);
            let line = self.staff.step_y(h.step / 2 * 2 - 2 * h.step.signum());
            let columns = h.x as i32 - r..h.x as i32 + r;
            let darkest = |x: i32| {
                let rows = (line as i32 - 4).max(0) as usize..((line as i32 + 5).max(0) as usize).min(cover.height());
                let x = (x.max(0) as usize).min(cover.width() - 1);
                rows.map(|y| cover.at(x, y)).fold(0.0, f32::max)
            };
            let dark = columns.clone().filter(|&x| darkest(x) >= 0.5);
            // The frame of a rehearsal mark goes on.
            let ends = |side: f32| {
                let mut beyond = (6..=16).map(|k| h.x + side * (half + 0.05 * s * k as f32));
                beyond.any(|x| darkest(x as i32) <= 0.2)
            };
            let paper = |side: f32| {
                let (a, b) = (line + side * 0.32 * s, line + side * 0.6 * s);
                cover.mean_in(columns.clone(), a.min(b) as i32..a.max(b) as i32 + 1) <= 0.1
            };
            let line = dark.count() as f32 >= 0.9 * columns.len() as f32 && ends(-1.0) && ends(1.0);
            h.step.abs() >= 8 && line && paper(-1.0) && paper(1.0)
        };
        // On a short line, the head itself is what ends where the line goes on.
        let hole = || {
            let lean = |u: f32| {
                [-1.0, 1.0]
                    .iter()
                    .all(|k| self.has_walls_at(&[0.2 * k], h.x + k * u * self.s, h.y, t))
            };
            [0.0, 0.1, 0.2].into_iter().any(lean)
        };
        let through = || {
            let hole = if h.step % 2 == 0 {
                hole()
            } else {
                self.has_walls(h.x, h.y, t)
            };
            // The frame of a rehearsal mark goes on.
            let short = |k: i32| {
                let y = self.staff.step_y(k * h.step.signum()) as usize;
                let paper = |x: f32| cover.at((x.max(0.0) as usize).min(cover.width() - 1), y) <= 0.2;
                [-1.0, 1.0]
                    .iter()
                    .all(|side| (16..=32).any(|d| paper(h.x + side * 0.05 * self.s * d as f32)))
            };
            let line = h.step / 2 * 2;
            hole && self.has_thin_ends(h, line) && (6..line.abs()).step_by(2).all(short)
        };
        beyond(2) || short() || another() || through()
    }

    fn select_wholes(&self, hits: &[(Hit, f32)], t: &Template, out: &mut Vec<NoteHead>) {
        let s = self.s;
        let min_whole = if self.known.old { MIN_OLD_WHOLE } else { MIN_WHOLE };
        let reach = if self.known.old { 2..=3 } else { 2..=2 };
        for (h, alone) in hits.iter().filter(|(h, _)| self.has_ledger_ends(h, t)) {
            let stacked = |o: &(Hit, f32)| reach.contains(&(o.0.step - h.step).abs()) && (o.0.x - h.x).abs() < 0.15 * s;
            if h.score >= min_whole {
                self.merge(out, self.note(h, t, None));
            } else if hits.iter().any(stacked) {
                let score = alone.min(0.9);
                self.merge(out, self.note(&Hit { score, ..*h }, t, None));
            }
        }
    }
}

/// Two short strokes close together, as in sharps and naturals
fn are_twins(a: &Stem, b: &Stem, s: f32, old: bool) -> bool {
    let overlap = a.bottom.min(b.bottom) - a.top.max(b.top);
    // A stem and its flag run side by side too, but are not equally long.
    let shift = (a.top - b.top).abs().max((a.bottom - b.bottom).abs());
    let longest = if shift < 0.35 * s && !old { 3.6 } else { 3.2 };
    let short = |m: &Stem| m.bottom - m.top < longest * s;
    (0.3 * s..0.8 * s).contains(&(a.x - b.x).abs()) && overlap > 1.2 * s && shift < 0.8 * s && short(a) && short(b)
}

/// Is this head with a stem up the black place where the flags of the other note begin? Their outer side does not go on
/// beyond that note.
fn is_in_flag(head: &NoteHead, note: &NoteHead, s: f32) -> bool {
    let ways = (head.stem, note.stem) == (Some(StemDirection::Up), Some(StemDirection::Down));
    let sure = note.size == 1.0 && note.kind[0].value == HeadKind::Filled && note.score >= 0.95;
    let (Some(own), Some(other), true) = (head.tip, note.tip, ways && sure) else {
        return false;
    };
    let below = note.view.1 + 0.8 * s..other.1 + 0.3 * s;
    let beside = (0.5 * s..1.4 * s).contains(&(own.0 - other.0));
    beside && own.1 > note.view.1 - 0.6 * s && below.contains(&head.view.1)
}

/// The black place where two flags begin looks like another head of a single note, but a less perfect one near the free end
/// of the stem.
fn without_flag(heads: Vec<Hit>, free: f32, s: f32) -> Vec<Hit> {
    const PERFECT: f32 = 0.95;
    const MIN_STEPS: i32 = 3;
    const MIN_LENGTH: f32 = 2.8;
    let rest = |h: &Hit| (h.y - free).abs() / s;
    let [a, b] = heads.as_slice() else { return heads };
    let (first, last) = if rest(a) > rest(b) { (a, b) } else { (b, a) };
    let single = first.score >= PERFECT && rest(first) >= MIN_LENGTH && (first.step - last.step).abs() >= MIN_STEPS;
    // Stems of chords are hardly ever so short.
    let flag = rest(last) < 1.6 && last.score <= first.score - 0.06 || rest(last) < 2.2 && last.score < 0.88;
    if single && flag { vec![*first] } else { heads }
}

/// Drops the strokes of sharps and naturals.
fn without_accidentals(strokes: &[Stem], s: f32, old: bool) -> Vec<Stem> {
    let twins = |a: &Stem, b: &Stem| are_twins(a, b, s, old);
    strokes
        .iter()
        .filter(|a| !strokes.iter().any(|b| twins(a, b)))
        .copied()
        .collect()
}

/// For each pixel, the width of the dark horizontal run it belongs to.
/// Dynamics count as paper: right below a head they would make its stem longer.
fn run_widths<'a>(staff: &'a CleanStaff, dynamics: &[Dynamic]) -> Cow<'a, [u16]> {
    let widths = staff.runs.get_or_init(|| all_run_widths(staff));
    if dynamics.is_empty() {
        return Cow::Borrowed(widths);
    }
    let (s, cover) = (staff.spacing, &staff.cover);
    let (w, h) = (cover.width(), cover.height());
    let max_stem = (0.27 * s) as u16;
    let mut out = widths.clone();
    for d in dynamics {
        // The part of the view where the mark is, with much space around it
        let sides = [-1.0, 1.0].map(|side| (d.x + side * d.half_width, d.y + side * d.half_height));
        let corners = sides.iter().flat_map(|a| sides.iter().map(|b| (a.0, b.1)));
        let corners: Vec<(f32, f32)> = corners.map(|(x, y)| staff.geometry.from_page(x, y)).collect();
        let around = |of: fn(&(f32, f32)) -> f32, size: usize| {
            let from = corners.iter().map(of).fold(f32::MAX, f32::min) - s;
            let to = corners.iter().map(of).fold(0.0, f32::max) + s;
            (from.max(0.0) as usize).min(size)..(to as usize).min(size)
        };
        let (columns, rows) = (around(|c| c.0, w), around(|c| c.1, h));
        for y in rows.filter(|&y| cover.known(y)) {
            for x in columns.clone().filter(|&x| widths[y * w + x] > 0) {
                let (px, py) = staff.geometry.to_page(x as f32 + 0.5, y as f32 + 0.5);
                // A stem that touches the mark goes on.
                let stem = || {
                    let dark = |&y: &usize| widths[y * w + x] > 0 || !cover.known(y);
                    let rows = (0..=y).rev().take_while(dark).last().unwrap_or(y)..(y..h).take_while(dark).count() + y;
                    let thin = rows.clone().filter(|&y| widths[y * w + x] <= max_stem).count();
                    rows.len() as f32 >= 1.8 * s && 2 * thin >= rows.len()
                };
                if d.contains(px, py) && !stem() {
                    out[y * w + x] = 0;
                }
            }
        }
    }
    Cow::Owned(out)
}

/// The same with all marks
fn all_run_widths(staff: &CleanStaff) -> Vec<u16> {
    let cover = &staff.cover;
    let (w, h) = (cover.width(), cover.height());
    let mut out = vec![0u16; w * h];
    for y in 0..h {
        let mut x = 0;
        while x < w {
            let start = x;
            while x < w && cover.at(x, y) >= MIN_INK {
                x += 1;
            }
            (start..x).for_each(|i| out[y * w + i] = (x - start) as u16);
            x += 1;
        }
        // Pale stems of old prints and photos
        let reach = (0.3 * staff.spacing) as usize;
        for x in (0..w).filter(|_| cover.known(y)) {
            if out[y * w + x] == 0 && cover.stroke(x, y, MIN_INK, reach) {
                out[y * w + x] = 1;
            }
        }
    }
    out
}

/// Pixels of strokes that are so pale that only their length tells them from the paper
fn pale_strokes(staff: &CleanStaff) -> Vec<(usize, usize)> {
    const LENGTH: f32 = 2.0;
    const MIN_CONTRAST: f32 = 0.08;
    /// A blot counts no more than this.
    const MOST: f32 = 0.2;
    /// The end of a stroke has at least half of the contrast.
    const END: f32 = 0.4;
    const HEAD: f32 = 0.6;
    let cover = &staff.cover;
    let reach = (0.3 * staff.spacing) as usize;
    let rows: Vec<usize> = (0..cover.height()).filter(|&y| cover.known(y)).collect();
    let (length, end) = ((LENGTH * staff.spacing) as usize, (END * staff.spacing) as usize);
    // Between the paper at both sides, and beside a head
    let (mut free, mut beside) = (vec![0.0; rows.len() + 1], vec![0.0; rows.len() + 1]);
    let mean = |sums: &[f32], from: usize, to: usize| (sums[to] - sums[from]) / (to - from) as f32;
    let mut out = Vec::new();
    for x in reach..cover.width().saturating_sub(reach) {
        for (k, &y) in rows.iter().enumerate() {
            let (left, own, right) = (cover.at(x - reach, y), cover.at(x, y), cover.at(x + reach, y));
            let paper = if left.max(right) >= HEAD {
                left.min(right)
            } else {
                left.max(right)
            };
            free[k + 1] = free[k] + (own - left.max(right)).clamp(-MOST, MOST);
            beside[k + 1] = beside[k] + (own - paper).clamp(-MOST, MOST);
        }
        let mut k = 0;
        while k + length <= rows.len() {
            if mean(&free, k, k + length) < MIN_CONTRAST {
                k += 1;
                continue;
            }
            let (mut from, mut to) = (k, k + length);
            while to < rows.len() && mean(&free, to + 1 - length, to + 1) >= MIN_CONTRAST {
                to += 1;
            }
            k = to;
            while from + end < to && mean(&free, from, from + end) < MIN_CONTRAST / 2.0 {
                from += 1;
            }
            while from + end < to && mean(&free, to - end, to) < MIN_CONTRAST / 2.0 {
                to -= 1;
            }
            while from > 0 && mean(&beside, from - 1, from - 1 + end) >= MIN_CONTRAST {
                from -= 1;
            }
            while to < rows.len() && mean(&beside, to + 1 - end, to + 1) >= MIN_CONTRAST {
                to += 1;
            }
            out.extend(rows[from..to].iter().map(|&y| (x, y)));
        }
    }
    out
}

/// A black head of two voices with a whole note of a third one right beside it: only the stem at its free side was seen as one that
/// fits, because there is no paper on the other side of the head.
fn share_head_beside_ring(chords: &mut [Chord], wholes: &[NoteHead], s: f32) {
    const CLEAR: f32 = 0.9;
    const MIN_LENGTH: f32 = 2.5;
    let clear = |h: &&NoteHead| {
        let black = h.size == 1.0 && h.kind[0].value == HeadKind::Filled && h.score >= CLEAR;
        let ring =
            |w: &NoteHead| (0.8 * s..1.8 * s).contains(&(w.view.0 - h.view.0)) && (w.view.1 - h.view.1).abs() < 0.8 * s;
        black && h.stem == Some(StemDirection::Up) && wholes.iter().any(ring)
    };
    let upper: Vec<NoteHead> = chords.iter().flat_map(|c| &c.1).filter(clear).cloned().collect();
    for (stem, heads) in chords
        .iter_mut()
        .filter(|c| c.1.is_empty() && c.0.bottom - c.0.top >= MIN_LENGTH * s)
    {
        let own = |h: &&NoteHead| {
            let (x, y) = h.view;
            (0.35 * s..0.75 * s).contains(&(x - stem.x)) && (y - stem.top).abs() < 0.5 * s
        };
        heads.extend(upper.iter().find(own).map(|h| NoteHead {
            tip: Some((stem.x, stem.bottom)),
            stem: Some(StemDirection::Down),
            ..h.clone()
        }));
    }
}

/// Does a head let only a little light through? `white`: share in its middle, `hole`: how much brighter that is than its rim,
/// `rows`: share in each row of its middle.
fn is_black_enough(score: f32, white: f32, hole: impl Fn() -> f32, rows: impl Fn() -> Vec<f32>, worn: bool) -> bool {
    /// Smallest score, most white
    const DULL: (f32, f32) = (0.82, 0.2);
    const WORN: (f32, f32) = (0.74, 0.25);
    /// In photos, one can also be pale all over. The paper between two beams lies in some rows only.
    const PALE: (f32, f32) = (0.78, 0.25);
    const EVEN: f32 = 0.1;
    let fits = |(min, max): (f32, f32)| score >= min && white <= max;
    let even = || {
        let ends = rows().iter().fold((1.0f32, 0.0f32), |(a, b), &w| (a.min(w), b.max(w)));
        hole() <= EVEN && ends.1 - ends.0 <= EVEN
    };
    fits(if worn { WORN } else { DULL }) || fits(PALE) && even()
}

/// Two stems at the same heads can take them for heads of different sizes, but there is only one chord.
fn agree_on_size(chords: &mut [Chord], s: f32) {
    /// A single head can be that of a grace note.
    const MIN_HEADS: usize = 2;
    let is_small = |c: &Chord| c.1.len() >= MIN_HEADS && c.1.iter().all(|h| h.size < 1.0);
    let opposite = |a: &Chord, b: &Chord| a.1[0].stem.is_some() && a.1[0].stem != b.1[0].stem;
    let same = |a: &Chord, b: &Chord| {
        let near = |(a, b): (&NoteHead, &NoteHead)| a.step == b.step && (a.x - b.x).abs() < 0.5 * s;
        a.1.len() == b.1.len() && a.1.iter().zip(&b.1).all(near)
    };
    for k in (0..chords.len()).filter(|&k| is_small(&chords[k])).collect::<Vec<_>>() {
        let usual = |c: &&Chord| same(&chords[k], c) && opposite(&chords[k], c) && c.1.iter().all(|h| h.size == 1.0);
        let Some(other) = chords.iter().find(usual).map(|c| c.1.clone()) else {
            continue;
        };
        for (h, o) in chords[k].1.iter_mut().zip(other) {
            *h = NoteHead {
                stem: h.stem,
                tip: h.tip,
                ..o
            };
        }
    }
}

/// A line that touches a black head makes it fit just as well one step further, but not in the middle of that step.
/// `aside`: distance from there in staff spacings
fn without_shifted(hits: &mut [Option<Hit>], aside: impl Fn(&Hit) -> f32, black: impl Fn(&Hit) -> bool) {
    const SURE: f32 = 0.85;
    const EQUAL: f32 = 0.01;
    const MIN_ASIDE: f32 = 0.08;
    let all: Vec<Hit> = hits
        .iter()
        .flatten()
        .filter(|h| h.score >= SURE && black(h))
        .copied()
        .collect();
    for hit in hits {
        let better = |h: &Hit, o: &Hit| {
            let equal = (h.score - o.score).abs() <= EQUAL;
            (h.step - o.step).abs() == 1 && equal && aside(h) >= aside(o) + MIN_ASIDE
        };
        *hit = hit.filter(|h| !black(h) || !all.iter().any(|o| better(h, o)));
    }
}

/// Best selection without two heads on neighboring steps (they would overlap).
fn independent(hits: &[Option<Hit>]) -> Vec<Hit> {
    const BONUS: f32 = 0.1;
    let gain = |h: &Option<Hit>| h.map_or(0.0, |h| h.score - MIN_SCORE + BONUS);
    let mut best = vec![0.0f32; hits.len() + 2];
    for i in (0..hits.len()).rev() {
        best[i] = best[i + 1].max(gain(&hits[i]) + best[i + 2]);
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i < hits.len() {
        match hits[i] {
            Some(h) if gain(&hits[i]) + best[i + 2] >= best[i + 1] => {
                out.push(h);
                i += 2;
            }
            _ => i += 1,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corrections::Joint;
    use crate::detect_durations;
    use crate::drawing::{Drawing, SPACING};

    /// Step, value and direction of the stem for the notes between two columns, from left to right and from top to bottom.
    fn notes(page: &Drawing, columns: std::ops::Range<f32>) -> Vec<(i32, u32, StemDirection)> {
        let (views, mut known) = (page.views(), Known::default());
        let mut heads = detect_heads(&views, &known);
        detect_durations(&views, &mut known, &mut heads);
        let mut own: Vec<&NoteHead> = heads.iter().filter(|h| columns.contains(&h.x)).collect();
        own.sort_by_key(|h| ((h.x / SPACING) as i32, -h.step));
        own.iter().map(|h| (h.step, h.value, h.stem.unwrap())).collect()
    }

    /// Small quarter notes high above the staff
    fn small_notes(page: &mut Drawing) {
        for (k, step) in [9, 11, 9, 10].into_iter().enumerate() {
            let x = 250.0 + 80.0 * k as f32;
            page.head(x, step, CUE_SIZE);
            page.stem(x, step, CUE_SIZE, 140.0);
        }
    }

    #[test]
    fn two_stems_agree_on_the_size_of_their_heads() {
        let mut page = Drawing::staff();
        for step in [-3, -1, 1] {
            page.head(400.0, step, 1.0);
        }
        page.stem(400.0, 1, 1.0, page.y(8));
        let heads = detect_heads(&page.views(), &Known::default());
        let sizes_of = |sizes: [f32; 2], count: usize| {
            let chord = |direction: StemDirection, size: f32| {
                let stem = Stem {
                    x: heads[0].x,
                    top: page.y(8),
                    bottom: page.y(-8),
                };
                let own = heads[..count].iter().cloned();
                let own = own.map(|h| NoteHead {
                    size,
                    stem: Some(direction),
                    ..h
                });
                (stem, own.collect())
            };
            let mut chords = [chord(StemDirection::Up, sizes[0]), chord(StemDirection::Down, sizes[1])];
            agree_on_size(&mut chords, SPACING);
            assert!(chords[0].1.iter().all(|h| h.stem == Some(StemDirection::Up)));
            assert!(chords[1].1.iter().all(|h| h.stem == Some(StemDirection::Down)));
            chords.map(|c| c.1[0].size)
        };
        assert_eq!(heads.len(), 3);
        assert_eq!(sizes_of([1.0, CUE_SIZE], 3), [1.0, 1.0]);
        assert_eq!(sizes_of([CUE_SIZE, 1.0], 3), [1.0, 1.0]);
        // Two small chords, and a single small head that can be a grace note
        assert_eq!(sizes_of([CUE_SIZE, CUE_SIZE], 3), [CUE_SIZE, CUE_SIZE]);
        assert_eq!(sizes_of([1.0, CUE_SIZE], 1), [1.0, CUE_SIZE]);
    }

    #[test]
    fn whole_notes_on_top_of_each_other() {
        // Those between two lines are too open to be found alone.
        for steps in [&[1][..], &[-3, 0], &[-2, 1, 3]] {
            let mut page = Drawing::staff();
            steps.iter().for_each(|&step| page.open_whole(800.0, step));
            let found = detect_heads(&page.views(), &Known::default());
            let mut found: Vec<_> = found.iter().map(|h| (h.step, h.kind[0].value)).collect();
            found.sort_by_key(|h| h.0);
            let printed: Vec<_> = steps.iter().map(|&step| (step, HeadKind::Whole)).collect();
            assert_eq!(found, if steps.len() > 1 { printed } else { Vec::new() });
        }
    }

    #[test]
    fn small_head_on_a_thick_ledger_line() {
        let steps = |on_ledger: bool| {
            let mut page = Drawing::staff();
            page.head(400.0, -4, CUE_SIZE);
            if on_ledger {
                page.head(400.0, -6, CUE_SIZE);
            }
            let y = page.y(-6);
            page.line((400.0 - SPACING, y), (400.0 + SPACING, y), 0.2 * SPACING);
            // It becomes thicker towards the head.
            page.line((400.0, y), (400.0 + 0.56 * SPACING, y), 0.4 * SPACING);
            page.stem(400.0, -4, CUE_SIZE, page.y(-10));
            let found = detect_heads(&page.views(), &Known::default());
            let mut found: Vec<_> = found.iter().map(|h| (h.step, h.size)).collect();
            found.sort_by_key(|h| h.0);
            found
        };
        assert_eq!(steps(true), [(-6, CUE_SIZE), (-4, CUE_SIZE)]);
        assert_eq!(steps(false), [(-4, CUE_SIZE)]);
    }

    #[test]
    fn lower_small_head_is_no_gap_between_flags() {
        let views = |low: Option<f32>| {
            let mut page = Drawing::staff();
            page.head(400.0, -4, CUE_SIZE);
            if let Some(size) = low {
                page.head(400.0, -6, size);
            }
            page.stem(400.0, -4, CUE_SIZE, page.y(-10));
            page.views()
        };
        let mut chord = detect_heads(&views(Some(CUE_SIZE)), &Known::default());
        chord.sort_by_key(|h| h.step);
        let [low, high] = &chord[..] else { panic!("{chord:?}") };
        let is_gap = |size: Option<f32>| {
            let (views, known) = (views(size), Known::default());
            StaffFinder::new(&views[0], 0, Vec::new(), &known).between_flags(low, high)
        };
        // A little smaller than most
        assert_eq!([Some(CUE_SIZE), Some(0.55), None].map(is_gap), [false, false, true]);
        // Below a head of usual size, such a spot is the root of a flag.
        let usual = NoteHead {
            size: 1.0,
            ..high.clone()
        };
        let (views, known) = (views(Some(0.55)), Known::default());
        assert!(StaffFinder::new(&views[0], 0, Vec::new(), &known).between_flags(low, &usual));
    }

    #[test]
    fn blurred_head_on_a_ledger_line_is_a_single_one() {
        let steps = |up: f32, down: f32| {
            let mut page = Drawing::staff();
            let y = page.y(6);
            for d in [-up, down] {
                page.blot(400.0, y + d * SPACING);
            }
            page.line((400.0 - 0.9 * SPACING, y), (400.0 + 0.9 * SPACING, y), 0.15 * SPACING);
            page.stem(400.0, 6, 1.0, page.y(-1));
            let found = detect_heads(&page.views(), &Known::default());
            found.iter().map(|h| h.step).collect::<Vec<_>>()
        };
        assert_eq!(steps(0.0, 0.0), [6]);
        assert_eq!(steps(0.2, 0.35), [6]);
        // Two of them
        assert_eq!(steps(0.5, 0.5), [5, 7]);
    }

    #[test]
    fn stem_that_is_lost_up_to_the_next_line() {
        let read = |own_stem: bool| {
            let mut page = Drawing::staff();
            page.head(400.0, 1, 1.0);
            let x = 400.0 - 0.52 * SPACING;
            // It only begins at the line below the head.
            page.line((x, page.y(-1) + 0.1 * SPACING), (x, page.y(-6)), 0.13 * SPACING);
            if own_stem {
                page.stem(400.0, 1, 1.0, page.y(8));
            }
            let found = detect_heads(&page.views(), &Known::default());
            found.iter().map(|h| (h.step, h.stem)).collect::<Vec<_>>()
        };
        assert_eq!(read(false), [(1, Some(StemDirection::Down))]);
        assert_eq!(read(true), [(1, Some(StemDirection::Up))]);
    }

    #[test]
    fn large_whole_notes() {
        let steps = [0, 2, -2, 4, -4, 1, -3];
        let mut page = Drawing::staff();
        for (i, &step) in steps.iter().enumerate() {
            page.whole(300.0 + 130.0 * i as f32, step, (1.02, 0.6), (0.44, 0.4));
        }
        let (views, known) = (page.views(), Known::default());
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        let mut found = finder.whole_notes(&finder.strokes());
        found.sort_by(|a, b| a.x.total_cmp(&b.x));
        assert_eq!(found.iter().map(|h| h.step).collect::<Vec<_>>(), steps);
    }

    /// Only a part of their rim is where it is in other fonts, and the ledger line above them is hardly longer than they are.
    #[test]
    fn narrow_whole_notes_of_a_small_scan() {
        let steps = [1, -1, -3, -7, 3];
        let found = |spacing: f32| {
            let mut page = Drawing::staff();
            for (i, &step) in steps.iter().enumerate() {
                let x = 300.0 + 130.0 * i as f32;
                page.whole(x, step, (0.7, 0.45), (0.26, 0.36));
                if step == -7 {
                    page.line((x - 0.95 * SPACING, page.y(-6)), (x + 0.95 * SPACING, page.y(-6)), 2.0);
                }
            }
            let (views, known) = (page.views_with(spacing), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let mut found = finder.whole_notes(&finder.strokes());
            found.sort_by(|a, b| a.x.total_cmp(&b.x));
            found.iter().map(|h| h.step).collect::<Vec<_>>()
        };
        assert_eq!(found(10.6), steps);
    }

    /// The line ends right behind the head that it goes through. A letter has none.
    #[test]
    fn whole_note_on_a_short_ledger_line() {
        let steps = |half: f32| {
            let mut page = Drawing::staff();
            page.whole(500.0, 6, (0.76, 0.47), (0.42, 0.36));
            let y = page.y(6);
            page.line((500.0 - half * SPACING, y), (500.0 + half * SPACING, y), 2.0);
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let found = finder.whole_notes(&finder.strokes());
            found.iter().map(|h| h.step).collect::<Vec<_>>()
        };
        assert_eq!((steps(0.92), steps(0.7)), (vec![6], vec![]));
    }

    /// The same with a hole that leans to the left
    #[test]
    fn whole_note_of_a_small_scan_with_a_leaning_hole() {
        let mut page = Drawing::staff();
        page.leaning(700.0, 1, (0.65, 0.46, 0.0), (0.49, 0.18, -40.98));
        let (views, known) = (page.views_with(10.6), Known::default());
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        let found = finder.whole_notes(&finder.strokes());
        assert_eq!(found.iter().map(|h| h.step).collect::<Vec<_>>(), [1]);
    }

    /// The staff line takes the middle of the hole. What is left of it can look like a small black head.
    #[test]
    fn half_note_on_a_blurred_line_of_a_small_scan() {
        let found = |step: i32, hollow: Option<[(f32, f32, f32); 2]>, line: f32| {
            let mut page = Drawing::staff();
            let y = page.y(step);
            match hollow {
                Some([outline, hole]) => {
                    page.leaning(700.0, step, outline, hole);
                    page.line((700.0 - 0.5 * SPACING, y), (700.0 + 0.5 * SPACING, y), line);
                }
                None => page.head(700.0, step, 1.0),
            }
            let x = 700.0 + 0.49 * SPACING;
            page.line((x, y), (x, page.y(step + 7)), 3.0);
            let (views, known) = (page.views_with(10.6), Known::default());
            let heads = StaffFinder::new(&views[0], 0, Vec::new(), &known).find();
            heads
                .iter()
                .map(|h| (h.step, h.size, h.kind[0].value))
                .collect::<Vec<_>>()
        };
        let line = found(0, Some([(0.66, 0.43, 20.69), (0.48, 0.21, 31.6)]), 5.63);
        assert_eq!(line, [(0, 1.0, HeadKind::Hollow)]);
        let small = found(-2, Some([(0.62, 0.38, 15.42), (0.47, 0.21, 35.98)]), 6.07);
        assert_eq!(small, [(-2, 1.0, HeadKind::Hollow)]);
        assert_eq!(found(0, None, 0.0), [(0, 1.0, HeadKind::Filled)]);
    }

    #[test]
    fn sides_of_whole_notes_above_each_other_are_no_stems() {
        let is_found = |sides: &[f32]| {
            let mut page = Drawing::staff();
            for step in [-2, -4, -6] {
                page.whole(700.0, step, (0.79, 0.52), (0.4, 0.42));
            }
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let at = |step: i32, d: f32| views[0].geometry.from_page(700.0 + d * SPACING, page.y(step));
            let strokes: Vec<Stem> = sides
                .iter()
                .map(|&d| Stem {
                    x: at(-4, d).0,
                    top: at(-1, d).1,
                    bottom: at(-7, d).1,
                })
                .collect();
            let hits = finder.whole_hits(&finder.whole, &strokes);
            hits.iter().any(|(h, _)| h.step == -4)
        };
        assert_eq!([is_found(&[-0.45, 0.45]), is_found(&[-0.45])], [true, false]);
    }

    /// The digits above the staff enclose two small holes, and their feet reach to the left and right like a ledger line.
    #[test]
    fn number_of_a_measure_is_no_whole_note() {
        let steps = |number: bool| {
            let mut page = Drawing::staff();
            page.whole(500.0, 7, (0.8, 0.48), (0.42, 0.36));
            let y = page.y(6);
            page.line((500.0 - 0.95 * SPACING, y), (500.0 + 0.95 * SPACING, y), 2.0);
            if number {
                page.line((500.0, y - 0.35 * SPACING), (500.0, y - 0.65 * SPACING), 5.0);
            }
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let found = finder.whole_notes(&finder.strokes());
            found.iter().map(|h| h.step).collect::<Vec<_>>()
        };
        assert_eq!(steps(false), [7]);
        assert!(steps(true).is_empty());
    }

    #[test]
    fn white_between_two_dots_of_a_small_scan_is_no_whole_note() {
        let mut page = Drawing::staff();
        for x in [500.0, 500.0 + 1.55 * SPACING] {
            page.line((x, page.y(-1)), (x, page.y(-1)), 0.4 * SPACING);
        }
        let (views, known) = (page.views_with(11.4), Known::default());
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        assert!(finder.whole_notes(&finder.strokes()).is_empty());
    }

    #[test]
    fn whole_note_on_a_line_with_an_open_hole() {
        let mut page = Drawing::staff();
        page.open_whole(400.0, 0);
        let found = detect_heads(&page.views(), &Known::default());
        let found: Vec<_> = found.iter().map(|h| (h.step, h.kind[0].value)).collect();
        assert_eq!(found, [(0, HeadKind::Whole)]);
    }

    #[test]
    fn head_on_a_ledger_line_that_is_too_far_away() {
        // The line and the head are printed a little too low.
        let mut page = Drawing::staff();
        let place = |page: &mut Drawing, x: f32, low: f32, line: f32| {
            let y = page.y(-8);
            page.blot(x, y + low);
            for y in [page.y(-6) + line, y + line] {
                page.line((x - 0.9 * SPACING, y), (x + 0.9 * SPACING, y), 6.0);
            }
            page.stem(x, -8, 1.0, page.y(0));
        };
        place(&mut page, 400.0, 0.32 * SPACING, 0.28 * SPACING);
        place(&mut page, 700.0, 0.5 * SPACING, 0.0);
        let steps = |columns| notes(&page, columns).iter().map(|n| n.0).collect::<Vec<_>>();
        assert_eq!(steps(350.0..450.0), [-8]);
        // Below the line
        assert_eq!(steps(650.0..750.0), [-9]);
    }

    #[test]
    fn head_on_a_ledger_line_that_seems_to_be_above_it() {
        let step = |on_line: bool, hollow: bool| {
            let mut page = Drawing::staff();
            // The line is a little too far away from the staff.
            let line = page.y(6) - 0.15 * SPACING;
            page.line((700.0 - 0.9 * SPACING, line), (700.0 + 0.9 * SPACING, line), 2.0);
            let y = if on_line {
                line + 0.05 * SPACING
            } else {
                line - 0.5 * SPACING
            };
            if hollow {
                page.ring(700.0, y);
            } else {
                page.blot(700.0, y);
            }
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let (x, y) = views[0].geometry.from_page(700.0, page.y(7));
            let score = 0.8;
            let hit = Hit { step: 7, x, y, score };
            finder.step_on_line(&finder.note(&hit, &finder.normal, None))
        };
        for hollow in [false, true] {
            assert_eq!(step(true, hollow), 6);
            assert_eq!(step(false, hollow), 7);
        }
    }

    #[test]
    fn broken_half_note_across_a_line() {
        let step = |across: f32| {
            let mut page = Drawing::staff();
            let (x, line) = (700.0, page.y(-2));
            // The upper half of the rim and a piece of its lower half
            let rim = [(-0.6, 0.0), (-0.45, -0.35), (0.0, -0.5), (0.45, -0.45)];
            for pair in rim.windows(2) {
                let at = |p: (f32, f32)| (x + p.0 * SPACING, line + p.1 * SPACING);
                page.line(at(pair[0]), at(pair[1]), 4.0);
            }
            page.line((x + 5.0, line), (x - 3.0, line + across * SPACING), 4.0);
            page.stem(x + 0.55 * SPACING, -2, 0.0, page.y(5));
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let (x, y) = views[0].geometry.from_page(x, page.y(-1));
            let hit = Hit {
                step: -1,
                x,
                y,
                score: 0.8,
            };
            let mut head = finder.note(&hit, &finder.normal, Some(StemDirection::Up));
            head.kind[0].value = HeadKind::Hollow;
            finder.step_across_line(&head, &[])
        };
        assert_eq!(step(0.4), Some(-2));
        assert_eq!(step(0.0), None);
        // What goes on is no head.
        assert_eq!(step(1.2), None);
    }

    #[test]
    fn stem_that_begins_at_the_ledger_line_below_its_head() {
        let mut page = Drawing::staff();
        page.head(700.0, 7, 1.0);
        let stem = 700.0 - 0.55 * SPACING;
        page.line((stem, page.y(6) + 0.7 * SPACING), (stem, page.y(-1)), 3.0);
        assert_eq!(notes(&page, 650.0..750.0), [(7, 4, StemDirection::Down)]);
    }

    #[test]
    fn head_beyond_a_gap_of_its_stem() {
        let found = |gap: bool, beam: bool, up: bool| {
            let mut page = Drawing::staff();
            let side = if up { 1.0 } else { -1.0 };
            let step = |k: i32| if up { -k } else { k };
            let end = page.y(step(-7));
            let columns = [640.0, 700.0, 760.0];
            let mut stems = Vec::new();
            for (i, x) in columns.into_iter().enumerate() {
                page.blot(x, page.y(step(1)));
                let x = x + side * 0.55 * SPACING;
                stems.push(x);
                // Only a short piece is left of the stem in the middle.
                let from = if gap && i == 1 {
                    end + side * 1.9 * SPACING
                } else {
                    page.y(step(1))
                };
                page.line((x, from), (x, end), 2.0);
            }
            if beam {
                page.line((stems[0], end), (stems[2], end), 9.0);
            }
            let heads = detect_heads(&page.views(), &Known::default());
            let own = heads.iter().filter(|h| (h.x - 700.0).abs() < 20.0);
            own.map(|h| {
                (
                    h.step == step(1),
                    h.stem == Some(if up { StemDirection::Up } else { StemDirection::Down }),
                )
            })
            .collect::<Vec<_>>()
        };
        for up in [true, false] {
            assert_eq!(found(false, true, up), [(true, true)]);
            assert_eq!(found(true, true, up), [(true, true)]);
            // Without the beam, the piece can be anything.
            assert_eq!(found(true, false, up), []);
        }
    }

    #[test]
    fn blurred_sign_right_in_front_of_a_clear_head() {
        let mut page = Drawing::staff();
        page.head(700.0, 1, 1.0);
        page.stem(700.0, 1, 1.0, page.y(8));
        page.sign(AccidentalKind::Natural, 676.0, 1, 1.0);
        let views = page.views();
        let signs = crate::accidentals::detect_accidentals(&views, &[], false);
        assert_eq!(signs.len(), 1);
        for (score, clear) in [(Some(0.9), true), (Some(CERTAIN - 0.05), true), (None, false)] {
            let accidentals = score.map(|score| Accidental { score, ..signs[0] });
            let known = Known {
                accidentals: accidentals.into_iter().collect(),
                ..Known::default()
            };
            let heads = detect_heads(&views, &known);
            assert_eq!(heads[0].score > 0.95, clear);
        }
    }

    #[test]
    fn head_that_touches_the_sign_of_the_next_note() {
        let mut page = Drawing::staff();
        page.head(700.0, 1, 1.0);
        page.stem(700.0, 1, 1.0, page.y(-6));
        page.sign(AccidentalKind::Sharp, 720.0, 2, 1.0);
        let views = page.views();
        let accidentals = crate::accidentals::detect_accidentals(&views, &[], false);
        for (accidentals, count) in [(accidentals, 1), (Vec::new(), 0)] {
            let known = Known {
                accidentals,
                ..Known::default()
            };
            assert_eq!(detect_heads(&views, &known).len(), count);
        }
    }

    #[test]
    fn paper_between_a_beam_and_a_sign_is_no_head() {
        let place = (700.0, 300.0);
        let closed = |dx: f32, dy: f32| {
            let known = Known {
                accidentals: vec![sharp((place.0 + dx * SPACING, place.1 + dy * SPACING), 0.9)],
                ..Known::default()
            };
            known.closes_ring(place, SPACING)
        };
        assert!(closed(0.05, 1.8) && closed(0.05, -1.8));
        // The sign of the note itself, and one far below
        assert!(!closed(-1.3, 0.0) && !closed(0.0, 2.5));
    }

    #[test]
    fn head_that_touches_a_line_is_not_on_it() {
        // Score and distance from the middle of the step
        let steps = |hits: &[(f32, f32)]| {
            let hit = |(k, &(score, y)): (usize, &(f32, f32))| Hit {
                step: 4 + k as i32,
                x: 0.0,
                y,
                score,
            };
            let mut hits: Vec<Option<Hit>> = hits.iter().enumerate().map(hit).map(Some).collect();
            without_shifted(&mut hits, |h| h.y, |_| true);
            hits.iter().flatten().map(|h| h.step).collect::<Vec<_>>()
        };
        assert_eq!(steps(&[(0.942, 0.1), (0.937, 0.0)]), [5]);
        assert_eq!(steps(&[(0.937, 0.0), (0.942, 0.1)]), [4]);
        // The better one, and two that say nothing
        assert_eq!(steps(&[(0.97, 0.1), (0.937, 0.0)]), [4, 5]);
        assert_eq!(steps(&[(0.942, 0.05), (0.937, 0.0)]), [4, 5]);
    }

    #[test]
    fn blurred_head_on_a_short_stem() {
        let mut page = Drawing::staff();
        page.head(700.0, 1, 1.0);
        page.head(700.0, -4, 0.88);
        let (views, known) = (page.views(), Known::default());
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        let (x, y) = finder.staff.geometry.from_page(700.0, page.y(-4));
        let stem = Stem {
            x: x - 0.55 * finder.s * finder.staff.head_size,
            top: y,
            bottom: y + 2.1 * finder.s,
        };
        let hit = |step: i32| Hit {
            step,
            x,
            y: views[0].step_y(step),
            score: 1.0,
        };
        let other = |direction| finder.note(&hit(1), &finder.normal, Some(direction));
        let found = |direction| {
            let heads = finder.on_short_stems(&[stem], &[other(direction)]);
            heads.iter().map(|h| h.step).collect::<Vec<_>>()
        };
        assert_eq!(found(StemDirection::Up), [-4]);
        assert_eq!(found(StemDirection::Down), []);
    }

    #[test]
    fn short_stem_of_a_second_voice() {
        let found = |other: bool| {
            let mut page = Drawing::staff();
            if other {
                page.head(700.0, 1, 1.0);
                page.stem(700.0, 1, 1.0, page.y(8));
            }
            page.head(700.0, -4, 1.0);
            page.stem(700.0, -4, 1.0, page.y(-4) + 2.1 * SPACING);
            notes(&page, 650.0..750.0)
        };
        let (up, down) = (StemDirection::Up, StemDirection::Down);
        assert_eq!(found(true), [(1, 4, up), (-4, 4, down)]);
        // Alone, it can be anything.
        assert_eq!(found(false), []);
    }

    #[test]
    fn short_stem_of_a_second_voice_at_the_same_head() {
        let mut page = Drawing::staff();
        page.head(700.0, -4, 1.0);
        page.stem(700.0, -4, 1.0, page.y(3));
        let x = 700.0 - 0.55 * SPACING;
        page.line((x, page.y(-4)), (x, page.y(-4) + 1.9 * SPACING), 2.0);
        let (up, down) = (StemDirection::Up, StemDirection::Down);
        let mut found = notes(&page, 650.0..750.0);
        found.sort_by_key(|n| n.2 == down);
        assert_eq!(found, [(-4, 4, up), (-4, 4, down)]);
        // A slur that begins at the head bends away.
        let mut page = Drawing::staff();
        page.head(700.0, 0, 1.0);
        page.stem(700.0, 0, 1.0, page.y(-7));
        let y = page.y(0) - 12.0;
        let at = |k: i32| {
            let t = k as f32 / 8.0;
            (709.0 + 8.0 * t * t + 4.0 * t, y - 42.0 * t)
        };
        for k in 0..8 {
            page.line(at(k), at(k + 1), 2.5);
        }
        assert_eq!(notes(&page, 650.0..750.0), [(0, 4, down)]);
    }

    #[test]
    fn clear_half_note_below_a_black_one_is_no_flag() {
        let steps = |shift: f32| -> Vec<i32> {
            let mut page = Drawing::staff();
            page.head(700.0, 5, 1.0);
            page.ring(700.0 + shift, page.y(3));
            let x = 700.0 + 0.55 * SPACING;
            page.line((x, page.y(14)), (x, page.y(3)), 3.0);
            page.line((689.0, page.y(5)), (689.0, page.y(-5)), 3.0);
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let at = |k: i32| finder.staff.geometry.from_page(x, page.y(k));
            let ((x, top), (_, bottom)) = (at(14), at(3));
            let hits = finder.chord(&Stem { x, top, bottom }, StemDirection::Up, &finder.normal);
            hits.iter().map(|h| h.step).collect()
        };
        assert_eq!(steps(0.0), [3, 5]);
        assert_eq!(steps(1.5), [5]);
    }

    #[test]
    fn clear_head_between_two_voices_is_no_third() {
        let mut page = Drawing::staff();
        page.head(700.0, 3, 1.1);
        for d in [-0.5, 0.5] {
            page.small_blot(700.0, page.y(3) + d * SPACING, 0.6);
        }
        page.line((711.0, page.y(14)), (711.0, page.y(3)), 3.0);
        page.line((689.0, page.y(3)), (689.0, page.y(-5)), 3.0);
        let (views, known) = (page.views(), Known::default());
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        let stem = |x: f32, top: i32, bottom: i32| {
            let at = |k: i32| finder.staff.geometry.from_page(x, page.y(k));
            let ((x, top), (_, bottom)) = (at(top), at(bottom));
            Stem { x, top, bottom }
        };
        let (up, down) = (stem(711.0, 14, 3), stem(689.0, 3, -5));
        let ((x, y), step) = (finder.staff.geometry.from_page(700.0, page.y(3)), 3);
        let third = |score: f32| {
            let only = finder.note(&Hit { step, x, y, score }, &finder.normal, Some(StemDirection::Up));
            finder.third_not_unison(&up, &down, &only).is_some()
        };
        assert!(third(0.86));
        assert!(!third(1.0));
    }

    #[test]
    fn head_in_the_middle_of_a_third() {
        let heads = |printed: &[i32], read: &[i32]| {
            let mut page = Drawing::staff();
            for &step in printed {
                page.head(700.0, step, 1.05);
            }
            page.stem(700.0, 4, 1.0, page.y(-8));
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let place = |step: i32| views[0].geometry.from_page(700.0, page.y(step));
            let stem = Stem {
                x: place(0).0 - 0.55 * finder.s,
                top: place(4).1,
                bottom: place(-8).1,
            };
            let note = |step: i32| {
                let ((x, y), score) = (place(step), 0.8);
                finder.note(&Hit { step, x, y, score }, &finder.normal, Some(StemDirection::Down))
            };
            let mut chords = [(stem, read.iter().map(|&k| note(k)).collect())];
            finder.thirds_not_fourths(&mut chords);
            let mut steps: Vec<i32> = chords[0].1.iter().map(|h| h.step).collect();
            steps.sort();
            steps
        };
        assert_eq!(heads(&[4, 2, 0], &[3, 0]), [0, 2, 4]);
        assert_eq!(heads(&[3, 0], &[3, 0]), [0, 3]);
        assert_eq!(heads(&[3, 1, 0], &[3, 0]), [0, 3]);
        assert_eq!(heads(&[4, 2, 0, -2, -4], &[2, 0, -2, -3]), [-3, -2, 0, 2]);
    }

    #[test]
    fn stem_that_only_its_length_tells_from_the_paper() {
        let found = |gray: u8| {
            let mut page = Drawing::staff();
            page.head(400.0, 0, 1.0);
            page.head(700.0, 0, 1.0);
            page.head(700.0, -2, 1.0);
            page.pale(gray, |page| {
                page.stem(400.0, 0, 1.0, page.y(-9));
                page.stem(700.0, 0, 1.0, page.y(-8));
            });
            // Its beginning can be seen.
            page.pale(170, |page| _ = page.stem(400.0, 0, 1.0, page.y(-5)));
            let heads = detect_heads(&page.views(), &Known::default());
            let steps = |x: f32| -> Vec<i32> {
                let mut steps: Vec<i32> = heads
                    .iter()
                    .filter(|h| (h.x - x).abs() < 10.0)
                    .map(|h| h.step)
                    .collect();
                steps.sort();
                steps
            };
            let end = heads.iter().find(|h| h.x < 500.0).and_then(|h| h.stem_end).unwrap().1;
            (steps(700.0), (end - page.y(0)) / SPACING)
        };
        let (steps, length) = found(185);
        assert_eq!(steps, [-2, 0]);
        assert!(length > 4.0, "{length}");
        let (steps, length) = found(225);
        assert_eq!(steps, []);
        assert!(length < 3.5, "{length}");
    }

    #[test]
    fn heads_of_a_chord_without_the_stem_between_them() {
        let steps = |upper: i32| {
            let mut page = Drawing::staff();
            for step in [upper, upper - 2, 0, -2] {
                page.head(700.0, step, 1.0);
            }
            page.stem(700.0, 0, 1.0, page.y(-9));
            notes(&page, 650.0..750.0)
        };
        let down = StemDirection::Down;
        assert_eq!(steps(5), [5, 3, 0, -2].map(|step| (step, 4, down)));
        // A third is missing between them.
        assert_eq!(steps(6), [0, -2].map(|step| (step, 4, down)));
    }

    #[test]
    fn stem_that_begins_anew_at_a_head_of_the_chord() {
        // By how much the upper heads seem to have a shorter stem afterwards
        let missing = |lowest: i32| {
            let mut page = Drawing::staff();
            for step in [5, 3, lowest] {
                page.head(700.0, step, 1.0);
            }
            page.stem(700.0, 5, 1.0, page.y(-9));
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let mut found = finder.find();
            assert_eq!(found.len(), 3);
            found.sort_by_key(|h| h.step);
            let end = found[0].tip.unwrap();
            for h in &mut found[1..] {
                h.tip = Some((end.0, end.1 - 2.0 * finder.s));
            }
            finder.complete_black_chords(&mut found);
            found.sort_by_key(|h| h.step);
            [1, 2].map(|k| ((end.1 - found[k].tip.unwrap().1) / finder.s).round())
        };
        assert_eq!(missing(0), [0.0, 0.0]);
        // Too far apart for a chord without a head in between
        assert_eq!(missing(-1), [2.0, 2.0]);
    }

    #[test]
    fn pale_stem_ends_at_bare_paper() {
        let length = |gap: f32| {
            let mut page = Drawing::staff();
            page.head(700.0, 0, 1.0);
            let (x, y) = (700.0 - 0.55 * SPACING, page.y(-5));
            page.pale(170, |page| page.line((x, page.y(0)), (x, y), 3.0));
            page.line((x, y + gap), (x, y + gap + 20.0), 3.0);
            let head = detect_heads(&page.views(), &Known::default()).remove(0);
            (head.stem_end.unwrap().1 - page.y(0)) / SPACING
        };
        assert!(length(0.0) > 3.2, "{}", length(0.0));
        assert!(length(10.0) < 2.8, "{}", length(10.0));
    }

    #[test]
    fn end_of_a_flag_is_no_head_of_the_chord() {
        let steps = |spot: i32| -> Vec<i32> {
            let mut page = Drawing::staff();
            page.head(700.0, 3, 1.0);
            page.head(700.0, spot, 1.0);
            let x = 700.0 - 0.55 * SPACING;
            page.line((x, page.y(3)), (x, page.y(-5)), 3.0);
            page.pale(185, |page| page.line((x, page.y(-5)), (x, page.y(-8)), 3.0));
            let heads = detect_heads(&page.views(), &Known::default());
            let mut steps: Vec<i32> = heads.iter().map(|h| h.step).collect();
            steps.sort();
            steps
        };
        assert_eq!(steps(-3), [3]);
    }

    #[test]
    fn side_of_flags_is_no_pale_stem() {
        // A clear head, which can have a stem that goes down already, and a spot below it
        let steps = |shift: f32, other: bool| {
            let mut page = Drawing::staff();
            page.head(700.0, 0, 1.0);
            page.small_blot(700.0, page.y(-5) + shift, 1.0);
            page.pale(185, |page| _ = page.stem(700.0, -5, 1.0, page.y(6)));
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let (x, y) = views[0].geometry.from_page(700.0, page.y(0));
            let hit = Hit {
                step: 0,
                x,
                y,
                score: 1.0,
            };
            let mut head = finder.note(&hit, &finder.normal, Some(StemDirection::Down));
            head.tip = Some((x - 0.55 * finder.s, y + 3.5 * finder.s));
            let mut found = if other { vec![head] } else { Vec::new() };
            finder.on_pale_stems(&mut found, &[]);
            let mut steps: Vec<i32> = found.iter().map(|h| h.step).collect();
            steps.sort();
            steps
        };
        assert_eq!(steps(6.0, true), [0]);
        assert_eq!(steps(6.0, false), [-5, 0]);
        // This one is clear itself.
        assert_eq!(steps(3.0, true), [-5, 0]);
    }

    #[test]
    fn letter_below_a_pale_stem_is_no_head() {
        // A spot between two steps fits a little less well.
        let count = |shift: f32| {
            let mut page = Drawing::staff();
            page.small_blot(700.0, page.y(0) + shift, 1.0);
            page.pale(185, |page| _ = page.stem(700.0, 0, 1.0, page.y(-8)));
            detect_heads(&page.views(), &Known::default()).len()
        };
        assert_eq!((count(3.0), count(5.0)), (1, 0));
    }

    #[test]
    fn pale_half_note_of_a_second_voice_with_a_short_stem() {
        let found = |length: f32| {
            let mut page = Drawing::staff();
            page.head(700.0, 5, 1.0);
            page.stem(700.0, 5, 1.0, page.y(12));
            page.pale(115, |page| page.hollow_head(700.0, -4));
            let x = 700.0 - 0.55 * SPACING;
            page.line((x, page.y(-4)), (x, page.y(-4) + length * SPACING), 2.0);
            let mut found = notes(&page, 650.0..750.0);
            found.retain(|n| n.0 < 0);
            found
        };
        assert_eq!(found(2.3), [(-4, 2, StemDirection::Down)]);
        assert_eq!(found(1.8), []);
    }

    #[test]
    fn whole_note_in_the_key_signature_is_a_sign() {
        let page = Drawing::staff();
        let staves: Vec<CleanStaff> = (0..3).flat_map(|_| page.views()).collect();
        let known = Known::default();
        let finder = StaffFinder::new(&staves[2], 2, Vec::new(), &known);
        let systems = System::from_joints(&[Joint::System, Joint::System]);
        let sign = |staff: usize| Accidental {
            staff,
            ..sharp((250.0, page.y(4)), 1.0)
        };
        let left = |x: f32, stem: Option<StemDirection>, staves_with: &[usize]| {
            let hit = Hit {
                step: -2,
                x: 300.0,
                y: staves[2].step_y(-2),
                score: 0.9,
            };
            let mut heads = vec![NoteHead {
                x,
                ..finder.note(&hit, &finder.normal, stem)
            }];
            let signs: Vec<Accidental> = staves_with.iter().map(|&i| sign(i)).collect();
            without_unread_keys(&mut heads, &signs, &staves, &systems);
            heads.len()
        };
        assert_eq!(left(252.0, None, &[0, 1]), 0);
        assert_eq!(left(252.0, Some(StemDirection::Up), &[0, 1]), 1);
        // Behind the signature
        assert_eq!(left(252.0 + 1.5 * SPACING, None, &[0, 1]), 1);
        // The other staves do not agree.
        assert_eq!(left(252.0, None, &[0]), 1);
    }

    #[test]
    fn grace_note_with_a_tiny_head() {
        let found = |flag: bool| {
            let mut page = Drawing::staff();
            page.head(730.0, 1, 1.0);
            page.stem(730.0, 1, 1.0, page.y(-6));
            page.head(700.0, -1, 0.55);
            let top = page.y(-1) - 2.3 * SPACING;
            let x = page.stem(700.0, -1, 0.55, top);
            if flag {
                page.line((x, top), (x + 0.5 * SPACING, top + 0.8 * SPACING), 4.0);
                page.line(
                    (x + 0.5 * SPACING, top + 0.8 * SPACING),
                    (x + 0.4 * SPACING, top + 1.6 * SPACING),
                    3.0,
                );
            }
            let heads = detect_heads(&page.views(), &Known::default());
            let near = heads.iter().filter(|h| (680.0..715.0).contains(&h.x));
            near.map(|h| (h.step, h.size < 1.0)).collect::<Vec<_>>()
        };
        assert_eq!(found(true), [(-1, true)]);
        assert_eq!(found(false), []);
    }

    #[test]
    fn grace_note_with_a_blurred_head() {
        let found = |flag: bool| {
            let mut page = Drawing::staff();
            page.head(730.0, 1, 1.0);
            page.stem(730.0, 1, 1.0, page.y(-6));
            page.pale(40, |p| p.head(700.0, -1, 0.48));
            let top = page.y(-1) - 2.3 * SPACING;
            let x = page.stem(700.0, -1, 0.55, top);
            if flag {
                page.line((x, top), (x + 0.5 * SPACING, top + 1.4 * SPACING), 4.0);
            }
            let heads = detect_heads(&page.views(), &Known::default());
            let near = heads.iter().filter(|h| (680.0..715.0).contains(&h.x));
            near.map(|h| (h.step, h.size < 1.0)).collect::<Vec<_>>()
        };
        assert_eq!(found(true), [(-1, true)]);
        assert_eq!(found(false), []);
    }

    #[test]
    fn grace_note_with_a_ragged_black_head() {
        // Smaller than the shape, so that its rim is missing
        let mut page = Drawing::staff();
        page.head(730.0, 1, 1.0);
        page.stem(730.0, 1, 1.0, page.y(-6));
        page.small_blot(700.0, page.y(-1), 0.4);
        let top = page.y(-1) - 2.3 * SPACING;
        let x = page.stem(700.0, -1, 0.55, top);
        page.line((x, top), (x + 0.5 * SPACING, top + 1.4 * SPACING), 4.0);
        let heads = detect_heads(&page.views(), &Known::default());
        let near: Vec<&NoteHead> = heads.iter().filter(|h| (680.0..715.0).contains(&h.x)).collect();
        let found: Vec<(i32, bool)> = near.iter().map(|h| (h.step, h.size < 1.0)).collect();
        assert_eq!(found, [(-1, true)]);
        assert!(near[0].score < 0.8, "{}", near[0].score);
    }

    #[test]
    fn head_that_is_pale_all_over() {
        let black = |white: f32, hole: f32, rows: &[f32]| is_black_enough(0.8, white, || hole, || rows.to_vec(), false);
        let even = [0.2, 0.23, 0.17];
        assert!(black(0.22, 0.05, &even));
        // A hole in the middle, the paper between flags, and that between beams
        assert!(!black(0.22, 0.2, &even) && !black(0.3, 0.05, &even) && !black(0.22, 0.05, &[0.1, 0.3, 0.35]));
    }

    #[test]
    fn small_heads_on_the_stems_of_usual_ones() {
        let found = |small: [f32; 3]| {
            let mut page = Drawing::staff();
            for (x, size) in [500.0, 600.0, 700.0].into_iter().zip(small) {
                page.head(x, -3, 1.0);
                page.stem(x, -3, 1.0, page.y(8));
                let stem = x + 0.55 * SPACING;
                page.head(stem - 0.55 * size * SPACING, 1, size);
            }
            let heads = detect_heads(&page.views(), &Known::default());
            let upper = heads.iter().filter(|h| h.step == 1);
            assert!(heads.iter().filter(|h| h.step == -3).all(|h| h.size == 1.0));
            upper.map(|h| h.size < 1.0).collect::<Vec<_>>()
        };
        assert_eq!(found([0.82; 3]), [true; 3]);
        // Only some heads are printed a little smaller.
        assert_eq!(found([0.82, 1.0, 0.82]), [false; 3]);
    }

    #[test]
    fn a_single_chord_with_a_small_head_as_in_another_staff() {
        let found = |small: f32, other: usize| {
            let staff = |places: &[f32], size: f32| {
                let mut page = Drawing::staff();
                for &x in places {
                    page.head(x, -3, 1.0);
                    let stem = page.stem(x, -3, 1.0, page.y(8));
                    page.head(stem - 0.55 * size * SPACING, 1, size);
                }
                page.views().remove(0)
            };
            let views = [staff(&[500.0, 600.0, 700.0][..other], 0.82), staff(&[900.0], small)];
            let heads = detect_heads(&views, &Known::default());
            let own: Vec<&NoteHead> = heads.iter().filter(|h| h.staff == 1 && h.step == 1).collect();
            assert!(own.len() == 1 && heads.iter().all(|h| !h.small));
            own[0].size < 1.0
        };
        assert!(found(0.82, 3));
        assert!(!found(1.0, 3));
        assert!(!found(0.82, 2));
    }

    #[test]
    fn clear_head_below_a_broken_ledger_line() {
        let mut page = Drawing::staff();
        page.blot(700.0, page.y(-9) - 2.0);
        page.stem(700.0, -9, 1.0, page.y(0));
        // The gap is just so wide that it counts for one of both steps.
        for (step, from, to) in [(-6, -14.0, -6.0), (-6, 3.0, 17.0), (-8, -17.0, 17.0)] {
            page.line((700.0 + from, page.y(step)), (700.0 + to, page.y(step)), 2.0);
        }
        assert_eq!(notes(&page, 650.0..750.0), [(-9, 4, StemDirection::Up)]);
    }

    #[test]
    fn heads_of_a_third_that_run_into_each_other() {
        // `below`: the ink goes on below the outer head. `short`: the stem ends this much above its middle.
        let steps = |below: bool, short: f32| {
            let mut page = Drawing::staff();
            page.head(700.0, 0, 1.0);
            page.head(700.0, -2, 1.0);
            let x = page.stem(700.0, -2, 1.0, page.y(8));
            if short == 0.0 {
                page.line((691.0, page.y(-1)), (709.0, page.y(-1)), 10.0);
            }
            if below {
                page.line((700.0, page.y(-2)), (700.0, page.y(-5)), 9.0);
            }
            let views = page.views();
            let known = Known::default();
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let stem = Stem {
                x: finder.staff.geometry.from_page(x, 300.0).0,
                top: finder.staff.step_y(8),
                bottom: finder.staff.step_y(-2) - short * finder.staff.spacing,
            };
            let mut heads = finder.chord(&stem, StemDirection::Up, &finder.normal);
            heads.sort_by_key(|h| h.step);
            heads.iter().map(|h| h.step).collect::<Vec<_>>()
        };
        assert_eq!(steps(false, 0.0), [-2, 0]);
        assert_eq!(steps(true, 0.0), [0]);
        assert_eq!(steps(false, 0.8), [-2, 0]);
        assert_eq!(steps(false, 1.0), [0]);
    }

    #[test]
    fn white_beside_a_beam_is_no_half_note() {
        // The next head stands so close that it looks like a second that fits badly.
        let mut page = Drawing::staff();
        page.head(700.0, -5, 1.0);
        let x = page.stem(700.0, -5, 1.0, page.y(4));
        page.head(x + 0.55 * SPACING + 6.0, -6, 1.0);
        page.hollow_head(x + 0.55 * SPACING, 4);
        let views = page.views();
        let known = Known::default();
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        let at = |x: f32, y: f32| finder.staff.geometry.from_page(x, y);
        let stem = Stem {
            x: at(x, 300.0).0,
            top: finder.staff.step_y(4),
            bottom: finder.staff.step_y(-5),
        };
        let heads = finder.heads_on(&stem);
        assert!(heads.iter().all(|h| h.stem == Some(StemDirection::Up)), "{heads:?}");
    }

    #[test]
    fn loops_of_a_soft_mark_are_no_small_half_notes() {
        let size = |length: f32| {
            let mut page = Drawing::staff();
            page.small_ring(700.0, page.y(5), CUE_SIZE);
            let x = 700.0 - 0.55 * CUE_SIZE * SPACING;
            page.line((x, page.y(5)), (x, page.y(5) + length * SPACING), 3.0);
            let views = page.views();
            let known = Known::default();
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let stem = Stem {
                x: finder.staff.geometry.from_page(x, 300.0).0,
                top: finder.staff.step_y(5),
                bottom: finder.staff.step_y(5) + length * SPACING,
            };
            finder.chord(&stem, StemDirection::Down, &finder.cue).len()
        };
        assert_eq!([size(2.0), size(2.6)], [0, 1]);
    }

    #[test]
    fn grace_note_above_its_slur_or_beside_a_barline() {
        let known = Known::default();
        let mut page = Drawing::staff();
        page.head(730.0, 1, 1.0);
        page.stem(730.0, 1, 1.0, page.y(-6));
        page.head(700.0, -1, 0.55);
        let top = page.y(-1) - 2.3 * SPACING;
        let x = page.stem(700.0, -1, 0.55, top);
        let flag = [(0.0, 0.0), (0.5, 0.8), (0.4, 1.6)].map(|(dx, dy)| (x + dx * SPACING, top + dy * SPACING));
        page.line(flag[0], flag[1], 4.0);
        page.line(flag[1], flag[2], 3.0);
        let below = page.y(-1) + 0.4 * SPACING;
        page.line((700.0 - 0.3 * SPACING, below), (735.0, below + 6.0), 2.0);
        let views = page.views();
        let heads = detect_heads(&views, &known);
        let tiny = |h: &&NoteHead| h.x < 715.0 && h.size < 1.0;
        let grace: Vec<&NoteHead> = heads.iter().filter(tiny).collect();
        assert!(grace.len() == 1 && grace[0].step == -1, "{grace:?}");
        // With the barline, its rim can look like a half note.
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        let stem = finder.staff.geometry.from_page(x, 300.0).0;
        let strokes = [Stem {
            x: stem,
            top: grace[0].tip.unwrap().1,
            bottom: finder.staff.step_y(-1),
        }];
        let found = |score: f32| {
            let mut found: Vec<NoteHead> = heads.iter().filter(|h| !tiny(h)).cloned().collect();
            found.push(NoteHead {
                score,
                size: 1.0,
                kind: vec![Candidate {
                    value: HeadKind::Hollow,
                    p: 1.0,
                }],
                ..grace[0].clone()
            });
            finder.tiny_graces(&strokes, &found).len()
        };
        // Half notes have no flags, so even a clear one is none.
        assert_eq!([0.7, 0.9].map(found), [1, 1]);
    }

    #[test]
    fn half_note_beside_a_stroke_is_no_grace_note() {
        for step in [-1, 0, 1, 2] {
            let mut page = Drawing::staff();
            page.head(740.0, 1, 1.0);
            page.stem(740.0, 1, 1.0, page.y(-6));
            page.hollow_head(700.0, step);
            let top = page.y(step) - 2.8 * SPACING;
            let x = page.stem(700.0, step, 1.0, top);
            // It looks like a flag.
            let ends = [(0.0, 0.0), (0.5, 0.8), (0.4, 1.6)].map(|(dx, dy)| (x + dx * SPACING, top + dy * SPACING));
            page.line(ends[0], ends[1], 4.0);
            page.line(ends[1], ends[2], 3.0);
            let heads = detect_heads(&page.views(), &Known::default());
            let near = heads.iter().filter(|h| (680.0..715.0).contains(&h.x));
            let found: Vec<_> = near.map(|h| (h.step, h.size, h.kind[0].value)).collect();
            assert_eq!(found, [(step, 1.0, HeadKind::Hollow)]);
        }
    }

    #[test]
    fn pair_of_tiny_grace_notes() {
        let found = |beam: bool| {
            let mut page = Drawing::staff();
            let mut top = Vec::new();
            for (x, step) in [(700.0, -1), (738.0, 1)] {
                page.head(x, step, 0.55);
                let end = page.y(step) - 2.4 * SPACING;
                top.push((page.stem(x, step, 0.55, end), end));
            }
            if beam {
                page.line(top[0], top[1], 5.0);
            }
            let heads = detect_heads(&page.views(), &Known::default());
            heads.iter().map(|h| (h.step, h.size < 1.0)).collect::<Vec<_>>()
        };
        assert_eq!(found(true), [(-1, true), (1, true)]);
        assert_eq!(found(false), []);
    }

    #[test]
    fn pair_of_tiny_grace_notes_below_another_stroke() {
        let mut page = Drawing::staff();
        let ends: Vec<(f32, f32)> = [(700.0, 1), (738.0, 2)]
            .map(|(x, step)| {
                page.head(x, step, 0.55);
                let end = page.y(step) - 2.2 * SPACING;
                (page.stem(x, step, 0.55, end), end)
            })
            .to_vec();
        page.line(ends[0], ends[1], 5.0);
        page.line(ends[0], (ends[0].0, ends[0].1 - 0.9 * SPACING), 2.0);
        let heads = detect_heads(&page.views(), &Known::default());
        let found: Vec<(i32, bool)> = heads.iter().map(|h| (h.step, h.size < 1.0)).collect();
        assert_eq!(found, [(1, true), (2, true)]);
    }

    #[test]
    fn sharp_on_the_start_of_a_beam_is_no_note() {
        let mut page = Drawing::staff();
        let y = page.y(0);
        page.sign(AccidentalKind::Sharp, 700.0, 5, 1.0);
        page.line((685.0, y), (760.0, y - 14.0), 11.0);
        page.line((694.0, page.y(5)), (694.0, y), 2.0);
        let views = page.views();
        let known = Known {
            accidentals: crate::accidentals::detect_accidentals(&views, &[], false),
            ..Known::default()
        };
        assert_eq!(known.accidentals.len(), 1);
        assert_eq!(detect_heads(&views, &known).len(), 0);
    }

    #[test]
    fn half_note_with_a_short_stem_beside_a_black_one() {
        let mut page = Drawing::staff();
        page.head(700.0, 2, 1.0);
        page.stem(700.0, 2, 1.0, page.y(2) - 4.0 * SPACING);
        let x = 700.0 + 1.4 * SPACING;
        page.hollow_head(x, 2);
        page.stem(x, 2, 1.0, page.y(2) - 1.8 * SPACING);
        let heads = detect_heads(&page.views(), &Known::default());
        let half = |h: &&NoteHead| h.kind[0].value == HeadKind::Hollow && h.stem == Some(StemDirection::Up);
        assert_eq!(heads.iter().filter(half).map(|h| h.step).collect::<Vec<_>>(), [2]);
        assert_eq!(heads.len(), 2);
    }

    #[test]
    fn half_notes_right_behind_a_sharp() {
        // Strokes of a sharp whose bars touch the stem
        let found = |sharp: bool| {
            let mut page = Drawing::staff();
            for step in [-3, -1] {
                page.hollow_head(700.0, step);
            }
            let x = 700.0 - 0.6 * SPACING;
            page.line((x, page.y(-1)), (x, page.y(-9)), 2.5);
            if sharp {
                for d in [0.55, 1.0] {
                    page.line((x - d * SPACING, page.y(2)), (x - d * SPACING, page.y(-6)), 2.5);
                }
                for step in [0, -2, -4] {
                    page.line((x - 1.2 * SPACING, page.y(step) + 2.0), (x, page.y(step) - 2.0), 11.0);
                }
            }
            let heads = detect_heads(&page.views(), &Known::default());
            let mut steps: Vec<i32> = heads.iter().filter(|h| h.x > x).map(|h| h.step).collect();
            steps.sort();
            steps
        };
        assert_eq!(found(false), [-3, -1]);
        assert_eq!(found(true), [-3, -1]);
    }

    #[test]
    fn heads_of_two_voices_above_each_other_are_no_second() {
        let mut page = Drawing::staff();
        for (step, end) in [(3, 10), (1, -6)] {
            page.head(700.0, step, 1.0);
            page.stem(700.0, step, 1.0, page.y(end));
        }
        let (views, known) = (page.views(), Known::default());
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        // Steps of both heads if these were matched with these scores before
        let read = |matched: [(i32, f32); 2]| {
            let strokes = finder.strokes();
            let mut chords: Vec<Chord> = Vec::new();
            for (stem, direction) in strokes.iter().zip([StemDirection::Down, StemDirection::Up]) {
                let mut heads = finder.heads_on(stem);
                heads.truncate(1);
                heads[0].stem = Some(direction);
                (heads[0].step, heads[0].score) = matched[(direction == StemDirection::Down) as usize];
                chords.push((*stem, heads));
            }
            assert_eq!(chords.len(), 2);
            finder.thirds_not_seconds(&mut chords);
            [chords[1].1[0].step, chords[0].1[0].step]
        };
        assert_eq!(read([(3, 0.95), (1, 0.95)]), [3, 1]);
        assert_eq!(read([(3, 0.95), (2, 0.85)]), [3, 1]);
        assert_eq!(read([(2, 0.85), (1, 0.95)]), [3, 1]);
        // There is no head at step 0.
        assert_eq!(read([(2, 0.95), (1, 0.85)]), [2, 1]);
    }

    #[test]
    fn stem_of_the_lower_voice_begins_at_its_highest_head() {
        // The stems of both voices begin at these steps. Before, the upper one had two heads, and the lower one the last.
        // The edge of the second head prolongs the upper stem.
        let divided = |ends: [i32; 2], halves: bool| {
            let mut page = Drawing::staff();
            for step in [-1, -3] {
                match halves {
                    true => page.hollow_head(700.0, step),
                    false => page.head(700.0, step, 1.0),
                }
            }
            page.head(700.0, -6, 1.0);
            let sides = [(711.0, ends[0], 7), (689.0, ends[1], -13)];
            for (x, near, far) in sides {
                page.line((x, page.y(near)), (x, page.y(far)), 3.0);
            }
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let x = |x: f32| finder.staff.geometry.from_page(x, page.y(0)).0;
            let y = |step: i32| views[0].step_y(step);
            let head = |step: i32, direction: StemDirection| {
                let hit = Hit {
                    step,
                    x: x(700.0),
                    y: y(step),
                    score: 0.9,
                };
                finder.note(&hit, &finder.normal, Some(direction))
            };
            let up = Stem {
                x: x(711.0),
                top: y(7),
                bottom: y(-3),
            };
            let down = Stem {
                x: x(689.0),
                top: y(ends[1]),
                bottom: y(-13),
            };
            let mut chords = [
                (down, vec![head(-6, StemDirection::Down)]),
                (up, [-1, -3].map(|step| head(step, StemDirection::Up)).to_vec()),
            ];
            finder.divide_voices(&mut chords);
            chords.map(|c| c.1.iter().map(|h| h.step).collect::<Vec<_>>())
        };
        assert_eq!(divided([-1, -3], false), [vec![-3, -6], vec![-1]]);
        assert_eq!(divided([-3, -6], false), [vec![-6], vec![-1, -3]]);
        // The edge of the lower one of two half notes
        assert_eq!(divided([-1, -3], true), [vec![-6], vec![-1, -3]]);
    }

    #[test]
    fn beam_at_a_stem_is_no_head() {
        // Is there a head at the lower end of this stem?
        let read = |draw: &dyn Fn(&mut Drawing) -> f32| {
            let mut page = Drawing::staff();
            let x = draw(&mut page);
            page.line((x, page.y(-1)), (x, page.y(6)), 3.0);
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let strokes = finder.strokes();
            assert_eq!(strokes.len(), 1);
            finder.is_black_head_at(&strokes[0])
        };
        assert!(read(&|page| {
            page.head(700.0, -1, 1.0);
            700.0 + 0.55 * SPACING
        }));
        assert!(!read(&|page| {
            let y = page.y(-1);
            for d in [0.0, -0.8 * SPACING] {
                page.line((640.0, y + d + 0.6 * SPACING), (700.0, y + d), 0.5 * SPACING);
            }
            700.0
        }));
    }

    #[test]
    fn single_head_of_two_voices_has_one_size() {
        // `gap`: between the head and the stroke above it, as under a digit
        let size = |head: f32, gap: f32| {
            let mut page = Drawing::staff();
            page.head(700.0, 1, head);
            page.stem(700.0, 1, head, page.y(-7));
            let x = 700.0 + 0.55 * head * SPACING;
            page.line((x, page.y(1) - gap * SPACING), (x, page.y(8)), 3.0);
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let strokes = finder.strokes();
            let [down, up] = strokes.as_slice() else {
                panic!("{} strokes", strokes.len());
            };
            let mut head = finder.heads_on(down).remove(0);
            (head.stem, head.size, head.score) = (Some(StemDirection::Down), 1.0, 1.0);
            let small = NoteHead {
                stem: Some(StemDirection::Up),
                size: CUE_SIZE,
                ..head.clone()
            };
            let mut chords: Vec<Chord> = vec![(*down, vec![head]), (*up, vec![small])];
            finder.single_heads_agree_on_size(&mut chords);
            assert_eq!(chords[0].1[0].size, 1.0);
            chords[1].1[0].size
        };
        assert_eq!(size(1.0, 0.0), 1.0);
        assert_eq!(size(1.0, 0.9), CUE_SIZE);
        // It is really small.
        assert_eq!(size(CUE_SIZE, 0.0), CUE_SIZE);
    }

    #[test]
    fn stroke_at_the_wrong_side_of_a_whole_note() {
        let is_whole = |side: f32, up: f32, length: f32, thick: f32| {
            let mut page = Drawing::staff();
            // Its rim is thicker than usual.
            for x in [700.0 - thick, 700.0 + thick] {
                page.open_whole(x, 1);
            }
            for y in [-9.0, 9.0].map(|d| page.y(1) + d) {
                page.line((691.0, y), (709.0, y), 2.0);
            }
            let x = 700.0 + side * 0.55 * SPACING;
            page.line(
                (x, page.y(1) + 0.3 * up * SPACING),
                (x, page.y(1) - length * up * SPACING),
                3.0,
            );
            let heads = detect_heads(&page.views(), &Known::default());
            heads.iter().any(|h| h.step == 1 && h.stem.is_none())
        };
        assert!(is_whole(-1.0, 1.0, 3.5, 1.5) && is_whole(1.0, -1.0, 3.5, 1.5));
        assert!(!is_whole(1.0, 1.0, 3.5, 1.5) && !is_whole(-1.0, -1.0, 3.5, 1.5));
        // A flat
        assert!(!is_whole(-1.0, 1.0, 2.2, 1.5));
        // The little white between a stem and its beam
        assert!(!is_whole(-1.0, 1.0, 3.5, 4.0));
    }

    #[test]
    fn whole_note_beside_a_black_head_of_two_voices() {
        // In the second case, the black head and the whole note touch each other.
        for (step, apart) in [(-2, 1.6), (-2, 1.4), (-3, 1.6), (1, 1.6)] {
            let mut page = Drawing::staff();
            page.head(700.0, step, 1.0);
            for end in [step + 7, step - 8] {
                page.stem(700.0, step, 1.0, page.y(end));
            }
            let x = 700.0 + apart * SPACING;
            page.open_whole(x, step);
            for y in [-9.0, 9.0].map(|d| page.y(step) + d) {
                page.line((x - 9.0, y), (x + 9.0, y), 2.0);
            }
            let heads = detect_heads(&page.views(), &Known::default());
            let of = |stem: Option<StemDirection>| -> Vec<(i32, HeadKind)> {
                let own = heads.iter().filter(|h| h.stem == stem);
                own.map(|h| (h.step, h.kind[0].value)).collect()
            };
            assert_eq!(of(None), [(step, HeadKind::Whole)]);
            for direction in [StemDirection::Up, StemDirection::Down] {
                assert_eq!(of(Some(direction)), [(step, HeadKind::Filled)]);
            }
        }
    }

    #[test]
    fn whole_notes_beside_the_stem_of_another_voice() {
        let mut page = Drawing::staff();
        page.head(700.0, 1, 1.0);
        let x = page.stem(700.0, 1, 1.0, page.y(1) + 2.8 * SPACING);
        let mut whole = |x: f32, step: i32| {
            page.open_whole(x, step);
            for y in [-9.0, 9.0].map(|d| page.y(step) + d) {
                page.line((x - 9.0, y), (x + 9.0, y), 2.0);
            }
        };
        whole(x + 1.0 * SPACING, -2);
        // Its ledger lines are hardly longer than the note.
        whole(700.0, -9);
        for step in [-6, -8] {
            page.line((681.0, page.y(step)), (719.0, page.y(step)), 2.0);
        }
        let wholes = |page: &Drawing| -> Vec<i32> {
            let heads = detect_heads(&page.views(), &Known::default());
            heads.iter().filter(|h| h.stem.is_none()).map(|h| h.step).collect()
        };
        assert_eq!(wholes(&page), [-9, -2]);
        // The lower side of a frame
        page.line((660.0, page.y(-6)), (740.0, page.y(-6)), 2.0);
        assert_eq!(wholes(&page), [-2]);
    }

    #[test]
    fn chord_a_little_below_its_steps() {
        let mut page = Drawing::staff();
        for (step, shift) in [(-8, 0.1), (-4, 0.19)] {
            page.blot(700.0, page.y(step) + shift * SPACING);
        }
        for step in [-6, -8] {
            page.line((683.0, page.y(step)), (717.0, page.y(step)), 2.0);
        }
        page.stem(700.0, -4, 1.0, page.y(-14));
        let down = StemDirection::Down;
        assert_eq!(notes(&page, 650.0..750.0), [(-8, 4, down), (-4, 4, down)]);
    }

    #[test]
    fn ledger_line_without_a_clear_head() {
        let found = |top: f32, covered: Option<f32>| {
            let mut page = Drawing::staff();
            for step in [3, 5] {
                page.hollow_head(700.0, step);
            }
            page.ring(700.0, page.y(6) - top * SPACING);
            page.line((683.0, page.y(6)), (717.0, page.y(6)), 2.0);
            if let Some(width) = covered {
                // The bar of a sharp or some handwriting
                page.line((666.0, page.y(6) + 4.0), (684.0, page.y(6) - 4.0), width);
            }
            page.stem(700.0, 3, 1.0, page.y(14));
            let mut steps: Vec<i32> = notes(&page, 650.0..750.0).iter().map(|n| n.0).collect();
            steps.sort();
            steps
        };
        // The head above the line is a little too high.
        assert_eq!(found(0.75, None), [3, 5, 7]);
        assert_eq!(found(0.5, None), [3, 5, 7]);
        // One end of the line is covered.
        for (top, width) in [(0.4, 9.0), (0.7, 13.0), (0.8, 5.0)] {
            assert_eq!(found(top, Some(width)), [3, 5, 7]);
        }
    }

    #[test]
    fn dots_beside_a_half_note_are_no_second() {
        let is_dot = |draw: &dyn Fn(&mut Drawing)| {
            let mut page = Drawing::staff();
            page.hollow_head(700.0, -2);
            page.stem(700.0, -2, 1.0, page.y(5));
            draw(&mut page);
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let stem = finder.staff.geometry.from_page(711.0, page.y(-1)).0;
            let hit = Hit {
                step: -1,
                x: stem + 0.55 * finder.s,
                y: views[0].step_y(-1),
                score: 0.85,
            };
            finder.is_dot_of_half(&NoteHead {
                tip: Some((stem, views[0].step_y(5))),
                ..finder.note(&hit, &finder.normal, Some(StemDirection::Up))
            })
        };
        assert!(!is_dot(&|page| page.hollow_head(722.0, -1)));
        assert!(is_dot(&|page| {
            let y = page.y(-1);
            page.line((730.0, y), (730.0, y), 7.0);
            page.line((742.0, y), (742.0, y), 7.0);
        }));
    }

    #[test]
    fn second_at_the_top_of_a_chord() {
        let mut page = Drawing::staff();
        for step in [-3, -1, 1] {
            page.head(700.0, step, 1.0);
        }
        let x = page.stem(700.0, -3, 1.0, page.y(9));
        page.head(x + 0.6 * SPACING, 2, 1.0);
        let up = StemDirection::Up;
        assert_eq!(
            notes(&page, 650.0..750.0),
            [(1, 4, up), (-1, 4, up), (-3, 4, up), (2, 4, up)]
        );
    }

    /// Triplets in a narrow measure
    #[test]
    fn head_at_the_stem_before_it_is_no_second() {
        let page = Drawing::staff();
        let (views, known) = (page.views(), Known::default());
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        let s = finder.s;
        let steps = |dx: f32, top: f32| {
            let note = |x: f32, step: i32| {
                let hit = Hit {
                    step,
                    x,
                    y: views[0].step_y(step),
                    score: 0.8,
                };
                finder.note(&hit, &finder.normal, Some(StemDirection::Up))
            };
            let stem = |x: f32, top: f32| Stem { x, top, bottom: 100.0 };
            let x = 300.0;
            let next = x + dx * s;
            let mut chords: Vec<Chord> = vec![
                (stem(x, 40.0), vec![note(x - 0.55 * s, 4), note(x + 0.6 * s, 5)]),
                (stem(next, 40.0 + top * s), vec![note(next - 0.55 * s, 5)]),
            ];
            without_heads_of_next_stem(&mut chords, s);
            chords[0].1.iter().map(|h| h.step).collect::<Vec<_>>()
        };
        assert_eq!(steps(1.5, 0.1), [4]);
        // A chord with a second, and a note behind it
        assert_eq!(steps(2.2, 0.1), [4, 5]);
        // The end of another voice's stem
        assert_eq!(steps(1.5, 1.5), [4, 5]);
    }

    #[test]
    fn half_note_right_below_a_black_head() {
        let found = |hollow: bool| {
            let mut page = Drawing::staff();
            page.head(700.0, 5, 1.0);
            page.stem(700.0, 5, 1.0, page.y(14));
            if hollow {
                page.hollow_head(700.0, 3);
            }
            page.line((689.0, page.y(5)), (689.0, page.y(-5)), 3.0);
            let heads = detect_heads(&page.views(), &Known::default());
            let mut found: Vec<_> = heads
                .iter()
                .map(|h| (h.step, h.kind[0].value, h.stem.unwrap()))
                .collect();
            found.sort_by_key(|h| -h.0);
            found
        };
        let black = (5, HeadKind::Filled, StemDirection::Up);
        assert_eq!(found(true), [black, (3, HeadKind::Hollow, StemDirection::Down)]);
        assert_eq!(found(false).len(), 2);
        assert!(found(false).iter().all(|h| h.0 == 5 && h.1 == HeadKind::Filled));
    }

    /// The pale head of a second on the other side of the stem, and the bowl of a pale flat at the same place
    #[test]
    fn dull_second_is_no_flat() {
        let found = |flat: bool| {
            let mut page = Drawing::staff();
            page.head(700.0, 0, 1.0);
            let x = page.stem(700.0, 0, 1.0, page.y(-7));
            page.hollow_head(x - 0.6 * SPACING, -1);
            page.small_blot(x - 0.6 * SPACING, page.y(-1), 0.53);
            if flat {
                let left = x - 1.1 * SPACING;
                page.line((left, page.y(-1)), (left, page.y(3)), 3.0);
            }
            let found = notes(&page, 650.0..750.0);
            found.iter().map(|n| n.0).collect::<Vec<i32>>()
        };
        assert_eq!((found(false), found(true)), (vec![-1, 0], vec![0]));
    }

    /// Two voices side by side, whose stems form one stroke, and the half note is the clearer one.
    #[test]
    fn black_head_left_of_a_half_note() {
        let mut page = Drawing::staff();
        page.small_blot(700.0 - 0.85 * SPACING, page.y(2), 0.87);
        page.hollow_head(700.0 + 0.55 * SPACING, 2);
        page.line((700.0, page.y(7)), (700.0, page.y(-7)), 3.0);
        let (up, down) = (StemDirection::Up, StemDirection::Down);
        assert_eq!(notes(&page, 650.0..750.0), [(2, 4, up), (2, 2, down)]);
    }

    /// The stem of the upper voice goes on to a head that belongs to the second of the lower one.
    #[test]
    fn head_of_a_second_belongs_to_one_voice() {
        let mut page = Drawing::staff();
        page.head(700.0, 1, 1.0);
        page.head(700.0, -3, 1.0);
        page.stem(700.0, -3, 1.0, page.y(8));
        let x = page.stem(700.0, -3, 1.0, page.y(-10));
        page.head(x - 0.6 * SPACING, -4, 1.0);
        let (up, down) = (StemDirection::Up, StemDirection::Down);
        assert_eq!(notes(&page, 650.0..750.0), [(-4, 4, down), (1, 4, up), (-3, 4, down)]);
    }

    #[test]
    fn second_between_two_voices_with_close_stems() {
        let (up, down) = (StemDirection::Up, StemDirection::Down);
        let divided = |stroke: bool| {
            let mut page = Drawing::staff();
            if stroke {
                page.line((700.0, page.y(4)), (700.0, page.y(-3)), 2.0);
            }
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let x = finder.staff.geometry.from_page(700.0, page.y(0)).0;
            let tip = x + 3.0;
            let head = |step: i32, x: f32| NoteHead {
                tip: Some((tip, views[0].step_y(12))),
                ..finder.note(
                    &Hit {
                        step,
                        x,
                        y: views[0].step_y(step),
                        score: 1.0,
                    },
                    &finder.normal,
                    Some(up),
                )
            };
            let mut heads = [head(5, x - 8.0), head(4, x + 14.0)];
            let stem = Stem {
                x,
                top: views[0].step_y(5),
                bottom: views[0].step_y(-3),
            };
            finder.divide_seconds(&[stem], &mut heads);
            heads.map(|h| h.stem.unwrap())
        };
        assert_eq!(divided(true), [up, down]);
        // The side of a chord further down is no stem.
        assert_eq!(divided(false), [up, up]);
    }

    #[test]
    fn blurred_black_head_beside_a_clear_half_note() {
        let steps = |clear: bool| {
            let mut page = Drawing::staff();
            page.line((700.0, page.y(8)), (700.0, page.y(-9)), 3.0);
            page.small_blot(689.0, page.y(0), 0.8);
            // Rims of wide heads, of which the upper one is worn
            let halves = [(-1, 90), (-5, if clear { 120 } else { 0 })];
            for (step, k) in halves.iter().flat_map(|&(step, n)| (0..n).map(move |k| (step, k))) {
                let (sin, cos) = (3.0 * k as f32).to_radians().sin_cos();
                let (u, v) = (0.79 * SPACING * cos, 0.4 * SPACING * sin);
                let (sin, cos) = 14f32.to_radians().sin_cos();
                let at = (715.5 + u * cos + v * sin, page.y(step) - u * sin + v * cos);
                page.line(at, at, 3.0);
            }
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let stem = Stem {
                x: finder.staff.geometry.from_page(700.0, page.y(0)).0,
                top: views[0].step_y(8),
                bottom: views[0].step_y(-9),
            };
            let heads = finder.black_and_hollow(&stem);
            heads.iter().map(|h| h.step).collect::<Vec<_>>()
        };
        assert_eq!(steps(true), [0, -5, -1]);
        assert_eq!(steps(false), []);
    }

    #[test]
    fn lower_heads_of_a_chord_on_a_long_stem_are_no_flags() {
        let flags = |stem: bool, curl: bool| {
            let mut page = Drawing::staff();
            page.line((700.0, page.y(5)), (700.0, page.y(if stem { -9 } else { -3 })), 3.0);
            if curl {
                page.line((708.0, page.y(-5)), (712.0, page.y(-5)), 24.0);
            }
            for step in [5, 3, 0, -2] {
                page.small_blot(711.0, page.y(step), 1.0);
            }
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let x = finder.staff.geometry.from_page(700.0, page.y(0)).0;
            let head = |(step, score): (i32, f32)| {
                let y = views[0].step_y(step);
                let hit = Hit {
                    step,
                    x: x + 11.0,
                    y,
                    score,
                };
                NoteHead {
                    tip: Some((x, views[0].step_y(-9))),
                    ..finder.note(&hit, &finder.normal, Some(StemDirection::Down))
                }
            };
            let heads = [(5, 0.97), (3, 0.96), (0, 0.84), (-2, 0.85)].map(head);
            [0, 2, 3].map(|k| finder.is_flag_in_chord(&heads[k], &heads))
        };
        assert_eq!(flags(false, false), [false, true, true]);
        assert_eq!(flags(true, false), [false; 3]);
        // A flag below them
        assert_eq!(flags(true, true), [false, true, true]);
    }

    /// Part of an oval that rises with this tilt, hollow or black
    fn rim(page: &mut Drawing, (x, step): (f32, i32), (a, b): (f32, f32), tilt: f32, black: bool, part: f32) {
        let y = page.y(step);
        for k in 0..(120.0 * part) as i32 {
            let (sin, cos) = (3.0 * k as f32).to_radians().sin_cos();
            let (u, v) = (a * SPACING * cos, b * SPACING * sin);
            let (sin, cos) = tilt.to_radians().sin_cos();
            let at = (x + u * cos + v * sin, y - u * sin + v * cos);
            page.line(if black { (x, y) } else { at }, at, 3.0);
        }
    }

    #[test]
    fn mirrored_second_at_the_other_side_of_the_stem() {
        let steps = |black: bool, part: f32| {
            let mut page = Drawing::staff();
            page.line((700.0, page.y(8)), (700.0, page.y(-1)), 3.0);
            let (shape, dx) = if black {
                ((0.55, 0.39), 11.0)
            } else {
                ((0.8, 0.4), 16.0)
            };
            rim(&mut page, (700.0 - dx, -1), shape, 16.0, black, 1.0);
            rim(&mut page, (700.0 + dx, 0), shape, -22.0, black, part);
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let x = views[0].geometry.from_page(700.0, page.y(0)).0;
            let t = if black { &finder.normal } else { &finder.wide };
            let hit = finder.match_step(t, -1, x - dx, true);
            let first = NoteHead {
                tip: Some((x, views[0].step_y(8))),
                ..finder.note(&hit, t, Some(StemDirection::Up))
            };
            let mut found = vec![first];
            finder.complete_chords(&mut found);
            found.iter().map(|h| h.step).collect::<Vec<_>>()
        };
        for black in [true, false] {
            assert_eq!(steps(black, 1.0), [-1, 0], "{black}");
        }
        // Paper that is open at one side
        assert_eq!(steps(false, 0.85), [-1]);
    }

    #[test]
    fn middle_one_of_three_steep_half_notes() {
        let steps = |middle: bool| {
            let mut page = Drawing::staff();
            page.line((700.0, page.y(8)), (700.0, page.y(-5)), 3.0);
            for step in [-5, -3, 0].into_iter().filter(|&step| middle || step != -3) {
                rim(&mut page, (688.0, step), (0.66, 0.36), 32.0, false, 1.0);
            }
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let x = views[0].geometry.from_page(700.0, page.y(0)).0;
            let stem = Stem {
                x,
                top: views[0].step_y(8),
                bottom: views[0].step_y(-5),
            };
            let hit = finder.match_step(&finder.steep, 0, x - 12.0, true);
            let upper = NoteHead {
                tip: Some((x, stem.top)),
                ..finder.note(&hit, &finder.steep, Some(StemDirection::Up))
            };
            let mut best = (1.0, vec![upper]);
            finder.steep_instead(&stem, &mut best);
            let mut steps: Vec<i32> = best.1.iter().map(|h| h.step).collect();
            steps.sort();
            steps
        };
        assert_eq!(steps(true), [-5, -3, 0]);
        assert_eq!(steps(false), [-5, 0]);
    }

    #[test]
    fn small_head_between_two_others_without_its_stem() {
        let found = |middle: bool, beam: bool| {
            let mut page = Drawing::staff();
            for (x, step) in [(600.0, 1), (660.0, 3)] {
                page.small_blot(x, page.y(step), 0.64);
                page.stem(x, step, 0.64, page.y(8));
            }
            if beam {
                page.line((606.0, page.y(8)), (668.0, page.y(8)), 6.0);
            }
            if middle {
                page.small_blot(630.0, page.y(2), 0.64);
            }
            let known = Known {
                old: true,
                ..Known::default()
            };
            let views = page.views();
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let t = Template::new(HEAD, 0.64, 22.0, finder.s * views[0].head_size);
            let small = [(600.0, 1), (660.0, 3)].map(|(x, step)| {
                let x = views[0].geometry.from_page(x, page.y(0)).0;
                let hit = finder.match_step(&t, step, x, true);
                NoteHead {
                    tip: Some((x + 7.0, views[0].step_y(8))),
                    ..finder.note(&hit, &t, Some(StemDirection::Up))
                }
            });
            let heads = finder.small_between_others(&small);
            heads.iter().map(|h| h.step).collect::<Vec<_>>()
        };
        assert_eq!(found(true, true), [2]);
        assert!(found(false, true).is_empty() && found(true, false).is_empty());
    }

    #[test]
    fn head_that_was_moved_to_the_paper_at_its_flag() {
        let mut page = Drawing::staff();
        page.blot(700.0, page.y(-2));
        let (views, known) = (page.views(), Known::default());
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        let x = views[0].geometry.from_page(700.0, page.y(0)).0;
        for step in [-3, -2] {
            let black = NoteHead {
                kind: vec![Candidate {
                    value: HeadKind::Filled,
                    p: 1.0,
                }],
                ..head_at(&finder, step, x, 0.8, StemDirection::Down, views[0].step_y(-9))
            };
            let mut found = [black];
            finder.leave_paper_at_flags(&mut found);
            assert_eq!(found[0].step, -2);
            assert!((found[0].y - views[0].step_y(-2)).abs() < 3.0);
        }
    }

    #[test]
    fn head_before_the_last_ledger_line() {
        let steps = |second: bool| {
            let mut page = Drawing::staff();
            for step in [-10, -8].into_iter().filter(|&step| second || step == -10) {
                page.head(700.0, step, 1.0);
            }
            page.stem(700.0, -10, 1.0, page.y(0));
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let x = views[0].geometry.from_page(700.0, page.y(0)).0;
            let tip = Some((x + 11.0, views[0].step_y(0)));
            let hit = finder.match_step(&finder.normal, -10, x, true);
            let last = NoteHead {
                tip,
                ..finder.note(&hit, &finder.normal, Some(StemDirection::Up))
            };
            let third = finder.third_before_last_line(&last, std::slice::from_ref(&last));
            third.map(|h| (h.step, h.tip == tip))
        };
        assert_eq!((steps(true), steps(false)), (Some((-8, true)), None));
    }

    #[test]
    fn stem_beside_the_pale_ledger_line_of_a_head() {
        let fits = |gray: u8| {
            let mut page = Drawing::staff();
            page.line((683.0, page.y(-6)), (717.0, page.y(-6)), 2.0);
            page.pale(gray, |page| page.line((679.0, page.y(-8)), (721.0, page.y(-8)), 2.0));
            page.blot(700.0, page.y(-8));
            page.stem(700.0, -8, 1.0, page.y(-15));
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let x = views[0].geometry.from_page(700.0, page.y(0)).0;
            let hit = finder.match_step(&finder.normal, -8, x, false);
            finder.has_ledgers(&hit, &finder.normal)
        };
        assert!(fits(155) && !fits(255));
    }

    #[test]
    fn poor_flat_at_the_flag_of_a_clear_head() {
        let left = |score: f32, end: i32| {
            let mut page = Drawing::staff();
            page.head(700.0, -2, 1.0);
            let x = page.stem(700.0, -2, 1.0, page.y(end));
            page.line((x, page.y(4)), (x + 12.0, page.y(1)), 5.0);
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let y = |step: i32| views[0].step_y(step);
            let x = views[0].geometry.from_page(700.0, page.y(0)).0;
            let heads = [
                head_at(&finder, -2, x, 0.95, StemDirection::Up, y(5)),
                head_at(&finder, -2, x, 0.9, StemDirection::Down, y(-9)),
            ];
            let heads = heads.map(|h| NoteHead {
                tip: h.tip.map(|t| {
                    (
                        if h.stem == Some(StemDirection::Up) {
                            x + 11.0
                        } else {
                            x - 11.0
                        },
                        t.1,
                    )
                }),
                ..h
            });
            let flat = Accidental {
                kind: AccidentalKind::Flat,
                view: [x + 5.0, y(5), x + 20.0, y(1)],
                ..sharp((x + 12.0, 0.0), score)
            };
            let mut heads = heads.to_vec();
            without_sign_stems(&mut heads, &[flat], &views);
            heads.len()
        };
        assert_eq!([left(0.3, 5), left(0.5, 5), left(0.3, 0)], [2, 1, 1]);
    }

    #[test]
    fn end_of_a_lower_flag_is_no_second_head() {
        let is_flag = |step: i32| {
            let mut page = Drawing::staff();
            for step in [0, step] {
                page.small_blot(700.0, page.y(step), 1.0);
            }
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let x = views[0].geometry.from_page(700.0, page.y(0)).0;
            let head = |step, score| head_at(&finder, step, x, score, StemDirection::Down, views[0].step_y(-9));
            let heads = [head(0, 0.95), head(step, 0.84)];
            [0, 1].map(|k| finder.is_flag_in_chord(&heads[k], &heads))
        };
        assert_eq!(is_flag(-3), [false, true]);
        // Too far from the head
        assert_eq!(is_flag(-5), [false; 2]);
    }

    /// Two voices whose rims merge look like a black head between them.
    #[test]
    fn touching_half_notes_of_two_voices() {
        let mut page = Drawing::staff();
        for step in [0, 2] {
            page.hollow_head(700.0, step);
        }
        page.small_blot(700.0, page.y(1), 0.7);
        page.stem(700.0, 2, 1.0, page.y(9));
        page.stem(700.0, 0, 1.0, page.y(-7));
        let views = page.views();
        let mut found = detect_heads(&views, &Known::default());
        found.sort_by_key(|h| h.step);
        let print = |h: &NoteHead| (h.step, h.kind[0].value, h.stem);
        let (up, down) = (Some(StemDirection::Up), Some(StemDirection::Down));
        let halves = [(0, HeadKind::Hollow, down), (2, HeadKind::Hollow, up)];
        assert_eq!(found.iter().map(print).collect::<Vec<_>>(), halves);
        // Their holes are smaller, which is no sign of a black head as long as one of them is clear.
        let mut page = Drawing::staff();
        for step in [0, 2] {
            page.hollow_head(700.0, step);
        }
        page.small_blot(700.0, page.y(0), 0.42);
        let view = &page.views()[0];
        assert!(is_open(&found[1], &[], view) && !is_open(&found[0], &[], view));
        assert!(is_open(&found[0], &found, view));
    }

    #[test]
    fn black_head_right_above_half_notes() {
        for (shift, count, sharps) in [(0.0, 2, false), (0.0, 3, true), (0.03, 3, false), (0.06, 2, true)] {
            let mut page = Drawing::staff();
            page.head(400.0, 2, 1.0);
            page.stem(400.0, 2, 1.0, page.y(9));
            let x = 400.0 + shift * SPACING;
            let steps: Vec<i32> = (0..count).map(|k| -2 * k).collect();
            for &step in &steps {
                page.hollow_head(x, step);
            }
            // The edges of the half notes make both stems longer.
            let (left, right, last) = (x - 0.55 * SPACING, 400.0 + 0.55 * SPACING, steps[steps.len() - 1]);
            page.line((left, page.y(0)), (left, page.y(last - 7)), 3.0);
            page.line((right, page.y(2)), (right, page.y(last)), 2.0);
            if sharps {
                page.sign(AccidentalKind::Sharp, 400.0 - 1.3 * SPACING, 0, 1.0);
                page.sign(AccidentalKind::Sharp, 400.0 - 2.2 * SPACING, -2, 1.0);
            }
            let views = page.views();
            let known = Known {
                accidentals: crate::accidentals::detect_accidentals(&views, &[], false),
                ..Known::default()
            };
            let mut heads = detect_heads(&views, &known);
            heads.retain(|h| (390.0..410.0).contains(&h.x));
            heads.sort_by_key(|h| -h.step);
            let found: Vec<_> = heads.iter().map(|h| (h.step, h.kind[0].value, h.stem)).collect();
            let halves = steps.iter().map(|&k| (k, HeadKind::Hollow, Some(StemDirection::Down)));
            let expected: Vec<_> = std::iter::once((2, HeadKind::Filled, Some(StemDirection::Up)))
                .chain(halves)
                .collect();
            assert_eq!(found, expected);
            assert!(heads.iter().all(|h| h.tip.is_some()));
        }
    }

    #[test]
    fn stem_right_behind_the_strokes_of_a_sign() {
        for (kind, apart, sign, hollow) in [
            (AccidentalKind::Natural, 0.5, -5, true),
            (AccidentalKind::Natural, 0.4, -6, false),
            (AccidentalKind::Sharp, 0.4, -6, true),
        ] {
            let mut page = Drawing::staff();
            if hollow {
                page.hollow_head(400.0, -5);
            } else {
                page.head(400.0, -5, 1.0);
            }
            // About as long as the strokes
            let (stem, end) = (400.0 - 0.55 * SPACING, if hollow { -9 } else { -10 });
            page.line((stem, page.y(-5)), (stem, page.y(end)), 3.0);
            page.sign(kind, stem - (0.33 + apart) * SPACING, sign, 1.0);
            let found = detect_heads(&page.views(), &Known::default());
            let found: Vec<_> = found.iter().map(|h| (h.step, h.kind[0].value, h.stem)).collect();
            let value = if hollow { HeadKind::Hollow } else { HeadKind::Filled };
            assert_eq!(found, [(-5, value, Some(StemDirection::Down))]);
        }
    }

    #[test]
    fn stacked_half_notes_are_no_sharp() {
        let found = |steps: &[i32], score: f32| {
            let mut page = Drawing::staff();
            for &step in steps {
                page.hollow_head(700.0, step);
            }
            page.sign(AccidentalKind::Sharp, 700.0, 5, 1.0);
            let mut sign = crate::accidentals::detect_accidentals(&page.views(), &[], false);
            assert_eq!(sign.len(), 1);
            sign[0].score = score;
            let mut page = Drawing::staff();
            for &step in steps {
                page.hollow_head(700.0, step);
            }
            page.stem(700.0, steps[0], 1.0, page.y(14));
            let known = Known {
                accidentals: sign,
                ..Known::default()
            };
            detect_heads(&page.views(), &known).len()
        };
        assert_eq!(found(&[3, 5, 7], 0.32), 3);
        // A clear sign, and too few heads
        assert!(found(&[3, 5, 7], 0.7) < 3);
        assert_eq!(found(&[5], 0.32), 0);
    }

    #[test]
    fn ragged_head_between_two_others() {
        let known = Known::default();
        let chord = |middle: bool| {
            let mut page = Drawing::staff();
            for step in [-5, -1] {
                page.head(700.0, step, 1.0);
            }
            if middle {
                page.head(700.0, -3, 0.7);
            }
            page.stem(700.0, -5, 1.0, page.y(6));
            page.views()
        };
        // Only these heads of the chord were found before.
        let completed = |others: &[i32]| -> Vec<i32> {
            let mut heads = detect_heads(&chord(false), &known);
            heads.retain(|h| others.contains(&h.step));
            assert_eq!(heads.len(), others.len());
            let (x, top) = heads[0].tip.unwrap();
            let views = chord(true);
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let bottom = finder.staff.step_y(-5);
            finder.add_ragged(&Stem { x, top, bottom }, &mut heads);
            let mut steps: Vec<i32> = heads.iter().map(|h| h.step).collect();
            steps.sort();
            steps
        };
        assert_eq!(completed(&[-5, -1]), [-5, -3, -1]);
        assert_eq!(completed(&[-1]), [-5, -1]);
    }

    /// The heads of the second stem hardly resemble any, but it is on the beam of the first one.
    #[test]
    fn ragged_heads_on_a_beam() {
        let known = Known {
            worn: true,
            ..Known::default()
        };
        let read = |beam: bool| {
            let mut page = Drawing::staff();
            let end = page.y(-9);
            page.head(640.0, 2, 1.0);
            let from = page.stem(640.0, 2, 1.0, end);
            for step in [2, 0] {
                page.head(700.0, step, 0.74);
            }
            let to = page.stem(700.0, 2, 1.0, end);
            if beam {
                page.line((from, end), (to, end), 0.5 * SPACING);
            }
            let views = page.views();
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let stem = |x: f32| {
                let at = |step: i32| finder.staff.geometry.from_page(x, page.y(step));
                Stem {
                    x: at(0).0,
                    top: at(2).1,
                    bottom: at(-9).1,
                }
            };
            let hit = Hit {
                step: 2,
                x: stem(from).x + 0.55 * finder.s,
                y: views[0].step_y(2),
                score: 0.95,
            };
            let first = vec![finder.note(&hit, &finder.normal, Some(StemDirection::Down))];
            let mut chords = vec![(stem(from), first), (stem(to), Vec::new())];
            finder.ragged_on_beam(&mut chords);
            chords[1].1.iter().map(|h| (h.step, h.stem)).collect::<Vec<_>>()
        };
        let down = Some(StemDirection::Down);
        assert_eq!(read(true), [(2, down), (0, down)]);
        assert_eq!(read(false), []);
    }

    #[test]
    fn two_ragged_heads_prove_each_other() {
        let known = Known::default();
        let found = |steps: &[i32], stem_from: i32| -> Vec<i32> {
            let mut page = Drawing::staff();
            for &step in steps {
                page.head(700.0, step, 0.8);
            }
            page.stem(700.0, stem_from, 1.0, page.y(6));
            let views = page.views();
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let stem = Stem {
                x: finder.staff.geometry.from_page(700.0 + 0.55 * 20.0, 300.0).0,
                top: finder.staff.step_y(6),
                bottom: finder.staff.step_y(stem_from),
            };
            finder.ragged_third(&stem).iter().map(|h| h.step).collect()
        };
        assert_eq!(found(&[-3, -1], -3), [-3, -1]);
        // Only one head, and a stem that goes on beyond them
        assert!(found(&[-3], -3).is_empty());
        assert!(found(&[-3, -1], -8).is_empty());
        // One of them has a pore.
        let mut page = Drawing::staff();
        page.head(700.0, -3, 1.0);
        page.worn_head(700.0, -1);
        page.stem(700.0, -3, 1.0, page.y(6));
        let views = page.views();
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        let stem = Stem {
            x: finder.staff.geometry.from_page(700.0 + 0.55 * SPACING, 300.0).0,
            top: finder.staff.step_y(6),
            bottom: finder.staff.step_y(-3),
        };
        let steps: Vec<i32> = finder.ragged_third(&stem).iter().map(|h| h.step).collect();
        assert_eq!(steps, [-3, -1]);
    }

    #[test]
    fn small_head_right_behind_its_flat() {
        let mut page = Drawing::staff();
        small_notes(&mut page);
        page.head(700.0, 9, CUE_SIZE);
        page.stem(700.0, 9, CUE_SIZE, 140.0);
        page.sign(AccidentalKind::Flat, 684.0, 9, CUE_SIZE);
        assert_eq!(notes(&page, 650.0..750.0), [(9, 4, StemDirection::Up)]);
    }

    #[test]
    fn thin_beam_at_a_ledger_line() {
        let mut page = Drawing::staff();
        let line = page.y(10);
        // The lower edge of the first beam is at the height of the line. At the second place, there is only a ledger line.
        page.line((300.0, line - 1.0), (340.0, line - 1.0), 7.0);
        page.line((500.0, line), (540.0, line), 2.0);
        let (views, known) = (page.views(), Known::default());
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        let stem = |x: f32| {
            let (x, top) = views[0].geometry.from_page(x, line - 4.0);
            Stem {
                x,
                top,
                bottom: top + 40.0,
            }
        };
        assert!(finder.is_beam_between(&stem(300.0), &stem(340.0), StemDirection::Up));
        assert!(!finder.is_beam_between(&stem(500.0), &stem(540.0), StemDirection::Up));
    }

    /// The same as [`notes`] in a small photo, with places of the large drawing
    fn small_notes_of(page: &Drawing) -> Vec<(i32, u32, StemDirection)> {
        let (views, mut known) = (page.small_views(), Known::default());
        assert!(views[0].is_coarse());
        let mut heads = detect_heads(&views, &known);
        detect_durations(&views, &mut known, &mut heads);
        heads.sort_by_key(|h| ((h.x / 7.0) as i32, -h.step));
        heads.iter().map(|h| (h.step, h.value, h.stem.unwrap())).collect()
    }

    #[test]
    fn ragged_head_of_a_third_in_a_small_photo() {
        for (width, gap) in [(4.0, 4.0), (3.0, 5.0)] {
            let mut page = Drawing::staff();
            page.head(700.0, -5, 1.0);
            page.stem(700.0, -3, 1.0, page.y(-12));
            for k in -1..=1 {
                let y = page.y(-3) + k as f32 * (width + gap);
                page.line((692.0, y), (712.0, y), width);
            }
            let down = StemDirection::Down;
            assert_eq!(small_notes_of(&page), [(-5, 4, down), (-3, 4, down)]);
        }
    }

    #[test]
    fn second_stem_in_a_small_photo() {
        let (up, down) = (StemDirection::Up, StemDirection::Down);
        let read = |letters: bool| {
            let mut page = Drawing::staff();
            page.head(700.0, -3, 1.0);
            page.stem(700.0, -3, 1.0, page.y(4));
            let x = page.stem(700.0, -3, 1.0, page.y(-8));
            if letters {
                // Strokes of the lyrics at both sides
                for d in [-0.7, 0.7] {
                    let x = x + d * SPACING;
                    page.line((x, page.y(-8)), (x, page.y(-6)), 0.25 * SPACING);
                }
            }
            small_notes_of(&page)
        };
        let mut both = read(false);
        both.sort_by_key(|n| n.2 == down);
        assert_eq!(both, [(-3, 4, up), (-3, 4, down)]);
        assert_eq!(read(true), [(-3, 4, up)]);
    }

    #[test]
    fn head_below_the_last_ledger_line() {
        for step in [-7, -8] {
            let mut page = Drawing::staff();
            page.head(700.0, step, 1.0);
            let (views, known) = (page.small_views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let (x, y) = views[0]
                .geometry
                .from_page(700.0 * 6.8 / SPACING, page.y(step) * 6.8 / SPACING);
            let hit = Hit {
                step: -8,
                x,
                y,
                score: 0.9,
            };
            assert_eq!(finder.hangs_below_ledger(&hit, &finder.normal), step == -7);
        }
    }

    #[test]
    fn edges_of_a_chord_are_no_stem() {
        let page = Drawing::staff();
        let (views, known) = (page.small_views(), Known::default());
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        let (s, y) = (finder.s, |step: i32| views[0].step_y(step));
        let chord = |x: f32, steps: &[i32], stem: StemDirection, (top, bottom): (f32, f32)| {
            let hit = |&step: &i32| Hit {
                step,
                x: 300.0,
                y: y(step),
                score: 0.95,
            };
            let kind = || {
                vec![Candidate {
                    value: HeadKind::Filled,
                    p: 1.0,
                }]
            };
            let note = |h: &i32| NoteHead {
                kind: kind(),
                ..finder.note(&hit(h), &finder.normal, Some(stem))
            };
            (Stem { x, top, bottom }, steps.iter().map(note).collect::<Vec<_>>())
        };
        let left = chord(300.0 - 0.55 * s, &[5, 3], StemDirection::Down, (y(5), y(-3)));
        let heads = |bottom: f32, top: f32| {
            let right = chord(300.0 + 0.55 * s, &[4], StemDirection::Up, (top, bottom));
            let mut chords = vec![left.clone(), right];
            finder.without_edges_of_chords(&mut chords);
            [chords[0].1.len(), chords[1].1.len()]
        };
        assert_eq!(heads(y(2), y(6)), [2, 0]);
        // A stem of its own
        assert_eq!(heads(y(3), y(10)), [2, 1]);
    }

    #[test]
    fn edges_of_half_notes_are_no_second_barline() {
        let page = Drawing::staff();
        let (views, known) = (page.views(), Known::default());
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        let (s, y) = (finder.s, |step: i32| views[0].step_y(step));
        let left = |bottom: f32, steps: &[i32]| {
            let note = |&step: &i32| {
                let hit = Hit {
                    step,
                    x: 300.0,
                    y: y(step),
                    score: 0.95,
                };
                NoteHead {
                    kind: vec![Candidate {
                        value: HeadKind::Hollow,
                        p: 1.0,
                    }],
                    ..finder.note(&hit, &finder.normal, Some(StemDirection::Down))
                }
            };
            let stroke = |side: f32, top: f32, bottom: f32| Stem {
                x: 300.0 + side * 0.55 * s,
                top,
                bottom,
            };
            let stem = stroke(-1.0, y(5), y(-8));
            let mut chords = vec![(stem, steps.iter().map(note).collect())];
            finder.without_double_bars(&mut chords, &[stem, stroke(1.0, y(5), bottom)]);
            chords[0].1.len()
        };
        assert_eq!(left(y(-1), &[4, 2, 0]), 3);
        // Two strokes of the same length
        assert_eq!(left(y(-8), &[4, 2, 0]), 0);
        // Nothing beside the stroke
        assert_eq!(left(y(-3), &[4]), 0);
    }

    /// Head for tests, at this column
    fn head_at(finder: &StaffFinder, step: i32, x: f32, score: f32, stem: StemDirection, tip: f32) -> NoteHead {
        let y = finder.staff.step_y(step);
        NoteHead {
            tip: Some((x, tip)),
            ..finder.note(&Hit { step, x, y, score }, &finder.normal, Some(stem))
        }
    }

    #[test]
    fn paper_inside_a_flag_is_no_double_barline() {
        let page = Drawing::staff();
        let (views, known) = (page.views(), Known::default());
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        let (s, y) = (finder.s, |step: i32| views[0].step_y(step));
        let left = |kinds: &[(i32, HeadKind)], score: f32| {
            let stroke = |side: f32| Stem {
                x: 300.0 + side * 0.55 * s,
                top: y(5),
                bottom: y(-5),
            };
            let note = |&(step, value): &(i32, HeadKind)| NoteHead {
                kind: vec![Candidate { value, p: 1.0 }],
                ..head_at(&finder, step, 300.0, score, StemDirection::Down, y(-5))
            };
            let mut chords = vec![(stroke(-1.0), kinds.iter().map(note).collect())];
            finder.without_double_bars(&mut chords, &[stroke(-1.0), stroke(1.0)]);
            chords[0].1.iter().map(|h| h.step).collect::<Vec<_>>()
        };
        let (black, white) = (HeadKind::Filled, HeadKind::Hollow);
        assert_eq!(left(&[(4, black), (2, black), (-2, white)], 0.85), [4, 2]);
        assert!(left(&[(4, white), (-2, white)], 0.85).is_empty());
        // The curve of a flag looks a little like a black head.
        assert!(left(&[(2, black), (-2, white)], 0.7).is_empty());
    }

    #[test]
    fn stem_of_a_better_head_is_no_letter() {
        let page = Drawing::staff();
        let (views, known) = (page.small_views(), Known::default());
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        let (s, y) = (finder.s, |step: i32| views[0].step_y(step));
        // Score of the same head on the stem of the voice above
        let left = |score: f32| {
            let stem = |side: f32, top: f32, bottom: f32| Stem {
                x: 300.0 + side * 0.55 * s,
                top,
                bottom,
            };
            let upper = head_at(&finder, 4, 300.0, score, StemDirection::Up, y(12));
            let lower = head_at(&finder, 3, 300.0, 0.95, StemDirection::Down, y(0));
            let mut chords = vec![
                (stem(1.0, y(12), y(4)), vec![upper]),
                (stem(-1.0, y(3), y(0)), vec![lower]),
            ];
            finder.without_letters(&mut chords);
            chords[1].1.len()
        };
        assert_eq!([left(0.8), left(0.95)], [1, 0]);
    }

    #[test]
    fn stem_through_the_staff_is_no_letter() {
        let mut page = Drawing::staff();
        // Letters beside the end of the stem
        for x in [676.0, 702.0] {
            page.line((x, page.y(-5)), (x, page.y(-12)), 8.0);
        }
        let (views, known) = (page.small_views(), Known::default());
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        let (s, y) = (finder.s, |step: i32| views[0].step_y(step));
        let x = views[0].geometry.from_page(700.0 * 6.8 / SPACING, 40.0).0;
        let left = |step: i32| {
            let stem = |side: f32, top: f32, bottom: f32| Stem {
                x: x + side * 0.55 * s,
                top,
                bottom,
            };
            let head = |direction, tip| head_at(&finder, step, x, 0.95, direction, tip);
            let (up, down) = (
                head(StemDirection::Up, y(step + 8)),
                head(StemDirection::Down, y(step - 10)),
            );
            let mut chords = vec![
                (stem(1.0, y(step + 8), y(step)), vec![up]),
                (stem(-1.0, y(step), y(step - 10)), vec![down]),
            ];
            finder.without_letters(&mut chords);
            chords[1].1.len()
        };
        assert_eq!([left(3), left(-4)], [1, 0]);
    }

    #[test]
    fn two_gray_heads_are_no_gap_between_flags() {
        let is_gap = |lower: bool| {
            let mut page = Drawing::staff();
            page.pale(180, |page| {
                page.head(700.0, 4, 1.0);
                if lower {
                    page.head(700.0, 2, 1.0);
                }
            });
            let (views, known) = (page.small_views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let x = views[0].geometry.from_page(700.0 * 6.8 / SPACING, 40.0).0;
            let tip = views[0].step_y(-5);
            let mut heads = [4, 2].map(|step| head_at(&finder, step, x, 0.8, StemDirection::Down, tip));
            for h in &mut heads {
                h.tip = Some((x - 0.55 * finder.s, tip));
            }
            let light = finder.white(&finder.match_step(&finder.normal, 4, x, false), &finder.normal);
            assert!(light > MIN_HOLE, "{light}");
            finder.between_flags(&heads[1], &heads[0])
        };
        assert_eq!([is_gap(true), is_gap(false)], [false, true]);
    }

    #[test]
    fn two_clear_crosses_are_enough() {
        let page = Drawing::staff();
        let (views, known) = (page.views(), Known::default());
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        let cross = |step: i32, score: f32| {
            let hit = Hit {
                step,
                x: 300.0,
                y: views[0].step_y(step),
                score,
            };
            NoteHead {
                cross: true,
                ..finder.note(&hit, &finder.normal, Some(StemDirection::Up))
            }
        };
        assert!(has_crosses(&[cross(7, 0.98), cross(7, 0.96)]));
        assert!(!has_crosses(&[cross(7, 0.98), cross(7, 0.9)]));
        assert!(!has_crosses(&[cross(7, 0.98), cross(-3, 0.98)]));
        assert!(has_crosses(&[cross(7, 0.9), cross(3, 0.9), cross(-3, 0.9)]));
    }

    /// Claps above the staff
    #[test]
    fn crosses_without_ledger_lines() {
        let crosses = |step: i32| {
            let mut page = Drawing::staff();
            for x in [300.0, 600.0] {
                let (y, arm) = (page.y(step), 0.42 * SPACING);
                page.line((x - arm, y - arm), (x + arm, y + arm), 3.0);
                page.line((x - arm, y + arm), (x + arm, y - arm), 3.0);
                page.line((x + arm, y - arm), (x + arm, y - 3.0 * SPACING), 2.0);
            }
            let heads = detect_heads(&page.views(), &Known::default());
            heads.iter().filter(|h| h.cross).map(|h| h.step).collect::<Vec<_>>()
        };
        assert_eq!(crosses(7), [7, 7]);
        assert_eq!(crosses(9), []);
    }

    #[test]
    fn flag_at_the_end_of_a_chord_in_a_small_photo() {
        let mut page = Drawing::staff();
        page.head(700.0, 6, 1.0);
        page.head(700.0, 4, 1.0);
        let end = page.y(0) + 1.1 * SPACING;
        let stem = page.stem(700.0, 6, 1.0, end);
        page.line((stem, end), (stem + 0.9 * SPACING, page.y(0)), 0.45 * SPACING);
        page.blot(700.0, page.y(0));
        let steps: Vec<i32> = small_notes_of(&page).iter().map(|n| n.0).collect();
        assert_eq!(steps, [6, 4]);
    }

    #[test]
    fn flag_and_slur_at_a_chord_are_no_stem() {
        let mut page = Drawing::staff();
        let side = 0.55 * SPACING;
        // A slur begins above the heads, and an accent touches the stroke. The second stroke has no gap.
        for (x, parts) in [(300.0, vec![(8.4, 7.4), (6.3, 5.8)]), (700.0, vec![(8.4, 5.0)])] {
            for (from, to) in parts {
                page.line(
                    (x + side, page.y(6) - (from - 6.0) * 0.5 * SPACING),
                    (x + side, page.y(6) - (to - 6.0) * 0.5 * SPACING),
                    2.0,
                );
            }
        }
        let (views, known) = (page.views(), Known::default());
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        let y = |step: i32| views[0].step_y(step);
        let is_flag = |x: f32, bottom: i32| {
            let x = views[0].geometry.from_page(x, page.y(5)).0;
            let note = |step: i32| {
                let hit = Hit {
                    step,
                    x,
                    y: y(step),
                    score: 0.95,
                };
                finder.note(&hit, &finder.normal, Some(StemDirection::Up))
            };
            let stem = Stem {
                x: x + 0.55 * finder.s,
                top: y(8) - 0.2 * finder.s,
                bottom: y(bottom),
            };
            finder.is_flag_below_mark(&(stem, vec![note(5), note(3)]))
        };
        assert!(is_flag(300.0, -4));
        assert!(!is_flag(700.0, -4));
        // A pale stem that ends at the heads
        assert!(!is_flag(300.0, 3));
    }

    #[test]
    fn pencil_line_through_a_head_is_no_stem() {
        let mut page = Drawing::staff();
        let side = 0.55 * SPACING;
        let y = |step: i32| page.y(-6) + (-6 - step) as f32 * 0.5 * SPACING;
        let (from, to) = (y(-6), y(-10));
        page.pale(190, |p| p.line((300.0 - side, from), (300.0 - side, to), 2.0));
        page.line((700.0 - side, from), (700.0 - side, to), 2.0);
        let (views, known) = (page.views(), Known::default());
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        let is_pencil = |x: f32, length: f32| {
            let x = views[0].geometry.from_page(x, page.y(-6)).0;
            let hit = Hit {
                step: -6,
                x,
                y: views[0].step_y(-6),
                score: 0.95,
            };
            let stem = Stem {
                x: x - 0.55 * finder.s,
                top: hit.y,
                bottom: hit.y + length * finder.s,
            };
            finder.is_pencil_line(&(stem, vec![finder.note(&hit, &finder.normal, Some(StemDirection::Down))]))
        };
        assert!(is_pencil(300.0, 1.9));
        assert!(!is_pencil(700.0, 1.9));
        // All stems are pale in some photos.
        assert!(!is_pencil(300.0, 3.5));
    }

    #[test]
    fn small_chord_right_above_a_half_note() {
        let mut page = Drawing::staff();
        small_notes(&mut page);
        for step in [11, 6] {
            page.head(700.0, step, CUE_SIZE);
        }
        page.stem(700.0, 6, CUE_SIZE, 140.0);
        page.hollow_head(706.0, 4);
        page.stem(706.0, 4, 1.0, page.y(-3));
        let (up, down) = (StemDirection::Up, StemDirection::Down);
        assert_eq!(notes(&page, 650.0..750.0), [(11, 4, up), (6, 4, up), (4, 2, down)]);
    }

    /// Three large quarter notes above a voice in small ones
    fn two_voices() -> Drawing {
        voices_beside(3)
    }

    /// The last ones of the small notes can stand alone.
    fn voices_beside(large: usize) -> Drawing {
        let mut page = Drawing::staff();
        for (k, step) in [2, 3, 1].into_iter().enumerate() {
            let x = 200.0 + 80.0 * k as f32;
            if k < large {
                page.head(x, step, 1.0);
                page.stem(x, step, 1.0, page.y(step + 7));
            }
            page.head(x, -4, CUE_SIZE);
            page.stem(x, -4, CUE_SIZE, page.y(-9));
        }
        page
    }

    #[test]
    fn stem_of_a_small_voice_that_touches_the_other_head() {
        for step in [-4, 0] {
            let mut page = two_voices();
            page.head(700.0, 2, 1.0);
            page.stem(700.0, 2, 1.0, page.y(9));
            // A little pale
            let size = 0.62;
            page.head(700.0, step, size);
            let x = page.stem(700.0, step, size, page.y(-9));
            page.line((x, page.y(2)), (x, page.y(step)), 3.0);
            let (up, down) = (StemDirection::Up, StemDirection::Down);
            assert_eq!(notes(&page, 650.0..750.0), [(2, 4, up), (step, 4, down)]);
        }
    }

    #[test]
    fn stroke_of_a_small_chord_that_goes_on_above_the_other_head() {
        let mut page = two_voices();
        page.head(700.0, 2, 1.0);
        page.stem(700.0, 2, 1.0, page.y(9));
        page.head(700.0, 0, CUE_SIZE);
        // The lower one has lost its edges.
        page.head(700.0, -2, 0.57);
        let x = page.stem(700.0, 0, CUE_SIZE, page.y(-9));
        // The end of a slur
        page.line((x, page.y(2) - 1.05 * SPACING), (x, page.y(0)), 3.0);
        let (up, down) = (StemDirection::Up, StemDirection::Down);
        let mut found = notes(&page, 650.0..750.0);
        found.sort_by_key(|n| n.0);
        assert_eq!(found, [(-2, 4, down), (0, 4, down), (2, 4, up)]);
    }

    #[test]
    fn stroke_of_a_rest_is_no_stem_of_the_small_chord_below_it() {
        let mut page = Drawing::staff();
        for step in [-1, -4] {
            page.head(700.0, step, CUE_SIZE);
        }
        page.stem(700.0, -1, CUE_SIZE, page.y(-11));
        // The stroke of an eighth rest ends at the right side of the upper head.
        let x = 700.0 + 0.55 * CUE_SIZE * SPACING;
        page.line((x, page.y(4)), (x, page.y(-1)), 3.0);
        let views = page.views();
        let rest = Rest {
            staff: 0,
            measure: 0,
            step: 2,
            value: 8,
            dots: 0,
            dot: None,
            triplet: false,
            x: x - 3.0,
            y: page.y(2),
            half_width: 0.6 * SPACING,
            half_height: 1.2 * SPACING,
            view: (0.0, 0.0),
            view_half_width: 12.0,
            score: 0.9,
            doubtful: false,
            cue: false,
            manual: false,
        };
        let known = Known {
            rests: vec![rest],
            ..Known::default()
        };
        let heads = detect_heads(&views, &known);
        let mut found: Vec<_> = heads.iter().map(|h| (h.step, h.stem)).collect();
        found.sort_by_key(|h| h.0);
        assert_eq!(found, [-4, -1].map(|step| (step, Some(StemDirection::Down))));
    }

    #[test]
    fn small_voice_with_a_rest_above_it() {
        let read = |large: usize| {
            let mut page = voices_beside(large);
            page.head(700.0, 2, 1.0);
            page.stem(700.0, 2, 1.0, page.y(9));
            // The first head has lost its edges.
            page.head(700.0, -4, 0.57);
            page.head(700.0, -7, CUE_SIZE);
            page.stem(700.0, -4, 0.57, page.y(-12));
            notes(&page, 650.0..750.0).iter().map(|n| n.0).collect::<Vec<_>>()
        };
        assert_eq!(read(2), [2, -4, -7]);
        assert_eq!(read(1), [2]);
    }

    #[test]
    fn blurred_heads_of_a_small_voice_are_not_large() {
        let page = Drawing::staff();
        let (views, known) = (page.views(), Known::default());
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        let (s, y) = (finder.s, |step: i32| views[0].step_y(step));
        let chord = |x: f32, step: i32, size: f32, score: f32| {
            let up = step > 0;
            let direction = if up { StemDirection::Up } else { StemDirection::Down };
            let hit = Hit {
                step,
                x,
                y: y(step),
                score,
            };
            let head = NoteHead {
                size,
                kind: vec![Candidate {
                    value: HeadKind::Filled,
                    p: 1.0,
                }],
                ..finder.note(&hit, &finder.normal, Some(direction))
            };
            let stem = Stem {
                x: x + if up { 0.55 } else { -0.55 } * s,
                top: if up { y(step + 7) } else { y(step) },
                bottom: if up { y(step) } else { y(step - 7) },
            };
            (stem, vec![head])
        };
        let last = |small: f32, other: f32| {
            let mut chords = Vec::new();
            for (k, (size, score)) in [(CUE_SIZE, small); 3]
                .into_iter()
                .chain([(1.0, other), (1.0, 0.8)])
                .enumerate()
            {
                let x = 300.0 + 80.0 * k as f32;
                chords.push(chord(x, 3, 1.0, 1.0));
                chords.push(chord(x, -3, size, score));
            }
            let voices = finder.small_voice(&[], &mut chords);
            (voices.len(), chords[9].1[0].size)
        };
        assert_eq!(last(0.95, 0.8), (1, CUE_SIZE));
        // Another large note of this voice is clear.
        assert_eq!(last(0.95, 0.95), (1, 1.0));
        // Nothing here fits the usual shape, so a bit less will do.
        assert_eq!(last(0.88, 0.8), (1, CUE_SIZE));
        assert_eq!(last(0.84, 0.8), (0, 1.0));
    }

    #[test]
    fn heads_of_a_small_voice_stay_small() {
        let mut page = Drawing::staff();
        page.head(400.0, 1, 1.0);
        page.stem(400.0, 1, 1.0, page.y(-6));
        let (views, known) = (page.views(), Known::default());
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        let size = |voices: &[StemDirection]| {
            let mut heads = finder.find();
            (heads[0].x, heads[0].y, heads[0].size) = (heads[0].view.0, heads[0].view.1, CUE_SIZE);
            finder.without_single_small(&mut heads, voices);
            heads[0].size
        };
        assert_eq!((size(&[]), size(&[StemDirection::Up])), (1.0, 1.0));
        assert_eq!(size(&[StemDirection::Down]), CUE_SIZE);
    }

    #[test]
    fn heads_written_by_hand_fit_no_size() {
        // Every fourth head is larger. By hand, each of them is a short thick stroke.
        let page = |draw: fn(&mut Drawing, f32, i32, bool)| {
            let mut page = Drawing::staff();
            (0..28).for_each(|i| draw(&mut page, 200.0 + 38.0 * i as f32, [1, -2, 2][i % 3], i % 4 == 0));
            page.views()[0].written
        };
        assert!(page(|page, x, step, large| {
            let (y, (a, b, w)) = (page.y(step), if large { (8.0, 4.0, 9.0) } else { (5.0, 3.0, 8.0) });
            page.line((x - a, y + b), (x + a, y - b), w);
            let stem = x + a + 0.4 * w;
            page.line((stem, y - b), (stem, y - 3.5 * SPACING), 2.0);
        }));
        // Cue notes
        assert!(!page(|page, x, step, large| {
            let size = if large { 1.0 } else { 0.7 };
            page.head(x, step, size);
            page.stem(x, step, size, page.y(step) - 3.5 * SPACING);
        }));
    }

    #[test]
    fn half_notes_are_only_small_beside_small_black_heads() {
        let mut page = Drawing::staff();
        for (x, size) in [(400.0, 0.7), (700.0, 1.0)] {
            page.head(x, 1, size);
            page.stem(x, 1, size, page.y(-4));
        }
        let (views, known) = (page.views(), Known::default());
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        let size = |with_small: bool| {
            let mut heads = finder.find();
            heads.sort_by(|a, b| a.x.total_cmp(&b.x));
            assert_eq!(heads.len(), 2);
            heads.iter_mut().for_each(|h| ((h.x, h.y), h.size) = (h.view, CUE_SIZE));
            heads[1].kind[0].value = HeadKind::Hollow;
            heads.drain(..usize::from(!with_small));
            finder.without_single_small(&mut heads, &[]);
            heads.last().unwrap().size
        };
        assert_eq!((size(true), size(false)), (CUE_SIZE, 1.0));
    }

    /// One of them fits a small head better, the line through a hole closes it, and ledger lines end close to the heads.
    #[test]
    fn chord_of_steep_half_notes_with_narrow_holes() {
        let found =
            |steps: [i32; 2], outline: (f32, f32, f32), hole: (f32, f32, f32), ledger: (f32, f32), stem: f32| {
                let mut page = Drawing::staff();
                for step in steps {
                    page.leaning(700.0, step, outline, hole);
                    for line in [6, 8, -6] {
                        if step.signum() == i32::signum(line) && step.abs() >= line.abs() {
                            let (half, y) = (ledger.0 * SPACING, page.y(line));
                            page.line((700.0 - half, y), (700.0 + half, y), ledger.1);
                        }
                    }
                }
                let (x, from, to) = match steps[0] < 0 {
                    true => (700.0 + stem * SPACING, steps[1], steps[0] + 7),
                    false => (700.0 - stem * SPACING, steps[0], steps[1] - 7),
                };
                page.line((x, page.y(from)), (x, page.y(to)), 3.0);
                let (views, known) = (page.views(), Known::default());
                let heads = StaffFinder::new(&views[0], 0, Vec::new(), &known).find();
                assert!(heads.iter().all(|h| h.kind[0].value == HeadKind::Hollow));
                let mut found: Vec<(i32, f32)> = heads.iter().map(|h| (h.step, h.size)).collect();
                found.sort_by_key(|h| -h.0);
                found
            };
        let (high, low) = ([8, 1], [-4, -6]);
        let whole = |steps: [i32; 2]| steps.map(|step| (step, 1.0));
        let small = found(high, (0.68, 0.38, 29.19), (0.46, 0.25, 41.55), (0.79, 3.15), 0.55);
        assert_eq!(small, whole(high));
        let closed = found(low, (0.71, 0.39, 18.98), (0.6, 0.2, 32.36), (0.96, 3.24), 0.58);
        assert_eq!(closed, whole(low));
        let ledger = found(low, (0.65, 0.4, 35.99), (0.61, 0.2, 39.39), (0.73, 2.4), 0.54);
        assert_eq!(ledger, whole(low));
    }

    /// Long stems show that they are not.
    #[test]
    fn half_notes_with_long_stems_are_not_small() {
        let size = |end: i32| {
            let mut page = Drawing::staff();
            for (x, end) in [(400.0, -4), (460.0, end)] {
                page.head(x, 1, 0.7);
                page.stem(x, 1, 0.7, page.y(end));
            }
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let mut heads = finder.find();
            heads.sort_by(|a, b| a.x.total_cmp(&b.x));
            assert_eq!(heads.len(), 2);
            heads.iter_mut().for_each(|h| ((h.x, h.y), h.size) = (h.view, CUE_SIZE));
            heads[1].kind[0].value = HeadKind::Hollow;
            // Too far away to be a neighbour
            heads[1].x += 300.0;
            finder.without_single_small(&mut heads, &[]);
            heads[1].size
        };
        assert_eq!((size(-4), size(-7)), (CUE_SIZE, 1.0));
    }

    #[test]
    fn small_heads_between_the_stems_of_two_voices() {
        // How far the stems are away, and where the lower one ends
        for (distance, top) in [(0.55, -2), (0.6, -1)] {
            let mut page = two_voices();
            page.head(700.0 + 0.15 * SPACING, 0, CUE_SIZE);
            page.head(700.0 - 0.15 * SPACING, -2, CUE_SIZE);
            // The upper stem goes on beside the head of the other voice.
            for (side, from, to) in [(1.0, 5, -3), (-1.0, top, -8)] {
                let x = 700.0 + side * distance * SPACING;
                page.line((x, page.y(from)), (x, page.y(to)), 3.0);
            }
            let (up, down) = (StemDirection::Up, StemDirection::Down);
            assert_eq!(notes(&page, 650.0..750.0), [(-2, 4, down), (0, 4, up)]);
        }
    }

    #[test]
    fn heads_between_two_stems_belong_to_one_of_them() {
        let (views, known) = (Drawing::staff().views(), Known::default());
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        let (x, s) = (views[0].geometry.from_page(700.0, 300.0).0, views[0].spacing);
        let y = |step: i32| views[0].step_y(step);
        let stem = |side: f32, top: i32, bottom: i32| Stem {
            x: x + side * 0.55 * s,
            top: y(top),
            bottom: y(bottom),
        };
        // Both go on beside both heads.
        let _ = finder.pairs.set(vec![[stem(-1.0, 1, -8), stem(1.0, 6, -3)]]);
        // `true`: the stem of the other voice is on the left.
        let beside = |step: i32| [true, false].map(|left| finder.beside_stem(x, y(step), left));
        assert_eq!(beside(0), [true, false]);
        assert_eq!(beside(-2), [false, true]);
    }

    #[test]
    fn nothing_small_between_two_hollow_heads() {
        let known = Known::default();
        for hollow in [false, true] {
            let mut page = Drawing::staff();
            // Their edges meet between the lines, and one head can be black.
            let (y, half) = (page.y(-1), 0.55 * SPACING);
            page.line((700.0 - half, y), (700.0 + half, y), 4.0);
            if !hollow {
                page.head(700.0, -2, CUE_SIZE);
            }
            let views = page.views();
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let ((x, _), s) = (views[0].geometry.from_page(700.0, page.y(-1)), views[0].spacing);
            let stem = |side: f32, top: i32, bottom: i32| Stem {
                x: x + side * 0.55 * s,
                top: views[0].step_y(top),
                bottom: views[0].step_y(bottom),
            };
            let _ = finder.pairs.set(vec![[stem(-1.0, 1, -8), stem(1.0, 6, -3)]]);
            let beside = [true, false].map(|left| finder.beside_stem(x, views[0].step_y(-1), left));
            assert_eq!(beside, [!hollow; 2]);
        }
    }

    #[test]
    fn blurred_small_note_above_a_clear_head() {
        let steps = |main: bool| {
            let mut page = two_voices();
            if main {
                page.head(700.0, -4, 1.0);
                page.stem(700.0, -4, 1.0, page.y(-11));
            }
            page.small_blot(700.0, page.y(0) + 0.05 * SPACING, 0.64);
            // Its flag runs beside the stem like the second stroke of an accidental.
            let top = page.y(5);
            let x = page.stem(700.0, 0, 0.64, top);
            let bend = (x + 0.3 * SPACING, top + 0.6 * SPACING);
            page.line((x, top), bend, 4.0);
            page.line(bend, (bend.0, top + 1.9 * SPACING), 3.0);
            let heads = detect_heads(&page.views(), &Known::default());
            let near = heads.iter().filter(|h| (650.0..750.0).contains(&h.x));
            near.map(|h| (h.step, h.size < 1.0)).collect::<Vec<_>>()
        };
        assert_eq!(steps(true), [(-4, false), (0, true)]);
        assert_eq!(steps(false), []);
    }

    #[test]
    fn grace_note_right_behind_its_sharp_is_no_half_note() {
        for step in [-7, -1, 1] {
            let mut page = Drawing::staff();
            page.head(735.0, 1, 1.0);
            page.stem(735.0, 1, 1.0, page.y(8));
            page.head(700.0, step, 0.6);
            let top = page.y(step) - 2.5 * SPACING;
            let x = page.stem(700.0, step, 0.6, top);
            let bend = (x + 0.5 * SPACING, top + 0.8 * SPACING);
            page.line((x, top), bend, 4.0);
            page.line(bend, (x + 0.4 * SPACING, top + 1.6 * SPACING), 3.0);
            // The right stroke of the sharp
            let (left, y, half) = (x - SPACING, page.y(step), 0.6 * SPACING);
            page.line((left, y - half), (left, y + half), 7.0);
            let heads = detect_heads(&page.views(), &Known::default());
            let near = heads.iter().filter(|h| (650.0..715.0).contains(&h.x));
            let found: Vec<_> = near.map(|h| (h.step, h.size < 1.0, h.kind[0].value)).collect();
            assert_eq!(found, [(step, true, HeadKind::Filled)]);
        }
    }

    #[test]
    fn small_note_right_above_the_head_of_the_main_voice() {
        let mut page = two_voices();
        page.head(700.0, -1, 1.0);
        page.stem(700.0, -1, 1.0, page.y(-8));
        let (x, size) = (700.0 + 0.1 * SPACING, 0.62);
        page.head(x, 2, size);
        let stem = page.stem(x, 2, size, page.y(6));
        // It goes on to the lower head.
        page.line((stem, page.y(2)), (stem, page.y(-1)), 3.0);
        let mut found = notes(&page, 650.0..750.0);
        found.sort_by_key(|n| -n.0);
        assert_eq!(found, [(2, 4, StemDirection::Up), (-1, 4, StemDirection::Down)]);
    }

    #[test]
    fn small_note_with_a_long_stem_above_the_head_of_the_main_voice() {
        let mut page = two_voices();
        page.head(700.0, -1, 1.0);
        page.stem(700.0, -1, 1.0, page.y(-8));
        let (x, size) = (700.0 + 0.1 * SPACING, 0.62);
        page.head(x, 2, size);
        let stem = page.stem(x, 2, size, page.y(8));
        page.line((stem, page.y(2)), (stem, page.y(-1)), 3.0);
        let mut steps: Vec<i32> = notes(&page, 650.0..750.0).iter().map(|n| n.0).collect();
        steps.sort();
        assert_eq!(steps, [-1, 2]);
    }

    #[test]
    fn sign_that_touches_the_last_head_of_a_small_chord() {
        let mut page = two_voices();
        for step in [3, -2] {
            page.head(700.0, step, CUE_SIZE);
        }
        let (x, y) = (page.stem(700.0, -2, CUE_SIZE, page.y(9)), page.y(-2));
        // A slur begins below it.
        page.line((x, y), (x, y + 0.8 * SPACING), 3.0);
        let left = 700.0 - 0.55 * SPACING;
        page.line((left, y - 0.6 * SPACING), (left, y + 0.6 * SPACING), 3.0);
        let steps: Vec<i32> = notes(&page, 680.0..750.0).iter().map(|n| n.0).collect();
        assert_eq!(steps, [3, -2]);
    }

    #[test]
    fn small_second_whose_heads_touch() {
        let mut page = two_voices();
        page.head(700.0, -7, CUE_SIZE);
        let x = page.stem(700.0, -7, CUE_SIZE, page.y(-13));
        page.head(x - 0.7 * CUE_SIZE * SPACING, -6, 0.65);
        let steps: Vec<i32> = notes(&page, 650.0..750.0).iter().map(|n| n.0).collect();
        assert_eq!(steps, [-6, -7]);
    }

    #[test]
    fn touching_heads_are_no_small_head() {
        let mut page = two_voices();
        page.head(700.0, 0, 1.0);
        page.head(700.0, 2, 0.9);
        page.stem(700.0, 2, 1.0, page.y(-7));
        let down = StemDirection::Down;
        assert_eq!(notes(&page, 650.0..750.0), [(2, 4, down), (0, 4, down)]);
    }

    #[test]
    fn head_on_a_pale_ledger_line_before_another_one() {
        let mut page = Drawing::staff();
        let line = page.y(-8);
        page.line((700.0 - 0.9 * SPACING, line), (700.0 + 0.9 * SPACING, line), 2.0);
        page.blot(700.0, line);
        // A little low, and without its line
        page.blot(700.0, page.y(-6) + 0.15 * SPACING);
        page.stem(700.0, -6, 1.0, page.y(-14));
        let mut steps: Vec<i32> = notes(&page, 650.0..750.0).iter().map(|n| n.0).collect();
        steps.sort();
        assert_eq!(steps, [-8, -6]);
    }

    #[test]
    fn even_smaller_notes_below_the_staff() {
        let mut page = two_voices();
        let low = 0.28 * SPACING;
        for x in [600.0, 700.0, 800.0] {
            page.head(x, 1, 1.0);
            page.stem(x, 1, 1.0, page.y(8));
            page.small_blot(x, page.y(-5) + low, TINY_SIZE);
            page.stem(x, -5, TINY_SIZE, page.y(-10));
        }
        let (up, down) = (StemDirection::Up, StemDirection::Down);
        let both = [(1, 4, up), (-5, 4, down)];
        assert_eq!(notes(&page, 550.0..850.0), [both; 3].concat());
    }

    #[test]
    fn small_notes_with_a_beam_below() {
        let mut page = two_voices();
        // The second one is pale
        for (x, size) in [(600.0, CUE_SIZE), (672.0, 0.522), (744.0, CUE_SIZE)] {
            page.head(x, -4, size);
            page.stem(x, -4, size, page.y(-10));
        }
        page.line((590.0, page.y(-10)), (736.0, page.y(-10)), 7.0);
        let note = (-4, 8, StemDirection::Down);
        assert_eq!(notes(&page, 550.0..790.0), [note; 3]);
    }

    fn sharp((x, y): (f32, f32), score: f32) -> Accidental {
        Accidental {
            staff: 0,
            step: -4,
            kind: AccidentalKind::Sharp,
            x,
            y,
            half_width: 0.5 * SPACING,
            above: 1.4 * SPACING,
            below: 1.4 * SPACING,
            view: [0.0; 4],
            score,
            manual: false,
        }
    }

    #[test]
    fn small_chord_that_resembles_a_sharp() {
        let mut page = two_voices();
        for step in [-3, -5] {
            page.head(700.0, step, CUE_SIZE);
        }
        page.stem(700.0, -3, CUE_SIZE, page.y(-11));
        let steps = |score: f32| {
            let (x, y) = (700.0, page.y(-4));
            let known = Known {
                accidentals: vec![sharp((x, y), score)],
                ..Known::default()
            };
            let mut signs = known.accidentals.clone();
            let heads = detect_heads(&page.views(), &known);
            without_chords(&mut signs, &heads);
            let mut steps: Vec<i32> = heads.iter().filter(|h| h.x > 650.0).map(|h| h.step).collect();
            steps.sort();
            (steps, signs.len())
        };
        assert_eq!(steps(0.4), (vec![-5, -3], 0));
        // A clear sign
        assert_eq!(steps(0.8), (vec![], 1));
    }

    #[test]
    fn small_note_whose_flag_resembles_a_sharp() {
        let mut page = two_voices();
        page.head(700.0, 0, CUE_SIZE);
        page.stem(700.0, 0, CUE_SIZE, page.y(-5) - 0.2 * SPACING);
        let steps = |score: f32| {
            let known = Known {
                accidentals: vec![sharp((700.0, page.y(-2)), score)],
                ..Known::default()
            };
            let heads = detect_heads(&page.views(), &known);
            let steps: Vec<i32> = heads.iter().filter(|h| h.x > 650.0).map(|h| h.step).collect();
            steps
        };
        assert_eq!((steps(0.32), steps(0.6)), (vec![0], vec![]));
    }

    #[test]
    fn nothing_beyond_the_staff_lines_is_a_note() {
        let mut page = Drawing::staff();
        page.head(900.0, 0, 1.0);
        page.stem(900.0, 0, 1.0, page.y(-7));
        let mut views = page.views();
        let mut heads = |beyond: f32| {
            views[0].staff.x1 = 900.0 - beyond;
            detect_heads(&views, &Known::default()).len()
        };
        assert_eq!([heads(-60.0), heads(10.0), heads(18.0)], [1, 1, 0]);
    }

    /// The heads of an old print
    fn old_heads(page: &Drawing) -> Vec<NoteHead> {
        let known = Known {
            old: true,
            ..Known::default()
        };
        detect_heads(&page.views(), &known)
    }

    #[test]
    fn short_thick_stem_of_a_half_note() {
        let mut page = Drawing::staff();
        for x in [300.0, 500.0] {
            page.hollow_head(x, -1);
        }
        page.line((291.0, page.y(-1)), (291.0, page.y(-5)), 7.0);
        // Ink that has spread
        page.hollow_head(700.0, -1);
        page.line((692.0, page.y(-1)), (692.0, page.y(-5)), 11.0);
        // Whole notes beside each other: the rim of the left one is no stem.
        page.hollow_head(900.0, 1);
        page.hollow_head(866.0, -1);
        let (views, known) = (page.views(), Known::default());
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        let whole = |x: f32, step: i32| {
            let (x, y) = views[0].geometry.from_page(x, page.y(step));
            let hit = Hit { x, y, step, score: 1.0 };
            let mut head = finder.note(&hit, &finder.normal, None);
            without_stem(&mut head);
            head
        };
        let mut found =
            [(300.0, -1), (500.0, -1), (700.0, -1), (900.0, 1), (866.0, -1)].map(|(x, step)| whole(x, step));
        finder.halves_with_short_stem(&mut found);
        assert!(found[0].stem == Some(StemDirection::Down) && found[0].kind[0].value == HeadKind::Hollow);
        assert!(found[1].stem.is_none());
        assert!(found[2].stem == Some(StemDirection::Down));
        assert!(found[3].stem.is_none() && found[4].stem.is_none());
    }

    #[test]
    fn black_head_of_two_voices_with_a_chord() {
        let mut page = Drawing::staff();
        page.head(400.0, 1, 1.0);
        page.stem(400.0, 1, 1.0, page.y(8));
        page.head(400.0, -6, 1.0);
        page.stem(400.0, 1, 1.0, page.y(-12));
        // Here, the lower stem does not reach the upper head.
        page.head(700.0, 1, 1.0);
        page.stem(700.0, 1, 1.0, page.y(8));
        page.head(700.0, -6, 1.0);
        page.stem(700.0, -6, 1.0, page.y(-12));
        let steps = |x: f32| {
            let mut own: Vec<(i32, bool)> = old_heads(&page)
                .iter()
                .filter(|h| (h.x - x).abs() < 1.5 * SPACING)
                .map(|h| (h.step, h.stem == Some(StemDirection::Up)))
                .collect();
            own.sort();
            own
        };
        assert_eq!(steps(400.0), [(-6, false), (1, false), (1, true)]);
        assert_eq!(steps(700.0), [(-6, false), (1, true)]);
    }

    #[test]
    fn letter_below_a_half_note_is_no_stem() {
        let mut page = Drawing::staff();
        page.hollow_head(700.0, -6);
        // The stem has a gap above the ledger line. Below the head, there is the i of a word.
        page.line((711.0, page.y(-6)), (711.0, page.y(-6) - 13.0), 3.0);
        page.line((711.0, page.y(-6) - 18.0), (711.0, page.y(0) + 1.0), 3.0);
        page.line((689.0, page.y(-6)), (689.0, page.y(-6) + 45.0), 4.0);
        let stems: Vec<_> = old_heads(&page).iter().map(|h| (h.step, h.stem)).collect();
        assert_eq!(stems, [(-6, Some(StemDirection::Up))]);
    }

    #[test]
    fn two_voices_share_the_head_above_a_flag() {
        let mut page = Drawing::staff();
        page.head(700.0, -3, 1.0);
        page.stem(700.0, -3, 1.0, page.y(4));
        let found = detect_heads(&page.views(), &Known::default());
        let [upper] = found.as_slice() else {
            panic!("{} heads", found.len())
        };
        let (x, y) = (upper.x - 0.55 * SPACING, upper.y);
        let upper = NoteHead {
            score: 0.95,
            ..upper.clone()
        };
        let lower = |dx: f32| NoteHead {
            step: -2,
            x: upper.x + dx,
            y: y - 0.5 * SPACING,
            stem: Some(StemDirection::Down),
            tip: Some((x, y + 50.0)),
            score: 0.8,
            ..upper.clone()
        };
        let stem = |x: f32, top: f32, bottom: f32| Stem { x, top, bottom };
        let steps = |dx: f32| {
            let mut chords: Vec<Chord> = vec![
                (stem(x + 1.1 * SPACING, y - 70.0, y), vec![upper.clone()]),
                (stem(x + dx, y - 5.0, y + 50.0), vec![lower(dx)]),
            ];
            share_head_above_flag(&mut chords, SPACING);
            chords.iter().map(|c| (c.1[0].step, c.1[0].stem)).collect::<Vec<_>>()
        };
        let (up, down) = (Some(StemDirection::Up), Some(StemDirection::Down));
        assert_eq!(steps(0.0), [(-3, up), (-3, down)]);
        // A second has its heads side by side.
        assert_eq!(steps(-1.1 * SPACING), [(-3, up), (-2, down)]);
    }

    #[test]
    fn head_behind_a_gap_in_its_stem() {
        let mut page = Drawing::staff();
        let (y, x) = (page.y(-3), 700.0 + 0.55 * SPACING);
        page.head(700.0, -3, 1.0);
        // It fills the space between its lines, and the stem ends one step above it.
        page.line((694.0, y - 4.0), (706.0, y - 4.0), 10.0);
        page.line((x, y - 22.0), (x, y - 78.0), 3.0);
        let steps: Vec<i32> = old_heads(&page).iter().map(|h| h.step).collect();
        assert_eq!(steps, [-3]);
    }

    /// The stems of these heads are only seen next to them and at the beam.
    #[test]
    fn broken_stems_in_a_small_staff() {
        let s = SPACING;
        let mut page = Drawing::staff();
        let beam = page.y(-7);
        for (k, x) in [400.0, 460.0, 520.0, 580.0].into_iter().enumerate() {
            page.head(x, 1, 1.0);
            let stem = x - 0.55 * s;
            if k % 3 == 0 {
                page.stem(x, 1, 1.0, beam);
            } else {
                for from in [1.1, 2.0, 2.9] {
                    page.line((stem, page.y(1) + from * s), (stem, page.y(1) + (from + 0.4) * s), 3.0);
                }
            }
        }
        page.line((400.0 - 0.55 * s, beam), (580.0 - 0.55 * s, beam), 0.5 * s);
        let heads = detect_heads(&page.views_with(11.4), &Known::default());
        let found: Vec<(i32, Option<StemDirection>)> = heads.iter().map(|h| (h.step, h.stem)).collect();
        assert_eq!(found, [(1, Some(StemDirection::Down)); 4]);
    }

    #[test]
    fn tall_head_on_its_ledger_line_is_placed_in_the_middle_of_its_ink() {
        let mut page = Drawing::staff();
        let up = 0.45 * SPACING;
        for (x, moved) in [(200.0, up), (300.0, 0.0)] {
            page.head(x, 7, 1.0);
            page.blot(x + 0.1 * moved, page.y(7) - moved);
            page.stem(x, 7, 1.0, page.y(0));
        }
        let views = page.views();
        let mut heads = detect_heads(&views, &Known::default());
        let steps: Vec<i32> = heads.iter().map(|h| h.step).collect();
        assert_eq!(steps, [7, 7]);
        settle(&mut heads, &views);
        let off = |h: &NoteHead, y: f32| (h.y - y).abs() / SPACING;
        assert!(off(&heads[0], page.y(7) - up / 2.0) < 0.1, "{}", heads[0].y - page.y(7));
        assert!(off(&heads[1], page.y(7)) < 0.1);
    }

    #[test]
    fn black_head_above_the_paper_between_stem_and_flag() {
        let mut page = Drawing::staff();
        let x = 200.0;
        let (y, s) = (page.y(-4), SPACING);
        // Flat and steep, as in old prints
        for k in -4..=4 {
            let d = k as f32 * 0.08 * s;
            page.line(
                (x + d - 0.12 * s, y - 0.6 * d),
                (x + d + 0.12 * s, y - 0.6 * d),
                0.6 * s,
            );
        }
        let stem = x - 0.58 * s;
        page.line((stem, y), (stem, y + 3.4 * s), 0.12 * s);
        let flag = [(0.5, 0.2), (0.55, 0.9), (0.3, 1.5), (-0.55, 2.3)];
        for k in 0..flag.len() - 1 {
            let at = |(a, b): (f32, f32)| (x + a * s, y + b * s);
            page.line(at(flag[k]), at(flag[k + 1]), 0.14 * s);
        }
        let steps: Vec<(i32, StemDirection)> = notes(&page, 150.0..250.0).iter().map(|n| (n.0, n.2)).collect();
        assert_eq!(steps, [(-4, StemDirection::Down)]);
    }

    /// Step of a black head whose upper and lower part lie this far from the last ledger line towards the staff
    fn at_last_line(line: i32, parts: [f32; 2]) -> Vec<i32> {
        let mut page = Drawing::staff();
        let side = line.signum();
        for k in (6..=line.abs()).filter(|k| k % 2 == 0) {
            let y = page.y(k * side);
            page.line((172.0, y), (228.0, y), 0.12 * SPACING);
        }
        for part in parts {
            page.blot(200.0, page.y(line) + side as f32 * part * SPACING);
        }
        page.stem(200.0, line, 1.0, page.y(line - 8 * side));
        notes(&page, 150.0..250.0).iter().map(|n| n.0).collect()
    }

    #[test]
    fn tall_head_across_the_last_ledger_line() {
        assert_eq!(at_last_line(6, [0.0, 0.4]), [6]);
        assert_eq!(at_last_line(-10, [0.0, 0.4]), [-10]);
        // It ends at the line.
        assert_eq!(at_last_line(6, [0.5, 0.5]), [5]);
        assert_eq!(at_last_line(-10, [0.5, 0.5]), [-9]);
    }

    #[test]
    fn faded_end_of_a_ledger_line() {
        let fits = |end: f32, hollow: bool, gray: u8| {
            let mut page = Drawing::staff();
            let (y, s) = (page.y(-8), SPACING);
            for step in [-6, -8] {
                let ends = ((200.0 - 0.8 * s, page.y(step)), (200.0 + end * s, page.y(step)));
                page.pale(gray, |page| page.line(ends.0, ends.1, 2.0));
            }
            if hollow {
                page.ring(200.0, y);
            } else {
                page.blot(200.0, y);
            }
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let (x, y) = finder.staff.geometry.from_page(200.0, y);
            let hit = Hit {
                step: -8,
                x,
                y,
                score: 0.85,
            };
            finder.has_ledgers(&hit, &finder.normal)
        };
        assert!(fits(0.75, false, 120) && fits(0.75, true, 120));
        assert!(fits(0.64, false, 120));
        // Other heads and darker lines prove less, and one end is not enough.
        assert!(!fits(0.64, true, 120) && !fits(0.64, false, 0) && !fits(0.55, false, 120));
    }

    #[test]
    fn thick_ledger_line_beside_its_step() {
        for (step, off) in [(8i32, 0.25), (-8, -0.25)] {
            let mut page = Drawing::staff();
            let (s, side) = (SPACING, step.signum());
            let next = page.y(step - 2 * side);
            page.line((200.0 - s, next), (200.0 + s, next), 2.0);
            let y = page.y(step) + off * s;
            page.line((200.0 - 1.1 * s, y), (200.0 + 1.1 * s, y), 5.0);
            page.blot(200.0, page.y(step));
            page.stem(200.0, step, 1.0, page.y(step - 8 * side));
            let stem = if step > 0 {
                StemDirection::Down
            } else {
                StemDirection::Up
            };
            assert_eq!(notes(&page, 150.0..250.0), [(step, 4, stem)]);
        }
    }

    #[test]
    fn pale_half_note_right_below_a_black_head() {
        // The stem of the half note begins at the black head or below it.
        let steps = |begin: f32| -> Vec<i32> {
            let mut page = Drawing::staff();
            let s = SPACING;
            page.head(200.0, 0, 1.0);
            page.stem(200.0, 0, 1.0, page.y(7));
            page.pale(101, |page| page.ring(200.0, page.y(-2)));
            let (top, bottom) = (page.y(0) + begin * s, page.y(-8));
            page.line((200.0 - 0.55 * s, top), (200.0 - 0.55 * s, bottom), 3.0);
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let place = |x: f32, y: f32| finder.staff.geometry.from_page(x, y);
            let (x, y) = place(200.0, page.y(0));
            let black = Hit {
                step: 0,
                x,
                y,
                score: 0.85,
            };
            let chord = |side: f32, (top, bottom): (f32, f32), direction: StemDirection| {
                let ((x, top), (_, bottom)) = (place(200.0 + side * 0.55 * s, top), place(200.0, bottom));
                let tip = if direction == StemDirection::Up { top } else { bottom };
                let head = finder.note(&black, &finder.normal, Some(direction));
                (
                    Stem { x, top, bottom },
                    vec![NoteHead {
                        tip: Some((x, tip)),
                        ..head
                    }],
                )
            };
            let up = chord(1.0, (page.y(7), page.y(0)), StemDirection::Up);
            let mut chords = vec![up, chord(-1.0, (top, bottom), StemDirection::Down)];
            finder.halves_of_other_voice(&mut chords);
            chords[1].1.iter().map(|h| h.step).collect()
        };
        assert_eq!(steps(0.7), [-2]);
        assert_eq!(steps(0.0), [0]);
    }

    #[test]
    fn end_of_a_wide_half_note_is_no_small_head() {
        const HALF: [&str; 13] = [
            "..........############.",
            "........###############",
            ".....########.......###",
            "....######..........###",
            "...######...........###",
            "..########.........####",
            "#####..###############.",
            "####...........########",
            "..###.........######...",
            "..###.......#######....",
            "..####...#########.....",
            "...################....",
            ".....###########.......",
        ];
        // Size and step after a small head was found at the end of the stem
        let read = |black: bool, score: f32| {
            let mut page = Drawing::staff();
            let s = SPACING;
            if black {
                page.head(400.0, -4, 0.75);
            } else {
                page.symbol((6.5, &HALF), 400.0 - 0.3 * s, -4, 1.55);
            }
            let x = 400.0 + 0.45 * s;
            page.line((x, page.y(-4)), (x, page.y(2)), 3.0);
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let place = |x: f32, y: f32| finder.staff.geometry.from_page(x, y);
            let ((right, top), (_, bottom)) = (place(x, page.y(2)), place(x, page.y(-4)));
            let stem = Stem { x: right, top, bottom };
            let (x, y) = place(400.0, page.y(-4));
            let hit = Hit { step: -4, x, y, score };
            let small = finder.note(&hit, &finder.cue, Some(StemDirection::Up));
            let mut best = (score, vec![small]);
            finder.half_instead_of_small(&stem, &mut best);
            (best.1[0].size, best.1[0].step)
        };
        assert_eq!(read(false, 0.7), (1.0, -4));
        assert_eq!(read(true, 0.7), (0.75, -4));
        assert_eq!(read(false, 0.99), (0.75, -4));
    }

    #[test]
    fn stem_broken_at_each_head_of_a_chord() {
        // Rows where the stems of the heads end, from the lowest head on
        let ends = |second: f32| {
            let mut page = Drawing::staff();
            let (s, x) = (SPACING, 400.0 + 0.55 * SPACING);
            for step in [-6, -1, 4] {
                page.head(400.0, step, 1.0);
            }
            page.line((x, page.y(-6)), (x, page.y(8)), 3.0);
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let place = |x: f32, y: f32| finder.staff.geometry.from_page(x, y);
            let head = |step: i32, end: f32| {
                let (u, y) = place(400.0, page.y(step));
                let hit = Hit {
                    step,
                    x: u,
                    y,
                    score: 0.95,
                };
                let tip = Some(place(x, end));
                NoteHead {
                    tip,
                    ..finder.note(&hit, &finder.normal, Some(StemDirection::Up))
                }
            };
            let mut found = vec![
                head(-6, page.y(-1) + second * s),
                head(-1, page.y(4) - 1.3 * s),
                head(4, page.y(8)),
            ];
            finder.join_parts_of_stems(&mut found);
            let end = place(x, page.y(8)).1;
            found
                .iter()
                .map(|h| h.tip.is_some_and(|t| (t.1 - end).abs() < 1.0))
                .collect::<Vec<_>>()
        };
        assert_eq!(ends(0.6), [true, true, true]);
        // The stem of another voice ends before the head.
        assert_eq!(ends(1.2), [false, true, true]);
    }

    #[test]
    fn next_note_of_a_small_voice_is_small_as_well() {
        // The second head could be large; both stems have these lengths.
        let size = |lengths: [f32; 2], x: f32| {
            let mut page = Drawing::staff();
            for (x, size, length) in [(300.0, 0.7, lengths[0]), (x, 1.0, lengths[1])] {
                page.head(x, 1, size);
                page.stem(x, 1, size, page.y(1) + length * SPACING);
            }
            let (views, known) = (page.views(), Known::default());
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let mut heads = finder.find();
            heads.sort_by(|a, b| a.x.total_cmp(&b.x));
            assert_eq!(heads.len(), 2);
            for h in &mut heads {
                ((h.x, h.y), h.size) = (h.view, CUE_SIZE);
                h.tip = h.stem_end.map(|(x, y)| finder.staff.geometry.from_page(x, y));
            }
            finder.without_single_small(&mut heads, &[]);
            assert_eq!(heads[0].size, CUE_SIZE);
            heads[1].size
        };
        assert_eq!(size([2.8, 2.8], 420.0), CUE_SIZE);
        // Another length, the usual length, and too far away
        assert_eq!(size([2.4, 2.9], 420.0), 1.0);
        assert_eq!(size([3.5, 3.5], 420.0), 1.0);
        assert_eq!(size([2.8, 2.8], 500.0), 1.0);
    }

    #[test]
    fn heads_of_a_chord_are_placed_on_their_ledger_lines() {
        // How far the outer head of a chord moves if the line at its step lies there, in staff spacings
        let moved = |right: f32, left: f32, rough: bool| {
            let mut page = Drawing::staff();
            let (x, s) = (300.0, SPACING);
            page.stem(x, 6, 1.0, page.y(14));
            page.blot(x, page.y(8) + left * s);
            page.line((x - 1.2 * s, page.y(6)), (x + 1.2 * s, page.y(6)), 2.0);
            for (side, away) in [(-1.0, left), (1.0, right)] {
                let y = page.y(8) + away * s;
                let end = if rough && side < 0.0 { 0.82 } else { 1.2 };
                page.line((x + 0.6 * side * s, y), (x + end * side * s, y), 2.0);
            }
            // A curve at one side, and the other one is short
            if rough {
                let y = page.y(8) - 0.65 * s;
                page.line((x + 0.7 * s, y), (x + 1.2 * s, y), 5.0);
            }
            let views = page.views();
            let known = Known::default();
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let mut heads: Vec<NoteHead> = [6, 8]
                .iter()
                .map(|&step| {
                    let (u, y) = views[0].geometry.from_page(x, page.y(step));
                    let hit = Hit {
                        step,
                        x: u,
                        y,
                        score: 0.9,
                    };
                    let head = finder.note(&hit, &finder.normal, Some(StemDirection::Up));
                    NoteHead {
                        x,
                        y: page.y(step),
                        ..head
                    }
                })
                .collect();
            settle(&mut heads, &views);
            assert!((heads[0].y - page.y(6)).abs() < 0.1 * s);
            (heads[1].y - page.y(8)) / s
        };
        assert!((moved(0.4, 0.4, false) - 0.4).abs() < 0.1);
        assert!((moved(0.4, 0.4, true) - 0.4).abs() < 0.1);
        assert_eq!(moved(0.1, 0.1, false), 0.0);
        // Another line, and one that is on one side only
        assert_eq!(moved(0.7, 0.7, false), 0.0);
        assert_eq!(moved(0.4, -0.1, false), 0.0);
    }

    #[test]
    fn head_read_between_two_lines_is_placed_on_its_own() {
        let mut page = Drawing::staff();
        let (x, s) = (300.0, SPACING);
        page.head(x, 6, 1.0);
        page.line((x - 1.2 * s, page.y(6)), (x + 1.2 * s, page.y(6)), 2.0);
        // With another one of the chord, the ink says nothing.
        page.head(x, 8, 1.0);
        page.stem(x, 6, 1.0, page.y(14));
        let views = page.views();
        let mut heads = detect_heads(&views, &Known::default());
        assert_eq!(heads.len(), 2);
        let own = heads.iter().position(|h| h.step == 6).unwrap();
        (heads[own].y, heads[own].view.1) = (page.y(5), views[0].step_y(5));
        settle(&mut heads, &views);
        assert!((heads[own].y - page.y(6)).abs() < 0.1 * s);
    }

    #[test]
    fn head_that_only_touches_its_ledger_line_is_one_step_further() {
        // Step and height above the line of a head read on the second ledger line, if it is drawn so far above it
        let read = |up: f32| {
            let mut page = Drawing::staff();
            let (x, s) = (300.0, SPACING);
            for step in [6, 8] {
                page.line((x - 1.2 * s, page.y(step)), (x + 1.2 * s, page.y(step)), 2.0);
            }
            page.blot(x, page.y(8) - up * s);
            // Next to another head, the ink says nothing.
            page.blot(x + 1.3 * s, page.y(8) + 0.5 * s);
            let views = page.views();
            let known = Known::default();
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let mut heads: Vec<NoteHead> = [(0.0, 8), (1.3, 7)]
                .iter()
                .map(|&(right, step)| {
                    let place = (x + right * s, page.y(9));
                    let (u, y) = views[0].geometry.from_page(place.0, place.1);
                    let hit = Hit {
                        step,
                        x: u,
                        y,
                        score: 0.9,
                    };
                    let head = finder.note(&hit, &finder.normal, Some(StemDirection::Down));
                    NoteHead {
                        x: place.0,
                        y: place.1,
                        ..head
                    }
                })
                .collect();
            heads[1].view.1 += finder.s;
            settle(&mut heads, &views);
            (heads[0].step, ((page.y(8) - heads[0].y) / s * 10.0).round() / 10.0)
        };
        assert_eq!(read(0.0), (8, 0.0));
        assert_eq!(read(0.55), (9, 0.5));
    }

    #[test]
    fn stem_ends_before_the_letters_above_it() {
        // Length of a stem in staff spacings that goes on after 3.2, with a cross stroke there and maybe a letter beside it
        let length = |letter: bool, value: u32| {
            let mut page = Drawing::staff();
            let (x, s) = (200.0, SPACING);
            let y = page.y(-2);
            page.stem(x, -2, 1.0, y - 4.7 * s);
            page.blot(x, y);
            let side = x + 0.55 * s;
            page.line((side - 0.5 * s, y - 3.4 * s), (side + 0.5 * s, y - 3.4 * s), 3.0);
            if letter {
                page.line((side + 0.45 * s, y - 3.4 * s), (side + 0.45 * s, y - 4.7 * s), 3.0);
            }
            let views = page.views();
            let mut heads = detect_heads(&views, &Known::default());
            assert_eq!(heads.len(), 1);
            heads[0].value = value;
            end_stems_at_letters(&mut heads, &views);
            let end = heads[0].stem_end.unwrap().1;
            assert!((views[0].geometry.to_page(x, heads[0].tip.unwrap().1).1 - end).abs() < 1.0);
            (heads[0].y - end) / s
        };
        assert!((length(true, 4) - 3.3).abs() < 0.2, "{}", length(true, 4));
        assert!((length(false, 4) - 4.7).abs() < 0.2);
        // Flags are at the end of the stem.
        assert!((length(true, 8) - 4.7).abs() < 0.2);
    }

    #[test]
    fn stem_ends_before_a_stroke_beside_it() {
        // Length of a stem that ends after 3.4, where the l of a word begins this far to the right. Another letter follows.
        let length = |aside: f32| {
            let mut page = Drawing::staff();
            let s = SPACING;
            let y = page.y(-2);
            let side = page.stem(200.0, -2, 1.0, y - 3.4 * s);
            page.blot(200.0, y);
            page.line((side + aside * s, y - 3.4 * s), (side + aside * s, y - 5.0 * s), 3.0);
            page.line((side + 0.5 * s, y - 4.0 * s), (side + 0.5 * s, y - 5.0 * s), 3.0);
            let views = page.views();
            let mut heads = detect_heads(&views, &Known::default());
            assert_eq!(heads.len(), 1);
            heads[0].value = 4;
            let tip = heads[0].tip.unwrap();
            heads[0].tip = Some((tip.0, tip.1.min(heads[0].view.1 - 4.7 * views[0].spacing)));
            end_stems_at_letters(&mut heads, &views);
            (heads[0].y - heads[0].stem_end.unwrap().1) / s
        };
        assert!((length(0.2) - 3.4).abs() < 0.15, "{}", length(0.2));
        assert!((length(0.0) - 4.0).abs() < 0.15, "{}", length(0.0));
    }

    #[test]
    fn white_between_a_black_head_and_its_dot_is_no_half_note() {
        let views = Drawing::staff().views();
        let known = Known::default();
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        // Is there still a hollow head so far behind a black one with a stem down?
        let stays = |away: f32, direction: StemDirection, black: HeadKind| {
            let chord = |x: f32, direction: StemDirection, value: HeadKind| {
                let hit = Hit {
                    step: 5,
                    x,
                    y: views[0].step_y(5),
                    score: 0.95,
                };
                let head = NoteHead {
                    kind: vec![Candidate { value, p: 1.0 }],
                    tip: Some((x, views[0].step_y(-2))),
                    ..finder.note(&hit, &finder.normal, Some(direction))
                };
                let (top, bottom) = (hit.y, views[0].step_y(-2));
                (Stem { x, top, bottom }, vec![head])
            };
            let first = chord(300.0, StemDirection::Down, black);
            let mut chords = vec![first, chord(300.0 + away * finder.s, direction, HeadKind::Hollow)];
            finder.without_whites_before_dots(&mut chords);
            assert_eq!(chords[0].1.len(), 1);
            !chords[1].1.is_empty()
        };
        assert!(!stays(0.7, StemDirection::Down, HeadKind::Filled));
        // Two voices, two notes, and two half notes
        assert!(stays(0.7, StemDirection::Up, HeadKind::Filled));
        assert!(stays(1.4, StemDirection::Down, HeadKind::Filled));
        assert!(stays(0.7, StemDirection::Down, HeadKind::Hollow));
    }

    /// Place of the stem, step of the head, direction, upper and lower end of the stem, kind and score.
    type HeadOnStem = (f32, i32, StemDirection, [f32; 2], HeadKind, f32);

    fn chords_of(finder: &StaffFinder, all: &[HeadOnStem]) -> Vec<Chord> {
        let y = |step: f32| finder.staff.step_y(0) - step * 0.5 * finder.s;
        let chord = |&(x, step, direction, [upper, lower], value, score): &(f32, i32, _, [f32; 2], HeadKind, f32)| {
            let x = 300.0 + x * finder.s;
            let side = if direction == StemDirection::Up { -0.55 } else { 0.55 } * finder.s;
            let hit = Hit {
                step,
                x: x + side,
                y: y(step as f32),
                score,
            };
            let (top, bottom) = (y(upper), y(lower));
            let end = if direction == StemDirection::Up { top } else { bottom };
            let head = NoteHead {
                kind: vec![Candidate { value, p: 1.0 }],
                tip: Some((x, end)),
                ..finder.note(&hit, &finder.normal, Some(direction))
            };
            (Stem { x, top, bottom }, vec![head])
        };
        all.iter().map(chord).collect()
    }

    #[test]
    fn outer_side_of_a_flag_is_no_stem() {
        use HeadKind::{Filled, Hollow};
        use StemDirection::{Down, Up};
        let views = Drawing::staff().views();
        let known = Known::default();
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        // Is there still a head at the second stroke, this far behind the stem of a black head?
        let stays =
            |note: (i32, StemDirection, [f32; 2]), away: f32, other: (i32, StemDirection, [f32; 2]), value, score| {
                let first = (0.0, note.0, note.1, note.2, Filled, 0.97);
                let mut chords = chords_of(&finder, &[first, (away, other.0, other.1, other.2, value, score)]);
                finder.without_heads_in_flags(&mut chords);
                assert_eq!(chords[0].1.len(), 1);
                !chords[1].1.is_empty()
            };
        // Two flags at a stem down are black where they begin, and the end of the flags touches the head.
        let down = (1, Down, [1.5, -5.8]);
        assert!(!stays(down, 1.0, (-4, Up, [1.8, -4.8]), Filled, 0.87));
        // The stem of a real note goes on beyond the head.
        assert!(stays(down, 1.0, (-4, Up, [3.0, -4.8]), Filled, 0.87));
        assert!(stays(down, 1.8, (-4, Up, [1.8, -4.8]), Filled, 0.87));
        // The white between a flag at a stem up and a barline
        let up = (-5, Up, [2.0, -5.0]);
        assert!(!stays(up, 0.8, (-1, Down, [0.5, -4.0]), Hollow, 0.95));
        assert!(stays(up, 0.8, (-1, Down, [0.5, -8.0]), Hollow, 0.95));
        assert!(stays(up, 0.8, (-1, Down, [0.5, -4.0]), Filled, 0.95));
        assert!(stays(up, 1.8, (-1, Down, [0.5, -4.0]), Hollow, 0.95));
    }

    #[test]
    fn flag_at_the_stem_of_a_single_note_is_no_head() {
        // Steps that are left of a perfect head at the beginning of a stem and another one, whose rest of the stem is so long
        let steps = |first: f32, step: i32, score: f32, rest: f32| {
            let hit = |step: i32, y: f32, score: f32| Hit {
                step,
                x: 300.0,
                y,
                score,
            };
            let y = 100.0 + (5 - step) as f32 * 10.0;
            let heads = vec![hit(5, 100.0, first), hit(step, y, score)];
            let left = without_flag(heads, y + rest * 20.0, 20.0);
            left.iter().map(|h| h.step).collect::<Vec<_>>()
        };
        assert_eq!(steps(0.99, 1, 0.85, 1.9), [5]);
        assert_eq!(steps(0.99, 1, 0.9, 1.4), [5]);
        // Chords
        assert_eq!(steps(0.99, 1, 0.85, 2.5), [5, 1]);
        assert_eq!(steps(0.99, 1, 0.9, 1.9), [5, 1]);
        assert_eq!(steps(0.99, 3, 0.85, 1.9), [5, 3]);
        assert_eq!(steps(0.9, 1, 0.85, 1.9), [5, 1]);
    }

    #[test]
    fn flag_is_no_small_head_at_the_other_end() {
        // A worn head and a stem with something like a small head this far below its end
        let read = |away: i32| {
            let mut page = Drawing::staff();
            let (x, s) = (600.0, SPACING);
            page.worn_head(x, -5);
            let side = page.stem(x, -5, 1.0, page.y(2));
            page.head(side + 0.41 * s, 2 - 2 * away, 0.75);
            let views = page.views();
            let known = Known::default();
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let at = views[0].geometry.from_page(side, page.y(-1)).0;
            let stem = finder.strokes().into_iter().find(|m| (m.x - at).abs() < 0.2 * finder.s);
            let stem = stem.unwrap();
            let heads = finder.heads_on(&stem);
            (heads[0].step, heads[0].size)
        };
        assert_eq!(read(1), (-5, 1.0));
        assert_eq!(read(0), (2, 0.75));
    }

    #[test]
    fn stroke_of_a_flat_behind_a_head_is_no_stem() {
        let stems = |flat: bool| {
            let mut page = Drawing::staff();
            let view = page.views().remove(0);
            let (x, s) = (view.geometry.to_page(300.0, view.step_y(0)).0, SPACING);
            page.head(x, -1, 1.0);
            page.line((x - 0.55 * s, page.y(-1)), (x - 0.55 * s, page.y(-9)), 3.0);
            if flat {
                page.sign(AccidentalKind::Flat, x + 0.95 * s, 1, 1.0);
            } else {
                page.stem(x, -1, 1.0, page.y(6));
            }
            let views = page.views();
            let known = Known::default();
            let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
            let all = [
                (-0.55, -1, StemDirection::Down, [-1.0, -9.0], HeadKind::Filled, 0.97),
                (
                    0.55,
                    -1,
                    StemDirection::Up,
                    [if flat { 4.9 } else { 6.0 }, -1.0],
                    HeadKind::Filled,
                    0.97,
                ),
                (1.7, 1, StemDirection::Down, [1.0, -7.0], HeadKind::Filled, 0.97),
            ];
            let mut chords = chords_of(&finder, &all);
            finder.without_strokes_of_flats(&mut chords);
            let left = chords[..2].iter().flat_map(|c| &c.1).map(|h| h.stem.unwrap());
            left.collect::<Vec<_>>()
        };
        assert_eq!(stems(false), [StemDirection::Down, StemDirection::Up]);
        assert_eq!(stems(true), [StemDirection::Down]);
    }

    #[test]
    fn head_whose_stem_is_the_side_of_a_flag() {
        use HeadKind::Filled;
        use StemDirection::{Down, Up};
        let views = Drawing::staff().views();
        let known = Known::default();
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        // The stem of the second head stands so far beside the other one and ends at this step.
        let in_flag = |away: f32, end: f32, step: i32| {
            let all = [
                (0.0, 1, Down, [1.0, -6.6], Filled, 0.99),
                (away, step, Up, [end, step as f32], Filled, 0.94),
            ];
            let chords = chords_of(&finder, &all);
            is_in_flag(&chords[1].1[0], &chords[0].1[0], finder.s)
        };
        assert!(in_flag(0.95, -0.5, -4));
        assert!(!in_flag(0.95, 3.0, -4));
        assert!(!in_flag(1.6, -0.5, -4));
        assert!(!in_flag(0.95, -0.5, -9));
    }

    #[test]
    fn white_between_two_beams_is_no_whole_note() {
        use StemDirection::{Down, Up};
        let views = Drawing::staff().views();
        let known = Known::default();
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        let hit = Hit {
            step: 1,
            x: 300.0,
            y: views[0].step_y(1),
            score: 0.89,
        };
        let whole = finder.note(&hit, &finder.normal, None);
        let between = |[a, b]: [(f32, i32, StemDirection, [f32; 2]); 2]| {
            let all = [a, b].map(|(x, step, direction, ends)| (x, step, direction, ends, HeadKind::Filled, 0.97));
            let found: Vec<NoteHead> = chords_of(&finder, &all).into_iter().flat_map(|c| c.1).collect();
            finder.is_between_beams(&whole, &found)
        };
        let up = |x: f32| (x, -4, Up, [2.0, -4.0]);
        assert!(between([up(-1.0), up(0.9)]));
        assert!(between([(-1.0, 6, Down, [6.0, 0.0]), (0.9, 6, Down, [6.0, 0.0])]));
        // Of two voices, too far away, and stems that end before it
        assert!(!between([up(-1.0), (0.9, 6, Down, [6.0, 0.0])]));
        assert!(!between([up(-1.0), up(2.0)]));
        assert!(!between([(-1.0, -9, Up, [-3.0, -9.0]), (0.9, -9, Up, [-3.0, -9.0])]));
    }

    #[test]
    fn heads_without_stems_at_both_ends_of_a_beam_in_a_small_photo() {
        let s = SPACING;
        // Two notes under or above a beam, of which those at `lost` have no stem
        let found = |up: bool, lost: &[usize]| {
            let mut page = Drawing::staff();
            let (step, end) = if up { (-1, 6) } else { (1, -6) };
            let y = page.y(end);
            let xs = [600.0, 690.0];
            let side = if up { 0.55 * s } else { -0.55 * s };
            for (i, x) in xs.into_iter().enumerate() {
                page.head(x, step, 1.0);
                if !lost.contains(&i) {
                    page.stem(x, step, 1.0, y);
                }
            }
            page.line((xs[0] + side, y), (xs[1] + side, y), 0.5 * s);
            let small = detect_heads(&page.small_views(), &Known::default());
            let worn = Known {
                broken: true,
                ..Known::default()
            };
            let worn = detect_heads(&page.views(), &worn);
            [small, worn].map(|heads| heads.iter().map(|h| (h.step, h.stem)).collect::<Vec<_>>())
        };
        for up in [true, false] {
            let note = (
                if up { -1 } else { 1 },
                Some(if up { StemDirection::Up } else { StemDirection::Down }),
            );
            for lost in [&[][..], &[0], &[1]] {
                assert_eq!(found(up, lost), [[note; 2]; 2].map(Vec::from), "{up} {lost:?}");
            }
        }
    }

    #[test]
    fn end_of_a_beam_in_a_small_photo_is_no_head() {
        let s = SPACING;
        let mut page = Drawing::staff();
        for x in [600.0, 690.0] {
            page.head(x, -7, 1.0);
            page.stem(x, -7, 1.0, page.y(0));
        }
        let (stem, y) = (600.0 + 0.55 * s, page.y(0) + 0.25 * s);
        page.line((stem, y), (690.0 + 0.55 * s, y), 0.5 * s);
        // Something like a second beam below the left end of the first one
        page.line((stem + 0.1 * s, y + 2.5 * s), (stem + 1.8 * s, y + 2.5 * s), 0.4 * s);
        let heads = detect_heads(&page.small_views(), &Known::default());
        assert!(heads.iter().all(|h| h.step == -7), "{heads:?}");
    }

    #[test]
    fn single_head_under_the_end_of_a_line_has_no_beam() {
        let mut page = Drawing::staff();
        page.head(600.0, -1, 1.0);
        page.line((600.0 + 0.55 * SPACING, page.y(6)), (900.0, page.y(6)), 0.5 * SPACING);
        let known = Known {
            broken: true,
            ..Known::default()
        };
        let heads = detect_heads(&page.views(), &known);
        assert!(heads.iter().all(|h| h.tip.is_none()), "{heads:?}");
    }

    /// The end of a short second beam next to the other one
    #[test]
    fn end_of_a_beam_is_no_head_with_a_broken_stem() {
        let s = SPACING;
        let heads = |short: bool| {
            let mut page = Drawing::staff();
            let stem = |x: f32| x - 0.55 * s;
            for x in [500.0, 700.0] {
                page.head(x, 6, 1.0);
                page.stem(x, 6, 1.0, page.y(-1));
            }
            let y = page.y(-1);
            page.line((stem(500.0), y + 0.4 * s), (stem(700.0), y - 0.2 * s), 0.5 * s);
            if short {
                let (x, y) = (stem(700.0), page.y(1));
                page.line((x - 0.9 * s, y + 0.2 * s), (x, y - 0.2 * s), 0.7 * s);
            }
            let heads = detect_heads(&page.views_with(11.4), &Known::default());
            heads.iter().map(|h| (h.step, h.stem)).collect::<Vec<_>>()
        };
        let both = [(6, Some(StemDirection::Down)); 2];
        assert_eq!(heads(false), both);
        assert_eq!(heads(true), both);
    }
}

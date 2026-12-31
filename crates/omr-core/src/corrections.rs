//! Corrections by hand for every step of the recognition.
//!
//! A correction refers to a place on the page, not to the number of a symbol. It is applied right after the step
//! it belongs to, so the later steps build on it, and it stays valid when an earlier step is corrected as well.

use crate::accidentals::{Accidental, AccidentalKind};
use crate::articulations::{Articulation, ArticulationKind};
use crate::barlines::{Barline, BarlineKind, measure_index};
use crate::binarize::BinaryImage;
use crate::breaths::BREATH;
use crate::chords::{ChordSymbol, typed_chord};
use crate::curves::{Curve, CurveKind, drawn};
use crate::directions::Direction;
use crate::dynamics::Dynamic;
use crate::endings::Ending;
use crate::fingerings::{Fingering, in_order};
use crate::graces::Grace;
use crate::hairpins::{Hairpin, HairpinKind};
use crate::heads::{Candidate, HeadKind, NoteHead, StemDirection};
use crate::jumps::{Jump, JumpKind};
use crate::key_changes::KeyChange;
use crate::lyrics::{Syllabic, Syllable};
use crate::octaves::OctaveLine;
use crate::pedals::{PEDAL, PedalLine, RELEASE};
use crate::prose::{TextKind, TextLine, creators};
use crate::rests::Rest;
use crate::signatures::{Clef, ClefSign, Meter, MeterSymbol};
use crate::staff::{LINES, Polyline, Staff, snap_staff};
use crate::symbols::CleanStaff;
use crate::systems::{System, continued};
use crate::trill_lines::TrillLine;
use crate::verse_numbers::VerseNumber;
use serde::{Deserialize, Serialize};

/// Point on the page. For symbols on a staff, `y` is the height of its middle line at `x`.
pub type Point = (f32, f32);

/// Removes, replaces or adds a symbol.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Change<T> {
    /// Center of the recognized symbol that is replaced or removed.
    pub at: Option<Point>,
    pub new: Option<T>,
}

/// Both ends of a staff as (x, y of the top line, y of the bottom line).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StaffFrame {
    pub left: (f32, f32, f32),
    pub right: (f32, f32, f32),
    /// Only the middle line is printed. None: like before, or five lines in a new staff
    pub single: Option<bool>,
}

/// How a staff belongs to the next one below.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Joint {
    Separate,
    /// Played at the same time by another instrument.
    System,
    /// Same instrument, such as a piano.
    Part,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AccidentalAt {
    pub on: Point,
    pub step: i32,
    pub kind: AccidentalKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RestAt {
    pub on: Point,
    pub step: i32,
    pub value: u32,
    pub dots: u32,
    /// One of three in the time of two.
    pub triplet: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DynamicAt {
    pub on: Point,
    /// Height of the mark itself.
    pub y: f32,
    pub mark: String,
}

/// Words beside a staff.
#[derive(Clone, Debug, PartialEq)]
pub struct DirectionAt {
    pub on: Point,
    /// Height of the middle of the words, which tells whether they stand above or below the staff.
    pub y: f32,
    pub text: String,
    /// A rehearsal mark
    pub framed: bool,
}

/// Articulation or fermata of the closest note or rest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArticulationAt {
    /// Place of the note on the middle line of its staff.
    pub on: Point,
    /// Height of the mark itself, which tells whether it stands above or below the note.
    pub y: f32,
    pub kind: ArticulationKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FingeringAt {
    /// Center of the head of its note
    pub on: Point,
    /// Center of the digit
    pub place: Point,
    /// 1 to 5
    pub digit: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoteAt {
    pub on: Point,
    pub step: i32,
    pub value: u32,
    pub dots: u32,
    pub stem: Option<StemDirection>,
    /// Beam to the next note.
    pub beam: bool,
    /// Small print.
    pub cue: bool,
    /// One of three notes in the time of two.
    pub triplet: bool,
    pub grace: Option<Grace>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurveAt {
    pub kind: CurveKind,
    pub dashed: bool,
    /// `None`: on the side away from the stem.
    pub above: Option<bool>,
    /// Centers of the first and the last head.
    pub from: Point,
    pub to: Point,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HairpinAt {
    pub on: Point,
    pub kind: HairpinKind,
    /// Left and right end of the line in its middle.
    pub from: Point,
    pub to: Point,
}

/// Line that moves notes by an octave.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OctaveAt {
    /// Any point on the staff of these notes.
    pub on: Point,
    /// Above the notes, for an octave up
    pub above: bool,
    pub from: Point,
    pub to: Point,
}

/// Bracket below the staff as long as the pedal is pressed.
#[derive(Clone, Debug, PartialEq)]
pub struct PedalAt {
    /// Any point on the staff
    pub on: Point,
    pub from: Point,
    pub to: Point,
    /// Where the pedal is released for a moment
    pub changes: Vec<f32>,
    /// Otherwise it goes on from the line before.
    pub opens: bool,
    /// Otherwise it goes on in the next line.
    pub closes: bool,
}

/// Wavy line behind a trill.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrillLineAt {
    /// Any point on the staff
    pub on: Point,
    pub from: Point,
    pub to: Point,
    /// Otherwise it goes on from the line before.
    pub opens: bool,
    /// Otherwise it goes on in the next line.
    pub closes: bool,
}

/// Bracket above the measures of an ending.
#[derive(Clone, Debug, PartialEq)]
pub struct EndingAt {
    /// Any point on the staff below it.
    pub on: Point,
    pub numbers: Vec<u32>,
    /// Both ends of the line.
    pub from: Point,
    pub to: Point,
    /// It does not go on from the line before.
    pub begins: bool,
    /// It does not go on in the next line, and has a hook at its end.
    pub closed: bool,
}

/// Sign or words that tell where to go on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JumpAt {
    pub on: Point,
    /// Height of the sign itself.
    pub y: f32,
    pub kind: JumpKind,
}

/// Syllable of the lyrics below a note.
#[derive(Clone, Debug, PartialEq)]
pub struct SyllableAt {
    /// Place of the note on the middle line of its staff.
    pub on: Point,
    /// From 0
    pub verse: usize,
    pub text: String,
    /// The number of the verse in front of it, as in "1."
    pub number: Option<String>,
    /// The word goes on with the next syllable.
    pub hyphen: bool,
    /// Does a line behind it show how long it is held? `None`: if there is one in the image
    pub held: Option<bool>,
}

/// Chord symbol above a staff.
#[derive(Clone, Debug, PartialEq)]
pub struct ChordAt {
    /// Where it belongs, on the middle line of the staff below it.
    pub on: Point,
    /// Center of the symbol in the image, `None` if it is not there.
    pub place: Option<Point>,
    /// Any text, but only chord symbols become harmonies.
    pub text: String,
}

/// Another clef within a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClefAt {
    /// On the middle line of the staff.
    pub on: Point,
    pub clef: ClefSign,
}

/// Line of text that is not sung, with its center
#[derive(Clone, Debug, PartialEq)]
pub struct TextAt {
    pub on: Point,
    pub text: String,
    pub kind: TextKind,
    pub verse: Option<u32>,
}

/// What belongs to the whole piece. By hand, only the texts that replace those of the page.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Titles {
    pub title: String,
    pub composer: String,
    pub lyricist: String,
    pub arranger: String,
    /// Names of the instruments.
    pub parts: Vec<String>,
}

/// All corrections of a page. Those of the same kind are applied in their order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Corrections {
    pub staves: Vec<Change<StaffFrame>>,
    pub joints: Vec<(Point, Joint)>,
    pub barlines: Vec<Change<(Point, BarlineKind)>>,
    /// Those at the start of the lines.
    pub clefs: Vec<(Point, ClefSign)>,
    pub clef_changes: Vec<Change<ClefAt>>,
    /// Number of sharps for the system at the point, negative for flats.
    pub keys: Vec<(Point, i32)>,
    /// Keys from a measure on, with a point in it on the middle line of a staff.
    pub key_changes: Vec<Change<(Point, i32)>>,
    /// `Some(None)`: there is no time signature.
    pub meter: Option<Option<(u32, u32, Option<MeterSymbol>)>>,
    pub accidentals: Vec<Change<AccidentalAt>>,
    pub rests: Vec<Change<RestAt>>,
    pub dynamics: Vec<Change<DynamicAt>>,
    pub articulations: Vec<Change<ArticulationAt>>,
    /// `at` is the middle, see [`Hairpin::middle`].
    pub hairpins: Vec<Change<HairpinAt>>,
    /// `at` is the middle, see [`OctaveLine::middle`].
    pub octaves: Vec<Change<OctaveAt>>,
    /// `at` is the middle, see [`PedalLine::middle`].
    pub pedal_lines: Vec<Change<PedalAt>>,
    /// `at` is the middle, see [`TrillLine::middle`].
    pub trill_lines: Vec<Change<TrillLineAt>>,
    pub endings: Vec<Change<EndingAt>>,
    pub jumps: Vec<Change<JumpAt>>,
    pub notes: Vec<Change<NoteAt>>,
    /// `at` is the middle of the curve, see [`Curve::middle`].
    pub curves: Vec<Change<CurveAt>>,
    pub lyrics: Vec<Change<SyllableAt>>,
    pub chords: Vec<Change<ChordAt>>,
    pub directions: Vec<Change<DirectionAt>>,
    pub texts: Vec<Change<TextAt>>,
    pub fingerings: Vec<Change<FingeringAt>>,
    pub titles: Titles,
}

/// `distance`: from the place of a change to a symbol; at most 1 for the symbol that is meant.
/// `make`: creates the new symbol, given the replaced one and the others.
/// `clash`: symbols that cannot exist beside a new one.
fn apply<S, T>(
    items: &mut Vec<S>,
    changes: &[Change<T>],
    distance: impl Fn(&S, Point) -> f32,
    make: impl Fn(Option<&S>, &T, &[S]) -> Option<S>,
    clash: impl Fn(&S, &S) -> bool,
) {
    for change in changes {
        let place = change.at.and_then(|p| {
            let all = items.iter().map(|s| distance(s, p)).enumerate();
            all.filter(|(_, d)| *d <= 1.0).min_by(|a, b| a.1.total_cmp(&b.1))
        });
        let old = place.map(|(i, _)| items.remove(i));
        if let Some(new) = change.new.as_ref().and_then(|n| make(old.as_ref(), n, items)) {
            items.retain(|other| !clash(&new, other));
            items.push(new);
        }
    }
}

/// Was the symbol at this place removed or replaced by hand? For symbols that are only found in later steps.
pub(crate) fn is_removed<T>(changes: &[Change<T>], (x, y): Point, reach: f32) -> bool {
    let mut places = changes.iter().filter_map(|c| c.at);
    places.any(|p| (x - p.0).hypot(y - p.1) <= reach)
}

/// Staff whose middle line is closest to the point.
fn staff_at<'a>(staves: impl Iterator<Item = &'a Staff>, (x, y): Point) -> Option<usize> {
    let distance = |s: &Staff| (s.center_y(x) - y).abs() + (s.x0 - x).max(x - s.x1).max(0.0);
    let all = staves.enumerate().map(|(i, s)| (i, distance(s)));
    all.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
}

fn on_view(views: &[CleanStaff], p: Point) -> Option<usize> {
    staff_at(views.iter().map(|v| &v.staff), p)
}

pub(crate) fn staves(staves: &mut Vec<Staff>, changes: &[Change<StaffFrame>], image: &BinaryImage) {
    let middle = |s: &Staff| s.center_y((s.x0 + s.x1) / 2.0);
    let distance = |s: &Staff, (x, y): Point| {
        let beside = (s.x0 - x).max(x - s.x1).max(0.0);
        ((s.center_y(x) - y).abs() + beside) / (2.0 * s.spacing_at(x))
    };
    let make = |old: Option<&Staff>, frame: &StaffFrame, _: &[Staff]| {
        let (l, r) = (frame.left, frame.right);
        let valid = r.0 - l.0 > 1.0 && l.2 - l.1 > 4.0 && r.2 - r.1 > 4.0;
        // New staves are drawn roughly; the lines in the image are more exact.
        valid.then(|| match old {
            Some(staff) => framed(staff, frame),
            None if frame.single == Some(true) => straight(frame),
            None => snap_staff(image, frame).unwrap_or_else(|| straight(frame)),
        })
    };
    let overlap = |a: &Staff, b: &Staff| {
        let (lo, hi) = (a.x0.max(b.x0), a.x1.min(b.x1));
        let x = (lo + hi) / 2.0;
        lo < hi && (a.center_y(x) - b.center_y(x)).abs() < 2.0 * a.spacing_at(x)
    };
    apply(staves, changes, distance, make, overlap);
    staves.sort_by(|a, b| middle(a).total_cmp(&middle(b)));
}

pub(crate) fn straight(frame: &StaffFrame) -> Staff {
    let (l, r) = (frame.left, frame.right);
    let line = |k: usize| {
        let y = |end: (f32, f32, f32)| end.1 + (end.2 - end.1) * k as f32 / (LINES - 1) as f32;
        Polyline {
            points: vec![(l.0, y(l)), (r.0, y(r))],
        }
    };
    let spacing = |end: (f32, f32, f32)| (end.0, (end.2 - end.1) / (LINES - 1) as f32);
    Staff {
        lines: std::array::from_fn(line),
        spacing: vec![spacing(l), spacing(r)],
        x0: l.0,
        x1: r.0,
        thickness: 0.12 * spacing(l).1,
        confidence: 1.0,
        single: frame.single.unwrap_or(false),
    }
}

/// Moves the ends of a staff, which keeps its curl.
fn framed(staff: &Staff, frame: &StaffFrame) -> Staff {
    let (l, r) = (frame.left, frame.right);
    let shift = |t: f32, x: f32| {
        let at = |end: (f32, f32, f32)| {
            let top = end.1 - staff.lines[0].y_at(end.0);
            let bottom = end.2 - staff.lines[LINES - 1].y_at(end.0);
            top + (bottom - top) * t
        };
        at(l) + (at(r) - at(l)) * (x - l.0) / (r.0 - l.0)
    };
    let n = ((r.0 - l.0) / staff.spacing_at(l.0).max(4.0)).ceil().max(1.0) as usize;
    let xs: Vec<f32> = (0..=n).map(|i| l.0 + (r.0 - l.0) * i as f32 / n as f32).collect();
    let line = |k: usize| {
        let t = k as f32 / (LINES - 1) as f32;
        Polyline {
            points: xs.iter().map(|&x| (x, staff.lines[k].y_at(x) + shift(t, x))).collect(),
        }
    };
    let mut out = Staff {
        lines: std::array::from_fn(line),
        x0: l.0,
        x1: r.0,
        single: frame.single.unwrap_or(staff.single),
        ..staff.clone()
    };
    out.spacing = xs.iter().map(|&x| (x, out.spacing_at(x))).collect();
    out
}

pub(crate) fn systems(systems: &mut Vec<System>, joints: &[(Point, Joint)], staves: &[Staff]) {
    if joints.is_empty() || staves.is_empty() {
        return;
    }
    let mut all: Vec<Joint> = (1..staves.len())
        .map(|i| {
            let both = |r: &std::ops::Range<usize>| r.contains(&(i - 1)) && r.contains(&i);
            match systems.iter().find(|s| both(&s.staves)) {
                Some(s) if s.parts.iter().any(both) => Joint::Part,
                Some(_) => Joint::System,
                None => Joint::Separate,
            }
        })
        .collect();
    for (p, joint) in joints {
        if let Some(j) = staff_at(staves.iter(), *p).and_then(|i| all.get_mut(i)) {
            *j = *joint;
        }
    }
    *systems = System::from_joints(&all);
}

/// Barlines go through all staves of a system.
pub(crate) fn barlines(
    barlines: &mut Vec<Barline>,
    changes: &[Change<(Point, BarlineKind)>],
    views: &[CleanStaff],
    systems: &[System],
) {
    for change in changes {
        let Some(on) = change.new.map(|n| n.0).or(change.at) else {
            continue;
        };
        let Some(home) = on_view(views, on) else { continue };
        let system = systems
            .iter()
            .find(|s| s.staves.contains(&home))
            .map_or(home..home + 1, |s| s.staves.clone());
        for i in system {
            let s = views[i].staff.spacing_at(on.0);
            let near = |b: &Barline, x: f32, reach: f32| b.staff == i && (b.x - x).abs() < reach * s;
            if let Some(at) = change.at {
                let x = continued(views, home, at, i).0;
                let distance = |b: &Barline| (b.x - x).abs();
                let old = (0..barlines.len())
                    .filter(|&k| near(&barlines[k], x, 1.0))
                    .min_by(|&a, &b| distance(&barlines[a]).total_cmp(&distance(&barlines[b])));
                old.map(|k| barlines.remove(k));
            }
            if let Some((p, kind)) = change.new {
                let (x, y) = continued(views, home, p, i);
                let u = views[i].geometry.from_page(x, y).0;
                let half = if kind == BarlineKind::Single { 0.1 } else { 0.4 } * views[i].spacing;
                barlines.retain(|b| !near(b, x, 0.6));
                barlines.push(Barline {
                    staff: i,
                    x,
                    y,
                    kind,
                    u0: u - half,
                    u1: u + half,
                });
            }
        }
    }
    barlines.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.x.total_cmp(&b.x)));
}

pub(crate) fn clefs(clefs: &mut [Clef], changes: &[(Point, ClefSign)], views: &[CleanStaff]) {
    for &(p, (kind, step, octave)) in changes {
        let Some(i) = on_view(views, p) else { continue };
        let staff = &views[i].staff;
        let clef = &mut clefs[i];
        if clef.score == 0.0 {
            let s = staff.spacing_at(staff.x0);
            (clef.x, clef.half_width) = (staff.x0 + 2.0 * s, 1.3 * s);
        }
        (clef.kind, clef.step, clef.octave, clef.score) = (kind, step, octave, 1.0);
        clef.y = staff.y_at(-step as f32 / 2.0, clef.x);
    }
}

pub(crate) fn clef_changes(clefs: &mut Vec<Clef>, changes: &[Change<ClefAt>], views: &[CleanStaff]) {
    let distance = |c: &Clef, (x, y): Point| {
        let staff = &views[c.staff].staff;
        let s = staff.spacing_at(c.x);
        ((c.x - x) / (1.5 * s)).hypot((staff.center_y(c.x) - y) / (3.0 * s))
    };
    let make = |_: Option<&Clef>, new: &ClefAt, _: &[Clef]| {
        let i = on_view(views, new.on)?;
        let staff = &views[i].staff;
        let x = new.on.0;
        let half_width = staff.spacing_at(x);
        let (kind, step, octave) = new.clef;
        Some(Clef {
            staff: i,
            kind,
            step,
            octave,
            x,
            y: staff.y_at(-step as f32 / 2.0, x),
            half_width,
            score: 1.0,
            old: false,
            end: views[i].geometry.from_page(x + half_width, staff.center_y(x)).0,
            rows: [staff.y_at(-2.6, x), staff.y_at(2.6, x)],
        })
    };
    let clash = |a: &Clef, b: &Clef| a.staff == b.staff && (a.x - b.x).abs() < a.half_width;
    apply(clefs, changes, distance, make, clash);
    clefs.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.x.total_cmp(&b.x)));
}

/// Key of each system, if it was corrected.
pub(crate) fn keys(changes: &[(Point, i32)], views: &[CleanStaff], systems: &[System]) -> Vec<Option<i32>> {
    let mut out = vec![None; systems.len()];
    for (p, key) in changes {
        let system = on_view(views, *p).and_then(|i| systems.iter().position(|s| s.staves.contains(&i)));
        if let Some(k) = system {
            out[k] = Some((*key).clamp(-7, 7));
        }
    }
    out
}

/// System and measure at a point.
fn measure_at(p: Point, views: &[CleanStaff], systems: &[System], barlines: &[Barline]) -> Option<(usize, usize)> {
    let i = on_view(views, p)?;
    let system = systems.iter().position(|s| s.staves.contains(&i))?;
    Some((system, measure_index(barlines, i, p.0)))
}

pub(crate) fn key_changes(
    keys: &mut Vec<KeyChange>,
    changes: &[Change<(Point, i32)>],
    views: &[CleanStaff],
    systems: &[System],
    barlines: &[Barline],
) {
    // All of them have different measures.
    let distance = |k: &KeyChange, p: Point| {
        let same = measure_at(p, views, systems, barlines) == Some((k.system, k.measure));
        if same { 0.0 } else { 2.0 }
    };
    let make = |old: Option<&KeyChange>, &(on, key): &(Point, i32), _: &[KeyChange]| {
        let (system, measure) = measure_at(on, views, systems, barlines)?;
        let staff = &views[systems[system].staves.start].staff;
        let kept = old.filter(|o| (o.system, o.measure) == (system, measure));
        Some(KeyChange {
            system,
            measure,
            key: key.clamp(-7, 7),
            x: kept.map_or(on.0, |o| o.x),
            y: kept.map_or(staff.center_y(on.0), |o| o.y),
            half_width: kept.map_or(staff.spacing_at(on.0), |o| o.half_width),
            score: 1.0,
            manual: true,
            announced: false,
            signs: kept.map_or_else(Vec::new, |o| o.signs.clone()),
        })
    };
    let clash = |a: &KeyChange, b: &KeyChange| (a.system, a.measure) == (b.system, b.measure);
    apply(keys, changes, distance, make, clash);
    keys.sort_by_key(|k| (k.system, k.measure));
}

pub(crate) fn meter(found: Option<Meter>, change: Option<Option<(u32, u32, Option<MeterSymbol>)>>) -> Option<Meter> {
    match change {
        None => found,
        Some(None) => None,
        Some(Some((beats, beat_type, symbol))) => Some(Meter {
            beats: beats.max(1),
            beat_type: beat_type.max(1),
            symbol,
            places: found.map(|m| m.places).unwrap_or_default(),
            score: 1.0,
        }),
    }
}

pub(crate) fn accidentals(signs: &mut Vec<Accidental>, changes: &[Change<AccidentalAt>], views: &[CleanStaff]) {
    let distance = |a: &Accidental, p: Point| (a.x - p.0).hypot(a.y - p.1) / (0.45 * spacing(views, a.staff, a.x));
    let make = |_: Option<&Accidental>, new: &AccidentalAt, _: &[Accidental]| {
        let i = on_view(views, new.on)?;
        let (view, s, x) = (&views[i], spacing(views, i, new.on.0), new.on.0);
        let y = view.staff.y_at(-new.step as f32 / 2.0, x);
        let (half, above, below) = match new.kind {
            AccidentalKind::Flat => (0.42, 1.75, 0.7),
            AccidentalKind::Natural => (0.35, 1.4, 1.4),
            AccidentalKind::Sharp => (0.5, 1.4, 1.4),
            AccidentalKind::DoubleSharp => (0.5, 0.5, 0.5),
            AccidentalKind::DoubleFlat => (0.8, 1.75, 0.7),
        };
        let (u, v) = view.geometry.from_page(x, y);
        let k = view.spacing;
        Some(Accidental {
            staff: i,
            step: new.step,
            kind: new.kind,
            x,
            y,
            half_width: half * s,
            above: above * s,
            below: below * s,
            view: [u - half * k, v - above * k, u + half * k, v + below * k],
            score: 1.0,
            manual: true,
        })
    };
    let same = |a: &Accidental, b: &Accidental| {
        a.staff == b.staff && a.step == b.step && (a.x - b.x).abs() < a.half_width + b.half_width
    };
    apply(signs, changes, distance, make, same);
    signs.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.x.total_cmp(&b.x)));
}

fn spacing(views: &[CleanStaff], staff: usize, x: f32) -> f32 {
    views[staff].staff.spacing_at(x)
}

pub(crate) fn rests(rests: &mut Vec<Rest>, changes: &[Change<RestAt>], views: &[CleanStaff], barlines: &[Barline]) {
    let distance = |r: &Rest, p: Point| (r.x - p.0).hypot(r.y - p.1) / (0.8 * spacing(views, r.staff, r.x));
    let make = |_: Option<&Rest>, new: &RestAt, _: &[Rest]| {
        let i = on_view(views, new.on)?;
        let (view, s, x) = (&views[i], spacing(views, i, new.on.0), new.on.0);
        // Center above the middle line, half the width and height.
        let (up, w, h) = match new.value {
            1 => (0.75, 0.6, 0.27),
            2 => (0.25, 0.6, 0.27),
            4 => (0.0, 0.5, 1.45),
            8 => (0.0, 0.5, 0.9),
            _ => (-0.5, 0.6, 1.4),
        };
        let y = view.staff.y_at(-new.step as f32 / 2.0 - up, x);
        Some(Rest {
            staff: i,
            measure: measure_index(barlines, i, x),
            step: new.step,
            value: new.value,
            dots: new.dots,
            dot: None,
            triplet: new.triplet,
            x,
            y,
            half_width: w * s,
            half_height: h * s,
            view: view.geometry.from_page(x, y),
            view_half_width: w * view.spacing,
            score: 1.0,
            cue: false,
            doubtful: false,
            manual: true,
        })
    };
    let same = |a: &Rest, b: &Rest| a.contains(b.x, b.y) || b.contains(a.x, a.y);
    apply(rests, changes, distance, make, same);
    rests.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.x.total_cmp(&b.x)));
}

pub(crate) fn dynamics(marks: &mut Vec<Dynamic>, changes: &[Change<DynamicAt>], views: &[CleanStaff]) {
    let distance = |d: &Dynamic, p: Point| (d.x - p.0).hypot(d.y - p.1) / spacing(views, d.staff, d.x);
    let make = |old: Option<&Dynamic>, new: &DynamicAt, _: &[Dynamic]| {
        let i = on_view(views, new.on)?;
        let s = spacing(views, i, new.on.0);
        let kept = old.filter(|o| o.mark == new.mark);
        let usual = match new.mark.as_str() {
            BREATH => (0.35 * s, 0.65 * s),
            PEDAL => (1.6 * s, 1.0 * s),
            RELEASE => (0.85 * s, 0.85 * s),
            mark => (0.8 * mark.len() as f32 * s, s),
        };
        let size = kept.map_or(usual, |o| (o.half_width, o.half_height));
        Some(Dynamic {
            mark: new.mark.clone(),
            staff: i,
            x: new.on.0,
            y: new.y,
            half_width: size.0,
            half_height: size.1,
            score: 1.0,
        })
    };
    let same = |a: &Dynamic, b: &Dynamic| a.contains(b.x, b.y) || b.contains(a.x, a.y);
    apply(marks, changes, distance, make, same);
    marks.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.x.total_cmp(&b.x)));
}

pub(crate) fn directions(items: &mut Vec<Direction>, changes: &[Change<DirectionAt>], views: &[CleanStaff]) {
    /// Width of a letter and half the height of a word, in staff spacings
    const LETTER: f32 = 0.95;
    const HALF: f32 = 0.9;
    let distance = |d: &Direction, p: Point| {
        let s = spacing(views, d.staff, d.x);
        ((d.x - p.0).abs() / d.half_width.max(s)).hypot((d.y - p.1).abs() / d.half_height.max(s))
    };
    let make = |old: Option<&Direction>, new: &DirectionAt, _: &[Direction]| {
        let staff = on_view(views, new.on)?;
        let text = new.text.split_whitespace().collect::<Vec<_>>().join(" ");
        let s = spacing(views, staff, new.on.0);
        let usual = (0.5 * LETTER * text.chars().count() as f32 * s, HALF * s);
        let same = old.filter(|o| o.text == text && o.framed == new.framed);
        let size = same.map_or(usual, |o| (o.half_width, o.half_height));
        (!text.is_empty()).then_some(Direction {
            staff,
            text,
            x: new.on.0,
            y: new.y,
            half_width: size.0,
            half_height: size.1,
            score: 1.0,
            framed: new.framed,
            manual: true,
        })
    };
    let same = |a: &Direction, b: &Direction| a.contains(b.x, b.y);
    apply(items, changes, distance, make, same);
    items.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.x.total_cmp(&b.x)));
}

pub(crate) fn texts(items: &mut Vec<TextLine>, changes: &[Change<TextAt>], staves: &[Staff]) {
    let distance = |l: &TextLine, p: Point| {
        let (h, w) = (l.half_height, l.half_width);
        ((l.x - p.0).abs() / w.max(2.0 * h)).max((l.y - p.1).abs() / (1.6 * h))
    };
    let make = |old: Option<&TextLine>, new: &TextAt, others: &[TextLine]| {
        let text = new.text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            return None;
        }
        // As large as the nearest line
        let far = |l: &&TextLine| (l.x - new.on.0).hypot(l.y - new.on.1);
        let near = others.iter().min_by(|a, b| far(a).total_cmp(&far(b)));
        let staff = staves.first().map_or(10.0, |s| 0.7 * s.spacing_at(s.x0));
        let half_height = old.or(near).map_or(staff, |l| l.half_height);
        let usual = 0.7 * half_height * text.chars().count() as f32;
        let same = old.filter(|o| o.text.chars().count() == text.chars().count());
        Some(TextLine {
            kind: new.kind,
            verse: new.verse.filter(|_| new.kind == TextKind::Verse),
            x: new.on.0,
            y: new.on.1,
            half_width: same.map_or(usual, |o| o.half_width),
            half_height,
            score: 1.0,
            manual: true,
            words: Vec::new(),
            text,
        })
    };
    let same = |a: &TextLine, b: &TextLine| (a.x - b.x).abs() < 0.2 * b.half_width && (a.y - b.y).abs() < b.half_height;
    apply(items, changes, distance, make, same);
    items.sort_by(|a, b| a.y.total_cmp(&b.y));
}

impl Titles {
    /// Those by hand, and otherwise what the lines of text say
    pub(crate) fn with_texts(by_hand: &Titles, lines: &[TextLine]) -> Titles {
        let or = |own: &String, kind: TextKind| {
            if own.is_empty() {
                creators(lines, kind)
            } else {
                own.clone()
            }
        };
        Titles {
            title: or(&by_hand.title, TextKind::Title),
            composer: or(&by_hand.composer, TextKind::Composer),
            lyricist: or(&by_hand.lyricist, TextKind::Lyricist),
            arranger: or(&by_hand.arranger, TextKind::Arranger),
            parts: by_hand.parts.clone(),
        }
    }
}

pub(crate) fn fingerings(
    all: &mut Vec<Fingering>,
    changes: &[Change<FingeringAt>],
    views: &[CleanStaff],
    heads: &[NoteHead],
) {
    /// Largest distance between the place of the note and the center of a head, in staff spacings
    const REACH: f32 = 1.0;
    let distance = |f: &Fingering, p: Point| (f.x - p.0).hypot(f.y - p.1) / (0.7 * spacing(views, f.staff, f.x));
    let make = |old: Option<&Fingering>, new: &FingeringAt, _: &[Fingering]| {
        let far = |h: &NoteHead| (h.x - new.on.0).hypot(h.y - new.on.1) / spacing(views, h.staff, h.x);
        let near = heads.iter().enumerate().map(|(i, h)| (far(h), i));
        let (far, head) = near.min_by(|a, b| a.0.total_cmp(&b.0))?;
        let (h, s) = (&heads[head], spacing(views, heads[head].staff, heads[head].x));
        (far < REACH && (1..=5).contains(&new.digit)).then(|| Fingering {
            staff: h.staff,
            head,
            digit: new.digit,
            x: new.place.0,
            y: new.place.1,
            half_width: old.map_or(0.4 * s, |o| o.half_width),
            half_height: old.map_or(0.6 * s, |o| o.half_height),
            above: new.place.1 <= h.y,
            change: false,
            score: 1.0,
            manual: true,
        })
    };
    let same = |a: &Fingering, b: &Fingering| {
        (a.x - b.x).abs() < a.half_width.min(b.half_width) && (a.y - b.y).abs() < a.half_height.min(b.half_height)
    };
    apply(all, changes, distance, make, same);
    in_order(all);
}

/// The next notes to the left and to the right in the same measure, none of them closer than `least`.
fn notes_around(heads: &[NoteHead], staff: usize, x: f32, least: f32) -> Option<(usize, usize)> {
    let own = || {
        heads
            .iter()
            .enumerate()
            .filter(move |(_, h)| h.staff == staff && h.grace.is_none())
    };
    let left = own().filter(|(_, h)| h.x <= x).max_by(|a, b| a.1.x.total_cmp(&b.1.x))?;
    let right = own().filter(|(_, h)| h.x > x).min_by(|a, b| a.1.x.total_cmp(&b.1.x))?;
    let apart = (x - left.1.x).min(right.1.x - x) >= least;
    (apart && left.1.measure == right.1.measure).then_some((left.0, right.0))
}

pub(crate) fn articulations(
    marks: &mut Vec<Articulation>,
    changes: &[Change<ArticulationAt>],
    views: &[CleanStaff],
    heads: &[NoteHead],
    rests: &[Rest],
) {
    /// Largest distance from the note sideways, in staff spacings.
    const REACH: f32 = 1.5;
    /// Notes this close to each other are played together.
    const TOGETHER: f32 = 0.5;
    /// A tremolo closer than this to a note stands at its stem.
    const TREMOLO: f32 = 1.0;
    /// Usual number of strokes of a tremolo
    const STROKES: u32 = 3;
    let distance = |a: &Articulation, p: Point| (a.x - p.0).hypot(a.y - p.1) / (0.7 * spacing(views, a.staff, a.x));
    let make = |old: Option<&Articulation>, new: &ArticulationAt, _: &[Articulation]| {
        let staff = on_view(views, new.on)?;
        let s = spacing(views, staff, new.on.0);
        // Center, head and rest of all that a mark can stand at
        let kept = old.filter(|o| o.kind == new.kind);
        // Between two notes that alternate, a tremolo belongs to both.
        if new.kind == ArticulationKind::Tremolo
            && let Some((from, to)) = notes_around(heads, staff, new.on.0, TREMOLO * s)
        {
            return Some(Articulation {
                staff,
                kind: new.kind,
                x: new.on.0,
                y: new.y,
                half_width: kept.map_or(1.2 * s, |o| o.half_width),
                half_height: kept.map_or(0.9 * s, |o| o.half_height),
                above: true,
                head: Some(from),
                to: Some(to),
                strokes: kept.map_or(STROKES, |o| o.strokes),
                rest: None,
                score: 1.0,
                manual: true,
            });
        }
        let notes = heads.iter().enumerate().filter(|(_, h)| h.staff == staff);
        let notes = notes.map(|(i, h)| ((h.x, h.y), Some(i), None));
        let pauses = rests.iter().enumerate().filter(|(_, r)| r.staff == staff);
        let all: Vec<_> = notes.chain(pauses.map(|(i, r)| ((r.x, r.y), None, Some(i)))).collect();
        let beside = |p: Point| (p.0 - new.on.0).abs() / s;
        let least = all.iter().map(|a| beside(a.0)).fold(f32::MAX, f32::min);
        let near = all.iter().filter(|a| least < REACH && beside(a.0) < least + TOGETHER);
        // Of two voices, that at its side
        let &(place, head, rest) = near.min_by(|a, b| (a.0.1 - new.y).abs().total_cmp(&(b.0.1 - new.y).abs()))?;
        let usual = match new.kind {
            ArticulationKind::Staccato => (0.2, 0.2),
            ArticulationKind::Tenuto => (0.6, 0.1),
            ArticulationKind::Accent => (0.8, 0.45),
            ArticulationKind::Marcato => (0.5, 0.55),
            ArticulationKind::Fermata => (1.2, 0.7),
            ArticulationKind::Arpeggio => (0.3, 2.0),
            ArticulationKind::Bracket => (0.25, 1.0),
            ArticulationKind::Trill => (0.9, 0.7),
            ArticulationKind::Tremolo => (0.9, 0.8),
        };
        if matches!(new.kind, ArticulationKind::Arpeggio | ArticulationKind::Bracket) {
            // In front of the whole chord, wherever it was put.
            let chord = heads
                .iter()
                .filter(|h| h.staff == staff && (h.x - place.0).abs() < 1.3 * s);
            let ends = chord.fold((f32::MAX, f32::MAX, f32::MIN), |a, h| {
                (a.0.min(h.x), a.1.min(h.y), a.2.max(h.y))
            });
            return head.map(|_| Articulation {
                staff,
                kind: new.kind,
                x: ends.0 - 1.4 * s,
                y: (ends.1 + ends.2) / 2.0,
                half_width: usual.0 * s,
                half_height: ((ends.2 - ends.1) / 2.0 + 0.6 * s).max(1.5 * s),
                above: true,
                head,
                to: None,
                strokes: 0,
                rest: None,
                score: 1.0,
                manual: true,
            });
        }
        Some(Articulation {
            staff,
            kind: new.kind,
            x: new.on.0,
            y: new.y,
            half_width: kept.map_or(usual.0 * s, |o| o.half_width),
            half_height: kept.map_or(usual.1 * s, |o| o.half_height),
            above: new.y < place.1,
            head,
            to: None,
            strokes: if new.kind == ArticulationKind::Tremolo {
                kept.map_or(STROKES, |o| o.strokes)
            } else {
                0
            },
            rest,
            score: 1.0,
            manual: true,
        })
    };
    let same = |a: &Articulation, b: &Articulation| {
        let s = spacing(views, a.staff, a.x);
        let twice = a.kind == b.kind && a.above == b.above && (a.x - b.x).abs() < TOGETHER * s;
        a.staff == b.staff && twice && (a.y - b.y).abs() < 3.0 * s
    };
    apply(marks, changes, distance, make, same);
    marks.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.x.total_cmp(&b.x)));
}

pub(crate) fn hairpins(hairpins: &mut Vec<Hairpin>, changes: &[Change<HairpinAt>], views: &[CleanStaff]) {
    let distance = |h: &Hairpin, p: Point| {
        let middle = h.middle();
        (middle.0 - p.0).hypot(middle.1 - p.1) / spacing(views, h.staff, middle.0)
    };
    let make = |old: Option<&Hairpin>, new: &HairpinAt, _: &[Hairpin]| {
        let staff = on_view(views, new.on)?;
        let s = spacing(views, staff, new.on.0);
        let (from, to) = if new.from.0 <= new.to.0 {
            (new.from, new.to)
        } else {
            (new.to, new.from)
        };
        (to.0 - from.0 > 0.5 * s).then_some(Hairpin {
            staff,
            kind: new.kind,
            from,
            to,
            opening: old.map_or(1.2 * s, |o| o.opening),
            score: 1.0,
            manual: true,
        })
    };
    let same = |a: &Hairpin, b: &Hairpin| {
        let s = spacing(views, a.staff, a.from.0);
        let common = a.to.0.min(b.to.0) - a.from.0.max(b.from.0);
        a.staff == b.staff && common > s && (a.middle().1 - b.middle().1).abs() < s
    };
    apply(hairpins, changes, distance, make, same);
    hairpins.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.from.0.total_cmp(&b.from.0)));
}

pub(crate) fn octaves(lines: &mut Vec<OctaveLine>, changes: &[Change<OctaveAt>], views: &[CleanStaff]) {
    let distance = |o: &OctaveLine, p: Point| {
        let middle = o.middle();
        (middle.0 - p.0).hypot(middle.1 - p.1) / spacing(views, o.staff, middle.0)
    };
    let make = |_: Option<&OctaveLine>, new: &OctaveAt, _: &[OctaveLine]| {
        let staff = on_view(views, new.on)?;
        let long = new.to.0 - new.from.0 > 0.5 * spacing(views, staff, new.on.0);
        long.then_some(OctaveLine {
            staff,
            above: new.above,
            from: new.from,
            to: new.to,
            score: 1.0,
            manual: true,
        })
    };
    let same = |a: &OctaveLine, b: &OctaveLine| a.staff == b.staff && a.from.0 < b.to.0 && b.from.0 < a.to.0;
    apply(lines, changes, distance, make, same);
    lines.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.from.0.total_cmp(&b.from.0)));
}

pub(crate) fn pedal_lines(lines: &mut Vec<PedalLine>, changes: &[Change<PedalAt>], views: &[CleanStaff]) {
    let distance = |l: &PedalLine, p: Point| {
        let middle = l.middle();
        (middle.0 - p.0).hypot(middle.1 - p.1) / spacing(views, l.staff, middle.0)
    };
    let make = |_: Option<&PedalLine>, new: &PedalAt, _: &[PedalLine]| {
        let staff = on_view(views, new.on)?;
        let s = spacing(views, staff, new.on.0);
        // A tip at one of the ends or at another tip is none.
        let mut tips: Vec<f32> = new.changes.clone();
        tips.retain(|&x| x > new.from.0 + 0.5 * s && x < new.to.0 - 0.5 * s);
        tips.sort_by(f32::total_cmp);
        tips.dedup_by(|b, a| *b - *a < 0.5 * s);
        (new.to.0 - new.from.0 > 0.5 * s).then_some(PedalLine {
            staff,
            from: new.from,
            to: new.to,
            changes: tips,
            opens: new.opens,
            closes: new.closes,
            manual: true,
        })
    };
    let same = |a: &PedalLine, b: &PedalLine| a.staff == b.staff && a.from.0 < b.to.0 && b.from.0 < a.to.0;
    apply(lines, changes, distance, make, same);
    lines.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.from.0.total_cmp(&b.from.0)));
}

/// `marks`: also the letters "tr", which tell the note of a line that begins behind them.
pub(crate) fn trill_lines(
    lines: &mut Vec<TrillLine>,
    changes: &[Change<TrillLineAt>],
    views: &[CleanStaff],
    heads: &[NoteHead],
    marks: &[Articulation],
) {
    let distance = |l: &TrillLine, p: Point| {
        let middle = l.middle();
        (middle.0 - p.0).hypot(middle.1 - p.1) / spacing(views, l.staff, middle.0)
    };
    let make = |_: Option<&TrillLine>, new: &TrillLineAt, _: &[TrillLine]| {
        let staff = on_view(views, new.on)?;
        let s = spacing(views, staff, new.from.0);
        let head = trilled(heads, marks, staff, new.from, s)?;
        (new.to.0 - new.from.0 > 0.5 * s).then_some(TrillLine {
            staff,
            head,
            from: new.from,
            to: new.to,
            opens: new.opens,
            closes: new.closes,
            manual: true,
        })
    };
    let same = |a: &TrillLine, b: &TrillLine| {
        let far = (a.middle().1 - b.middle().1).abs() > 2.0 * spacing(views, a.staff, a.from.0);
        a.staff == b.staff && !far && a.from.0 < b.to.0 && b.from.0 < a.to.0
    };
    apply(lines, changes, distance, make, same);
    lines.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.from.0.total_cmp(&b.from.0)));
}

/// The note of a wavy line that begins at (x, y). `s`: staff spacing
fn trilled(heads: &[NoteHead], marks: &[Articulation], staff: usize, (x, y): Point, s: f32) -> Option<usize> {
    let letters = marks.iter().filter(|a| {
        let gap = (x - a.x - a.half_width).abs();
        a.kind == ArticulationKind::Trill && a.staff == staff && gap < 1.5 * s && (a.y - y).abs() < 1.5 * s
    });
    let own = letters.filter_map(|a| a.head).next();
    let beside = |h: &NoteHead| (h.x - x).abs() / s + 0.01 * (h.y - y).abs() / s;
    let notes = (0..heads.len()).filter(|&h| heads[h].staff == staff && heads[h].grace.is_none());
    own.or_else(|| notes.min_by(|&a, &b| beside(&heads[a]).total_cmp(&beside(&heads[b]))))
}

pub(crate) fn endings(
    endings: &mut Vec<Ending>,
    changes: &[Change<EndingAt>],
    views: &[CleanStaff],
    barlines: &[Barline],
) {
    let distance = |e: &Ending, p: Point| {
        let middle = e.middle();
        (middle.0 - p.0).hypot(middle.1 - p.1) / spacing(views, e.staff, middle.0)
    };
    let make = |_: Option<&Ending>, new: &EndingAt, _: &[Ending]| {
        let staff = on_view(views, new.on)?;
        let s = spacing(views, staff, new.on.0);
        let (from, to) = if new.from.0 <= new.to.0 {
            (new.from, new.to)
        } else {
            (new.to, new.from)
        };
        let mut numbers = new.numbers.clone();
        numbers.retain(|n| (1..100).contains(n));
        numbers.sort();
        numbers.dedup();
        let mut ending = Ending {
            staff,
            numbers,
            from,
            to,
            first: 0,
            last: 0,
            begins: new.begins,
            closed: new.closed,
            score: 1.0,
            manual: true,
            label: [from.0 + 1.5 * s, from.1 + 1.2 * s, s, 0.8 * s],
        };
        ending.assign(views, barlines);
        (to.0 - from.0 > 2.0 * s).then_some(ending)
    };
    let system = |e: &Ending| views[e.staff].staff.center_y(e.from.0);
    let same = |a: &Ending, b: &Ending| a.staff == b.staff && a.first <= b.last && b.first <= a.last;
    apply(endings, changes, distance, make, same);
    endings.sort_by(|a, b| system(a).total_cmp(&system(b)).then(a.from.0.total_cmp(&b.from.0)));
}

pub(crate) fn jumps(jumps: &mut Vec<Jump>, changes: &[Change<JumpAt>], views: &[CleanStaff], barlines: &[Barline]) {
    let distance = |j: &Jump, p: Point| (j.x - p.0).hypot(j.y - p.1) / spacing(views, j.staff, j.x);
    let make = |old: Option<&Jump>, new: &JumpAt, _: &[Jump]| {
        let staff = on_view(views, new.on)?;
        let s = spacing(views, staff, new.on.0);
        let size = old
            .filter(|o| o.kind == new.kind)
            .map(|o| (o.half_width, o.half_height));
        let wide = if new.kind.begins() {
            1.2
        } else {
            0.45 * new.kind.text().len() as f32
        };
        let (half_width, half_height) = size.unwrap_or((wide * s, 1.2 * s));
        let mut jump = Jump {
            staff,
            kind: new.kind,
            measure: 0,
            x: new.on.0,
            y: new.y,
            half_width,
            half_height,
            below: new.y > views[staff].staff.center_y(new.on.0),
            score: 1.0,
            manual: true,
        };
        jump.assign(views, barlines);
        Some(jump)
    };
    let same = |a: &Jump, b: &Jump| a.contains(b.x, b.y);
    apply(jumps, changes, distance, make, same);
    jumps.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.x.total_cmp(&b.x)));
}

/// Heads that were set by hand keep their value, see [`NoteHead::manual`].
pub(crate) fn notes(heads: &mut Vec<NoteHead>, changes: &[Change<NoteAt>], views: &[CleanStaff], barlines: &[Barline]) {
    // Notes of a chord are only half a staff spacing apart.
    let distance = |h: &NoteHead, p: Point| (h.x - p.0).hypot(h.y - p.1) / (0.3 * spacing(views, h.staff, h.x));
    let make = |old: Option<&NoteHead>, new: &NoteAt, others: &[NoteHead]| {
        let i = on_view(views, new.on)?;
        let (view, x) = (&views[i], new.on.0);
        let y = view.staff.y_at(-new.step as f32 / 2.0, x);
        let at = view.geometry.from_page(x, y);
        let stem = new.stem.filter(|_| new.value > 1);
        let size = match old {
            Some(o) if (o.size < 0.9) == new.cue => o.size,
            _ if new.cue => 0.75,
            _ => 1.0,
        };
        // The stem that is printed still counts if neither the place nor the direction changed.
        let kept = old.filter(|o| o.staff == i && o.stem == stem && (o.x - x).abs() < 0.5);
        let chord = |o: &&NoteHead| {
            let alike = o.staff == i && o.stem == stem && o.value == new.value && (o.size < 0.9) == new.cue;
            alike && (o.x - x).abs() < 0.45 * spacing(views, i, x)
        };
        let tip = match kept {
            Some(o) => o.tip,
            None => others.iter().find(chord).and_then(|o| o.tip),
        };
        let kind = match new.value {
            1 => HeadKind::Whole,
            2 => HeadKind::Hollow,
            _ => HeadKind::Filled,
        };
        Some(NoteHead {
            staff: i,
            voice_staff: None,
            voice_stem: None,
            measure: measure_index(barlines, i, x),
            step: new.step,
            x,
            y,
            size,
            kind: vec![Candidate { value: kind, p: 1.0 }],
            cross: old.is_some_and(|o| o.cross),
            stem,
            accidental: None,
            value: new.value,
            dots: new.dots,
            dot: None,
            beam: new.beam && new.value > 4,
            alternatives: Vec::new(),
            triplet: new.triplet,
            grace: new.grace,
            bracket: 0,
            small: false,
            view: at,
            tip,
            stem_end: None,
            score: 1.0,
            manual: true,
        })
    };
    let same = |a: &NoteHead, b: &NoteHead| {
        let reach = 0.45 * spacing(views, a.staff, a.x);
        // Two voices can meet in the same pitch.
        let voice = a.stem == b.stem || a.stem.is_none() || b.stem.is_none();
        voice && a.staff == b.staff && a.step == b.step && (a.x - b.x).abs() < reach
    };
    apply(heads, changes, distance, make, same);
    heads.sort_by(|a, b| {
        let place = a.staff.cmp(&b.staff).then(a.x.total_cmp(&b.x));
        place.then(a.step.cmp(&b.step))
    });
}

/// Ties between different steps are slurs.
pub(crate) fn curves(
    curves: &mut Vec<Curve>,
    changes: &[Change<CurveAt>],
    views: &[CleanStaff],
    systems: &[System],
    heads: &[NoteHead],
) {
    let distance = |c: &Curve, p: Point| {
        let m = c.middle();
        (m.0 - p.0).hypot(m.1 - p.1) / spacing(views, c.staff, m.0)
    };
    let head_at = |p: Point| {
        let distance = |h: &NoteHead| (h.x - p.0).hypot(h.y - p.1) / spacing(views, h.staff, h.x);
        let near = heads.iter().map(distance).enumerate().filter(|h| h.1 < 0.6);
        near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
    };
    let place = |h: usize| {
        let system = systems.iter().position(|s| s.staves.contains(&heads[h].staff));
        (system, heads[h].x)
    };
    let make = |old: Option<&Curve>, new: &CurveAt, _: &[Curve]| {
        let (mut from, mut to) = (head_at(new.from)?, head_at(new.to)?);
        if place(to) < place(from) {
            (from, to) = (to, from);
        }
        let (a, b) = (&heads[from], &heads[to]);
        let same_chord = a.staff == b.staff && (a.x - b.x).abs() < 0.8 * spacing(views, a.staff, a.x);
        if same_chord {
            return None;
        }
        let above = new.above.unwrap_or(a.stem != Some(StemDirection::Up));
        let printed = old.filter(|o| (o.from, o.to, o.above) == (from, to, above));
        Some(Curve {
            staff: a.staff,
            kind: if a.step == b.step { new.kind } else { CurveKind::Slur },
            above,
            from,
            to,
            parts: printed.map_or_else(|| drawn(views, a, b, above), |o| o.parts.clone()),
            score: 1.0,
            manual: true,
            dashed: new.dashed,
        })
    };
    let same = |a: &Curve, b: &Curve| (a.from, a.to) == (b.from, b.to);
    apply(curves, changes, distance, make, same);
    curves.sort_by_key(|c| (c.from, c.to));
}

/// `note_at`: one of the notes at the given place in a staff. `below`: center, half the width and half the height of a
/// syllable of the given verse that is not in the image.
pub(crate) fn lyrics(
    syllables: &mut Vec<Syllable>,
    changes: &[Change<SyllableAt>],
    views: &[CleanStaff],
    note_at: impl Fn(usize, f32) -> Option<usize>,
    below: impl Fn(usize, usize, f32, &str) -> [f32; 4],
) {
    let distance = |s: &Syllable, p: Point| (s.x - p.0).hypot(s.y - p.1) / (0.6 * spacing(views, s.staff, s.x));
    let make = |old: Option<&Syllable>, new: &SyllableAt, _: &[Syllable]| {
        let text = new.text.trim();
        let staff = on_view(views, new.on)?;
        // What is in the image stays there, also if it belongs to another note.
        let printed = old.filter(|o| !o.added && o.staff == staff && o.verse == new.verse);
        let [x, y, half_width, half_height] = match printed {
            Some(o) => [o.x, o.y, o.half_width, o.half_height],
            None => below(staff, new.verse, new.on.0, text),
        };
        (!text.is_empty()).then(|| Syllable {
            staff,
            verse: new.verse,
            text: text.to_string(),
            number: number(old, new, [x, y, half_width, half_height]),
            syllabic: Syllabic::Single,
            hyphen: new.hyphen,
            hyphens: printed.filter(|_| new.hyphen).map_or(Vec::new(), |o| o.hyphens.clone()),
            x,
            y,
            half_width,
            half_height,
            head: note_at(staff, new.on.0),
            score: 1.0,
            manual: true,
            added: printed.is_none(),
            held: new.held,
            extender: None,
        })
    };
    // A note has one syllable of each verse. Those that were only read find another note.
    let same = |a: &Syllable, b: &Syllable| b.manual && a.head.is_some() && (a.verse, a.head) == (b.verse, b.head);
    apply(syllables, changes, distance, make, same);
}

/// The number in front of a syllable stays where it is printed. A new one gets a place on the left of the `place` of the
/// syllable: its middle, half its width and half its height.
fn number(old: Option<&Syllable>, new: &SyllableAt, [x, y, half_width, half_height]: [f32; 4]) -> Option<VerseNumber> {
    let text = new.number.as_deref().map(str::trim).filter(|t| !t.is_empty())?;
    let text = text.to_string();
    if let Some(n) = old.filter(|o| o.verse == new.verse).and_then(|o| o.number.clone()) {
        return Some(VerseNumber { text, ..n });
    }
    let own = 0.45 * half_height * text.chars().count() as f32;
    let x = x - half_width - half_height - own;
    Some(VerseNumber {
        text,
        x,
        y,
        half_width: own,
    })
}

/// Is this chord symbol replaced or removed by a change at the place?
fn chord_distance(c: &ChordSymbol, p: Point, views: &[CleanStaff]) -> f32 {
    (c.x - p.0).hypot(c.y - p.1) / spacing(views, c.staff, c.x)
}

pub(crate) fn chords(chords: &mut Vec<ChordSymbol>, changes: &[Change<ChordAt>], views: &[CleanStaff]) {
    /// Usual size of the letters and distance from the middle line, in staff spacings
    const HEIGHT: f32 = 1.8;
    const ABOVE: f32 = 5.5;
    /// Half the width of a head
    const HEAD: f32 = 0.6;
    let make = |old: Option<&ChordSymbol>, new: &ChordAt, others: &[ChordSymbol]| {
        let text = typed_chord(&new.text);
        let staff = on_view(views, new.on)?;
        let s = spacing(views, staff, new.on.0);
        let height = |c: &ChordSymbol| views[staff].staff.center_y(c.x) - c.y;
        let printed = new.place.zip(old.filter(|o| !o.added));
        let (x, y, half_width, half_height) = match printed {
            Some(((x, y), o)) => (x, y, o.half_width, o.half_height),
            None => {
                // In one line with the others
                let own = others.iter().filter(|c| c.staff == staff);
                let nearest = own.min_by(|a, b| (a.x - new.on.0).abs().total_cmp(&(b.x - new.on.0).abs()));
                let half_height = nearest.map_or(HEIGHT / 2.0 * s, |c| c.half_height);
                let half_width = 0.65 * half_height * text.chars().count() as f32;
                let above = nearest.map_or(ABOVE * s, height);
                let x = new.on.0 - HEAD * s + half_width;
                (x, views[staff].staff.center_y(x) - above, half_width, half_height)
            }
        };
        (!text.is_empty()).then_some(ChordSymbol {
            staff,
            text,
            left: x - half_width,
            x,
            y,
            half_width,
            half_height,
            score: 1.0,
            on: Some(new.on.0),
            added: printed.is_none(),
        })
    };
    let same = |a: &ChordSymbol, b: &ChordSymbol| a.contains(b.x, b.y) || b.contains(a.x, a.y);
    apply(chords, changes, |c, p| chord_distance(c, p, views), make, same);
    chords.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.x.total_cmp(&b.x)));
}

/// Is a chord symbol removed because there is none in the image?
pub(crate) fn is_no_chord(c: &ChordSymbol, changes: &[Change<ChordAt>], views: &[CleanStaff]) -> bool {
    let mut removed = changes.iter().filter(|d| d.new.is_none()).filter_map(|d| d.at);
    removed.any(|p| chord_distance(c, p, views) <= 1.0)
}

//! Writes the measures of a page as MusicXML, see [`crate::document`] for the whole file.

use crate::accidentals::AccidentalKind;
use crate::arpeggios::arpeggio_numbers;
use crate::articulations::{Articulation, ArticulationKind};
use crate::barlines::{Barline, BarlineKind, measure_index};
use crate::breaths::{BREATH, before_breaths};
use crate::chord_brackets::bracket_ends;
use crate::chords::{ChordSymbol, Harmony, harmony, is_german};
use crate::curves::{Curve, CurveKind};
use crate::dynamics::Dynamic;
use crate::fingerings::Fingering;
use crate::graces::Grace;
use crate::hairpins::{Hairpin, HairpinKind};
use crate::heads::{NoteHead, StemDirection};
use crate::lyrics::{Syllabic, Syllable};
use crate::octaves::{AFTER, BEFORE, OctaveLine};
use crate::pedals::{PEDAL, PedalLine, RELEASE};
use crate::recognize::Page;
use crate::repeats::{self, Bracket};
use crate::rhythm::{Event, WHOLE, events, voices};
use crate::signatures::{Clef, ClefKind, ClefSign, Meter, MeterChange, MeterSymbol, key_letters};
use crate::staff::{LINES, Staff};
use crate::trill_lines::TrillLine;
use std::collections::HashMap;
use std::fmt::Write;
use std::ops::Range;

/// Divisions of a quarter note, so that durations are in 768ths of a whole note.
const DIVISIONS: u32 = WHOLE / 4;
const LETTERS: [char; 7] = ['C', 'D', 'E', 'F', 'G', 'A', 'B'];

pub(crate) fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// What a note sounds like, and which chord it belongs to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sound {
    /// Diatonic number (7 * octave + step from C) and the number of semitones it is raised by.
    pub pitch: i32,
    pub alter: i32,
    /// The same for all notes of a chord.
    pub chord: usize,
}

/// Sound of each head of the page.
pub fn sounds(page: &Page) -> Vec<Sound> {
    let mut out = vec![Sound::default(); page.heads.len()];
    let mut chord = 0;
    for (index, system) in page.systems.iter().enumerate() {
        for staff in system.staves.clone() {
            let own = |h: &&NoteHead| h.voice_staff.unwrap_or(h.staff) == staff;
            let last = page.heads.iter().filter(own).map(|h| h.measure).max();
            for measure in 0..last.map_or(0, |m| m + 1) {
                let events = events(&page.staves[staff], staff, measure, &page.heads, &page.rests);
                let pitched = page.clefs[staff].kind != ClefKind::Percussion;
                let key = if pitched { page.key_at(index, measure) } else { 0 };
                let pitches = pitches(page, &events, key);
                for event in &events {
                    chord += 1;
                    for h in &event.heads {
                        let (pitch, alter) = pitches[h];
                        out[*h] = Sound { pitch, alter, chord };
                    }
                }
            }
        }
    }
    // A tied note keeps its accidental in the next measure, where it is not printed again.
    let mut ties: Vec<_> = page.curves.iter().filter(|c| c.kind == CurveKind::Tie).collect();
    let place = |h: usize| (page.heads[h].staff, page.heads[h].measure);
    ties.sort_by(|a, b| {
        let x = |h: usize| page.heads[h].x;
        place(a.from).cmp(&place(b.from)).then(x(a.from).total_cmp(&x(b.from)))
    });
    for c in ties {
        if place(c.from) != place(c.to) && page.heads[c.to].accidental.is_none() && out[c.from].pitch == out[c.to].pitch
        {
            out[c.to].alter = out[c.from].alter;
        }
    }
    out
}

/// When a chord symbol is played.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChordPlace {
    /// Index within the staff
    pub measure: usize,
    /// In 768ths of a whole note
    pub onset: u32,
    /// Its place on the middle line of the staff
    pub x: f32,
    /// Distance from the nearest note in staff spacings
    far: f32,
}

/// The time of each chord symbol of the page.
pub fn chord_places(page: &Page) -> Vec<ChordPlace> {
    // On a page, either all of them begin where the note begins, or their middle is above it.
    let [left, centered] = [false, true].map(|centered| {
        let mut writer = Writer::new(page);
        let own = page.chords.iter().map(|c| writer.chord_place(c, centered));
        own.collect::<Vec<_>>()
    });
    // For those set by hand, it makes no difference.
    let far = |all: &[ChordPlace]| all.iter().map(|p| p.far.min(1.0)).sum::<f32>();
    if far(&centered) < far(&left) { centered } else { left }
}

/// The mark for the speed within a text like "Adagio (♩. = 60)": the text before it, the beat, dots, the number and the
/// text after it.
fn metronome(text: &str) -> Option<(&str, &str, usize, &str, &str)> {
    const BEATS: [(char, &str); 4] = [
        ('♩', "quarter"),
        ('♪', "eighth"),
        ('\u{1D15E}', "half"),
        ('\u{1D15D}', "whole"),
    ];
    let (at, sign, beat) = BEATS.iter().find_map(|(c, name)| Some((text.find(*c)?, *c, *name)))?;
    let rest = &text[at + sign.len_utf8()..];
    let (dotted, number) = rest.split_once('=')?;
    let dots = dotted.trim().len();
    let is_dot = |c: char| c == '.' || c == ' ';
    let number = number.trim_start();
    // Such as "ca. 72-76"
    let end = number.rfind(|c: char| c.is_ascii_digit())? + 1;
    let (number, after) = number.split_at(end);
    let is_number = |c: char| c.is_ascii_digit() || "ca. -–".contains(c);
    (dotted.chars().all(is_dot) && dots <= 2 && number.chars().all(is_number))
        .then(|| (text[..at].trim_end(), beat, dots, number, after.trim()))
}

/// Words within a `<direction-type>`, with the speed as such.
fn words_xml(text: &str) -> String {
    let words = |t: &str| format!("<words>{}</words>", escape(t));
    let Some((before, beat, dots, number, after)) = metronome(text) else {
        return words(text);
    };
    let brackets = before.ends_with('(') && after.starts_with(')');
    let (before, after) = if brackets {
        (before[..before.len() - 1].trim_end(), after[1..].trim_start())
    } else {
        (before, after)
    };
    let next = "</direction-type><direction-type>";
    let mut out = String::new();
    if !before.is_empty() {
        let _ = write!(out, "{}{next}", words(before));
    }
    let dots = "<beat-unit-dot/>".repeat(dots);
    let shown = if brackets { "yes" } else { "no" };
    let _ = write!(
        out,
        "<metronome parentheses=\"{shown}\"><beat-unit>{beat}</beat-unit>{dots}<per-minute>{number}</per-minute></metronome>"
    );
    if !after.is_empty() {
        let _ = write!(out, "{next}{}", words(after));
    }
    out
}

/// One measure of a system.
struct Measure {
    /// Index within the staves.
    index: usize,
    /// Barlines at its left (only repeats) and right.
    opens: bool,
    ends: Option<BarlineKind>,
}

/// Distance of an octave line from the last barline, in staff spacings, if it goes on in the next system.
const MAX_OPEN: f32 = 0.5;

/// The other half of an octave line that goes on in the next system, or that comes from the one before.
fn continued<'a>(page: &'a Page, line: &OctaveLine, next: bool) -> Option<&'a OctaveLine> {
    let index = page.systems.iter().position(|s| s.staves.contains(&line.staff))?;
    let other = page.systems.get(if next { index + 1 } else { index.checked_sub(1)? })?;
    let own = &page.systems[index];
    if own.staves.len() != other.staves.len() {
        return None;
    }
    let staff = line.staff - own.staves.start + other.staves.start;
    let joined = |both| is_one_line([page; 2], both);
    let mut lines = page.octaves.iter().filter(|o| o.staff == staff);
    lines.find(|o| joined(if next { [line, o] } else { [o, line] }))
}

/// Do these octave lines on two staves form a single one? Both can be on the same page.
fn is_one_line(pages: [&Page; 2], [a, b]: [&OctaveLine; 2]) -> bool {
    // The first half goes up to the end of the staff, the second one begins before the first note.
    let bars = pages[0].barlines.iter().filter(|x| x.staff == a.staff).map(|x| x.x);
    let end = bars.fold(f32::MIN, f32::max) - MAX_OPEN * pages[0].staves[a.staff].spacing_at(a.to.0);
    let mut notes = pages[1].heads.iter().filter(|h| h.staff == b.staff);
    a.above == b.above && a.to.0 >= end && notes.all(|h| h.x > b.from.0)
}

/// The hairpin with which one goes on in the next system: both are the halves of a single one.
pub fn second_half(page: &Page, first: usize) -> Option<usize> {
    let half = resumed(page, &page.hairpins[first], true)?;
    page.hairpins.iter().position(|h| std::ptr::eq(h, half))
}

/// The other half of a hairpin that goes on in the next system, or that comes from the one before.
fn resumed<'a>(page: &'a Page, hairpin: &Hairpin, next: bool) -> Option<&'a Hairpin> {
    let index = page.systems.iter().position(|s| s.staves.contains(&hairpin.staff))?;
    let other = page.systems.get(if next { index + 1 } else { index.checked_sub(1)? })?;
    let own = &page.systems[index];
    if own.staves.len() != other.staves.len() {
        return None;
    }
    let staff = hairpin.staff - own.staves.start + other.staves.start;
    let joined = |halves| are_halves([page; 2], halves);
    let mut found = page.hairpins.iter().filter(|h| h.staff == staff);
    found.find(|h| joined(if next { [hairpin, h] } else { [h, hairpin] }))
}

/// Lines that go on from the last system of a page to the first one of the next page. `lines`: the staves of an instrument
/// in both systems, unless they are left out there.
pub(crate) fn join([first, second]: [&mut Writer; 2], lines: &[[Option<usize>; 2]]) {
    let pages = [first.page, second.page];
    for staves in lines.iter().filter_map(|&[a, b]| Some([a?, b?])) {
        // Other staves can be left out before or behind the break, but both halves need the same number.
        let number = wedge_number(pages[0], staves[0]);
        let hairpins = pages.map(|p| &p.hairpins[..]);
        if let Some(both) = pair(hairpins, |i, h| h.staff == staves[i], |h| are_halves(pages, h)) {
            first.hairpins[1].push((both[0], number));
            second.hairpins[0].push((both[1], number));
        }
        let octaves = pages.map(|p| &p.octaves[..]);
        if let Some(both) = pair(octaves, |i, o| o.staff == staves[i], |o| is_one_line(pages, o)) {
            first.octaves[1].push((both[0], number));
            second.octaves[0].push((both[1], number));
        }
        let mut trills = first.trills.iter_mut().filter(|t| t.leaves == Some(staves[0]));
        let mut others = second.trills.iter_mut().filter(|t| t.comes == Some(staves[1]));
        if let (Some(a), Some(b)) = (trills.next(), others.next()) {
            (a.stops, b.starts) = (false, false);
            let number = a.number.or(b.number);
            (a.number, b.number) = (number, number);
        }
    }
    // As in the systems of a page, the pedal can be printed below another staff.
    let own = |i: usize, l: &PedalLine| lines.iter().any(|both| both[i] == Some(l.staff));
    let last = pages[0].pedal_lines.iter().rposition(|l| own(0, l));
    let next = pages[1].pedal_lines.iter().position(|l| own(1, l));
    if let (Some(a), Some(b)) = (last, next)
        && !pages[0].pedal_lines[a].closes
        && !pages[1].pedal_lines[b].opens
    {
        (first.pedals[1], second.pedals[0]) = (Some(a), Some(b));
    }
}

/// The first two of these symbols on both sides of a page break that belong together
fn pair<T>(all: [&[T]; 2], is_own: impl Fn(usize, &T) -> bool, is_one: impl Fn([&T; 2]) -> bool) -> Option<[usize; 2]> {
    let own = |i: usize| (0..all[i].len()).filter(|&k| is_own(i, &all[i][k])).collect::<Vec<_>>();
    let next = own(1);
    let mut pairs = own(0).into_iter().flat_map(|a| next.iter().map(move |&b| [a, b]));
    pairs.find(|&[a, b]| is_one([&all[0][a], &all[1][b]]))
}

/// Hairpins of the staves of a system can overlap, so they are told apart by numbers.
fn wedge_number(page: &Page, staff: usize) -> usize {
    let system = page.systems.iter().find(|s| s.staves.contains(&staff));
    staff - system.map_or(0, |s| s.staves.start) + 1
}

/// Do these hairpins on two staves form a single one? Both can be on the same page.
fn are_halves(pages: [&Page; 2], halves: [&Hairpin; 2]) -> bool {
    let above = |i: usize| {
        let (x, y) = halves[i].middle();
        y < pages[i].staves[halves[i].staff].center_y(x)
    };
    let bars = pages[0].barlines.iter().filter(|b| b.staff == halves[0].staff);
    let end = bars.map(|b| b.x).fold(f32::MIN, f32::max);
    let notes = pages[1].heads.iter().filter(|h| h.staff == halves[1].staff);
    let start = notes.map(|h| h.x).fold(f32::MAX, f32::min);
    let s = pages[0].staves[halves[0].staff].spacing_at(halves[0].to.0);
    above(0) == above(1) && goes_on(halves, [end, start], pages.map(|p| &p.dynamics[..]), s)
}

/// Do two hairpins form a single one? The first one goes up to the last barline of its staff at `end`, the second one
/// begins before the first note of the other staff at `start`, and nothing is written between them. `dynamics` of the page
/// of each one, `s`: staff spacing.
fn goes_on([a, b]: [&Hairpin; 2], [end, start]: [f32; 2], dynamics: [&[Dynamic]; 2], s: f32) -> bool {
    let marked = dynamics[0].iter().any(|d| d.staff == a.staff && d.x > a.to.0)
        || dynamics[1].iter().any(|d| d.staff == b.staff && d.x < b.from.0);
    a.kind == b.kind && a.to.0 >= end - s && b.from.0 < start && !marked
}

/// Does a bracket for the pedal go on in the next line, or come from the one before?
fn pedal_goes_on(page: &Page, line: &PedalLine, next: bool) -> bool {
    let open = if next { !line.closes } else { !line.opens };
    let Some(index) = page.systems.iter().position(|s| s.staves.contains(&line.staff)) else {
        return false;
    };
    let other = if next { Some(index + 1) } else { index.checked_sub(1) };
    let Some(other) = other.and_then(|i| page.systems.get(i)) else {
        return false;
    };
    let mut own = page.pedal_lines.iter().filter(|l| other.staves.contains(&l.staff));
    let nearest = if next { own.next() } else { own.next_back() };
    open && nearest.is_some_and(|o| if next { !o.opens } else { !o.closes })
}

/// A hairpin or an octave line, seen from a measure where it starts or stops.
struct Wedge {
    /// Both ends on the page
    from: f32,
    to: f32,
    /// Their tags in MusicXML
    tags: [String; 2],
    spacing: f32,
    above: bool,
    is_hairpin: bool,
    starts: bool,
    stops: bool,
    /// Numbers of the event before which it starts and of the one after which it stops.
    start: Option<usize>,
    stop: Option<usize>,
    /// Does it stop before that event, because the next one starts there?
    early: bool,
}

/// The first and last note of the slur that a hairpin goes along: it is printed a little shorter, but it means all of them.
fn along_slur(page: &Page, h: &Hairpin) -> Option<(f32, f32)> {
    let s = page.staves[h.staff].spacing_at(h.from.0);
    let own = |c: &&Curve| c.kind == CurveKind::Slur && c.staff == h.staff;
    let along = |c: &&Curve| matches!(&c.parts[..], [points] if goes_along(h, points, s));
    let slur = page.curves.iter().filter(own).find(along).filter(|_| !h.manual)?;
    Some((page.heads[slur.from].x, page.heads[slur.to].x))
}

/// `points` of the slur, `s`: staff spacing.
fn goes_along(h: &Hairpin, points: &[(f32, f32)], s: f32) -> bool {
    /// Distances of both ends and between the lines
    const LEFT: f32 = 1.0;
    const RIGHT: f32 = 2.6;
    const APART: f32 = 3.0;
    let (Some(a), Some(b)) = (points.first(), points.last()) else {
        return false;
    };
    let middle = points[points.len() / 2].1;
    (h.from.0 - a.0).abs() < LEFT * s
        && (0.0..RIGHT * s).contains(&(b.0 - h.to.0))
        && (h.middle().1 - middle).abs() < APART * s
}

/// The part of the way to the next note where a hairpin still begins with the note before it
const BEHIND: f32 = 0.4;

impl Wedge {
    /// `places`: the events of the first voice, from left to right.
    fn settle(&mut self, places: &[f32]) {
        let (from, to) = (self.from, self.to);
        let last = places.len().saturating_sub(1);
        let mut first = places
            .iter()
            .position(|&x| x >= from - BEFORE * self.spacing)
            .unwrap_or(last);
        // A hairpin can begin only behind the dynamics or the dots of its first note.
        if self.is_hairpin
            && let Some([before, next]) = places.get(..=first).and_then(|p| p.last_chunk())
            && *next > from
            && from - before < BEHIND * (next - before)
        {
            first -= 1;
        }
        self.start = self.starts.then_some(first);
        let end = places
            .iter()
            .rposition(|&x| x <= to + AFTER * self.spacing)
            .unwrap_or(0);
        self.stop = self.stops.then_some(self.start.map_or(end, |s| end.max(s)));
    }
}

/// Hairpins with the same number do not overlap: each one stops before the next one starts.
fn separate(wedges: &mut [Wedge]) {
    for k in 0..wedges.len() {
        let w = &wedges[k];
        let next = wedges
            .iter()
            .filter(|o| o.is_hairpin == w.is_hairpin && o.from > w.from);
        let start = next.filter_map(|o| o.start).min();
        // It needs at least one note of its own.
        let start = start.filter(|&s| w.stop.is_some_and(|stop| s <= stop) && w.start.is_none_or(|own| own < s));
        if let Some(start) = start {
            (wedges[k].stop, wedges[k].early) = (Some(start), true);
        }
    }
}

/// Staves of an instrument in a system, `None` for those that are left out there because they do not play.
pub(crate) type Lines = [Option<usize>];

type Time = (u32, u32, Option<MeterSymbol>);

/// What stays valid from one measure to the next, also on the next page.
#[derive(Clone, Default)]
pub(crate) struct Before {
    /// Number and duration of the last measure.
    number: u32,
    duration: u32,
    length: Option<u32>,
    time: Option<Time>,
    key: Option<i32>,
    clefs: Vec<ClefSign>,
    /// Staves that are left out.
    hidden: Vec<bool>,
    /// Staves of a single line
    single: Vec<bool>,
}

impl Before {
    /// `clefs`: the usual ones, for staves that do not play at the beginning.
    pub(crate) fn with_clefs(clefs: Vec<ClefSign>) -> Self {
        Self {
            clefs,
            ..Self::default()
        }
    }
}

/// End of a curve that goes on at the next page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Crossing {
    pub head: usize,
    pub tie: bool,
    pub above: bool,
    /// Does it begin here?
    pub starts: bool,
    /// Tells slurs apart.
    pub number: usize,
}

pub(crate) struct Writer<'a> {
    page: &'a Page,
    pub sounds: Vec<Sound>,
    pub crossings: Vec<Crossing>,
    /// Added to the ids: only the first one is empty.
    pub prefix: String,
    /// Heads before a breath mark.
    breaths: Vec<usize>,
    /// Number of the arpeggio in front of a head.
    arpeggios: Vec<Option<usize>>,
    /// Bracket of which a head is the lowest or highest one
    brackets: Vec<Option<(usize, &'static str)>>,
    pub endings: Vec<Bracket>,
    /// Number of each slur, so that those that overlap can be told apart.
    pub slurs: Vec<usize>,
    trills: Vec<LongTrill>,
    /// Hairpins that come from the page before, and those that go on on the next one, with the number of the whole one
    hairpins: [Vec<(usize, usize)>; 2],
    octaves: [Vec<(usize, usize)>; 2],
    /// The same for brackets for the pedal
    pedals: [Option<usize>; 2],
    /// Chord symbols with their meaning, `None` for any other text
    chords: Vec<(ChordPlace, &'a ChordSymbol, Option<Harmony>)>,
    length: u32,
    out: String,
}

/// The usual meter for measures of this length, according to the notes.
pub(crate) fn usual_meter(page: &Page, length: u32) -> (u32, u32) {
    let (beats, beat_type, _) = Writer {
        length,
        ..Writer::new(page)
    }
    .usual_meter();
    (beats, beat_type)
}

impl<'a> Writer<'a> {
    fn new(page: &'a Page) -> Self {
        let meter = page.meter.as_ref().map(|m| m.length());
        Self {
            page,
            sounds: sounds(page),
            crossings: Vec::new(),
            prefix: String::new(),
            endings: Vec::new(),
            breaths: before_breaths(&page.dynamics, &page.heads),
            arpeggios: arpeggio_numbers(&page.articulations, &page.heads, &page.systems),
            brackets: bracket_ends(page),
            slurs: slur_numbers(page),
            trills: long_trills(page),
            hairpins: Default::default(),
            octaves: Default::default(),
            pedals: [None; 2],
            chords: Vec::new(),
            length: page.rhythm.length.or(meter).unwrap_or(WHOLE),
            out: String::new(),
        }
    }

    fn chord_place(&mut self, c: &ChordSymbol, centered: bool) -> ChordPlace {
        /// Half the width of a head
        const HEAD: f32 = 0.6;
        let page = self.page;
        let staff = &page.staves[c.staff];
        let s = staff.spacing_at(c.x);
        // The place below it, at a right angle to the staff
        let slope = (staff.y_at(0.0, c.x + s) - staff.y_at(0.0, c.x - s)) / (2.0 * s);
        let shift = slope * (staff.center_y(c.x) - c.y);
        let printed = if centered { c.x } else { c.left + HEAD * s } - shift;
        let x = c.on.unwrap_or(printed);
        let measure = measure_index(&page.barlines, c.staff, x);
        self.length = page.rhythm.length_in(c.staff, measure).unwrap_or(self.length);
        let (onset, far) = self.time_of(c.staff, measure, x);
        ChordPlace { measure, onset, x, far }
    }

    /// The time at a place in a measure, and the distance from the nearest note in staff spacings.
    fn time_of(&self, staff: usize, measure: usize, x: f32) -> (u32, f32) {
        /// Largest distance between a symbol and its note
        const NEAR: f32 = 1.5;
        /// Others are at multiples of an eighth.
        const GRID: u32 = WHOLE / 8;
        let page = self.page;
        let s = page.staves[staff].spacing_at(x);
        // Place and time of the notes and rests of all staves
        let mut events: Vec<(f32, u32)> = Vec::new();
        let system = page.systems.iter().find(|y| y.staves.contains(&staff));
        for i in system.into_iter().flat_map(|y| y.staves.clone()) {
            let own = self.events(i, measure);
            let placed = placed(&own, self.length, &page.staves[i]).into_iter().flatten();
            events.extend(placed.filter(|p| !own[p.1].full_rest).map(|(t, e, _)| (own[e].x, t)));
        }
        events.sort_by(|a, b| a.0.total_cmp(&b.0));
        let distance = |e: &(f32, u32)| (e.0 - x).abs() / s;
        let nearest = events.iter().min_by(|a, b| distance(a).total_cmp(&distance(b)));
        let far = nearest.map_or(f32::MAX, distance);
        if let Some(e) = nearest.filter(|_| far < NEAR) {
            return (e.1, far);
        }
        // Between two notes
        let barline = page.barlines.iter().filter(|b| b.staff == staff).nth(measure);
        let end = (barline.map_or(page.staves[staff].x1, |b| b.x), self.length);
        let after = events.iter().find(|e| e.0 > x).copied().unwrap_or(end);
        let onset = events.iter().rfind(|e| e.0 <= x).map_or(0, |before| {
            let share = ((x - before.0) / (after.0 - before.0).max(1.0)).clamp(0.0, 1.0);
            let exact = before.1 as f32 + share * after.1.saturating_sub(before.1) as f32;
            ((exact / GRID as f32).round() as u32 * GRID).max(before.1)
        });
        (onset, far)
    }

    pub(crate) fn with_chords(page: &'a Page) -> Self {
        let german = is_german(&page.chords);
        let places = chord_places(page);
        Self {
            chords: places
                .into_iter()
                .zip(&page.chords)
                .map(|(p, c)| (p, c, harmony(&c.text, german)))
                .collect(),
            ..Self::new(page)
        }
    }

    /// The measures of an instrument. `lines`: its staves in each system, `ids`: also of the measures.
    pub(crate) fn part(&mut self, lines: &[Vec<Option<usize>>], before: &mut Before, ids: bool) -> String {
        let page = self.page;
        let first = page.rhythm.length.or(page.meter.as_ref().map(|m| m.length()));
        self.length = before.length.or(first).unwrap_or(WHOLE);
        let mut new_page = before.key.is_some();
        for (index, (system, lines)) in page.systems.iter().zip(lines).enumerate() {
            for (i, measure) in self.measures(&system.staves).into_iter().enumerate() {
                let length = page.rhythm.length_in(system.staves.start, measure.index);
                let changed = length.is_some_and(|n| n != self.length);
                self.length = length.unwrap_or(self.length);
                let duration = self.duration(&system.staves, measure.index);
                let short = duration < self.length;
                // Pickups and the second half of a measure divided by a repeat are not counted.
                let implicit = short && (before.key.is_none() || before.duration + duration == self.length);
                if !implicit {
                    before.number += 1;
                }
                before.duration = duration;
                let label = match (implicit, before.number) {
                    (false, n) => format!("number=\"{n}\""),
                    (true, 0) => "number=\"0\" implicit=\"yes\"".into(),
                    (true, n) => format!("number=\"X{n}\" implicit=\"yes\""),
                };
                // Connects the engraving with the page; an id may occur only once.
                let id = if ids {
                    format!(" id=\"{}bar-{index}-{}\"", self.prefix, measure.index)
                } else {
                    String::new()
                };
                let _ = writeln!(self.out, "<measure {label}{id}>");
                if i == 0 && before.key.is_some() {
                    let new = if new_page { "page" } else { "system" };
                    let _ = writeln!(self.out, "<print new-{new}=\"yes\"/>");
                }
                new_page = false;
                let brackets = self
                    .endings
                    .iter()
                    .filter(|b| (b.system, b.measure) == (index, measure.index));
                let (begins, stops) = brackets.fold(Default::default(), |a: (String, String), b| b.join(a));
                if measure.opens {
                    self.barline("left", Some("heavy-light"), &begins, Some("forward"));
                } else if !begins.is_empty() {
                    self.barline("left", None, &begins, None);
                }
                let clefs = lines.iter().zip(&before.clefs);
                let mut kinds = clefs.map(|(s, usual)| s.map_or(usual.0, |s| page.clefs[s].kind));
                let key = if kinds.all(|kind| kind == ClefKind::Percussion) {
                    0
                } else {
                    page.key_at(index, measure.index)
                };
                let here = |c: &MeterChange| (c.system, c.measure) == (index, measure.index);
                let changed = changed || page.meter_changes.iter().any(here);
                // It is usually not printed again on later pages.
                let printed = page.meter.as_ref().filter(|m| m.length() == self.length);
                let printed = printed.filter(|_| index == 0 && i == 0).map(|m| (m.beats, m.beat_type));
                let time = match before.time {
                    Some(t) if !changed && printed.is_none_or(|p| p == (t.0, t.1)) => None,
                    _ => Some(self.time_at(index, measure.index)),
                };
                if i == 0 {
                    self.attributes(before, key, time, lines);
                } else {
                    self.changes(before, key, time);
                }
                before.length = Some(self.length);
                let staves = system.staves.clone();
                let jumps = || {
                    page.jumps
                        .iter()
                        .enumerate()
                        .filter(|(_, j)| j.measure == measure.index && staves.contains(&j.staff))
                };
                let written = |begins: bool| -> String {
                    let own = jumps().filter(|(_, j)| j.kind.begins() == begins);
                    let own = own.filter_map(|(k, j)| {
                        let line = lines.iter().position(|l| *l == Some(j.staff))?;
                        Some(repeats::jump_xml(
                            j,
                            &format!("{}jump-{k}", self.prefix),
                            line + 1,
                            duration,
                        ))
                    });
                    own.collect()
                };
                let (start, end) = (written(true), written(false));
                self.out.push_str(&start);
                self.notes(lines, measure.index, duration);
                for (clef, staff) in before.clefs.iter_mut().zip(lines) {
                    let changes = staff.map_or(Vec::new(), |s| self.clef_changes(s, measure.index));
                    if let Some(c) = changes.last() {
                        *clef = c.sign();
                    }
                }
                self.out.push_str(&end);
                match measure.ends {
                    Some(BarlineKind::Double) => self.barline("right", Some("light-light"), &stops, None),
                    Some(BarlineKind::Final) => self.barline("right", Some("light-heavy"), &stops, None),
                    Some(BarlineKind::RepeatEnd | BarlineKind::RepeatBoth) => {
                        self.barline("right", Some("light-heavy"), &stops, Some("backward"));
                    }
                    _ if !stops.is_empty() => self.barline("right", None, &stops, None),
                    _ => {}
                }
                self.out.push_str("</measure>\n");
            }
        }
        std::mem::take(&mut self.out)
    }

    fn barline(&mut self, side: &str, style: Option<&str>, endings: &str, repeat: Option<&str>) {
        let style = style.map_or_else(String::new, |s| format!("<bar-style>{s}</bar-style>"));
        let repeat = repeat.map_or_else(String::new, |r| format!("<repeat direction=\"{r}\"/>"));
        let _ = writeln!(
            self.out,
            "<barline location=\"{side}\">{style}{endings}{repeat}</barline>"
        );
    }

    /// Measures of a system that contain notes or rests.
    fn measures(&self, staves: &Range<usize>) -> Vec<Measure> {
        let bars = |staff: usize| -> Vec<&Barline> { self.page.barlines.iter().filter(|b| b.staff == staff).collect() };
        let all: Vec<Vec<&Barline>> = staves.clone().map(bars).collect();
        let count = all.iter().map(Vec::len).max().unwrap_or(0);
        let model = all.iter().find(|b| b.len() == count).cloned().unwrap_or_default();
        let opens = |b: &Barline| matches!(b.kind, BarlineKind::RepeatStart | BarlineKind::RepeatBoth);
        (0..=count)
            .filter(|&m| staves.clone().any(|s| !self.events(s, m).is_empty()))
            .map(|m| Measure {
                index: m,
                opens: m > 0 && opens(model[m - 1]),
                ends: model.get(m).map(|b| b.kind),
            })
            .collect()
    }

    fn events(&self, staff: usize, measure: usize) -> Vec<Event> {
        events(
            &self.page.staves[staff],
            staff,
            measure,
            &self.page.heads,
            &self.page.rests,
        )
    }

    /// Duration of a measure: that of its longest voice in any staff.
    fn duration(&self, staves: &Range<usize>, measure: usize) -> u32 {
        staves
            .clone()
            .flat_map(|s| {
                let events = self.events(s, measure);
                placed(&events, self.length, &self.page.staves[s])
            })
            .flatten()
            .map(|(onset, _, duration)| onset + duration)
            .max()
            .unwrap_or(self.length)
    }

    /// The meter of the measures if it is not printed: 3/4 and 6/8 are as long, and only the notes tell which one it is.
    fn usual_meter(&self) -> (u32, u32, Option<MeterSymbol>) {
        /// Length of two groups of three eighths or of three groups of two
        const SIX: u32 = WHOLE * 3 / 4;
        if self.length != SIX && self.length != 2 * SIX {
            return common_meter(self.length, false);
        }
        let page = self.page;
        let (mut threes, mut twos) = (0, 0);
        for system in &page.systems {
            if page
                .rhythm
                .length_at(system.staves.start)
                .is_some_and(|n| n != self.length)
            {
                continue;
            }
            for measure in self.measures(&system.staves) {
                for staff in system.staves.clone() {
                    let events = self.events(staff, measure.index);
                    for voice in placed(&events, self.length, &self.page.staves[staff]) {
                        for part in 0..self.length / SIX {
                            // Does a note begin at one of these eighths?
                            let at = |n: u32| voice.iter().any(|v| v.0 == part * SIX + n * SIX / 6);
                            match (at(2) || at(4), at(3)) {
                                (false, true) => threes += 1,
                                (true, false) => twos += 1,
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
        common_meter(self.length, threes > twos)
    }

    /// Time signature in this measure.
    fn time_at(&self, system: usize, measure: usize) -> Time {
        let changes = &self.page.meter_changes;
        let valid = changes.iter().rfind(|c| (c.system, c.measure) <= (system, measure));
        let printed = |m: &Meter| (m.beats, m.beat_type, m.symbol);
        let fits = |m: &&Meter| m.length() == self.length;
        // Other lengths come from another piece on the page.
        let main = self.page.meter.as_ref();
        let first = main.filter(|m| fits(m) || (system, measure) == (0, 0));
        let found = valid.map(|c| &c.meter).filter(fits).or(first);
        found.map_or_else(|| self.usual_meter(), printed)
    }

    /// A new key or time signature within a line
    fn changes(&mut self, before: &mut Before, key: i32, time: Option<Time>) {
        let mut xml = String::new();
        if before.key.replace(key) != Some(key) {
            xml.push_str(&key_xml(key));
        }
        if let Some(time) = time {
            before.time = Some(time);
            xml.push_str(&time_xml(time));
        }
        if !xml.is_empty() {
            let _ = writeln!(self.out, "<attributes>{xml}</attributes>");
        }
    }

    /// Writes what differs from the measure before. Then `before.clefs` are those of these staves; at the beginning, they
    /// are the usual ones for staves that do not play yet.
    fn attributes(&mut self, before: &mut Before, key: i32, time: Option<Time>, lines: &Lines) {
        let page = self.page;
        let begins = before.key.is_none();
        let mut xml = String::new();
        if begins {
            let _ = write!(xml, "<divisions>{DIVISIONS}</divisions>");
        }
        if before.key != Some(key) {
            xml.push_str(&key_xml(key));
        }
        if let Some(time) = time {
            xml.push_str(&time_xml(time));
        }
        if begins && lines.len() > 1 {
            let _ = write!(xml, "<staves>{}</staves>", lines.len());
        }
        for (i, (staff, usual)) in lines.iter().zip(&mut before.clefs).enumerate() {
            let clef = staff.map_or(*usual, |s| page.clefs[s].sign());
            if begins || *usual != clef {
                xml.push_str(&clef_xml(i, clef));
            }
            *usual = clef;
        }
        before.single.resize(lines.len(), false);
        for (i, (staff, usual)) in lines.iter().zip(&mut before.single).enumerate() {
            let single = staff.map_or(*usual, |s| page.staves[s].single);
            if *usual != single {
                let (number, count) = (i + 1, if single { 1 } else { LINES });
                let _ = write!(
                    xml,
                    "<staff-details number=\"{number}\"><staff-lines>{count}</staff-lines></staff-details>"
                );
            }
            *usual = single;
        }
        before.hidden.resize(lines.len(), false);
        for (i, (staff, hidden)) in lines.iter().zip(&mut before.hidden).enumerate() {
            if *hidden != staff.is_none() {
                *hidden = staff.is_none();
                let shown = if *hidden { "no" } else { "yes" };
                let number = i + 1;
                let _ = write!(xml, "<staff-details number=\"{number}\" print-object=\"{shown}\"/>");
            }
        }
        before.key = Some(key);
        before.time = time.or(before.time);
        if !xml.is_empty() {
            let _ = writeln!(self.out, "<attributes>{xml}</attributes>");
        }
    }

    fn clef_changes(&self, staff: usize, measure: usize) -> Vec<Clef> {
        let page = self.page;
        let own = page.clef_changes.iter().filter(|c| c.staff == staff);
        own.filter(|c| measure_index(&page.barlines, staff, c.x) == measure)
            .copied()
            .collect()
    }

    fn notes(&mut self, lines: &Lines, measure: usize, length: u32) {
        let page = self.page;
        // Position within the measure
        let mut cursor = 0;
        for (k, staff) in lines.iter().enumerate() {
            let Some(staff) = *staff else {
                self.shift(&mut cursor, 0);
                let (voice, number) = (4 * k + 1, k + 1);
                let _ = writeln!(
                    self.out,
                    "<note print-object=\"no\"><rest measure=\"yes\"/><duration>{length}</duration><voice>{voice}</voice><staff>{number}</staff></note>"
                );
                cursor = length;
                continue;
            };
            let events = self.events(staff, measure);
            let marks = self.marks(staff, measure, &events);
            let mut clefs = self.clef_changes(staff, measure).into_iter().peekable();
            let mut wedges = self.wedges(staff, measure);
            let own = self
                .chords
                .iter()
                .filter(|c| c.1.staff == staff && c.0.measure == measure);
            let mut chords: Vec<_> = own.map(|c| (c.0.onset, chord_xml(c.1, c.2.as_ref()))).collect();
            // In a measure without notes, marks stand at their own time as well.
            for (_, x, mark, above) in marks.iter().filter(|m| m.0.is_none()) {
                let place = if *above { "above" } else { "below" };
                let xml = format!("<direction placement=\"{place}\"><direction-type>{mark}</direction-type>");
                chords.push((self.time_of(staff, measure, *x).0, (xml, "direction")));
            }
            chords.sort_by_key(|c| c.0);
            for (v, voice) in placed(&events, self.length, &self.page.staves[staff])
                .into_iter()
                .enumerate()
            {
                let (mut beamed, mut small_beamed) = (false, false);
                self.shift(&mut cursor, 0);
                // Beams join notes shorter than a quarter.
                let short = |e: usize| {
                    let mut heads = events[e].heads.iter();
                    heads.any(|&h| page.heads[h].value > 4)
                };
                let order: Vec<usize> = voice.iter().map(|v| v.1).collect();
                let brackets = tuplets(&events, &order);
                let places = order.iter().map(|&e| events[e].x).collect::<Vec<_>>();
                let mut wedges = std::mem::take(&mut wedges);
                wedges.iter_mut().for_each(|w| w.settle(&places));
                separate(&mut wedges);
                let onsets: Vec<u32> = voice.iter().skip(1).map(|v| v.0).collect();
                for (i, (onset, e, duration)) in voice.into_iter().enumerate() {
                    self.shift(&mut cursor, onset);
                    let next = onsets.get(i).copied().unwrap_or(u32::MAX);
                    for (time, xml) in chords.extract_if(.., |c| c.0 < next) {
                        self.chord_symbol(k, xml, time as i32 - onset as i32);
                    }
                    while let Some(c) = clefs.next_if(|c| c.x < events[e].x) {
                        self.clef(k, &c);
                    }
                    self.directions(k, wedges.iter().filter(|w| w.stop == Some(i) && w.early), false);
                    self.directions(k, wedges.iter().filter(|w| w.start == Some(i)), true);
                    for (.., mark, above) in marks.iter().filter(|m| m.0 == Some(e)) {
                        let place = if *above { "above" } else { "below" };
                        let _ = writeln!(
                            self.out,
                            "<direction placement=\"{place}\"><direction-type>{mark}</direction-type><staff>{}</staff></direction>",
                            k + 1
                        );
                    }
                    // The notes of a voice can be on the neighboring staff.
                    let own = events[e].heads.first().map_or(staff, |&h| page.heads[h].staff);
                    let context = Context {
                        staff: lines.iter().position(|l| *l == Some(own)).unwrap_or(k) + 1,
                        voice: 4 * k + v + 1,
                        duration,
                        tuplet: brackets[i],
                        beamable: {
                            // A group of grace notes can stand between two notes under a beam.
                            let mut next = order[i + 1..].iter();
                            short(e)
                                && next
                                    .find(|&&n| events[n].grace == events[e].grace)
                                    .is_some_and(|&n| short(n))
                        },
                    };
                    let beamed = if events[e].grace {
                        &mut small_beamed
                    } else {
                        &mut beamed
                    };
                    self.event(&events[e], &context, beamed);
                    cursor += duration;
                    self.directions(k, wedges.iter().filter(|w| w.stop == Some(i) && !w.early), false);
                }
                clefs.by_ref().for_each(|c| self.clef(k, &c));
            }
            clefs.for_each(|c| self.clef(k, &c));
            // Without any note or rest
            for (time, xml) in chords {
                self.chord_symbol(k, xml, time as i32 - cursor as i32);
            }
            self.directions(k, wedges.iter().filter(|w| w.starts), true);
            self.directions(k, wedges.iter().filter(|w| w.stops), false);
        }
        // Readers expect the measure to end where its longest voice ends.
        if cursor < length {
            self.shift(&mut cursor, length);
        }
    }

    /// A chord symbol, `offset` after the current position.
    fn chord_symbol(&mut self, staff: usize, (start, end): (String, &str), offset: i32) {
        let offset = if offset == 0 {
            String::new()
        } else {
            format!("<offset>{offset}</offset>")
        };
        let staff = staff + 1;
        let _ = writeln!(self.out, "{start}{offset}<staff>{staff}</staff></{end}>");
    }

    fn clef(&mut self, staff: usize, clef: &Clef) {
        let xml = clef_xml(staff, clef.sign());
        let _ = writeln!(self.out, "<attributes>{xml}</attributes>");
    }

    fn shift(&mut self, cursor: &mut u32, to: u32) {
        let (tag, duration) = if to < *cursor {
            ("backup", *cursor - to)
        } else {
            ("forward", to - *cursor)
        };
        if duration > 0 {
            let _ = writeln!(self.out, "<{tag}><duration>{duration}</duration></{tag}>");
        }
        *cursor = to;
    }

    /// Hairpins and octave lines that start or stop in a measure.
    fn wedges(&self, staff: usize, measure: usize) -> Vec<Wedge> {
        let page = self.page;
        let at = |x: f32| measure_index(&page.barlines, staff, x);
        // Lines can reach beyond the last barline, but they stop in the last measure.
        let bars = page.barlines.iter().filter(|b| b.staff == staff).count();
        let notes = page.heads.iter().filter(|h| h.staff == staff).map(|h| h.measure);
        let last = notes.max().unwrap_or(0).max(bars.saturating_sub(1));
        let own = page.hairpins.iter().enumerate().filter(|(_, h)| h.staff == staff);
        // Both halves of a line that goes on in the next system need the same number.
        let number = wedge_number(page, staff);
        let across = |halves: &[Vec<(usize, usize)>; 2], i: usize| {
            [0, 1].map(|side| halves[side].iter().find(|half| half.0 == i).map(|half| half.1))
        };
        let hairpins = own.map(|(i, h)| {
            let kind = match h.kind {
                HairpinKind::Crescendo => "crescendo",
                HairpinKind::Diminuendo => "diminuendo",
            };
            let across = across(&self.hairpins, i);
            let number = across[0].unwrap_or(number);
            let tag = |kind: &str| format!("<wedge type=\"{kind}\" number=\"{number}\"/>");
            let above = h.middle().1 < page.staves[staff].center_y(h.middle().0);
            let (from, to) = along_slur(page, h).unwrap_or((h.from.0, h.to.0));
            let ends = [false, true].map(|next| resumed(page, h, next).is_none() && across[next as usize].is_none());
            (from, to, above, [tag(kind), tag("stop")], ends, true)
        });
        let lines = page.octaves.iter().enumerate().filter(|(_, o)| o.staff == staff);
        let lines = lines.map(|(i, o)| {
            // The notes are printed lower than they sound, or higher.
            let kind = if o.above { "down" } else { "up" };
            let across = across(&self.octaves, i);
            let number = across[0].unwrap_or(number);
            let tag = |kind: &str| format!("<octave-shift type=\"{kind}\" size=\"8\" number=\"{number}\"/>");
            let ends = [false, true].map(|next| continued(page, o, next).is_none() && across[next as usize].is_none());
            (o.from.0, o.to.0, o.above, [tag(kind), tag("stop")], ends, false)
        });
        let all = hairpins
            .chain(lines)
            .map(|(from, to, above, tags, [starts, stops], is_hairpin)| Wedge {
                from,
                to,
                tags,
                spacing: page.staves[staff].spacing_at(from),
                above,
                is_hairpin,
                starts: starts && at(from) == measure,
                stops: stops && at(to).min(last) == measure,
                start: None,
                stop: None,
                early: false,
            });
        all.filter(|w| w.starts || w.stops).collect()
    }

    fn directions<'w>(&mut self, staff: usize, wedges: impl Iterator<Item = &'w Wedge>, start: bool) {
        for w in wedges {
            let tag = &w.tags[!start as usize];
            let place = if w.above { "above" } else { "below" };
            let number = staff + 1;
            let _ = writeln!(
                self.out,
                "<direction placement=\"{place}\"><direction-type>{tag}</direction-type><staff>{number}</staff></direction>"
            );
        }
    }

    /// Words and dynamics of a measure with the event they belong to, their place, and whether they are above the staff.
    fn marks(&self, staff: usize, measure: usize, events: &[Event]) -> Vec<(Option<usize>, f32, String, bool)> {
        let page = self.page;
        let own = |x: f32, line: usize| line == staff && measure_index(&page.barlines, staff, x) == measure;
        let mark = |x: f32, y: f32, xml: String| {
            let distance = |e: &usize| (events[*e].x - x).abs();
            let e = (0..events.len())
                .filter(|&e| !events[e].grace)
                .min_by(|a, b| distance(a).total_cmp(&distance(b)));
            (e, x, xml, y < page.staves[staff].center_y(x))
        };
        let words = page.directions.iter().filter_map(|d| {
            let x = d.start(&page.staves);
            let xml = || {
                if d.framed {
                    format!("<rehearsal enclosure=\"rectangle\">{}</rehearsal>", escape(&d.text))
                } else {
                    words_xml(&d.text)
                }
            };
            own(x, d.staff).then(|| mark(x, d.y, xml()))
        });
        let marks = page.dynamics.iter().filter(|d| d.mark != BREATH && own(d.x, d.staff));
        let dynamics = marks.map(|d| match d.mark.as_str() {
            PEDAL => mark(d.x, d.y, "<pedal type=\"start\" line=\"no\" sign=\"yes\"/>".into()),
            // It stands between the notes.
            RELEASE => (
                None,
                d.x,
                "<pedal type=\"stop\" line=\"no\" sign=\"yes\"/>".into(),
                false,
            ),
            other => mark(d.x, d.y, format!("<dynamics><{other}/></dynamics>")),
        });
        // The lines can end a little behind the last measure.
        let bar = page.barlines.iter().filter(|b| b.staff == staff).map(|b| b.x);
        let bar = bar.fold(0.0, f32::max);
        let last = if page.heads.iter().any(|h| h.staff == staff && h.x > bar) {
            f32::MAX
        } else {
            bar - 1.0
        };
        let lines = page.pedal_lines.iter().enumerate().filter(|(_, l)| l.staff == staff);
        let lines = lines.flat_map(|(i, l)| {
            let [before, after] =
                [false, true].map(|next| pedal_goes_on(page, l, next) || self.pedals[next as usize] == Some(i));
            let start = (!before).then_some((l.from.0, "start"));
            let changes = l.changes.iter().map(|&x| (x, "change"));
            start
                .into_iter()
                .chain(changes)
                .chain((!after).then_some((l.to.0.min(last), "stop")))
        });
        let lines = lines.filter(|e| own(e.0, staff)).map(|(x, kind)| {
            let xml = format!("<pedal type=\"{kind}\" line=\"yes\" sign=\"no\"/>");
            (None, x, xml, false)
        });
        words.chain(dynamics).chain(lines).collect()
    }

    /// Ties of a head, and the notations for them and for the slurs of its `chord`.
    fn notations(&self, head: usize, chord: &[usize], tuplet: &str) -> (String, String) {
        let (mut tie, mut out) = (String::new(), String::new());
        // Ends come before beginnings.
        for (kind, start) in [("stop", false), ("start", true)] {
            for (c, number) in self.page.curves.iter().zip(&self.slurs) {
                let at = if start { c.from } else { c.to };
                let side = match (start, c.above) {
                    (false, _) => String::new(),
                    (true, true) => " placement=\"above\"".into(),
                    (true, false) => " placement=\"below\"".into(),
                };
                let line = if start && c.dashed { " line-type=\"dashed\"" } else { "" };
                if c.kind == CurveKind::Tie && at == head {
                    let _ = write!(tie, "<tie type=\"{kind}\"/>");
                    let _ = write!(out, "<tied type=\"{kind}\"{line}{side}/>");
                } else if c.kind == CurveKind::Slur && chord.contains(&at) {
                    let _ = write!(out, "<slur type=\"{kind}\" number=\"{number}\"{line}{side}/>");
                }
            }
        }
        for c in &self.crossings {
            let kind = if c.starts { "start" } else { "stop" };
            let side = match (c.starts, c.above) {
                (false, _) => "",
                (true, true) => " placement=\"above\"",
                (true, false) => " placement=\"below\"",
            };
            if c.tie && c.head == head {
                let _ = write!(tie, "<tie type=\"{kind}\"/>");
                let _ = write!(out, "<tied type=\"{kind}\"{side}/>");
            } else if !c.tie && chord.contains(&c.head) {
                let _ = write!(out, "<slur type=\"{kind}\" number=\"{}\"{side}/>", c.number);
            }
        }
        let marks = self.page.articulations.iter();
        let marks: Vec<&Articulation> = marks
            .filter(|a| [a.head, a.to].into_iter().flatten().any(|h| chord.contains(&h)))
            .collect();
        out.push_str(&articulations(
            &marks,
            chord,
            chord.iter().any(|h| self.breaths.contains(h)),
            &wavy_lines(&self.trills, chord),
        ));
        out.push_str(&fingerings(&self.page.fingerings, head));
        if !out.is_empty() || !tuplet.is_empty() {
            out = format!("<notations>{out}{tuplet}</notations>");
        }
        (tie, out)
    }

    /// The syllables below the notes of a chord. Those that can hardly be read are left out.
    fn lyrics(&self, heads: &[usize]) -> String {
        let own = |s: &&Syllable| s.is_certain() && s.head.is_some_and(|h| heads.contains(&h));
        let one = |s: &Syllable| {
            let syllabic = match s.syllabic {
                Syllabic::Single => "single",
                Syllabic::Begin => "begin",
                Syllabic::Middle => "middle",
                Syllabic::End => "end",
            };
            let text = match &s.number {
                Some(n) => escape(&format!("{}\u{a0}{}", n.text, s.text)),
                None => escape(&s.text),
            };
            let number = s.verse + 1;
            let line = if s.extender.is_some() { "<extend/>" } else { "" };
            format!("<lyric number=\"{number}\"><syllabic>{syllabic}</syllabic><text>{text}</text>{line}</lyric>")
        };
        self.page.lyrics.iter().filter(own).map(one).collect()
    }

    fn event(&mut self, event: &Event, at: &Context, beamed: &mut bool) {
        let page = self.page;
        let &Context {
            staff, voice, duration, ..
        } = at;
        if let Some(r) = event.rest {
            let rest = &page.rests[r];
            let whole = event.full_rest && duration == self.length;
            let (tag, kind) = if whole {
                ("<rest measure=\"yes\"/>", String::new())
            } else {
                let triplet = if rest.triplet { TRIPLET } else { "" };
                ("<rest/>", kind(rest.value, rest.cue) + &dots(rest.dots, None) + triplet)
            };
            let marks = page
                .articulations
                .iter()
                .filter(|a| a.rest == Some(r))
                .collect::<Vec<_>>();
            let notations = match articulations(&marks, &[], false, "") + at.tuplet {
                t if t.is_empty() => t,
                t => format!("<notations>{t}</notations>"),
            };
            let _ = writeln!(
                self.out,
                "<note id=\"{}rest-{r}\">{tag}<duration>{duration}</duration><voice>{voice}</voice>{kind}<staff>{staff}</staff>{notations}</note>",
                self.prefix
            );
            return;
        }
        let mut heads: Vec<(usize, &NoteHead)> = event.heads.iter().map(|&h| (h, &page.heads[h])).collect();
        heads.sort_by_key(|h| h.1.step);
        let leads_on = at.beamable && heads.iter().any(|h| h.1.beam);
        let beam = match (*beamed, leads_on) {
            (false, true) => "<beam number=\"1\">begin</beam>",
            (true, true) => "<beam number=\"1\">continue</beam>",
            (true, false) => "<beam number=\"1\">end</beam>",
            (false, false) => "",
        };
        *beamed = leads_on;
        // Each of two notes that alternate has the shape of the time that both take.
        let alternating = page.articulations.iter().any(|a| {
            let both = [a.head, a.to];
            a.to.is_some() && both.into_iter().flatten().any(|h| event.heads.contains(&h))
        });
        for (i, (h, head)) in heads.iter().enumerate() {
            let Sound { pitch, alter, .. } = self.sounds[*h];
            let (letter, octave) = (LETTERS[pitch.rem_euclid(7) as usize], pitch.div_euclid(7));
            let alter = if alter == 0 {
                String::new()
            } else {
                format!("<alter>{alter}</alter>")
            };
            let pitch = if page.clef_at(head.staff, head.x).kind == ClefKind::Percussion {
                format!(
                    "<unpitched><display-step>{letter}</display-step><display-octave>{octave}</display-octave></unpitched>"
                )
            } else {
                format!("<pitch><step>{letter}</step>{alter}<octave>{octave}</octave></pitch>")
            };
            let accidental = head.accidental.map_or("", |a| match a {
                AccidentalKind::Flat => "<accidental>flat</accidental>",
                AccidentalKind::Natural => "<accidental>natural</accidental>",
                AccidentalKind::Sharp => "<accidental>sharp</accidental>",
                AccidentalKind::DoubleSharp => "<accidental>double-sharp</accidental>",
                AccidentalKind::DoubleFlat => "<accidental>flat-flat</accidental>",
            });
            let stem = match head.stem {
                Some(StemDirection::Up) => "<stem>up</stem>",
                Some(StemDirection::Down) => "<stem>down</stem>",
                None => "",
            };
            let duration = match head.grace {
                None => format!("<duration>{duration}</duration>"),
                Some(_) => String::new(),
            };
            let grace = match head.grace {
                None => "",
                Some(Grace::Plain) => "<grace/>",
                Some(Grace::Slash) => "<grace slash=\"yes\"/>",
            };
            let arpeggio = event.heads.iter().find_map(|&h| self.arpeggios[h]);
            let arpeggio = arpeggio.map_or(String::new(), |n| format!("<arpeggiate number=\"{n}\"/>"));
            let bracket = self.brackets[*h].map_or(String::new(), |(n, end)| {
                format!("<non-arpeggiate type=\"{end}\" number=\"{n}\"/>")
            });
            let (tie, notations) = self.notations(
                *h,
                if i == 0 { &event.heads } else { &[] },
                &format!("{arpeggio}{bracket}{}", if i == 0 { at.tuplet } else { "" }),
            );
            let _ = writeln!(
                self.out,
                "<note id=\"{}note-{h}\">{grace}{}{pitch}{duration}{tie}\
                 <voice>{voice}</voice>{}{accidental}{}{stem}{}<staff>{staff}</staff>{}{notations}{}</note>",
                self.prefix,
                if i > 0 { "<chord/>" } else { "" },
                kind(
                    if alternating {
                        (head.value / 2).max(1)
                    } else {
                        head.value
                    },
                    event.cue || head.size < 0.9 && head.grace.is_none()
                ) + &dots(head.dots, dot_beside(page, *h)),
                match (event.triplet, alternating) {
                    (true, _) => TRIPLET,
                    (false, true) => ALTERNATING,
                    (false, false) => "",
                },
                if head.cross { "<notehead>x</notehead>" } else { "" },
                if i == 0 { beam } else { "" },
                if i == 0 {
                    self.lyrics(&event.heads)
                } else {
                    String::new()
                },
            );
        }
    }
}

/// Voices of a measure of usual length, each with onset, index and duration of its events.
fn placed(events: &[Event], length: u32, s: &Staff) -> Vec<Vec<(u32, usize, u32)>> {
    if let [only] = events
        && only.full_rest
    {
        return vec![vec![(0, 0, length)]];
    }
    let voices = voices(events, length, s);
    let onsets = onsets(events, &voices, length, s);
    let one = |voice: Vec<usize>| {
        // A whole rest alone in its voice lasts the whole measure, whatever its length is.
        if let [only] = voice[..]
            && events[only].full_rest
        {
            return vec![(0, only, length)];
        }
        let mut placed: Vec<_> = voice.iter().map(|&e| (onsets[e], e, events[e].duration)).collect();
        for i in 1..placed.len() {
            placed[i].0 = placed[i].0.max(placed[i - 1].0);
        }
        // Grace notes are written right before their main note.
        for i in (1..placed.len()).rev().filter(|&i| events[voice[i - 1]].grace) {
            placed[i - 1].0 = placed[i].0;
        }
        placed
    };
    voices.into_iter().map(one).collect()
}

/// When does each event begin? Pauses without rests leave gaps in a voice, which follow from the places of the other notes.
fn onsets(events: &[Event], voices: &[Vec<usize>], length: u32, staff: &Staff) -> Vec<u32> {
    /// Largest distance of notes that begin together, in staff spacings
    const TOGETHER: f32 = 1.6;
    /// So much further away is the next note from one that stands a little aside.
    const ASIDE: f32 = 3.0;
    let mut out = vec![0; events.len()];
    for voice in voices {
        let mut t = 0;
        for &e in voice {
            out[e] = t;
            t += events[e].duration;
        }
    }
    let usual = out.clone();
    let sum = |v: &Vec<usize>| v.iter().map(|&e| events[e].duration).sum::<u32>();
    let complete: Vec<bool> = voices.iter().map(|v| sum(v) >= length).collect();
    if voices.len() < 2 || complete.iter().all(|c| *c) {
        return out;
    }
    let of = |e: usize| voices.iter().position(|v| v.contains(&e));
    let counts = |e: &usize| !events[*e].grace && !events[*e].full_rest && of(*e).is_some();
    let all: Vec<usize> = (0..events.len()).filter(counts).collect();
    // The nearest note of another voice, if none is nearer to that one
    let distance = |a: usize, b: usize| (events[a].x - events[b].x).abs() / staff.spacing_at(events[a].x);
    let nearest = |a: usize, voice: Option<usize>| {
        let others = all.iter().copied().filter(|&b| of(b) == voice);
        others.min_by(|&b, &c| distance(a, b).total_cmp(&distance(a, c)))
    };
    let partners = |a: usize| {
        let voices = (0..voices.len()).filter(move |&v| Some(v) != of(a));
        let near = voices.filter_map(move |v| nearest(a, Some(v)));
        near.filter(move |&b| distance(a, b) <= TOGETHER && nearest(b, of(a)) == Some(a))
    };
    let mut done: Vec<usize> = Vec::new();
    let mut now = None;
    for &e in &all {
        if done.contains(&e) {
            continue;
        }
        let column: Vec<usize> = std::iter::once(e)
            .chain(partners(e))
            .filter(|n| !done.contains(n))
            .collect();
        let end = |e: &usize| out[*e] + events[*e].duration;
        // Not before the end of the last note of the same voice
        let begin = |&e: &usize| match of(e) {
            Some(v) if complete[v] => out[e],
            v => done.iter().filter(|&&d| of(d) == v).map(end).max().unwrap_or(0),
        };
        let fixed = column.iter().any(|&e| of(e).is_some_and(|v| complete[v]));
        let mut time = column.iter().map(begin).max().unwrap_or(0);
        // Notes further to the right begin later, when another one ends.
        if !fixed && let Some(before) = now.filter(|&t| time <= t) {
            time = done.iter().map(end).filter(|&t| t > before).min().unwrap_or(time);
            // A little aside, they begin with the last ones, if all up to the next note of a complete voice have their time.
            let fixed = |d: &usize| of(*d).is_some_and(|v| complete[v]);
            let last = all.iter().rfind(|&d| fixed(d) && done.contains(d));
            let next = all
                .iter()
                .find(|&d| fixed(d) && !done.contains(d) && events[*d].x > events[e].x);
            if let (Some(&last), Some(&next)) = (last, next) {
                let own = all.iter().filter(|&&d| of(d) == of(e) && !done.contains(&d));
                let own = own.filter(|&&d| events[d].x < events[next].x);
                let own: u32 = own.map(|&d| events[d].duration).sum();
                let aside = ASIDE * distance(last, e) < distance(e, next);
                if aside && time >= out[next] && out[last] + own <= out[next] {
                    time = out[last];
                }
            }
            // The last note ends with the measure.
            let longest = column.iter().map(|&e| events[e].duration).max().unwrap_or(0);
            let latest = length.saturating_sub(longest);
            if time > latest && latest > before {
                time = latest;
            }
        }
        for &e in column.iter().filter(|&&e| of(e).is_some_and(|v| !complete[v])) {
            out[e] = time;
        }
        now = Some(now.unwrap_or(0).max(time));
        done.extend(column);
    }
    // Where the values are wrong, gaps would only make the measure longer.
    let last = |onsets: &[u32]| all.iter().map(|&e| onsets[e] + events[e].duration).max();
    if !complete.contains(&true) && last(&out) > last(&usual).max(Some(length)) {
        usual
    } else {
        out
    }
}

/// The fingers for a note
fn fingerings(all: &[Fingering], head: usize) -> String {
    let one = |f: &Fingering| {
        let place = if f.above { "above" } else { "below" };
        let change = if f.change { " substitution=\"yes\"" } else { "" };
        format!("<fingering{change} placement=\"{place}\">{}</fingering>", f.digit)
    };
    let own: String = all.iter().filter(|f| f.head == head).map(one).collect();
    if own.is_empty() {
        own
    } else {
        format!("<technical>{own}</technical>")
    }
}

/// Articulations, ornaments, breath mark and fermatas of a chord or a rest. `waves`: see [`wavy_lines`]
fn articulations(marks: &[&Articulation], chord: &[usize], breath: bool, waves: &str) -> String {
    let place = |a: &Articulation| if a.above { "above" } else { "below" };
    let mut inner = String::new();
    let (mut fermatas, mut ornaments) = (String::new(), String::new());
    for a in marks {
        let tag = match a.kind {
            ArticulationKind::Staccato => "staccato",
            ArticulationKind::Tenuto => "tenuto",
            ArticulationKind::Accent => "accent",
            ArticulationKind::Marcato => {
                let turned = if a.above { "up" } else { "down" };
                let _ = write!(inner, "<strong-accent type=\"{turned}\" placement=\"{}\"/>", place(a));
                continue;
            }
            ArticulationKind::Arpeggio | ArticulationKind::Bracket => continue,
            ArticulationKind::Trill => {
                let _ = write!(ornaments, "<trill-mark placement=\"{}\"/>", place(a));
                continue;
            }
            ArticulationKind::Tremolo => {
                let kind = match a.to {
                    None => "single",
                    Some(h) if chord.contains(&h) => "stop",
                    Some(_) => "start",
                };
                let _ = write!(ornaments, "<tremolo type=\"{kind}\">{}</tremolo>", a.strokes);
                continue;
            }
            ArticulationKind::Fermata => {
                let kind = if a.above { "upright" } else { "inverted" };
                let _ = write!(fermatas, "<fermata type=\"{kind}\"/>");
                continue;
            }
        };
        let _ = write!(inner, "<{tag} placement=\"{}\"/>", place(a));
    }
    if breath {
        inner.push_str("<breath-mark>comma</breath-mark>");
    }
    if !inner.is_empty() {
        inner = format!("<articulations>{inner}</articulations>");
    }
    ornaments.push_str(waves);
    if !ornaments.is_empty() {
        ornaments = format!("<ornaments>{ornaments}</ornaments>");
    }
    ornaments + &inner + &fermatas
}

/// A trill with a wavy line, which can go on in the next systems.
struct LongTrill {
    /// Its first note in each system
    heads: Vec<usize>,
    /// Its last note
    last: usize,
    /// Otherwise it goes on from the page before, or on the next one.
    starts: bool,
    stops: bool,
    /// The staff where it can come from the page before, and the one where it can go on on the next page
    comes: Option<usize>,
    leaves: Option<usize>,
    /// Only if there is another one at the same time in the same part
    number: Option<usize>,
}

fn long_trills(page: &Page) -> Vec<LongTrill> {
    // System, part and place in the system
    let place = |l: &TrillLine| {
        let system = page.systems.iter().position(|s| s.staves.contains(&l.staff))?;
        let own = &page.systems[system];
        let part = own.parts.iter().position(|p| p.contains(&l.staff))?;
        Some((system, part, l.staff - own.staves.start))
    };
    let mut all: Vec<Vec<&TrillLine>> = Vec::new();
    for l in &page.trill_lines {
        let before = |c: &&mut Vec<&TrillLine>| {
            let end = c[c.len() - 1];
            let next = place(end).map(|(system, part, k)| (system + 1, part, k));
            !l.opens && !end.closes && next == place(l)
        };
        match all.iter_mut().find(before) {
            Some(c) => c.push(l),
            None => all.push(vec![l]),
        }
    }
    let at_once = |a: &[&TrillLine], b: &[&TrillLine]| {
        let meet = |a: &TrillLine, b: &TrillLine| {
            let part = |l: &TrillLine| place(l).map(|p| (p.0, p.1));
            part(a) == part(b) && a.from.0 < b.to.0 && b.from.0 < a.to.0
        };
        a.iter().any(|a| b.iter().any(|b| meet(a, b)))
    };
    let mut numbers: Vec<Option<usize>> = Vec::new();
    for (i, a) in all.iter().enumerate() {
        let taken: Vec<usize> = (0..i)
            .filter(|&j| at_once(a, &all[j]))
            .filter_map(|j| numbers[j])
            .collect();
        let several = (0..all.len()).any(|j| j != i && at_once(a, &all[j]));
        numbers.push(several.then(|| (1..).find(|n| !taken.contains(n)).unwrap_or(1)));
    }
    let trill = |(lines, number): (Vec<&TrillLine>, Option<usize>)| {
        let (first, last) = (lines[0], lines[lines.len() - 1]);
        let system = |l: &TrillLine| place(l).map(|p| p.0);
        let comes = !first.opens && system(first) == Some(0);
        LongTrill {
            heads: lines.iter().map(|l| l.head).collect(),
            last: last.last(&page.heads),
            starts: true,
            stops: true,
            comes: comes.then_some(first.staff),
            leaves: (last.leaves(&page.staves) && system(last) == Some(page.systems.len() - 1)).then_some(last.staff),
            number,
        }
    };
    all.into_iter().zip(numbers).map(trill).collect()
}

/// The ends of wavy lines at the notes of a chord, and where they go on at the beginning of a system.
fn wavy_lines(trills: &[LongTrill], chord: &[usize]) -> String {
    let mut out = String::new();
    for t in trills {
        let number = t.number.map_or(String::new(), |n| format!(" number=\"{n}\""));
        let first = t.heads.iter().position(|h| chord.contains(h));
        let last = t.stops && chord.contains(&t.last);
        let starts = |i: usize| i == 0 && t.starts;
        let begins = first.filter(|&i| starts(i) || !last);
        let begins = begins.map(|i| if starts(i) { "start" } else { "continue" });
        for kind in begins.into_iter().chain(last.then_some("stop")) {
            let _ = write!(out, "<wavy-line type=\"{kind}\"{number}/>");
        }
    }
    out
}

/// The smallest numbers with which slurs that overlap or meet at a note differ.
fn slur_numbers(page: &Page) -> Vec<usize> {
    let place = |h: usize| {
        let head = &page.heads[h];
        let system = page.systems.iter().position(|s| s.staves.contains(&head.staff));
        (system, head.measure, head.x)
    };
    let part = |h: usize| {
        let mut parts = page.systems.iter().flat_map(|s| s.parts.iter().enumerate());
        parts.find(|p| p.1.contains(&page.heads[h].staff)).map(|p| p.0)
    };
    let meet = |a: &Curve, b: &Curve| {
        // Staves and voices are written one after the other in each measure, so there the order of the notes does
        // not help to tell slurs apart.
        let exact = a.staff == b.staff && a.above == b.above;
        let place = |h: usize| {
            let (system, measure, x) = place(h);
            (system, measure, if exact { x } else { 0.0 })
        };
        part(a.from) == part(b.from) && place(a.from) <= place(b.to) && place(b.from) <= place(a.to)
    };
    let curves = &page.curves;
    let mut out = vec![0; curves.len()];
    for i in (0..curves.len()).filter(|&i| curves[i].kind == CurveKind::Slur) {
        let taken: Vec<usize> = (0..i)
            .filter(|&j| meet(&curves[i], &curves[j]))
            .map(|j| out[j])
            .collect();
        out[i] = (1..).find(|n| !taken.contains(n)).unwrap_or(1);
    }
    out
}

const TRIPLET: &str =
    "<time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes></time-modification>";

/// Notes of a tremolo look twice as long as they are.
const ALTERNATING: &str =
    "<time-modification><actual-notes>2</actual-notes><normal-notes>1</normal-notes></time-modification>";

/// Where triplets start and stop, for each event of a voice.
fn tuplets(events: &[Event], voice: &[usize]) -> Vec<&'static str> {
    let mut out = vec![""; voice.len()];
    if voice.iter().any(|&e| events[e].grace) {
        let places: Vec<usize> = (0..voice.len()).filter(|&i| !events[voice[i]].grace).collect();
        let others: Vec<usize> = places.iter().map(|&i| voice[i]).collect();
        for (i, mark) in places.into_iter().zip(tuplets(events, &others)) {
            out[i] = mark;
        }
        return out;
    }
    let mut i = 0;
    while i < voice.len() {
        let run = voice[i..].iter().take_while(|&&e| events[e].triplet).count();
        let unit = voice[i..i + run].iter().map(|&e| events[e].duration).min().unwrap_or(0);
        let mut sum = 0;
        for k in i..i + run {
            if sum == 0 {
                out[k] = "<tuplet type=\"start\"/>";
            }
            sum += events[voice[k]].duration;
            if sum >= 3 * unit || k + 1 == i + run {
                out[k] = if out[k].is_empty() {
                    "<tuplet type=\"stop\"/>"
                } else {
                    ""
                };
                sum = 0;
            }
        }
        i += run.max(1);
    }
    out
}

struct Context {
    tuplet: &'static str,
    staff: usize,
    voice: usize,
    duration: u32,
    /// Can a beam lead to the next note?
    beamable: bool,
}

/// Type of a note or rest.
fn kind(value: u32, cue: bool) -> String {
    let name = match value {
        1 => "whole",
        2 => "half",
        4 => "quarter",
        8 => "eighth",
        16 => "16th",
        32 => "32nd",
        _ => "64th",
    };
    let size = if cue { " size=\"cue\"" } else { "" };
    format!("<type{size}>{name}</type>")
}

/// `side`: the space beside the usual one in which they are printed
fn dots(count: u32, side: Option<&str>) -> String {
    let place = side.map_or(String::new(), |s| format!(" placement=\"{s}\""));
    format!("<dot{place}/>").repeat(count as usize)
}

/// Is the dot of a note in another space than usual? That is the one above the line of the note, or the one of the note itself.
fn dot_beside(page: &Page, head: usize) -> Option<&'static str> {
    const ASIDE: f32 = 0.25;
    let h = &page.heads[head];
    let off = (h.dot?.1 - h.y) / page.staves[h.staff].spacing_at(h.x);
    if off > ASIDE {
        Some("below")
    } else if off < -ASIDE && h.step % 2 != 0 {
        Some("above")
    } else {
        None
    }
}

/// Start and name of the element for a chord symbol. A text that is none is written as it is.
fn chord_xml(symbol: &ChordSymbol, meaning: Option<&Harmony>) -> (String, &'static str) {
    match meaning {
        Some(m) => (format!("<harmony>{}", harmony_xml(symbol, m)), "harmony"),
        None => {
            let words = escape(&symbol.text);
            let start = "<direction placement=\"above\"><direction-type><words>";
            (format!("{start}{words}</words></direction-type>"), "direction")
        }
    }
}

/// Content of a harmony element.
fn harmony_xml(symbol: &ChordSymbol, meaning: &Harmony) -> String {
    // German names are kept as printed.
    let printed = symbol.text.trim_matches(['(', ')']);
    let bass = printed.rsplit('/').next().unwrap_or(printed);
    let note = |tag: &str, printed: &str, (letter, alter): (char, i32)| {
        let own = printed.chars().next().unwrap_or(letter);
        let is_printed = own == letter;
        let text = if is_printed {
            String::new()
        } else {
            format!(" text=\"{own}\"")
        };
        let hidden = if alter != 0 && own == 'B' && letter == 'B' && !symbol.text.contains('♭') {
            " print-object=\"no\""
        } else {
            ""
        };
        let alter = if alter == 0 {
            String::new()
        } else {
            format!("<{tag}-alter{hidden}>{alter}</{tag}-alter>")
        };
        format!("<{tag}><{tag}-step{text}>{letter}</{tag}-step>{alter}</{tag}>")
    };
    let root = note("root", printed, meaning.root);
    let bass = meaning.bass.map_or_else(String::new, |b| note("bass", bass, b));
    let degrees: String = meaning
        .degrees
        .iter()
        .map(|(kind, value, alter)| {
            format!(
                "<degree print-object=\"no\"><degree-value>{value}</degree-value><degree-alter>{alter}</degree-alter><degree-type>{kind}</degree-type></degree>"
            )
        })
        .collect();
    format!(
        "{root}<kind text=\"{}\">{}</kind>{bass}{degrees}",
        meaning.ending, meaning.kind
    )
}

/// Clef of the staff with this index within its instrument.
fn clef_xml(staff: usize, (kind, step, octave): ClefSign) -> String {
    let number = staff + 1;
    if kind == ClefKind::Percussion {
        return format!("<clef number=\"{number}\"><sign>percussion</sign></clef>");
    }
    let (sign, line) = (["G", "F", "C"][kind as usize], 3 + step / 2);
    let change = match octave {
        0 => String::new(),
        n => format!("<clef-octave-change>{n}</clef-octave-change>"),
    };
    format!("<clef number=\"{number}\"><sign>{sign}</sign><line>{line}</line>{change}</clef>")
}

fn key_xml(key: i32) -> String {
    format!("<key><fifths>{key}</fifths></key>")
}

fn time_xml((beats, beat_type, symbol): Time) -> String {
    let symbol = match symbol {
        Some(MeterSymbol::Common) => " symbol=\"common\"",
        Some(MeterSymbol::Cut) => " symbol=\"cut\"",
        None => "",
    };
    format!("<time{symbol}><beats>{beats}</beats><beat-type>{beat_type}</beat-type></time>")
}

/// Time signature for a page without one. `threes`: the eighths are in groups of three.
fn common_meter(length: u32, threes: bool) -> (u32, u32, Option<MeterSymbol>) {
    let sixteenths = length * 16 / WHOLE;
    match sixteenths {
        12 | 24 if threes => (sixteenths / 2, 8, None),
        6 | 18 => (sixteenths / 2, 8, None),
        n if n % 4 == 0 => (n / 4, 4, None),
        n => (n / 2, 8, None),
    }
}

/// Diatonic number (7 * octave + step from C) and alteration of each head. Accidentals are valid until the end
/// of the measure.
fn pitches(page: &Page, events: &[Event], key: i32) -> HashMap<usize, (i32, i32)> {
    let mut altered: HashMap<i32, i32> = HashMap::new();
    let mut out = HashMap::new();
    for event in events {
        for &h in &event.heads {
            let head = &page.heads[h];
            let pitch = page.clef_at(head.staff, head.x).middle() + head.step;
            if let Some(a) = head.accidental {
                let alter = match a {
                    AccidentalKind::Flat => -1,
                    AccidentalKind::Natural => 0,
                    AccidentalKind::Sharp => 1,
                    AccidentalKind::DoubleSharp => 2,
                    AccidentalKind::DoubleFlat => -2,
                };
                altered.insert(pitch, alter);
            }
            let in_key = key_letters(key).any(|l| l == pitch.rem_euclid(7));
            let alter = altered.get(&pitch).copied();
            let s = page.staves[head.staff].spacing_at(head.x);
            let line = page.octaves.iter().find(|o| o.contains(head, s));
            let shift = line.map_or(0, |o| 7 * o.shift());
            out.insert(
                h,
                (pitch + shift, alter.unwrap_or(if in_key { key.signum() } else { 0 })),
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corrections::Joint;
    use crate::drawing::{Drawing, SPACING};
    use crate::heads::{Known, detect_heads};
    use crate::rests::Rest;
    use crate::systems::System;

    #[test]
    fn clef_with_an_eight_below() {
        let xml = |octave: i32| clef_xml(0, (ClefKind::G, -2, octave));
        let usual = "<clef number=\"1\"><sign>G</sign><line>2</line></clef>";
        assert_eq!(xml(0), usual);
        let lower = "</line><clef-octave-change>-1</clef-octave-change></clef>";
        assert_eq!(xml(-1), usual.replace("</line></clef>", lower));
    }

    #[test]
    fn hairpin_along_a_slur() {
        let along = |from: f32, to: f32, y: f32| {
            let h = Hairpin {
                staff: 0,
                kind: HairpinKind::Crescendo,
                from: (from, y),
                to: (to, y),
                opening: 10.0,
                score: 1.0,
                manual: false,
            };
            goes_along(&h, &[(100.0, 50.0), (200.0, 30.0), (300.0, 50.0)], 10.0)
        };
        assert!(along(105.0, 280.0, 10.0));
        // Only a part of it, or longer
        assert!(!along(140.0, 280.0, 10.0));
        assert!(!along(105.0, 220.0, 10.0));
        assert!(!along(105.0, 320.0, 10.0));
        // At another height
        assert!(!along(105.0, 280.0, 80.0));
    }

    #[test]
    fn hairpin_over_two_systems() {
        let hairpin = |staff: usize, kind: HairpinKind, from: f32, to: f32| Hairpin {
            staff,
            kind,
            from: (from, 10.0),
            to: (to, 10.0),
            opening: 10.0,
            score: 1.0,
            manual: false,
        };
        let mark = |staff: usize, x: f32| Dynamic {
            mark: "mf".into(),
            staff,
            x,
            y: 10.0,
            half_width: 8.0,
            half_height: 5.0,
            score: 1.0,
        };
        let joined = |to: f32, kind: HairpinKind, from: f32, marks: &[Dynamic]| {
            let halves = [
                hairpin(0, HairpinKind::Crescendo, 400.0, to),
                hairpin(2, kind, from, 300.0),
            ];
            goes_on([&halves[0], &halves[1]], [500.0, 100.0], [marks; 2], 10.0)
        };
        assert!(joined(
            495.0,
            HairpinKind::Crescendo,
            80.0,
            &[mark(0, 380.0), mark(2, 320.0), mark(1, 497.0)]
        ));
        // Not up to the end, not from the beginning, the opposite, or with a mark between them
        assert!(!joined(480.0, HairpinKind::Crescendo, 80.0, &[]));
        assert!(!joined(495.0, HairpinKind::Crescendo, 105.0, &[]));
        assert!(!joined(495.0, HairpinKind::Diminuendo, 80.0, &[]));
        assert!(!joined(495.0, HairpinKind::Crescendo, 80.0, &[mark(2, 70.0)]));
        assert!(!joined(495.0, HairpinKind::Crescendo, 80.0, &[mark(0, 498.0)]));
    }

    #[test]
    fn hairpin_behind_the_dynamics_of_its_first_note() {
        let start = |from: f32, is_hairpin: bool| {
            let mut wedge = Wedge {
                from,
                to: 300.0,
                tags: Default::default(),
                spacing: 10.0,
                above: false,
                is_hairpin,
                starts: true,
                stops: true,
                start: None,
                stop: None,
                early: false,
            };
            wedge.settle(&[100.0, 200.0, 300.0]);
            wedge.start
        };
        assert_eq!((start(125.0, true), start(125.0, false)), (Some(0), Some(1)));
        assert_eq!((start(150.0, true), start(195.0, true)), (Some(1), Some(1)));
    }

    #[test]
    fn hairpins_stop_before_the_next_one_starts() {
        // Where the first one stops, and whether that is before the note
        let stop = |to: f32, next: f32, is_hairpin: bool| {
            let wedge = |from: f32, to: f32, is_hairpin: bool| Wedge {
                from,
                to,
                tags: Default::default(),
                spacing: 10.0,
                above: false,
                is_hairpin,
                starts: true,
                stops: true,
                start: None,
                stop: None,
                early: false,
            };
            let mut all = [wedge(98.0, to, true), wedge(next, 400.0, is_hairpin)];
            all.iter_mut().for_each(|w| w.settle(&[100.0, 200.0, 300.0, 400.0]));
            separate(&mut all);
            (all[0].stop, all[0].early)
        };
        assert_eq!(stop(205.0, 202.0, true), (Some(1), true));
        assert_eq!(stop(205.0, 298.0, true), (Some(1), false));
        // An octave line has its own number.
        assert_eq!(stop(205.0, 202.0, false), (Some(1), false));
        // Both at the first note
        assert_eq!(stop(110.0, 105.0, true), (Some(0), false));
    }

    #[test]
    fn speed_within_words() {
        assert_eq!(words_xml("poco rit."), "<words>poco rit.</words>");
        assert_eq!(words_xml("1 = 2"), "<words>1 = 2</words>");
        let speed = |brackets: &str, beat: &str, number: &str| {
            format!(
                "<metronome parentheses=\"{brackets}\"><beat-unit>{beat}<per-minute>{number}</per-minute></metronome>"
            )
        };
        let quarter = "quarter</beat-unit>";
        assert_eq!(words_xml("♩ = 112"), speed("no", quarter, "112"));
        let dotted = "eighth</beat-unit><beat-unit-dot/>";
        assert_eq!(words_xml("♪. = 60"), speed("no", dotted, "60"));
        let next = "</direction-type><direction-type>";
        let both = format!("<words>Adagio</words>{next}{}", speed("yes", quarter, "ca. 72-76"));
        assert_eq!(words_xml("Adagio (♩ = ca. 72-76)"), both);
        let after = format!("{}{next}<words>swing</words>", speed("no", quarter, "120"));
        assert_eq!(words_xml("♩ = 120 swing"), after);
        // No number
        assert_eq!(words_xml("♩ = ♪"), "<words>♩ = ♪</words>");
    }

    #[test]
    fn wavy_lines_of_trills() {
        let line = |staff: usize, head: usize, to: f32, ends: [bool; 2]| TrillLine {
            staff,
            head,
            from: (100.0, 50.0),
            to: (to, 50.0),
            opens: ends[0],
            closes: ends[1],
            manual: false,
        };
        // Three systems of two staves, with two notes in each staff
        let mut drawn = Drawing::staff();
        drawn.head(300.0, 1, 1.0);
        drawn.stem(300.0, 1, 1.0, drawn.y(-6));
        let note = detect_heads(&drawn.views(), &Known::default()).remove(0);
        let head = |i: usize| NoteHead {
            staff: i / 2,
            x: if i.is_multiple_of(2) { 100.0 } else { 300.0 },
            ..note.clone()
        };
        let read = |lines: Vec<TrillLine>| {
            let joints = [Joint::Part, Joint::Separate, Joint::Part, Joint::Separate, Joint::Part];
            let page = Page {
                staves: vec![drawn.views()[0].staff.clone(); 6],
                heads: (0..12).map(head).collect(),
                systems: System::from_joints(&joints),
                trill_lines: lines,
                ..Page::default()
            };
            let trills = long_trills(&page);
            let own = (0..12).map(|h| (h, wavy_lines(&trills, &[h])));
            own.filter(|n| !n.1.is_empty()).collect::<Vec<_>>()
        };
        let tag = |kind: &str| format!("<wavy-line type=\"{kind}\"/>");
        // Above a single note, and above two notes
        let alone = read(vec![line(0, 0, 250.0, [true, true]), line(3, 6, 350.0, [true, true])]);
        assert_eq!(
            alone,
            [(0, tag("start") + &tag("stop")), (6, tag("start")), (7, tag("stop"))]
        );
        // Through three systems, where the last one has two notes or one below the line
        let long = |to| {
            let ends = [line(0, 1, 350.0, [true, false]), line(4, 8, to, [false, true])];
            read([&ends[..1], &[line(2, 4, 350.0, [false, false])], &ends[1..]].concat())
        };
        let ends = [(1, tag("start")), (4, tag("continue"))];
        assert_eq!(
            long(350.0),
            [&ends[..], &[(8, tag("continue")), (9, tag("stop"))]].concat()
        );
        assert_eq!(long(250.0), [&ends[..], &[(8, tag("stop"))]].concat());
        // Two at once in the same part
        let both = read(vec![line(0, 0, 350.0, [true, true]), line(1, 3, 350.0, [true, true])]);
        let numbered = |n: u32| format!("<wavy-line type=\"start\" number=\"{n}\"/>");
        assert!(
            both[0] == (0, numbered(1)) && both[2].1.starts_with(&numbered(2)),
            "{both:?}"
        );
    }

    #[test]
    fn ornaments_of_a_chord() {
        let mark = |kind, to| Articulation {
            staff: 0,
            kind,
            x: 0.0,
            y: 0.0,
            half_width: 1.0,
            half_height: 1.0,
            above: true,
            head: Some(0),
            to,
            strokes: if kind == ArticulationKind::Tremolo { 3 } else { 0 },
            rest: None,
            score: 1.0,
            manual: false,
        };
        let trill = mark(ArticulationKind::Trill, None);
        let accent = mark(ArticulationKind::Accent, None);
        assert_eq!(
            articulations(&[&accent, &trill], &[0], false, ""),
            "<ornaments><trill-mark placement=\"above\"/></ornaments>\
             <articulations><accent placement=\"above\"/></articulations>"
        );
        let tremolo = |to, chord: &[usize]| articulations(&[&mark(ArticulationKind::Tremolo, to)], chord, false, "");
        let xml = |kind: &str| format!("<ornaments><tremolo type=\"{kind}\">3</tremolo></ornaments>");
        assert_eq!(tremolo(Some(1), &[0]), xml("start"));
        assert_eq!(tremolo(Some(1), &[1]), xml("stop"));
        assert_eq!(tremolo(None, &[0]), xml("single"));
    }

    #[test]
    fn meters_for_measure_lengths() {
        let of = |sixteenths: u32, threes: bool| {
            let m = common_meter(sixteenths * WHOLE / 16, threes);
            (m.0, m.1)
        };
        let meter = |sixteenths: u32| of(sixteenths, false);
        assert_eq!([of(12, true), of(24, true), meter(24)], [(6, 8), (12, 8), (6, 4)]);
        assert_eq!(
            [meter(16), meter(12), meter(8), meter(6), meter(18)],
            [(4, 4), (3, 4), (2, 4), (3, 8), (9, 8)]
        );
    }

    /// (place, begin in quarters) of the notes of each voice
    fn begins(notes: &[(f32, i32)], quarters: u32) -> Vec<Vec<(f32, u32)>> {
        let mut page = Drawing::staff();
        for &(x, step) in notes {
            page.head(x, step, 1.0);
            page.stem(x, step, 1.0, page.y(if step > 0 { 9 } else { -9 }));
        }
        let views = page.views();
        let heads = detect_heads(&views, &Known::default());
        assert_eq!(heads.len(), notes.len());
        let staff = &views[0].staff;
        let events = events(staff, 0, 0, &heads, &[]);
        let at = |x: f32| {
            notes
                .iter()
                .map(|n| n.0)
                .min_by(|a, b| (a - x).abs().total_cmp(&(b - x).abs()))
        };
        let one = |v: Vec<(u32, usize, u32)>| {
            v.iter()
                .map(|p| (at(events[p.1].x).unwrap(), 4 * p.0 / WHOLE))
                .collect()
        };
        let length = quarters * WHOLE / 4;
        placed(&events, length, staff).into_iter().map(one).collect()
    }

    #[test]
    fn voices_with_gaps() {
        // Both of them pause.
        let voices = begins(&[(300.0, 2), (450.0, -2), (600.0, 2), (600.0, -3), (750.0, 2)], 5);
        assert_eq!(voices[0], [(300.0, 0), (600.0, 2), (750.0, 3)]);
        assert_eq!(voices[1], [(450.0, 1), (600.0, 2)]);
        // The first voice begins later than the complete second one.
        let voices = begins(&[(300.0, -2), (450.0, -2), (600.0, -2), (618.0, 2), (750.0, -2)], 4);
        assert_eq!(voices[0], [(618.0, 2)]);
        assert_eq!(voices[1].iter().map(|n| n.1).collect::<Vec<_>>(), [0, 1, 2, 3]);
        // It stands a little aside, but begins before the next note.
        let voices = begins(&[(300.0, 2), (340.0, -4), (480.0, 2), (600.0, 2), (750.0, 2)], 4);
        assert_eq!(voices[1], [(340.0, 0)]);
        // There is no time for two of them.
        let voices = begins(
            &[(300.0, 2), (340.0, -4), (410.0, -4), (480.0, 2), (600.0, 2), (750.0, 2)],
            4,
        );
        assert_eq!(voices[1][0], (340.0, 1));
    }

    #[test]
    fn whole_rest_below_another_voice_lasts_the_measure() {
        let mut page = Drawing::staff();
        for x in [300.0, 500.0, 700.0] {
            page.head(x, 3, 1.0);
            page.stem(x, 3, 1.0, page.y(10));
        }
        let views = page.views();
        let heads = detect_heads(&views, &Known::default());
        let (x, y) = (500.0, page.y(-5));
        let rest = Rest {
            staff: 0,
            measure: 0,
            step: -5,
            value: 1,
            dots: 0,
            dot: None,
            triplet: false,
            x,
            y,
            half_width: 0.6 * SPACING,
            half_height: 0.25 * SPACING,
            view: views[0].geometry.from_page(x, y),
            view_half_width: 0.6 * SPACING,
            score: 0.9,
            doubtful: false,
            cue: false,
            manual: false,
        };
        let staff = &views[0].staff;
        let voices = placed(&events(staff, 0, 0, &heads, &[rest]), 3 * WHOLE / 4, staff);
        let ends: Vec<u32> = voices
            .iter()
            .map(|v| v.iter().map(|e| e.0 + e.2).max().unwrap())
            .collect();
        assert_eq!((heads.len(), ends), (3, vec![3 * WHOLE / 4; 2]));
    }

    #[test]
    fn small_heads_of_a_chord_keep_their_size() {
        let mut page = Drawing::staff();
        for x in [400.0, 600.0, 800.0, 1000.0] {
            page.head(x, 1, 1.0);
            page.head(x, -3, 1.0);
            page.stem(x, -3, 1.0, page.y(8));
        }
        page.line((1200.0, page.y(4)), (1200.0, page.y(-4)), 4.0);
        let mut read = crate::Recognizer::new(page.image()).run(&Default::default());
        for h in read.heads.iter_mut().filter(|h| h.step == -3 && h.x < 700.0) {
            h.size = 0.75;
        }
        let xml = crate::to_musicxml(&read);
        let count = |tag: &str| xml.matches(tag).count();
        assert_eq!([" size=\"cue\"", "<chord/>", "<note id"].map(count), [2, 4, 8]);
    }

    #[test]
    fn bracket_for_the_pedal_over_a_line_break() {
        let line = |staff: usize, opens: bool, closes: bool| PedalLine {
            staff,
            from: (100.0, 300.0),
            to: (900.0, 300.0),
            changes: Vec::new(),
            opens,
            closes,
            manual: false,
        };
        let goes_on = |lines: Vec<PedalLine>, k: usize, next: bool| {
            let page = Page {
                systems: System::from_joints(&[Joint::Part, Joint::Separate, Joint::Part]),
                pedal_lines: lines,
                ..Page::default()
            };
            pedal_goes_on(&page, &page.pedal_lines[k], next)
        };
        let both = || vec![line(1, true, false), line(3, false, true)];
        assert!(goes_on(both(), 0, true) && goes_on(both(), 1, false));
        assert!(!goes_on(both(), 0, false) && !goes_on(both(), 1, true));
        // The next one is a bracket of its own.
        assert!(!goes_on(vec![line(1, true, false), line(3, true, true)], 0, true));
        assert!(!goes_on(vec![line(1, true, false)], 0, true));
    }
}

//! Checks note values against the measure: all measures of a piece have the same length, except for pickups and
//! endings.
//!
//! The length is not read from the time signature, but is the one that most measures agree on.

use crate::barlines::{Barline, BarlineKind};
use crate::heads::{Alternative, HeadKind, NoteHead, StemDirection};
use crate::rests::Rest;
use crate::signatures::MeterChange;
use crate::staff::Staff;
use crate::systems::System;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::ops::Range;

/// Durations are counted in 768ths of a whole note, so that triplets come out even.
pub const WHOLE: u32 = 768;
/// Measure lengths in 16ths: 2/4, 3/8, 3/4, 6/8, 4/4, 5/4, 9/8, 6/4, 12/8, …
const LENGTHS: [u32; 11] = [4, 6, 8, 10, 12, 14, 16, 18, 20, 24, 32];
/// At least this share of the measures has to agree on the length.
const MIN_SHARE: f32 = 0.5;
/// Less is enough if the length is printed or no other one comes close.
const MIN_PRINTED: f32 = 0.1;
const MIN_CLEAR: f32 = 0.2;
/// If triplets are counted as well.
const MIN_TRIPLETS: f32 = 0.35;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fit {
    /// Every voice fills the measure.
    Exact,
    /// The same after a doubtful note value was corrected.
    Corrected,
    /// Too short, but plausible: the first or last measure of a section, or a second voice that pauses.
    Partial,
    /// Something is missing, too much or has the wrong value.
    Wrong,
}

/// Result for one measure of one staff.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct MeasureCheck {
    pub staff: usize,
    pub measure: usize,
    /// Left and right edge on the page.
    pub x0: f32,
    pub x1: f32,
    /// Sum of all notes and rests if they were a single voice.
    pub sum: u32,
    pub fit: Fit,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Rhythm {
    /// Length of a measure in 768ths of a whole note; `None` if the measures do not agree.
    pub length: Option<u32>,
    pub measures: Vec<MeasureCheck>,
    /// Several pieces on one page can have different time signatures.
    pub(crate) pieces: Vec<Piece>,
    /// Within a piece as well.
    pub(crate) changes: Vec<LocalLength>,
    pub(crate) systems: Vec<Range<usize>>,
}

/// Staves of a piece and the length of its measures.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Piece {
    staves: Range<usize>,
    length: Option<u32>,
}

/// Length of the measures after a printed time signature.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct LocalLength {
    system: usize,
    measure: usize,
    /// `None` for the usual length of the piece.
    length: Option<u32>,
}

impl LocalLength {
    pub(crate) fn new(change: &MeterChange, usual: Option<Printed>) -> Self {
        let length = change.meter.length();
        Self {
            system: change.system,
            measure: change.measure,
            length: Some(length).filter(|&n| usual.is_none_or(|p| p.length != n)),
        }
    }
}

/// Length in a measure if another time signature is valid there.
fn local_length(changes: &[LocalLength], systems: &[Range<usize>], staff: usize, measure: usize) -> Option<u32> {
    let system = systems.iter().position(|s| s.contains(&staff))?;
    let valid = |c: &&LocalLength| (c.system, c.measure) <= (system, measure);
    changes.iter().rfind(valid)?.length
}

impl Rhythm {
    pub fn length_in(&self, staff: usize, measure: usize) -> Option<u32> {
        local_length(&self.changes, &self.systems, staff, measure).or_else(|| self.length_at(staff))
    }

    pub fn length_at(&self, staff: usize) -> Option<u32> {
        length_at(&self.pieces, staff)
    }
}

impl Rhythm {
    /// Staves of the pieces whose measures agree, with their length.
    pub(crate) fn lengths(&self) -> Vec<(Range<usize>, u32)> {
        let known = |p: &Piece| Some((p.staves.clone(), p.length?));
        self.pieces.iter().filter_map(known).collect()
    }
}

fn length_at(pieces: &[Piece], staff: usize) -> Option<u32> {
    pieces.iter().find(|p| p.staves.contains(&staff))?.length
}

/// Divides the page after systems that end with a double barline.
pub(crate) fn sections(
    staves: usize,
    systems: &[System],
    barlines: &[Barline],
    heads: &[NoteHead],
) -> Vec<Range<usize>> {
    let ends = |system: &System| {
        system.staves.clone().all(|i| {
            let last = barlines.iter().rfind(|b| b.staff == i);
            let closes = |b: &Barline| {
                matches!(
                    b.kind,
                    BarlineKind::Double | BarlineKind::Final | BarlineKind::RepeatEnd
                )
            };
            last.is_some_and(|b| closes(b) && !heads.iter().any(|h| h.staff == i && h.x > b.x))
        })
    };
    let mut out = Vec::new();
    let mut start = 0;
    for pair in systems.windows(2).filter(|p| ends(&p[0])) {
        out.push(start..pair[1].staves.start);
        start = pair[1].staves.start;
    }
    out.push(start..staves);
    out
}

pub fn duration(value: u32, dots: u32) -> u32 {
    let base = WHOLE / value.max(1);
    2 * base - (base >> dots)
}

/// Another possible duration of an event.
#[derive(Clone, Copy, Debug)]
struct Change {
    duration: u32,
    cost: u32,
    /// `None` for rests.
    note: Option<Alternative>,
}

impl Change {
    fn note(other: Alternative) -> Self {
        Self {
            duration: duration(other.value, other.dots),
            cost: other.cost,
            note: Some(other),
        }
    }

    fn rest(rest: &Rest) -> Self {
        Self {
            duration: duration(rest.value, rest.dots),
            cost: 1,
            note: None,
        }
    }
}

/// Note, chord or rest.
#[derive(Clone, Debug)]
pub(crate) struct Event {
    pub x: f32,
    /// `None`: can belong to either voice.
    pub stem: Option<StemDirection>,
    pub duration: u32,
    /// Whole rests also stand for a full measure of any length.
    pub full_rest: bool,
    pub cue: bool,
    /// Grace notes have no duration.
    pub grace: bool,
    /// Is there a beam to the next note of the same voice?
    joined: bool,
    /// A head of another voice at the same place.
    unison: Option<usize>,
    /// Another voice has a note at the same place, so the measure cannot be a single voice.
    together: bool,
    /// One of three notes in the time of two.
    pub triplet: bool,
    /// See [`NoteHead::bracket`].
    bracket: u32,
    /// Index of the rest or indices of the heads, and the duration they could have as well.
    pub rest: Option<usize>,
    pub heads: Vec<usize>,
    alternatives: Vec<Change>,
}

/// Length of a measure according to the time signature. If it is certain, notes cannot contradict it.
#[derive(Clone, Copy, Debug)]
pub struct Printed {
    pub length: u32,
    pub certain: bool,
}

/// Contradictions if the notes of one staff exclude each other.
const IMPOSSIBLE: usize = 100;

/// Place and onset of everything in a measure that adds up.
struct Reference {
    staff: usize,
    measure: usize,
    onsets: Vec<(f32, u32)>,
}

/// Finds the length of the measures and corrects doubtful note values that contradict it.
pub fn check_rhythm(
    staves: &[Staff],
    systems: &[System],
    barlines: &[Barline],
    heads: &mut [NoteHead],
    rests: &mut [Rest],
    printed: Option<Printed>,
    changes: Vec<LocalLength>,
) -> Rhythm {
    let ranges: Vec<Range<usize>> = systems.iter().map(|s| s.staves.clone()).collect();
    let local = |staff: usize, measure: usize| local_length(&changes, &ranges, staff, measure);
    struct Measure {
        check: MeasureCheck,
        events: Vec<Event>,
        /// Including the doubtful rests, with no duration.
        all: Vec<Event>,
        may_be_short: bool,
        /// There is no barline at the end of the line.
        open: bool,
    }
    // Not at the end of the staff
    let inner = |b: &Barline| {
        let staff = &staves[b.staff];
        b.x < staff.x1 - 2.0 * staff.spacing_at(b.x)
    };
    let mut measures = Vec::new();
    for (i, staff) in staves.iter().enumerate() {
        let bars: Vec<&Barline> = barlines.iter().filter(|b| b.staff == i).collect();
        for m in 0..=bars.len() {
            let mut all = events(staff, i, m, heads, rests);
            all.retain(|e| !e.grace);
            let events: Vec<Event> = all.iter().filter(|e| e.duration > 0).cloned().collect();
            if events.is_empty() {
                continue;
            }
            let opens = |b: &&Barline| matches!(b.kind, BarlineKind::RepeatStart | BarlineKind::RepeatBoth);
            let closes = |b: &&Barline| b.kind != BarlineKind::Single;
            // The first and last measure of the page and of repeated sections. A song can have a single measure above it that
            // shows how it is accompanied.
            let above = |s: &System| {
                s.staves
                    .clone()
                    .all(|k| k < i && !barlines.iter().any(|b| b.staff == k && inner(b)))
            };
            let top = match systems {
                [] => true,
                [pattern, song, ..] if above(pattern) => song.staves.contains(&i),
                [first, ..] => first.staves.contains(&i),
            };
            let first = m == 0 && top || m > 0 && opens(&bars[m - 1]);
            let last = bars.get(m).is_none_or(closes) || m > 0 && closes(&bars[m - 1]);
            measures.push(Measure {
                check: MeasureCheck {
                    staff: i,
                    measure: m,
                    x0: if m == 0 { staff.x0 } else { bars[m - 1].x },
                    x1: bars.get(m).map_or(staff.x1, |b| b.x),
                    sum: events.iter().map(|e| e.duration).sum(),
                    fit: Fit::Wrong,
                },
                events,
                all,
                may_be_short: first || last,
                open: m == bars.len(),
            });
        }
    }
    let lengths = LENGTHS.map(|n| n * WHOLE / 16);
    // A whole rest fits any length, so it says nothing.
    let rests_only = |m: &&Measure| matches!(m.events.as_slice(), [only] if only.full_rest);
    // Two whole notes next to each other can be two voices or two halves of a long measure.
    let wholes_only =
        |m: &&Measure| m.events.len() == 2 && m.events.iter().all(|e| e.stem.is_none() && e.duration == WHOLE);
    let estimate = |telling: &[&Measure], printed: Option<Printed>| -> Option<u32> {
        let supports = |with_triplets: bool| {
            lengths.map(|length| {
                let good = |m: &&Measure| {
                    fits(&m.events, length) || with_triplets && choose_triplets(&m.events, length).is_some()
                };
                (length, telling.iter().copied().filter(good).count())
            })
        };
        let plain = supports(false);
        let support = |length: u32| match plain.iter().find(|p| p.0 == length) {
            Some(p) => p.1,
            None => telling.iter().filter(|m| fits(&m.events, length)).count(),
        };
        let best = lengths.iter().copied().max_by_key(|&n| support(n));
        // The time signature wins unless the notes clearly contradict it.
        let certain = printed.filter(|p| p.certain).map(|p| p.length);
        let printed = printed
            .map(|p| p.length)
            .filter(|&n| 2 * support(n) >= best.map_or(0, support));
        let share = |n: u32| support(n) as f32 / telling.len().max(1) as f32;
        // Notes are more often missed than invented, so many longer measures contradict a length.
        let contradicted = |n: u32| {
            let explained = |m: &Measure| fits(&m.events, n) || choose_triplets(&m.events, n).is_some();
            let longer = telling.iter().filter(|m| 2 * m.check.sum >= 3 * n && !explained(m));
            longer.count() > telling.iter().filter(|m| explained(m)).count()
        };
        let possible: Vec<u32> = lengths.iter().copied().filter(|&n| !contradicted(n)).collect();
        let best = possible.iter().copied().max_by_key(|&n| support(n));
        // Without a time signature, no other length may be nearly as good.
        let clear = |&n: &u32| {
            // Two voices of the same length also look like a single one that is twice as long.
            let share = |k: u32| {
                let doubled = |m: &&&Measure| k == 2 * n && fits(&m.events, n);
                let own = telling.iter().filter(|m| fits(&m.events, k) && !doubled(m)).count();
                own as f32 / telling.len().max(1) as f32
            };
            let others = possible.iter().copied().filter(|&k| k != n);
            share(n) >= MIN_SHARE || share(n) >= MIN_CLEAR && share(n) >= 2.5 * others.map(share).fold(0.0, f32::max)
        };
        let length = certain.or_else(|| printed.filter(|&n| share(n) >= MIN_PRINTED).or(best.filter(clear)));
        // Triplets without a printed 3 leave few measures that fit as they are.
        length.or_else(|| {
            let mut all = supports(true).to_vec();
            all.retain(|p| possible.contains(&p.0));
            all.sort_by_key(|p| std::cmp::Reverse(p.1));
            let share = |k: usize| all.get(k).map_or(0, |p| p.1) as f32 / telling.len().max(1) as f32;
            // `all` is empty if the notes contradict every length.
            let first = all.first().map(|p| p.0);
            first.filter(|_| share(0) >= MIN_TRIPLETS && share(0) >= 1.5 * share(1))
        })
    };
    let telling = |staves: &Range<usize>| -> Vec<&Measure> {
        let within = |m: &&Measure| staves.contains(&m.check.staff) && !rests_only(m) && !wholes_only(m);
        let usual = |m: &&Measure| local(m.check.staff, m.check.measure).is_none();
        measures.iter().filter(within).filter(usual).collect()
    };
    let pieces: Vec<Piece> = {
        let sections = sections(staves.len(), systems, barlines, heads);
        let main = sections.iter().max_by_key(|s| telling(s).len()).cloned();
        let main = main.unwrap_or(0..staves.len());
        let length = estimate(&telling(&main), printed);
        let own = |section: &Range<usize>| {
            const MIN_MEASURES: usize = 3;
            let own = telling(section);
            let support = |n: u32| own.iter().filter(|m| fits(&m.events, n)).count();
            let differs = |&n: &u32| support(n) >= MIN_MEASURES && support(n) > 2 * length.map_or(0, support);
            let length = if *section == main {
                length
            } else {
                estimate(&own, None).filter(differs).or(length)
            };
            Piece {
                staves: section.clone(),
                length,
            }
        };
        sections.iter().map(own).collect()
    };
    let length_of = |m: &MeasureCheck| local(m.staff, m.measure).or_else(|| length_at(&pieces, m.staff));
    // A line can end within a measure, which then goes on in the next system.
    let continued = |m: &Measure| {
        let system = systems.iter().position(|s| s.staves.contains(&m.check.staff))?;
        let (own, before) = (&systems[system].staves, &systems[system.checked_sub(1)?].staves);
        let staff = before.start + m.check.staff - own.start;
        let begins = |b: &Measure| b.open && b.check.staff == staff;
        let begin = measures.iter().position(begins).filter(|_| own.len() == before.len())?;
        (m.check.measure == 0).then_some(begin)
    };
    // Onsets in the measures that need no correction: what sounds together stands below each other.
    let system_of = |staff: usize| systems.iter().position(|s| s.staves.contains(&staff));
    let known: Vec<Reference> = measures
        .iter()
        .filter_map(|m| {
            let n = length_of(&m.check)?;
            let events = if fits(&m.events, n) {
                m.events.clone()
            } else {
                with_triplets(&m.events, &choose_triplets(&m.events, n)?)
            };
            let onsets = onsets(&events, n, &staves[m.check.staff]);
            let (staff, measure) = (m.check.staff, m.check.measure);
            (onsets.len() > 1).then_some(Reference { staff, measure, onsets })
        })
        .collect();
    // Number of staves that contradict these events.
    let contradictions = |m: &Measure, events: &[Event], length: u32| {
        let staff = &staves[m.check.staff];
        let own = onsets(events, length, staff);
        if own.is_empty() {
            return 1;
        }
        let same = |k: &&Reference| {
            k.staff != m.check.staff && k.measure == m.check.measure && system_of(k.staff) == system_of(m.check.staff)
        };
        let others = known.iter().filter(same);
        let spacing = staff.spacing_at(own[0].0);
        // The same place cannot be two times either.
        let twice = |a: &(f32, u32)| {
            let same = |b: &&(f32, u32)| b.1 != a.1 && (a.0 - b.0).abs() < 0.3 * spacing;
            own.iter().any(|b| same(&b))
        };
        // Notes of two voices at the same time are closer to each other than those of two staves.
        let apart = |a: &(f32, u32)| own.iter().any(|b| b.1 == a.1 && (a.0 - b.0).abs() > 2.0 * spacing);
        others.filter(|k| disagree(&own, &k.onsets, spacing)).count()
            + own.iter().any(apart) as usize
            + if own.iter().any(twice) { IMPOSSIBLE } else { 0 }
    };
    // Triplets that add up, but with notes at the same place at two times.
    let misplaced = |m: &Measure, n: u32| {
        let chosen = choose_triplets(&m.events, n);
        chosen.is_some_and(|t| contradictions(m, &with_triplets(&m.events, &t), n) >= IMPOSSIBLE)
    };
    let mut joined: Vec<Option<Fit>> = vec![None; measures.len()];
    for (k, m) in measures.iter().enumerate() {
        let (Some(n), Some(begin)) = (length_of(&m.check), continued(m)) else {
            continue;
        };
        let b = &measures[begin];
        let complete = |m: &Measure| m.check.sum >= n || fits(&m.events, n);
        if complete(m) || complete(b) {
            continue;
        }
        let shift = staves[b.check.staff].x1 - staves[m.check.staff].x0;
        let join = |a: &[Event], b: &[Event]| -> Vec<Event> {
            let moved = b.iter().cloned().map(|e| Event { x: e.x + shift, ..e });
            a.iter().cloned().chain(moved).collect()
        };
        let (events, all) = (join(&b.events, &m.events), join(&b.all, &m.all));
        let fit = if fits(&events, n) {
            Fit::Exact
        } else if triplets(&events, n, heads, rests)
            || correct_until(|e| fits(e, n), |_| 0, false, &all, heads, rests)
            || corrected_triplets(&events, n, |_| 0, false, heads, rests)
        {
            Fit::Corrected
        } else {
            continue;
        };
        (joined[k], joined[begin]) = (Some(fit), Some(fit));
    }
    // A measure is only short if it is in all staves of the system: is there one that is full?
    let full: Vec<(usize, usize)> = measures
        .iter()
        .filter(|m| {
            let fills = |n: u32| fits(&m.events, n) || second_voice_pauses(&m.events, n);
            let short = |n: u32| both_short(&m.events, n);
            !rests_only(m) && length_of(&m.check).is_some_and(|n| fills(n) && !short(n))
        })
        .map(|m| (m.check.staff, m.check.measure))
        .collect();
    let small = |m: &Measure| length_of(&m.check).and_then(|n| small_rest(&m.all, n));
    for r in measures.iter().filter_map(small) {
        rests[r].doubtful = false;
    }
    let full_elsewhere = |m: &MeasureCheck| {
        let system = ranges.iter().find(|s| s.contains(&m.staff));
        system.is_some_and(|s| {
            full.iter()
                .any(|(staff, k)| *k == m.measure && *staff != m.staff && s.contains(staff))
        })
    };
    let short: Vec<ShortMeasure> = measures
        .iter()
        .filter(|m| m.may_be_short && !rests_only(m))
        .map(|m| ShortMeasure {
            staff: m.check.staff,
            measure: m.check.measure,
            all: m.all.clone(),
        })
        .collect();
    let sections = Sections {
        short: &short,
        systems,
        barlines,
    };
    let completed = sections.complete_pickups(&|m| length_of(&m.check()), heads, rests);
    // The same with a voice that goes on in the other staff of its instrument: no value has to change.
    let elsewhere: Vec<(usize, usize)> = measures
        .iter()
        .filter(|m| {
            let part = systems
                .iter()
                .flat_map(|s| &s.parts)
                .find(|p| p.contains(&m.check.staff));
            let beside = |o: &&Measure| {
                let (own, other) = (&m.check, &o.check);
                other.staff != own.staff
                    && other.measure == own.measure
                    && part.is_some_and(|p| p.contains(&other.staff))
            };
            let mut others = measures.iter().filter(beside);
            length_of(&m.check).is_some_and(|n| others.any(|o| goes_on(&m.events, &o.events, n)))
        })
        .map(|m| (m.check.staff, m.check.measure))
        .collect();
    let checks = measures.into_iter().zip(joined).map(|(mut m, joined)| {
        // A measure that may be short is more likely so than that a clear flag is wrong.
        let short = |n: u32| m.may_be_short && m.check.sum < n && !full_elsewhere(&m.check);
        if length_of(&m.check).is_some_and(short) {
            m.all.iter_mut().for_each(keep_flags);
        }
        let place = |c: &&(usize, usize, Fit)| (c.0, c.1) == (m.check.staff, m.check.measure);
        let known = joined.or(completed.iter().find(place).map(|c| c.2));
        let fit = match length_of(&m.check) {
            _ if known.is_some() => known.unwrap_or(Fit::Wrong),
            Some(n) if let Some(chosen) = printed_triplets(&m.events, n) => {
                mark_triplets(&m.events, &chosen, heads, rests);
                Fit::Corrected
            }
            // By chance, triplets can add up as normal notes, but then they do not stand below the other staves.
            Some(n) if fits(&m.events, n) && contradictions(&m, &m.events, n) > 0 => {
                match choose_triplets(&m.events, n) {
                    Some(t) if contradictions(&m, &with_triplets(&m.events, &t), n) == 0 => {
                        triplets(&m.events, n, heads, rests);
                        Fit::Corrected
                    }
                    _ if correct_until(|e| fits(e, n), |e| contradictions(&m, e, n), true, &m.all, heads, rests) => {
                        Fit::Corrected
                    }
                    _ => Fit::Exact,
                }
            }
            Some(n) if fits(&m.events, n) => Fit::Exact,
            Some(n) if held(&m.events, n).is_some() || pauses_below_small(&m.events, n) => Fit::Partial,
            Some(_) if elsewhere.contains(&(m.check.staff, m.check.measure)) => Fit::Partial,
            // Values that are read as printed are better than changed ones.
            Some(n) if in_triplets(&m.events, n) && triplets(&m.events, n, heads, rests) => Fit::Corrected,
            Some(n)
                if correct_until(
                    |e| fits(e, n),
                    |e| contradictions(&m, e, n),
                    false,
                    &m.all,
                    heads,
                    rests,
                ) || misplaced(&m, n)
                    && corrected_triplets(&m.events, n, |e| contradictions(&m, e, n), true, heads, rests)
                    || triplets(&m.events, n, heads, rests) =>
            {
                Fit::Corrected
            }
            Some(n) if corrected_triplets(&m.events, n, |e| contradictions(&m, e, n), false, heads, rests) => {
                Fit::Corrected
            }
            Some(n) if correct_group(&m.events, n, |e| contradictions(&m, e, n), heads) => Fit::Corrected,
            Some(n) if correct_until(|e| held(e, n).is_some(), |_| 0, false, &m.all, heads, rests) => Fit::Corrected,
            // One voice is complete as soon as its doubtful values are corrected, and the other one pauses without rests.
            Some(n)
                if !second_voice_pauses(&m.events, n)
                    && correct_main_voice(&m.all, n, |e| contradictions(&m, e, n), heads, rests) =>
            {
                Fit::Corrected
            }
            // The second voice can begin late, but only the other staves tell which value is wrong then.
            Some(n)
                if uneven_split(&m.events, n, near(&staves[m.check.staff])).is_none()
                    && !second_voice_pauses(&m.events, n)
                    && correct_until(
                        |e| uneven_split(e, n, near(&staves[m.check.staff])).is_some(),
                        |e| contradictions(&m, e, n),
                        true,
                        &m.all,
                        heads,
                        rests,
                    ) =>
            {
                Fit::Corrected
            }
            Some(n)
                if m.may_be_short && !full_elsewhere(&m.check) && (m.check.sum < n || both_short(&m.events, n))
                    || second_voice_pauses(&m.events, n) =>
            {
                Fit::Partial
            }
            Some(n) if let Some(chosen) = triplets_under_a_beam(&m.events, n, &staves[m.check.staff]) => {
                mark_triplets(&m.events, &chosen, heads, rests);
                Fit::Partial
            }
            Some(n) if uneven_split(&m.events, n, near(&staves[m.check.staff])).is_some() => Fit::Partial,
            Some(n) if brief_voice(&m.events, n, &staves[m.check.staff]).is_some() => Fit::Partial,
            Some(n)
                if correct_until(
                    |e| brief_voice(e, n, &staves[m.check.staff]).is_some(),
                    |e| contradictions(&m, e, n),
                    true,
                    &only_rests_doubtful(&m.all),
                    heads,
                    rests,
                ) =>
            {
                Fit::Corrected
            }
            Some(n) if let Some(chosen) = brief_triplets(&m.events, n, &staves[m.check.staff]) => {
                mark_triplets(&m.events, &chosen, heads, rests);
                Fit::Partial
            }
            Some(n)
                if m.open
                    && let Some(chosen) = cut_off_triplets(&m.events, n) =>
            {
                mark_triplets(&m.events, &chosen, heads, rests);
                Fit::Partial
            }
            _ => Fit::Wrong,
        };
        MeasureCheck { fit, ..m.check }
    });
    let mut checks: Vec<MeasureCheck> = checks.collect();
    for system in systems {
        aligned_triplets(staves, system, &mut checks, &length_of, heads, rests);
    }
    sections.compare_staves(&mut checks, &length_of);
    // A hand can go on in the other staff of its instrument, without rests in its own one.
    let parts = || systems.iter().flat_map(|s| &s.parts);
    for c in checks.iter_mut().filter(|c| c.fit == Fit::Wrong) {
        let (Some(n), Some(part)) = (length_of(c), parts().find(|p| p.contains(&c.staff))) else {
            continue;
        };
        let sounding = |i: usize| {
            let mut all = events(&staves[i], i, c.measure, heads, rests);
            all.retain(|e| e.duration > 0);
            all
        };
        let own = sounding(c.staff);
        let mut others = part.clone().filter(|&i| i != c.staff);
        if others.any(|i| goes_on(&own, &sounding(i), n)) {
            c.fit = Fit::Partial;
        }
    }
    // A whole note that fills the measure has no dot, that is the end of a slur.
    for h in heads.iter_mut().filter(|h| h.value == 1 && h.dots > 0 && !h.manual) {
        let length = local(h.staff, h.measure).or_else(|| length_at(&pieces, h.staff));
        if length == Some(WHOLE) {
            h.dots = 0;
        }
    }
    let largest = pieces.iter().max_by_key(|p| p.staves.len());
    Rhythm {
        length: largest.and_then(|p| p.length),
        measures: checks.into_iter().filter(|m| length_of(m).is_some()).collect(),
        pieces,
        systems: ranges.clone(),
        changes: changes.clone(),
    }
}

/// Measure of a staff that may be shorter than the others: at the beginning or end of a section
struct ShortMeasure {
    staff: usize,
    measure: usize,
    /// Including the doubtful rests, with no duration.
    all: Vec<Event>,
}

impl ShortMeasure {
    /// Where it is, for functions that only look at that
    fn check(&self) -> MeasureCheck {
        MeasureCheck {
            staff: self.staff,
            measure: self.measure,
            x0: 0.0,
            x1: 0.0,
            sum: self.all.iter().map(|e| e.duration).sum(),
            fit: Fit::Partial,
        }
    }

    fn lasts(&self, length: u32) -> bool {
        let events: Vec<Event> = self.all.iter().filter(|e| e.duration > 0).cloned().collect();
        length > 0 && fits(&events, length)
    }

    /// Sums of the notes with stems up and down, each with the rests, and of all together
    fn sums(&self) -> [u32; 3] {
        let sum = |other: StemDirection| -> u32 {
            let own = self.all.iter().filter(|e| e.stem != Some(other));
            own.map(|e| e.duration).sum()
        };
        [sum(StemDirection::Down), sum(StemDirection::Up), self.check().sum]
    }

    /// Lengths it can have, as a single voice or as two
    fn lengths(&self) -> Vec<u32> {
        let mut all = self.sums().to_vec();
        all.retain(|&n| self.lasts(n));
        all.sort_unstable();
        all
    }
}

/// The measures at the beginning and end of the sections of a piece
struct Sections<'a> {
    short: &'a [ShortMeasure],
    systems: &'a [System],
    barlines: &'a [Barline],
}

impl Sections<'_> {
    /// System and measure
    fn places(&self) -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = Vec::new();
        for m in self.short {
            let system = self.systems.iter().position(|s| s.staves.contains(&m.staff));
            out.extend(system.map(|s| (s, m.measure)).filter(|p| !out.contains(p)));
        }
        out
    }

    /// The same measure in all staves
    fn staves(&self, (system, measure): (usize, usize)) -> Vec<&ShortMeasure> {
        let own = self.short.iter().filter(|m| m.measure == measure);
        own.filter(|m| self.systems[system].staves.contains(&m.staff)).collect()
    }

    /// The length that all of them have
    fn agreed(own: &[&ShortMeasure]) -> Option<u32> {
        let mut lengths = own.first()?.lengths().into_iter();
        lengths.find(|&n| own.iter().all(|m| m.lasts(n)))
    }

    fn bars(&self, system: usize) -> Vec<BarlineKind> {
        let first = self.systems[system].staves.start;
        let own = self.barlines.iter().filter(|b| b.staff == first);
        own.map(|b| b.kind).collect()
    }

    /// The measure after a barline, which can be in the next system
    fn after(&self, system: usize, bar: usize) -> (usize, usize) {
        let last = bar + 1 == self.bars(system).len() && self.staves((system, bar + 1)).is_empty();
        if last && system + 1 < self.systems.len() {
            (system + 1, 0)
        } else {
            (system, bar + 1)
        }
    }

    /// The pickup that a measure completes: the one after it if a repeated section begins there, and at the end of the
    /// section its first one
    fn pickup(&self, (system, measure): (usize, usize)) -> Option<(usize, usize)> {
        let found = match self.bars(system).get(measure)? {
            BarlineKind::RepeatStart => self.after(system, measure),
            BarlineKind::RepeatEnd | BarlineKind::RepeatBoth => {
                let opens = |k: &BarlineKind| matches!(k, BarlineKind::RepeatStart | BarlineKind::RepeatBoth);
                let start = (0..=system).rev().find_map(|s| {
                    let all = self.bars(s);
                    let before = if s == system { measure } else { all.len() };
                    Some(self.after(s, all[..before].iter().rposition(opens)?))
                });
                start.unwrap_or((0, 0))
            }
            _ => return None,
        };
        (found != (system, measure)).then_some(found)
    }

    /// Together with the pickup, the last measure of a section is as long as the others. If this is so in one staff, the
    /// other staves must not be longer or shorter. Returns staff and measure of those that were compared.
    fn complete_pickups(
        &self,
        length_of: &impl Fn(&ShortMeasure) -> Option<u32>,
        heads: &mut [NoteHead],
        rests: &mut [Rest],
    ) -> Vec<(usize, usize, Fit)> {
        let mut out = Vec::new();
        for place in self.places() {
            let own = self.staves(place);
            let length = own.first().and_then(|m| length_of(m));
            let pickup = self.pickup(place).and_then(|p| Self::agreed(&self.staves(p)));
            let (Some(length), Some(pickup)) = (length, pickup) else {
                continue;
            };
            let rest = length.saturating_sub(pickup);
            if !own.iter().any(|m| m.lasts(rest)) {
                continue;
            }
            out.extend(own.iter().map(|m| {
                let fit = if m.lasts(rest) {
                    Fit::Partial
                } else if correct_until(|e| fits(e, rest), |_| 0, false, &m.all, heads, rests) {
                    Fit::Corrected
                } else {
                    Fit::Wrong
                };
                (m.staff, m.measure, fit)
            }));
        }
        out
    }

    /// A short measure has the same length in all staves of a system, otherwise something is missing.
    fn compare_staves(&self, checks: &mut [MeasureCheck], length_of: &impl Fn(&MeasureCheck) -> Option<u32>) {
        for place in self.places() {
            let own = self.staves(place);
            let check = |m: &&ShortMeasure| {
                let own = |c: &MeasureCheck| (c.staff, c.measure) == (m.staff, m.measure) && c.fit == Fit::Partial;
                let short = |c: &MeasureCheck| length_of(c).is_some_and(|n| m.sums()[..2].iter().all(|&s| s < n));
                checks.iter().position(own).filter(|&k| short(&checks[k]))
            };
            let all: Option<Vec<usize>> = own.iter().map(check).collect();
            if Self::agreed(&own).is_none() {
                all.into_iter().flatten().for_each(|k| checks[k].fit = Fit::Wrong);
            }
        }
    }
}

/// If everything else in the measure has the same size, a single head of the other size belongs to the chord on its stem.
/// So do all small ones if each of them shares its stem with a normal one: another voice has stems of its own.
fn join_odd_sizes(notes: &mut Vec<(&NoteHead, Event)>) {
    let on_stem = |notes: &[(&NoteHead, Event)], i: usize| {
        let same = |j: &usize| {
            let ((a, own), (b, other)) = (&notes[i], &notes[*j]);
            let tips = a.tip.zip(b.tip);
            let same = tips.is_some_and(|(a, b)| (a.0 - b.0).abs() < 1.0 && (a.1 - b.1).abs() < 1.0);
            *j != i && !other.grace && same && own.stem == other.stem && own.duration == other.duration
        };
        (0..notes.len()).find(same)
    };
    for cue in [true, false] {
        let odd: Vec<usize> = (0..notes.len())
            .filter(|&i| !notes[i].1.grace && notes[i].1.cue == cue)
            .collect();
        let shared = odd.iter().all(|&i| on_stem(notes, i).is_some());
        if odd.is_empty() || !shared || !cue && odd.len() > 1 {
            continue;
        }
        for &i in odd.iter().rev() {
            if let Some(j) = on_stem(notes, i) {
                let heads = std::mem::take(&mut notes[i].1.heads);
                notes[j].1.heads.extend(heads);
                notes.remove(i);
            }
        }
        return;
    }
}

/// Notes, chords and rests of a measure from left to right.
pub(crate) fn events(staff: &Staff, index: usize, measure: usize, heads: &[NoteHead], rests: &[Rest]) -> Vec<Event> {
    let mut notes: Vec<(&NoteHead, Event)> = Vec::new();
    let own = |h: &NoteHead| h.voice_staff.unwrap_or(h.staff) == index && h.measure == measure;
    for (k, h) in heads.iter().enumerate().filter(|(_, h)| own(h)) {
        let s = staff.spacing_at(h.x);
        let cue = |h: &NoteHead| h.size < 0.9;
        let same = |o: &NoteHead| match (o.tip, h.tip) {
            // Notes of a chord have the same size and value.
            _ if cue(o) != cue(h) || o.value != h.value || o.grace != h.grace => false,
            // Without a printed stem, which happens if the note was set by hand.
            _ if h.stem.is_some() && (o.tip.is_none() || h.tip.is_none()) => {
                o.stem == h.stem && (o.x - h.x).abs() < 0.45 * s
            }
            (Some(a), Some(b)) => o.stem == h.stem && (a.0 - b.0).abs() < 1.0 && (a.1 - b.1).abs() < 1.0,
            // One of the whole notes of a second is beside the others.
            (None, None) => (o.x - h.x).abs() < if h.value == 1 { 2.0 } else { 1.5 } * s,
            _ => false,
        };
        if let Some(chord) = notes.iter_mut().find(|n| same(n.0)) {
            chord.1.heads.push(k);
            chord.1.joined |= h.beam;
        } else {
            let event = Event {
                x: h.x,
                stem: h.voice_stem.or(h.stem),
                duration: match h.grace {
                    Some(_) => 0,
                    None => duration(h.value, h.dots) * if h.triplet { 2 } else { 3 } / 3,
                },
                full_rest: false,
                cue: cue(h) && h.grace.is_none(),
                grace: h.grace.is_some(),
                joined: h.beam,
                unison: None,
                together: false,
                triplet: h.triplet,
                bracket: h.bracket,
                rest: None,
                heads: vec![k],
                alternatives: h.alternatives.iter().map(|&a| Change::note(a)).collect(),
            };
            notes.push((h, event));
        }
    }
    join_odd_sizes(&mut notes);
    // Without small notes, a doubtful small rest is a letter. Eighth rests have a clearer shape.
    let small = notes.iter().any(|n| n.1.cue);
    let possible = |r: &Rest| r.doubtful && (small || !r.cue || r.value != 4);
    let rests = rests.iter().enumerate();
    let rests = rests
        .filter(|(_, r)| r.staff == index && r.measure == measure)
        .map(|(k, r)| Event {
            x: r.x,
            stem: None,
            duration: match r.doubtful {
                true => 0,
                false => duration(r.value, r.dots) * if r.triplet { 2 } else { 3 } / 3,
            },
            full_rest: r.value == 1,
            cue: r.cue,
            grace: false,
            joined: false,
            unison: None,
            together: false,
            triplet: r.triplet,
            bracket: 0,
            rest: Some(k),
            heads: Vec::new(),
            alternatives: possible(r).then(|| Change::rest(r)).into_iter().collect(),
        });
    for i in 0..notes.len() {
        let beside = |a: &NoteHead, b: &NoteHead| {
            let opposite = a.stem.is_some() && b.stem.is_some() && a.stem != b.stem;
            opposite && (a.x - b.x).abs() < 0.3 * staff.spacing_at(a.x)
        };
        notes[i].1.together = notes.iter().any(|o| beside(notes[i].0, o.0));
        let shared = |a: &NoteHead, b: &NoteHead| {
            a.step == b.step && a.stem != b.stem && (a.x - b.x).abs() < 0.2 * staff.spacing_at(a.x)
        };
        let own = &notes[i].1.heads;
        let others = notes
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .flat_map(|(_, n)| &n.1.heads);
        let unison = others
            .copied()
            .find(|&b| own.iter().any(|&a| shared(&heads[a], &heads[b])));
        notes[i].1.unison = unison;
    }
    let mut out: Vec<Event> = notes.into_iter().map(|n| n.1).chain(rests).collect();
    out.sort_by(|a, b| a.x.total_cmp(&b.x));
    out
}

/// Can the events fill the measure, as a single voice or as two voices with opposite stems?
fn fits(events: &[Event], length: u32) -> bool {
    // Cue notes may only be an alternative or ornament.
    let without_cue: Vec<Event> = events.iter().filter(|e| !e.cue).cloned().collect();
    fill(events, length)
        || without_cue.len() < events.len() && fill(&without_cue, length)
        || small_with_rests(events, length).is_some()
        || lasting(events, length).is_some()
}

/// Small notes above a full voice can have the rests of the measure to themselves, even with stems on the same side.
/// Tells for each event whether it belongs to them.
fn small_with_rests(events: &[Event], length: u32) -> Option<Vec<bool>> {
    let is_small = |e: &Event| e.cue || e.rest.is_some();
    let (small, main): (Vec<Event>, Vec<Event>) = events.iter().cloned().partition(is_small);
    let both = small.iter().any(|e| e.rest.is_none()) && small.iter().any(|e| e.rest.is_some()) && !main.is_empty();
    let sum = |all: &[Event]| all.iter().map(|e| e.duration).sum::<u32>();
    (both && sum(&small) == length && sum(&main) == length).then(|| events.iter().map(is_small).collect())
}

/// Index of the doubtful small rest that completes the small notes above a voice that is complete without them.
fn small_rest(all: &[Event], length: u32) -> Option<usize> {
    let normal: Vec<Event> = all.iter().filter(|e| !e.cue && e.duration > 0).cloned().collect();
    let sum: u32 = all.iter().filter(|e| e.cue).map(|e| e.duration).sum();
    if sum == 0 || normal.is_empty() || !fill(&normal, length) {
        return None;
    }
    let completes = |e: &&Event| e.alternatives.iter().any(|a| sum + a.duration == length);
    let mut found = all.iter().filter(|e| e.cue && e.duration == 0).filter(completes);
    found.next().filter(|_| found.next().is_none())?.rest
}

/// Index of a note that a third voice holds while another one goes on from the same head. Without it, one voice has to
/// fill the measure, and the other one pauses without rests.
fn held(events: &[Event], length: u32) -> Option<usize> {
    const MAX_RESTS: usize = 6;
    let fits = |without: usize| {
        let others = || {
            events
                .iter()
                .enumerate()
                .filter(move |(i, _)| *i != without)
                .map(|(_, e)| e)
        };
        let sum = |d: StemDirection| -> u32 { others().filter(|e| e.stem == Some(d)).map(|e| e.duration).sum() };
        let rests: Vec<u32> = others().filter(|e| e.stem.is_none()).map(|e| e.duration).collect();
        let total: u32 = rests.iter().sum();
        let (up, down) = (sum(StemDirection::Up), sum(StemDirection::Down));
        let divided = |set: u32| {
            let own = rests.iter().enumerate().filter(|(i, _)| set >> i & 1 == 1);
            let own: u32 = own.map(|r| r.1).sum();
            let voices = [up + total - own, down + own];
            voices.contains(&length) && voices.iter().all(|v| (1..=length).contains(v))
        };
        rests.len() <= MAX_RESTS && (0..1u32 << rests.len()).any(divided)
    };
    let longer = |i: usize| {
        let a = &events[i];
        let other = events.iter().find(|b| a.unison.is_some_and(|h| b.heads.contains(&h)));
        !a.joined && other.is_some_and(|b| b.joined && a.duration >= 2 * b.duration)
    };
    (0..events.len()).find(|&i| longer(i) && fits(i))
}

/// The same events with note values that are beyond doubt.
fn only_rests_doubtful(events: &[Event]) -> Vec<Event> {
    let mut events = events.to_vec();
    for e in events.iter_mut().filter(|e| e.rest.is_none()) {
        e.alternatives.clear();
    }
    events
}

/// The same with another condition than that the events fill the measure.
fn correct_until(
    good: impl Fn(&[Event]) -> bool,
    contradictions: impl Fn(&[Event]) -> usize,
    strict: bool,
    events: &[Event],
    heads: &mut [NoteHead],
    rests: &mut [Rest],
) -> bool {
    const MAX_COST: u32 = 4;
    /// With more doubtful notes, only small changes are tried.
    const MAX_DOUBTFUL: usize = 10;
    /// Dirt that was taken for music can have hundreds of notes in a measure. Real ones have up to 24, and need up to 80
    /// tries.
    const MAX_EVENTS: usize = 100;
    const MAX_TRIES: usize = 2000;
    if events.len() > MAX_EVENTS {
        return false;
    }
    let doubtful: Vec<usize> = (0..events.len())
        .filter(|&i| !events[i].alternatives.is_empty())
        .collect();
    let max = if doubtful.len() > MAX_DOUBTFUL { 2 } else { MAX_COST };
    // `strict`: only changes that no other staff contradicts.
    // The cheapest change that no other staff contradicts, or else the cheapest of all.
    let mut doubted = None;
    let mut tries = 0;
    for cost in 1..=MAX_COST {
        // Beyond that, only if everything found so far is impossible.
        let impossible = |f: &Vec<(usize, _)>| f.iter().all(|f| f.0 >= IMPOSSIBLE);
        if cost > max && !(cost == max + 1 && doubted.as_ref().is_some_and(impossible)) {
            break;
        }
        let mut found = Vec::new();
        let few = choose(events, &doubtful, cost, &mut Vec::new(), &mut |choice| {
            tries += 1;
            if tries > MAX_TRIES {
                return false;
            }
            let mut changed = events.to_vec();
            for &(e, k) in choice {
                changed[e].duration = events[e].alternatives[k].duration;
            }
            changed.retain(|e| e.duration > 0);
            if good(&changed) {
                found.push((contradictions(&changed), choice.to_vec()));
            }
            true
        });
        if !few {
            return false;
        }
        if found.is_empty() {
            continue;
        }
        let agreeing = found.iter().filter(|f| f.0 == 0).count();
        // If several notes could be the wrong one, the measure stays marked.
        if agreeing > 1 {
            return false;
        }
        if agreeing == 1 {
            let choice = found.into_iter().find(|f| f.0 == 0);
            doubted = Some(choice.into_iter().collect());
            break;
        }
        if doubted.as_ref().is_none_or(impossible) {
            doubted = Some(found);
        }
    }
    let Some([(contradictions, choice)]) = doubted.as_deref() else {
        return false;
    };
    if strict && *contradictions > 0 || *contradictions >= IMPOSSIBLE {
        return false;
    }
    for &(e, k) in choice {
        if let Some(r) = events[e].rest {
            rests[r].doubtful = false;
        }
        if let Some(other) = events[e].alternatives[k].note {
            events[e].heads.iter().for_each(|&h| set_value(&mut heads[h], other));
        }
    }
    true
}

/// Leaves out the values without the flag or beam that was clearly found.
fn keep_flags(event: &mut Event) {
    const CLEAR: u32 = 3;
    let short = event.duration < WHOLE / 4;
    let loses = |a: &Change| a.cost >= CLEAR && a.note.is_some_and(|n| n.value <= 4);
    event.alternatives.retain(|a| !(short && loses(a)));
}

/// Calls `test` for all choices of alternatives (event, index) with exactly this total cost, until it returns `false`.
fn choose(
    events: &[Event],
    doubtful: &[usize],
    cost: u32,
    choice: &mut Vec<(usize, usize)>,
    test: &mut impl FnMut(&[(usize, usize)]) -> bool,
) -> bool {
    if cost == 0 {
        return test(choice);
    }
    for (i, &e) in doubtful.iter().enumerate() {
        for (k, other) in events[e]
            .alternatives
            .iter()
            .enumerate()
            .filter(|(_, a)| a.cost <= cost)
        {
            choice.push((e, k));
            let more = choose(events, &doubtful[i + 1..], cost - other.cost, choice, test);
            choice.pop();
            if !more {
                return false;
            }
        }
    }
    true
}

/// Notes under the same beams, from left to right
fn beamed_groups(events: &[Event]) -> Vec<Vec<usize>> {
    let mut out = Vec::new();
    for direction in [StemDirection::Up, StemDirection::Down] {
        let mut group = Vec::new();
        for i in (0..events.len()).filter(|&i| events[i].stem == Some(direction)) {
            group.push(i);
            if !events[i].joined {
                out.push(std::mem::take(&mut group));
            }
        }
    }
    out
}

/// A beam that lies on a staff line over its whole length is missing at all notes of a group. Adds it if the measure
/// adds up only then.
fn correct_group(
    events: &[Event],
    length: u32,
    contradictions: impl Fn(&[Event]) -> usize,
    heads: &mut [NoteHead],
) -> bool {
    const MIN_NOTES: usize = 3;
    let shorter = |i: usize| {
        let half = |a: &&Change| 2 * a.duration == events[i].duration;
        events[i].alternatives.iter().find(half)?.note
    };
    let mut works = Vec::new();
    for group in beamed_groups(events).into_iter().filter(|g| g.len() >= MIN_NOTES) {
        let same = group.iter().all(|&i| events[i].duration == events[group[0]].duration);
        let Some(values) = group.iter().map(|&i| shorter(i)).collect::<Option<Vec<_>>>() else {
            continue;
        };
        let mut changed = events.to_vec();
        group.iter().for_each(|&i| changed[i].duration /= 2);
        if same && fits(&changed, length) && contradictions(&changed) == 0 {
            works.push((group, values));
        }
    }
    let [(group, values)] = works.as_slice() else {
        return false;
    };
    for (&i, &value) in group.iter().zip(values) {
        events[i].heads.iter().for_each(|&h| set_value(&mut heads[h], value));
    }
    true
}

fn set_value(head: &mut NoteHead, other: Alternative) {
    head.value = other.value;
    head.dots = other.dots;
    head.beam &= other.value >= 8;
    let kind = if other.value == 2 {
        HeadKind::Hollow
    } else {
        HeadKind::Filled
    };
    head.kind.sort_by_key(|k| k.value != kind);
}

/// Notes that can be triplets, although no 3 has been read: three equal notes under a beam, or several times three.
/// With the normal duration of the notes.
fn triplet_groups(events: &[Event]) -> Vec<(Vec<usize>, u32)> {
    let mut out: Vec<Vec<usize>> = Vec::new();
    // Small notes do not share a beam with the others.
    let kinds = [StemDirection::Up, StemDirection::Down].map(|d| [(d, false), (d, true)]);
    for (direction, cue) in kinds.into_iter().flatten() {
        // A whole voice of equal notes and rests, where beams were missed
        let voice = |i: &usize| {
            let e = &events[*i];
            e.cue == cue && (e.stem == Some(direction) || e.rest.is_some() && !e.full_rest)
        };
        let voice: Vec<usize> = (0..events.len()).filter(voice).collect();
        let first = voice.first().map(|&i| events[i].duration);
        let equal = voice
            .iter()
            .all(|&i| Some(events[i].duration) == first && events[i].bracket == 0);
        if equal && voice.len() >= 6 && voice.len().is_multiple_of(6) {
            out.push(voice);
            continue;
        }
        let mut group: Vec<usize> = Vec::new();
        let beamed = |e: &Event| e.cue == cue && e.stem == Some(direction) && e.bracket == 0;
        for i in (0..events.len()).filter(|&i| beamed(&events[i])) {
            group.push(i);
            if !events[i].joined {
                out.push(std::mem::take(&mut group));
            }
        }
    }
    let normal = |e: &Event| e.duration * if e.triplet { 3 } else { 2 } / 2;
    // One of six notes may have been misread, or one of five and a rest. With only three, too many measures would add up by chance.
    let equal = |g: &[usize]| {
        let like = |i: usize, d: u32| normal(&events[i]) == d || events[i].alternatives.iter().any(|a| a.duration == d);
        let misread = |d: u32| g.iter().filter(|&&i| normal(&events[i]) != d).count();
        let all = |&d: &u32| g.iter().all(|&i| like(i, d)) && 6 * misread(d) <= g.len() + 1;
        g.iter().map(|&i| normal(&events[i])).find(all)
    };
    let short = |d: u32| d <= WHOLE / 8 && d.is_multiple_of(3) && (d / 3).is_power_of_two();
    let triple = |mut g: Vec<usize>| {
        let duration = equal(&g).filter(|&d| short(d))?;
        // Rests under the same beam, or one before or after it.
        let (&first, &last) = (g.first()?, g.last()?);
        let rest = |i: &usize| events[*i].rest.is_some() && normal(&events[*i]) == duration;
        g.extend((first..last).filter(rest));
        g.sort_unstable();
        g.dedup();
        if g.len() % 3 == 2 && g.len() < 6 {
            // Notes of the other voice can stand in between.
            let stem = events[first].stem;
            let other = |i: &usize| events[*i].rest.is_none() && events[*i].stem != stem;
            let before = (0..first).rev().find(|i| !other(i)).filter(rest);
            let after = (last + 1..events.len()).find(|i| !other(i)).filter(rest);
            g.push(before.or(after)?);
        }
        g.sort_unstable();
        g.len().is_multiple_of(3).then_some((g, duration))
    };
    // Beams can be missed, but a whole measure of equal notes says enough.
    let all: Vec<usize> = (0..events.len()).filter(|&i| !events[i].heads.is_empty()).collect();
    if all.len() >= 6
        && let Some(whole) = triple(all)
    {
        return vec![whole];
    }
    let bracket = |n: u32| {
        let group: Vec<usize> = (0..events.len()).filter(|&i| events[i].bracket == n).collect();
        let duration = equal(&group).filter(|d| d.is_multiple_of(3))?;
        (group.len() == 3).then_some((group, duration))
    };
    let mut brackets: Vec<u32> = events.iter().map(|e| e.bracket).filter(|&n| n > 0).collect();
    brackets.sort_unstable();
    brackets.dedup();
    let brackets = brackets.into_iter().filter_map(bracket);
    brackets.chain(out.into_iter().filter_map(triple)).collect()
}

/// `chosen`: indices of the events and their durations as normal notes
fn with_triplets(events: &[Event], chosen: &[(usize, u32)]) -> Vec<Event> {
    let mut out = events.to_vec();
    for &(i, normal) in chosen {
        out[i].duration = normal * 2 / 3;
    }
    out
}

/// Events that become triplets, and the normal duration of each, if the measure adds up only then.
fn choose_triplets(events: &[Event], length: u32) -> Option<Vec<(usize, u32)>> {
    choose_triplets_by(events, |e| fits(e, length), Some(length))
}

/// `explained`: does the measure add up with these events? `length`: of a measure that can be a single voice
fn choose_triplets_by(
    events: &[Event],
    explained: impl Fn(&[Event]) -> bool,
    length: Option<u32>,
) -> Option<Vec<(usize, u32)>> {
    const MAX_GROUPS: usize = 6;
    let groups = triplet_groups(events);
    if groups.is_empty() || groups.len() > MAX_GROUPS {
        return None;
    }
    let chosen = |set: u32| {
        let own = groups.iter().enumerate().filter(move |(k, _)| set >> k & 1 == 1);
        own.flat_map(|(_, (group, duration))| group.iter().map(move |&i| (i, *duration)))
    };
    let works = |set: u32| explained(&with_triplets(events, &chosen(set).collect::<Vec<_>>()));
    let all = (1u32 << groups.len()) - 1;
    let found: Vec<u32> = if works(all) {
        vec![all]
    } else {
        (1..all).filter(|&set| works(set)).collect()
    };
    // If different groups could be the triplets, the ones with a bracket are. Otherwise the measure stays marked.
    let printed = groups.iter().enumerate().filter(|(_, (g, _))| events[g[0]].bracket > 0);
    let printed = printed.fold(0u32, |set, (k, _)| set | 1 << k);
    let set = match found.as_slice() {
        &[set] => set,
        found if printed > 0 => *found.iter().find(|&&set| set == printed)?,
        found => {
            let on_beat = |set: &&u32| {
                let events = with_triplets(events, &chosen(**set).collect::<Vec<_>>());
                length == Some(events.iter().map(|e| e.duration).sum()) && beams_are_on_beat(&events)
            };
            let mut regular = found.iter().filter(on_beat);
            match (regular.next(), regular.next()) {
                (Some(&set), None) => set,
                _ => return None,
            }
        }
    };
    Some(chosen(set).collect())
}

/// Does every beam of a single voice begin on an eighth, or after a short rest that does?
fn beams_are_on_beat(events: &[Event]) -> bool {
    const BEAT: u32 = WHOLE / 8;
    let mut start: u32 = 0;
    let mut before: Option<(u32, &Event)> = None;
    for e in events {
        let begins = e.joined && before.is_none_or(|(_, b)| !b.joined);
        let after_rest = before.is_some_and(|(at, b)| b.rest.is_some() && at.is_multiple_of(BEAT));
        if begins && !start.is_multiple_of(BEAT) && !after_rest {
            return false;
        }
        before = Some((start, e));
        start += e.duration;
    }
    true
}

/// Do several beams with triplets explain the measure, as a single voice whose beams begin where they should?
fn in_triplets(events: &[Event], length: u32) -> bool {
    const MIN_NOTES: usize = 6;
    let single = events.windows(2).all(|e| !e[0].together);
    let fits = |chosen: &Vec<(usize, u32)>| {
        let events = with_triplets(events, chosen);
        let sum: u32 = events.iter().map(|e| e.duration).sum();
        let notes = chosen.iter().all(|&(i, _)| events[i].rest.is_none());
        notes && chosen.len() >= MIN_NOTES && sum == length && beams_are_on_beat(&events)
    };
    single && choose_triplets(events, length).is_some_and(|chosen| fits(&chosen))
}

/// Makes groups of notes triplets if the measure adds up only then.
fn triplets(events: &[Event], length: u32, heads: &mut [NoteHead], rests: &mut [Rest]) -> bool {
    let Some(chosen) = choose_triplets(events, length) else {
        return false;
    };
    mark_triplets(events, &chosen, heads, rests);
    true
}

/// Triplets below printed brackets, if their voice fills the measure only with them.
fn printed_triplets(events: &[Event], length: u32) -> Option<Vec<(usize, u32)>> {
    let mut groups = triplet_groups(events);
    groups.retain(|(g, _)| events[g[0]].bracket > 0 && g.iter().all(|&i| !events[i].triplet));
    let chosen = |(g, duration): &(Vec<usize>, u32)| g.iter().map(|&i| (i, *duration)).collect::<Vec<_>>();
    let chosen: Vec<(usize, u32)> = groups.iter().flat_map(chosen).collect();
    let voice = |events: &[Event], d: Option<StemDirection>| -> u32 {
        events
            .iter()
            .filter(|e| !e.cue && e.stem == d)
            .map(|e| e.duration)
            .sum()
    };
    let changed = with_triplets(events, &chosen);
    let filled = |(g, _): &(Vec<usize>, u32)| {
        let stem = events[g[0]].stem;
        voice(events, stem) > length && voice(&changed, stem) == length
    };
    (!groups.is_empty() && groups.iter().all(filled)).then_some(chosen)
}

/// All notes of a measure at the edge of a page that cuts off its end, if they are too long for it as normal notes, but only
/// one or two are missing as triplets.
fn cut_off_triplets(events: &[Event], length: u32) -> Option<Vec<(usize, u32)>> {
    const MIN_NOTES: usize = 6;
    let first = events.first()?;
    let normal = first.duration;
    let alike = |e: &Event| {
        let note = e.rest.is_none() && e.stem == first.stem && !e.cue && !e.triplet && !e.together;
        note && e.duration == normal
    };
    let count = events.len() as u32;
    let short = normal <= WHOLE / 8 && normal.is_multiple_of(3);
    if events.len() < MIN_NOTES || !short || !events.iter().all(alike) || count * normal <= length {
        return None;
    }
    let one = normal * 2 / 3;
    let all = length / one;
    let missing = length.is_multiple_of(3 * one) && (1..3).contains(&all.checked_sub(count)?);
    missing.then(|| (0..events.len()).map(|i| (i, normal)).collect())
}

/// `chosen`: indices of the events and their durations as normal notes
fn mark_triplets(events: &[Event], chosen: &[(usize, u32)], heads: &mut [NoteHead], rests: &mut [Rest]) {
    for &(i, normal) in chosen {
        let misread = !events[i].triplet && events[i].duration != normal;
        for &h in &events[i].heads {
            heads[h].triplet = true;
            let other = events[i].alternatives.iter().find(|a| misread && a.duration == normal);
            if let Some(other) = other.and_then(|a| a.note) {
                set_value(&mut heads[h], other);
            }
        }
        if let Some(r) = events[i].rest {
            rests[r].triplet = true;
        }
    }
}

/// Groups of three without a printed 3 in measures where a voice is not complete: the notes in the other staves of the
/// system show how long such a group lasts.
fn aligned_triplets(
    staves: &[Staff],
    system: &System,
    checks: &mut [MeasureCheck],
    length_of: &impl Fn(&MeasureCheck) -> Option<u32>,
    heads: &mut [NoteHead],
    rests: &mut [Rest],
) {
    const NEAR: f32 = 0.5;
    let plain = |i: usize, m: usize, heads: &[NoteHead], rests: &[Rest]| -> Vec<Event> {
        let all = events(&staves[i], i, m, heads, rests);
        all.into_iter().filter(|e| e.duration > 0).collect()
    };
    let explained = |e: &[Event], n: u32, staff: &Staff| {
        fits(e, n) || held(e, n).is_some() || second_voice_pauses(e, n) || uneven_split(e, n, near(staff)).is_some()
    };
    // The triplets of one staff can show those of the next one.
    for _ in 0..2 {
        for k in 0..checks.len() {
            let own = &checks[k];
            let (i, m) = (own.staff, own.measure);
            let Some(n) = length_of(own).filter(|_| system.staves.contains(&i) && own.fit == Fit::Partial) else {
                continue;
            };
            let e = plain(i, m, heads, rests);
            let groups: Vec<(Vec<usize>, u32)> = triplet_groups(&e)
                .into_iter()
                .filter(|(g, _)| g.len() == 3 && !e[g[0]].triplet)
                .collect();
            if groups.is_empty() {
                continue;
            }
            // Only voices that are complete tell the time.
            let mut times: Vec<(f32, u32)> = Vec::new();
            for o in checks.iter().filter(|o| o.measure == m && o.staff != i) {
                if system.staves.contains(&o.staff) && matches!(o.fit, Fit::Exact | Fit::Corrected | Fit::Partial) {
                    let other = plain(o.staff, m, heads, rests);
                    // How the notes are divided between two uneven voices is only a guess if triplets are missing.
                    let clear = o.fit != Fit::Partial || held(&other, n).is_some() || other.iter().any(|e| e.triplet);
                    if clear {
                        times.extend(onsets(&other, n, &staves[o.staff]));
                    }
                }
            }
            let s = staves[i].spacing_at(own.x0);
            let time = |x: f32| {
                let near = times.iter().filter(|t| (t.0 - x).abs() < NEAR * s);
                near.min_by(|a, b| (a.0 - x).abs().total_cmp(&(b.0 - x).abs()))
                    .map(|t| t.1)
            };
            let span = |g: &[usize]| {
                let stem = g.iter().find_map(|&i| e[i].stem);
                let last = *g.last()?;
                let next = e[last + 1..].iter().find(|o| o.stem == stem);
                next.map_or(Some(n), |o| time(o.x))?.checked_sub(time(e[g[0]].x)?)
            };
            let spans: Vec<Option<u32>> = groups.iter().map(|(g, _)| span(g)).collect();
            let shown = |k: usize| spans[k] == Some(2 * groups[k].1);
            let Some(first) = (0..groups.len()).find(|&k| shown(k)) else {
                continue;
            };
            // Equal groups whose length is not known are triplets as well.
            let alike = |k: usize| spans[k].is_none() && groups[k].1 == groups[first].1;
            let chosen = (0..groups.len()).filter(|&k| shown(k) || alike(k));
            let chosen: Vec<(usize, u32)> = chosen
                .flat_map(|k| groups[k].0.iter().map(move |&i| (i, k)))
                .map(|(i, k)| (i, groups[k].1))
                .collect();
            let changed = with_triplets(&e, &chosen);
            if !explained(&changed, n, &staves[i]) {
                continue;
            }
            mark_triplets(&e, &chosen, heads, rests);
            if fits(&changed, n) {
                checks[k].fit = Fit::Corrected;
            }
        }
    }
}

/// The same if one other note value is wrong as well, or if all whole notes are half notes with broken stems.
fn corrected_triplets(
    events: &[Event],
    length: u32,
    contradictions: impl Fn(&[Event]) -> usize,
    strict: bool,
    heads: &mut [NoteHead],
    rests: &mut [Rest],
) -> bool {
    const MAX_COST: u32 = 2;
    let half = |e: &Event| e.alternatives.iter().position(|a| a.duration == WHOLE / 2);
    let whole = |e: &Event| !e.heads.is_empty() && e.duration == WHOLE;
    let wholes = events.iter().enumerate().filter(|(_, e)| whole(e));
    let halves: Vec<(usize, usize)> = wholes.filter_map(|(i, e)| Some((i, half(e)?))).collect();
    let single = events.iter().enumerate().flat_map(|(i, e)| {
        let likely = e.alternatives.iter().enumerate().filter(|(_, a)| a.cost <= MAX_COST);
        likely.map(move |(k, _)| vec![(i, k)])
    });
    let mut choices: Vec<Vec<(usize, usize)>> = single.collect();
    if halves.len() > 1 {
        choices.push(halves);
    }
    let changed = |choice: &[(usize, usize)]| {
        let mut out = events.to_vec();
        for &(e, k) in choice {
            out[e].duration = events[e].alternatives[k].duration;
        }
        out
    };
    // The corrected note must not complete three notes to a triplet: too many measures would add up by chance.
    let invented = |events: &[Event], c: &[(usize, usize)]| {
        let groups = triplet_groups(events);
        let small = |e: usize| {
            groups
                .iter()
                .any(|(g, _)| g.len() < 5 && events[e].bracket == 0 && g.contains(&e))
        };
        c.iter().any(|&(e, _)| small(e))
    };
    let works = choices.iter().filter_map(|c| {
        let events = changed(c);
        let t = choose_triplets(&events, length)?;
        let made = |&&(e, _): &&(usize, usize)| t.iter().any(|&(i, _)| i == e);
        let made: Vec<(usize, usize)> = c.iter().filter(made).copied().collect();
        (!invented(&events, &made)).then(|| (c, contradictions(&with_triplets(&events, &t))))
    });
    let works: Vec<(&Vec<(usize, usize)>, usize)> = works.collect();
    let agreeing: Vec<_> = works.iter().filter(|w| w.1 == 0).collect();
    let choice = match (agreeing.as_slice(), works.as_slice()) {
        ([(choice, _)], _) => *choice,
        ([], [(choice, _)]) if !strict => *choice,
        _ => return false,
    };
    for &(e, k) in choice {
        if let Some(other) = events[e].alternatives[k].note {
            events[e].heads.iter().for_each(|&h| set_value(&mut heads[h], other));
        }
    }
    triplets(&changed(choice), length, heads, rests)
}

/// Two voices of the same length that both end early.
fn both_short(events: &[Event], length: u32) -> bool {
    let durations = |stem: Option<StemDirection>| -> Vec<u32> {
        let mut own: Vec<u32> = events.iter().filter(|e| e.stem == stem).map(|e| e.duration).collect();
        own.sort_unstable();
        own
    };
    let (up, down) = (durations(Some(StemDirection::Up)), durations(Some(StemDirection::Down)));
    let rests = durations(None);
    let (up, down): (u32, u32) = (up.iter().sum(), down.iter().sum());
    let paired = rests.len() % 2 == 0 && rests.chunks(2).all(|p| p[0] == p[1]);
    up > 0 && up == down && paired && up + rests.iter().sum::<u32>() / 2 < length
}

/// Does the only voice of a staff go on in `other`, or come from there? There, the notes of one direction last exactly as
/// long as what is missing, and everything else fills the measure without them.
fn goes_on(own: &[Event], other: &[Event], length: u32) -> bool {
    let sum: u32 = own.iter().map(|e| e.duration).sum();
    let (Some(first), Some(last)) = (own.first(), own.last()) else {
        return false;
    };
    let is_single = own.iter().all(|e| !e.together && !e.full_rest && !e.cue);
    is_single
        && [StemDirection::Up, StemDirection::Down].into_iter().any(|stem| {
            let (hand, rest): (Vec<Event>, Vec<Event>) = other.iter().cloned().partition(|e| e.stem == Some(stem));
            let beside = hand.iter().all(|e| e.x > last.x) || hand.iter().all(|e| e.x < first.x);
            beside && sum + hand.iter().map(|e| e.duration).sum::<u32>() == length && fits(&rest, length)
        })
}

/// Shortens doubtful values so that one voice fills the measure, while the other one pauses without rests. Only a voice that is
/// too long has to be wrong: one that is too short can pause as well.
fn correct_main_voice(
    events: &[Event],
    length: u32,
    contradictions: impl Fn(&[Event]) -> usize,
    heads: &mut [NoteHead],
    rests: &mut [Rest],
) -> bool {
    let mut shorter = events.to_vec();
    for e in &mut shorter {
        let duration = e.duration;
        e.alternatives.retain(|a| a.duration < duration);
    }
    let complete = |e: &[Event]| second_voice_pauses(e, length);
    // Nothing tells when the notes of the voice with pauses begin.
    let main = |e: &[Event]| {
        let voices = [StemDirection::Up, StemDirection::Down].into_iter().map(|other| {
            let own = e.iter().filter(|e| e.stem != Some(other));
            own.cloned().collect::<Vec<_>>()
        });
        let mut full = voices.filter(|v| v.iter().map(|e| e.duration).sum::<u32>() == length);
        full.next().unwrap_or_else(|| e.to_vec())
    };
    correct_until(complete, |e| contradictions(&main(e)), true, &shorter, heads, rests)
}

/// Does one voice fill the measure while the other one has fewer notes? Its rests are often not printed.
fn second_voice_pauses(events: &[Event], length: u32) -> bool {
    // Small notes that fill the measure are a voice of their own.
    let (cue, normal): (Vec<Event>, Vec<Event>) = events.iter().cloned().partition(|e| e.cue);
    if !normal.is_empty() && cue.iter().map(|e| e.duration).sum::<u32>() == length {
        return fill(&normal, length) || main_voice_fills(&normal, length);
    }
    main_voice_fills(events, length) || small_voice(events, length)
}

/// Do small notes and the notes of one direction fill the measure, each on their own? Then the other normal notes are a third
/// voice with pauses, and no value has to change.
fn pauses_below_small(events: &[Event], length: u32) -> bool {
    let (cue, normal): (Vec<Event>, Vec<Event>) = events.iter().cloned().partition(|e| e.cue);
    cue.iter().map(|e| e.duration).sum::<u32>() == length && main_voice_fills(&normal, length)
}

/// Do small notes join two other voices in the middle of the measure and go on until its end?
fn small_voice(events: &[Event], length: u32) -> bool {
    let (cue, normal): (Vec<Event>, Vec<Event>) = events.iter().cloned().partition(|e| e.cue);
    let rests = normal.iter().any(|e| e.stem.is_none());
    let voices = [StemDirection::Up, StemDirection::Down].map(|d| normal.iter().filter(move |e| e.stem == Some(d)));
    let sum = |voice: usize| voices[voice].clone().map(|e| e.duration).sum::<u32>();
    let Some(main) = (0..2).find(|&v| sum(v) == length && (1..=length).contains(&sum(1 - v))) else {
        return false;
    };
    let Some(first) = cue.first().filter(|_| !rests) else {
        return false;
    };
    // They begin together with the nearest note of the main voice.
    let nearest = voices[main]
        .clone()
        .min_by(|a, b| (a.x - first.x).abs().total_cmp(&(b.x - first.x).abs()));
    let before = voices[main].clone().filter(|e| nearest.is_some_and(|n| e.x < n.x));
    let begin: u32 = before.map(|e| e.duration).sum();
    begin > 0 && begin + cue.iter().map(|e| e.duration).sum::<u32>() == length
}

/// Do the notes of one direction fill the measure, while the others only take part of it?
fn main_voice_fills(events: &[Event], length: u32) -> bool {
    let sum = |d: StemDirection| -> u32 { events.iter().filter(|e| e.stem == Some(d)).map(|e| e.duration).sum() };
    let (up, down) = (sum(StemDirection::Up), sum(StemDirection::Down));
    // The rests belong to one of the voices, all of them to the same one.
    let rests: u32 = events.iter().filter(|e| e.stem.is_none()).map(|e| e.duration).sum();
    let pauses = |main: u32, other: u32| main + rests == length && (1..length).contains(&other);
    pauses(up, down) || pauses(down, up)
}

/// A note without a stem that lasts the whole measure is a voice of its own next to two others.
fn lasting(events: &[Event], length: u32) -> Option<usize> {
    let both = [StemDirection::Up, StemDirection::Down];
    if fill(events, length) {
        return None;
    }
    let opposite = both.iter().all(|&d| events.iter().any(|e| e.stem == Some(d)));
    (0..events.len()).find(|&i| {
        let whole = events[i].stem.is_none() && events[i].rest.is_none() && events[i].duration == length;
        let others = || {
            events
                .iter()
                .enumerate()
                .filter(|(k, _)| *k != i)
                .map(|(_, e)| e.clone())
        };
        // It begins together with the first note of each of them.
        let first = |d: StemDirection| events[..i].iter().filter(|e| e.stem == Some(d)).count() <= 1;
        let begins = events[..i].iter().all(|e| e.stem.is_some());
        let fills = |others: Vec<Event>| match opposite {
            true => both.iter().all(|&d| first(d)) && fill(&others, length),
            false => i <= 2 && parallel(&others, length).is_some(),
        };
        whole && begins && fills(others().collect())
    })
}

fn fill(events: &[Event], length: u32) -> bool {
    matches!(events, [only] if only.full_rest) || !splits(events, length).is_empty()
}

/// All ways to divide the events into voices that fill the measure: `true` for each event of the second voice.
fn splits(events: &[Event], length: u32) -> Vec<Vec<bool>> {
    const MAX_FREE: usize = 8;
    // A whole rest next to other notes is that of the second voice, for the full measure.
    let rests = events.iter().filter(|e| e.full_rest).count();
    let others: u32 = events.iter().filter(|e| !e.full_rest).map(|e| e.duration).sum();
    if rests == 1 && events.len() > 1 && others == length {
        return vec![events.iter().map(|e| e.full_rest).collect()];
    }
    // Without the cue notes, the notes they stand above can be a single voice.
    let both = [StemDirection::Up, StemDirection::Down].map(|d| events.iter().any(|e| e.stem == Some(d))) == [true; 2];
    let together = both && events.iter().any(|e| e.together);
    if !together && events.iter().map(|e| e.duration).sum::<u32>() == length {
        return vec![vec![false; events.len()]];
    }
    let sum = |d: StemDirection| -> u32 { events.iter().filter(|e| e.stem == Some(d)).map(|e| e.duration).sum() };
    let (up, down) = (sum(StemDirection::Up), sum(StemDirection::Down));
    let free: Vec<usize> = (0..events.len()).filter(|&i| events[i].stem.is_none()).collect();
    if up > length || down > length || free.len() > MAX_FREE {
        return parallel(events, length).into_iter().collect();
    }
    let total: u32 = free.iter().map(|&i| events[i].duration).sum();
    (0..1u32 << free.len())
        .filter_map(|set| {
            let mut second: Vec<bool> = events.iter().map(|e| e.stem == Some(StemDirection::Down)).collect();
            for (k, &i) in free.iter().enumerate() {
                second[i] = set >> k & 1 == 1;
            }
            let part: u32 = free.iter().filter(|&&i| second[i]).map(|&i| events[i].duration).sum();
            (up + total - part == length && down + part == length).then_some(second)
        })
        .chain(shared_rests(events, length))
        .chain(last_rest_shared(events, length))
        .chain(brief_unison(events, length))
        .collect()
}

/// Two voices whose stems are on the same side, since a third one is below or above them: all notes of one voice have the
/// same value and begin together with one of the other voice.
fn parallel(events: &[Event], length: u32) -> Option<Vec<bool>> {
    /// Largest distance of notes at the same place, compared with the length of the measure
    const TOGETHER: f32 = 0.05;
    let (first, last) = (events.first()?, events.last()?);
    let stem = first.stem?;
    if events.iter().any(|e| e.stem != Some(stem) || e.cue || e.grace) {
        return None;
    }
    let far = TOGETHER * (last.x - first.x);
    let divided = |e: &Event| {
        let second = |o: &Event| o.duration == e.duration;
        let sum = |v: bool| -> u32 { events.iter().filter(|o| second(o) == v).map(|o| o.duration).sum() };
        let partner = |o: &Event| events.iter().any(|m| !second(m) && (m.x - o.x).abs() < far);
        !e.joined && sum(true) == length && sum(false) == length && events.iter().filter(|o| second(o)).all(partner)
    };
    // The longer notes are the accompaniment.
    let slow = events.iter().filter(|e| divided(e)).max_by_key(|e| e.duration)?;
    Some(events.iter().map(|e| e.duration == slow.duration).collect())
}

/// A single voice whose notes have a second stem in some places, where another voice joins in for a moment.
fn brief_unison(events: &[Event], length: u32) -> Option<Vec<bool>> {
    let voice = |d: StemDirection| events.iter().filter(move |e| e.stem != Some(d.opposite()));
    let of = |d: StemDirection| events.iter().filter(move |e| e.stem == Some(d));
    let doubled = |d: StemDirection| {
        let main = || voice(d.opposite());
        // Two stems at the same head
        let same = |m: &Event, e: &Event| e.unison.is_some_and(|h| m.heads.contains(&h));
        let twin = |e: &Event| {
            main().any(|m| m.stem.is_some() && (m.x - e.x).abs() < 0.5 && m.duration == e.duration && same(m, e))
        };
        of(d).count() > 0 && of(d).all(twin) && main().map(|e| e.duration).sum::<u32>() == length
    };
    let second = [StemDirection::Down, StemDirection::Up]
        .into_iter()
        .find(|&d| doubled(d))?;
    Some(events.iter().map(|e| e.stem == Some(second)).collect())
}

/// Two voices that both end with the same rest, printed once. Earlier rests belong to one of them.
fn last_rest_shared(events: &[Event], length: u32) -> Option<Vec<bool>> {
    let (last, others) = events.split_last()?;
    let has = |d: StemDirection| others.iter().any(|e| e.stem == Some(d));
    if last.rest.is_none() || last.full_rest || !has(StemDirection::Up) || !has(StemDirection::Down) {
        return None;
    }
    let free = others.iter().filter(|e| e.stem.is_none()).count();
    let left = length.checked_sub(last.duration)?;
    let sum = |d: StemDirection| -> u32 { others.iter().filter(|e| e.stem == Some(d)).map(|e| e.duration).sum() };
    if !(1..=3).contains(&free) || sum(StemDirection::Down) != left {
        return None;
    }
    // Only the upper voice is allowed to have rests of its own.
    let rests: u32 = others.iter().filter(|e| e.stem.is_none()).map(|e| e.duration).sum();
    (sum(StemDirection::Up) + rests == left)
        .then(|| events.iter().map(|e| e.stem == Some(StemDirection::Down)).collect())
}

/// Two voices for which the same rests count.
fn shared_rests(events: &[Event], length: u32) -> Option<Vec<bool>> {
    let sum =
        |stem: Option<StemDirection>| -> u32 { events.iter().filter(|e| e.stem == stem).map(|e| e.duration).sum() };
    let shared = sum(None);
    let rests = events.iter().filter(|e| e.stem.is_none()).all(|e| e.rest.is_some());
    let voice = |d: StemDirection| sum(Some(d)) > 0 && sum(Some(d)) + shared == length;
    let both = shared > 0 && rests && voice(StemDirection::Up) && voice(StemDirection::Down);
    both.then(|| events.iter().map(|e| e.stem == Some(StemDirection::Down)).collect())
}

/// Do two events start at the same time?
/// Place and onset of all events, if the voices are complete.
fn onsets(events: &[Event], length: u32, staff: &Staff) -> Vec<(f32, u32)> {
    let mut out = Vec::new();
    for voice in voices(events, length, staff) {
        let own = || voice.iter().map(|&i| &events[i]).filter(|e| !e.full_rest);
        if own().map(|e| e.duration).sum::<u32>() == length {
            let mut time = 0;
            out.extend(own().map(|e| {
                time += e.duration;
                (e.x, time - e.duration)
            }));
        }
    }
    out
}

/// Is something later in time further to the left, or something at the same time far away?
fn disagree(a: &[(f32, u32)], b: &[(f32, u32)], spacing: f32) -> bool {
    /// Voices and seconds are printed next to each other.
    const NEAR: f32 = 0.7;
    const FAR: f32 = 2.6;
    let wrong = |a: &(f32, u32), b: &(f32, u32)| match a.1.cmp(&b.1) {
        Ordering::Less => a.0 > b.0 + NEAR * spacing,
        Ordering::Equal => (a.0 - b.0).abs() > FAR * spacing,
        Ordering::Greater => b.0 > a.0 + NEAR * spacing,
    };
    a.iter().any(|a| b.iter().any(|b| wrong(a, b)))
}

fn near(staff: &Staff) -> impl Fn(&Event, &Event) -> bool + Copy + '_ {
    |a, b| (a.x - b.x).abs() < 0.7 * staff.spacing_at(a.x)
}

/// Division into a voice that fills the measure and one with fewer notes, if some notes start together but do not
/// belong to the same chord. Stems count little here: they can touch notes of the other voice.
fn uneven_split(events: &[Event], length: u32, near: impl Fn(&Event, &Event) -> bool) -> Option<Vec<bool>> {
    const MAX_EVENTS: usize = 12;
    let n = events.len();
    let together = |i: usize, j: usize| near(&events[i], &events[j]);
    let pairs: Vec<(usize, usize)> = (0..n).flat_map(|i| (i + 1..n).map(move |j| (i, j))).collect();
    let pairs: Vec<(usize, usize)> = pairs.into_iter().filter(|&(i, j)| together(i, j)).collect();
    if pairs.is_empty() || n > MAX_EVENTS {
        return None;
    }
    let second = |set: u32, i: usize| set >> i & 1 == 1;
    let sum = |set: u32, voice: bool| -> u32 {
        let own = (0..n).filter(|&i| second(set, i) == voice);
        own.map(|i| events[i].duration).sum()
    };
    let divided = |&set: &u32| pairs.iter().all(|&(i, j)| second(set, i) != second(set, j));
    // The measure begins with the voice that fills it.
    let first = |set: u32| (0..n).find(|&i| !second(set, i));
    let begins = |set: u32| first(set).is_some_and(|k| (0..k).all(|i| together(i, k)));
    let fits = |&set: &u32| begins(set) && sum(set, false) == length && sum(set, true) < length;
    // Stems of the same direction and notes of the same size belong together.
    let mixed = |set: &u32| {
        let unlike = |a: &Event, b: &Event| (a.stem != b.stem) as usize + 2 * (a.cue != b.cue) as usize;
        let voices = (0..n).flat_map(|i| (i + 1..n).map(move |j| (i, j)));
        let same = voices.filter(|&(i, j)| second(*set, i) == second(*set, j));
        same.map(|(i, j)| unlike(&events[i], &events[j])).sum::<usize>()
    };
    // So do notes with a common beam.
    let torn = |set: &u32| {
        let next = |i: usize| (i + 1..n).find(|&j| events[j].stem == events[i].stem);
        let joined = (0..n).filter(|&i| events[i].joined);
        joined
            .filter(|&i| next(i).is_some_and(|j| second(*set, i) != second(*set, j)))
            .count()
    };
    let all = (0..1u32 << n).filter(divided).filter(fits);
    let best = all.min_by_key(|set| (torn(set), mixed(set)))?;
    Some((0..n).map(|i| second(best, i)).collect())
}

/// Notes with a common beam belong to the same voice.
fn keeps_beams(events: &[Event], second: &[bool]) -> bool {
    let next = |i: usize| (i + 1..events.len()).find(|&j| events[j].stem == events[i].stem);
    let mut starts = (0..events.len()).filter(|&i| events[i].joined);
    starts.all(|i| next(i).is_none_or(|j| second[i] == second[j]))
}

/// Triplets in a measure where another voice joins in for single notes, see [`brief_voice`].
fn brief_triplets(events: &[Event], length: u32, staff: &Staff) -> Option<Vec<(usize, u32)>> {
    choose_triplets_by(events, |e| brief_voice(e, length, staff).is_some(), None)
}

/// The same if the measure adds up without triplets, but only with notes under one beam in two voices.
fn triplets_under_a_beam(events: &[Event], length: u32, staff: &Staff) -> Option<Vec<(usize, u32)>> {
    let split = uneven_split(events, length, near(staff))?;
    brief_triplets(events, length, staff).filter(|_| !keeps_beams(events, &split))
}

/// Division of a measure that is a single voice, except that another one joins in for single notes: each of them stands
/// at the same place as a note of the main voice and has the opposite stem.
fn brief_voice(events: &[Event], length: u32, staff: &Staff) -> Option<Vec<bool>> {
    const MAX_PAIRS: usize = 6;
    // The heads of a second are next to each other, so that the stems meet.
    const BESIDE: f32 = 1.4;
    let near = near(staff);
    let pair = |i: &usize| {
        let (a, b) = (&events[*i], &events[i + 1]);
        let second = a.stem == Some(StemDirection::Up) && b.x - a.x < BESIDE * staff.spacing_at(a.x);
        a.stem.is_some() && b.stem == a.stem.map(StemDirection::opposite) && (second || near(a, b))
    };
    let pairs: Vec<usize> = (0..events.len().saturating_sub(1)).filter(pair).collect();
    if pairs.is_empty() || pairs.len() > MAX_PAIRS || pairs.windows(2).any(|p| p[1] == p[0] + 1) {
        return None;
    }
    let divide = |set: u32| {
        let mut second = vec![false; events.len()];
        for (k, &i) in pairs.iter().enumerate() {
            second[i + (set >> k & 1) as usize] = true;
        }
        second
    };
    let main = |second: &Vec<bool>| {
        let own = events.iter().zip(second).filter(|(_, s)| !**s);
        own.map(|(e, _)| e.duration).sum::<u32>() == length
    };
    // Each voice has its stems on the same side, the first one rather at the top.
    let mixed = |second: &Vec<bool>| {
        let of = |voice: bool, d: StemDirection| {
            let own = events.iter().zip(second).filter(|(_, s)| **s == voice);
            own.filter(|(e, _)| e.stem == Some(d)).count()
        };
        let [first, other] = [false, true].map(|v| (of(v, StemDirection::Up), of(v, StemDirection::Down)));
        (other.0.min(other.1), first.0.min(first.1), other.0)
    };
    (0..1u32 << pairs.len())
        .map(divide)
        .filter(main)
        .filter(|second| keeps_beams(events, second))
        .min_by_key(mixed)
}

/// Grace notes belong to the voice of the note after them.
fn voices_with_graces(events: &[Event], length: u32, staff: &Staff) -> Vec<Vec<usize>> {
    let index: Vec<usize> = (0..events.len()).filter(|&i| !events[i].grace).collect();
    let others: Vec<Event> = index.iter().map(|&i| events[i].clone()).collect();
    let mut out = voices(&others, length, staff);
    out.iter_mut().flatten().for_each(|i| *i = index[*i]);
    if out.is_empty() {
        out.push(Vec::new());
    }
    // The main note is the first one to the right in any voice. Of those at the same time, it is not the cue note.
    for i in (0..events.len()).filter(|&i| events[i].grace) {
        let next = |v: &Vec<usize>| v.iter().copied().filter(|&e| e > i && !events[e].grace).min();
        // Those that end a trill belong to the note before them.
        let last = |v: &Vec<usize>| v.iter().copied().filter(|&e| e < i).max().unwrap_or(0);
        let first = out.iter().filter_map(next).min();
        let own = |e: usize| !events[e].cue && first.is_some_and(|f| near(staff)(&events[f], &events[e]));
        let place =
            (0..out.len()).min_by_key(|&v| next(&out[v]).map_or((true, usize::MAX - last(&out[v])), |e| (!own(e), e)));
        let voice = &mut out[place.unwrap_or(0)];
        let at = voice.iter().position(|&e| e > i).unwrap_or(voice.len());
        voice.insert(at, i);
    }
    out
}

/// Divides a voice that is longer than the measure and has two notes at the same place, which only different voices can,
/// or a rest for the whole measure.
fn overfull(events: &[Event], voice: &[usize], length: u32, staff: &Staff) -> Option<[Vec<usize>; 2]> {
    const MAX_EVENTS: usize = 12;
    let n = voice.len();
    let near = near(staff);
    let sum = |v: &[usize]| v.iter().map(|&i| events[i].duration).sum::<u32>();
    let pairs = (0..n).flat_map(|i| (i + 1..n).map(move |j| (i, j)));
    let together = |&(i, j): &(usize, usize)| near(&events[voice[i]], &events[voice[j]]);
    let pairs: Vec<(usize, usize)> = pairs.filter(together).collect();
    let pauses = |k: &usize| events[voice[*k]].full_rest;
    let rests = (0..n).filter(pauses).count();
    if sum(voice) <= length || pairs.is_empty() && rests != 1 || n < 2 {
        return None;
    }
    let divide = |second: &dyn Fn(usize) -> bool| {
        let of = |v: bool| (0..n).filter(|&k| second(k) == v).map(|k| voice[k]).collect::<Vec<_>>();
        [of(false), of(true)]
    };
    if rests == 1 {
        return Some(divide(&|k| pauses(&k)));
    }
    let short = |v: &[Vec<usize>; 2]| v.iter().all(|v| !v.is_empty() && sum(v) <= length);
    let by_size = divide(&|k| events[voice[k]].cue);
    if short(&by_size) || n > MAX_EVENTS {
        return Some(by_size).filter(|v| v.iter().all(|v| !v.is_empty()));
    }
    // Stems of the same direction belong together.
    let mixed = |v: &[Vec<usize>; 2]| {
        let count = |v: &Vec<usize>, d: StemDirection| v.iter().filter(|&&i| events[i].stem == Some(d)).count();
        let less = |v| count(v, StemDirection::Up).min(count(v, StemDirection::Down));
        v.iter().map(less).sum::<usize>()
    };
    let apart = |set: &u32| pairs.iter().all(|&(i, j)| set >> i & 1 != set >> j & 1);
    let sets = (1..1u32 << n).filter(apart).map(|set| divide(&|k| set >> k & 1 == 1));
    sets.filter(short).min_by_key(mixed)
}

/// Divides the events of a measure into voices, as indices from left to right.
pub(crate) fn voices(events: &[Event], length: u32, staff: &Staff) -> Vec<Vec<usize>> {
    const MAX_VOICES: usize = 4;
    let mut out = usual_voices(events, length, staff);
    let mut k = 0;
    while k < out.len() {
        let divided = overfull(events, &out[k], length, staff).filter(|_| out.len() < MAX_VOICES);
        match divided {
            Some([first, second]) => {
                out[k] = first;
                out.push(second);
            }
            None => k += 1,
        }
    }
    out
}

/// A single voice, two voices or two with a third one that can be told from them
fn usual_voices(events: &[Event], length: u32, staff: &Staff) -> Vec<Vec<usize>> {
    if events.iter().any(|e| e.grace) {
        return voices_with_graces(events, length, staff);
    }
    let third = lasting(events, length).or_else(|| held(events, length).filter(|_| !fits(events, length)));
    if let Some(third) = third {
        let mut others = events.to_vec();
        others.remove(third);
        let index = |i: usize| i + (i >= third) as usize;
        let mut out = voices(&others, length, staff);
        out.iter_mut().flatten().for_each(|i| *i = index(*i));
        out.push(vec![third]);
        return out;
    }
    let small =
        || !main_voice_fills(events, length) && small_voice(events, length) || pauses_below_small(events, length);
    if !fits(events, length) && small() {
        let of = |cue: bool| -> Vec<usize> { (0..events.len()).filter(|&i| events[i].cue == cue).collect() };
        let normal = of(false);
        let others: Vec<Event> = normal.iter().map(|&i| events[i].clone()).collect();
        let mut out = voices(&others, length, staff);
        out.iter_mut().flatten().for_each(|i| *i = normal[*i]);
        out.push(of(true));
        return out;
    }
    let near = near(staff);
    // Notes that start later have to be further to the right.
    let contradictions = |second: &Vec<bool>| {
        let onsets = |voice: bool| {
            let mut t = 0;
            let own = events
                .iter()
                .zip(second)
                .filter(move |(_, s)| **s == voice)
                .map(|(e, _)| e);
            own.map(move |e| {
                t += e.duration;
                (e, t - e.duration)
            })
            .collect::<Vec<_>>()
        };
        let (first, second) = (onsets(false), onsets(true));
        let wrong = |(a, t): &(&Event, u32), (b, u): &(&Event, u32)| match t.cmp(u) {
            Ordering::Less => a.x > b.x && !near(a, b),
            Ordering::Equal => !near(a, b),
            Ordering::Greater => a.x < b.x && !near(a, b),
        };
        first
            .iter()
            .flat_map(|a| second.iter().map(move |b| (a, b)))
            .filter(|(a, b)| wrong(a, b))
            .count()
    };
    let by_stem = || {
        events
            .iter()
            .map(|e| e.stem == Some(StemDirection::Down))
            .collect::<Vec<bool>>()
    };
    let second = splits(events, length)
        .into_iter()
        .min_by_key(contradictions)
        .unwrap_or_else(|| {
            let has = |d: StemDirection| events.iter().any(|e| e.stem == Some(d));
            let opposite = |a: &Event, b: &Event| a.stem.is_some() && b.stem.is_some() && a.stem != b.stem;
            let together = events.windows(2).any(|w| opposite(&w[0], &w[1]) && near(&w[0], &w[1]));
            let cue: Vec<bool> = events.iter().map(|e| e.cue).collect();
            if let Some(second) = small_with_rests(events, length) {
                second
            } else if let Some(second) = uneven_split(events, length, near) {
                second
            } else if let Some(second) = brief_voice(events, length, staff) {
                second
            } else if has(StemDirection::Up)
                && has(StemDirection::Down)
                && (together || second_voice_pauses(events, length))
            {
                by_stem()
            } else if cue.contains(&true) && cue.contains(&false) {
                cue
            } else {
                vec![false; events.len()]
            }
        });
    let voice = |v: bool| -> Vec<usize> { (0..events.len()).filter(|&i| second[i] == v).collect() };
    [voice(false), voice(true)]
        .into_iter()
        .filter(|v| !v.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corrections::{StaffFrame, straight};
    use crate::drawing::Drawing;
    use crate::glyphs;
    use crate::heads::{Known, detect_heads};
    use crate::rests::detect_rests;

    fn event(stem: Option<StemDirection>, value: u32, dots: u32) -> Event {
        Event {
            x: 0.0,
            stem,
            duration: duration(value, dots),
            full_rest: false,
            cue: false,
            grace: false,
            joined: false,
            unison: None,
            together: false,
            triplet: false,
            bracket: 0,
            rest: None,
            heads: Vec::new(),
            alternatives: Vec::new(),
        }
    }

    #[test]
    fn grace_note_belongs_to_the_main_note_and_not_to_a_cue_note() {
        let (up, down) = (Some(StemDirection::Up), Some(StemDirection::Down));
        // The cue note stands a little further to the left than the main note.
        let own = |cue: bool| {
            let all = [
                (0.0, down, 4, 0),
                (0.1, up, 4, 0),
                (6.0, up, 8, 0),
                (8.0, down, 4, 0),
                (8.1, up, 4, 0),
            ];
            let (mut events, staff) = placed(&all);
            events[2].grace = true;
            for i in [0, 3] {
                events[i].cue = cue;
            }
            let voices = voices(&events, 2 * duration(4, 0), &staff);
            assert_eq!(voices.len(), 2);
            voices.into_iter().find(|v| v.contains(&2)).unwrap()
        };
        assert_eq!(own(true), [1, 2, 4]);
        assert_eq!(own(false), [0, 2, 3]);
    }

    #[test]
    fn grace_notes_after_a_trill_belong_to_the_note_before_them() {
        let (up, down) = (Some(StemDirection::Up), Some(StemDirection::Down));
        let all = [(0.0, down, 2, 0), (0.1, up, 4, 0), (4.0, up, 4, 0), (6.5, up, 16, 0)];
        let own = |all: &[(f32, Option<StemDirection>, u32, u32)], grace: usize| {
            let (mut events, staff) = placed(all);
            events[grace].grace = true;
            let voices = voices(&events, 2 * duration(4, 0), &staff);
            voices.into_iter().find(|v| v.contains(&grace)).unwrap()
        };
        assert_eq!(own(&all, 3), [1, 2, 3]);
        let other = all.map(|(x, stem, value, dots)| (x, if stem == up { down } else { up }, value, dots));
        assert_eq!(own(&other, 3), [1, 2, 3]);
    }

    /// Events at places counted in staff spacings
    fn placed(events: &[(f32, Option<StemDirection>, u32, u32)]) -> (Vec<Event>, Staff) {
        let frame = StaffFrame {
            left: (0.0, 100.0, 180.0),
            right: (2000.0, 100.0, 180.0),
            single: None,
        };
        let place = |&(x, stem, value, dots): &(f32, Option<StemDirection>, u32, u32)| Event {
            x: 20.0 * x,
            ..event(stem, value, dots)
        };
        (events.iter().map(place).collect(), straight(&frame))
    }

    #[test]
    fn heads_of_another_size_on_common_stems() {
        let mut page = Drawing::staff();
        for x in [400.0, 700.0, 1000.0] {
            page.head(x, 1, 1.0);
            page.head(x, -3, 1.0);
            page.stem(x, -3, 1.0, page.y(9));
        }
        let views = page.views();
        let heads = detect_heads(&views, &Known::default());
        let count = |sizes: [f32; 6]| {
            let mut own = heads.clone();
            own.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.step.cmp(&b.step)));
            own.iter_mut().zip(sizes).for_each(|(h, size)| h.size = size);
            events(&views[0].staff, 0, 0, &own, &[]).len()
        };
        let small = 0.75;
        assert_eq!(count([1.0; 6]), 3);
        assert_eq!(count([1.0, 1.0, small, 1.0, 1.0, 1.0]), 3);
        assert_eq!(count([small, small, small, 1.0, small, small]), 3);
        assert_eq!(count([1.0, small, 1.0, small, 1.0, 1.0]), 3);
        // A voice in small notes has stems of its own.
        assert_eq!(count([1.0, small, 1.0, small, small, small]), 5);
    }

    #[test]
    fn two_voices_have_their_stems_on_the_same_side() {
        let up = Some(StemDirection::Up);
        let mut notes = vec![
            (0.0, up, 4, 0),
            (0.0, up, 2, 0),
            (0.1, None, 1, 0),
            (3.0, up, 8, 0),
            (5.0, up, 8, 0),
        ];
        notes.extend([(8.0, up, 4, 0), (8.0, up, 2, 0), (11.0, up, 8, 0), (13.0, up, 8, 0)]);
        let (events, staff) = placed(&notes);
        assert!(fits(&events, WHOLE));
        assert_eq!(
            voices(&events, WHOLE, &staff),
            [vec![0, 3, 4, 5, 7, 8], vec![1, 6], vec![2]]
        );
        // The second half note begins between two others.
        notes[6].0 = 9.5;
        notes.swap(6, 7);
        assert!(!fits(&placed(&notes).0, WHOLE));
    }

    #[test]
    fn another_voice_joins_in_for_single_notes() {
        let (up, down) = (Some(StemDirection::Up), Some(StemDirection::Down));
        let mut notes: Vec<(f32, Option<StemDirection>, u32, u32)> =
            (0..8).map(|i| (3.0 * i as f32, up, 16, 0)).collect();
        // A second, whose lower note is to the right, and a chord with two stems
        notes.extend([(24.0, up, 4, 0), (25.2, down, 8, 1), (30.0, down, 16, 0)]);
        notes.extend([(33.0, down, 4, 0), (33.1, up, 8, 0), (36.0, up, 8, 0)]);
        let (events, staff) = placed(&notes);
        let second = brief_voice(&events, WHOLE, &staff).unwrap();
        let second: Vec<usize> = (0..second.len()).filter(|&i| second[i]).collect();
        assert_eq!(second, [8, 11]);
        assert!(brief_voice(&events, 5 * WHOLE / 4, &staff).is_none());
        // Either note of the pair would do: the first voice has its stems up.
        let (events, staff) = placed(&[(0.0, up, 4, 0), (5.0, up, 4, 0), (10.0, up, 4, 0), (10.1, down, 4, 0)]);
        assert_eq!(
            brief_voice(&events, 3 * WHOLE / 4, &staff).unwrap(),
            [false, false, false, true]
        );
        // A dotted eighth note and its beamed neighbor do not divide.
        let (mut events, staff) = placed(&[(0.0, up, 8, 1), (0.1, down, 4, 0), (5.0, up, 16, 0)]);
        let longer = duration(4, 0) + duration(16, 0);
        assert!(brief_voice(&events, longer, &staff).is_some());
        events[0].joined = true;
        assert!(brief_voice(&events, longer, &staff).is_none());
        assert!(brief_voice(&events, WHOLE / 4, &staff).is_some());
        // Notes one after the other are no second voice.
        notes[9].0 = 27.0;
        let (events, staff) = placed(&notes);
        assert!(brief_voice(&events, WHOLE, &staff).is_none());
    }

    #[test]
    fn dots_prolong() {
        assert_eq!([duration(4, 0), duration(4, 1), duration(4, 2)], [192, 288, 336]);
    }

    #[test]
    fn small_notes_join_two_voices() {
        let at = |x: f32, cue: bool, e: Event| Event { x, cue, ..e };
        let (up, down) = (Some(StemDirection::Up), Some(StemDirection::Down));
        let mut events = vec![
            at(0.0, false, event(up, 2, 0)),
            at(50.0, true, event(up, 4, 0)),
            at(51.0, false, event(down, 4, 0)),
            at(52.0, false, event(up, 2, 0)),
            at(80.0, false, event(down, 4, 0)),
            at(81.0, true, event(up, 4, 0)),
        ];
        assert!(second_voice_pauses(&events, WHOLE));
        events.pop();
        assert!(!second_voice_pauses(&events, WHOLE));
    }

    #[test]
    fn a_third_voice_pauses_below_small_notes() {
        use crate::drawing::Drawing;
        let (up, down) = (Some(StemDirection::Up), Some(StemDirection::Down));
        let small = |x: f32| Event {
            x,
            cue: true,
            ..event(up, 4, 0)
        };
        let at = |x: f32, e: Event| Event { x, ..e };
        let rest = Event {
            rest: Some(0),
            ..event(None, 4, 0)
        };
        let mut events = vec![
            small(100.0),
            at(103.0, event(up, 4, 0)),
            at(101.0, event(down, 4, 0)),
            small(200.0),
            at(203.0, event(up, 4, 0)),
            at(201.0, event(down, 4, 0)),
            small(300.0),
            at(301.0, event(down, 4, 0)),
            small(400.0),
            at(401.0, rest),
        ];
        assert!(pauses_below_small(&events, WHOLE) && !fits(&events, WHOLE));
        let staff = &Drawing::staff().views()[0].staff;
        assert_eq!(
            voices(&events, WHOLE, staff),
            [vec![2, 5, 7, 9], vec![1, 4], vec![0, 3, 6, 8]]
        );
        events.pop();
        assert!(!pauses_below_small(&events, WHOLE));
    }

    #[test]
    fn beamed_notes_stay_in_one_voice() {
        let (up, down) = (Some(StemDirection::Up), Some(StemDirection::Down));
        let mut notes = vec![
            (0.0, down, 8, 0),
            (50.0, down, 8, 0),
            (100.0, down, 8, 0),
            (150.0, down, 8, 0),
        ];
        // The upper voice joins in for a quarter.
        notes.extend([(200.0, up, 4, 0), (200.1, down, 8, 0), (250.0, down, 8, 0)]);
        notes.extend([(300.0, up, 8, 0), (350.0, up, 8, 0)]);
        let (mut events, staff) = placed(&notes);
        for i in [0, 1, 2, 5, 7] {
            events[i].joined = true;
        }
        assert_eq!(voices(&events, WHOLE, &staff), [vec![0, 1, 2, 3, 5, 6, 7, 8], vec![4]]);
    }

    #[test]
    fn full_voice_begins_with_the_measure() {
        let (up, down) = (Some(StemDirection::Up), Some(StemDirection::Down));
        // The notes from the second one on would fill the measure as well.
        let (events, staff) = placed(&[
            (5.0, up, 4, 0),
            (12.0, down, 4, 0),
            (20.0, up, 4, 0),
            (20.1, down, 2, 0),
            (30.0, up, 4, 0),
        ]);
        assert_eq!(voices(&events, WHOLE, &staff), [vec![0, 1, 3], vec![2, 4]]);
    }

    #[test]
    fn third_voice_with_the_same_stems() {
        let (up, down) = (Some(StemDirection::Up), Some(StemDirection::Down));
        let length = 3 * WHOLE / 4;
        let (events, staff) = placed(&[
            (5.0, down, 4, 0),
            (5.4, down, 4, 1),
            (15.0, down, 8, 0),
            (20.0, up, 4, 1),
            (20.3, down, 4, 1),
        ]);
        assert_eq!(voices(&events, length, &staff), [vec![3], vec![0, 2, 4], vec![1]]);
        // A whole rest never is a part of a longer voice.
        let (mut events, staff) = placed(&[(5.0, up, 4, 1), (12.0, None, 1, 0), (20.0, up, 4, 0)]);
        (events[1].full_rest, events[1].rest) = (true, Some(0));
        assert_eq!(voices(&events, length, &staff).len(), 2);
        // Without two notes at the same place, the length is wrong and not the voice.
        let (events, staff) = placed(&[(5.0, down, 2, 0), (15.0, down, 2, 0)]);
        assert_eq!(voices(&events, length, &staff).len(), 1);
    }

    #[test]
    fn small_notes_have_the_rests_to_themselves() {
        let up = Some(StemDirection::Up);
        let rest = |x: f32, value: u32| Event {
            x,
            rest: Some(0),
            heads: Vec::new(),
            ..event(None, value, 0)
        };
        let at = |x: f32, cue: bool, e: Event| Event { x, cue, ..e };
        let mut events = vec![
            at(0.0, true, event(up, 4, 0)),
            at(1.0, false, event(up, 2, 0)),
            rest(30.0, 4),
            rest(50.0, 2),
            at(51.0, false, event(up, 2, 0)),
        ];
        assert!(fits(&events, WHOLE));
        assert_eq!(
            small_with_rests(&events, WHOLE).unwrap(),
            [true, false, true, true, false]
        );
        events.remove(3);
        assert!(small_with_rests(&events, WHOLE).is_none());
    }

    #[test]
    fn doubtful_small_rests_need_small_notes() {
        let possible = |size: f32, cue: bool, value: u32| {
            let mut page = Drawing::staff();
            page.head(300.0, 1, 1.0);
            page.stem(300.0, 1, 1.0, page.y(8));
            let rest = (glyphs::REST_QUARTER.0, &glyphs::REST_QUARTER.1[..]);
            page.symbol(rest, 700.0, 0, 1.0);
            let views = page.views();
            let mut heads = detect_heads(&views, &Known::default());
            heads[0].size = size;
            let mut rests = detect_rests(&views, &[], false);
            (rests[0].doubtful, rests[0].cue, rests[0].value) = (true, cue, value);
            let events = events(&views[0].staff, 0, 0, &heads, &rests);
            let rest = events.iter().find(|e| e.rest.is_some()).unwrap();
            !rest.alternatives.is_empty()
        };
        assert!(!possible(1.0, true, 4));
        assert!(possible(0.75, true, 4));
        assert!(possible(1.0, false, 4));
        assert!(possible(1.0, true, 8));
    }

    #[test]
    fn a_small_rest_completes_the_small_notes() {
        let (up, down) = (Some(StemDirection::Up), Some(StemDirection::Down));
        let rest = |x: f32, value: u32, k: usize| Event {
            x,
            cue: true,
            rest: Some(k),
            duration: 0,
            heads: Vec::new(),
            alternatives: vec![Change {
                duration: duration(value, 0),
                cost: 1,
                note: None,
            }],
            ..event(None, value, 0)
        };
        let at = |x: f32, cue: bool, e: Event| Event { x, cue, ..e };
        let mut events = vec![
            at(0.0, true, event(up, 2, 1)),
            at(1.0, false, event(down, 1, 0)),
            rest(60.0, 8, 0),
            rest(80.0, 4, 1),
        ];
        assert_eq!(small_rest(&events, WHOLE), Some(1));
        // Two rests that would do, and small notes that are complete.
        events.push(rest(90.0, 4, 2));
        assert_eq!(small_rest(&events, WHOLE), None);
        events[0].duration = WHOLE;
        assert_eq!(small_rest(&events, WHOLE), None);
    }

    #[test]
    fn one_or_two_voices_fill_a_measure() {
        let (up, down) = (Some(StemDirection::Up), Some(StemDirection::Down));
        let single = [event(up, 2, 1), event(down, 8, 0), event(down, 8, 0)];
        assert!(fill(&single, WHOLE) && !fill(&single, 3 * WHOLE / 4));
        let double = [event(up, 2, 0), event(down, 1, 0), event(None, 2, 0)];
        assert!(fill(&double, WHOLE));
        assert!(!fill(&double[..2], WHOLE));
    }

    #[test]
    fn a_doubtful_value_completes_the_main_voice() {
        const LENGTH: u32 = 3 * WHOLE / 4;
        let mut page = Drawing::staff();
        page.head(300.0, 1, 1.0);
        page.stem(300.0, 1, 1.0, page.y(8));
        let head = detect_heads(&page.views(), &Known::default()).remove(0);
        // Six eighths, the first of which looks like a quarter, and two quarters of the other voice without rests
        let (up, down) = (Some(StemDirection::Up), Some(StemDirection::Down));
        let read = |upper: &[u32]| {
            let first = upper[0];
            let upper = upper.iter().enumerate().map(|(k, &value)| (k, up, value));
            let notes = upper.chain([(0, down, 4), (3, down, 4)]).enumerate();
            let mut events: Vec<Event> = notes
                .map(|(i, (k, stem, value))| Event {
                    x: k as f32,
                    heads: vec![i],
                    ..event(stem, value, 0)
                })
                .collect();
            let (value, dots, cost) = (8, 0, 1);
            events[0].alternatives = vec![Change::note(Alternative { value, dots, cost })];
            let mut heads = vec![head.clone(); events.len()];
            heads[0].value = first;
            // The other staves would only contradict the voice with pauses.
            let contradictions = |e: &[Event]| e.iter().filter(|e| e.stem == down).count();
            let found = correct_main_voice(&events, LENGTH, contradictions, &mut heads, &mut []);
            (found, heads[0].value)
        };
        assert_eq!(read(&[4, 8, 8, 8, 8, 8]), (true, 8));
        assert_eq!(read(&[4, 8, 8, 8, 8]), (false, 4));
        // A voice that is too short can pause.
        assert_eq!(read(&[16, 8, 8, 8, 8, 8]), (false, 16));
    }

    #[test]
    fn a_hand_goes_on_in_the_other_staff() {
        let (up, down) = (Some(StemDirection::Up), Some(StemDirection::Down));
        let at = |x: f32, e: Event| Event { x, ..e };
        // A half rest in both staves, then the notes of both hands in the upper one
        let upper = |x: f32, value: u32| {
            [
                at(10.0, event(None, 2, 0)),
                at(50.0, event(up, 2, 0)),
                at(x, event(down, value, 0)),
            ]
        };
        let lower = [at(10.0, event(None, 2, 0))];
        assert!(goes_on(&lower, &upper(50.0, 2), WHOLE));
        // Not as long as what is missing, or at the same time as the rest
        assert!(!goes_on(&lower, &upper(50.0, 4), WHOLE));
        assert!(!goes_on(&[at(50.0, event(None, 2, 0))], &upper(50.0, 2), WHOLE));
        // The upper voice is not complete.
        assert!(!goes_on(&lower, &upper(50.0, 2)[1..], WHOLE));
    }

    #[test]
    fn a_note_with_two_stems_counts_once() {
        let at = |x: f32, e: Event| Event { x, ..e };
        let (up, down) = (Some(StemDirection::Up), Some(StemDirection::Down));
        let shared = |stem: Option<StemDirection>, value: u32| Event {
            heads: vec![0],
            unison: Some(0),
            ..event(stem, value, 0)
        };
        let voice = [at(0.0, event(down, 2, 1)), at(90.0, shared(down, 4))];
        let with = |other: Event| [&voice[..], &[other]].concat();
        assert!(fill(&with(at(90.0, shared(up, 4))), WHOLE));
        assert!(!fill(&with(at(50.0, shared(up, 4))), WHOLE));
        assert!(!fill(&with(at(90.0, shared(up, 8))), WHOLE));
        // Another note above it is one more voice, which has to be complete.
        assert!(!fill(&with(at(90.0, event(up, 4, 0))), WHOLE));
    }

    /// Beamed notes with the stem down.
    fn beamed(values: &[u32]) -> Vec<Event> {
        let last = values.len() - 1;
        let note = |(i, &value): (usize, &u32)| Event {
            joined: i < last,
            ..event(Some(StemDirection::Down), value, 0)
        };
        values.iter().enumerate().map(note).collect()
    }

    #[test]
    fn triplets_begin_on_the_beat() {
        // Four of the five groups of three are triplets, the last one comes after a rest.
        let up = Some(StemDirection::Up);
        let beam = |values: &[u32]| -> Vec<Event> {
            let last = values.len() - 1;
            let note = |(i, &value): (usize, &u32)| Event {
                joined: i < last,
                heads: vec![0],
                ..event(up, value, 0)
            };
            values.iter().enumerate().map(note).collect()
        };
        let rest = Event {
            rest: Some(0),
            ..event(None, 16, 0)
        };
        let mut events: Vec<Event> = (0..4).flat_map(|_| beam(&[16, 16, 16])).collect();
        events.extend(beam(&[16, 16, 8]));
        events.push(rest);
        events.extend(beam(&[16, 16, 16]));
        let chosen = choose_triplets(&events, WHOLE).unwrap();
        assert_eq!(
            chosen.iter().map(|c| c.0).collect::<Vec<_>>(),
            (0..12).collect::<Vec<_>>()
        );
        // Either of two groups could be the triplet.
        let mut events = beam(&[16, 16, 16]);
        events.extend(beam(&[16, 16, 16]));
        events.extend(beam(&[8, 8]));
        assert!(choose_triplets(&events, 9 * WHOLE / 16).is_none());
    }

    #[test]
    fn small_notes_do_not_share_a_beam_with_others() {
        // Four small sixteenth notes above the quarter note of another voice, three of them behind its stem
        let up = Some(StemDirection::Up);
        let small = |joined: bool| Event {
            cue: true,
            joined,
            ..event(up, 16, 0)
        };
        let events = [small(true), event(up, 4, 0), small(true), small(true), small(false)];
        assert_eq!(triplet_groups(&events), []);
        assert_eq!(triplet_groups(&events[2..]), [(vec![0, 1, 2], WHOLE / 16)]);
    }

    #[test]
    fn triplets_come_from_the_measure_length() {
        let quarter = event(Some(StemDirection::Down), 4, 0);
        let mut events = beamed(&[8, 8, 8]);
        events.push(quarter.clone());
        let chosen = choose_triplets(&events, WHOLE / 2).unwrap();
        assert_eq!(chosen, vec![(0, WHOLE / 8), (1, WHOLE / 8), (2, WHOLE / 8)]);
        assert!(choose_triplets(&events, 5 * WHOLE / 8).is_none());
        // A wrong note elsewhere must not turn an ordinary group into a triplet.
        let mut events = beamed(&[16, 16, 8]);
        events[2].alternatives = vec![Change::note(Alternative {
            value: 16,
            dots: 0,
            cost: 1,
        })];
        events.push(quarter);
        assert!(choose_triplets(&events, 3 * WHOLE / 8).is_none());
        assert!(!corrected_triplets(
            &events,
            3 * WHOLE / 8,
            |_| 0,
            false,
            &mut [],
            &mut []
        ));
    }

    #[test]
    fn triplets_at_the_edge_of_a_page() {
        let length = 6 * WHOLE / 8;
        let events = |count: usize| beamed(&vec![16; count]);
        assert_eq!(cut_off_triplets(&events(17), length).map(|c| c.len()), Some(17));
        assert_eq!(cut_off_triplets(&events(16), length).map(|c| c.len()), Some(16));
        // Complete, with too many missing, or not too long as they are
        assert!(cut_off_triplets(&events(18), length).is_none());
        assert!(cut_off_triplets(&events(14), length).is_none());
        assert!(cut_off_triplets(&events(11), length).is_none());
        let mut mixed = events(17);
        mixed[3].duration = WHOLE / 8;
        assert!(cut_off_triplets(&mixed, length).is_none());
    }

    #[test]
    fn a_whole_voice_can_be_triplets_without_beams() {
        let mut events = vec![event(Some(StemDirection::Up), 8, 0); 12];
        for i in [0, 6] {
            (events[i].stem, events[i].rest) = (None, Some(i));
        }
        let half = event(Some(StemDirection::Down), 2, 0);
        events.extend([half.clone(), half]);
        let mut chosen = choose_triplets(&events, WHOLE).unwrap();
        chosen.sort_unstable();
        assert_eq!(chosen, (0..12).map(|i| (i, WHOLE / 8)).collect::<Vec<_>>());
    }

    #[test]
    fn a_beam_on_a_staff_line_is_missing_everywhere() {
        let works = |values: &[u32], length: u32| {
            let mut events = beamed(values);
            for e in &mut events {
                let value = 2 * WHOLE / e.duration;
                e.alternatives = vec![Change::note(Alternative {
                    value,
                    dots: 0,
                    cost: 2,
                })];
            }
            events[3].joined = false;
            correct_group(&events, length, |_| 0, &mut [])
        };
        assert!(works(&[16, 16, 16, 16, 8, 8, 8, 8], WHOLE / 2));
        // It could be either group, or neither helps.
        assert!(!works(&[8; 8], 3 * WHOLE / 4));
        assert!(!works(&[16, 16, 16, 16, 4, 4, 4, 4], WHOLE / 2));
    }

    #[test]
    fn triplets_before_two_half_notes() {
        let (up, down) = (Some(StemDirection::Up), Some(StemDirection::Down));
        let notes = [
            (0.0, down, 8, 0),
            (3.0, down, 8, 0),
            (6.0, down, 8, 0),
            (9.0, up, 2, 0),
            (9.1, down, 2, 0),
        ];
        let (mut events, staff) = placed(&notes);
        let length = 3 * WHOLE / 4;
        // Two of the notes and a half note add up as well.
        assert!(uneven_split(&events, length, near(&staff)).is_some());
        assert!(triplets_under_a_beam(&events, length, &staff).is_none());
        events[0].joined = true;
        events[1].joined = true;
        let chosen = triplets_under_a_beam(&events, length, &staff).unwrap();
        assert_eq!(chosen, [0, 1, 2].map(|i| (i, WHOLE / 8)));
    }

    #[test]
    fn corrections_combine_with_triplets_elsewhere() {
        let mut events = beamed(&[8, 8, 8]);
        events.push(event(Some(StemDirection::Down), 8, 0));
        events[3].alternatives = vec![Change::note(Alternative {
            value: 4,
            dots: 0,
            cost: 1,
        })];
        assert!(corrected_triplets(&events, WHOLE / 2, |_| 0, false, &mut [], &mut []));
    }

    #[test]
    fn hundreds_of_doubtful_notes_are_not_all_combined() {
        let tests = |count: usize| {
            let mut note = event(Some(StemDirection::Up), 4, 0);
            note.alternatives = [(8, 1), (2, 2)]
                .map(|(value, cost)| Change::note(Alternative { value, dots: 0, cost }))
                .to_vec();
            let tests = std::cell::Cell::new(0);
            let good = |e: &[Event]| {
                tests.set(tests.get() + 1);
                e.len() == 1
            };
            let (heads, rests): (&mut [NoteHead], &mut [Rest]) = (&mut [], &mut []);
            assert!(!correct_until(good, |_| 0, false, &vec![note; count], heads, rests));
            tests.get()
        };
        // 8 of cost 1, 8 + 28 of cost 2, 56 + 56 of cost 3, 28 + 168 + 70 of cost 4
        assert_eq!(tests(8), 422);
        assert_eq!([tests(60), tests(300)], [60 + 60 + 1770, 0]);
        assert!(tests(100) <= 2000);
    }

    /// One staff per system. Each measure has this number of quarter rests; the last barline of a staff is final.
    fn lengths(pages: &[&[u32]]) -> Vec<Option<u32>> {
        const WIDTH: f32 = 100.0;
        let line = |y: f32| crate::staff::Polyline {
            points: vec![(0.0, y), (WIDTH * 10.0, y)],
        };
        let staff = Staff {
            lines: [0.0, 10.0, 20.0, 30.0, 40.0].map(line),
            spacing: vec![(0.0, 10.0), (WIDTH * 10.0, 10.0)],
            x0: 0.0,
            x1: WIDTH * 10.0,
            thickness: 1.0,
            confidence: 1.0,
            single: false,
        };
        let system = |i: usize| System {
            staves: i..i + 1,
            parts: vec![Range { start: i, end: i + 1 }],
        };
        let (mut barlines, mut rests) = (Vec::new(), Vec::new());
        for (i, measures) in pages.iter().enumerate() {
            for (m, &count) in measures.iter().enumerate() {
                let x = m as f32 * WIDTH;
                let last = m + 1 == measures.len();
                barlines.push(Barline {
                    staff: i,
                    x: x + WIDTH,
                    y: 20.0,
                    kind: if last { BarlineKind::Final } else { BarlineKind::Single },
                    u0: 0.0,
                    u1: 0.0,
                });
                rests.extend((0..count).map(|k| Rest {
                    staff: i,
                    measure: m,
                    step: 0,
                    value: 4,
                    dots: 0,
                    dot: None,
                    triplet: false,
                    x: x + WIDTH * (k + 1) as f32 / (count + 1) as f32,
                    y: 20.0,
                    half_width: 1.0,
                    half_height: 1.0,
                    view: (0.0, 0.0),
                    view_half_width: 1.0,
                    score: 1.0,
                    cue: false,
                    doubtful: false,
                    manual: false,
                }));
            }
        }
        let staves = vec![staff; pages.len()];
        let systems: Vec<System> = (0..pages.len()).map(system).collect();
        let rhythm = check_rhythm(&staves, &systems, &barlines, &mut [], &mut rests, None, Vec::new());
        (0..pages.len()).map(|i| rhythm.length_at(i)).collect()
    }

    #[test]
    fn pieces_on_one_page_have_their_own_length() {
        let found = lengths(&[&[3, 3, 3, 3], &[4, 4, 4, 4, 4]]);
        assert_eq!(found, [Some(3 * WHOLE / 4), Some(WHOLE)]);
        // A few odd measures do not make another time signature.
        assert_eq!(lengths(&[&[3, 4, 2], &[4, 4, 4, 4]]), [Some(WHOLE); 2]);
    }

    #[test]
    fn a_voice_that_goes_on_elsewhere_keeps_its_values() {
        let mut page = Drawing::staff();
        page.head(300.0, 1, 1.0);
        page.stem(300.0, 1, 1.0, page.y(8));
        let views = page.views();
        let head = detect_heads(&views, &Known::default()).remove(0);
        let staves = [views[0].staff.clone(), views[0].staff.clone()];
        let systems = [System {
            staves: 0..2,
            parts: vec![Range { start: 0, end: 2 }],
        }];
        // Three quarter notes follow an eighth note that could also be one, above four quarter notes. `last`: is there an
        // eighth note of the upper hand at the end of the lower staff?
        let first = |last: bool| {
            let note = |staff: usize, x: f32, stem: StemDirection, value: u32| NoteHead {
                staff,
                x,
                value,
                stem: Some(stem),
                tip: Some((x, staff as f32)),
                measure: 0,
                ..head.clone()
            };
            let xs = [300.0, 500.0, 700.0, 900.0];
            let mut heads: Vec<NoteHead> = xs.map(|x| note(0, x, StemDirection::Up, 4)).to_vec();
            let (value, dots, cost) = (4, 0, 1);
            heads[0].value = 8;
            heads[0].alternatives = vec![Alternative { value, dots, cost }];
            heads.extend(xs.map(|x| note(1, x, StemDirection::Down, 4)));
            if last {
                heads.push(note(1, 1000.0, StemDirection::Up, 8));
            }
            let printed = Some(Printed {
                length: WHOLE,
                certain: true,
            });
            check_rhythm(&staves, &systems, &[], &mut heads, &mut [], printed, Vec::new());
            heads[0].value
        };
        assert_eq!(first(true), 8);
        assert_eq!(first(false), 4);
    }

    #[test]
    fn a_short_measure_keeps_its_flags() {
        let mut page = Drawing::staff();
        page.head(300.0, 1, 1.0);
        page.stem(300.0, 1, 1.0, page.y(8));
        let views = page.views();
        let head = detect_heads(&views, &Known::default()).remove(0);
        let staves = [views[0].staff.clone()];
        let systems = [System {
            staves: 0..1,
            parts: vec![Range { start: 0, end: 1 }],
        }];
        // The second of three notes has a flag, but there is time for a quarter note.
        let second = |cost: u32| {
            let mut heads: Vec<NoteHead> = [(300.0, 4), (500.0, 8), (700.0, 4)]
                .map(|(x, value)| NoteHead {
                    x,
                    value,
                    tip: Some((x, 0.0)),
                    alternatives: Vec::new(),
                    ..head.clone()
                })
                .to_vec();
            let (value, dots) = (4, 0);
            heads[1].alternatives = vec![Alternative { value, dots, cost }];
            let printed = Some(Printed {
                length: 3 * WHOLE / 4,
                certain: true,
            });
            check_rhythm(&staves, &systems, &[], &mut heads, &mut [], printed, Vec::new());
            heads[1].value
        };
        assert_eq!((second(3), second(1)), (8, 4));
    }

    #[test]
    fn the_last_measure_completes_the_pickup() {
        const LENGTH: u32 = 3 * WHOLE / 4;
        let mut page = Drawing::staff();
        page.head(300.0, 1, 1.0);
        page.stem(300.0, 1, 1.0, page.y(8));
        let head = detect_heads(&page.views(), &Known::default()).remove(0);
        let bar = |staff: usize, kind: BarlineKind| Barline {
            staff,
            x: 0.0,
            y: 0.0,
            kind,
            u0: 0.0,
            u1: 0.0,
        };
        let bars = [0, 1].map(|staff| [bar(staff, BarlineKind::Single), bar(staff, BarlineKind::RepeatEnd)]);
        let systems = [System {
            staves: 0..2,
            parts: vec![Range { start: 0, end: 2 }],
        }];
        // The second note of the upper staff may have a flag. `last`: values in the last measure of the lower one
        let read = |last: &[u32]| {
            let (mut heads, mut short) = (Vec::new(), Vec::new());
            for (staff, measure, values) in [(0, 0, &[8][..]), (1, 0, &[8]), (0, 1, &[4, 4, 4]), (1, 1, last)] {
                let note = |(k, &value): (usize, &u32)| {
                    let mut own = event(Some(StemDirection::Up), value, 0);
                    (own.x, own.heads) = (k as f32, vec![heads.len()]);
                    if (staff, measure, k) == (0, 1, 1) {
                        let (value, dots, cost) = (8, 0, 1);
                        own.alternatives = vec![Change::note(Alternative { value, dots, cost })];
                    }
                    heads.push(NoteHead { value, ..head.clone() });
                    own
                };
                let all = values.iter().enumerate().map(note).collect();
                short.push(ShortMeasure { staff, measure, all });
            }
            let sections = Sections {
                short: &short,
                systems: &systems,
                barlines: bars.as_flattened(),
            };
            let found = sections.complete_pickups(&|_| Some(LENGTH), &mut heads, &mut []);
            let mut checks: Vec<MeasureCheck> = short.iter().map(ShortMeasure::check).collect();
            sections.compare_staves(&mut checks, &|_| Some(LENGTH));
            let fits: Vec<Fit> = found.iter().map(|f| f.2).collect();
            (heads[3].value, fits, checks[3].fit)
        };
        let short = Fit::Partial;
        assert_eq!(read(&[8, 8, 8, 4]), (8, vec![Fit::Corrected, short], short));
        // No staff completes the pickup.
        assert_eq!(read(&[8, 8, 8]), (4, vec![], short));
    }

    #[test]
    fn staves_of_a_short_measure_agree() {
        let measure = |staff: usize, values: &[u32]| ShortMeasure {
            staff,
            measure: 0,
            all: values.iter().map(|&v| event(Some(StemDirection::Up), v, 0)).collect(),
        };
        let systems = [System {
            staves: 0..2,
            parts: vec![Range { start: 0, end: 2 }],
        }];
        let fit = |a: &[u32], b: &[u32]| {
            let short = [measure(0, a), measure(1, b)];
            let sections = Sections {
                short: &short,
                systems: &systems,
                barlines: &[],
            };
            let mut checks: Vec<MeasureCheck> = short.iter().map(ShortMeasure::check).collect();
            sections.compare_staves(&mut checks, &|_| Some(WHOLE));
            checks[0].fit
        };
        assert_eq!(fit(&[4], &[8, 8]), Fit::Partial);
        assert_eq!(fit(&[4], &[8]), Fit::Wrong);
        // A measure with a full voice is not short.
        assert_eq!(fit(&[1], &[8]), Fit::Partial);
    }

    #[test]
    fn measures_longer_than_any_length_leave_it_open() {
        assert_eq!(lengths(&[&[13, 13, 13]]), [None]);
    }
}

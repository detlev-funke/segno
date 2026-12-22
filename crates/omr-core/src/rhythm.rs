//! Checks note values against the measure: all measures of a piece have the same length, except for pickups and
//! endings.
//!
//! The length is not read from the time signature, but is the one that most measures agree on.

use crate::barlines::{Barline, BarlineKind};
use crate::heads::{NoteHead, StemDirection};
use crate::rests::Rest;
use crate::staff::Staff;

/// Durations are counted in 256ths of a whole note.
pub const WHOLE: u32 = 256;
/// Measure lengths in 16ths: 2/4, 3/8, 3/4, 6/8, 4/4, 5/4, 9/8, 6/4, 12/8, …
const LENGTHS: [u32; 11] = [4, 6, 8, 10, 12, 14, 16, 18, 20, 24, 32];
/// At least this share of the measures has to agree on the length.
const MIN_SHARE: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
#[derive(Clone, Copy, Debug)]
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

#[derive(Clone, Debug, Default)]
pub struct Rhythm {
    /// Length of a measure in 256ths of a whole note; `None` if the measures do not agree.
    pub length: Option<u32>,
    pub measures: Vec<MeasureCheck>,
}

pub fn duration(value: u32, dots: u32) -> u32 {
    let base = WHOLE / value.max(1);
    2 * base - (base >> dots)
}

/// Note, chord or rest.
#[derive(Clone, Debug)]
struct Event {
    x: f32,
    /// `None`: can belong to either voice.
    stem: Option<StemDirection>,
    duration: u32,
    /// Whole rests also stand for a full measure of any length.
    full_rest: bool,
    cue: bool,
    /// Indices of the heads, and the duration they could have as well.
    heads: Vec<usize>,
    alternative: Option<u32>,
}

/// Finds the length of the measures and corrects doubtful note values that contradict it.
pub fn check_rhythm(staves: &[Staff], barlines: &[Barline], heads: &mut [NoteHead], rests: &[Rest]) -> Rhythm {
    struct Measure {
        check: MeasureCheck,
        events: Vec<Event>,
        may_be_short: bool,
    }
    let mut measures = Vec::new();
    for (i, staff) in staves.iter().enumerate() {
        let bars: Vec<&Barline> = barlines.iter().filter(|b| b.staff == i).collect();
        for m in 0..=bars.len() {
            let events = events(staff, i, m, heads, rests);
            if events.is_empty() {
                continue;
            }
            let opens = |b: &&Barline| matches!(b.kind, BarlineKind::RepeatStart | BarlineKind::RepeatBoth);
            let closes = |b: &&Barline| b.kind != BarlineKind::Single;
            // The first and last measure of the page and of repeated sections.
            let first = i == 0 && m == 0 || m > 0 && opens(&bars[m - 1]) || m == 0 && i < 2;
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
                may_be_short: first || last,
            });
        }
    }
    let support = |length: u32| measures.iter().filter(|m| fits(&m.events, length)).count();
    let best = LENGTHS.iter().map(|n| n * WHOLE / 16).max_by_key(|&n| support(n));
    let length = best.filter(|&n| support(n) as f32 >= MIN_SHARE * measures.len() as f32 && !measures.is_empty());
    let checks = measures.into_iter().map(|m| {
        let fit = match length {
            Some(n) if fits(&m.events, n) => Fit::Exact,
            Some(n) if correct(&m.events, n, heads) => Fit::Corrected,
            Some(n) if m.may_be_short && m.check.sum < n || second_voice_pauses(&m.events, n) => Fit::Partial,
            _ => Fit::Wrong,
        };
        MeasureCheck { fit, ..m.check }
    });
    Rhythm {
        measures: if length.is_some() { checks.collect() } else { Vec::new() },
        length,
    }
}

/// Notes, chords and rests of a measure from left to right.
fn events(staff: &Staff, index: usize, measure: usize, heads: &[NoteHead], rests: &[Rest]) -> Vec<Event> {
    let mut notes: Vec<(&NoteHead, Event)> = Vec::new();
    let own = |h: &NoteHead| h.staff == index && h.measure == measure;
    for (k, h) in heads.iter().enumerate().filter(|(_, h)| own(h)) {
        let s = staff.spacing_at(h.x);
        let same = |o: &NoteHead| match (o.tip, h.tip) {
            (Some(a), Some(b)) => o.stem == h.stem && (a.0 - b.0).abs() < 1.0 && (a.1 - b.1).abs() < 1.0,
            (None, None) => (o.x - h.x).abs() < 1.5 * s,
            _ => false,
        };
        if let Some(chord) = notes.iter_mut().find(|n| same(n.0)) {
            chord.1.heads.push(k);
        } else {
            let event = Event {
                x: h.x,
                stem: h.stem,
                duration: duration(h.value, h.dots),
                full_rest: false,
                cue: h.size < 0.9,
                heads: vec![k],
                alternative: h.alternative.map(|v| duration(v, h.dots)),
            };
            notes.push((h, event));
        }
    }
    let rests = rests.iter().filter(|r| r.staff == index && r.measure == measure);
    let rests = rests.map(|r| Event {
        x: r.x,
        stem: None,
        duration: duration(r.value, r.dots),
        full_rest: r.value == 1,
        cue: false,
        heads: Vec::new(),
        alternative: None,
    });
    let mut out: Vec<Event> = notes.into_iter().map(|n| n.1).chain(rests).collect();
    out.sort_by(|a, b| a.x.total_cmp(&b.x));
    out
}

/// Can the events fill the measure, as a single voice or as two voices with opposite stems?
fn fits(events: &[Event], length: u32) -> bool {
    // Cue notes may only be an alternative or ornament.
    let without_cue: Vec<Event> = events.iter().filter(|e| !e.cue).cloned().collect();
    fill(events, length) || without_cue.len() < events.len() && fill(&without_cue, length)
}

/// Tries the alternative durations, as few as possible, and applies them if the measure adds up then.
fn correct(events: &[Event], length: u32, heads: &mut [NoteHead]) -> bool {
    const MAX_DOUBTFUL: usize = 6;
    let doubtful: Vec<usize> = (0..events.len()).filter(|&i| events[i].alternative.is_some()).collect();
    if doubtful.len() > MAX_DOUBTFUL {
        return false;
    }
    let mut sets: Vec<u32> = (1..1 << doubtful.len()).collect();
    sets.sort_by_key(|s| s.count_ones());
    let chosen = |set: u32| {
        doubtful
            .iter()
            .enumerate()
            .filter(move |(i, _)| set >> i & 1 == 1)
            .map(|(_, &e)| e)
    };
    let works = |set: &&u32| {
        let mut changed = events.to_vec();
        for e in chosen(**set) {
            changed[e].duration = events[e].alternative.unwrap_or(events[e].duration);
        }
        fits(&changed, length)
    };
    let Some(&set) = sets.iter().find(works) else {
        return false;
    };
    for h in chosen(set).flat_map(|e| events[e].heads.iter()) {
        heads[*h].value = heads[*h].alternative.unwrap_or(heads[*h].value);
    }
    true
}

/// Does one voice fill the measure while the other one has fewer notes? Its rests are often not printed.
fn second_voice_pauses(events: &[Event], length: u32) -> bool {
    let sum = |d: StemDirection| -> u32 { events.iter().filter(|e| e.stem == Some(d)).map(|e| e.duration).sum() };
    let (up, down) = (sum(StemDirection::Up), sum(StemDirection::Down));
    let single = events.iter().all(|e| e.stem.is_some());
    single && up.max(down) == length && (1..length).contains(&up.min(down))
}

fn fill(events: &[Event], length: u32) -> bool {
    const MAX_FREE: usize = 8;
    if let [only] = events
        && only.full_rest
    {
        return true;
    }
    if events.iter().map(|e| e.duration).sum::<u32>() == length {
        return true;
    }
    let sum = |d: StemDirection| -> u32 { events.iter().filter(|e| e.stem == Some(d)).map(|e| e.duration).sum() };
    let (up, down) = (sum(StemDirection::Up), sum(StemDirection::Down));
    let free: Vec<u32> = events.iter().filter(|e| e.stem.is_none()).map(|e| e.duration).collect();
    if up > length || down > length || free.len() > MAX_FREE {
        return false;
    }
    let total: u32 = free.iter().sum();
    (0..1u32 << free.len()).any(|set| {
        let part: u32 = free
            .iter()
            .enumerate()
            .filter(|(i, _)| set >> i & 1 == 1)
            .map(|(_, d)| d)
            .sum();
        up + part == length && down + total - part == length
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(stem: Option<StemDirection>, value: u32, dots: u32) -> Event {
        Event {
            x: 0.0,
            stem,
            duration: duration(value, dots),
            full_rest: false,
            cue: false,
            heads: Vec::new(),
            alternative: None,
        }
    }

    #[test]
    fn dots_prolong() {
        assert_eq!([duration(4, 0), duration(4, 1), duration(4, 2)], [64, 96, 112]);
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
}

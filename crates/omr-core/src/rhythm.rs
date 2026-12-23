//! Checks note values against the measure: all measures of a piece have the same length, except for pickups and
//! endings.
//!
//! The length is not read from the time signature, but is the one that most measures agree on.

use crate::barlines::{Barline, BarlineKind};
use crate::heads::{NoteHead, StemDirection};
use crate::rests::Rest;
use crate::staff::Staff;

/// Durations are counted in 768ths of a whole note, so that triplets come out even.
pub const WHOLE: u32 = 768;
/// Measure lengths in 16ths: 2/4, 3/8, 3/4, 6/8, 4/4, 5/4, 9/8, 6/4, 12/8, …
const LENGTHS: [u32; 11] = [4, 6, 8, 10, 12, 14, 16, 18, 20, 24, 32];
/// At least this share of the measures has to agree on the length.
const MIN_SHARE: f32 = 0.5;
/// Less is enough if the length is printed or no other one comes close.
const MIN_PRINTED: f32 = 0.1;
const MIN_CLEAR: f32 = 0.2;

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
    /// Length of a measure in 768ths of a whole note; `None` if the measures do not agree.
    pub length: Option<u32>,
    pub measures: Vec<MeasureCheck>,
}

pub fn duration(value: u32, dots: u32) -> u32 {
    let base = WHOLE / value.max(1);
    2 * base - (base >> dots)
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
    /// Is there a beam to the next note of the same voice?
    joined: bool,
    /// One of three notes in the time of two.
    pub triplet: bool,
    /// Index of the rest or indices of the heads, and the duration they could have as well.
    pub rest: Option<usize>,
    pub heads: Vec<usize>,
    alternative: Option<u32>,
}

/// Length of a measure according to the time signature. If it is certain, notes cannot contradict it.
#[derive(Clone, Copy, Debug)]
pub struct Printed {
    pub length: u32,
    pub certain: bool,
}

/// Finds the length of the measures and corrects doubtful note values that contradict it.
pub fn check_rhythm(
    staves: &[Staff],
    barlines: &[Barline],
    heads: &mut [NoteHead],
    rests: &mut [Rest],
    printed: Option<Printed>,
) -> Rhythm {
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
    // The time signature wins unless the notes clearly contradict it.
    let certain = printed.filter(|p| p.certain).map(|p| p.length);
    let printed = printed
        .map(|p| p.length)
        .filter(|&n| 2 * support(n) >= best.map_or(0, support));
    let share = |n: u32| support(n) as f32 / measures.len().max(1) as f32;
    // Without a time signature, no other length may be nearly as good.
    let clear = |&n: &u32| {
        let others = LENGTHS.iter().map(|k| k * WHOLE / 16).filter(|&k| k != n);
        share(n) >= MIN_SHARE || share(n) >= MIN_CLEAR && share(n) >= 2.5 * others.map(share).fold(0.0, f32::max)
    };
    let length = certain.or_else(|| printed.filter(|&n| share(n) >= MIN_PRINTED).or(best.filter(clear)));
    let checks = measures.into_iter().map(|m| {
        let fit = match length {
            Some(n) if fits(&m.events, n) => Fit::Exact,
            Some(n) if correct(&m.events, n, heads) || triplets(&m.events, n, heads, rests) => Fit::Corrected,
            Some(n) if m.may_be_short && m.check.sum < n || second_voice_pauses(&m.events, n) => Fit::Partial,
            Some(n) if uneven_split(&m.events, n, near(&staves[m.check.staff])).is_some() => Fit::Partial,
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
pub(crate) fn events(staff: &Staff, index: usize, measure: usize, heads: &[NoteHead], rests: &[Rest]) -> Vec<Event> {
    let mut notes: Vec<(&NoteHead, Event)> = Vec::new();
    let own = |h: &NoteHead| h.staff == index && h.measure == measure;
    for (k, h) in heads.iter().enumerate().filter(|(_, h)| own(h)) {
        let s = staff.spacing_at(h.x);
        let cue = |h: &NoteHead| h.size < 0.9;
        let same = |o: &NoteHead| match (o.tip, h.tip) {
            // Notes of a chord have the same size and value.
            _ if cue(o) != cue(h) || o.value != h.value => false,
            // Without a printed stem, which happens if the note was set by hand.
            _ if h.stem.is_some() && (o.tip.is_none() || h.tip.is_none()) => {
                o.stem == h.stem && (o.x - h.x).abs() < 0.45 * s
            }
            (Some(a), Some(b)) => o.stem == h.stem && (a.0 - b.0).abs() < 1.0 && (a.1 - b.1).abs() < 1.0,
            (None, None) => (o.x - h.x).abs() < 1.5 * s,
            _ => false,
        };
        if let Some(chord) = notes.iter_mut().find(|n| same(n.0)) {
            chord.1.heads.push(k);
            chord.1.joined |= h.beam;
        } else {
            let event = Event {
                x: h.x,
                stem: h.stem,
                duration: duration(h.value, h.dots) * if h.triplet { 2 } else { 3 } / 3,
                full_rest: false,
                cue: cue(h),
                joined: h.beam,
                triplet: h.triplet,
                rest: None,
                heads: vec![k],
                alternative: h.alternative.map(|v| duration(v, h.dots)),
            };
            notes.push((h, event));
        }
    }
    let rests = rests.iter().enumerate();
    let rests = rests
        .filter(|(_, r)| r.staff == index && r.measure == measure)
        .map(|(k, r)| Event {
            x: r.x,
            stem: None,
            duration: duration(r.value, r.dots) * if r.triplet { 2 } else { 3 } / 3,
            full_rest: r.value == 1,
            cue: false,
            joined: false,
            triplet: r.triplet,
            rest: Some(k),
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
    // If several notes could be the wrong one, the measure stays marked.
    let equal = |other: &&u32| **other != set && other.count_ones() == set.count_ones() && works(other);
    if sets.iter().any(|other| equal(&other)) {
        return false;
    }
    for h in chosen(set).flat_map(|e| events[e].heads.iter()) {
        heads[*h].value = heads[*h].alternative.unwrap_or(heads[*h].value);
    }
    true
}

/// Notes that can be triplets, although no 3 has been read: three equal notes under a beam, or several times three.
/// With the normal duration of the notes.
fn triplet_groups(events: &[Event]) -> Vec<(Vec<usize>, u32)> {
    let mut out: Vec<Vec<usize>> = Vec::new();
    for direction in [StemDirection::Up, StemDirection::Down] {
        let mut group: Vec<usize> = Vec::new();
        for i in (0..events.len()).filter(|&i| events[i].stem == Some(direction)) {
            group.push(i);
            if !events[i].joined {
                out.push(std::mem::take(&mut group));
            }
        }
    }
    let normal = |e: &Event| e.duration * if e.triplet { 3 } else { 2 } / 2;
    // A note that has been misread may become equal to the others.
    let equal = |g: &[usize]| {
        let like = |i: usize, d: u32| normal(&events[i]) == d || events[i].alternative == Some(d);
        let misread = |d: u32| g.iter().filter(|&&i| normal(&events[i]) != d).count();
        let all = |&d: &u32| g.iter().all(|&i| like(i, d)) && 3 * misread(d) <= g.len();
        g.iter().map(|&i| normal(&events[i])).find(all)
    };
    let short = |d: u32| d <= WHOLE / 8 && d.is_multiple_of(3) && (d / 3).is_power_of_two();
    let triple = |mut g: Vec<usize>| {
        let duration = equal(&g).filter(|&d| short(d))?;
        // Rests under the same beam, or one before or after it.
        let (&first, &last) = (g.first()?, g.last()?);
        let rest = |i: &usize| events[*i].rest.is_some() && normal(&events[*i]) == duration;
        g.extend((first..last).filter(rest));
        if g.len() % 3 == 2 && g.len() < 6 {
            let next = |i: Option<usize>| i.filter(|&i| i < events.len() && rest(&i));
            g.push(next(first.checked_sub(1)).or(next(Some(last + 1)))?);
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
    out.into_iter().filter_map(triple).collect()
}

/// Makes groups of notes triplets if the measure adds up only then.
fn triplets(events: &[Event], length: u32, heads: &mut [NoteHead], rests: &mut [Rest]) -> bool {
    const MAX_GROUPS: usize = 6;
    let groups = triplet_groups(events);
    if groups.is_empty() || groups.len() > MAX_GROUPS {
        return false;
    }
    let chosen = |set: u32| {
        let own = groups.iter().enumerate().filter(move |(k, _)| set >> k & 1 == 1);
        own.flat_map(|(_, (group, duration))| group.iter().map(move |&i| (i, *duration)))
    };
    let works = |set: u32| {
        let mut changed = events.to_vec();
        chosen(set).for_each(|(i, normal)| changed[i].duration = normal * 2 / 3);
        fits(&changed, length)
    };
    let all = (1u32 << groups.len()) - 1;
    let found: Vec<u32> = if works(all) {
        vec![all]
    } else {
        (1..all).filter(|&set| works(set)).collect()
    };
    // If different groups could be the triplets, the measure stays marked.
    let &[set] = found.as_slice() else { return false };
    for (i, normal) in chosen(set) {
        let misread = !events[i].triplet && events[i].duration != normal;
        for &h in &events[i].heads {
            heads[h].triplet = true;
            heads[h].value = heads[h].alternative.filter(|_| misread).unwrap_or(heads[h].value);
        }
        if let Some(r) = events[i].rest {
            rests[r].triplet = true;
        }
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
    if events.iter().map(|e| e.duration).sum::<u32>() == length {
        return vec![vec![false; events.len()]];
    }
    let sum = |d: StemDirection| -> u32 { events.iter().filter(|e| e.stem == Some(d)).map(|e| e.duration).sum() };
    let (up, down) = (sum(StemDirection::Up), sum(StemDirection::Down));
    let free: Vec<usize> = (0..events.len()).filter(|&i| events[i].stem.is_none()).collect();
    if up > length || down > length || free.len() > MAX_FREE {
        return Vec::new();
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
        .collect()
}

/// Do two events start at the same time?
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
    let fits = |&set: &u32| sum(set, false) == length && sum(set, true) < length;
    // Stems of the same direction and notes of the same size belong together.
    let mixed = |set: &u32| {
        let unlike = |a: &Event, b: &Event| (a.stem != b.stem) as usize + 2 * (a.cue != b.cue) as usize;
        let voices = (0..n).flat_map(|i| (i + 1..n).map(move |j| (i, j)));
        let same = voices.filter(|&(i, j)| second(*set, i) == second(*set, j));
        same.map(|(i, j)| unlike(&events[i], &events[j])).sum::<usize>()
    };
    let best = (0..1u32 << n).filter(divided).filter(fits).min_by_key(mixed)?;
    Some((0..n).map(|i| second(best, i)).collect())
}

/// Divides the events of a measure into voices, as indices from left to right.
pub(crate) fn voices(events: &[Event], length: u32, staff: &Staff) -> Vec<Vec<usize>> {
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
            std::cmp::Ordering::Less => a.x > b.x && !near(a, b),
            std::cmp::Ordering::Equal => !near(a, b),
            std::cmp::Ordering::Greater => a.x < b.x && !near(a, b),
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
            if let Some(second) = uneven_split(events, length, near) {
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

    fn event(stem: Option<StemDirection>, value: u32, dots: u32) -> Event {
        Event {
            x: 0.0,
            stem,
            duration: duration(value, dots),
            full_rest: false,
            cue: false,
            joined: false,
            triplet: false,
            rest: None,
            heads: Vec::new(),
            alternative: None,
        }
    }

    #[test]
    fn dots_prolong() {
        assert_eq!([duration(4, 0), duration(4, 1), duration(4, 2)], [192, 288, 336]);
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

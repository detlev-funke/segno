//! Note values: beams, flags and augmentation dots of the notes that have been found.

use crate::barlines::{Barline, BarlineKind};
use crate::components::{Component, components};
use crate::heads::{Alternative, COARSE, HeadKind, Known, NoteHead, StemDirection, unison};
use crate::rests::Rest;
use crate::symbols::{CleanStaff, Span, floor, spans};
use std::ops::Range;

/// Coverage from which a pixel counts as ink.
const DARK: f32 = 0.5;
/// The same between flags, where blur fills the gaps.
const DARK_FLAG: f32 = 0.65;
/// Thickness of a beam and distance between the centers of two beams, in staff spacings.
const BEAM: f32 = 0.5;
const BEAM_DISTANCE: f32 = 0.75;
const MAX_BEAMS: usize = 4;
/// Probabilities from which another kind of head is considered if the measure does not add up.
const LIKELY: f32 = 0.15;
const POSSIBLE: f32 = 0.03;

/// Where a beam is bent, or a stem is broken, the beam looks like flags. Joins notes that are connected by ink, once their
/// values are certain.
pub fn join_beams(staves: &[CleanStaff], barlines: &[Barline], old: bool, heads: &mut [NoteHead]) {
    const MAX_LENGTH: f32 = 8.0;
    for (i, staff) in staves.iter().enumerate() {
        let bars: Vec<&Barline> = barlines.iter().filter(|b| b.staff == i).collect();
        let mut stems = stems(staff, i, heads);
        stems.retain(|t| t.heads.iter().all(|&h| heads[h].value >= 8 && heads[h].grace.is_none()));
        let s = staff.spacing;
        let next = |k: usize| (k + 1..stems.len()).find(|&n| stems[k].may_share_beam(&stems[n], s));
        let apart = |(a, b): &(usize, usize)| {
            let (left, right) = (stems[*a].x, stems[*b].x);
            let by_hand = [a, b].iter().any(|k| stems[**k].heads.iter().any(|&h| heads[h].manual));
            let crosses = bars.iter().any(|m| m.u0 > left && m.u1 < right);
            !by_hand && !crosses && right - left <= MAX_LENGTH * s && !stems[*a].heads.iter().any(|&h| heads[h].beam)
        };
        let pairs: Vec<(usize, usize)> = (0..stems.len())
            .filter_map(|k| Some((k, next(k)?)))
            .filter(apart)
            .collect();
        if pairs.is_empty() {
            continue;
        }
        let marks = Marks {
            staff,
            bars: &bars,
            old,
            coarse: staff.staff.spacing_at((staff.staff.x0 + staff.staff.x1) / 2.0) < COARSE,
            worn: false,
        };
        let found = marks.beams(&stems);
        for (a, b) in pairs {
            let count = [a, b].map(|k| heads[stems[k].heads[0]].value.ilog2() - 2);
            let count = count[0].max(count[1]);
            let joined = |from: usize, to: usize| marks.is_joined(&stems[from], found[from].at, &stems[to], count);
            if joined(a, b) || joined(b, a) {
                stems[a].heads.iter().for_each(|&h| heads[h].beam = true);
            }
        }
    }
}

/// Groups of notes on two neighboring staves whose stems end at a common beam in the space between them: the stems of the
/// upper staff point down, those of the lower one up. Sets the value of the notes and returns their indices from left to
/// right.
pub(crate) fn beams_between(
    staves: [(usize, &CleanStaff); 2],
    barlines: &[Barline],
    old: bool,
    heads: &mut [NoteHead],
) -> Vec<Vec<usize>> {
    /// How far the stems lead out of their staff, in staff spacings
    const MIN_BEYOND: f32 = 0.5;
    const MAX_LENGTH: f32 = 8.0;
    /// Other stems can stand between two of a group.
    const MAX_OTHERS: usize = 3;
    let (upper, lower) = (staves[0].1, staves[1].1);
    let mut all: Vec<Stem> = Vec::new();
    for (k, (index, staff)) in staves.into_iter().enumerate() {
        let s = staff.spacing;
        for mut stem in stems(staff, index, heads) {
            let beyond = match k {
                0 => stem.tip - staff.step_y(-4),
                _ => staff.step_y(4) - stem.tip,
            };
            let inward = stem.sign == if k == 0 { -1.0 } else { 1.0 };
            let black = |&h: &usize| {
                let h = &heads[h];
                h.kind[0].value == HeadKind::Filled && !h.manual && h.voice_staff.is_none() && h.grace.is_none()
            };
            if !inward || beyond < MIN_BEYOND * s || !stem.heads.iter().all(black) {
                continue;
            }
            if k == 1 {
                let page = staff.geometry.to_page(stem.x, stem.tip);
                (stem.x, stem.tip) = upper.geometry.from_page(page.0, page.1);
            }
            all.push(stem);
        }
    }
    all.sort_by(|a, b| a.x.total_cmp(&b.x));
    let s = upper.spacing;
    let bars: Vec<&Barline> = barlines.iter().filter(|b| b.staff == staves[0].0).collect();
    let marks = |staff| Marks {
        staff,
        bars: &[],
        old,
        coarse: upper.is_coarse(),
        worn: false,
    };
    // The space between them can be too wide for one view.
    let count = |a: &Stem, b: &Stem| -> u32 {
        let place = |(x, y): (f32, f32)| {
            let page = upper.geometry.to_page(x, y);
            lower.geometry.from_page(page.0, page.1)
        };
        marks(upper)
            .levels_between(a, b, |p| p)
            .max(marks(lower).levels_between(a, b, place))
    };
    let mut next: Vec<Option<(usize, u32)>> = vec![None; all.len()];
    for i in 0..all.len() {
        let a = &all[i];
        let mut others = (i + 1..all.len()).take(MAX_OTHERS);
        next[i] = others.find_map(|j| {
            let b = &all[j];
            let crosses = bars.iter().any(|m| m.u0 > a.x && m.u1 < b.x);
            let near = (0.6 * s..MAX_LENGTH * s).contains(&(b.x - a.x));
            (near && !crosses).then(|| (j, count(a, b))).filter(|c| c.1 > 0)
        });
    }
    let mut out = Vec::new();
    let mut used = vec![false; all.len()];
    for i in 0..all.len() {
        let mut group = vec![i];
        while let Some((j, _)) = next[group[group.len() - 1]].filter(|n| !used[n.0]) {
            group.push(j);
        }
        let mixed = [1.0, -1.0].iter().all(|d| group.iter().any(|&g| all[g].sign == *d));
        if used[i] || !mixed {
            continue;
        }
        let mut before = 0;
        for &g in &group {
            used[g] = true;
            let after = next[g].filter(|n| group.contains(&n.0)).map_or(0, |n| n.1);
            for &h in &all[g].heads {
                heads[h].value = 4 << before.max(after);
                heads[h].beam = after > 0;
                heads[h].alternatives.clear();
            }
            before = after;
        }
        out.push(group.iter().flat_map(|&g| all[g].heads.clone()).collect());
    }
    out
}

/// Sets `value`, `dots` and `beam` of the heads and `dots` of the rests, except for those set by hand.
pub fn detect_durations(staves: &[CleanStaff], known: &mut Known, heads: &mut [NoteHead]) {
    let mut rest_dots = Vec::new();
    // Other values with their cost for each head.
    let mut others: Vec<Vec<(u32, u32)>> = vec![Vec::new(); heads.len()];
    for (i, staff) in staves.iter().enumerate() {
        let bars: Vec<&Barline> = known.barlines.iter().filter(|b| b.staff == i).collect();
        let mut stems = stems(staff, i, heads);
        let mut occupied = occupied(staff, i, heads, known);
        let old = known.old;
        let s = staff.staff.spacing_at((staff.staff.x0 + staff.staff.x1) / 2.0);
        // The middle of a head
        let middle = spans((0.4 * staff.spacing) as i32, |x, y| {
            (x / 0.4).hypot(y / 0.3) <= staff.spacing
        });
        let marks = Marks {
            staff,
            bars: &bars,
            old,
            coarse: s < COARSE,
            worn: known.broken,
        };
        stems.iter_mut().for_each(|stem| marks.leave_text(stem));
        if old {
            stems.iter_mut().for_each(|stem| marks.reach_beam(stem));
            marks.follow_beams(&mut stems);
        } else {
            marks.end_at_beams(&mut stems);
            if !staff.written {
                marks.go_on_to_beams(&mut stems);
                if marks.coarse || marks.worn {
                    marks.reach_ends_of_beams(&mut stems);
                }
            }
        }
        let beams = marks.beams(&stems);
        shorten_stems(staff, &stems, &beams, heads);
        if !old && !marks.coarse && !staff.written {
            let edge = |k: usize| {
                let all = stems[k].heads.iter().map(|&h| edge_cover(staff, &stems[k], &heads[h]));
                all.fold(1.0, f32::min)
            };
            for k in seemingly_small(&stems, &beams, staff.spacing, edge) {
                stems[k].size = 1.0;
                stems[k].heads.iter().for_each(|&h| heads[h].size = 1.0);
            }
        }
        let odd = lacking_a_beam(&stems, &beams);
        for (k, stem) in stems.iter().enumerate() {
            let (count, doubt) = if beams[k].count > 0 {
                (beams[k].count, beams[k].doubt)
            } else {
                marks.flags(stem)
            };
            // The heads on a stem are all black or all hollow. A narrow hole is easier to miss than to invent.
            let kind = |h: usize| heads[h].kind[0].value;
            let same_size = stem.heads.iter().all(|&h| heads[h].size == heads[stem.heads[0]].size);
            let hollow = stem.heads.iter().find(|&&h| kind(h) == HeadKind::Hollow);
            let mixed = stem.heads.iter().any(|&h| kind(h) == HeadKind::Filled);
            if let (Some(&hollow), true) = (hollow, mixed && same_size && !old && count == 0) {
                let kinds = heads[hollow].kind.clone();
                for &h in &stem.heads {
                    heads[h].kind = kinds.clone();
                }
            }
            // Where a flag meets the stem, it can look like a dot.
            let s = staff.spacing;
            let end = stem.head - stem.sign * 0.9 * s;
            let right = stem.x + if beams[k].count == 0 && count > 0 { 1.2 } else { 0.2 } * s;
            occupied.push([stem.x - 0.2 * s, stem.tip.min(end), right, stem.tip.max(end)]);
            let ys = || stem.heads.iter().map(|&h| heads[h].view.1);
            occupied.push([
                stem.x - 0.25 * s,
                ys().fold(stem.tip, f32::min),
                stem.x + 0.25 * s,
                ys().fold(stem.tip, f32::max),
            ]);
            for &h in stem.heads.iter().filter(|&&h| !heads[h].manual).collect::<Vec<_>>() {
                // A half note of the other voice can also be the first note of a beamed group.
                let shared = beams[k].count > 0 && heads.iter().any(|o| o.staff == i && unison(o, &heads[h], s));
                let filled = heads[h].kind[0].value == HeadKind::Filled || shared;
                heads[h].value = if filled { 4 << count } else { 2 };
                heads[h].beam = beams[k].next;
                let p = |kind: HeadKind| heads[h].kind.iter().find(|k| k.value == kind).map_or(0.0, |k| k.p);
                let cost = |p: f32| 1 + (p < LIKELY) as u32 + (p < POSSIBLE) as u32;
                let flags = doubt.map(|n| (4 << n, 1));
                others[h] = if filled {
                    let hollow = (count == 0).then(|| (2, cost(p(HeadKind::Hollow))));
                    // A head without any hole stays black.
                    let white = 1.0 - staff.cover.mean(heads[h].view.0, heads[h].view.1, &middle);
                    let solid = !old && !staff.written && has_no_hole(heads[h].score, white, marks.coarse);
                    let hollow = hollow.filter(|_| !solid);
                    // Something else next to the stem can look like a flag.
                    let flags_only = beams[k].count == 0 && count > 0;
                    // In old prints, two flags can merge.
                    let merged = (old && flags_only && count == 1).then_some((16, 2));
                    // A single one that leaves the stem as a whole is not.
                    let certain = count == 1 && marks.is_whole_flag(stem);
                    let fewer = flags_only && !certain;
                    let fewer = fewer.then(|| (4 << (count - 1), if count > 1 { 1 } else { 3 }));
                    // Short extra beams are easy to miss.
                    let likely = beams[k].pale || odd.contains(&k);
                    let more = (beams[k].count > 0).then(|| (4 << (count + 1), if likely { 1 } else { 2 }));
                    // Or are torn off their stem.
                    let torn = (old && count == 0 && beams[k].count == 0).then_some([(8, 3), (16, 3)]);
                    let bow = beams[k].bow.then_some((4, 1));
                    let mut all: Vec<(u32, u32)> = flags
                        .into_iter()
                        .chain(bow)
                        .chain(torn.into_iter().flatten())
                        .chain(merged)
                        .chain(fewer)
                        .chain(hollow)
                        .chain(more)
                        .collect();
                    all.dedup();
                    all
                } else {
                    // Half notes have no flags, so the head may be a blurred black one.
                    let n = if old { count } else { count.max(doubt.unwrap_or(0)) };
                    let black = (n == 0).then(|| (4, cost(p(HeadKind::Filled))));
                    (n > 0).then_some((4 << n, 1)).into_iter().chain(black).collect()
                };
            }
        }
        for (h, others) in heads.iter().zip(&mut others) {
            if h.staff == i && h.stem.is_none() {
                // Broken stems are easy to miss.
                *others = vec![(2, 2)];
            }
        }
        // A stem that was missed or mistaken leaves a quarter in the middle of a beamed group. In a second voice
        // that is normal, so only the length of the measure can decide.
        for (k, stem) in stems.iter().enumerate().filter(|(k, _)| beams[*k].next) {
            let next = stems[k + 1..]
                .iter()
                .find(|s| s.sign == stem.sign && s.x - stem.x > 0.6 * staff.spacing);
            let Some(next) = next else { continue };
            let direction = heads[stem.heads[0]].stem;
            let within = |h: &NoteHead| {
                let inside = h.view.0 > stem.x && h.view.0 < next.x - 0.3 * staff.spacing;
                h.staff == i && !h.manual && h.value == 4 && h.stem.is_some() && inside
            };
            let within: Vec<usize> = (0..heads.len()).filter(|&h| within(&heads[h])).collect();
            for h in within {
                let other_voice = heads[h].stem != direction;
                others[h] = among_beamed(&others[h], other_voice, 4 << beams[k].count);
            }
        }
        // Dots that are larger than usual count only if the measure needs them.
        // Place of the head, number of dots and what they cost
        let mut tiny: Vec<usize> = Vec::new();
        let mut blurred: Vec<((f32, f32), u32, u32)> = Vec::new();
        let usual = if old { DotShape::Large } else { DotShape::Usual };
        let right_edges: Vec<((f32, f32), f32)> = stems
            .iter()
            .flat_map(|stem| {
                let right = stem.heads.iter().map(|&h| heads[h].view.0).fold(f32::MIN, f32::max);
                stem.heads.iter().map(move |&h| (h, right))
            })
            .map(|(h, right)| (heads[h].view, right))
            .collect();
        let beamed: Vec<usize> = (0..stems.len())
            .filter(|&k| beams[k].count > 0)
            .flat_map(|k| stems[k].heads.iter().copied())
            .collect();
        let written = if staff.written {
            marks.written_dots(i, heads)
        } else {
            Vec::new()
        };
        // Flags of the upper voice also hang next to a head that belongs to both voices.
        let has_flag = |k: usize| {
            let h: &NoteHead = &heads[k];
            h.staff == i && h.value >= 8 && h.stem == Some(StemDirection::Up) && !beamed.contains(&k)
        };
        let flagged: Vec<bool> = (0..heads.len())
            .map(|k| has_flag(k) || (0..heads.len()).any(|o| has_flag(o) && unison(&heads[o], &heads[k], s)))
            .collect();
        for (k, h) in heads.iter_mut().enumerate().filter(|(_, h)| h.staff == i && !h.manual) {
            if h.stem.is_none() {
                h.value = 1;
            }
            if staff.written {
                h.dots = written.contains(&k) as u32;
                continue;
            }
            let (x, y) = h.view;
            // Dots stand in a space: next to the head, or above or below the line it is on.
            let outside = !(-4..=4).contains(&h.step);
            let shifts: &[f32] = match h.step % 2 {
                0 => &[-0.5, 0.5],
                // Without a line next to them, dots of old prints are higher at times.
                _ if old && outside => &[0.0, -0.25],
                // Outside the staff, there are no lines to guide the engraver.
                _ if h.step.abs() >= 7 && !old && !staff.written && h.size < 1.0 => &[0.0, -0.15, -0.3],
                _ if h.step.abs() >= 5 && !old && !staff.written => &[0.0, -0.15],
                _ => &[0.0],
            };
            let edge = x + 0.62 * h.size * staff.spacing;
            // Dots are aligned at the right of a chord.
            let shift = right_edges
                .iter()
                .find(|r| r.0 == h.view)
                .map_or(0.0, |r| (r.1 - x).max(0.0));
            let edge = edge
                + if shift < 1.5 * staff.spacing && !old {
                    shift
                } else {
                    0.0
                };
            let find = |shape: DotShape| marks.dots(&occupied, edge, y, shifts, shape);
            let shape = match flagged[k] {
                _ if old => usual,
                _ if s < COARSE => DotShape::Small,
                true => DotShape::BehindFlag,
                false => DotShape::Clear,
            };
            h.dots = find(shape);
            // Beside a note on a ledger line, there is no staff line that would keep the dot low. Ledger lines are often
            // further apart than staff lines, so that the notes and dots are higher than expected.
            if h.dots == 0 && !old && outside && s >= COARSE {
                let shifts: &[f32] = match h.step % 2 {
                    0 if h.step > 0 => &[-0.75, -0.25],
                    0 => &[-0.75],
                    _ if h.step >= 7 => &[-0.5],
                    _ => &[],
                };
                h.dots = marks.dots(&occupied, edge, y, shifts, DotShape::Free);
            }
            if h.dots == 0 && !old {
                // A pale spot must not push out a clear dot elsewhere in the measure.
                let others = [(DotShape::Usual, 1), (DotShape::Large, 1), (DotShape::Pale, 3)];
                let mut others = others.into_iter().map(|(shape, cost)| (find(shape), cost));
                let (dots, cost) = others.find(|o| o.0 > 0).unwrap_or((0, 1));
                blurred.push((h.view, dots, cost));
                if s >= COARSE && find(DotShape::Tiny) == 1 {
                    tiny.push(k);
                }
            }
        }
        // All notes of a chord are dotted or none is.
        for stem in stems.iter().filter(|s| s.heads.len() > 1) {
            let dotted = stem.heads.iter().filter(|&&h| heads[h].dots > 0).count();
            let most = stem.heads.iter().map(|&h| heads[h].dots).max().unwrap_or(0);
            // Each of two heads that are far enough apart has its own dot.
            let steps = stem.heads.iter().map(|&h| heads[h].step);
            let apart = steps.clone().max().unwrap_or(0) - steps.min().unwrap_or(0) >= 2;
            let joined = stem.heads.iter().any(|h| beamed.contains(h));
            let digit = !old && joined && dotted == 1 && stem.heads.len() == 2 && apart;
            let dots = if 3 * dotted <= stem.heads.len() || digit {
                0
            } else {
                most
            };
            if digit {
                blurred.retain(|b| !stem.heads.iter().any(|&h| heads[h].view == b.0));
                blurred.extend(stem.heads.iter().map(|&h| (heads[h].view, most, 1)));
            }
            let dots = if stem.heads.iter().all(|h| tiny.contains(h)) {
                1
            } else {
                dots
            };
            for &h in &stem.heads {
                if !heads[h].manual {
                    heads[h].dots = dots;
                }
            }
        }
        let shared = if old {
            Vec::new()
        } else {
            dots_of_other_voice(&stems, &beams, heads, s)
        };
        for k in shared {
            for &h in stems[k].heads.iter() {
                if heads[h].manual {
                    continue;
                }
                blurred.retain(|b| b.0 != heads[h].view);
                blurred.push((heads[h].view, heads[h].dots, 1));
                heads[h].dots = 0;
            }
        }
        // A beam that is only suspected at one stem belongs to the next one as well.
        for k in (0..stems.len()).filter(|&k| beams[k].count == 0) {
            let suspected = |n: usize| {
                let near = stems[n].sign == stems[k].sign && (stems[n].x - stems[k].x).abs() < 5.0 * staff.spacing;
                let value = |&h: &usize| heads[h].value == 4 && others[h].contains(&(8, 1));
                near && beams[n].count == 0 && stems[n].heads.iter().any(value)
            };
            if (0..stems.len()).any(|n| n != k && suspected(n)) {
                for &h in stems[k].heads.iter().filter(|&&h| heads[h].value == 4) {
                    if !others[h].iter().any(|o| o.0 == 8) {
                        others[h].push((8, 2));
                    }
                }
            }
        }
        // The stem of a quarter next to a beam may be too broken to reach it.
        for k in (0..stems.len()).filter(|&k| old && beams[k].count == 0) {
            let beside = |n: usize| {
                let near = |s: &Stem| s.sign == stems[k].sign && (s.x - stems[k].x).abs() < 6.0 * staff.spacing;
                stems.get(n).is_some_and(near) && beams[n].count > 0
            };
            if k > 0 && beside(k - 1) || beside(k + 1) {
                for &h in stems[k].heads.iter().filter(|&&h| heads[h].value == 4) {
                    others[h].push((8, 2));
                }
            }
        }
        for (h, value) in shared_flags(heads, i, s).into_iter().filter(|_| !old) {
            others[h].retain(|o| o.0 != value);
            others[h].push((value, 1));
        }
        // Most often a short beam belongs to a dotted neighbor.
        let dotted = |k: usize| {
            stems
                .get(k)
                .is_some_and(|s: &Stem| s.heads.iter().any(|&h| heads[h].dots == 1))
        };
        for k in (0..stems.len()).filter(|&k| beams[k].count > 0) {
            let before = k > 0 && beams[k - 1].next && dotted(k - 1);
            if before || beams[k].next && dotted(k + 1) {
                for &h in &stems[k].heads {
                    others[h]
                        .iter_mut()
                        .filter(|o| o.0 > 4 << beams[k].count)
                        .for_each(|o| o.1 = 1);
                }
            }
        }
        // Dots can be too pale or touch something else. An eighth and a sixteenth under a beam of their own need one.
        let mut pale_dots: Vec<(f32, f32)> = Vec::new();
        for k in (0..stems.len()).filter(|&k| !old && beams[k].next && (k == 0 || !beams[k - 1].next)) {
            let pair = beams.get(k + 1).filter(|b| !b.next);
            let eighth = match pair.map(|b| (beams[k].count, b.count)) {
                Some((1, 2)) => k,
                Some((2, 1)) => k + 1,
                _ => continue,
            };
            if !dotted(eighth) {
                pale_dots.extend(stems[eighth].heads.iter().map(|&h| heads[h].view));
            }
        }
        // A short extra beam without a dotted neighbor may just be a thick place of the main beam.
        for k in (0..stems.len()).filter(|&k| beams[k].count > 1) {
            let fewer = beams[k].count - 1;
            let before = k > 0 && beams[k - 1].next;
            let joined = [(before, k.wrapping_sub(1)), (beams[k].next, k + 1)];
            let mut joined = joined.iter().filter(|j| j.0).map(|j| j.1).peekable();
            if joined.peek().is_some() && joined.all(|n| beams.get(n).is_some_and(|b| b.count <= fewer) && !dotted(n)) {
                for &h in &stems[k].heads {
                    let pale = |n: usize| {
                        stems
                            .get(n)
                            .is_some_and(|s| pale_dots.contains(&heads[s.heads[0]].view))
                    };
                    let cost = if pale(k + 1) || k > 0 && pale(k - 1) { 2 } else { 1 };
                    others[h].retain(|o| o.0 != 4 << fewer);
                    others[h].push((4 << fewer, cost));
                }
            }
        }
        // Notes of two voices at the same time often have the same value, so that one dot can stand for the other.
        let dotted: Vec<(f32, u32, u32, Option<StemDirection>)> = heads
            .iter()
            .filter(|h| h.staff == i && h.dots > 0)
            .map(|h| (h.view.0, h.value, h.dots, h.stem))
            .collect();
        let own = heads.iter_mut().zip(&others).filter(|(h, _)| h.staff == i && !h.manual);
        for (h, others) in own {
            let (value, dots) = (h.value, h.dots);
            let other = |value: u32, dots: u32, cost: u32| Alternative { value, dots, cost };
            h.alternatives = others.iter().map(|&(v, cost)| other(v, dots, cost)).collect();
            if dots > 1 {
                // Less likely than a pale flag of the short note behind it
                h.alternatives.push(other(value, dots - 1, 2));
            }
            let twin = |d: &&(f32, u32, u32, Option<StemDirection>)| {
                (d.0 - h.view.0).abs() < 0.6 * staff.spacing && d.1 == value && d.3 != h.stem
            };
            if let Some(d) = dotted.iter().find(twin).filter(|_| dots == 0) {
                h.alternatives.push(other(value, d.2, 2));
            }
            if dots == 0 && pale_dots.contains(&h.view) {
                h.alternatives.push(other(value, 1, 1));
            }
            if dots > 0 {
                // The end of a flag looks like a dot.
                let flag = value >= 8 && !h.beam && h.stem == Some(StemDirection::Up);
                let cost = if flag { 1 } else { 2 + h.beam as u32 };
                h.alternatives.push(other(value, 0, cost));
                let both = others.iter().map(|&(v, c)| other(v, 0, c + cost));
                h.alternatives.extend(both);
            }
            let (large, cost) = blurred.iter().find(|b| b.0 == h.view).map_or((0, 1), |b| (b.1, b.2));
            if large > 0 {
                h.alternatives.push(other(value, large, cost));
                let both = others.iter().map(|&(v, c)| other(v, large, c + cost));
                h.alternatives.extend(both);
            }
        }
        for (k, r) in known
            .rests
            .iter()
            .enumerate()
            .filter(|(_, r)| r.staff == i && !r.manual)
        {
            rest_dots.push((k, marks.dots_of_rest(&occupied, r, usual)));
        }
    }
    for (k, dots) in rest_dots {
        known.rests[k].dots = dots;
    }
}

/// Sets the dots of rests that are not among the `known` ones.
pub(crate) fn dots_of_rests(staves: &[CleanStaff], known: &Known, heads: &[NoteHead], rests: &mut [Rest]) {
    let usual = if known.old { DotShape::Large } else { DotShape::Usual };
    for r in rests.iter_mut().filter(|r| r.value > 2 && !r.manual) {
        let staff = &staves[r.staff];
        let bars: Vec<&Barline> = known.barlines.iter().filter(|b| b.staff == r.staff).collect();
        let marks = Marks {
            staff,
            bars: &bars,
            old: known.old,
            coarse: staff.staff.spacing_at(r.x) < COARSE,
            worn: false,
        };
        r.dots = marks.dots_of_rest(&occupied(staff, r.staff, heads, known), r, usual);
    }
}

/// Quarters whose head has a flag in the other voice, with the value there. A flag that ends at the head is hard to see, but
/// most often both voices have the same value.
fn shared_flags(heads: &[NoteHead], staff: usize, s: f32) -> Vec<(usize, u32)> {
    let own = |h: &&NoteHead| h.staff == staff;
    let flagged = |h: &NoteHead| {
        let mut others = heads.iter().filter(own).filter(|o| o.value >= 8 && !o.beam);
        others.find(|o| unison(o, h, s)).map(|o| o.value)
    };
    let quarters = heads.iter().enumerate().filter(|(_, h)| own(h) && h.value == 4);
    quarters.filter_map(|(k, h)| Some((k, flagged(h)?))).collect()
}

/// Is a black head certainly no blurred hollow one? `white`: share in its middle, which is gray in some scans.
fn has_no_hole(score: f32, white: f32, coarse: bool) -> bool {
    score >= 0.88 && white < 0.08 && !coarse || score >= 0.9 && white < if coarse { 0.05 } else { 0.12 }
}

/// Other values for a quarter in the middle of a beamed group whose notes have this value, with their cost
fn among_beamed(others: &[(u32, u32)], other_voice: bool, value: u32) -> Vec<(u32, u32)> {
    // What looks a little like its own flag is more likely than the beam of the other voice.
    if other_voice && value != 8 && others.contains(&(8, 1)) {
        vec![(8, 1), (value, 2)]
    } else {
        vec![(value, 1)]
    }
}

/// The single small note among usual ones under a beam: a sign touches its head, for instance. `edge`: ink where only
/// the usual heads are black
fn seemingly_small(stems: &[Stem], beams: &[Beams], s: f32, edge: impl Fn(usize) -> f32) -> Vec<usize> {
    const MIN_SHARE: f32 = 0.75;
    const MIN_NOTES: usize = 3;
    /// Grace notes between the others have shorter stems, which do not reach the beam.
    const MIN_LENGTH: f32 = 2.6;
    let small = |k: &usize| stems[*k].size < 1.0 && beams[*k].count > 0;
    let groups = beamed_groups(stems, beams);
    let single = groups.iter().filter(|g| g.len() >= MIN_NOTES).filter_map(|g| {
        let mut all = g.iter().copied().filter(small);
        let k = all.next().filter(|_| all.next().is_none())?;
        let least = g.iter().filter(|&&o| o != k).map(|&o| edge(o)).fold(1.0, f32::min);
        (edge(k) >= MIN_SHARE * least).then_some(k)
    });
    single
        .filter(|&k| (stems[k].head - stems[k].tip).abs() >= MIN_LENGTH * s)
        .collect()
}

/// Ink in the outermost part of a black head of the usual size, which small ones do not reach
fn edge_cover(staff: &CleanStaff, stem: &Stem, head: &NoteHead) -> f32 {
    let s = staff.spacing;
    let edge = spans((0.65 * s) as i32, |x, y| {
        let (sin, cos) = 22f32.to_radians().sin_cos();
        let (u, v) = (x * cos - y * sin, x * sin + y * cos);
        (0.82..=0.95).contains(&((u / 0.62).hypot(v / 0.46) / s))
    });
    let side = if head.stem == Some(StemDirection::Up) {
        -1.0
    } else {
        1.0
    };
    staff.cover.mean(stem.x + side * 0.55 * s, head.view.1, &edge)
}

/// Numbers of the stems under each beam, and of those without one
fn beamed_groups(stems: &[Stem], beams: &[Beams]) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for k in 0..stems.len() {
        let continued = |g: &&mut Vec<usize>| {
            let last = g[g.len() - 1];
            beams[last].next && stems[last].sign == stems[k].sign
        };
        match groups.iter_mut().rfind(continued) {
            Some(group) => group.push(k),
            None => groups.push(vec![k]),
        }
    }
    groups
}

/// Stems at the end of a beamed group that has one more beam everywhere else, where beams can merge with a staff line
fn lacking_a_beam(stems: &[Stem], beams: &[Beams]) -> Vec<usize> {
    const MIN_NOTES: usize = 4;
    let mut out = Vec::new();
    for g in beamed_groups(stems, beams).iter().filter(|g| g.len() >= MIN_NOTES) {
        for (end, others) in [(g[0], &g[1..]), (g[g.len() - 1], &g[..g.len() - 1])] {
            let count = beams[end].count;
            if count > 0 && others.iter().all(|&k| beams[k].count == count + 1) {
                out.push(end);
            }
        }
    }
    out
}

/// Beamed notes whose head also belongs to a longer note of the other voice, with a dot: it belongs to the longer one,
/// unless a neighbor under the beam is so short that it completes a dotted note. Numbers of the stems
fn dots_of_other_voice(stems: &[Stem], beams: &[Beams], heads: &[NoteHead], s: f32) -> Vec<usize> {
    let shares = |k: usize| {
        let longer = |h: &NoteHead| {
            let alone = |o: &&NoteHead| o.staff == h.staff && !o.beam && o.value < h.value && o.dots > 0;
            heads.iter().filter(alone).any(|o| unison(o, h, s))
        };
        stems[k].heads.iter().any(|&h| heads[h].dots > 0 && longer(&heads[h]))
    };
    let completed = |k: usize| {
        let more = |n: usize| beams.get(n).is_some_and(|b| b.count > beams[k].count);
        beams[k].next && more(k + 1) || k > 0 && beams[k - 1].next && more(k - 1)
    };
    let beamed = (0..stems.len()).filter(|&k| beams[k].count > 0);
    beamed.filter(|&k| shares(k) && !completed(k)).collect()
}

/// What counts as a dot.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DotShape {
    /// Beyond doubt.
    Clear,
    /// The same, behind the flag of the note.
    BehindFlag,
    /// The same, where the ends of a digit could be mistaken for it.
    Free,
    Usual,
    /// For small images, where flags end close to the head.
    Small,
    /// Larger, as in blurred images and old prints.
    Large,
    /// Too pale, but with nothing around it. It only counts if the measure needs it.
    Pale,
    /// As small as those of small notes, with nothing around it. It only counts if all heads of a chord have one.
    Tiny,
}

/// Boxes (x0, y0, x1, y1) of the known symbols in the straightened staff. No dots are searched there.
fn occupied(staff: &CleanStaff, index: usize, heads: &[NoteHead], known: &Known) -> Vec<[f32; 4]> {
    let s = staff.spacing;
    let heads = heads.iter().filter(|h| h.staff == index).map(|h| {
        let (w, d) = (0.75 * h.size * s, (0.5 * h.size + 0.12) * s);
        [h.view.0 - w, h.view.1 - d, h.view.0 + w, h.view.1 + d]
    });
    // The foot of a flat right before it looks like a dot.
    let signs = known.accidentals.iter().filter(|a| a.staff == index);
    let signs = signs.map(|a| [a.view[0] - 0.3 * s, a.view[1], a.view[2], a.view[3]]);
    let rests = known.rests.iter().filter(|r| r.staff == index).map(|r| {
        let h = r.half_height * r.view_half_width / r.half_width;
        let (x, y) = r.view;
        [x - r.view_half_width, y - h, x + r.view_half_width, y + h]
    });
    heads.chain(signs).chain(rests).collect()
}

/// Stem with the heads on it, in the straightened staff.
#[derive(Clone)]
struct Stem {
    x: f32,
    /// Free end.
    tip: f32,
    /// Closest head to the free end.
    head: f32,
    /// Direction from the tip to the heads: 1 = down.
    sign: f32,
    size: f32,
    /// See [`NoteHead::small`].
    small: bool,
    /// Does the head belong to another voice as well? It can be one of small notes then, although the head has the usual size.
    shared: bool,
    heads: Vec<usize>,
}

impl Stem {
    fn is_small(&self) -> bool {
        self.size < 0.9
    }
    /// Can the other stem be the neighbor at a beam? `s`: staff spacing.
    fn may_share_beam(&self, other: &Stem, s: f32) -> bool {
        // Small notes can form a voice of their own above the others.
        let same_voice = self.is_small() == other.is_small() || (self.tip - other.tip).abs() < 2.5 * s;
        self.sign == other.sign && (other.x - self.x).abs() > 0.6 * s && same_voice
    }
}

/// What seemed to prolong a stem beyond its beam or flag does not belong to it.
fn shorten_stems(staff: &CleanStaff, stems: &[Stem], beams: &[Beams], heads: &mut [NoteHead]) {
    const MIN_BEYOND: f32 = 0.6;
    const PLAY: f32 = 0.5;
    const MAX_SLOPE: f32 = 0.3;
    const MAX_AWAY: f32 = 6.0;
    let s = staff.spacing;
    // A gap in the stem of a beamed note is not its end. The stems beside it are longer then.
    let is_end = |k: &usize| {
        let stem = &stems[*k];
        let shares = |o: &usize| stems[*o].may_share_beam(stem, s);
        let longer = |o: usize| {
            let (other, away) = (&stems[o], (stems[o].x - stem.x).abs());
            let beyond = stem.sign * (stem.tip - other.tip);
            beams[o].count > 0 && away < MAX_AWAY * s && beyond > PLAY * s + MAX_SLOPE * away
        };
        let sides = [(0..*k).rev().find(shares), (*k + 1..stems.len()).find(shares)];
        !sides.into_iter().flatten().any(longer)
    };
    for stem in (0..stems.len()).filter(is_end).map(|k| &stems[k]) {
        for &h in &stem.heads {
            let head = &mut heads[h];
            let Some((x, tip)) = head.tip.filter(|_| !head.manual) else {
                continue;
            };
            if stem.sign * (stem.tip - tip) >= MIN_BEYOND * s {
                head.tip = Some((x, stem.tip));
                head.stem_end = Some(staff.geometry.to_page(x, stem.tip));
            }
        }
    }
}

/// Stems of the staff from left to right.
fn stems(staff: &CleanStaff, index: usize, heads: &[NoteHead]) -> Vec<Stem> {
    let mut out: Vec<Stem> = Vec::new();
    for (i, h) in heads.iter().enumerate().filter(|(_, h)| h.staff == index) {
        let (Some(direction), Some((x, tip))) = (h.stem, h.tip) else {
            continue;
        };
        let sign = if direction == StemDirection::Up { 1.0 } else { -1.0 };
        let same = |s: &&mut Stem| s.sign == sign && (s.x - x).abs() < 0.3 * staff.spacing && (s.tip - tip).abs() < 1.0;
        match out.iter_mut().find(same) {
            Some(s) => {
                s.heads.push(i);
                s.size = s.size.max(h.size);
                if (h.view.1 - tip).abs() < (s.head - tip).abs() {
                    s.head = h.view.1;
                }
            }
            None => out.push(Stem {
                x,
                tip,
                head: h.view.1,
                sign,
                size: h.size,
                small: h.small,
                shared: heads
                    .iter()
                    .any(|o| o.stem != h.stem && o.stem.is_some() && unison(o, h, staff.spacing)),
                heads: vec![i],
            }),
        }
    }
    out.sort_by(|a, b| a.x.total_cmp(&b.x));
    out
}

#[derive(Clone, Copy, Default)]
struct Beams {
    count: u32,
    /// Number without the short extra beams, which are easy to mistake.
    doubt: Option<u32>,
    /// Row of the outermost one at the stem
    at: Option<f32>,
    /// Is there a beam to the next stem?
    next: bool,
    /// It may be a slur.
    bow: bool,
    /// There are traces of one more beam.
    pale: bool,
}

/// Square term of the parabola that fits the points best.
fn bend(points: &[(f32, f32)]) -> f32 {
    let n = points.len() as f32;
    if points.len() < 6 {
        return 0.0;
    }
    let mean = |f: &dyn Fn(&(f32, f32)) -> f32| points.iter().map(f).sum::<f32>() / n;
    let center = mean(&|p| p.0);
    let width = mean(&|p| (p.0 - center).powi(2)).sqrt().max(1.0);
    // With x scaled, the sums stay small.
    let u = |p: &(f32, f32)| (p.0 - center) / width;
    let (u3, u4) = (mean(&|p| u(p).powi(3)), mean(&|p| u(p).powi(4)));
    let (y, uy) = (mean(&|p| p.1), mean(&|p| u(p) * p.1));
    // u² without its part along 1 and u
    let rest = |p: &(f32, f32)| u(p).powi(2) - 1.0 - u3 * u(p);
    let norm = u4 - 1.0 - u3 * u3;
    let along = mean(&|p| rest(p) * (p.1 - y - uy * u(p)));
    along / norm.max(1e-3) / (width * width)
}

/// Area around a pixel that includes a few of the white dots.
const DOTTED: [Span; 3] = [
    Span { dy: -1, x0: -3, x1: 4 },
    Span { dy: 0, x0: -3, x1: 4 },
    Span { dy: 1, x0: -3, x1: 4 },
];
/// Copies of small photos are grainy, so beams are only dark on average.
const GRAINY: [Span; 1] = [Span { dy: 0, x0: -3, x1: 4 }];
const DARK_DOTTED: f32 = 0.5;
/// Of a pale outer beam in a small photo, compared to the one that was found
const MIN_OUTER_INK: f32 = 0.75;

struct Marks<'a> {
    staff: &'a CleanStaff,
    bars: &'a [&'a Barline],
    /// Black areas of old prints are full of small white dots.
    old: bool,
    /// The image has only a few pixels between the staff lines.
    coarse: bool,
    /// Worn copies have pale stems.
    worn: bool,
}

impl Marks<'_> {
    /// Extends stems to the beam that starts at a neighbor.
    fn follow_beams(&self, stems: &mut [Stem]) {
        const MAX_LENGTH: f32 = 8.0;
        const MAX_SLOPE: f32 = 0.25;
        /// How far the stem may be from the beam.
        const REACH: f32 = 2.5;
        let s = self.staff.spacing;
        let n = stems.len();
        let pairs = (1..n).map(|i| (i - 1, i)).chain((1..n).rev().map(|i| (i, i - 1)));
        for (from, to) in pairs.collect::<Vec<_>>() {
            let (a, b) = (&stems[from], &stems[to]);
            let length = (a.x - b.x).abs();
            if a.sign != b.sign || length < 0.6 * s || length > MAX_LENGTH * s {
                continue;
            }
            let half = a.sign * 0.5 * BEAM * s;
            let start = (a.x, a.tip + half);
            let steps = (MAX_SLOPE * length) as i32;
            // The straightest band first
            let mut slopes: Vec<i32> = (-steps..=steps).collect();
            slopes.sort_by_key(|d| d.abs());
            let end = slopes
                .into_iter()
                .map(|d| start.1 + d as f32)
                .find(|&y| self.is_band(start, (b.x, y), a.size));
            let Some(y) = end else { continue };
            let tip = y - half;
            // Outwards from the end of the stem that was found, and away from the head.
            let missing = b.sign * (b.tip - tip);
            if (0.3 * s..REACH * s).contains(&missing) && b.sign * (b.head - tip) > 1.5 * s {
                stems[to].tip = tip;
            }
        }
    }

    /// Lyrics or the notes of another staff can seem to prolong a stem beyond its beam. The neighbor shows where it ends.
    fn end_at_beams(&self, stems: &mut [Stem]) {
        const MAX_LENGTH: f32 = 10.0;
        const MAX_SLOPE: f32 = 0.3;
        const MIN_BEYOND: f32 = 0.6;
        let s = self.staff.spacing;
        let near = |stems: &[Stem], i: usize, right: bool| {
            let a = &stems[i];
            let fits = |k: &usize| a.may_share_beam(&stems[*k], s);
            let k = if right {
                (i + 1..stems.len()).find(fits)
            } else {
                (0..i).rev().find(fits)
            };
            k.filter(|&k| (stems[k].x - a.x).abs() < MAX_LENGTH * s)
        };
        let n = stems.len();
        for (from, right) in (0..n).map(|i| (i, true)).chain((0..n).rev().map(|i| (i, false))) {
            let Some(to) = near(stems, from, right) else { continue };
            let (a, b) = (&stems[from], &stems[to]);
            let (left, last) = if right { (a, b) } else { (b, a) };
            if self.bars.iter().any(|m| m.u0 > left.x && m.u1 < last.x)
                || self.levels((left.x, left.tip), (last.x, last.tip), a.sign, a.size).0 > 0
            {
                continue;
            }
            let half = self.offset(0, a.size) * a.sign;
            let beyond = MIN_BEYOND * s;
            let steps = (MAX_SLOPE * (a.x - b.x).abs()) as i32;
            let margin = if right { 0.2 } else { -0.2 } * s;
            // The straightest band first
            let mut slopes: Vec<i32> = (-steps..=steps).collect();
            slopes.sort_by_key(|d| d.abs());
            let found = slopes.into_iter().find_map(|d| {
                let tip = a.tip + d as f32;
                let fits = a.sign * (tip - b.tip) >= beyond && a.sign * (b.head - tip) > 1.5 * s;
                let at = |x: f32| a.tip + half + d as f32 * (x - a.x) / (b.x - a.x);
                let (x0, x1) = (a.x + margin, b.x - margin);
                (fits && self.is_band((x0, at(x0)), (x1, at(x1)), a.size)).then_some(tip)
            });
            if let Some(tip) = found {
                stems[to].tip = tip;
            }
        }
    }

    /// The last part of a stem can be so pale that it seems to end before the beam that starts at its neighbor.
    fn go_on_to_beams(&self, stems: &mut [Stem]) {
        const MAX_LENGTH: f32 = 10.0;
        const MAX_SLOPE: f32 = 0.3;
        const MISSING: std::ops::Range<f32> = 0.3..1.2;
        /// Ink in each row of the pale part
        const MIN_TRACE: f32 = 0.12;
        /// And how much of it can be without any
        const MAX_BARE: f32 = 0.15;
        let s = self.staff.spacing;
        let n = stems.len();
        for (from, right) in (0..n).map(|i| (i, true)).chain((0..n).rev().map(|i| (i, false))) {
            let fits = |k: &usize| stems[from].may_share_beam(&stems[*k], s);
            let to = if right {
                (from + 1..n).find(fits)
            } else {
                (0..from).rev().find(fits)
            };
            let Some(to) = to else { continue };
            let (a, b) = (&stems[from], &stems[to]);
            let (left, last) = if right { (a, b) } else { (b, a) };
            let length = b.x - a.x;
            if length.abs() > MAX_LENGTH * s
                || a.is_small() != b.is_small()
                || self.bars.iter().any(|m| m.u0 > left.x && m.u1 < last.x)
                || self.levels((left.x, left.tip), (last.x, last.tip), a.sign, a.size).0 > 0
            {
                continue;
            }
            let half = self.offset(0, a.size) * a.sign;
            let out = length.signum() * s;
            let pale = |end: f32| {
                let cover = &self.staff.cover;
                let ink = |y: i32, d: i32| cover.at((b.x as i32 + d).max(0) as usize, y.max(0) as usize);
                let rows = end.min(b.tip) as i32..end.max(b.tip) as i32;
                let bare = |y: &i32| !(-2..=2).any(|d| ink(*y, d) >= MIN_TRACE);
                rows.filter(bare).count() as f32 <= MAX_BARE * s
            };
            let beam = |(shift, rise): (i32, i32)| {
                let start = a.tip + half + shift as f32 * 0.08 * s;
                let at = |x: f32| start + rise as f32 * (x - a.x) / length;
                let band = |x0: f32, x1: f32| self.is_band((x0, at(x0)), (x1, at(x1)), a.size);
                let tip = at(b.x) - half;
                let missing = MISSING.contains(&(b.sign * (b.tip - tip) / s));
                // It ends at both stems, unlike a staff line.
                let ends = || !band(a.x - out, a.x - 0.3 * out) && !band(b.x + 0.3 * out, b.x + out);
                let found = missing && band(a.x + 0.2 * out, b.x - 0.2 * out) && ends() && pale(tip);
                found.then_some(tip)
            };
            let steps = (MAX_SLOPE * length.abs()) as i32;
            // The straightest band first
            let mut slopes: Vec<i32> = (-steps..=steps).collect();
            slopes.sort_by_key(|d| d.abs());
            let places = slopes.into_iter().flat_map(|d| (-2..=2).map(move |k| (k, d)));
            if let Some(tip) = places.into_iter().find_map(beam) {
                stems[to].tip = tip;
            }
        }
    }

    /// In small photos and worn copies, thin stems can be dotted lines that seem to end far from their beam. But the beam
    /// itself is clear and ends exactly at the two stems.
    fn reach_ends_of_beams(&self, stems: &mut [Stem]) {
        const MAX_LENGTH: f32 = 8.0;
        const MAX_SLOPE: f32 = 0.3;
        /// Distance between the head and the outer edge of the beam
        const STEM: std::ops::Range<f32> = 2.0..5.5;
        /// How much longer than it seems a stem can be
        const MISSING: std::ops::Range<f32> = -0.3..3.0;
        /// Share of the rows of the missing part with some ink
        const MIN_ROWS: f32 = 0.45;
        const MIN_TRACE: f32 = 0.15;
        const MAX_BESIDE: f32 = 0.3;
        let s = self.staff.spacing;
        let n = stems.len();
        for i in 0..n {
            let Some(j) = (i + 1..n).find(|&j| stems[i].may_share_beam(&stems[j], s)) else {
                continue;
            };
            let (a, b) = (&stems[i], &stems[j]);
            let length = b.x - a.x;
            if length > MAX_LENGTH * s
                || a.is_small()
                || b.is_small()
                || self.bars.iter().any(|m| m.u0 > a.x && m.u1 < b.x)
                || self.levels((a.x, a.tip), (b.x, b.tip), a.sign, a.size).0 > 0
            {
                continue;
            }
            let half = self.offset(0, a.size) * a.sign;
            let missing = |m: &Stem, tip: f32| m.sign * (m.tip - tip) / s;
            let fits = |m: &Stem, tip: f32| {
                STEM.contains(&(m.sign * (m.head - tip) / s)) && MISSING.contains(&missing(m, tip))
            };
            let traced = |m: &Stem, tip: f32| {
                let cover = &self.staff.cover;
                let inside = |y: &i32| (0..cover.height() as i32).contains(y) && cover.known(*y as usize);
                let rows: Vec<i32> = (tip.min(m.tip) as i32..tip.max(m.tip) as i32).filter(inside).collect();
                let ink =
                    |y: i32, d: i32| cover.at(((m.x as i32 + d).max(0) as usize).min(cover.width() - 1), y as usize);
                let dark = rows
                    .iter()
                    .filter(|&&y| (-3..=3).any(|d| ink(y, d) >= MIN_TRACE))
                    .count();
                dark as f32 >= MIN_ROWS * rows.len() as f32
            };
            let beam = |(shift, rise): (i32, i32)| {
                let start = a.head - a.sign * (STEM.start * s + shift as f32 * 0.1 * s) + half;
                let at = |x: f32| start + rise as f32 * (x - a.x) / length;
                let (ta, tb) = (at(a.x) - half, at(b.x) - half);
                if !fits(a, ta) || !fits(b, tb) {
                    return None;
                }
                let (x0, x1) = (a.x + 0.2 * s, b.x - 0.2 * s);
                let band = self.is_band((x0, at(x0)), (x1, at(x1)), a.size);
                let paper = |x0: f32, x1: f32| {
                    let rows = [-0.1, 0.0, 0.1].map(|d| floor(at((x0 + x1) / 2.0) + d * s));
                    let ink = rows.iter().map(|&y| self.ink_in_row(x0..x1, y));
                    ink.sum::<f32>() / 3.0 <= MAX_BESIDE
                };
                let ends = || paper(a.x - 0.8 * s, a.x - 0.35 * s) && paper(b.x + 0.35 * s, b.x + 0.8 * s);
                let found = band && ends() && self.is_thick((x0, x1), (at(x0), at(x1)));
                let cost = missing(a, ta).abs() + missing(b, tb).abs() + rise.abs() as f32 / s;
                (found && traced(a, ta) && traced(b, tb)).then_some((cost, ta, tb))
            };
            let steps = (MAX_SLOPE * length / 2.0) as i32;
            let shifts = 0..=((STEM.end - STEM.start) * 10.0) as i32;
            let places = shifts.flat_map(|k| (-steps..=steps).map(move |d| (k, 2 * d)));
            let best = places.filter_map(beam).min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, ta, tb)) = best {
                (stems[i].tip, stems[j].tip) = (ta, tb);
            }
        }
    }

    /// Stems of old prints often end a little before their beam.
    fn reach_beam(&self, stem: &mut Stem) {
        const REACH: f32 = 1.1;
        const WIDTH: f32 = 1.3;
        let s = self.staff.spacing;
        let band = |d: i32| {
            let y = stem.tip - stem.sign * d as f32;
            let side = |w: f32| self.is_band((stem.x, y), (stem.x + w * s, y), stem.size);
            side(WIDTH) || side(-WIDTH)
        };
        let Some(first) = (0..=(REACH * s) as i32).find(|&d| band(d)) else {
            return;
        };
        let last = (first..first + (2.0 * BEAM * s) as i32).take_while(|&d| band(d)).last();
        stem.tip -= stem.sign * (last.unwrap_or(first) as f32 + 0.3 * BEAM * stem.size * s);
    }

    fn beams(&self, stems: &[Stem]) -> Vec<Beams> {
        const MAX_LENGTH: f32 = 16.0;
        let s = self.staff.spacing;
        let mut out = vec![Beams::default(); stems.len()];
        // Beams on the left and right side of each stem: number, slope and distance of the first one from the tip.
        let mut sides = vec![[(0u32, 0.0f32, 0.0f32); 2]; stems.len()];
        // Stems connected by a beam.
        let mut links: Vec<(usize, usize)> = Vec::new();
        for i in 0..stems.len() {
            let a = &stems[i];
            let next = (i + 1..stems.len()).find(|&j| a.may_share_beam(&stems[j], s));
            // Grace notes can stand between two notes under a beam.
            let same_size = |j: &usize| a.is_small() == stems[*j].is_small() && a.may_share_beam(&stems[*j], s);
            let beyond = next
                .and_then(|n| (n..stems.len()).find(same_size))
                .filter(|&j| Some(j) != next);
            let beam_to = |j: usize| {
                let b = &stems[j];
                let crosses = self.bars.iter().any(|m| m.u0 > a.x && m.u1 < b.x);
                if crosses || b.x - a.x > MAX_LENGTH * s {
                    return None;
                }
                let levels = self.levels((a.x, a.tip), (b.x, b.tip), a.sign, a.size);
                (levels.0 > 0).then_some((j, levels))
            };
            if let Some((j, (n, ya, yb))) = next.into_iter().chain(beyond).find_map(beam_to) {
                let b = &stems[j];
                let slope = (yb - ya) / (b.x - a.x);
                sides[i][1] = (n, slope, a.sign * (ya - a.tip));
                sides[j][0] = (n, slope, b.sign * (yb - b.tip));
                out[i].next = true;
                links.push((i, j));
                if self.coarse && self.has_pale_beam((a.x, ya), (b.x, yb), n, a) {
                    (out[i].pale, out[j].pale) = (true, true);
                }
            }
        }
        if self.coarse {
            self.close_gaps(stems, &mut links, &mut sides, &mut out);
        }
        if self.old {
            /// A slur gets thinner towards its ends.
            const THIN: f32 = 0.8;
            // A slur below the stems goes on beyond both of the two notes that it seems to connect.
            let slur = |&(i, j): &(usize, usize)| {
                let (n, slope, start) = sides[i][1];
                let (a, b) = (&stems[i], &stems[j]);
                let y = a.tip + a.sign * start;
                let goes_on = |from: f32, to: f32| {
                    let at = |x: f32, d: i32| (x, y + slope * (x - a.x) + 0.04 * d as f32 * s);
                    (-8..=8).any(|d| self.is_band(at(from, d), at(to, d), THIN * a.size))
                };
                let alone = n == 1 && sides[i][0].0 == 0 && sides[j][1].0 == 0;
                alone && goes_on(a.x - 1.2 * s, a.x - 0.3 * s) && goes_on(b.x + 0.3 * s, b.x + 1.2 * s)
            };
            let slurs: Vec<(usize, usize)> = links.iter().copied().filter(slur).collect();
            for &(i, j) in &slurs {
                (sides[i][1], sides[j][0]) = Default::default();
                out[i].next = false;
            }
            links.retain(|l| !slurs.contains(l));
        }
        if self.coarse {
            self.with_outer_beams(stems, &links, &mut sides);
        }
        self.without_slurs(stems, &links, &mut sides);
        if self.staff.written {
            self.mark_bows(stems, &links, &sides, &mut out);
        }
        for (i, stem) in stems.iter().enumerate() {
            let [(left, left_slope, left_start), (right, right_slope, right_start)] = sides[i];
            let mut count = left.max(right);
            // Short extra beams reach only a little to one side.
            // A stem can seem to go on beyond the beam, for instance into a slur.
            let start = if left >= right { left_start } else { right_start };
            // In small images the outermost beam is often too pale, and the one that was found is the second. But then the stems
            // beside it reach beyond it, too. At a single one, it is a slur that ends there.
            let first = self.offset(0, stem.size);
            let is_deep = |start: f32| start > first + 0.5 * BEAM_DISTANCE * stem.size * s;
            let is_beside =
                |&(a, b): &(usize, usize)| a == i && !is_deep(sides[b][0].2) || b == i && !is_deep(sides[a][1].2);
            let at_slur = is_deep(start) && links.iter().any(is_beside);
            // Two stems beside each other can go on into the same slur, which has less ink than a beam.
            let has_outer = |&(a, b): &(usize, usize)| {
                let y = |k: usize, start: f32| stems[k].tip + stems[k].sign * start;
                let (ya, yb) = (y(a, sides[a][1].2), y(b, sides[b][0].2));
                let away = stem.sign * BEAM_DISTANCE * stem.size * s;
                let (xa, xb) = (stems[a].x + 0.2 * s, stems[b].x - 0.2 * s);
                let ink = |d: f32| self.ink_around((xa, ya - d), (xb, yb - d));
                (a == i || b == i) && ink(away) >= MIN_OUTER_INK * ink(0.0)
            };
            let outer = is_deep(start) && !at_slur && links.iter().any(has_outer);
            let start = if self.coarse && (count == 0 || outer) {
                first
            } else {
                start
            };
            let mut last = start + count.saturating_sub(1) as f32 * BEAM_DISTANCE * stem.size * s;
            let printed = !self.old && !self.staff.written;
            // The head at the end of a short stem is not a beam.
            let room = (stem.head - stem.tip).abs() - 0.75 * stem.size * s;
            while count > 0 && (count as usize) < MAX_BEAMS {
                let hook = |side: f32, slope: f32| {
                    let (x0, x1) = (stem.x + side * 0.2 * s, stem.x + side * 0.7 * s * stem.size);
                    let at = |x: f32, d: f32| stem.tip + stem.sign * d + slope * (x - stem.x);
                    let band = |d: &f32| {
                        let is_band = self.is_band((x0, at(x0, *d)), (x1, at(x1, *d)), stem.size);
                        *d < room
                            && is_band
                            && !self.is_staff_line((x0, at(x0, *d)), (x1, at(x1, *d)))
                            && !(printed && self.is_line_beside(x0.min(x1)..x0.max(x1), at(x0, *d), at(x0, start)))
                    };
                    let next = last + BEAM_DISTANCE * stem.size * s;
                    let step = |i: i32| next + i as f32 * 0.06 * s;
                    // Thick beams are further apart, but then the space between them has to be visible.
                    let free = |d: f32| {
                        let x = (x0 + x1) / 2.0;
                        let rows = (last as i32..d as i32).map(|d| at(x, d as f32).max(0.0) as usize);
                        rows.filter(|&y| self.staff.cover.known(y) && y < self.staff.cover.height())
                            .any(|y| self.staff.cover.at(x as usize, y) < DARK)
                    };
                    let far = || (4..=8).map(step).find(|d| band(d) && free(*d));
                    // A single thick beam is not as thick as two.
                    let thick = || {
                        let x = (x0 + x1) / 2.0;
                        let row = |d: i32| at(x, d as f32).max(0.0) as usize;
                        let cover = &self.staff.cover;
                        let inside = |d: &i32| row(*d) < cover.height();
                        let dark = |d: &i32| !cover.known(row(*d)) || cover.at(x as usize, row(*d)) >= DARK;
                        let run = (start as i32..(2.0 * s) as i32).take_while(|d| inside(d) && dark(d));
                        let end = run.filter(|&d| cover.known(row(d))).last().unwrap_or(0);
                        let hidden = inside(&(end + 1)) && !cover.known(row(end + 1));
                        // Two beams would reach beyond a line that begins right below one.
                        let after = (end + 1..(2.0 * s) as i32).find(|&d| inside(&d) && cover.known(row(d)));
                        let ends = after.is_some_and(|d| !dark(&d) && (d as f32) < 1.3 * stem.size * s);
                        let min = if hidden && !ends { 0.88 } else { 0.95 };
                        end as f32 >= min * stem.size * s
                    };
                    // The thick beams of old prints look like two if the space between them does not have to be visible.
                    let near = (-3..=3)
                        .map(step)
                        .find(|d| band(d) && (free(*d) || !self.old && !self.coarse && (count > 1 || thick())));
                    near.or_else(far)
                };
                let left = (left > 0).then(|| hook(-1.0, left_slope)).flatten();
                let Some(d) = left.or_else(|| (right > 0).then(|| hook(1.0, right_slope)).flatten()) else {
                    break;
                };
                last = d;
                count += 1;
            }
            out[i].count = count;
            out[i].at = (count > 0).then_some(stem.tip + stem.sign * start);
            out[i].doubt = Some(left.max(right)).filter(|&n| n < count);
        }
        out
    }

    /// Beside a part of a beam, a dark staff line is one more part of it if the ink is the same: in a gap between two parts, and
    /// below a part that has fewer beams than its neighbor.
    fn close_gaps(
        &self,
        stems: &[Stem],
        links: &mut Vec<(usize, usize)>,
        sides: &mut [[(u32, f32, f32); 2]],
        out: &mut [Beams],
    ) {
        const MIN_INK: f32 = 0.85;
        const MAX_BEND: f32 = 0.3;
        let s = self.staff.spacing;
        let between = |i: usize, j: usize| {
            let (a, b) = (&stems[i], &stems[j]);
            let (n, ya, yb) = self.levels_or_lines((a.x, a.tip), (b.x, b.tip), a.sign, a.size);
            let slope = (yb - ya) / (b.x - a.x);
            let sides = [(n, slope, a.sign * (ya - a.tip)), (n, slope, b.sign * (yb - b.tip))];
            (n > 0).then_some(sides)
        };
        // Ink around the beam number `k` between two stems
        let ink = |(i, j): (usize, usize), sides: [(u32, f32, f32); 2], k: u32| {
            let (a, b) = (&stems[i], &stems[j]);
            let y = |stem: &Stem, side: (u32, f32, f32)| {
                stem.tip + stem.sign * (side.2 + k as f32 * BEAM_DISTANCE * stem.size * s)
            };
            self.ink_around((a.x + 0.2 * s, y(a, sides[0])), (b.x - 0.2 * s, y(b, sides[1])))
        };
        let known = links.clone();
        for (&left, &right) in known.iter().zip(known.iter().skip(1)) {
            let (i, j) = (left.1, right.0);
            let same_beam = (i + 1..=j).filter(|&m| stems[i].may_share_beam(&stems[m], s));
            let chain: Vec<usize> = std::iter::once(i).chain(same_beam).collect();
            if j <= i || chain.last() != Some(&j) {
                continue;
            }
            let gaps: Option<Vec<_>> = chain.windows(2).map(|w| between(w[0], w[1])).collect();
            let Some(gaps) = gaps else { continue };
            let beside = [left, right].map(|l| ink(l, [sides[l.0][1], sides[l.1][0]], 0));
            let min_ink = MIN_INK * beside[0].min(beside[1]);
            let starts = std::iter::once(sides[i][0].2).chain(gaps.iter().map(|g| g[1].2));
            let ends = gaps.iter().map(|g| g[0].2).chain([sides[j][1].2]);
            let straight = starts.zip(ends).all(|(a, b)| (a - b).abs() < MAX_BEND * s);
            let pairs = || chain.windows(2).map(|w| (w[0], w[1])).zip(&gaps);
            if straight && pairs().all(|(l, &g)| ink(l, g, 0) >= min_ink) {
                for ((i, j), g) in pairs() {
                    (sides[i][1], sides[j][0]) = (g[0], g[1]);
                    out[i].next = true;
                    links.push((i, j));
                }
            }
        }
        links.sort_unstable();
        for &(i, j) in links.iter() {
            let n = sides[i][1].0;
            let beside = links.iter().filter(|l| l.1 == i || l.0 == j);
            let more = beside.filter(|l| sides[l.0][1].0 > n).copied().collect::<Vec<_>>();
            let own = between(i, j).filter(|own| own[0].0 > n && !more.is_empty());
            if let Some(own) = own
                && more
                    .iter()
                    .all(|&l| ink((i, j), own, n) >= MIN_INK * ink(l, [sides[l.0][1], sides[l.1][0]], n))
            {
                (sides[i][1], sides[j][0]) = (own[0], own[1]);
            }
        }
    }

    /// Mean ink per column in the rows around a band
    fn ink_around(&self, a: (f32, f32), b: (f32, f32)) -> f32 {
        const REACH: f32 = 0.4;
        let reach = (REACH * self.staff.spacing) as i32;
        let columns = a.0 as i32..b.0 as i32;
        let slope = (b.1 - a.1) / (b.0 - a.0).max(1.0);
        let row = |x: i32| {
            let y = floor(a.1 + slope * (x as f32 - a.0));
            (-reach..=reach).map(move |d| self.staff.cover.mean_all(x, y + d, &GRAINY))
        };
        columns.clone().flat_map(row).sum::<f32>() / columns.len().max(1) as f32
    }

    /// By hand, a slur can run along the ends of the stems. Unlike most beams it bends towards the heads.
    fn mark_bows(&self, stems: &[Stem], links: &[(usize, usize)], sides: &[[(u32, f32, f32); 2]], out: &mut [Beams]) {
        const MIN_BEND: f32 = 0.1;
        let s = self.staff.spacing;
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for &(i, j) in links {
            match groups.iter_mut().find(|g| g.last() == Some(&i)) {
                Some(g) => g.push(j),
                None => groups.push(vec![i, j]),
            }
        }
        for g in groups.iter().filter(|g| g.len() > 2) {
            let (a, b) = (&stems[g[0]], &stems[g[g.len() - 1]]);
            let start = |k: usize| sides[k].iter().find(|b| b.0 > 0).map_or(0.0, |b| b.2);
            let (ya, yb) = (a.tip + a.sign * start(g[0]), b.tip + b.sign * start(g[g.len() - 1]));
            // How far the middle of the stroke is from a straight line in each column without a stem
            let off = |x: usize| {
                let x = x as f32;
                if g.iter().any(|&k| (stems[k].x - x).abs() < 0.3 * s) {
                    return None;
                }
                let line = ya + (yb - ya) * (x - a.x) / (b.x - a.x);
                let ink = |d: &i32| self.staff.cover.at(x as usize, (line + *d as f32).max(0.0) as usize) >= DARK;
                let near = (0.6 * s) as i32;
                let first = (0..=near).flat_map(|d| [d, -d]).find(ink)?;
                let (mut top, mut bottom) = (first, first);
                while bottom - top < s as i32 && ink(&(top - 1)) {
                    top -= 1;
                }
                while bottom - top < s as i32 && ink(&(bottom + 1)) {
                    bottom += 1;
                }
                Some((x, (top + bottom) as f32 / 2.0))
            };
            let points: Vec<(f32, f32)> = (a.x as usize..b.x as usize).filter_map(off).collect();
            let bend = -a.sign * bend(&points) * (b.x - a.x).powi(2) / 4.0;
            if bend > MIN_BEND * s && g.iter().all(|&k| sides[k].iter().all(|b| b.0 < 2)) {
                g.iter().for_each(|&k| out[k].bow = true);
            }
        }
    }

    /// Is there ink of a beam all the way from a stem, where it is at `y`, to another one? `count`: number of beams there
    fn is_joined(&self, from: &Stem, y: Option<f32>, to: &Stem, count: u32) -> bool {
        /// Rows with ink outside of the staff lines in nearly every column, and in half of them
        const MIN_ROWS: f32 = 0.08;
        const MIN_USUAL: f32 = 0.13;
        /// The thick staff lines of old prints reach a little beyond their rows.
        const MIN_OLD: f32 = 0.18;
        const MAX_ROWS: f32 = 0.45;
        const MIN_SHARE: f32 = 0.85;
        /// How far the end of the stem can be from the beam, towards the head and beyond it
        const REACH: std::ops::Range<f32> = -0.5..1.9;
        let (s, cover) = (self.staff.spacing, &self.staff.cover);
        let side = (to.x - from.x).signum();
        // Several beams can touch the same staff line.
        let max_rows = (BEAM + MAX_ROWS + (count - 1) as f32 * BEAM_DISTANCE) * s;
        // Ink that touches a row. Nothing is known about the rows of the staff lines, so they only connect the others.
        let run = |x: i32, y: f32| -> Option<(f32, f32)> {
            let inside = |y: i32| x >= 0 && (x as usize) < cover.width() && y >= 0 && (y as usize) < cover.height();
            let known = |y: i32| cover.known(y as usize);
            let dark = |y: i32| inside(y) && (!known(y) || cover.at(x as usize, y as usize) >= DARK);
            let start = [0, 1, -1, 2, -2, 3, -3]
                .iter()
                .map(|d| y as i32 + d)
                .find(|&y| dark(y))?;
            let up = (0..).map(|d| start - d).take_while(|&y| dark(y));
            let down = (1..).map(|d| start + d).take_while(|&y| dark(y));
            let (mut n, mut sum) = (0.0, 0.0);
            for y in up.chain(down) {
                if known(y) {
                    (n, sum) = (n + 1.0, sum + y as f32);
                }
            }
            (n > 0.0).then(|| (n, sum / n))
        };
        let follow = |start: f32| {
            let (mut y, mut good, mut usual) = (start, 0, 0);
            let n = ((to.x - from.x).abs() - 0.4 * s) as i32;
            for d in 0..n {
                let x = from.x + side * (0.2 * s + d as f32);
                if let Some((rows, middle)) = run(x as i32, y).filter(|r| r.0 <= max_rows) {
                    good += (rows >= MIN_ROWS * s) as i32;
                    usual += (rows >= if self.old { MIN_OLD } else { MIN_USUAL } * s) as i32;
                    y += (middle - y).clamp(-1.0, 1.0);
                }
            }
            let gap = from.sign * (to.tip - y);
            let fits = good as f32 >= MIN_SHARE * n as f32 && 2 * usual >= n && REACH.contains(&(gap / s));
            fits && from.sign * (to.head - y) > 1.2 * s
        };
        let near = |y: f32| [0.0, 0.15, -0.15, 0.3, -0.3].into_iter().map(move |d| y + d * s);
        match y {
            Some(y) => near(y).any(follow),
            // Its own stem can be broken, too.
            None => (-6..=4).any(|d| follow(from.tip + from.sign * 0.15 * d as f32 * s)),
        }
    }

    /// A slur close to the beam can look like another beam outside of it. But only the outermost beam connects all
    /// notes of a group, so where the outer one ends, it was a slur.
    fn without_slurs(&self, stems: &[Stem], links: &[(usize, usize)], sides: &mut [[(u32, f32, f32); 2]]) {
        for _ in 0..links.len() {
            let mut changed = false;
            for &(i, j) in links {
                let s = stems[i].size * self.staff.spacing;
                // How much further inside does the beam on the other side of the stem start?
                let inside = |own: (u32, f32, f32), other: (u32, f32, f32)| {
                    Some(other.2 - own.2).filter(|d| other.0 > 0 && (0.5 * s..1.25 * s).contains(d))
                };
                let (a, b) = (sides[i][1], sides[j][0]);
                if let Some(d) = inside(a, sides[i][0]).or_else(|| inside(b, sides[j][1])) {
                    let n = (a.0 - 1).max(1);
                    sides[i][1] = (n, a.1, a.2 + d);
                    sides[j][0] = (n, b.1, b.2 + d);
                    changed = true;
                }
            }
            if !changed {
                return;
            }
        }
    }

    /// The outermost beam connects all notes of a group. If it was found on one side of a stem, it is only too pale on
    /// the other.
    fn with_outer_beams(&self, stems: &[Stem], links: &[(usize, usize)], sides: &mut [[(u32, f32, f32); 2]]) {
        for _ in 0..links.len() {
            let mut changed = false;
            for &(i, j) in links {
                let s = stems[i].size * self.staff.spacing;
                let own = (sides[i][1], sides[j][0]);
                // Next to it, does a clear beam start further outside?
                let outside = |k: usize, start: f32| {
                    let &(a, b) = links.iter().find(|&&(a, b)| (a == k || b == k) && (a, b) != (i, j))?;
                    // The only line there can be a slur that hides the end of the beam below it.
                    if sides[a][1].0 <= own.0.0 {
                        return None;
                    }
                    let d = start - if a == k { sides[a][1].2 } else { sides[b][0].2 };
                    let at = |m: &Stem, start: f32| (m.x, m.tip + m.sign * start);
                    let (p, q) = (at(&stems[a], sides[a][1].2), at(&stems[b], sides[b][0].2));
                    let clear = || self.is_thick((p.0 + 0.2 * s, q.0 - 0.2 * s), (p.1, q.1));
                    ((0.5 * s..1.25 * s).contains(&d) && clear()).then_some(d)
                };
                if let Some(d) = outside(i, own.0.2).or_else(|| outside(j, own.1.2)) {
                    let n = (own.0.0 + 1).min(MAX_BEAMS as u32);
                    sides[i][1] = (n, own.0.1, own.0.2 - d);
                    sides[j][0] = (n, own.1.1, own.1.2 - d);
                    changed = true;
                }
            }
            if !changed {
                return;
            }
        }
    }

    /// Distance between the tip of a stem and the center of a beam, 0 = outermost.
    fn offset(&self, level: usize, size: f32) -> f32 {
        (BEAM / 2.0 + level as f32 * BEAM_DISTANCE) * size * self.staff.spacing
    }

    /// Number of beams that connect two stems which can come from different sides. `place`: where their points are in this view
    fn levels_between(&self, a: &Stem, b: &Stem, place: impl Fn((f32, f32)) -> (f32, f32)) -> u32 {
        const MAX: u32 = 3;
        let s = self.staff.spacing;
        let size = a.size.min(b.size);
        let (thick, apart) = (BEAM * size * s, BEAM_DISTANCE * size * s);
        // Stems go on to the far side of the outermost beam.
        let top = |stem: &Stem, n: u32| {
            let (x, y) = place((stem.x, stem.tip));
            let inner = (n - 1) as f32 * apart;
            (
                x,
                y + if stem.sign > 0.0 {
                    thick / 2.0
                } else {
                    -thick / 2.0 - inner
                },
            )
        };
        let joined = |n: u32| {
            let (a, b) = (top(a, n), top(b, n));
            let margin = 0.2 * s;
            let mut shifts = (-5..=5).flat_map(|i| (-5..=5).map(move |j| (i as f32, j as f32)));
            shifts.any(|(i, j)| {
                let (ya, yb) = (a.1 + 0.08 * i * s, b.1 + 0.08 * j * s);
                let slope = (yb - ya) / (b.0 - a.0);
                (0..n).all(|k| {
                    let down = k as f32 * apart;
                    let from = (a.0 + margin, ya + margin * slope + down);
                    self.is_band(from, (b.0 - margin, yb - margin * slope + down), size)
                })
            })
        };
        (1..=MAX).rev().find(|&n| joined(n)).unwrap_or(0)
    }

    /// Number of beams between two stem tips, and where the first one meets the stems.
    fn levels(&self, a: (f32, f32), b: (f32, f32), sign: f32, size: f32) -> (u32, f32, f32) {
        self.levels_if(a, b, sign, size, |a, b| !self.is_staff_line(a, b))
    }

    /// The same, but dark staff lines count as well.
    fn levels_or_lines(&self, a: (f32, f32), b: (f32, f32), sign: f32, size: f32) -> (u32, f32, f32) {
        self.levels_if(a, b, sign, size, |_, _| true)
    }

    fn levels_if(
        &self,
        a: (f32, f32),
        b: (f32, f32),
        sign: f32,
        size: f32,
        counts: impl Fn((f32, f32), (f32, f32)) -> bool,
    ) -> (u32, f32, f32) {
        let found = self.count_levels(a, b, sign, size, &counts);
        if !self.worn {
            return found;
        }
        // Ragged edges fit an uneven beam as well, but from there, the next one is not where it should be.
        let even = Marks { worn: false, ..*self }.count_levels(a, b, sign, size, &counts);
        if even.0 >= found.0 { even } else { found }
    }

    fn count_levels(
        &self,
        a: (f32, f32),
        b: (f32, f32),
        sign: f32,
        size: f32,
        counts: &impl Fn((f32, f32), (f32, f32)) -> bool,
    ) -> (u32, f32, f32) {
        /// Of one that is only found further outside than the first one
        const MIN_LENGTH: f32 = 2.5;
        let s = self.staff.spacing;
        let margin = 0.2 * s;
        // `long`: extra tolerance for stems that seem to go on beyond the beam, for instance into a slur.
        let find = |ya: f32, yb: f32, reach: i32, long: i32| {
            let mut best: Option<(i32, f32, f32)> = None;
            let (from, to) = if sign > 0.0 {
                (-reach, reach + long)
            } else {
                (-reach - long, reach)
            };
            for (da, db) in (from..=to).flat_map(|da| (from..=to).map(move |db| (da, db))) {
                let (ya, yb) = (ya + da as f32 * 0.08 * s, yb + db as f32 * 0.08 * s);
                let slope = (yb - ya) / (b.0 - a.0);
                let from = (a.0 + margin, ya + margin * slope);
                let to = (b.0 - margin, yb - margin * slope);
                let cost = da.abs() + db.abs();
                if best.is_none_or(|b| cost < b.0) && self.is_band(from, to, size) && counts(from, to) {
                    best = Some((cost, ya, yb));
                }
            }
            best.map(|b| (b.1, b.2))
        };
        let first = self.offset(0, size) * sign;
        let near = |long: i32| find(a.1 + first, b.1 + first, 5, long);
        // Pale stems can end before the beam, but the next staff line is not a beam: it goes on to both sides.
        let beyond = || {
            let found = self.coarse.then(|| find(a.1 + first, b.1 + first, 14, 0))??;
            let slope = (found.1 - found.0) / (b.0 - a.0);
            let part = |x: f32| (x, found.0 + slope * (x - a.0));
            let goes_on = |from: f32, to: f32| self.is_band(part(from), part(to), size);
            (!goes_on(a.0 - 1.2 * s, a.0 - 0.4 * s) || !goes_on(b.0 + 0.4 * s, b.0 + 1.2 * s)).then_some(found)
        };
        let Some((ya, yb)) = near(0).or_else(|| near(9)).or_else(beyond) else {
            return (0, 0.0, 0.0);
        };
        let mut n = 1;
        while (n as usize) < MAX_BEAMS {
            let d = n as f32 * BEAM_DISTANCE * size * s * sign;
            let Some(next) = find(ya + d, yb + d, 2, 0) else { break };
            if self.coarse && !self.is_light_between((a.0 + margin, b.0 - margin), (ya, yb), next) {
                break;
            }
            n += 1;
        }
        // Pale stems can end at an inner beam.
        let (mut ya, mut yb) = (ya, yb);
        let ends = (a.0 + margin, b.0 - margin);
        while !self.old && !self.staff.written && (n as usize) < MAX_BEAMS {
            let d = BEAM_DISTANCE * size * s * sign;
            let outer = find(ya - d, yb - d, 3, 0);
            let outer = outer.filter(|&o| self.is_light_between(ends, o, (ya, yb)) && self.is_thick(ends, o));
            // The line below a word is thinner than the beams.
            let ink = |y: (f32, f32)| self.ink_around((ends.0, y.0), (ends.1, y.1));
            let outer = outer.filter(|&o| ink(o) >= MIN_OUTER_INK * ink((ya, yb)));
            // Between two close notes, a slur is as straight as a beam, but no stem goes on to it.
            let joined = |&o: &(f32, f32)| self.goes_on(a.0, (o.0, ya)) || self.goes_on(b.0, (o.1, yb));
            let Some(outer) = outer.filter(|o| b.0 - a.0 >= MIN_LENGTH * s || joined(o)) else {
                break;
            };
            (ya, yb) = outer;
            n += 1;
        }
        (n, ya, yb)
    }

    /// Is there ink in all rows of a stem between two beams?
    fn goes_on(&self, x: f32, (from, to): (f32, f32)) -> bool {
        const MIN_INK: f32 = 0.3;
        let cover = &self.staff.cover;
        let rows = from.min(to).max(0.0) as i32 + 1..(from.max(to) as i32).min(cover.height() as i32);
        let ink = |x: i32, y: i32| cover.mean_all(x, y, &GRAINY);
        let dark = |y: i32| (-1..=1).any(|d| ink(x as i32 + d, y) >= MIN_INK);
        rows.into_iter().all(dark)
    }

    /// Two beams of a small photo have to be separated by a lighter row, or a thick one would count twice.
    fn is_light_between(&self, (x0, x1): (f32, f32), a: (f32, f32), b: (f32, f32)) -> bool {
        const MAX_SHARE: f32 = 0.6;
        let cover = &self.staff.cover;
        let rows = (b.0 - a.0).abs() as i32;
        let share = |k: i32| {
            let t = k as f32 / rows as f32;
            let (ya, yb) = (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1));
            let (mut n, mut dark) = (0, 0);
            for x in x0 as i32..x1 as i32 {
                let y = (ya + (yb - ya) * (x as f32 - x0) / (x1 - x0)) as i32;
                if y >= 0 && (y as usize) < cover.height() && cover.known(y as usize) {
                    n += 1;
                    dark += (cover.mean_all(x, y, &GRAINY) >= DARK) as i32;
                }
            }
            (n > 0).then(|| dark as f32 / n as f32)
        };
        let mut shares = (2..rows - 1).filter_map(share).peekable();
        shares.peek().is_none() || shares.any(|s| s < MAX_SHARE)
    }

    /// A beam covers more rows than a staff line. `ya` and `yb` can be near its edge.
    fn is_thick(&self, (x0, x1): (f32, f32), (ya, yb): (f32, f32)) -> bool {
        const MIN_SHARE: f32 = 0.6;
        const MIN_THICKNESS: f32 = 0.4;
        let cover = &self.staff.cover;
        // Share of dark columns, and is there no staff line that hides everything?
        let row = |shift: i32| {
            let (mut n, mut dark, mut known) = (0, 0, 0);
            for x in x0 as i32..x1 as i32 {
                let y = (ya + (yb - ya) * (x as f32 - x0) / (x1 - x0)) as i32 + shift;
                if y >= 0 && (y as usize) < cover.height() {
                    let is_dark = cover.mean_all(x, y, &GRAINY) >= DARK;
                    let is_known = cover.known(y as usize);
                    n += 1;
                    dark += is_dark as i32;
                    known += (is_dark && is_known) as i32 - (!is_dark && is_known) as i32;
                }
            }
            (dark as f32 / n.max(1) as f32, known)
        };
        let s = self.staff.spacing;
        let run = |sign: i32| {
            (1..(0.6 * s) as i32)
                .take_while(|d| row(sign * d).0 >= MIN_SHARE)
                .count()
        };
        if (1 + run(-1) + run(1)) as f32 >= MIN_THICKNESS * s {
            return true;
        }
        let reach = (0.2 * s) as i32;
        (-reach..=reach).any(|center| (center - reach..=center + reach).map(|d| row(d).1).sum::<i32>() > 0)
    }

    /// Is there a dark band as thick as a beam between the two points?
    /// Is there something like one more beam behind the `n` that were found?
    fn has_pale_beam(&self, a: (f32, f32), b: (f32, f32), n: u32, stem: &Stem) -> bool {
        const MIN_INK: f32 = 0.45;
        const MAX_LIGHT: f32 = 0.75;
        let s = self.staff.spacing;
        let cover = &self.staff.cover;
        let slope = (b.1 - a.1) / (b.0 - a.0);
        let mean = |d: f32| {
            let (mut sum, mut count) = (0.0, 0);
            for x in (a.0 + 0.25 * s) as i32..(b.0 - 0.25 * s) as i32 {
                let y = a.1 + slope * (x as f32 - a.0) + stem.sign * d;
                if x >= 0 && y >= 0.0 && cover.known(y as usize) {
                    sum += cover.at(x as usize, y as usize);
                    count += 1;
                }
            }
            (count > 0).then(|| sum / count as f32)
        };
        let main = (n - 1) as f32 * BEAM_DISTANCE * stem.size * s;
        let next = main + BEAM_DISTANCE * stem.size * s;
        let ink = (-3..=3)
            .filter_map(|i| mean(next + 0.06 * i as f32 * s))
            .fold(0.0, f32::max);
        let gap = (main as i32..next as i32)
            .filter_map(|d| mean(d as f32))
            .fold(1.0, f32::min);
        ink >= MIN_INK && gap < MAX_LIGHT * ink
    }

    fn is_band(&self, a: (f32, f32), b: (f32, f32), size: f32) -> bool {
        const MIN_SHARE: f32 = 0.92;
        const MIN_COARSE_SHARE: f32 = 0.85;
        /// In small images worn beams are hardly thicker than one pixel, and in worn copies they are uneven.
        const THIN: f32 = 0.24;
        /// A shorter one is not long enough to tell an uneven beam from other ink.
        const MIN_WORN: f32 = 1.0;
        let cover = &self.staff.cover;
        // There, a thick staff line looks the same.
        let on_line = || {
            let lines = [4, 2, 0, -2, -4].map(|k| self.staff.step_y(k));
            lines
                .iter()
                .any(|l| [a, b].iter().all(|p| (p.1 - l).abs() < 0.25 * self.staff.spacing))
        };
        let is_long = (b.0 - a.0).abs() >= MIN_WORN * self.staff.spacing;
        let uneven = self.coarse || self.staff.written || self.worn && is_long && !on_line();
        let half = if uneven { THIN } else { 0.3 } * BEAM * size * self.staff.spacing;
        let (a, b) = if a.0 <= b.0 { (a, b) } else { (b, a) };
        let slope = (b.1 - a.1) / (b.0 - a.0).max(1.0);
        let (mut dark, mut n) = (0, 0);
        let min_share = if uneven { MIN_COARSE_SHARE } else { MIN_SHARE };
        let max_light = (1.0 - min_share) * (b.0.round() - a.0.round() + 1.0);
        for x in a.0.round() as i32..=b.0.round() as i32 {
            let y = a.1 + slope * (x as f32 - a.0);
            n += 1;
            dark += [-half, 0.0, half].iter().all(|d| {
                let y = floor(y + d);
                let inside = x >= 0 && (x as usize) < cover.width() && y >= 0 && (y as usize) < cover.height();
                inside
                    && (!self.coarse && cover.at(x as usize, y as usize) >= DARK
                        || self.coarse && cover.mean_all(x, y, &GRAINY) >= DARK
                        || self.old && cover.mean_all(x, y, &DOTTED) >= DARK_DOTTED)
            }) as i32;
            if (n - dark) as f32 > max_light + 0.001 {
                return false;
            }
        }
        dark as f32 >= min_share * n as f32
    }

    /// Mean ink in a part of a row, which may be hidden by a line
    fn ink_in_row(&self, columns: std::ops::Range<f32>, y: i32) -> f32 {
        let cover = &self.staff.cover;
        let columns = columns.start.max(0.0) as usize..(columns.end as usize).min(cover.width());
        if !(0..cover.height() as i32).contains(&y) || columns.is_empty() {
            return 0.0;
        }
        columns.clone().map(|x| cover.at(x, y as usize)).sum::<f32>() / columns.len() as f32
    }

    /// Is this short beam only a blurred staff line? Then it is thinner than the outermost beam and no ink goes beyond the
    /// rows of the line. `y`, `beam`: middle of both in these columns
    fn is_line_beside(&self, columns: std::ops::Range<f32>, y: f32, beam: f32) -> bool {
        const MAX_SHARE: f32 = 0.7;
        let dark = |y: &i32| self.ink_in_row(columns.start..columns.end + 1.0, *y) >= DARK;
        let rows = |y: f32| {
            let up = (0..).map(|d| floor(y) - d).take_while(dark);
            let down = (1..).map(|d| floor(y) + d).take_while(dark);
            up.chain(down).collect::<Vec<i32>>()
        };
        let own = rows(y);
        let hidden = own.iter().all(|&y| !self.staff.cover.known(y as usize));
        hidden && (own.len() as f32) < MAX_SHARE * rows(beam).len() as f32
    }

    /// In small photos, a staff line can be as dark as a beam. But it is thinner and goes on to both sides.
    fn is_staff_line(&self, a: (f32, f32), b: (f32, f32)) -> bool {
        const MAX_MORE: f32 = 1.25;
        const NEAR: f32 = 0.25;
        const MIN_SHARE: f32 = 0.85;
        let s = self.staff.spacing;
        let (a, b) = if a.0 <= b.0 { (a, b) } else { (b, a) };
        let line = |y: f32| {
            [4, 2, 0, -2, -4]
                .map(|k| self.staff.step_y(k))
                .into_iter()
                .find(|l| (l - y).abs() < NEAR * s)
        };
        let (Some(y), true) = (line(a.1), self.coarse) else {
            return false;
        };
        let goes_on = |from: f32| {
            let columns = from as i32..(from + 0.8 * s) as i32;
            let dark = |x: &i32| (-3..=3).any(|d| self.staff.cover.mean_all(*x, y as i32 + d, &GRAINY) >= DARK);
            columns.clone().filter(dark).count() as f32 >= MIN_SHARE * columns.len() as f32
        };
        // A thin beam beside a line adds to its ink.
        let ink = |from: f32, to: f32| self.ink_around((from, y), (to, y));
        line(b.1) == Some(y)
            && goes_on(a.0 - 1.2 * s)
            && goes_on(b.0 + 0.4 * s)
            && !self.is_thick((a.0, b.0), (a.1, b.1))
            && ink(a.0, b.0) <= MAX_MORE * ink(a.0 - 1.2 * s, a.0 - 0.4 * s).min(ink(b.0 + 0.4 * s, b.0 + 1.2 * s))
    }

    /// Is this only a blurred staff line, which is just as thick further to the right?
    fn is_blurred_line(&self, (x, y): (f32, f32)) -> bool {
        const MORE: f32 = 0.05;
        let (s, cover) = (self.staff.spacing, &self.staff.cover);
        let reach = (0.3 * BEAM * s) as i32;
        let on_line = (-reach..=reach).any(|d| {
            let y = floor(y) + d;
            (0..cover.height() as i32).contains(&y) && !cover.known(y as usize)
        });
        // Dark rows around it, from here to a little further away
        let thickness = |from: f32, to: f32| {
            let rows = floor(y - 0.4 * s)..floor(y + 0.4 * s);
            let ink = |y: i32| self.ink_in_row(x + from * s..x + to * s, y);
            rows.filter(|&y| ink(y) >= DARK).count() as f32
        };
        !self.old && !self.coarse && on_line && thickness(0.0, 0.25) <= thickness(0.7, 1.4) + MORE * s
    }

    /// Number of flags to the right of the free end of a stem, and the number that is possible as well if they are
    /// blurred. They follow each other from the tip on.
    fn flags(&self, stem: &Stem) -> (u32, Option<u32>) {
        const SHORT: f32 = 2.7;
        /// Handwritten flags are sometimes as small as those of cue notes.
        const SMALL: f32 = 0.75;
        let (count, other) = self.flags_up_to_tip(stem);
        if let Some(tip) = self.end_before_line(stem).filter(|_| !self.old) {
            let more = self.flags_up_to_tip(&Stem { tip, ..stem.clone() });
            if more.0 > count {
                return more;
            }
        }
        let length = (stem.head - stem.tip).abs();
        let short = !self.old && !self.coarse && !self.staff.written && length < SHORT * self.staff.spacing;
        if count == 0 && (stem.small || stem.shared && short) {
            let mut small = stem.clone();
            small.size *= SMALL;
            return self.flags_up_to_tip(&small);
        }
        let s = self.staff.spacing * stem.size;
        if !self.old || count == 0 || length > SHORT * s {
            return (count, other);
        }
        // A short stem may be broken between its flags.
        let mut longer = stem.clone();
        longer.tip = stem.head - stem.sign * 3.1 * s;
        let more = self.flags_up_to_tip(&longer).0;
        (count, if more == count + 1 { Some(more) } else { other })
    }

    /// Is there ink in each column from the stem to the outermost part of a flag, the further away, the closer to the head?
    fn is_whole_flag(&self, stem: &Stem) -> bool {
        const MIN_RUN: f32 = 0.08;
        let cover = &self.staff.cover;
        let s = self.staff.spacing * stem.size;
        if self.old || self.coarse || self.staff.written || stem.size < 1.0 {
            return false;
        }
        let length = (stem.head - stem.tip).abs() - 0.6 * s;
        // Where the ink next to the tip ends in a column, except for staff lines
        let end = |k: i32| {
            let x = (stem.x + (0.25 + 0.1 * k as f32) * s) as usize;
            let rows = (0..length as i32).filter_map(|d| {
                let y = stem.tip + stem.sign * d as f32;
                let inside = y >= 0.0 && (y as usize) < cover.height() && x < cover.width();
                inside.then(|| (d, cover.known(y as usize), cover.at(x, y as usize) >= DARK_FLAG))
            });
            let dark: Vec<(i32, bool)> = rows
                .skip_while(|r| !(r.1 && r.2))
                .take_while(|r| r.2)
                .map(|r| (r.0, r.1))
                .collect();
            let last = dark.iter().rfind(|r| r.1)?;
            (dark.len() as f32 >= MIN_RUN * s).then_some(last.0)
        };
        let ends: Option<Vec<i32>> = (0..6).map(end).collect();
        ends.is_some_and(|e| e.windows(2).all(|w| w[1] >= w[0] - (0.1 * s) as i32) && e[5] - e[0] >= (0.4 * s) as i32)
    }

    /// Two flags without a gap between them, as in old prints: a black area beside the stem at its end.
    fn has_merged_flags(&self, stem: &Stem) -> bool {
        const HEIGHT: std::ops::Range<f32> = 0.85..2.0;
        let cover = &self.staff.cover;
        let s = self.staff.spacing * stem.size;
        let height = |side: f32| {
            let x = (stem.x + side * s) as usize;
            let dark = |d: &i32| {
                let y = stem.tip + stem.sign * *d as f32;
                y >= 0.0 && (y as usize) < cover.height() && x < cover.width() && cover.at(x, y as usize) >= DARK
            };
            let known = |d: &i32| cover.known((stem.tip + stem.sign * *d as f32).max(0.0) as usize);
            let rows = -(0.3 * s) as i32..(2.4 * s) as i32;
            rows.filter(|d| dark(d) && known(d)).count() as f32 / s
        };
        [0.45, 0.6, 0.75, 0.9]
            .into_iter()
            .all(|side| HEIGHT.contains(&height(side)))
    }

    fn flags_up_to_tip(&self, stem: &Stem) -> (u32, Option<u32>) {
        /// The stems of old prints are so thick that they reach into the columns beside them.
        const MAX_FLAG: f32 = 1.3;
        const MIN_BEYOND: f32 = 0.15;
        let cover = &self.staff.cover;
        let s = self.staff.spacing * stem.size;
        let length = ((stem.head - stem.tip).abs() - 0.7 * s).min(3.0 * s);
        let start = if self.old { self.dash_at_tip(stem) } else { 0 };
        // A hairpin above the notes runs across the stem.
        let across = |y: usize| {
            let reach = (1.5 * s) as i32;
            self.old
                && cover.known(y)
                && (-reach..=reach).all(|d| {
                    let x = stem.x as i32 + d;
                    x >= 0 && (x as usize) < cover.width() && cover.at(x as usize, y) >= DARK_FLAG
                })
        };
        // Ink in the columns next to the stem, from the tip towards the head.
        let runs = |x: usize, length: f32| {
            let (mut runs, mut run, mut last) = (0, 0.0, 0.0);
            // A flag can begin on a staff line. For small notes, a thick line alone is as high as a flag, so beside other ink
            // and at the left, it does not count.
            let small = stem.size < 1.0;
            let mut lines = 0;
            // Thick staff lines of old prints alone are no flag.
            let mut beyond_lines = 0.0;
            // Neither are those of photos below the first flag.
            let is_flag = |run: f32, beyond: f32, runs: u32| {
                let on_line = beyond < MIN_BEYOND * s;
                let line = if self.old {
                    on_line || run > MAX_FLAG * s
                } else {
                    on_line && runs > 0
                };
                run >= 0.3 * s && !line
            };
            for d in start..=length.max(0.0) as i32 {
                let y = stem.tip + stem.sign * d as f32;
                let dark = y >= 0.0
                    && (y as usize) < cover.height()
                    && x < cover.width()
                    && cover.at(x, y as usize) >= DARK_FLAG
                    && !across(y as usize);
                if dark {
                    run += 1.0;
                    beyond_lines += if cover.known(y as usize) { 1.0 } else { 0.0 };
                } else {
                    if is_flag(run, beyond_lines, runs) {
                        if beyond_lines > 0.0 || !small {
                            runs += 1;
                        } else {
                            lines = 1;
                        }
                        last = d as f32;
                    }
                    (run, beyond_lines) = (0.0, 0.0);
                    if d as f32 - last > 1.1 * s {
                        break;
                    }
                }
            }
            let runs = runs + is_flag(run, beyond_lines, runs) as u32;
            if self.old || x as f32 > stem.x {
                lines.max(runs)
            } else {
                runs
            }
        };
        // Blurred flags merge in some of the columns, so two agreeing columns are enough.
        let counts = |side: f32, length: f32| {
            let column = |i: i32| stem.x + side * (0.2 + 0.05 * i as f32) * s;
            let mut counts: Vec<u32> = (0..8).map(|i| runs(column(i).max(0.0) as usize, length)).collect();
            counts.sort_unstable_by(|a, b| b.cmp(a));
            counts
        };
        // A slur or grace note can end beside the stem, further away from its tip.
        let near_tip = if self.old { length.min(s) } else { length };
        let counts_left = counts(-1.0, near_tip);
        let counts = counts(1.0, length);
        // The end of a single one that bends back to the stem is seen twice, but only further away from it.
        let near_stem = |i: i32| runs((stem.x + (0.2 + 0.05 * i as f32) * s) as usize, length);
        let bends_back = !self.old && stem.size < 1.0 && counts[1] == 2 && (0..3).all(|i| near_stem(i) == 1);
        let count = match counts[1] {
            _ if counts[3] == 0 => 0,
            2 if bends_back => 1,
            n => n,
        };
        let other = counts.iter().copied().find(|&n| n > 0 && n != count);
        // The paper between two blurred flags is only seen a little further away from the stem.
        let apart = || {
            let further = (0..6).map(|i| runs((stem.x + (0.6 + 0.05 * i as f32) * s) as usize, length));
            further.filter(|&n| n == 2).count() >= 3
        };
        if !self.old && !self.staff.written && stem.size == 1.0 && (count, other) == (1, Some(2)) && apart() {
            return (2, Some(1));
        }
        let followed = if count == 0 && !self.old {
            self.follows_flag(stem)
        } else {
            None
        };
        if followed == Some(true) {
            return (1, Some(0));
        }
        if count == 0 && self.is_pale_flag(stem) {
            return (1, Some(0));
        }
        if count == 0 && self.old && self.has_merged_flags(stem) {
            return (0, Some(2));
        }
        if count == 0 {
            // In small photos, only a part of a flag may be left.
            let part = self.coarse && counts[1] > 0;
            return (0, (part || followed.is_some() || self.is_thin_flag(stem)).then_some(1));
        }
        // The stems of low bass notes in old prints get thicker towards the end.
        let wide = |i: i32| runs((stem.x + (0.65 + 0.05 * i as f32) * s) as usize, length) > 0;
        if self.old && stem.sign < 0.0 && stem.tip > self.staff.step_y(-7) && !(0..4).any(wide) {
            return (0, None);
        }
        // A slur can begin at the tip, but it does not go on beside the stem like a flag.
        // It goes away from the head instead.
        let goes_away = || {
            // Rows with ink beside the stem, from its tip towards the head
            let ink = |side: f32, rows: std::ops::Range<i32>| {
                let x = (stem.x + side * s) as usize;
                rows.filter(move |&d| {
                    let y = stem.tip + stem.sign * d as f32;
                    let inside = y >= 0.0 && (y as usize) < cover.height() && x < cover.width();
                    inside && cover.known(y as usize) && cover.at(x, y as usize) >= DARK_FLAG
                })
            };
            let reach = (1.2 * s) as i32;
            let Some(begin) = ink(0.3, 0..reach).next() else {
                return false;
            };
            let near = begin - (0.3 * s) as i32;
            ink(1.0, begin - reach..near).next().is_some() && ink(1.0, near..begin + reach).next().is_none()
        };
        if !self.old && count == 1 && other.is_none() && !(0..4).any(wide) && goes_away() {
            return (count, Some(0));
        }
        // Even a pale flag leaves some ink between the staff lines, unlike a blurred line beside the tip.
        let only_line = || {
            const MIN_INK: f32 = 0.25;
            let x = stem.x + 0.25 * s;
            let ink = |y: i32| self.ink_in_row(x..stem.x + 0.6 * s, y);
            let known = |y: i32| (0..cover.height() as i32).contains(&y) && cover.known(y as usize);
            let rows = (0..length as i32).map(|d| (stem.tip + stem.sign * d as f32) as i32);
            // Not right beside a line, which can be thicker here than elsewhere
            let edge = (0.15 * s) as i32;
            let between = rows.clone().filter(|&y| (-edge..=edge).all(|d| known(y + d)));
            let empty = (between.filter(|&y| ink(y) >= MIN_INK).count() as f32) < 0.1 * s;
            let mut on_lines = rows.filter(|&y| !known(y) && ink(y) >= DARK_FLAG);
            empty && on_lines.all(|y| self.is_blurred_line((x, y as f32)))
        };
        // Whatever goes on at the left is a dash or a hairpin.
        if counts_left[3] >= count || !self.old && count == 1 && only_line() {
            return (0, Some(count));
        }
        // Lyrics written by hand often touch the stem.
        if self.staff.written && count > 1 {
            return (0, Some(1));
        }
        (count, other)
    }

    /// A blurred staff line behind the end of a stem can seem to prolong it. Where does it end before that?
    fn end_before_line(&self, stem: &Stem) -> Option<f32> {
        const MIN_INK: f32 = 0.3;
        const MIN_LENGTH: f32 = 2.5;
        let (s, cover) = (self.staff.spacing, &self.staff.cover);
        let ink = |d: &i32| {
            let y = stem.tip + stem.sign * (*d as f32 + 0.5);
            let inside = y >= 0.0 && (y as usize) < cover.height();
            inside && cover.known(y as usize) && {
                let columns = (stem.x as usize).saturating_sub(2)..(stem.x as usize + 3).min(cover.width());
                columns.into_iter().any(|x| cover.at(x, y as usize) >= MIN_INK)
            }
        };
        let most = ((stem.head - stem.tip).abs() - MIN_LENGTH * s) as i32;
        // Not only the blurred edge of a line
        let first = (0..most).find(|d| ink(d) && ink(&(d + 1)))?;
        // The rows of the line itself say nothing.
        let empty = (0..first).filter(|&d| cover.known((stem.tip + stem.sign * (d as f32 + 0.5)) as usize));
        (empty.count() as f32 >= 0.2 * s).then_some(stem.tip + stem.sign * first as f32)
    }

    /// Letters, hairpins and other symbols in line with the stem can seem to prolong it. Cuts it off at a gap.
    fn leave_text(&self, stem: &mut Stem) {
        /// Normal stems are 3.5 staff spacings long.
        const MIN_LONG: f32 = 3.8;
        const MIN_REST: f32 = 2.6;
        const MIN_GAP: f32 = 0.4;
        /// Much too long stems certainly run into text.
        const TOO_LONG: f32 = 4.4;
        const MIN_CLEAR_GAP: f32 = 0.15;
        const SLOPES: [f32; 5] = [0.0, 0.12, -0.12, 0.24, -0.24];
        let cover = &self.staff.cover;
        let s = self.staff.spacing;
        let length = (stem.head - stem.tip).abs();
        if length < MIN_LONG * s {
            return;
        }
        // Stems of beamed notes can be longer, and are often broken in old prints.
        let at_beam = (-(0.3 * s) as i32..=(1.1 * s) as i32).any(|d| {
            let y = stem.tip - stem.sign * d as f32;
            let side = |w: f32, slope: f32| self.is_band((stem.x, y), (stem.x + w * s, y + slope * w * s), stem.size);
            let slopes = if self.old { &SLOPES[..1] } else { &SLOPES };
            slopes.iter().any(|&slope| side(1.3, slope) || side(-1.3, slope))
        });
        let too_long = self.old && length >= TOO_LONG * s;
        // Letters below the staff can look like a beam.
        let below = stem.sign < 0.0 && stem.tip > self.staff.step_y(-6);
        if at_beam && !(too_long && below) {
            return;
        }
        let max = if too_long { 0.5 } else { 0.3 };
        let x = stem.x as usize;
        let blank = |d: i32| {
            let y = stem.head - stem.sign * d as f32;
            let inside = y >= 0.0 && (y as usize) < cover.height();
            // Rows at line height say nothing.
            inside
                && (!cover.known(y as usize)
                    || (x.saturating_sub(3)..(x + 4).min(cover.width())).all(|x| cover.at(x, y as usize) < max))
        };
        let known = |d: i32| {
            let y = stem.head - stem.sign * d as f32;
            y >= 0.0 && (y as usize) < cover.height() && cover.known(y as usize)
        };
        let mut from = (MIN_REST * s) as i32;
        while (from as f32) < length {
            let gap = (from..length as i32).take_while(|&d| blank(d)).count() as i32;
            let seen = (from..from + gap).filter(|&d| known(d)).count();
            let clear = too_long && seen as f32 >= MIN_CLEAR_GAP * s && from as f32 <= MIN_LONG * s;
            if gap as f32 >= MIN_GAP * s && 2 * seen as i32 >= gap || clear {
                stem.tip = stem.head - stem.sign * from as f32;
                return;
            }
            from += gap + 1;
        }
    }

    /// Rows from the tip of a stem to the stem itself if a tenuto dash at its end was taken for a part of it.
    fn dash_at_tip(&self, stem: &Stem) -> i32 {
        const MAX_DASH: f32 = 0.6;
        const MIN_GAP: f32 = 0.25;
        let cover = &self.staff.cover;
        let s = self.staff.spacing;
        let own = |d: i32| {
            let y = stem.tip + stem.sign * d as f32;
            let inside = y >= 0.0 && (y as usize) < cover.height();
            let x = stem.x as usize;
            inside && (x.saturating_sub(2)..(x + 3).min(cover.width())).any(|x| cover.at(x, y as usize) >= DARK_FLAG)
        };
        let from = (0..4).find(|&d| own(d)).unwrap_or(0);
        let dash = (from..).take_while(|&d| own(d)).count() as i32;
        let gap = (from + dash..from + dash + s as i32).take_while(|&d| !own(d)).count() as i32;
        let is_dash = dash as f32 <= MAX_DASH * s && gap as f32 >= MIN_GAP * s;
        // Flags go on beside the gap, dashes do not.
        let beside = (from + dash..from + dash + gap).filter(|&d| {
            let y = stem.tip + stem.sign * d as f32;
            let inside = y >= 0.0 && (y as usize) < cover.height() && cover.known(y as usize);
            let columns = (0.25 * s) as usize..(0.9 * s) as usize;
            inside
                && columns
                    .clone()
                    .filter(|dx| cover.at((stem.x as usize + dx).min(cover.width() - 1), y as usize) >= DARK_FLAG)
                    .count()
                    >= 3
        });
        let flag = beside.count() >= 2;
        if is_dash && !flag { from + dash + gap } else { 0 }
    }

    /// Does a line start at the stem, leave it and move away from it on the way to the head? In many prints flags are
    /// too thin to be seen in a single column. `Some(false)`: it does, but ends early, for example at a head beside the stem.
    fn follows_flag(&self, stem: &Stem) -> Option<bool> {
        const DARK_LINE: f32 = 0.4;
        /// Rows with the line, and its distance from the stem at the end.
        const MIN_ROWS: f32 = 1.1;
        const MIN_AWAY: f32 = 0.65;
        const MIN_ROWS_EARLY: f32 = 0.6;
        const MIN_AWAY_EARLY: f32 = 0.8;
        let cover = &self.staff.cover;
        let s = self.staff.spacing * stem.size;
        let reach = (1.9 * s) as i32;
        let x0 = stem.x as i32;
        let dark = |dx: i32, y: usize| {
            let x = x0 + dx;
            x >= 0 && (x as usize) < cover.width() && cover.at(x as usize, y) >= DARK_LINE
        };
        // First and last column of the dark runs in a row.
        let runs = |y: usize| {
            let mut out: Vec<(i32, i32)> = Vec::new();
            for dx in (0..=reach).filter(|&dx| dark(dx, y)) {
                match out.last_mut() {
                    Some(run) if run.1 == dx - 1 => run.1 = dx,
                    _ => out.push((dx, dx)),
                }
            }
            out
        };
        // Right edge of the line, its last row and the number of rows.
        let mut line: Option<(i32, i32, u32)> = None;
        let mut start = 0;
        let mut edge: Option<(i32, i32)> = None;
        let mut narrowest = i32::MAX;
        for d in 0..((stem.head - stem.tip).abs() - 0.4 * s).max(0.0) as i32 {
            let y = stem.tip + stem.sign * d as f32;
            if y < 0.0 || y as usize >= cover.height() || !cover.known(y as usize) {
                continue;
            }
            let runs = runs(y as usize);
            if let Some((x, last, n)) = line {
                let steps = d - last;
                let near = |r: &&(i32, i32)| {
                    let width = r.1 - r.0;
                    // The stem itself goes on beside the flag.
                    let stem = r.0 <= 2 && r.1 <= narrowest + 1;
                    !stem
                        && (x - 2 * steps - 1..=x + 2 * steps + 2).contains(&r.1)
                        && (r.0 <= 2 || (width as f32) < 0.7 * s)
                };
                match runs.iter().filter(near).min_by_key(|r| (r.1 - x).abs()) {
                    Some(r) => line = Some((r.1, d, n + 1)),
                    None if steps as f32 > 0.5 * s => break,
                    None => {}
                }
                continue;
            }
            // While it is attached, the edge moves outwards row by row; that of a beam or head jumps.
            let Some(own) = runs.first().filter(|r| r.0 <= 2).map(|r| r.1) else {
                edge = None;
                continue;
            };
            narrowest = narrowest.min(own);
            // It can also have left the stem in rows that say nothing.
            let left = edge
                .filter(|&(x, last)| x >= narrowest + 2 && d - last > 2)
                .and_then(|(x, last)| {
                    let goes_on =
                        |r: &&(i32, i32)| r.1 > x && r.1 <= x + 2 * (d - last) && ((r.1 - r.0) as f32) < 0.5 * s;
                    runs.get(1).filter(goes_on)
                });
            if let Some(r) = left {
                line = Some((r.1, d, 1));
                start = d;
                continue;
            }
            let grows = edge.is_some_and(|(x, last)| own - x <= 4 + 2 * (d - last));
            if grows && (0.35 * s..1.1 * s).contains(&(own as f32)) {
                line = Some((own, d, 1));
                start = d;
            }
            if edge.is_none() || grows {
                edge = Some((own, d));
            }
        }
        // Staff lines can hide some of its rows.
        let long = |last: i32, n: u32| {
            n as f32 >= MIN_ROWS * s || n as f32 >= 0.9 * s && (last - start) as f32 >= 1.2 * MIN_ROWS * s
        };
        let (x, last, n) = line?;
        match x as f32 / s {
            away if away >= MIN_AWAY && long(last, n) => Some(true),
            away if away >= MIN_AWAY_EARLY && n as f32 >= MIN_ROWS_EARLY * s => Some(false),
            _ => None,
        }
    }

    /// The flags of small notes can be so thin that they are pale all over: a line that begins beside the free end of the stem
    /// and goes away from it towards the head, on clean paper.
    fn is_pale_flag(&self, stem: &Stem) -> bool {
        const PAPER: f32 = 0.25;
        const MIN_INK: f32 = 0.3;
        const HEIGHT: std::ops::Range<f32> = 0.2..1.4;
        const BEGIN: f32 = 1.3;
        /// Way from the first to the last column
        const MIN_WAY: f32 = 0.12;
        if stem.size >= 1.0 || self.old || self.coarse || self.staff.written {
            return false;
        }
        let cover = &self.staff.cover;
        let s = self.staff.spacing * stem.size;
        let length = ((stem.head - stem.tip).abs() - 0.7 * s) as i32;
        let ink = |x: f32, d: i32| {
            let y = stem.tip + stem.sign * d as f32;
            let inside = x >= 0.0 && y >= 0.0 && (x as usize) < cover.width() && (y as usize) < cover.height();
            if inside { cover.at(x as usize, y as usize) } else { 0.0 }
        };
        // The staff lines hide too much of such a line.
        let lines =
            self.staff.geometry.line_y(0) - 0.3 * s..self.staff.geometry.line_y(crate::staff::LINES - 1) + 0.3 * s;
        let known = |d: i32| !lines.contains(&(stem.tip + stem.sign * d as f32));
        if length < s as i32 || !(0..length).all(known) {
            return false;
        }
        // Middle of the only line in a column
        let place = |i: i32| {
            let x = stem.x + (0.25 + 0.05 * i as f32) * s;
            let peak = (0..length).max_by(|&a, &b| ink(x, a).total_cmp(&ink(x, b)))?;
            let dark = |d: &i32| ink(x, *d) >= 0.5 * ink(x, peak);
            let first = (0..=peak).rev().take_while(dark).last()?;
            let last = (peak..length).take_while(dark).last()?;
            let height = (last + 1 - first) as f32 / s;
            let fits = ink(x, peak) >= MIN_INK && first as f32 <= BEGIN * s && HEIGHT.contains(&height);
            fits.then_some((first + last) as f32 / 2.0)
        };
        // Further away it can run along the stem.
        let goes_on = |i: i32| (0..length).any(|d| ink(stem.x + (0.25 + 0.05 * i as f32) * s, d) >= MIN_INK);
        let Some(places) = (0..5).map(place).collect::<Option<Vec<f32>>>() else {
            return false;
        };
        let clean = |i: i32| (0..length).all(|d| ink(stem.x - (0.4 + 0.1 * i as f32) * s, d) < PAPER);
        places.windows(2).all(|p| p[1] >= p[0] - 0.5)
            && places[4] - places[0] >= MIN_WAY * s
            && (5..7).all(goes_on)
            && (0..3).all(clean)
    }

    /// Is there a thin line that leaves the stem below its free end and goes on beside it?
    fn is_thin_flag(&self, stem: &Stem) -> bool {
        const DARK_THIN: f32 = 0.4;
        let cover = &self.staff.cover;
        let s = self.staff.spacing * stem.size;
        let dark = |x: f32, y: f32| (x as usize) < cover.width() && cover.at(x as usize, y as usize) >= DARK_THIN;
        // Free space beside the stem in a row, and the line behind it.
        let gap = |y: f32| {
            let mut columns = (0..(1.6 * s) as i32).map(|i| stem.x + i as f32);
            let from = columns.find(|&x| !dark(x, y))? - stem.x;
            let to = columns.find(|&x| dark(x, y)).map(|x| x - stem.x);
            let width = columns.take_while(|&x| dark(x, y)).count() as f32;
            Some((from, to.filter(|_| width < 0.7 * s)))
        };
        // Attached to the stem in the row before the line begins, and then its last place and number of rows.
        let mut attached = false;
        let mut line: Option<(f32, f32, u32)> = None;
        for d in 0..((stem.head - stem.tip).abs() - 0.5 * s).max(0.0) as i32 {
            let y = stem.tip + stem.sign * d as f32;
            if y < 0.0 || y as usize >= cover.height() || !cover.known(y as usize) {
                continue;
            }
            let d = d as f32;
            let found = gap(y);
            line = match (line, found) {
                (Some((x, last, n)), Some((_, Some(to)))) if (to - x).abs() <= 2.0 + 0.8 * (d - last) => {
                    Some((to, d, n + 1))
                }
                (Some((_, last, n)), _) if n as f32 >= 0.7 * s || d - last <= 2.0 => line,
                (_, Some((_, Some(to)))) if attached && to <= 0.8 * s => Some((to, d, 1)),
                _ => None,
            };
            attached = found.is_none_or(|(from, _)| from >= 0.4 * s);
        }
        line.is_some_and(|l| l.2 as f32 >= 0.7 * s)
    }

    fn dots_of_rest(&self, occupied: &[[f32; 4]], r: &Rest, shape: DotShape) -> u32 {
        // Dots stand between the lines, but those of small rests beside the staff anywhere.
        let shifts: &[f32] = if r.step % 2 == 0 {
            &[-0.5, 0.5]
        } else {
            &[0.0, -0.5, -1.0]
        };
        let (edge, y) = (r.view.0 + r.view_half_width, self.staff.step_y(r.step));
        let dots = self.dots(occupied, edge, y, shifts, shape);
        // Above small notes, rests stand at any height.
        if dots == 0 && r.value == 4 && r.step >= 4 && !r.cue && !self.old && !self.coarse {
            return self.dots(occupied, edge, r.view.1, &[-0.9, -0.7, -0.5, -0.3], shape);
        }
        // Those of small rests are small as well.
        if dots == 0 && r.cue && !self.old && !self.coarse {
            return self.dots(occupied, edge, y, shifts, DotShape::Clear);
        }
        dots
    }

    /// Augmentation dots to the right of `edge`, at one of the heights `y + shift` (in staff spacings).
    /// `large`: dots of old prints and blurred scans are larger.
    fn dots(&self, occupied: &[[f32; 4]], edge: f32, y: f32, shifts: &[f32], shape: DotShape) -> u32 {
        let large = shape == DotShape::Large;
        // Ends of flags, digits and gaps between heads look like bad dots, or are further away.
        let (max_light, reach): (f32, (f32, f32)) = match shape {
            DotShape::Clear => (0.3, (0.25, 1.25)),
            DotShape::BehindFlag | DotShape::Free => (0.3, (0.25, 1.6)),
            DotShape::Pale => (0.15, (0.25, 1.25)),
            DotShape::Tiny => (0.08, (0.25, 1.25)),
            // Old prints leave more space, at the end of a measure most of all.
            _ if self.old => (0.35, (0.25, 1.9)),
            _ => (0.35, (0.25, 1.6)),
        };
        let clear = matches!(shape, DotShape::Clear | DotShape::BehindFlag | DotShape::Free);
        // Small dots are paler, but have nothing around them.
        const MIN_CONTRAST: f32 = 0.5;
        let s = self.staff.spacing;
        let radius = if shape == DotShape::Tiny { 0.1 } else { 0.15 };
        let inside: Vec<Span> = spans(s as i32, |x, y| x.hypot(y) <= radius * s);
        // Dots written by hand are larger than specks on the paper.
        let core: Vec<Span> = spans(s as i32, |x, y| x.hypot(y) <= 0.18 * s);
        // White on each of the four sides: a stem is as narrow as a dot, but goes on above and below.
        let sides = [(0.29, 0.4), (0.36, 0.46)].map(|(from, to): (f32, f32)| -> [Vec<Span>; 4] {
            let ring = |x: f32, y: f32| (from * s..to * s).contains(&x.hypot(y));
            [
                spans(s as i32, |x, y| ring(x, y) && x.abs() <= -y),
                spans(s as i32, |x, y| ring(x, y) && x.abs() <= y),
                spans(s as i32, |x, y| ring(x, y) && y.abs() <= -x),
                spans(s as i32, |x, y| ring(x, y) && y.abs() <= x),
            ]
        });
        let taken = |x: f32, y: f32| {
            occupied
                .iter()
                .any(|b| (b[0]..=b[2]).contains(&x) && (b[1]..=b[3]).contains(&y))
        };
        let repeat = |x: f32| {
            self.bars.iter().any(|b| {
                let right = matches!(b.kind, BarlineKind::RepeatStart | BarlineKind::RepeatBoth) && x > b.u0;
                let left = matches!(b.kind, BarlineKind::RepeatEnd | BarlineKind::RepeatBoth) && x < b.u1;
                let on = (b.u0 - 0.3 * s..b.u1 + 0.3 * s).contains(&x);
                on || (left || right) && (x - b.u0).abs().min((x - b.u1).abs()) < 1.2 * s
            })
        };
        // `blurred`: a larger one will do.
        let dot = |x: f32, y: f32, blurred: bool| {
            let j = (if self.old || shape == DotShape::Small {
                0.12
            } else {
                0.16
            } * s) as i32;
            (-j..=j).any(|dy| {
                let y = y + dy as f32;
                let dark = self.staff.cover.mean(x, y, &inside);
                let light = match shape {
                    _ if clear => max_light.min(dark - MIN_CONTRAST),
                    _ => max_light,
                };
                let ring = |ring: &[Vec<Span>; 4]| ring.iter().all(|p| self.staff.cover.mean(x, y, p) <= light);
                // A large dot of an old print can touch the staff line above it.
                let touches = || {
                    let line = ((0.3 * s) as i32..=(0.5 * s) as i32).any(|d| {
                        let row = y as i32 - d;
                        row >= 0 && !self.staff.cover.known(row as usize)
                    });
                    let others =
                        |ring: &[Vec<Span>; 4]| ring[1..].iter().all(|p| self.staff.cover.mean(x, y, p) <= light);
                    self.old && large && dark >= 0.9 && line && others(&sides[1])
                };
                let large_enough = !self.staff.written || self.staff.cover.mean(x, y, &core) >= 0.65;
                large_enough
                    && dark
                        >= match shape {
                            DotShape::Pale | DotShape::Tiny => 0.55,
                            _ if clear => 0.65,
                            _ => 0.7,
                        }
                    && (sides[..1 + (large || blurred) as usize].iter().any(ring) || touches())
            })
        };
        // The end of a flag goes on upwards without a gap.
        let goes_on = |x: f32, y: f32, down: bool, length: f32| {
            ((0.2 * s) as i32..=(length * s) as i32).all(|d| {
                let row = y as i32 + if down { d } else { -d };
                let mut columns = (x - 0.3 * s) as i32..=(x + 0.3 * s) as i32;
                row < 0
                    || !self.staff.cover.known(row as usize)
                    || columns.any(|x| {
                        x >= 0
                            && (x as usize) < self.staff.cover.width()
                            && self.staff.cover.at(x as usize, row as usize) >= 0.35
                    })
            })
        };
        let flag_end = |x: f32, y: f32| goes_on(x, y, false, 0.8);
        // A digit goes on upwards or downwards, although a ledger line hides a part of it.
        let digit = |x: f32, y: f32| flag_end(x, y) || goes_on(x, y, true, 0.7);
        // Below the note, dots of old prints are clear of the staff line, but a slur of a grace note ends there.
        let joins_line = |x: f32, y: f32| {
            let mut rows = (y as i32..=(y + 0.5 * s) as i32).filter(|&row| self.staff.cover.known(row.max(0) as usize));
            rows.all(|row| {
                let mut columns = (x - 0.25 * s) as i32..=(x + 0.25 * s) as i32;
                columns.any(|x| {
                    let (x, row) = (x.max(0) as usize, row.max(0) as usize);
                    x < self.staff.cover.width()
                        && row < self.staff.cover.height()
                        && self.staff.cover.at(x, row) >= 0.5
                })
            })
        };
        let find = |from: f32, to: f32, y: f32, blurred: bool| {
            (from as i32..=to as i32).map(|x| x as f32).find(|&x| {
                dot(x, y, blurred)
                    && !self.is_stroke_end(x, y)
                    && !repeat(x)
                    && !taken(x, y)
                    && !(shape == DotShape::BehindFlag && flag_end(x, y))
                    && !(shape == DotShape::Free && (digit(x, y) || is_dust(self.staff, x, y)))
            })
        };
        shifts
            .iter()
            .map(|d| {
                let y = y + d * s;
                match find(edge + reach.0 * s, edge + reach.1 * s, y, false) {
                    None => 0,
                    Some(x) if self.old && d > &0.0 && joins_line(x, y) => 0,
                    Some(x) => {
                        // In small staves, the dots are as large as elsewhere, and so is the space between them.
                        let apart = match self.old {
                            true => 1.1,
                            false if self.staff.is_small() || shape == DotShape::Free => 1.6,
                            false => 1.5,
                        };
                        // No staff line holds them at the same height.
                        let free = shape == DotShape::Free;
                        let outside = y < self.staff.step_y(5) || y > self.staff.step_y(-5);
                        let aside: &[f32] = if free || outside { &[0.0, 0.15, -0.15] } else { &[0.0] };
                        let next = |x: f32| {
                            let mut heights = aside.iter().map(|d| y + d * s);
                            heights.find_map(|y| find(x + 0.45 * s, x + apart * s, y, free))
                        };
                        let second = next(x);
                        // The lower ends of a digit 3 that stands partly in the staff
                        if !self.old && !self.staff.written && second.is_some_and(|x| flag_end(x, y)) {
                            return 0;
                        }
                        1 + second.is_some() as u32 + second.and_then(next).is_some() as u32
                    }
                }
            })
            .max()
            .unwrap_or(0)
    }

    /// Heads with a dot on a page written by hand. There, a dot can be anywhere to the right of its head, also on a line.
    fn written_dots(&self, index: usize, heads: &[NoteHead]) -> Vec<usize> {
        const SIZE: Range<f32> = 0.2..0.76;
        const MIN_FILLED: f32 = 0.55;
        const DISTANCE: Range<f32> = 0.65..2.3;
        const MAX_ASIDE: f32 = 0.8;
        let s = self.staff.spacing;
        let own: Vec<(usize, (f32, f32))> = heads
            .iter()
            .enumerate()
            .filter(|(_, h)| h.staff == index)
            .map(|(k, h)| (k, h.view))
            .collect();
        let small = |c: &Component| {
            SIZE.contains(&(c.width() / s)) && SIZE.contains(&(c.height() / s)) && c.filled() >= MIN_FILLED
        };
        let repeat = |x: f32| {
            let mut bars = self.bars.iter().filter(|b| b.kind != BarlineKind::Single);
            bars.any(|b| (b.u0 - 1.3 * s..b.u1 + 1.3 * s).contains(&x))
        };
        let cover = &self.staff.cover;
        let mut dots = components(self.staff, 0.0..cover.height() as f32);
        // Rows at the height of ledger lines are hidden, but beside ledger lines a dot is all there is in them.
        for c in &mut dots {
            let (x, aside) = (c.center().0 as usize, (0.2 * s) as usize);
            let (left, right) = ((c.left as usize).saturating_sub(aside), c.right as usize + aside);
            let more = |y: usize| {
                let inside = y < cover.height() && right < cover.width() && !cover.known(y);
                inside && cover.at(x, y) >= 0.5 && cover.at(left, y) < 0.3 && cover.at(right, y) < 0.3
            };
            while c.top >= 1.0 && more(c.top as usize - 1) {
                c.top -= 1.0;
            }
            while more(c.bottom as usize) {
                c.bottom += 1.0;
            }
        }
        let dots = dots.iter().filter(|c| small(c)).map(|c| c.center());
        let dots = dots.filter(|&(x, y)| {
            let on_head = |h: &(f32, f32)| (h.0 - x).hypot(h.1 - y) < 0.5 * s;
            !repeat(x) && !own.iter().any(|(_, h)| on_head(h))
        });
        let head = |(x, y): (f32, f32)| {
            let near = own
                .iter()
                .filter(|(_, h)| DISTANCE.contains(&((x - h.0) / s)) && (y - h.1).abs() <= MAX_ASIDE * s);
            let cost = |h: &(f32, f32)| (y - h.1).abs() + 0.5 * (x - h.0);
            near.min_by(|a, b| cost(&a.1).total_cmp(&cost(&b.1))).map(|(k, _)| *k)
        };
        dots.filter_map(head).collect()
    }

    /// Is it a stroke from one staff line to the next, like a steep slur? A dot is lower and does not move to the side.
    /// `area`: rows of this width that belong to it
    fn runs_across(&self, area: &[bool], width: usize) -> bool {
        const HEIGHT: f32 = 0.6;
        const ASIDE: f32 = 0.35;
        let s = self.staff.spacing;
        let middles: Vec<f32> = area
            .chunks(width)
            .filter_map(|row| {
                let first = row.iter().position(|&d| d)?;
                let last = row.iter().rposition(|&d| d)?;
                Some((first + last) as f32 / 2.0)
            })
            .collect();
        let (Some(top), Some(bottom)) = (middles.first(), middles.last()) else {
            return false;
        };
        middles.len() as f32 >= HEIGHT * s && (top - bottom).abs() >= ASIDE * s
    }

    /// Is there more than a dot at this place? A tie or slur begins just where a dot could be.
    fn is_stroke_end(&self, x: f32, y: f32) -> bool {
        const RADIUS: f32 = 0.8;
        const DARK: f32 = 0.5;
        /// Dots can touch a staff line that is not quite straight. It goes on to both sides, a curve does not.
        const LINE: f32 = 0.3;
        let on_line =
            |y: i32| (-2..=2).any(|k| (self.staff.step_y(2 * k) - y as f32).abs() < LINE * self.staff.spacing);
        let cover = &self.staff.cover;
        let radius = (RADIUS * self.staff.spacing) as i32;
        let (x, y, width) = (x as i32, y as i32, 2 * radius + 1);
        let mut seen = vec![false; (width * width) as usize];
        let mut sides = [false; 2];
        // The place is a little beside the middle at times, which can be white.
        let core = (0.15 * self.staff.spacing) as i32;
        let mut next: Vec<(i32, i32)> = (-core..=core)
            .flat_map(|dy| (-core..=core).map(move |dx| (dx, dy)))
            .collect();
        while let Some((dx, dy)) = next.pop() {
            if dx.abs().max(dy.abs()) > radius {
                if dx.abs() <= radius || !on_line(y + dy) {
                    return true;
                }
                sides[(dx > 0) as usize] = true;
                continue;
            }
            let (px, py) = (x + dx, y + dy);
            let inside = (0..cover.width() as i32).contains(&px) && (0..cover.height() as i32).contains(&py);
            let place = ((dy + radius) * width + dx + radius) as usize;
            // A single row is the rest of a staff line.
            let row = |y: i32| {
                let y = y as usize;
                // At the height of ledger lines, there usually is none.
                let outside = (y as f32) < self.staff.step_y(5) || y as f32 > self.staff.step_y(-5);
                y < cover.height() && (cover.known(y) || outside) && cover.at(px as usize, y) >= DARK
            };
            let dark = || row(py) && (row(py - 1) || row(py + 1));
            if !inside || seen[place] || !dark() {
                continue;
            }
            seen[place] = true;
            next.extend([(dx - 1, dy), (dx + 1, dy), (dx, dy - 1), (dx, dy + 1)]);
        }
        sides[0] != sides[1] || self.runs_across(&seen, width as usize)
    }
}

/// Dust above or below a ledger line is no dot whose other part is hidden by the line.
fn is_dust(staff: &CleanStaff, x: f32, y: f32) -> bool {
    /// Least visible ink of a dot, in square staff spacings
    const MIN_INK: f32 = 0.04;
    let (s, cover) = (staff.spacing, &staff.cover);
    let reach = (0.3 * s) as i32;
    let rows = (y as i32 - reach..=y as i32 + reach)
        .filter(|&row| row >= 0 && (row as usize) < cover.height() && cover.known(row as usize));
    let ink = |row: i32| {
        let columns = (x as i32 - reach).max(0)..(x as i32 + reach + 1).min(cover.width() as i32);
        columns.map(|x| cover.at(x as usize, row as usize)).sum::<f32>()
    };
    rows.map(ink).sum::<f32>() < MIN_INK * s * s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::{Drawing, SPACING};
    use crate::heads::{CUE_SIZE, detect_heads};
    use crate::{detect_rests, glyphs};

    #[test]
    fn gray_black_head_is_no_half_note() {
        assert!(has_no_hole(0.94, 0.11, false) && has_no_hole(0.89, 0.05, false) && has_no_hole(0.94, 0.03, true));
        // The narrow hole of a blurred half note
        assert!(!has_no_hole(0.89, 0.16, false) && !has_no_hole(0.89, 0.1, false) && !has_no_hole(0.8, 0.05, false));
        assert!(!has_no_hole(0.94, 0.11, true) && !has_no_hole(0.89, 0.03, true));
    }

    #[test]
    fn dot_of_a_rest_between_the_usual_heights() {
        let rest = |page: &mut Drawing, step: i32| {
            page.symbol((glyphs::REST_QUARTER.0, &glyphs::REST_QUARTER.1), 700.0, step, 1.0);
        };
        let mut page = Drawing::staff();
        rest(&mut page, 0);
        let at_home = detect_rests(&page.views(), &[], false)[0];
        let dots = |step: i32, dot: i32| {
            let mut page = Drawing::staff();
            rest(&mut page, step);
            let place = (700.0 + 0.95 * SPACING, page.y(dot));
            page.line(place, place, 0.34 * SPACING);
            let views = page.views();
            let up = step as f32 * views[0].spacing / 2.0;
            let mut known = Known {
                rests: vec![Rest {
                    step,
                    view: (at_home.view.0, at_home.view.1 - up),
                    ..at_home
                }],
                ..Known::default()
            };
            let mut doubtful = known.rests.clone();
            dots_of_rests(&views, &Known::default(), &[], &mut doubtful);
            detect_durations(&views, &mut known, &mut []);
            assert_eq!(doubtful[0].dots, known.rests[0].dots);
            known.rests[0].dots
        };
        assert_eq!(dots(2, 3), 1);
        assert_eq!(dots(1, 1), 1);
    }

    #[test]
    fn dot_of_a_rest_at_any_height_above_the_staff() {
        let (origin, rows) = glyphs::REST_QUARTER;
        let dots = |low: f32| {
            let mut page = Drawing::staff();
            page.symbol((origin, &rows), 300.0, 0, 1.0);
            page.symbol((origin - low * glyphs::PER_SPACE_FINE, &rows), 700.0, 8, 1.0);
            let place = (700.0 + 0.95 * SPACING, page.y(8) + (low - 0.7) * SPACING);
            page.line(place, place, 0.34 * SPACING);
            let views = page.views();
            let mut rests = detect_rests(&views, &[], false);
            rests.retain(|r| r.x > 600.0);
            dots_of_rests(&views, &Known::default(), &[], &mut rests);
            rests.iter().map(|r| r.dots).collect::<Vec<_>>()
        };
        for low in [-0.3, -0.2, -0.1, 0.0, 0.1, 0.2, 0.3] {
            assert_eq!(dots(low), [1], "{low}");
        }
    }

    #[test]
    fn dot_of_a_small_rest() {
        let mut page = Drawing::staff();
        let shape = (glyphs::REST_QUARTER.0, &glyphs::REST_QUARTER.1[..]);
        page.symbol(shape, 700.0, 0, 1.0);
        let own = detect_rests(&page.views_with(11.0), &[], false)[0];
        let place = (700.0 + 0.95 * SPACING, page.y(1));
        page.line(place, place, 0.2 * SPACING);
        let views = page.views_with(11.0);
        let dots = |cue: bool| {
            let mut rests = [Rest { cue, ..own }];
            dots_of_rests(&views, &Known::default(), &[], &mut rests);
            rests[0].dots
        };
        assert_eq!((dots(false), dots(true)), (0, 1));
    }

    #[test]
    fn tiny_dots_beside_all_heads_of_a_small_chord() {
        let dots = |steps: &[i32]| {
            let mut page = Drawing::staff();
            for x in [200.0, 280.0, 360.0] {
                page.head(x, -5, CUE_SIZE);
                page.stem(x, -5, CUE_SIZE, page.y(-10));
            }
            for step in [-7, -9] {
                page.head(700.0, step, CUE_SIZE);
            }
            page.stem(700.0, -7, CUE_SIZE, page.y(-14));
            for &step in steps {
                let place = (700.0 + 0.85 * SPACING, page.y(step));
                page.line(place, place, 0.2 * SPACING);
            }
            let (views, mut known) = (page.views(), Known::default());
            let mut heads = detect_heads(&views, &known);
            detect_durations(&views, &mut known, &mut heads);
            let own = heads.iter().filter(|h| h.x > 600.0);
            own.map(|h| h.dots).collect::<Vec<_>>()
        };
        assert_eq!(dots(&[-7, -9]), [1, 1]);
        assert_eq!(dots(&[-7]), [0, 0]);
    }

    #[test]
    fn own_flag_among_the_beams_of_another_voice() {
        assert_eq!(among_beamed(&[(8, 1)], true, 16), [(8, 1), (16, 2)]);
        // Without a trace of a flag, or in the same voice
        assert_eq!(among_beamed(&[(2, 3)], true, 16), [(16, 1)]);
        assert_eq!(among_beamed(&[(8, 1)], false, 16), [(16, 1)]);
    }

    #[test]
    fn stem_ends_at_its_beam_and_not_in_the_text() {
        // Length of the second of two stems, which goes on beyond the beam
        let length = |beam: bool| {
            let mut page = Drawing::staff();
            let s = SPACING;
            let y = page.y(0);
            let mut stems = [(500.0, 3.5), (600.0, 5.0)].map(|(x, length)| {
                page.head(x, 0, 1.0);
                page.stem(x, 0, 1.0, y - length * s)
            });
            stems.sort_by(f32::total_cmp);
            if beam {
                page.line((stems[0], y - 3.25 * s), (stems[1], y - 3.25 * s), 0.5 * s);
            }
            let views = page.views();
            let mut heads = detect_heads(&views, &Known::default());
            detect_durations(&views, &mut Known::default(), &mut heads);
            assert_eq!(heads.len(), 2);
            assert_eq!(heads[1].value, if beam { 8 } else { 4 });
            (heads[1].y - heads[1].stem_end.unwrap().1) / s
        };
        assert!((length(true) - 3.5).abs() < 0.15, "{}", length(true));
        assert!((length(false) - 5.0).abs() < 0.15, "{}", length(false));
    }

    #[test]
    fn blurred_line_behind_a_stem_does_not_prolong_it() {
        // Where the stem ends that seems to reach over a staff line to `seen`, but is only printed up to `end`
        let tip = |end: f32, seen: f32| {
            let mut page = Drawing::staff();
            let s = SPACING;
            let (x, middle) = (600.0, page.y(0));
            page.line((x, middle - 3.0 * s), (x, middle + end * s), 2.0);
            let views = page.views();
            let view = &views[0];
            let marks = Marks {
                staff: view,
                bars: &[],
                old: false,
                coarse: false,
                worn: false,
            };
            let stem = Stem {
                x: view.geometry.from_page(x, middle).0,
                tip: view.step_y(0) + seen * view.spacing,
                head: view.step_y(5),
                sign: -1.0,
                size: 1.0,
                small: false,
                shared: false,
                heads: vec![0],
            };
            marks
                .end_before_line(&stem)
                .map(|tip| (tip - view.step_y(0)) / view.spacing)
        };
        assert!(
            tip(0.7, 1.4).is_some_and(|end| (end - 0.7).abs() < 0.15),
            "{:?}",
            tip(0.7, 1.4)
        );
        assert_eq!(tip(1.4, 1.4), None);
        // The rows of the line hide the end.
        assert_eq!(tip(0.9, 1.05), None);
    }

    #[test]
    fn paper_between_two_blurred_flags() {
        // The second flag, and how far from the stem the two merge
        let read = |second: bool, merged: f32| {
            let s = SPACING;
            let mut page = Drawing::staff();
            page.head(400.0, -5, 1.0);
            let tip = page.y(2);
            let x = page.stem(400.0, -5, 1.0, tip);
            let flag = |page: &mut Drawing, y: f32| {
                let curve = [(0.0, 0.2), (0.45, 0.55), (0.85, 1.0), (0.95, 1.6)];
                for part in curve.map(|(right, down)| (x + right * s, y + down * s)).windows(2) {
                    page.line(part[0], part[1], 0.3 * s);
                }
            };
            flag(&mut page, tip);
            if second {
                flag(&mut page, tip + 0.9 * s);
            }
            let end = tip + if second { 1.4 } else { 0.7 } * s;
            page.line(
                (x + 0.5 * merged * s, tip + 0.2 * s),
                (x + 0.5 * merged * s, end),
                merged * s,
            );
            let (views, mut known) = (page.views(), Known::default());
            let mut heads = detect_heads(&views, &known);
            detect_durations(&views, &mut known, &mut heads);
            assert_eq!((heads.len(), heads[0].step), (1, -5));
            heads[0].value
        };
        assert_eq!(read(true, 0.55), 16);
        assert_eq!(read(false, 0.55), 8);
    }

    #[test]
    fn blurred_line_inside_a_beam_is_no_short_beam() {
        // Values of two notes whose beam is right above a staff line, which has this thickness at the second one
        let read = |line: f32, hook: bool| {
            let mut page = Drawing::staff();
            let (s, y) = (SPACING, page.y(2));
            let tip = y - 0.95 * s;
            let xs = [400.0, 500.0].map(|x| {
                page.head(x, -5, 1.0);
                page.stem(x, -5, 1.0, tip)
            });
            for step in [-4, -2, 0, 2, 4] {
                page.line((40.0, page.y(step)), (1360.0, page.y(step)), 0.3 * s);
            }
            page.line((xs[1] - 1.2 * s, y), (xs[1], y), line * s);
            page.line((xs[0], tip + 0.3 * s), (xs[1], tip + 0.3 * s), 0.6 * s);
            if hook {
                page.line((xs[1] - s, tip + s), (xs[1], tip + s), 0.5 * s);
            }
            let (views, mut known) = (page.views(), Known::default());
            let mut heads = detect_heads(&views, &known);
            detect_durations(&views, &mut known, &mut heads);
            heads.sort_by(|a, b| a.x.total_cmp(&b.x));
            heads.iter().map(|h| h.value).collect::<Vec<_>>()
        };
        assert_eq!(read(0.36, false), [8, 8]);
        assert_eq!(read(0.36, true), [8, 16]);
        assert_eq!(read(0.1, true), [8, 16]);
    }

    #[test]
    fn pale_stem_goes_on_to_a_short_steep_beam() {
        // Length of a stem with a gap in it that ends at a stroke with this slope
        let length = |slope: Option<f32>| {
            let mut page = Drawing::staff();
            let (s, x, head) = (SPACING, 600.0, page.y(-5));
            let end = head - 4.3 * s;
            page.line((x, head), (x, head - 2.8 * s), 2.0);
            page.line((x, head - 3.4 * s), (x, end), 2.0);
            if let Some(slope) = slope {
                let y = end + 0.25 * s;
                page.line((x - 2.0 * s, y - 2.0 * s * slope), (x + 1.0, y), 0.5 * s);
            }
            let views = page.views();
            let (view, known) = (&views[0], Known::default());
            let marks = Marks {
                staff: view,
                bars: &[],
                old: known.old,
                coarse: false,
                worn: false,
            };
            let place = |y: f32| view.geometry.from_page(x, y);
            let mut stem = Stem {
                x: place(end).0,
                tip: place(end).1,
                head: place(head).1,
                sign: 1.0,
                size: 1.0,
                small: false,
                shared: false,
                heads: vec![0],
            };
            marks.leave_text(&mut stem);
            (stem.head - stem.tip) / view.spacing
        };
        for slope in [0.0, 0.25, -0.25] {
            assert!(
                (length(Some(slope)) - 4.3).abs() < 0.1,
                "{slope}: {}",
                length(Some(slope))
            );
        }
        assert!(length(None) < 3.0);
    }

    #[test]
    fn stem_does_not_end_at_a_gap_before_its_beam() {
        let mut page = Drawing::staff();
        for x in [500.0, 560.0] {
            page.head(x, 0, 1.0);
            page.stem(x, 0, 1.0, page.y(8));
        }
        let views = page.views();
        let (view, s) = (&views[0], views[0].spacing);
        let found = detect_heads(&views, &Known::default());
        // Length of the second stem, which seems to end earlier
        let length = |first: f32, count: u32| {
            let mut heads = found.clone();
            let mut stems = stems(view, 0, &heads);
            (stems[0].tip, stems[1].tip) = (stems[0].head - first * s, stems[1].head - 2.0 * s);
            let beams = [
                Beams {
                    count,
                    ..Beams::default()
                },
                Beams::default(),
            ];
            shorten_stems(view, &stems, &beams, &mut heads);
            (stems[1].head - heads[1].tip.unwrap().1) / s
        };
        assert!((length(4.0, 1) - 4.0).abs() < 0.2, "{}", length(4.0, 1));
        assert!((length(2.8, 1) - 2.0).abs() < 0.1);
        assert!((length(4.0, 0) - 2.0).abs() < 0.1);
    }

    /// Notes on the lowest space in a small image, whose stems end at the second line and this far beyond it.
    /// `line`, `beam`: thickness of the staff lines and of the beam at the second one
    fn small_notes(tips: &[f32], line: f32, beam: f32) -> Vec<NoteHead> {
        notes_up_to(2, tips, line, beam, false)
    }

    /// The same with stems up to a `step`, in a small image or a `worn` copy of the usual size
    fn notes_up_to(step: i32, tips: &[f32], line: f32, beam: f32, worn: bool) -> Vec<NoteHead> {
        let mut page = Drawing::staff();
        let (s, y) = (SPACING, page.y(step));
        for k in [-4, -2, 0, 2, 4] {
            page.line((40.0, page.y(k)), (1360.0, page.y(k)), line * s);
        }
        let xs: Vec<f32> = (0..tips.len())
            .map(|k| {
                let x = 400.0 + 60.0 * k as f32;
                page.head(x, -5, 1.0);
                page.stem(x, -5, 1.0, y - tips[k] * s)
            })
            .collect();
        if beam > 0.0 {
            page.line((xs[0], y), (xs[xs.len() - 1], y), beam * s);
        }
        let views = if worn { page.views() } else { page.small_views() };
        let mut known = Known {
            broken: worn,
            ..Known::default()
        };
        let mut heads = detect_heads(&views, &known);
        detect_durations(&views, &mut known, &mut heads);
        heads.sort_by(|a, b| a.x.total_cmp(&b.x));
        heads
    }

    fn small_values(tips: &[f32], line: f32, beam: f32) -> Vec<u32> {
        let heads = small_notes(tips, line, beam);
        heads.iter().map(|h| h.value).collect()
    }

    #[test]
    fn thin_beam_on_a_staff_line_has_no_gap() {
        for n in [4, 5] {
            let heads = small_notes(&vec![0.0; n], 0.2, 0.28);
            let read = heads.iter().map(|h| (h.value, h.beam));
            let all = (0..n).map(|k| (8, k + 1 < n));
            assert_eq!(read.collect::<Vec<_>>(), all.collect::<Vec<_>>());
        }
    }

    #[test]
    fn second_beam_on_a_staff_line_goes_on() {
        // Beams of the middle one of three parts, of which only one was found. The second beam is there as thick as this.
        let found = |second: f32| {
            let mut page = Drawing::staff();
            let (s, y) = (SPACING, page.y(2));
            let xs: Vec<f32> = (0..4).map(|k| 400.0 + 60.0 * k as f32).collect();
            page.line((40.0, y), (1360.0, y), 0.25 * s);
            page.line((xs[0], y - BEAM_DISTANCE * s), (xs[3], y - BEAM_DISTANCE * s), 0.5 * s);
            for (k, beam) in [0.5, second, 0.5].into_iter().enumerate() {
                page.line((xs[k], y), (xs[k + 1], y), beam * s);
            }
            let views = page.small_views();
            let view = &views[0];
            let marks = Marks {
                staff: view,
                bars: &[],
                old: false,
                coarse: true,
                worn: false,
            };
            let zoom = 6.8 / SPACING;
            let stems = xs.iter().map(|x| {
                let place = |y: f32| view.geometry.from_page(x * zoom, y * zoom);
                Stem {
                    x: place(y).0,
                    tip: place(y - (BEAM_DISTANCE + 0.25) * s).1,
                    head: place(y + 3.0 * s).1,
                    sign: 1.0,
                    size: 1.0,
                    small: false,
                    shared: false,
                    heads: vec![0],
                }
            });
            let stems: Vec<Stem> = stems.collect();
            let mut links = vec![(0, 1), (1, 2), (2, 3)];
            let start = marks.offset(0, 1.0);
            let part = |n: u32| (n, 0.0, start);
            let mut sides = [
                [part(0), part(2)],
                [part(2), part(1)],
                [part(1), part(2)],
                [part(2), part(0)],
            ];
            marks.close_gaps(&stems, &mut links, &mut sides, &mut [Beams::default(); 4]);
            sides[1][1].0
        };
        assert_eq!(found(0.5), 2);
        assert_eq!(found(0.0), 1);
    }

    #[test]
    fn dark_staff_line_of_a_small_image_is_no_beam() {
        assert_eq!(small_values(&[0.0; 2], 0.3, 0.0), [4, 4]);
        assert_eq!(small_values(&[0.0; 2], 0.3, 0.55), [8, 8]);
        // Worn beams are thin, too.
        assert_eq!(small_values(&[0.0; 2], 0.12, 0.24), [8, 8]);
    }

    #[test]
    fn single_stem_that_goes_on_into_a_slur_has_no_second_beam() {
        assert_eq!(small_values(&[0.25, 1.2, 0.25], 0.1, 0.55), [8, 8, 8]);
    }

    #[test]
    fn pale_end_of_a_stem_goes_on_to_the_beam_of_its_neighbor() {
        // Gray of the last part of the second stem, and how much is missing at the beam
        let values = |gray: Option<u8>, bare: f32| {
            let mut page = Drawing::staff();
            let (s, y) = (SPACING, page.y(7));
            for x in [400.0, 580.0] {
                page.head(x, 0, 1.0);
            }
            page.stem(400.0, 0, 1.0, y);
            let x = page.stem(580.0, 0, 1.0, y + 0.95 * s);
            if let Some(gray) = gray {
                page.pale(gray, |p| p.line((x, y + bare * s), (x, y + 0.95 * s), 3.0));
            }
            page.line((400.0 + 0.55 * s, y), (x, y), 0.5 * s);
            let (views, mut known) = (page.views(), Known::default());
            let mut heads = detect_heads(&views, &known);
            detect_durations(&views, &mut known, &mut heads);
            heads.iter().map(|h| h.value).collect::<Vec<_>>()
        };
        assert_eq!([values(Some(190), 0.0), values(None, 0.0)], [[8, 8], [8, 4]]);
        assert_eq!([0.45, 0.65].map(|bare| values(Some(190), bare)), [[8, 8], [8, 4]]);
    }

    #[test]
    fn two_stems_that_go_on_into_a_slur_have_no_second_beam() {
        assert_eq!(small_values(&[0.25, 0.25, 1.2, 0.95], 0.1, 0.55), [8; 4]);
        assert_eq!(small_values(&[0.25, 0.25, 1.2, 0.7], 0.1, 0.55), [8; 4]);
    }

    #[test]
    fn uneven_beam_and_thick_staff_line_in_a_worn_copy() {
        let values = |step: i32, line: f32, beam: f32| {
            let heads = notes_up_to(step, &[0.0; 2], line, beam, true);
            heads.iter().map(|h| h.value).collect::<Vec<_>>()
        };
        assert_eq!(values(3, 0.12, 0.5), [8, 8]);
        assert_eq!(values(3, 0.12, 0.3), [8, 8]);
        assert_eq!(values(2, 0.3, 0.0), [4, 4]);
    }

    #[test]
    fn three_beams_with_ragged_edges_in_a_worn_copy() {
        // Number of beams if each one has an uneven lower edge. `tip`: how far the stems go beyond the middle of the outer one
        let found = |beams: i32, tip: f32, worn: bool| {
            let mut page = Drawing::staff();
            let (s, y) = (SPACING, page.y(9));
            for k in 0..beams {
                let y = y + k as f32 * BEAM_DISTANCE * s;
                page.line((400.0, y), (480.0, y), 0.5 * s);
                for x in (402..480).step_by(7) {
                    page.line((x as f32, y + 0.3 * s), (x as f32 + 4.0, y + 0.3 * s), 0.14 * s);
                }
            }
            let views = page.views();
            let marks = Marks {
                staff: &views[0],
                bars: &[],
                old: false,
                coarse: false,
                worn,
            };
            let at = |x: f32| views[0].geometry.from_page(x, y - tip * s);
            marks.levels(at(400.0), at(480.0), 1.0, 1.0).0
        };
        for beams in 1..=3 {
            for tip in [0.1, 0.25, 0.4] {
                assert_eq!(found(beams, tip, true), beams as u32, "{beams} {tip}");
            }
        }
    }

    #[test]
    fn short_beam_in_a_worn_copy_is_not_uneven() {
        let found = |length: f32, thick: f32, worn: bool| {
            let mut page = Drawing::staff();
            let (s, y) = (SPACING, page.y(7));
            page.line((380.0, y), (520.0, y), thick * s);
            let views = page.views();
            let marks = Marks {
                staff: &views[0],
                bars: &[],
                old: false,
                coarse: false,
                worn,
            };
            let at = |x: f32| views[0].geometry.from_page(x, y);
            marks.is_band(at(400.0), at(400.0 + length * s), 1.0)
        };
        assert!(found(3.0, 0.27, true) && !found(3.0, 0.27, false));
        assert!(!found(0.5, 0.27, true));
        assert!(found(0.5, 0.5, true) && found(0.5, 0.5, false));
    }

    #[test]
    fn thin_line_beyond_a_beam() {
        // Number of beams between stems that end at the inner one
        let found = |outer: f32, small: bool| {
            let mut page = Drawing::staff();
            let (s, y) = (SPACING, page.y(7));
            let above = y - BEAM_DISTANCE * s;
            page.line((400.0, y), (480.0, y), 0.5 * s);
            page.line((380.0, above), (500.0, above), outer * s);
            let (views, zoom) = if small {
                (page.small_views(), 6.8 / SPACING)
            } else {
                (page.views(), 1.0)
            };
            let marks = Marks {
                staff: &views[0],
                bars: &[],
                old: false,
                coarse: small,
                worn: false,
            };
            let tip = |x: f32| views[0].geometry.from_page(x * zoom, (y - 0.25 * s) * zoom);
            marks.levels(tip(400.0), tip(480.0), 1.0, 1.0).0
        };
        for small in [true, false] {
            assert_eq!([found(0.5, small), found(0.2, small)], [2, 1], "{small}");
        }
    }

    #[test]
    fn dotted_stems_reach_the_ends_of_their_beam_in_a_small_photo() {
        // Length of two stems that seem to end after one spacing. `dots`: distance between the dots of the rest, `beyond`: how far
        // the beam goes on beyond the second one
        let lengths = |dots: Option<i32>, beyond: f32, beam: f32| {
            let mut page = Drawing::staff();
            let (s, xs, head) = (SPACING, [400.0, 480.0], page.y(-3));
            let end = head + 3.5 * s;
            for x in xs {
                page.line((x, head), (x, head + s), 3.0);
                let places = (0..50).map(|k| head + 1.2 * s + (k * dots.unwrap_or(100)) as f32);
                for y in places.filter(|&y| y < end && dots.is_some()) {
                    page.line((x, y), (x, y), 3.0);
                }
            }
            let y = end - 0.25 * s;
            page.line((xs[0], y), (xs[1] + beyond * s, y), beam * s);
            let views = page.small_views();
            let (view, zoom) = (&views[0], 6.8 / SPACING);
            let marks = Marks {
                staff: view,
                bars: &[],
                old: false,
                coarse: true,
                worn: false,
            };
            let stem = |x: f32| {
                let place = |y: f32| view.geometry.from_page(x * zoom, y * zoom);
                Stem {
                    x: place(head).0,
                    tip: place(head + s).1,
                    head: place(head).1,
                    sign: -1.0,
                    size: 1.0,
                    small: false,
                    shared: false,
                    heads: vec![0],
                }
            };
            let mut stems = xs.map(stem);
            marks.reach_ends_of_beams(&mut stems);
            stems.map(|stem| ((stem.tip - stem.head) / view.spacing).round() as i32)
        };
        for length in lengths(Some(6), 0.0, 0.5) {
            assert!((3..=4).contains(&length), "{length}");
        }
        // Without any ink, with a line that goes on, and with one that is too thin
        assert_eq!(lengths(None, 0.0, 0.5), [1, 1]);
        assert_eq!(lengths(Some(6), 2.0, 0.5), [1, 1]);
        assert_eq!(lengths(Some(6), 0.0, 0.1), [1, 1]);
    }

    #[test]
    fn slur_along_a_beam_in_a_small_photo() {
        // Distances of the notes and of the slur, and the stems that go on into it
        for (apart, up, long) in [(2.0, 0.75, 0..0), (2.5, 0.9, 2..4)] {
            let mut page = Drawing::staff();
            let (s, y) = (SPACING, page.y(7));
            for k in 0..5 {
                let x = 400.0 + apart * s * k as f32;
                page.head(x, 1, 1.0);
                page.stem(x, 1, 1.0, if long.contains(&k) { y - up * s } else { y });
            }
            let (x, width) = (400.0 + 0.55 * s, 4.0 * apart * s);
            page.line((x, y), (x + width, y), 0.5 * s);
            let at = |k: i32| {
                let t = k as f32 / 12.0;
                let height = up + 0.25 - (2.0 * t - 1.0).powi(4) * (up + 0.1);
                (x + t * width, y - height * s)
            };
            for k in 0..12 {
                page.line(at(k), at(k + 1), 0.25 * s);
            }
            let (views, mut known) = (page.small_views(), Known::default());
            let mut heads = detect_heads(&views, &known);
            detect_durations(&views, &mut known, &mut heads);
            assert_eq!(heads.iter().map(|h| h.value).collect::<Vec<_>>(), [8; 5], "{apart}");
        }
    }

    #[test]
    fn single_small_note_under_a_beam() {
        // `share`: ink at the edge of the small one
        let small = |sizes: &[f32], length: f32, share: f32| {
            let stem = |k: usize| Stem {
                x: 3.0 * SPACING * k as f32,
                tip: 100.0,
                head: 100.0 + length * SPACING,
                sign: 1.0,
                size: sizes[k],
                small: false,
                shared: false,
                heads: vec![k],
            };
            let stems: Vec<Stem> = (0..sizes.len()).map(stem).collect();
            let beams = (0..sizes.len()).map(|k| Beams {
                count: 1,
                next: k + 1 < sizes.len(),
                ..Default::default()
            });
            let edge = |k: usize| if sizes[k] < 1.0 { share } else { 0.6 };
            seemingly_small(&stems, &beams.collect::<Vec<_>>(), SPACING, edge)
        };
        assert_eq!(small(&[1.0, 0.75, 1.0, 1.0], 3.5, 0.5), [1]);
        // It is really small.
        assert!(small(&[1.0, 0.75, 1.0, 1.0], 3.5, 0.3).is_empty());
        // Grace notes, and those that may be some
        assert!(small(&[1.0, 0.75, 0.75, 1.0], 3.5, 0.5).is_empty());
        assert!(small(&[1.0, 0.75, 1.0], 2.2, 0.5).is_empty());
        assert!(small(&[1.0, 0.75], 3.5, 0.5).is_empty());
    }

    #[test]
    fn one_beam_less_at_the_end_of_a_group() {
        let odd = |counts: &[u32]| {
            let stem = |k: usize| Stem {
                x: 3.0 * SPACING * k as f32,
                tip: 100.0,
                head: 170.0,
                sign: 1.0,
                size: 1.0,
                small: false,
                shared: false,
                heads: vec![k],
            };
            let stems: Vec<Stem> = (0..counts.len()).map(stem).collect();
            let beams = counts.iter().enumerate().map(|(k, &count)| Beams {
                count,
                next: k + 1 < counts.len(),
                ..Default::default()
            });
            lacking_a_beam(&stems, &beams.collect::<Vec<_>>())
        };
        assert_eq!(odd(&[3, 3, 3, 2]), [3]);
        assert_eq!(odd(&[1, 2, 2, 2]), [0]);
        // A common pattern, and one that says nothing
        assert!(odd(&[1, 2, 2]).is_empty());
        assert!(odd(&[2, 3, 3, 2]).is_empty());
    }

    /// Dots of a half note at this step, drawn at these places in staff spacings from the middle of the head.
    fn dots_beside(step: i32, draw: impl Fn(&mut Drawing, &dyn Fn(f32, f32) -> (f32, f32))) -> u32 {
        let s = SPACING;
        let mut page = Drawing::staff();
        page.hollow_head(400.0, step);
        page.stem(400.0, step, 1.0, page.y(step - 7));
        for line in (6..=step).step_by(2) {
            let y = page.y(line);
            page.line((400.0 - 0.9 * s, y), (400.0 + 0.9 * s, y), 0.12 * s);
        }
        let middle = page.y(step);
        draw(&mut page, &|x, y| (400.0 + x * s, middle + y * s));
        let (views, mut known) = (page.views(), Known::default());
        let mut heads = detect_heads(&views, &known);
        detect_durations(&views, &mut known, &mut heads);
        assert_eq!((heads.len(), heads[0].step), (1, step));
        heads[0].dots
    }

    #[test]
    fn dots_beside_ledger_lines_that_are_far_apart() {
        let dot = |page: &mut Drawing, place: (f32, f32)| page.line(place, place, 0.35 * SPACING);
        let two = |up: f32| {
            dots_beside(9, |page, at| {
                dot(page, at(1.3, up));
                dot(page, at(2.6, up));
            })
        };
        assert_eq!(two(-0.5), 2);
        // The upper end of a digit 1 beside the note
        let digit = dots_beside(10, |page, at| page.line(at(1.3, -0.4), at(1.3, 0.4), 0.28 * SPACING));
        assert_eq!(digit, 0);
    }

    /// Value of a small note whose stem begins at a line of the staff, with one flag that begins right below it.
    fn value_with_small_flag(size: f32, line: f32) -> u32 {
        let s = SPACING;
        let mut page = Drawing::staff();
        for step in [-4, -2, 0, 2, 4] {
            let y = page.y(step);
            page.line((150.0, y), (1250.0, y), line);
        }
        page.head(400.0, -1, size);
        let y = page.y(4);
        let x = page.stem(400.0, -1, size, y);
        let (low, right) = (y + 0.18 * s, x + 0.7 * size * s);
        page.line((x, low), (right, low + 0.5 * s), 3.0);
        page.line((right, low + 0.5 * s), (right - 0.05 * size * s, low + 1.2 * s), 3.0);
        let (views, mut known) = (page.views(), Known::default());
        let mut heads = detect_heads(&views, &known);
        detect_durations(&views, &mut known, &mut heads);
        assert_eq!((heads.len(), heads[0].step), (1, -1));
        heads[0].value
    }

    #[test]
    fn single_flag_that_bends_back_to_its_stem() {
        assert_eq!(value_with_small_flag(0.65, 2.0), 8);
    }

    #[test]
    fn blurred_corners_at_staff_lines_are_no_second_flag() {
        let read = |flag: bool| {
            let s = SPACING;
            let mut page = Drawing::staff();
            page.head(400.0, 6, 1.0);
            let tip = page.y(-2);
            let x = page.stem(400.0, 6, 1.0, tip);
            for step in [-4, -2, 0, 2, 4] {
                page.line((150.0, page.y(step)), (1250.0, page.y(step)), 0.2 * s);
            }
            for y in [page.y(0), page.y(2)] {
                page.line((x, y), (x + 0.5 * s, y), 0.3 * s);
            }
            let curve =
                [(0.0, 0.1), (0.35, 0.9), (0.8, 1.6), (0.85, 2.8)].map(|(right, up)| (x + right * s, tip - up * s));
            for part in curve.windows(2).filter(|_| flag) {
                page.line(part[0], part[1], 0.2 * s);
            }
            let (views, mut known) = (page.views(), Known::default());
            let mut heads = detect_heads(&views, &known);
            detect_durations(&views, &mut known, &mut heads);
            assert_eq!((heads.len(), heads[0].step), (1, 6));
            let others = heads[0].alternatives.iter().map(|a| a.value).collect::<Vec<_>>();
            (heads[0].value, others)
        };
        assert_eq!(read(true), (8, vec![]));
        // Something else at the tip is only a doubtful flag.
        assert_eq!(read(false), (8, vec![4]));
    }

    #[test]
    fn blurred_line_at_the_tip_is_no_flag() {
        let s = SPACING;
        let read = |line: f32, flag: bool| {
            let mut page = Drawing::staff();
            page.head(700.0, -2, 1.0);
            let y = page.y(4);
            let x = page.stem(700.0, -2, 1.0, y - 0.85 * s);
            page.line((x + 2.0, y), (x + 3.0 * s, y), line);
            if flag {
                page.line((x, y - 0.7 * s), (x + 0.7 * s, y + 0.8 * s), 0.35 * s);
            }
            let (views, mut known) = (page.views(), Known::default());
            let mut heads = detect_heads(&views, &known);
            detect_durations(&views, &mut known, &mut heads);
            heads[0].value
        };
        assert_eq!(read(0.35 * s, false), 4);
        assert_eq!(read(0.35 * s, true), 8);
    }

    #[test]
    fn pale_flag_of_a_small_note() {
        let s = SPACING;
        let read = |flag: bool, gray: u8| {
            let mut page = Drawing::staff();
            page.head(400.0, 6, 0.75);
            let y = page.y(12);
            let x = page.stem(400.0, 6, 0.75, y);
            // Without a flag, there is only a dash beside the tip.
            let steps = if flag {
                [(0.5, 0.9), (0.8, 1.5)]
            } else {
                [(0.5, 0.0), (0.8, 0.0)]
            };
            let mut at = (x, y + 0.3 * s);
            for (right, down) in steps {
                let next = (x + right * s, y + down * s);
                page.pale(gray, |page| page.line(at, next, 0.3 * s));
                at = next;
            }
            let (views, mut known) = (page.views(), Known::default());
            let mut heads = detect_heads(&views, &known);
            assert_eq!((heads.len(), heads[0].size), (1, 0.75));
            let marks = Marks {
                staff: &views[0],
                bars: &[],
                old: false,
                coarse: false,
                worn: false,
            };
            let found = marks.is_pale_flag(&stems(&views[0], 0, &heads)[0]);
            detect_durations(&views, &mut known, &mut heads);
            (found, heads[0].value)
        };
        assert_eq!(read(true, 130), (true, 8));
        assert!(!read(false, 130).0);
    }

    #[test]
    fn thick_staff_lines_are_no_flags_of_small_notes() {
        assert_eq!(value_with_small_flag(0.7, 5.0), 8);
    }

    #[test]
    fn dust_at_a_ledger_line_is_no_dot() {
        let read = |size: f32| {
            let mut page = Drawing::staff();
            // Right above a line of the staff, which hides the lower part
            let place = (400.0, page.y(0) - 0.2 * SPACING);
            page.line(place, place, size * SPACING);
            let view = &page.views()[0];
            let (x, y) = view.geometry.from_page(400.0, page.y(0));
            is_dust(view, x, y)
        };
        assert!(read(0.1) && !read(0.3));
    }

    #[test]
    fn steep_slur_between_two_lines_is_no_dot() {
        let s = SPACING;
        let stroke = |aside: f32| dots_beside(3, |page, at| page.line(at(1.0, -0.45), at(1.0 + aside, 0.45), 0.2 * s));
        assert_eq!(stroke(0.65), 0);
        assert_eq!(stroke(0.75), 0);
        let dot = dots_beside(3, |page, at| page.line(at(1.3, 0.0), at(1.3, 0.0), 0.35 * s));
        assert_eq!(dot, 1);
    }

    #[test]
    fn a_slur_that_begins_at_the_tip_is_a_doubtful_flag() {
        let s = SPACING;
        let read = |slur: bool| {
            let mut page = Drawing::staff();
            page.head(400.0, 0, 1.0);
            let tip = page.y(8);
            let x = page.stem(400.0, 0, 1.0, tip);
            // Away from the head like a slur, or towards it like a flag
            let end = if slur { tip - 1.1 * s } else { tip + 2.2 * s };
            page.line((x, tip + 0.5 * s), (x + 1.3 * s, end), 0.3 * s);
            let (views, mut known) = (page.views(), Known::default());
            let mut heads = detect_heads(&views, &known);
            detect_durations(&views, &mut known, &mut heads);
            assert_eq!((heads.len(), heads[0].value), (1, 8));
            heads[0].alternatives.iter().any(|a| a.value == 4 && a.cost == 1)
        };
        assert!(read(true));
        assert!(!read(false));
    }

    #[test]
    fn dot_beside_a_head_of_two_voices() {
        let s = SPACING;
        let values = |count: usize| {
            let mut page = Drawing::staff();
            let (y, beam) = (page.y(-1), page.y(7));
            for k in 0..3 {
                page.head(400.0 + 3.0 * s * k as f32, -1, 1.0);
            }
            let stems = [0.0, 3.0, 6.0].map(|k| page.stem(400.0 + k * s, -1, 1.0, beam));
            page.line((stems[0], beam), (stems[2], beam), 0.5 * s);
            if count > 1 {
                let next = beam + 0.75 * s;
                page.line((stems[1], next), (stems[1] - s, next), 0.5 * s);
            }
            // The other voice with its dot
            page.stem(400.0, -1, 1.0, page.y(-8));
            page.line((400.0 + 1.3 * s, y), (400.0 + 1.3 * s, y), 0.35 * s);
            let (views, mut known) = (page.views(), Known::default());
            let mut heads = detect_heads(&views, &known);
            detect_durations(&views, &mut known, &mut heads);
            let of = |stem: StemDirection| {
                let own = heads.iter().find(|h| h.x < 410.0 && h.stem == Some(stem));
                own.map(|h| (h.value, h.dots))
            };
            [of(StemDirection::Up), of(StemDirection::Down)]
        };
        assert_eq!(values(1), [Some((8, 0)), Some((4, 1))]);
        // A sixteenth completes the dotted eighth.
        assert_eq!(values(2), [Some((8, 1)), Some((4, 1))]);
    }

    #[test]
    fn second_dot_a_little_higher_beside_a_ledger_line() {
        let s = SPACING;
        let dots = |higher: f32| {
            dots_beside(8, |page, at| {
                for (x, y) in [(1.4, -0.4), (2.6, -0.4 - higher)] {
                    let place = at(x, y);
                    page.line(place, place, 0.35 * s);
                }
            })
        };
        assert_eq!((dots(0.0), dots(0.3)), (2, 2));
    }

    #[test]
    fn pale_flag_is_more_likely_than_a_second_dot_too_many() {
        let mut page = Drawing::staff();
        let y = page.y(-1);
        page.hollow_head(400.0, -1);
        page.stem(400.0, -1, 1.0, page.y(6));
        for x in [426.0, 442.0] {
            page.line((x, y), (x, y), 7.0);
        }
        let (views, mut known) = (page.views(), Known::default());
        let mut heads = detect_heads(&views, &known);
        detect_durations(&views, &mut known, &mut heads);
        let less = heads[0].alternatives.iter().find(|a| (a.value, a.dots) == (2, 1));
        assert_eq!((heads[0].dots, less.map(|a| a.cost)), (2, Some(2)));
    }

    #[test]
    fn second_dot_far_from_the_first() {
        let s = SPACING;
        let dots = |apart: f32| {
            let mut page = Drawing::staff();
            page.hollow_head(400.0, -1);
            page.stem(400.0, -1, 1.0, page.y(6));
            let y = page.y(-1);
            for x in [400.0 + 1.3 * s, 400.0 + (1.3 + apart) * s] {
                page.line((x, y), (x, y), 0.35 * s);
            }
            let (views, mut known) = (page.views(), Known::default());
            let mut heads = detect_heads(&views, &known);
            detect_durations(&views, &mut known, &mut heads);
            heads.iter().map(|h| (h.value, h.dots)).collect::<Vec<_>>()
        };
        assert_eq!(dots(0.8), [(2, 2)]);
        assert_eq!(dots(1.25), [(2, 2)]);
        assert_eq!(dots(2.0), [(2, 1)]);
    }

    #[test]
    fn lower_half_of_a_digit_is_no_double_dot() {
        let s = SPACING;
        let dots = |digit: bool| {
            let mut page = Drawing::staff();
            page.head(400.0, 2, 1.0);
            page.stem(400.0, 2, 1.0, page.y(-6));
            let y = page.y(3);
            for x in [400.0 + 1.1 * s, 400.0 + 1.8 * s] {
                page.line((x, y), (x, y), 0.35 * s);
            }
            if digit {
                // The digit goes on above the next line.
                let x = 400.0 + 1.85 * s;
                page.line((x, y - 0.2 * s), (x + 0.1 * s, y - 1.4 * s), 0.2 * s);
            }
            let (views, mut known) = (page.views(), Known::default());
            let mut heads = detect_heads(&views, &known);
            detect_durations(&views, &mut known, &mut heads);
            heads.iter().map(|h| h.dots).collect::<Vec<_>>()
        };
        assert_eq!(dots(false), [2]);
        assert_eq!(dots(true), [0]);
    }

    #[test]
    fn small_flag_at_a_head_of_two_voices() {
        let s = SPACING;
        let values = |lower: bool, flag: bool| {
            let mut page = Drawing::staff();
            page.head(400.0, 4, 1.0);
            let y = page.y(4) - 2.4 * s;
            let x = page.stem(400.0, 4, 1.0, y);
            if lower {
                page.stem(400.0, 4, 1.0, page.y(-3));
            }
            if flag {
                let (low, right) = (y + 0.4 * s, x + 0.7 * s);
                page.line((x, low), (right, low + 0.5 * s), 2.5);
                page.line((right, low + 0.5 * s), (right - 0.05 * s, low + 1.2 * s), 2.0);
            }
            let (views, mut known) = (page.views(), Known::default());
            let mut heads = detect_heads(&views, &known);
            detect_durations(&views, &mut known, &mut heads);
            let value = |up: bool| {
                heads
                    .iter()
                    .find(|h| (h.stem == Some(StemDirection::Up)) == up)
                    .map(|h| h.value)
            };
            [value(true), value(false)]
        };
        assert_eq!(values(true, true), [Some(8), Some(4)]);
        assert_eq!(values(true, false), [Some(4), Some(4)]);
    }

    #[test]
    fn voices_with_one_head_share_the_flag() {
        let mut page = Drawing::staff();
        page.head(700.0, -3, 1.0);
        page.stem(700.0, -3, 1.0, page.y(4));
        let found = detect_heads(&page.views(), &Known::default());
        let note = |stem: StemDirection, value: u32, beam: bool| NoteHead {
            stem: Some(stem),
            value,
            beam,
            ..found[0].clone()
        };
        let (up, down) = (StemDirection::Up, StemDirection::Down);
        let shared = |upper: NoteHead| shared_flags(&[upper, note(down, 4, false)], 0, SPACING);
        assert_eq!(shared(note(up, 8, false)), [(1, 8)]);
        // A beam belongs to one voice only.
        assert_eq!(shared(note(up, 8, true)), []);
        assert_eq!(shared(note(up, 2, false)), []);
    }

    #[test]
    fn dots_of_small_staves_are_further_apart() {
        let s = SPACING;
        let mut page = Drawing::staff();
        page.hollow_head(400.0, -1);
        page.stem(400.0, -1, 1.0, page.y(6));
        let y = page.y(-1);
        for x in [400.0 + 1.3 * s, 400.0 + 2.85 * s] {
            page.line((x, y), (x, y), 0.4 * s);
        }
        let dots = |views: Vec<CleanStaff>| {
            let mut known = Known::default();
            let mut heads = detect_heads(&views, &known);
            detect_durations(&views, &mut known, &mut heads);
            heads.iter().map(|h| (h.value, h.dots)).collect::<Vec<_>>()
        };
        assert_eq!(dots(page.views_with(11.4)), [(2, 2)]);
        assert_eq!(dots(page.views_with(16.0)), [(2, 1)]);
    }

    #[test]
    fn an_eighth_with_a_sixteenth_can_have_lost_its_dot() {
        // Can the first note be dotted if a second beam reaches from the last one this far to the left?
        let read = |short: f32, notes: usize| {
            let s = SPACING;
            let mut page = Drawing::staff();
            let tip = page.y(6);
            let last = 400.0 + 100.0 * (notes - 1) as f32;
            let mut stems = Vec::new();
            for k in 0..notes {
                let x = 400.0 + 100.0 * k as f32;
                page.head(x, -1, 1.0);
                stems.push(page.stem(x, -1, 1.0, tip));
            }
            page.line((stems[0], tip), (stems[notes - 1], tip), 0.5 * s);
            if short > 0.0 {
                let y = tip + 0.75 * s;
                page.line((stems[notes - 1] - short * s, y), (stems[notes - 1], y), 0.5 * s);
            }
            let (views, mut known) = (page.views(), Known::default());
            let mut heads = detect_heads(&views, &known);
            detect_durations(&views, &mut known, &mut heads);
            heads.sort_by(|a, b| a.x.total_cmp(&b.x));
            assert_eq!((heads.len(), heads[0].value, heads[0].dots), (notes, 8, 0));
            assert!((heads[notes - 1].x - last).abs() < 0.2 * s);
            assert_eq!(heads[notes - 1].value, if short > 0.0 { 16 } else { 8 });
            heads[0].alternatives.iter().any(|a| (a.value, a.dots) == (8, 1))
        };
        assert!(read(1.2, 2));
        assert!(!read(0.0, 2) && !read(1.2, 3));
    }
}

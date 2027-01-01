//! Grace notes: small notes right before a main note, alone or in a group under a beam. They take no time in the measure.

use crate::accidentals::Accidental;
use crate::barlines::Barline;
use crate::heads::{CUE_SIZE, Candidate, HeadKind, Known, NoteHead, StemDirection, Template};
use crate::symbols::CleanStaff;
use serde::{Deserialize, Serialize};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Grace {
    Plain,
    /// With a stroke through the stem.
    Slash,
}

/// Longest group of grace notes.
const MAX_NOTES: usize = 8;
/// Largest distance between the last grace note and its main note, in staff spacings.
const MAX_GAP: f32 = 2.8;
/// Room for an accidental of the main note.
const ACCIDENTAL: f32 = 1.6;
/// Largest distance between two notes of a group.
const MAX_STEP: f32 = 2.4;
/// Notes at the same time are closer together.
const SAME_TIME: f32 = 0.5;

/// Tells grace notes from cue notes, which are as small, but belong to a voice of their own.
pub(crate) fn mark_graces(views: &[CleanStaff], heads: &mut [NoteHead], accidentals: &[Accidental], old: bool) {
    /// The size of the heads in small photos says little, but their stems are shorter as well.
    const SHORT_STEM: f32 = 2.9;
    let short = |h: &NoteHead| {
        let end = h.tip.filter(|_| h.value >= 8);
        end.is_some_and(|t| (t.1 - h.view.1).abs() < SHORT_STEM * views[h.staff].spacing)
    };
    let small = |h: &NoteHead| {
        let view = &views[h.staff];
        // A stroke tells more than the size.
        h.size < 0.9 || view.is_coarse() && short(h) && (h.small || h.value == 8 && !h.beam && has_slash(view, h))
    };
    for (i, view) in views.iter().enumerate() {
        let s = view.spacing;
        let mut own: Vec<usize> = (0..heads.len()).filter(|&k| heads[k].staff == i).collect();
        own.sort_by(|&a, &b| heads[a].view.0.total_cmp(&heads[b].view.0));
        let x = |k: usize| heads[k].view.0;
        // Cue notes sound together with others of the staff.
        let voices: Vec<usize> = own
            .iter()
            .filter(|&&k| {
                let together = |&&o: &&usize| !small(&heads[o]) && (x(o) - x(k)).abs() < SAME_TIME * s;
                small(&heads[k]) && own.iter().any(|o| together(&o))
            })
            .map(|&k| heads[k].measure)
            .collect();
        // The heads of some are too small for a cue note. Below, they are like the others.
        let is_tiny = |&k: &usize| !heads[k].manual && heads[k].size < 0.9 && heads[k].grace == Some(Grace::Plain);
        let tiny: Vec<usize> = own.iter().copied().filter(is_tiny).collect();
        tiny.iter().for_each(|&k| heads[k].grace = None);
        let x = |k: usize| heads[k].view.0;
        let mut found: Vec<(usize, Grace, Option<u32>, bool)> = Vec::new();
        let mut rest = own.as_slice();
        while let Some(start) = rest.iter().position(|&k| small(&heads[k])) {
            rest = &rest[start..];
            let first = &heads[rest[0]];
            let mut count = 1;
            while let Some(&next) = rest.get(count) {
                let (a, b) = (&heads[rest[count - 1]], &heads[next]);
                let joined = b.stem == a.stem && b.measure == a.measure && b.view.0 - a.view.0 < MAX_STEP * s;
                // Neither does the size of a head tell which one under a short beam is the main note.
                let own = small(b) || view.is_coarse() && short(b) && under_beam(a, b, s);
                if !own || !joined {
                    break;
                }
                count += 1;
            }
            let (group, after) = rest.split_at(count);
            rest = after;
            let slash = count == 1 && (has_slash(view, first) || old && has_stub(view, first));
            // Without its flag, the stroke is still there in old prints.
            let sure = |k: usize| heads[k].value >= 8 || old && slash || heads[k].grace.is_some();
            let timeless = |&k: &usize| sure(k) && heads[k].stem.is_some();
            if !group.iter().all(timeless) || count > MAX_NOTES || voices.contains(&first.measure) {
                continue;
            }
            let last = &heads[group[count - 1]];
            // The beam of the notes before and after a grace note can lie right above its stem.
            let before = own.iter().take_while(|&&k| k != group[0]).last().map(|&k| &heads[k]);
            let within =
                before.is_some_and(|b| b.beam && !small(b) && b.stem == first.stem && b.measure == first.measure);
            // If only a stroke tells that it is one, that can also be the end of this beam.
            if within && count == 1 && first.size >= 0.9 && !first.small {
                continue;
            }
            let sign = |m: &NoteHead| {
                accidentals
                    .iter()
                    .any(|a| a.staff == i && (last.x..m.x).contains(&a.x) && (a.step - m.step).abs() < 8)
            };
            let main = after.first().map(|&k| &heads[k]).filter(|m| {
                let gap = MAX_GAP + if sign(m) { ACCIDENTAL } else { 0.0 };
                m.measure == last.measure
                    && !small(m)
                    && (slash || within || !under_beam(last, m, s))
                    && m.view.0 - last.view.0 < gap * s
            });
            // The notes that end a trill stand alone behind it, before the barline.
            let in_measure = |&&k: &&usize| heads[k].measure == first.measure;
            let closing = count > 1
                && first.beam
                && group.iter().all(|&k| heads[k].value >= 16)
                && before.is_some_and(|b| b.measure == first.measure && b.value <= 2)
                && after.iter().all(|k| !in_measure(&k))
                && own.iter().filter(in_measure).filter(|&&k| small(&heads[k])).count() == count;
            if main.is_some() || closing {
                let grace = if slash { Grace::Slash } else { Grace::Plain };
                // Blots in the beams of old prints look like other beams.
                let mut values: Vec<u32> = group.iter().map(|&k| heads[k].value).collect();
                values.sort_unstable();
                let usual = (old || view.is_coarse() && count > 2).then(|| values[count / 2]);
                found.extend(group.iter().map(|&k| (k, grace, usual, k != group[count - 1])));
            }
        }
        // A tiny one can also stand in a measure with cue notes, and even beside one.
        for k in tiny {
            let main = own.iter().map(|&o| &heads[o]).find(|m| m.view.0 > x(k) && !small(m));
            let near = |m: &NoteHead| m.measure == heads[k].measure && m.view.0 - x(k) < MAX_GAP * s;
            if main.is_some_and(near) && found.iter().all(|f| f.0 != k) {
                let slash = has_slash(view, &heads[k]);
                let grace = if slash { Grace::Slash } else { Grace::Plain };
                found.push((k, grace, Some(heads[k].value.max(8)), false));
            }
        }
        // Those that were set by hand stay what they are.
        for (k, grace, usual, leads_on) in found {
            if !heads[k].manual {
                heads[k].grace = Some(grace);
                heads[k].dots = 0;
                heads[k].value = usual.unwrap_or(heads[k].value);
                // The end of the stroke beyond the flag looks like a second flag.
                if grace == Grace::Slash {
                    heads[k].value = 8;
                }
                // The beam above belongs to the main notes.
                heads[k].beam &= leads_on;
            }
        }
    }
}

/// Single grace notes right before a whole note, with a flag and a stroke through the stem. Their heads can be so small that
/// only all of this together tells what they are.
pub(crate) fn slashed_graces(views: &[CleanStaff], heads: &[NoteHead], known: &Known) -> Vec<NoteHead> {
    /// Size of the heads
    const SIZE: f32 = 0.55;
    /// Between both notes
    const APART: Range<f32> = 1.2..MAX_GAP;
    const MAX_STEPS: i32 = 12;
    /// From the head to the end of the stem
    const LENGTH: Range<f32> = 1.7..3.2;
    const MIN_INSIDE: f32 = 0.7;
    const MAX_BESIDE: f32 = 0.35;
    const MAX_BELOW: f32 = 0.25;
    const MIN_FLAG: f32 = 0.7;
    let mut out = Vec::new();
    for (i, view) in views.iter().enumerate().filter(|(_, v)| !v.written && !v.is_coarse()) {
        let (s, cover) = (view.spacing, &view.cover);
        let own: Vec<&NoteHead> = heads.iter().filter(|h| h.staff == i).collect();
        let bars: Vec<&Barline> = known.barlines.iter().filter(|b| b.staff == i).collect();
        let t = Template::normal(SIZE * s * view.head_size);
        // The free end of a stem that goes up from this height
        let stem = |x: f32, y: f32| {
            const MAX_GAP: f32 = 0.15;
            let ink = |y: usize| (-1..=1).any(|d| cover.at((x as i32 + d) as usize, y) >= 0.5);
            let (mut end, mut gap) = (y as usize, 0.0);
            for y in (0..y as usize).rev() {
                if ink(y) {
                    end = if cover.known(y) { y } else { end };
                    gap = 0.0;
                } else {
                    gap += 1.0;
                    if gap > MAX_GAP * s {
                        break;
                    }
                }
            }
            end as f32
        };
        let has_flag = |x: f32, tip: f32| {
            let rows = (tip + 0.3 * s) as usize..(tip + 1.3 * s) as usize;
            let rows: Vec<usize> = rows.filter(|&y| cover.known(y)).collect();
            let columns = (x + 0.15 * s) as usize..((x + 0.75 * s) as usize).min(cover.width());
            let dark = |y: &&usize| columns.clone().any(|x| cover.at(x, **y) >= 0.5);
            rows.iter().filter(dark).count() as f32 >= MIN_FLAG * rows.len().max(1) as f32
        };
        for main in own.iter().filter(|h| h.stem.is_none() && h.size == 1.0) {
            let is_free = |x: f32, y: f32| {
                let near = |h: &&NoteHead| (h.view.0 - x).abs() < s && (h.view.1 - y).abs() < s;
                let between = |b: &&Barline| b.u1 > x - 0.5 * s && b.u0 < main.view.0;
                let page = view.geometry.to_page(x, y);
                let on_sign = known.accidentals.iter().any(|a| a.contains(page.0, page.1));
                let on_mark = known.dynamics.iter().any(|d| d.contains(page.0, page.1));
                !own.iter().any(near) && !bars.iter().any(between) && !on_sign && !on_mark
            };
            let columns = (main.view.0 - APART.end * s).max(s) as i32..(main.view.0 - APART.start * s) as i32;
            let mut best: Option<NoteHead> = None;
            for step in main.step - MAX_STEPS..=main.step + MAX_STEPS {
                let middle = view.step_y(step);
                if middle < 2.0 * s || middle > cover.height() as f32 - s {
                    continue;
                }
                for (x, dy) in columns
                    .clone()
                    .flat_map(|x| (-2..=2).map(move |dy| (x as f32, dy as f32)))
                {
                    let y = middle + dy;
                    let inside = view.cover_solid.mean(x, y, &t.inside);
                    if inside < MIN_INSIDE || cover.mean(x, y, &t.left) > MAX_BESIDE {
                        continue;
                    }
                    let score = inside - 0.35 * cover.mean(x, y, &t.left_corners);
                    if best.as_ref().is_some_and(|b| b.score >= score) || !is_free(x, y) {
                        continue;
                    }
                    let page = view.geometry.to_page(x, y);
                    let with_stem = |side: f32| {
                        let tip = stem(side, y);
                        // The strokes of a sharp go on below it.
                        let below = (y + 0.45 * s) as i32..(y + 0.85 * s) as i32;
                        let above = (y - 1.6 * s) as i32..(y - 0.4 * s) as i32;
                        let second = |x: i32| cover.mean_in(x - 1..x + 1, above.clone()) > 0.8;
                        let left = (side - 0.8 * s) as i32..(side - 0.3 * s) as i32;
                        if cover.mean_in(side as i32 - 2..side as i32 + 3, below) > MAX_BELOW
                            || left.into_iter().any(second)
                            || !has_ledgers(view, (side, y), step)
                        {
                            return None;
                        }
                        let whole = LENGTH.contains(&((y - tip) / s)) && has_flag(side, tip);
                        let head = whole.then(|| NoteHead {
                            step: step_on_ledger(view, (side, y), step),
                            x: page.0,
                            y: page.1,
                            view: (x, y),
                            size: CUE_SIZE,
                            kind: vec![Candidate {
                                value: HeadKind::Filled,
                                p: 1.0,
                            }],
                            stem: Some(StemDirection::Up),
                            tip: Some((side, tip)),
                            stem_end: Some(view.geometry.to_page(side, tip)),
                            score,
                            grace: Some(Grace::Slash),
                            ..(*main).clone()
                        });
                        head.filter(|h| has_slash(view, h))
                    };
                    let side = x + 0.55 * SIZE * s * view.head_size;
                    let found = (-2..=2).find_map(|d| with_stem(side + d as f32));
                    best = found.or(best);
                }
            }
            out.extend(best);
        }
    }
    out
}

/// Ink in a row right behind the stem at `x`, where ledger lines end
fn beside_stem(view: &CleanStaff, x: f32, y: i32) -> f32 {
    let (s, cover) = (view.spacing, &view.cover);
    // The middle of the stem
    let rows = (y as f32 - 1.6 * s) as i32..(y as f32 - 0.6 * s) as i32;
    let ink = |d: &i32| cover.mean_in(x as i32 + d..x as i32 + d + 1, rows.clone());
    let darkest = (-3..=3).map(|d| ink(&d)).fold(0.0, f32::max);
    let dark: Vec<i32> = (-3..=3).filter(|d| ink(d) >= 0.8 * darkest).collect();
    let x = x + dark[dark.len() / 2] as f32;
    let columns = (x + 0.2 * s) as usize..(x + 0.3 * s) as usize + 1;
    if y < 0 || y as usize >= cover.height() || columns.end > cover.width() {
        return 0.0;
    }
    let count = columns.len() as f32;
    columns.map(|x| cover.at(x, y as usize)).sum::<f32>() / count
}

/// Are there ledger lines from the staff to this step? They go on to the right of the stem at `x`.
fn has_ledgers(view: &CleanStaff, (x, y): (f32, f32), step: i32) -> bool {
    const MIN_INK: f32 = 0.5;
    let s = view.spacing;
    let row = |y: i32| beside_stem(view, x, y);
    (3..=step.abs() / 2).all(|k| {
        // Those of small notes can be closer together. The last one is within the reach of the head.
        let line = view.step_y(2 * k * step.signum());
        let line = if step.abs() / 2 == k { (line + y) / 2.0 } else { line };
        ((line - 0.6 * s) as i32..=(line + 0.6 * s) as i32).any(|y| row(y) >= MIN_INK)
    })
}

/// The step of a small head on an upward stem at `x`. Ledger lines of grace notes can be closer together than the staff lines, so
/// that a head below the line seems to be on it.
fn step_on_ledger(view: &CleanStaff, (x, y): (f32, f32), step: i32) -> i32 {
    const MIN_INK: f32 = 0.6;
    if step.abs() < 6 || step % 2 != 0 {
        return step;
    }
    let s = view.spacing;
    let row = |d: i32| beside_stem(view, x, y as i32 + d);
    let reach = (0.6 * s) as i32;
    let line = (-reach..=reach).max_by(|a, b| row(*a).total_cmp(&row(*b)));
    match line.filter(|&d| row(d) >= MIN_INK) {
        Some(d) if (d as f32) < -0.25 * s => step - 1,
        Some(d) if d as f32 > 0.25 * s => step + 1,
        _ => step,
    }
}

/// In old prints, often only the left end of the stroke is left: a stub beside the stem, below the flag.
fn has_stub(view: &CleanStaff, h: &NoteHead) -> bool {
    let Some((x, tip)) = h.tip.filter(|_| h.stem == Some(StemDirection::Up)) else {
        return false;
    };
    let s = view.spacing;
    let extent = |y: usize| {
        let ink = |d: &i32| x as i32 >= *d && view.cover.at((x as i32 - d) as usize, y) >= 0.5;
        (0..s as i32).take_while(ink).count() as f32
    };
    let rows = tip.max(0.0) as usize..(h.view.1 - 0.9 * s).max(0.0) as usize;
    let extents: Vec<f32> = rows.filter(|&y| view.cover.known(y)).map(extent).collect();
    let mut sorted = extents.clone();
    sorted.sort_by(f32::total_cmp);
    let Some(&usual) = sorted.get(sorted.len() / 2) else {
        return false;
    };
    let wide = |e: &f32| (usual + 0.2 * s..usual + 0.6 * s).contains(e);
    let above = extents.iter().position(|&e| e <= usual + 0.1 * s);
    above.is_some_and(|k| extents[k..].iter().filter(|e| wide(e)).count() as f32 >= 0.12 * s)
}

/// A beam never goes on from a grace note to its main note.
fn under_beam(last: &NoteHead, main: &NoteHead, s: f32) -> bool {
    let level = last.tip.zip(main.tip).is_some_and(|(a, b)| (a.1 - b.1).abs() < s);
    last.beam && last.stem == main.stem && level
}

/// Is there a stroke through the stem that rises to the right? A flag falls to the right.
fn has_slash(view: &CleanStaff, h: &NoteHead) -> bool {
    /// Least share of ink along the stroke.
    const MIN_INK: f32 = 0.57;
    const POINTS: usize = 8;
    let Some((x, tip)) = h.tip else {
        return false;
    };
    let s = view.spacing;
    let sign = if h.stem == Some(StemDirection::Down) { -1.0 } else { 1.0 };
    let length = (h.view.1 - tip).abs() - 0.6 * s;
    // Nothing can be seen where a staff line was removed.
    let ink = |x: f32, y: f32| {
        let (x, y) = (x.round() as i32, y.round() as i32);
        let inside = x >= 0 && y >= 1 && x < view.cover.width() as i32 && y + 1 < view.cover.height() as i32;
        let rows = (y - 1..=y + 1).filter(|&y| inside && view.cover.known(y as usize));
        (inside && view.cover.known(y as usize))
            .then(|| rows.map(|y| view.cover.at(x as usize, y as usize)).fold(0.0, f32::max))
    };
    // The stroke crosses the stem somewhere between its free end and the head.
    let mut heights = (0..)
        .map(|k| tip + sign * k as f32)
        .take_while(|y| (y - tip).abs() < length);
    heights.any(|y| {
        [0.7f32, 0.85, 1.0, 1.15].iter().any(|slope| {
            // Share of ink between two distances from the stem, and how much can be seen.
            let share = |from: f32, to: f32, off: f32| {
                let points = (0..POINTS).map(|k| (from + (to - from) * k as f32 / (POINTS - 1) as f32) * s);
                let seen: Vec<f32> = points.filter_map(|d| ink(x + d, y - slope * d + off)).collect();
                (seen.iter().sum::<f32>() / seen.len().max(1) as f32, seen.len())
            };
            let dark = |(ink, seen): (f32, usize)| ink >= MIN_INK || seen == 0;
            // Its end can be hidden behind a staff line near the stem.
            let near = share(-0.28, -0.12, 0.0).1 >= POINTS / 4;
            let left = |off: f32| {
                if near {
                    share(-0.28, -0.12, off)
                } else {
                    share(-0.36, -0.2, off)
                }
            };
            // Noise can be there as well, but is paler than the stroke.
            let ink = left(0.0);
            let clear = |off: f32| left(off).0 < (0.5 * ink.0).max(0.3);
            let begins = ink.1 >= POINTS / 4 && dark(ink) && clear(-0.33 * s) && clear(0.33 * s);
            begins && dark(share(0.12, 0.4, 0.0)) && dark(share(0.4, 0.62, 0.0))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::{Drawing, SPACING};
    use crate::durations::detect_durations;
    use crate::heads::detect_heads;

    #[test]
    fn end_of_a_beam_in_a_small_photo_is_no_grace_note() {
        let mut page = Drawing::staff();
        let place = |k: usize| 400.0 + 34.0 * k as f32;
        let end = |k: usize| page.y(4) - (1.9 + 0.3 * k as f32) * SPACING;
        let ends = [end(0), end(1), end(2)];
        let mut tips = Vec::new();
        for (k, step) in [(0, -3), (1, 1), (2, 4)] {
            page.head(place(k), step, 1.0);
            tips.push((page.stem(place(k), step, 1.0, ends[k]), ends[k] + 5.0));
        }
        page.line(tips[0], tips[2], 10.0);
        page.head(515.0, 2, 1.0);
        page.stem(515.0, 2, 1.0, page.y(9));
        let views = page.small_views();
        let mut known = Known::default();
        let mut heads = detect_heads(&views, &known);
        detect_durations(&views, &mut known, &mut heads);
        // A stroke through the short stem at the end of the beam
        let x = tips[2].0;
        page.line((x - 8.0, page.y(4) - 25.0), (x + 14.0, page.y(4) - 45.0), 2.0);
        let views = page.small_views();
        let mut graces = |beam: bool| {
            heads[1].beam = beam;
            heads.iter_mut().for_each(|h| h.grace = None);
            mark_graces(&views, &mut heads, &[], false);
            heads.iter().map(|h| h.grace.is_some()).collect::<Vec<_>>()
        };
        assert_eq!(graces(true), [false; 4]);
        assert_eq!(graces(false), [false, false, true, false]);
    }

    #[test]
    fn tiny_grace_note_among_cue_notes() {
        let graces = |size: f32| {
            let mut page = Drawing::staff();
            // Both voices, with a grace note before the second note of the upper one
            for x in [600.0, 730.0] {
                page.head(x, 1, 1.0);
                page.stem(x, 1, 1.0, page.y(8));
                page.head(x - 5.0, -4, 0.75);
                page.stem(x - 5.0, -4, 0.75, page.y(-10));
            }
            page.head(690.0, 1, size);
            let top = page.y(1) - 2.3 * SPACING;
            let x = page.stem(690.0, 1, size, top);
            let flag = [(0.0, 0.0), (0.5, 0.8), (0.4, 1.6)].map(|(dx, dy)| (x + dx * SPACING, top + dy * SPACING));
            page.line(flag[0], flag[1], 4.0);
            page.line(flag[1], flag[2], 3.0);
            let views = page.views();
            let mut known = Known::default();
            let mut heads = detect_heads(&views, &known);
            detect_durations(&views, &mut known, &mut heads);
            mark_graces(&views, &mut heads, &[], false);
            assert_eq!(heads.len(), 5, "{heads:?}");
            let graces = heads.iter().filter(|h| h.grace.is_some());
            graces.map(|h| (h.step, h.value)).collect::<Vec<_>>()
        };
        assert_eq!(graces(0.55), [(1, 8)]);
        // As large as the notes of the other voice
        assert_eq!(graces(0.75), []);
    }

    #[test]
    fn small_notes_after_a_trill() {
        let graces = |value: u32, sizes: [f32; 2], next: bool| {
            let mut page = Drawing::staff();
            page.head(400.0, 1, 1.0);
            page.stem(400.0, 1, 1.0, page.y(8));
            let end = page.y(8);
            let small = [(800.0, 1, sizes[0]), (800.0 + 60.0 * sizes[1], 2, sizes[1])];
            let stems = small.map(|(x, step, size)| {
                page.head(x, step, size);
                page.stem(x, step, size, end)
            });
            for y in [end, end + 0.85 * sizes[0] * SPACING] {
                page.line((stems[0], y), (stems[1], y), 9.0 * sizes[0]);
            }
            if next {
                page.head(1000.0, 1, 1.0);
                page.stem(1000.0, 1, 1.0, page.y(8));
            }
            let views = page.views();
            let mut known = Known::default();
            let mut heads = detect_heads(&views, &known);
            detect_durations(&views, &mut known, &mut heads);
            heads.sort_by(|a, b| a.x.total_cmp(&b.x));
            assert_eq!(
                heads[1..3].iter().map(|h| h.value).collect::<Vec<_>>(),
                [16; 2],
                "{sizes:?} {next} {heads:?}"
            );
            heads[0].value = value;
            mark_graces(&views, &mut heads, &[], false);
            heads.iter().filter(|h| h.grace.is_some()).count()
        };
        assert_eq!(graces(1, [0.7; 2], false), 2);
        // Cue notes after a short note, notes of usual size, and cue notes before others
        assert_eq!(graces(4, [0.7; 2], false), 0);
        assert_eq!(graces(1, [1.0; 2], false), 0);
        assert_eq!(graces(1, [0.7; 2], true), 0);
    }

    #[test]
    fn slashed_grace_note_before_a_whole_note() {
        let found = |step: i32, ledger: bool, slash: bool, sharp: bool| {
            let mut page = Drawing::staff();
            page.head(545.0, 1, 1.0);
            page.stem(545.0, 1, 1.0, page.y(8));
            page.small_blot(500.0, page.y(step), 0.5);
            let (y, tip) = (page.y(step), page.y(step) - 2.4 * SPACING);
            let x = page.stem(500.0, step, 0.5, tip);
            page.line((x, tip), (x + 11.0, tip + 14.0), 4.0);
            page.line((x + 11.0, tip + 14.0), (x + 9.0, tip + 28.0), 3.0);
            if slash {
                page.line((x - 8.0, y - 20.0), (x + 15.0, y - 38.0), 3.0);
            }
            if ledger {
                page.line((488.0, page.y(-6)), (514.0, page.y(-6)), 3.0);
            }
            if sharp {
                page.line((x, tip), (x, y + 20.0), 3.0);
            }
            let views = page.views();
            let known = Known::default();
            let mut heads = detect_heads(&views, &known);
            heads.retain(|h| h.x > 530.0);
            // As if it was a whole note
            heads.iter_mut().for_each(|h| h.stem = None);
            assert_eq!(heads.len(), 1);
            let graces = slashed_graces(&views, &heads, &known);
            graces.iter().map(|h| h.step).collect::<Vec<_>>()
        };
        assert_eq!(found(-1, false, true, false), [-1]);
        assert_eq!(found(-1, false, false, false), []);
        assert_eq!(found(-1, false, true, true), []);
        // Below the staff, there has to be a ledger line.
        assert_eq!(found(-7, true, true, false), [-7]);
        assert_eq!(found(-7, false, true, false), []);
    }
}

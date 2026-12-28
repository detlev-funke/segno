//! Grace notes: small notes right before a main note, alone or in a group under a beam. They take no time in the measure.

use crate::accidentals::Accidental;
use crate::heads::{NoteHead, StemDirection};
use crate::symbols::CleanStaff;
use serde::{Deserialize, Serialize};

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
            let timeless = |&k: &usize| (heads[k].value >= 8 || old && slash) && heads[k].stem.is_some();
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
            if main.is_some() {
                let grace = if slash { Grace::Slash } else { Grace::Plain };
                // Blots in the beams of old prints look like other beams.
                let mut values: Vec<u32> = group.iter().map(|&k| heads[k].value).collect();
                values.sort_unstable();
                let usual = (old || view.is_coarse() && count > 2).then(|| values[count / 2]);
                found.extend(group.iter().map(|&k| (k, grace, usual, k != group[count - 1])));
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
    use crate::heads::{Known, detect_heads};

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
}

//! Brackets in front of a chord, whose notes are played together or sung by one voice: a thin upright line with a hook to
//! the right at both ends.

use crate::articulations::{Articulation, ArticulationKind};
use crate::heads::NoteHead;
use crate::recognize::Page;
use crate::symbols::CleanStaff;

/// Ink coverage from which a pixel belongs to the line, and largest part of a row with ink beside it
const DARK: f32 = 0.45;
const MAX_BESIDE: f32 = 0.15;
/// Distance of the line from the middle of the heads, and largest height, in staff spacings
const DISTANCE: std::ops::Range<f32> = 0.9..2.8;
const MAX_HEIGHT: f32 = 9.0;
const MAX_WIDTH: f32 = 0.3;
/// Length of the hooks, and the space without ink beside the line
const HOOK: f32 = 0.35;
const BESIDE: f32 = 0.45;
/// It ends so close to its outer heads.
const OUTER_HEAD: f32 = 1.1;
/// Heads of one chord, also on both sides of the stem
const CHORD: f32 = 1.3;
/// MusicXML has so many numbers for them.
const NUMBERS: usize = 16;

/// One mark for each bracket with its area in the view of its staff: left, top, right and bottom edge.
pub(crate) fn detect_chord_brackets(views: &[CleanStaff], heads: &[NoteHead]) -> Vec<(Articulation, [f32; 4])> {
    let mut out: Vec<(Articulation, [f32; 4])> = Vec::new();
    for (staff, view) in views.iter().enumerate() {
        if view.written || view.is_coarse() {
            continue;
        }
        let s = view.spacing;
        let own: Vec<(usize, (f32, f32))> = heads
            .iter()
            .enumerate()
            .filter(|(_, h)| h.staff == staff && h.grace.is_none())
            .map(|(k, h)| (k, h.view))
            .collect();
        for &(_, (x, y)) in &own {
            let columns = (x - DISTANCE.end * s).max(0.0) as usize..(x - DISTANCE.start * s).max(0.0) as usize;
            for column in columns {
                let Some(area) = bracket_at(view, column, y) else {
                    continue;
                };
                let [left, top, right, bottom] = area;
                if out
                    .iter()
                    .any(|(a, b)| a.staff == staff && b[0] < right && left < b[2] && b[1] < bottom && top < b[3])
                {
                    break;
                }
                let behind = |h: &&(usize, (f32, f32))| DISTANCE.contains(&((h.1.0 - left) / s));
                let Some(first) = own.iter().filter(behind).map(|h| h.1.0).reduce(f32::min) else {
                    continue;
                };
                let inside = |h: &&(usize, (f32, f32))| {
                    behind(h) && h.1.0 - first < CHORD * s && (top - 0.4 * s..bottom + 0.4 * s).contains(&h.1.1)
                };
                let mut chord: Vec<&(usize, (f32, f32))> = own.iter().filter(inside).collect();
                chord.sort_by(|a, b| a.1.1.total_cmp(&b.1.1));
                // The line of a stem or of an accidental belongs to a head beside it.
                let hangs = |h: &(usize, (f32, f32))| {
                    (h.1.0 - left).abs() < DISTANCE.start * s && (top - s..bottom + s).contains(&h.1.1)
                };
                if let [upper, .., lower] = chord[..]
                    && (upper.1.1 - top).abs() < OUTER_HEAD * s
                    && (lower.1.1 - bottom).abs() < OUTER_HEAD * s
                    && !own.iter().any(hangs)
                {
                    let (x, y0) = view.geometry.to_page((left + right) / 2.0, top);
                    let (_, y1) = view.geometry.to_page((left + right) / 2.0, bottom);
                    let mark = Articulation {
                        staff,
                        kind: ArticulationKind::Bracket,
                        x,
                        y: (y0 + y1) / 2.0,
                        half_width: (right - left) / 2.0 * view.staff.spacing_at(x) / s,
                        half_height: (y1 - y0) / 2.0,
                        above: true,
                        head: Some(lower.0),
                        to: None,
                        strokes: 0,
                        rest: None,
                        score: 0.9,
                        manual: false,
                    };
                    out.push((mark, area));
                    break;
                }
            }
        }
    }
    out
}

/// Area of the bracket whose line runs through this place
fn bracket_at(view: &CleanStaff, x: usize, y: f32) -> Option<[f32; 4]> {
    let (s, cover) = (view.spacing, &view.cover);
    let far = (BESIDE * s) as usize;
    if x < far || x + far + 4 >= cover.width() {
        return None;
    }
    let share = |columns: std::ops::Range<usize>, y: usize| {
        let n = columns.len() as f32;
        columns.filter(|&x| cover.at(x, y) >= DARK).count() as f32 / n
    };
    let dark = |y: usize| cover.at(x, y).max(cover.at(x + 1, y)) >= DARK;
    // A staff line would be at the left side, too.
    let free = |y: usize| cover.known(y) || share(x - far..x - 2, y) == 0.0;
    let last = |rows: &mut dyn Iterator<Item = usize>| {
        let on = rows.take_while(|&y| !cover.known(y) || dark(y));
        on.filter(|&y| dark(y) && free(y)).last()
    };
    let y = (y.max(0.0) as usize).min(cover.height() - 1);
    let top = last(&mut (0..=y).rev())?;
    let bottom = last(&mut (y..cover.height()))?;
    let height = (bottom - top) as f32 / s;
    if !(1.0..MAX_HEIGHT).contains(&height) {
        return None;
    }
    // The line is thin, with white at its left side, and at its right side between the hooks.
    let edge = (MAX_WIDTH * s) as usize;
    let near = (0.3 * s) as usize;
    let mean = |columns: std::ops::Range<usize>, rows: std::ops::Range<usize>| {
        let rows: Vec<usize> = rows.filter(|&y| cover.known(y)).collect();
        rows.iter().map(|&y| share(columns.clone(), y)).sum::<f32>() / rows.len().max(1) as f32
    };
    let inner = top + near + 1..bottom - near;
    if mean(x - far..x - 2, top..bottom + 1) > MAX_BESIDE || mean(x + edge..x + far, inner) > MAX_BESIDE {
        return None;
    }
    // It ends at the hooks, unlike the left line of a natural.
    let beyond = |rows: std::ops::Range<usize>| {
        let on = rows.filter(|&y| cover.known(y) && (x - 3..x + 5).any(|x| cover.at(x, y) >= DARK));
        on.count() > 1
    };
    let (first, last) = ((0.15 * s) as usize, (0.6 * s) as usize);
    if beyond(top.saturating_sub(last)..top.saturating_sub(first))
        || beyond(bottom + first + 1..(bottom + last + 1).min(cover.height()))
    {
        return None;
    }
    let hook = (x + 2)..(x + 2 + (HOOK * s) as usize);
    let hooked = |rows: std::ops::Range<usize>| rows.into_iter().any(|y| free(y) && share(hook.clone(), y) > 0.9);
    (hooked(top..top + near) && hooked(bottom + 1 - near..bottom + 1)).then(|| {
        let right = hook.end
            + (hook.end..hook.end + near)
                .take_while(|&x| cover.at(x, top + 1) >= DARK)
                .count();
        [x as f32 - 1.0, top as f32, right as f32, bottom as f32 + 1.0]
    })
}

/// Number of the bracket of which a head is the lowest or highest note, and which of both
pub(crate) fn bracket_ends(page: &Page) -> Vec<Option<(usize, &'static str)>> {
    let mut out = vec![None; page.heads.len()];
    let own = page
        .articulations
        .iter()
        .filter(|a| a.kind == ArticulationKind::Bracket);
    for (n, a) in own.enumerate() {
        let s = page.staves[a.staff].spacing_at(a.x);
        let Some(first) = a.head.map(|h| page.heads[h].x) else {
            continue;
        };
        let inside = |h: &NoteHead| {
            h.staff == a.staff && (h.x - first).abs() < CHORD * s && (h.y - a.y).abs() < a.half_height + 0.4 * s
        };
        let chord = || (0..page.heads.len()).filter(|&k| inside(&page.heads[k]));
        let low = chord().max_by(|&i, &j| page.heads[i].y.total_cmp(&page.heads[j].y));
        let high = chord().min_by(|&i, &j| page.heads[i].y.total_cmp(&page.heads[j].y));
        if let (Some(low), Some(high)) = (low, high)
            && low != high
        {
            out[low] = Some((n % NUMBERS + 1, "bottom"));
            out[high] = Some((n % NUMBERS + 1, "top"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::{Drawing, SPACING};
    use crate::{recognize, to_musicxml};

    /// Two chords of three notes. `line`: steps of the ends of the line in front of the first one, and `hooks` at them
    /// `beyond`: height of another line at its left side above the upper hook, as in a natural
    fn read(line: [i32; 2], hooks: [bool; 2], beyond: f32) -> Page {
        let mut page = Drawing::staff();
        for x in [400.0, 800.0] {
            for step in [-3, 1, 5] {
                page.head(x, step, 1.0);
            }
            page.stem(x, -3, 1.0, page.y(12));
        }
        let x = 400.0 - 1.4 * SPACING;
        let ends = line.map(|step| page.y(step));
        page.line((x, ends[0]), (x, ends[1]), 3.0);
        if beyond > 0.0 {
            page.line((x - 3.0, ends[0] - beyond), (x - 3.0, ends[0]), 2.0);
        }
        for (hook, y) in hooks.into_iter().zip(ends) {
            if hook {
                page.line((x, y), (x + 0.5 * SPACING, y), 3.0);
            }
        }
        page.line((1200.0, page.y(4)), (1200.0, page.y(-4)), 4.0);
        recognize(page.image())
    }

    #[test]
    fn bracket_in_front_of_two_notes_of_a_chord() {
        let count = |p: &Page| {
            p.articulations
                .iter()
                .filter(|a| a.kind == ArticulationKind::Bracket)
                .count()
        };
        let page = read([5, 1], [true; 2], 0.0);
        assert_eq!((count(&page), page.heads.len()), (1, 6));
        let xml = to_musicxml(&page);
        let steps: Vec<&str> = (xml.split("<note "))
            .filter(|n| n.contains("<non-arpeggiate"))
            .map(|n| &n[n.find("<step>").unwrap() + 6..][..1])
            .collect();
        assert_eq!(steps, ["C", "G"], "{xml}");
        assert!(xml.contains("<non-arpeggiate type=\"bottom\" number=\"1\"/>"));
        // A line without one of the hooks, and one that ends elsewhere
        assert_eq!(count(&read([5, 1], [true, false], 0.0)), 0);
        assert_eq!(count(&read([9, 1], [true; 2], 0.0)), 0);
        // A line that goes on above the hook
        assert_eq!(count(&read([5, 1], [true; 2], 0.8 * SPACING)), 0);
    }
}

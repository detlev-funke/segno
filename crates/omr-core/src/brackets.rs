//! Brackets with a 3 above or below notes without a beam, which make them triplets.

use crate::heads::{NoteHead, StemDirection};
use crate::symbols::CleanStaff;

/// Ink coverage of a thin line in small images.
const DARK: f32 = 0.3;

/// Numbers the groups of three notes under a bracket in [`NoteHead::bracket`].
pub(crate) fn mark_brackets(staves: &[CleanStaff], heads: &mut [NoteHead]) {
    let mut number = 0;
    for (i, staff) in staves.iter().enumerate() {
        let measures = heads.iter().filter(|h| h.staff == i).map(|h| h.measure + 1).max();
        for m in 0..measures.unwrap_or(0) {
            // Chords from left to right: the heads that share a stem.
            let mut chords: Vec<Vec<usize>> = Vec::new();
            let mut own: Vec<usize> = (0..heads.len())
                .filter(|&h| heads[h].staff == i && heads[h].measure == m && heads[h].stem.is_some())
                .collect();
            own.sort_by(|&a, &b| heads[a].view.0.total_cmp(&heads[b].view.0));
            for h in own {
                let same = |c: &&mut Vec<usize>| heads[c[0]].tip == heads[h].tip && heads[c[0]].stem == heads[h].stem;
                match chords.iter_mut().find(same) {
                    Some(chord) => chord.push(h),
                    None => chords.push(vec![h]),
                }
            }
            for direction in [StemDirection::Up, StemDirection::Down] {
                let voice: Vec<&Vec<usize>> = chords.iter().filter(|c| heads[c[0]].stem == Some(direction)).collect();
                let mut k = 0;
                while k + 3 <= voice.len() {
                    let group: Vec<usize> = voice[k..k + 3].iter().flat_map(|c| c.iter().copied()).collect();
                    let notes: Vec<&NoteHead> = group.iter().map(|&h| &heads[h]).collect();
                    if has_bracket(staff, &notes) {
                        number += 1;
                        group.iter().for_each(|&h| heads[h].bracket = number);
                        k += 3;
                    } else {
                        k += 1;
                    }
                }
            }
        }
    }
}

/// Two thin lines in a row with a digit between them, from the first to the last note.
fn has_bracket(staff: &CleanStaff, notes: &[&NoteHead]) -> bool {
    const MAX_DISTANCE: f32 = 4.0;
    const MIN_LINE: f32 = 0.85;
    const MAX_BESIDE: f32 = 0.2;
    /// Largest difference in height between both ends.
    const MAX_SLOPE: f32 = 1.2;
    let s = staff.spacing;
    let cover = &staff.cover;
    let ends =
        |f: fn(f32, f32) -> f32, start: f32, get: fn(&NoteHead) -> f32| notes.iter().map(|n| get(n)).fold(start, f);
    let (x0, x1) = (
        ends(f32::min, f32::MAX, |n| n.view.0),
        ends(f32::max, 0.0, |n| n.view.0),
    );
    let y = |n: &NoteHead| [n.view.1, n.tip.map_or(n.view.1, |t| t.1)];
    let top = notes.iter().flat_map(|n| y(n)).fold(f32::MAX, f32::min);
    let bottom = notes.iter().flat_map(|n| y(n)).fold(0.0, f32::max);
    if x1 - x0 < 3.0 * s {
        return false;
    }
    let ink = |x: f32, y: f32| {
        let inside = x >= 0.0 && y >= 0.0 && (x as usize) < cover.width() && (y as usize) < cover.height();
        if inside { cover.at(x as usize, y as usize) } else { 0.0 }
    };
    // Share of the columns with a line at this height, which may rise by `slope`, or with ink next to it.
    let middle = (x0 + x1) / 2.0;
    let share = |from: f32, to: f32, y: f32, slope: f32, reach: i32, limit: f32| {
        let n = ((to - from) / 2.0) as i32;
        let hit = |k: &i32| {
            let x = from + 2.0 * *k as f32;
            let y = y + slope * (x - middle) / (x1 - x0);
            (-reach..=reach).any(|d| ink(x, y + d as f32) >= limit)
        };
        (0..n).filter(hit).count() as f32 / n.max(1) as f32
    };
    let is_line = |from: f32, to: f32, y: f32, slope: f32| {
        share(from, to, y, slope, 1, DARK) >= MIN_LINE
            && [-0.35, 0.35]
                .iter()
                .all(|d| share(from, to, y + d * s, slope, 0, DARK) <= MAX_BESIDE)
    };
    let digit = |x: f32, y: f32| {
        let rows = (-0.5 * s) as i32..=(0.5 * s) as i32;
        let count = rows.clone().count();
        let inked =
            rows.filter(|&d| (0..(0.7 * s) as i32).any(|dx| ink(x - 0.35 * s + dx as f32, y + d as f32) >= DARK));
        inked.count() as f32 >= 0.9 * count as f32
    };
    let (line, last) = (staff.step_y(4), staff.step_y(-4));
    let above = ((top.min(line) - MAX_DISTANCE * s) as i32..(top.min(line) - 0.4 * s) as i32).rev();
    let below = (bottom.max(last) + 0.4 * s) as i32..(bottom.max(last) + MAX_DISTANCE * s) as i32;
    above.chain(below).any(|y| {
        let y = y as f32;
        (-4..=4).any(|k| {
            let slope = k as f32 / 4.0 * MAX_SLOPE * s;
            is_line(x0 + 0.8 * s, middle - 1.0 * s, y, slope)
                && is_line(middle + 1.0 * s, x1 - 0.2 * s, y, slope)
                && (-3..=3).any(|d| digit(middle + 0.12 * d as f32 * s, y))
        })
    })
}

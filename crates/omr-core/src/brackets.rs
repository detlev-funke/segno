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
            // At last, notes around the middle line, whose stems can change their direction
            for direction in [Some(StemDirection::Up), Some(StemDirection::Down), None] {
                let own = |c: &&Vec<usize>| match direction {
                    Some(_) => heads[c[0]].stem == direction,
                    None => heads[c[0]].bracket == 0,
                };
                let voice: Vec<&Vec<usize>> = chords.iter().filter(own).collect();
                let mut k = 0;
                while k + 3 <= voice.len() {
                    let group: Vec<usize> = voice[k..k + 3].iter().flat_map(|c| c.iter().copied()).collect();
                    let notes: Vec<&NoteHead> = group.iter().map(|&h| &heads[h]).collect();
                    // Two voices with a beam look like many things.
                    let beamed = direction.is_none() && notes.iter().any(|n| n.beam);
                    if !beamed && has_bracket(staff, &notes) {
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
    // Share of the columns with a line at this height, which may rise by `slope`, or with ink next to it. 0 as soon as
    // it is certain that it is less than `least`.
    let middle = (x0 + x1) / 2.0;
    let share = |from: f32, to: f32, y: f32, slope: f32, reach: i32, least: f32| {
        let n = ((to - from) / 2.0) as i32;
        let hit = |k: &i32| {
            let x = from + 2.0 * *k as f32;
            let y = y + slope * (x - middle) / (x1 - x0);
            (-reach..=reach).any(|d| ink(x, y + d as f32) >= DARK)
        };
        let share = |empty: i32| (n - empty) as f32 / n.max(1) as f32;
        let mut empty = 0;
        for _ in (0..n).filter(|k| !hit(k)) {
            empty += 1;
            if share(empty) < least {
                return 0.0;
            }
        }
        share(empty)
    };
    let is_line = |from: f32, to: f32, y: f32, slope: f32| {
        share(from, to, y, slope, 1, MIN_LINE) >= MIN_LINE
            && [-0.35, 0.35]
                .iter()
                .all(|d| share(from, to, y + d * s, slope, 0, 0.0) <= MAX_BESIDE)
    };
    let digit = |x: f32, y: f32| {
        let rows = (-0.5 * s) as i32..=(0.5 * s) as i32;
        let count = rows.clone().count();
        let inked =
            rows.filter(|&d| (0..(0.7 * s) as i32).any(|dx| ink(x - 0.35 * s + dx as f32, y + d as f32) >= DARK));
        inked.count() as f32 >= 0.9 * count as f32
    };
    // The line stops in front of its digit, while a slur or a beam goes on where a stem crosses it.
    let gap = |x: f32, y: f32, slope: f32| {
        let blank = |x: f32| {
            let y = y + slope * (x - middle) / (x1 - x0);
            (-1..=1).all(|d| ink(x, y + d as f32) < DARK)
        };
        let beside = (0.35 * s) as i32..=(0.9 * s) as i32;
        [-1.0, 1.0]
            .iter()
            .any(|side| beside.clone().any(|d| blank(x + side * d as f32)))
    };
    // The digit can hang on the line, and the bracket often begins farther to the left than it ends to the right.
    // A beam needs no bracket: above or below one, only a clear one counts.
    let beamed = notes.iter().any(|n| n.beam);
    let (wide, hang) = if beamed { (3, 0) } else { (6, 2) };
    let (line, last) = (staff.step_y(4), staff.step_y(-4));
    let above = ((top.min(line) - MAX_DISTANCE * s) as i32..(top.min(line) - 0.4 * s) as i32).rev();
    let below = (bottom.max(last) + 0.4 * s) as i32..(bottom.max(last) + MAX_DISTANCE * s) as i32;
    let outside = above.chain(below).any(|y| {
        let y = y as f32;
        (-4..=4).any(|k| {
            let slope = k as f32 / 4.0 * MAX_SLOPE * s;
            is_line(x0 + 0.8 * s, middle - 1.0 * s, y, slope)
                && is_line(middle + 1.0 * s, x1 - 0.2 * s, y, slope)
                && (-wide..=wide).any(|d| {
                    let x = middle + 0.12 * d as f32 * s;
                    gap(x, y, slope) && (-hang..=hang).any(|low| digit(x, y + 0.25 * low as f32 * s))
                })
        })
    });
    outside || has_bracket_inside(staff, notes, (x0, x1))
}

/// The same for low notes whose bracket lies between the lines of the staff, which hide parts of it.
fn has_bracket_inside(staff: &CleanStaff, notes: &[&NoteHead], (x0, x1): (f32, f32)) -> bool {
    const MIN_LINE: f32 = 0.8;
    const MAX_BESIDE: f32 = 0.2;
    /// Share of the columns that no staff line hides.
    const MIN_SEEN: f32 = 0.4;
    const MAX_SLOPE: f32 = 1.2;
    if notes.iter().any(|n| n.stem != Some(StemDirection::Up)) {
        return false;
    }
    let s = staff.spacing;
    let cover = &staff.cover;
    let mut tips: Vec<f32> = notes.iter().filter_map(|n| n.tip.map(|t| t.1)).collect();
    tips.sort_by(f32::total_cmp);
    let Some(&tip) = tips.get(tips.len() / 2) else {
        return false;
    };
    let middle = (x0 + x1) / 2.0;
    // Darkest row around this height, `None` if it is hidden.
    let ink = |x: f32, y: f32, reach: i32| {
        let rows = (-reach..=reach).map(|d| y.round() as i32 + d);
        let seen = rows.filter(|&y| y >= 0 && (y as usize) < cover.height() && cover.known(y as usize));
        let column = (x as usize).min(cover.width() - 1);
        seen.map(|y| cover.at(column, y as usize)).reduce(f32::max)
    };
    let columns = |from: f32, to: f32| (0..((to - from) / 2.0) as i32).map(move |k| from + 2.0 * k as f32);
    let line = |y: f32, slope: f32| {
        let at = |x: f32| y + slope * (x - middle) / (x1 - x0);
        let parts = columns(x0 + 0.9 * s, middle - s).chain(columns(middle + s, x1 - 0.2 * s));
        let (mut n, mut seen, mut dark, mut beside) = (0, 0, 0, 0);
        for x in parts {
            n += 1;
            if let Some(v) = ink(x, at(x), 1) {
                seen += 1;
                dark += (v >= DARK) as i32;
                let near = |d: f32| ink(x, at(x) + d * s, 0).is_some_and(|v| v >= DARK);
                beside += (near(-0.4) || near(0.4)) as i32;
            }
        }
        let seen = seen as f32;
        seen >= MIN_SEEN * n as f32 && dark as f32 >= MIN_LINE * seen && beside as f32 <= MAX_BESIDE * seen
    };
    let digit = |x: f32, y: f32| {
        let rows = (-0.5 * s) as i32..=(0.5 * s) as i32;
        let wide = |d: i32| {
            let values = (0..(0.8 * s) as i32).map(|dx| ink(x - 0.4 * s + dx as f32, y + d as f32, 0));
            let values: Option<Vec<f32>> = values.collect();
            values.map(|v| v.iter().filter(|&&v| v >= DARK).count())
        };
        let rows: Vec<usize> = rows.filter_map(wide).collect();
        // Wider than a stem, at least in some rows.
        let broad = rows.iter().filter(|&&n| n as f32 >= 0.35 * s).count();
        let inked = rows.iter().filter(|&&n| n > 0).count();
        rows.len() >= 6 && inked as f32 >= 0.9 * rows.len() as f32 && broad >= 3
    };
    let rows = (staff.step_y(4) - s) as i32..(tip - 0.4 * s) as i32;
    rows.rev().any(|y| {
        let y = y as f32;
        (-3..=3).any(|d| digit(middle + 0.12 * d as f32 * s, y))
            && (-4..=4).any(|k| line(y, k as f32 / 4.0 * MAX_SLOPE * s))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::Drawing;
    use crate::heads::{Known, detect_heads};
    use crate::letters::fonts;

    /// Triplet of quarter notes at these steps with a bracket above them, and how far its digit is from the middle
    fn groups(steps: [i32; 3], (dx, dy): (f32, f32)) -> Vec<u32> {
        let fonts = fonts();
        let digit = fonts[0].iter().find(|l| l.char == '3').unwrap();
        let mut page = quarters(steps);
        let y = page.y(4) - 40.0;
        page.line((400.0, y), (445.0, y), 2.0);
        page.line((482.0, y), (525.0, y), 2.0);
        page.print(digit, (460.0 + dx, y + dy), 20.0);
        marked(&page)
    }

    fn quarters(steps: [i32; 3]) -> Drawing {
        let mut page = Drawing::staff();
        for (k, step) in steps.into_iter().enumerate() {
            let x = 400.0 + 60.0 * k as f32;
            page.head(x, step, 1.0);
            page.stem(x, step, 1.0, page.y(step + if step < 0 { 7 } else { -7 }));
        }
        page
    }

    fn marked(page: &Drawing) -> Vec<u32> {
        let views = page.views();
        let mut heads = detect_heads(&views, &Known::default());
        mark_brackets(&views, &mut heads);
        heads.iter().map(|h| h.bracket).collect()
    }

    #[test]
    fn triplet_around_the_middle_line() {
        assert_eq!(groups([-3, -2, -1], (0.0, 0.0)), [1; 3]);
        assert_eq!(groups([1, -1, -2], (0.0, 0.0)), [1; 3]);
    }

    #[test]
    fn digit_beside_the_middle_of_its_bracket() {
        assert_eq!(groups([-3, -2, -1], (0.0, 9.0)), [1; 3]);
        assert_eq!(groups([-3, -2, -1], (12.0, 0.0)), [1; 3]);
        assert_eq!(groups([-3, -2, -1], (0.0, 30.0)), [0; 3]);
    }

    #[test]
    fn stem_through_a_straight_slur_is_no_digit() {
        let mut page = quarters([-3, -2, -1]);
        let y = page.y(4) - 40.0;
        page.line((400.0, y), (525.0, y), 2.0);
        page.line((455.0, y - 12.0), (455.0, y + 12.0), 3.0);
        assert_eq!(marked(&page), [0; 3]);
    }
}

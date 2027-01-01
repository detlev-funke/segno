//! Breath marks: commas at the upper edge of a staff that tell singers where to breathe. They are kept with the dynamics.

use crate::accidentals::Accidental;
use crate::components::{Component, components, separate_components, with_hidden_rows};
use crate::dynamics::Dynamic;
use crate::heads::NoteHead;
use crate::rests::Rest;
use crate::symbols::CleanStaff;

/// [`Dynamic::mark`] of a breath mark.
pub const BREATH: &str = ",";

/// Searches all staves. The shape is a drop with a tail to the lower left, and nothing else is close to it.
pub(crate) fn detect_breaths(staves: &[CleanStaff], rests: &[Rest], signs: &[Accidental], old: bool) -> Vec<Dynamic> {
    let mut out = Vec::new();
    let mut pale = Vec::new();
    for (i, staff) in staves.iter().enumerate() {
        let s = staff.spacing;
        let all = areas(staff);
        // Printed ones are clearer, but can be right next to a head.
        let distance = if staff.written { 0.55 } else { 0.2 };
        let marks = all.iter().enumerate().filter_map(|(k, c)| match comma(staff, c) {
            Some(c) => Some((k, c, 0)),
            None if old && is_slash(staff, c) => Some((k, c.clone(), 0)),
            None if old || in_row(&all, k, s) => None,
            None if staff.is_coarse() => coarse_comma(staff, c).then(|| (k, c.clone(), 0)),
            None => pale_comma(staff, c).map(|p| (k, c.clone(), p)),
        });
        for (k, c, others) in marks {
            // In coarse photos, the end of the tail runs into a head below it.
            let bottom = if staff.is_coarse() {
                c.bottom.min(c.top + 0.7 * s)
            } else {
                c.bottom
            };
            let beside = |(n, o): (usize, &Component)| {
                let gap = (o.left - c.right).max(c.left - o.right);
                let level = (o.top - bottom).max(c.top - o.bottom);
                let close = gap.max(0.0).hypot(level.max(0.0)) < distance * s;
                // Letters, digits and full stops stand on the same line.
                let text = gap < 0.6 * s && (o.bottom - c.bottom).abs() < 0.2 * s && o.height() < 1.4 * c.height();
                n != k && o.area >= 0.04 * s * s && (close || text)
            };
            let (x, y) = c.center();
            let page = staff.geometry.to_page(x, y);
            if all.iter().enumerate().any(beside)
                || rests.iter().any(|r| r.contains(page.0, page.1))
                || !staff.written && signs.iter().any(|a| a.contains(page.0, page.1))
            {
                continue;
            }
            let zoom = staff.staff.spacing_at(page.0) / s;
            let mark = Dynamic {
                mark: BREATH.into(),
                staff: i,
                x: page.0,
                y: page.1,
                half_width: c.width() / 2.0 * zoom,
                half_height: c.height() / 2.0 * zoom,
                score: 0.8,
            };
            match others {
                0 => out.push(mark),
                _ => pale.push((mark, others)),
            }
        }
    }
    // Singers breathe together, so that several pale ones are above each other.
    let same = |a: &Dynamic, b: &Dynamic| {
        let s = staves[a.staff].staff.spacing_at(a.x);
        a.staff != b.staff && a.staff.abs_diff(b.staff) <= 3 && (a.x - b.x).abs() < 0.5 * s
    };
    let all: Vec<Dynamic> = out.iter().chain(pale.iter().map(|p| &p.0)).cloned().collect();
    pale.retain(|(a, others)| all.iter().filter(|b| same(a, b)).count() >= *others);
    out.extend(pale.into_iter().map(|p| p.0));
    out.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.x.total_cmp(&b.x)));
    out
}

/// In old prints, a mark can be a slanted stroke in the upper space of the staff. The lines hide its ends.
fn is_slash(staff: &CleanStaff, c: &Component) -> bool {
    let s = staff.spacing;
    let (w, h) = (c.width() / s, c.height() / s);
    let after_clef = c.left > staff.geometry.from_page(staff.staff.x0, 0.0).0 + 3.0 * s;
    let upper = c.top > staff.step_y(4) && c.bottom < staff.step_y(2);
    let sized = (0.6..1.2).contains(&w) && h >= 0.6 && c.filled() < 0.45;
    let middle = |row: usize| c.extent(row).map(|e| (e.0 + e.1) as f32 / 2.0);
    let rows: Vec<f32> = (c.top as usize..c.bottom as usize).filter_map(middle).collect();
    let rises = rows.windows(2).all(|r| r[1] <= r[0] + 0.05 * s);
    let far = rows.first().zip(rows.last()).is_some_and(|(a, b)| a - b >= 0.5 * s);
    after_clef && upper && sized && rises && far
}

/// Dots of a dotted line, as after "cresc."
fn in_row(all: &[Component], index: usize, s: f32) -> bool {
    const MAX_GAP: f32 = 4.0;
    let c = &all[index];
    let (x, y) = c.center();
    let alike = |o: &Component| {
        let (dx, dy) = (o.center().0 - x, o.center().1 - y);
        dx.abs() < MAX_GAP * s && dy.abs() < 0.3 * s && (0.4..2.5).contains(&(o.area / c.area))
    };
    all.iter().enumerate().any(|(k, o)| k != index && alike(o))
}

/// In blurred prints, only the drop is dark. Its tail turns to the left below it, and there is white all around.
/// Returns the number of other staves that need a mark at the same place.
fn pale_comma(staff: &CleanStaff, c: &Component) -> Option<usize> {
    const MIN_TAIL: f32 = 0.2;
    /// Only a trace of it
    const MIN_TRACE: f32 = 0.07;
    const MAX_AROUND: f32 = 0.15;
    let s = staff.spacing;
    let (w, h) = (c.width() / s, c.height() / s);
    let step = 2.0 * (staff.step_y(0) - c.center().1) / s;
    let sized = (0.4..0.65).contains(&w) && (0.35..0.9).contains(&h) && c.filled() >= if h < 0.7 { 0.6 } else { 0.45 };
    let after_clef = c.left > staff.geometry.from_page(staff.staff.x0, 0.0).0 + 3.0 * s;
    if staff.written || !sized || !after_clef || !(5.0..14.0).contains(&step) {
        return None;
    }
    let cover = &staff.cover;
    // Darkest place of each row that is not at the height of a line, with its column
    let darkest = |y: i32, x0: f32, x1: f32| -> Option<(f32, f32)> {
        let known = y >= 0 && (y as usize) < cover.height() && cover.known(y as usize);
        let columns = x0.max(0.0) as usize..(x1.max(0.0) as usize).min(cover.width());
        let all = columns.map(|x| (cover.at(x, y as usize), x as f32));
        known.then(|| all.fold((0.0, x0), |a, b| if b.0 > a.0 { b } else { a }))
    };
    // From the lower end of the dark part to the tip
    let (top, middle) = (c.top, c.center().0);
    let tail = (top + 0.45 * s) as i32..(top + 1.05 * s) as i32;
    let tail: Vec<(f32, f32)> = tail
        .filter_map(|y| darkest(y, c.left - 0.1 * s, c.right + 0.1 * s))
        .collect();
    let half = tail.len() / 2;
    if half < 1 {
        return None;
    }
    let mean =
        |rows: &[(f32, f32)], f: &dyn Fn(&(f32, f32)) -> f32| rows.iter().map(f).sum::<f32>() / rows.len() as f32;
    let (upper, lower) = tail.split_at(half);
    let turns = mean(upper, &|r| r.1) - mean(lower, &|r| r.1) >= 0.05 * s && mean(upper, &|r| r.1) >= middle - 0.05 * s;
    let dark = mean(upper, &|r| r.0) >= MIN_TAIL && mean(lower, &|r| r.0) >= 0.5 * MIN_TAIL;
    let around = |x0: f32, x1: f32, y0: f32, y1: f32| {
        let rows = (y0 as i32..y1 as i32).filter_map(|y| darkest(y, x0, x1));
        rows.map(|r| r.0).fold(0.0, f32::max)
    };
    let (left, right) = (c.left - 0.7 * s, c.right + 0.7 * s);
    let bottom = top + 1.1 * s;
    let free = around(left, c.left - 0.25 * s, top, bottom) <= MAX_AROUND
        && around(c.right + 0.25 * s, right, top, bottom) <= MAX_AROUND
        && around(left, right, top - 0.5 * s, top - 0.2 * s) <= MAX_AROUND;
    match (free, turns && dark) {
        (true, true) => Some(1),
        // Larger than a staccato dot
        (true, false) if w >= 0.44 && h >= 0.38 && mean(upper, &|r| r.0) >= MIN_TRACE => Some(2),
        _ => None,
    }
}

/// In coarse photos, the tail is lost or cut off, but the dark part still turns from the drop to the right, where
/// the tail starts. The bars of a sharp or natural rise the other way, and their stems go on above them.
fn coarse_comma(staff: &CleanStaff, c: &Component) -> bool {
    const MIN_FILLED: f32 = 0.65;
    const MIN_TURN: f32 = 0.1;
    const MAX_ABOVE: f32 = 0.2;
    /// The noise beside it is stronger than that of the paper.
    const MAX_BESIDE: f32 = 0.5;
    /// Heads and curves can be close to the lower end.
    const UPPER: f32 = 0.5;
    let s = staff.spacing;
    let (w, h) = (c.width() / s, c.height() / s);
    let step = 2.0 * (staff.step_y(0) - c.center().1) / s;
    let after_clef = c.left > staff.geometry.from_page(staff.staff.x0, 0.0).0 + 3.0 * s;
    let sized = (0.75..1.05).contains(&w) && (0.55..1.2).contains(&h) && c.filled() >= MIN_FILLED;
    if staff.written || !sized || !after_clef || !(6.0..14.0).contains(&step) {
        return false;
    }
    let middle = |from: f32, to: f32| {
        let rows = c.top + from * s..c.top + to * s;
        let own = c.rows.iter().filter(|r| rows.contains(&(r.0 as f32)));
        let (sum, all) = own.fold((0.0, 0.0), |a, r| {
            let n = (r.2 - r.1) as f32;
            (a.0 + n * (r.1 + r.2) as f32 / 2.0, a.1 + n)
        });
        (all > 0.0).then(|| sum / all)
    };
    // Below it, a tail that is not lost turns back.
    let turns = middle(0.0, 0.2)
        .zip(middle(0.4, 0.65))
        .is_some_and(|(upper, lower)| lower - upper >= MIN_TURN * s);
    let cover = &staff.cover;
    let free = |x0: f32, x1: f32, y0: f32, y1: f32, max: f32| {
        let columns = x0.max(0.0) as usize..(x1.max(0.0) as usize).min(cover.width());
        let mut rows = (y0.max(0.0) as usize..(y1.max(0.0) as usize).min(cover.height())).filter(|&y| cover.known(y));
        rows.all(|y| columns.clone().all(|x| cover.at(x, y) <= max))
    };
    let (left, right, lower) = (c.left - 0.7 * s, c.right + 0.7 * s, c.top + UPPER * s);
    turns
        && free(
            c.left - 0.1 * s,
            c.right + 0.1 * s,
            c.top - 0.6 * s,
            c.top - 0.25 * s,
            MAX_ABOVE,
        )
        && free(left, c.left - 0.2 * s, c.top, lower, MAX_BESIDE)
        && free(c.right + 0.2 * s, right, c.top, lower, MAX_BESIDE)
}

fn areas(staff: &CleanStaff) -> Vec<Component> {
    let rows = 0.0..staff.step_y(0);
    if staff.written {
        components(staff, rows)
    } else {
        separate_components(staff, rows)
    }
}

/// Everything above a staff that has this shape
pub(crate) fn commas(staff: &CleanStaff) -> Vec<Component> {
    let all = areas(staff);
    all.iter().filter_map(|c| comma(staff, c)).collect()
}

/// The whole breath mark that this belongs to, if it is one.
fn comma(staff: &CleanStaff, c: &Component) -> Option<Component> {
    if is_comma(staff, c) {
        return Some(c.clone());
    }
    // Above the staff, its tip or a part in the middle can be at the height of a ledger line.
    let small = c.width().max(c.height()) < 2.0 * staff.spacing && c.height() > 0.4 * staff.spacing;
    if staff.written || !small || c.center().1 > staff.step_y(5) {
        return None;
    }
    let whole = with_hidden_rows(staff, c.clone());
    is_comma(staff, &whole).then_some(whole)
}

/// In small photos, the tip is only a pale trace below the dark part. Does it go on to the left?
fn pale_tip_turns(staff: &CleanStaff, c: &Component) -> bool {
    const MIN_INK: f32 = 0.15;
    const MIN_TURN: f32 = 0.1;
    let s = staff.spacing;
    let cover = &staff.cover;
    // Middle of the ink of the rows
    let middle = |from: f32, to: f32| {
        let rows = (c.bottom + from * s) as usize..((c.bottom + to * s) as usize).min(cover.height());
        let columns = (c.left - 0.2 * s).max(0.0) as usize..((c.right + 0.2 * s) as usize).min(cover.width());
        let places = rows
            .filter(|&y| cover.known(y))
            .flat_map(|y| columns.clone().map(move |x| (x, y)));
        let ink = places
            .map(|(x, y)| (x as f32, cover.at(x, y)))
            .filter(|p| p.1 >= MIN_INK);
        let (sum, all) = ink.fold((0.0, 0.0), |a, p| (a.0 + p.0 * p.1, a.1 + p.1));
        (all > 0.0).then(|| sum / all)
    };
    middle(-0.4, -0.1)
        .zip(middle(0.0, 0.35))
        .is_some_and(|(upper, lower)| upper - lower >= MIN_TURN * s)
}

fn is_comma(staff: &CleanStaff, c: &Component) -> bool {
    let s = staff.spacing;
    // Notes stand after the clef.
    if c.left <= staff.geometry.from_page(staff.staff.x0, 0.0).0 + 3.0 * s {
        return false;
    }
    let (w, h) = (c.width() / s, c.height() / s);
    let step = 2.0 * (staff.step_y(0) - c.center().1) / s;
    // The top line can hide the tail. Then the last rows show where it begins.
    let cut = staff.written && (c.bottom - staff.step_y(4)).abs() < 0.4 * s && (0.55..0.85).contains(&w);
    if cut && (0.6..0.9).contains(&h) {
        let left = |y: f32| c.extent(y as usize).map_or(f32::MAX, |e| e.0 as f32);
        let solid = c.rows.iter().filter(|r| (r.2 - r.1) as f32 >= 0.3 * s).count() as f32;
        return solid >= 0.9 * c.height() && left(c.bottom - 1.0) <= left(c.top) - 0.1 * s;
    }
    if !(0.4..1.1).contains(&w)
        || !(0.9..1.9).contains(&h)
        || !(3.0..if staff.written { 7.5 } else { 10.0 }).contains(&step)
    {
        return false;
    }
    // Part of the ink, widest row and middle of the rows between two heights, 0 = top.
    let part = |from: f32, to: f32| {
        let rows = (c.top + from * c.height()) as usize..(c.top + to * c.height()) as usize;
        let own = c.rows.iter().filter(|r| rows.contains(&r.0));
        let ink: f32 = own.clone().map(|r| (r.2 - r.1) as f32).sum();
        let middle: f32 = own.map(|r| (r.2 * r.2 - r.1 * r.1) as f32 / 2.0).sum();
        let widest = rows.filter_map(|y| c.extent(y)).map(|e| e.1 - e.0).max();
        (ink / c.area, widest.unwrap_or(0) as f32 / s, middle / ink.max(1.0) / s)
    };
    let (drop, tail) = (part(0.0, 0.5), part(0.75, 1.0));
    let shift = drop.2 - tail.2;
    if !staff.written {
        // The tail leaves the drop at the right and ends in a thin tip further left.
        let (start, tip) = (part(0.5, 0.65), part(0.85, 1.0));
        let filled = (0.35..0.8).contains(&c.filled());
        // Digits consist of lines.
        let upper = c.rows.iter().filter(|r| (r.0 as f32) < c.center().1);
        let solid = upper.filter(|r| (r.2 - r.1) as f32 >= 0.4 * s).count() as f32 >= 0.25 * s;
        let turned = start.2 - tip.2 >= 0.08 || staff.is_small() && pale_tip_turns(staff, c);
        return w <= if staff.is_small() { 0.85 } else { 0.84 }
            && filled
            && solid
            && drop.0 >= 0.5
            && drop.1 >= 0.45
            && tail.1 <= 0.6 * drop.1
            && turned
            && start.2 - drop.2 >= -0.02;
    }
    // Hand-drawn drops are often hooks, but the left edge of a flag is its straight stem.
    let left: Vec<usize> = c.rows.chunk_by(|a, b| a.0 == b.0).map(|r| r[0].1).collect();
    let straight = |x: &usize| left.iter().filter(|l| l.abs_diff(*x) <= 1).count() as f32 >= 0.85 * left.len() as f32;
    let flag = left.iter().any(straight) && !(w <= 0.6 && drop.0 >= 0.75);
    let slim = h / w;
    drop.1 >= 0.35 && !(flag && tail.1 <= 0.4) && (slim >= 1.65 && shift >= 0.05 || slim >= 1.35 && shift >= 0.15)
}

/// Heads after which there is a breath mark. It counts for the whole chord.
pub(crate) fn before_breaths(marks: &[Dynamic], heads: &[NoteHead]) -> Vec<usize> {
    let before = |m: &Dynamic| {
        let own = heads
            .iter()
            .enumerate()
            .filter(|(_, h)| h.staff == m.staff && h.x < m.x);
        own.max_by(|(_, a), (_, b)| a.x.total_cmp(&b.x)).map(|(i, _)| i)
    };
    marks.iter().filter(|m| m.mark == BREATH).filter_map(before).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::{Drawing, SPACING};

    #[test]
    fn slash_between_the_upper_lines_of_an_old_print() {
        let count = |old: bool, (from, to): (f32, f32), ends: (i32, i32)| {
            let mut page = Drawing::staff();
            page.line((500.0, page.y(ends.0)), (500.0 + from * SPACING, page.y(ends.1)), 4.0);
            page.line(
                (500.0 + from * SPACING, page.y(ends.1)),
                (500.0 + to * SPACING, page.y(4)),
                4.0,
            );
            detect_breaths(&page.views(), &[], &[], old).len()
        };
        assert_eq!(count(true, (0.8, 0.8), (2, 4)), 1);
        assert_eq!(count(false, (0.8, 0.8), (2, 4)), 0);
        // Falling, and as long as a slur
        assert_eq!(count(true, (-0.8, -0.8), (2, 4)), 0);
        assert_eq!(count(true, (3.0, 3.0), (2, 4)), 0);
    }
}

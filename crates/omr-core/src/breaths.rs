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
pub(crate) fn detect_breaths(staves: &[CleanStaff], rests: &[Rest], signs: &[Accidental]) -> Vec<Dynamic> {
    let mut out = Vec::new();
    for (i, staff) in staves.iter().enumerate() {
        let s = staff.spacing;
        let all = areas(staff);
        // Printed ones are clearer, but can be right next to a head.
        let distance = if staff.written { 0.55 } else { 0.2 };
        for (k, c) in all.iter().enumerate().filter_map(|(k, c)| Some((k, comma(staff, c)?))) {
            let beside = |(n, o): (usize, &Component)| {
                let gap = (o.left - c.right).max(c.left - o.right);
                let level = (o.top - c.bottom).max(c.top - o.bottom);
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
            out.push(Dynamic {
                mark: BREATH.into(),
                staff: i,
                x: page.0,
                y: page.1,
                half_width: c.width() / 2.0 * zoom,
                half_height: c.height() / 2.0 * zoom,
                score: 0.8,
            });
        }
    }
    out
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
        return w < 0.85
            && filled
            && solid
            && drop.0 >= 0.5
            && drop.1 >= 0.45
            && tail.1 <= 0.6 * drop.1
            && start.2 - tip.2 >= 0.1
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

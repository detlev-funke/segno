//! Notes on one staff whose stems end at a beam of the neighboring staff of the same instrument.
//!
//! The view of a staff ends before the other one, so such a stem seems to have neither beam nor flag. Its stroke is
//! followed into the view of the neighbor, and its note value is determined there. For the rhythm, the note belongs to
//! the voice of the neighbor.

use crate::durations::detect_durations;
use crate::heads::{Known, NoteHead, StemDirection};
use crate::symbols::CleanStaff;
use crate::systems::System;

/// Finds them after the values of all notes were determined, and corrects their value and voice. A common beam also
/// shows that two staves belong to one instrument, unless the `parts` are certain.
pub(crate) fn cross_staves(
    staves: &[CleanStaff],
    systems: &mut [System],
    parts: bool,
    known: &mut Known,
    heads: &mut Vec<NoteHead>,
) {
    let mut found: Vec<Crossing> = Vec::new();
    for system in systems.iter() {
        let same = |i: usize| system.parts.iter().any(|p| p.contains(&i) && p.contains(&(i + 1)));
        let pairs = system.staves.start..system.staves.end.saturating_sub(1);
        for upper in pairs.filter(|&i| !parts || same(i)) {
            let ways = [
                (upper + 1, upper, StemDirection::Up),
                (upper, upper + 1, StemDirection::Down),
            ];
            for (from, to, direction) in ways {
                let own = heads.iter().enumerate();
                let own = own.filter(|(_, h)| h.staff == from && h.stem == Some(direction) && !h.manual);
                found.extend(own.filter_map(|(i, h)| {
                    Some(Crossing {
                        head: i,
                        staff: to,
                        tip: follow(&staves[from], &staves[to], h)?,
                    })
                }));
            }
        }
    }
    if found.is_empty() {
        return;
    }
    // Only a beam proves that the stem belongs to the other staff.
    let (_, tried) = with_neighbors(staves, known, heads, &found);
    found.retain(|c| tried[c.head].value >= 8);
    if !found.is_empty() {
        (*known, *heads) = with_neighbors(staves, known, heads, &found);
        for c in &found {
            let upper = heads[c.head].staff.min(c.staff);
            join_parts(systems, upper);
        }
    }
}

/// Joins the instruments of a staff and the next one, also in all systems that look the same.
fn join_parts(systems: &mut [System], upper: usize) {
    let layout = |s: &System| -> Vec<usize> { s.parts.iter().map(|p| p.len()).collect() };
    let Some(own) = systems.iter().find(|s| s.staves.contains(&upper)) else {
        return;
    };
    let Some(k) = own.parts.iter().position(|p| p.end == upper + 1) else {
        return;
    };
    let model = layout(own);
    if k + 1 >= model.len() {
        return;
    }
    for s in systems.iter_mut().filter(|s| layout(s) == model) {
        let next = s.parts.remove(k + 1);
        s.parts[k].end = next.end;
    }
}

struct Crossing {
    /// Index of the head.
    head: usize,
    /// The staff with the beam, and the end of the stem in its view.
    staff: usize,
    tip: (f32, f32),
}

/// Free end of the stem in the view of the neighboring staff, if it leads into that staff.
fn follow(from: &CleanStaff, to: &CleanStaff, head: &NoteHead) -> Option<(f32, f32)> {
    /// Distance from the own staff at which stems usually end, and largest gap in a stroke, in staff spacings.
    const MIN_BEYOND: f32 = 2.0;
    const MAX_GAP: f32 = 0.35;
    const DARK: f32 = 0.45;
    let (x, y) = head.tip?;
    let up = head.stem == Some(StemDirection::Up);
    let s = from.spacing;
    let beyond = if up { from.step_y(4) - y } else { y - from.step_y(-4) };
    if beyond < MIN_BEYOND * s {
        return None;
    }
    let page = from.geometry.to_page(x, y);
    let (u, v) = to.geometry.from_page(page.0, page.1);
    let cover = &to.cover;
    let (w, h) = (cover.width() as i32, cover.height() as i32);
    let step = if up { -1 } else { 1 };
    // Both views have to overlap, otherwise nothing is known about the space between them.
    let mut row = if up { v.min(v.round()) } else { v.round() } as i32 - step * (0.5 * s) as i32;
    let edge = if up { h - 1 } else { 0 };
    if (edge - row) * step > (0.8 * s) as i32 {
        return None;
    }
    row = row.clamp(0, h - 1);
    let mut x = u as i32;
    let (mut end, mut gap) = (None, 0);
    while (0..h).contains(&row) && gap as f32 <= MAX_GAP * s {
        if cover.known(row as usize) {
            let dark = |dx: &i32| {
                let x = x + dx;
                (0..w).contains(&x) && cover.at(x as usize, row as usize) >= DARK
            };
            match [0, -1, 1, -2, 2].into_iter().find(dark) {
                Some(dx) => {
                    x += dx.signum();
                    (end, gap) = (Some(row), 0);
                }
                None => gap += 1,
            }
        }
        row += step;
    }
    let end = end? as f32;
    let inside = if up { end <= to.step_y(-4) } else { end >= to.step_y(4) };
    inside.then_some((x as f32 + 0.5, end))
}

/// Determines all note values with the notes in `crossings` on the neighboring staff.
fn with_neighbors(
    staves: &[CleanStaff],
    known: &Known,
    heads: &[NoteHead],
    crossings: &[Crossing],
) -> (Known, Vec<NoteHead>) {
    let mut moved = heads.to_vec();
    for c in crossings {
        let (h, to) = (&mut moved[c.head], &staves[c.staff]);
        let (x, y) = to.geometry.from_page(h.x, h.y);
        h.view = (x, y.clamp(0.0, to.cover.height() as f32 - 1.0));
        h.tip = Some(c.tip);
        h.staff = c.staff;
    }
    let mut known = known.clone();
    detect_durations(staves, &mut known, &mut moved);
    for c in crossings {
        let (h, old) = (&mut moved[c.head], &heads[c.head]);
        h.stem_end = Some(staves[c.staff].geometry.to_page(c.tip.0, c.tip.1));
        (h.staff, h.view, h.tip, h.dots) = (old.staff, old.view, old.tip, old.dots);
        h.voice_staff = Some(c.staff);
    }
    (known, moved)
}

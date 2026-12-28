//! Notes on one staff whose stems end at a beam of the neighboring staff of the same instrument.
//!
//! The view of a staff ends before the other one, so such a stem seems to have neither beam nor flag. Its stroke is
//! followed into the view of the neighbor, and its note value is determined there. For the rhythm, the note belongs to
//! the voice of the neighbor.

use crate::barlines::Barline;
use crate::durations::{beams_between, detect_durations};
use crate::heads::{Known, NoteHead, StemDirection};
use crate::rests::Rest;
use crate::rhythm::{Event, events};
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

/// Groups under a beam between two staves of an instrument belong to one voice. It is that of the staff which has fewer other
/// notes at the same time.
pub(crate) fn groups_between(
    staves: &[CleanStaff],
    systems: &[System],
    barlines: &[Barline],
    rests: &[Rest],
    old: bool,
    heads: &mut [NoteHead],
) {
    let same = |s: &System, i: usize| s.parts.iter().any(|p| p.contains(&i) && p.contains(&(i + 1)));
    let pairs = systems
        .iter()
        .flat_map(|s| s.staves.clone().filter(move |&i| same(s, i)));
    for upper in pairs {
        let views = [upper, upper + 1].map(|i| (i, &staves[i]));
        for group in beams_between(views, barlines, old, heads) {
            let s = staves[upper].staff.spacing_at(heads[group[0]].x);
            let measure = heads[group[0]].measure;
            let (x0, x1) = group.iter().fold((f32::MAX, f32::MIN), |(a, b), &h| {
                (a.min(heads[h].x), b.max(heads[h].x))
            });
            let during = |x: f32| x > x0 - 1.5 * s && x < x1 + 0.5 * s;
            // Other notes of the measure by the direction of their stems, those at the same time first
            let others = |staff: usize, direction: StemDirection, at_once: bool| {
                let own = heads.iter().enumerate().filter(|(i, h)| {
                    let (place, stem) = (h.voice_staff.unwrap_or(h.staff), h.voice_stem.or(h.stem));
                    place == staff && h.measure == measure && stem == Some(direction) && !group.contains(i)
                });
                own.filter(|(_, h)| h.grace.is_none() && (!at_once || during(h.x)))
                    .count()
            };
            let (up, down) = (StemDirection::Up, StemDirection::Down);
            let busy = |staff: usize| {
                let own = rests.iter().filter(|r| r.staff == staff && r.measure == measure);
                own.filter(|r| !r.doubtful && during(r.x)).count() + others(staff, up, true) + others(staff, down, true)
            };
            let staff = if busy(upper + 1) < busy(upper) {
                upper + 1
            } else {
                upper
            };
            let usual = if others(staff, down, false) > others(staff, up, false) {
                down
            } else {
                up
            };
            let stem = match (others(staff, up, true), others(staff, down, true)) {
                (0, 0) => usual,
                (a, b) if a > b => down,
                _ => up,
            };
            for &h in &group {
                heads[h].voice_staff = Some(staff);
                heads[h].voice_stem = Some(stem);
            }
        }
    }
}

/// A voice that begins with one note in the neighboring staff, while the notes there last for the whole measure: the note
/// belongs to the staff whose measure would begin too late without it.
pub(crate) fn first_notes_beside(staves: &[CleanStaff], systems: &[System], rests: &[Rest], heads: &mut [NoteHead]) {
    let pairs = systems.iter().flat_map(|s| {
        let near = s.staves.clone().flat_map(|i| [(i, i + 1), (i + 1, i)]);
        near.filter(|&(a, b)| s.parts.iter().any(|p| p.contains(&a) && p.contains(&b)))
    });
    for (late, beside) in pairs {
        let last = heads.iter().filter(|h| h.staff == late).map(|h| h.measure).max();
        for measure in 0..=last.unwrap_or(0) {
            let [own, others] = [late, beside].map(|i| events(&staves[i].staff, i, measure, heads, rests));
            let plain = |e: &Event| e.rest.is_none() && !e.grace && !e.cue && e.stem.is_some();
            if own.is_empty() || !own.iter().chain(&others).all(plain) {
                continue;
            }
            let s = staves[late].staff.spacing_at(own[0].x);
            let with = |d: StemDirection| -> Vec<&Event> { others.iter().filter(|e| e.stem == Some(d)).collect() };
            let (first, rest) = match (with(StemDirection::Up), with(StemDirection::Down)) {
                (a, b) if a.len() == 1 && b.len() > 1 => (a[0], b),
                (a, b) if b.len() == 1 && a.len() > 1 => (b[0], a),
                _ => continue,
            };
            let in_turn = own.windows(2).all(|w| w[1].x - w[0].x >= s);
            let before = own[0].x - first.x >= s && (first.x - rest[0].x).abs() < s;
            let whole: u32 = rest.iter().map(|e| e.duration).sum();
            let filled = first.duration + own.iter().map(|e| e.duration).sum::<u32>() == whole;
            if in_turn && before && filled {
                let stem = own[0].stem;
                for &h in &first.heads {
                    (heads[h].voice_staff, heads[h].voice_stem) = (Some(late), stem);
                }
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binarize::{Binarization, BinaryImage, level};
    use crate::corrections::Joint;
    use crate::detect_heads;
    use crate::detect_staves;
    use crate::drawing::{Drawing, SPACING};
    use crate::symbols::clean_staves;
    use image::{GrayImage, Luma};

    type Note = (usize, u32, Option<usize>, Option<StemDirection>, bool);

    /// Distance of the two staves
    const APART: u32 = 200;

    /// Notes at 400 and 520 on the lower staff and at 460 on the upper one, with beams between them, and a quarter of each
    /// of the `others` at the same time as the first one. Staff and value of each note, the staff and stem of its voice, and its beam
    fn group(beams: usize, others: &[usize]) -> Vec<Note> {
        let (mut upper, mut lower) = (Drawing::staff(), Drawing::staff());
        let top = upper.y(-4) + 2.2 * SPACING;
        let bottom = top + (beams - 1) as f32 * 0.75 * SPACING + 0.5 * SPACING;
        let left = lower.stem(400.0, 1, 1.0, top - APART as f32);
        let right = lower.stem(520.0, 2, 1.0, top - APART as f32);
        lower.head(400.0, 1, 1.0);
        lower.head(520.0, 2, 1.0);
        upper.head(460.0, -5, 1.0);
        upper.stem(460.0, -5, 1.0, bottom);
        for k in 0..beams {
            let y = top + (0.25 + 0.75 * k as f32) * SPACING;
            upper.line((left, y), (right, y), 0.5 * SPACING);
        }
        // Another note of the upper staff
        upper.head(700.0, 1, 1.0);
        upper.stem(700.0, 1, 1.0, upper.y(8));
        if others.contains(&0) {
            upper.head(405.0, 0, 1.0);
            upper.stem(405.0, 0, 1.0, upper.y(7));
        }
        if others.contains(&1) {
            lower.head(405.0, -4, 1.0);
            lower.stem(405.0, -4, 1.0, lower.y(-11));
        }
        let page = GrayImage::from_fn(1400, 600 + APART, |x, y| {
            let at = |page: &Drawing, y: Option<u32>| {
                y.and_then(|y| page.image().get_pixel_checked(x, y))
                    .map_or(255, |p| p[0])
            };
            Luma([at(&upper, Some(y)).min(at(&lower, y.checked_sub(APART)))])
        });
        let leveled = level(&page, Binarization::Auto);
        let staves = detect_staves(&BinaryImage::from_level(&leveled));
        assert_eq!(staves.len(), 2);
        let views = clean_staves(&leveled, &staves);
        let systems = System::from_joints(&[Joint::Part]);
        let mut known = Known::default();
        let mut heads = detect_heads(&views, &known);
        detect_durations(&views, &mut known, &mut heads);
        groups_between(&views, &systems, &[], &[], false, &mut heads);
        heads.retain(|h| h.x < 650.0 && h.step > -10);
        heads.sort_by(|a, b| a.x.total_cmp(&b.x));
        let all = heads.iter();
        all.map(|h| (h.staff, h.value, h.voice_staff, h.voice_stem, h.beam))
            .collect()
    }

    #[test]
    fn beams_between_two_staves() {
        use StemDirection::{Down, Up};
        let notes = |value: u32, voice: usize, stem: StemDirection| {
            let note = |staff: usize, beam: bool| (staff, value, Some(voice), Some(stem), beam);
            [note(1, true), note(0, true), note(1, false)]
        };
        assert_eq!(group(1, &[]), notes(8, 0, Up));
        assert_eq!(group(2, &[]), notes(16, 0, Up));
        let beside = |others: &[usize]| {
            let all = group(1, others);
            assert_eq!(all.iter().filter(|n| n.2.is_none()).count(), others.len());
            all.into_iter().filter(|n| n.2.is_some()).collect::<Vec<_>>()
        };
        // They belong to the staff with nothing else at the same time.
        assert_eq!(beside(&[1]), notes(8, 0, Up));
        assert_eq!(beside(&[0]), notes(8, 1, Up));
        // Or they are another voice than the notes there.
        assert_eq!(beside(&[0, 1]), notes(8, 0, Down));
    }

    /// Values of the notes in the upper staff from the first beat on, with a note above the lower staff before them
    fn voice_from_below(values: &[u32], first: u32) -> Vec<(usize, Option<usize>)> {
        let page = Drawing::staff();
        let staves = [page.views(), page.views()].concat();
        let systems = System::from_joints(&[Joint::Part]);
        let mut page = Drawing::staff();
        page.head(200.0, 0, 1.0);
        page.stem(200.0, 0, 1.0, page.y(7));
        let example = detect_heads(&page.views(), &Known::default()).remove(0);
        let note = |staff: usize, x: f32, value: u32, stem: StemDirection| {
            let mut h = example.clone();
            (h.staff, h.x, h.value, h.stem) = (staff, x, value, Some(stem));
            h.tip = Some((x, if stem == StemDirection::Up { 0.0 } else { 400.0 }));
            h
        };
        let mut heads = vec![note(1, 200.0, first, StemDirection::Up)];
        for (k, &value) in values.iter().enumerate() {
            heads.push(note(0, 250.0 + 100.0 * k as f32, value, StemDirection::Up));
        }
        for k in 0..4 {
            heads.push(note(1, 200.0 + 100.0 * k as f32, 4, StemDirection::Down));
        }
        first_notes_beside(&staves, &systems, &[], &mut heads);
        heads.iter().map(|h| (h.staff, h.voice_staff)).collect()
    }

    #[test]
    fn voice_begins_in_the_other_staff() {
        let moved = voice_from_below(&[4, 4, 4, 8], 8);
        assert_eq!(moved[0], (1, Some(0)));
        assert!(moved[1..].iter().all(|n| n.1.is_none()));
        // The upper staff is complete, or something else is missing.
        assert_eq!(voice_from_below(&[4, 4, 4, 4], 8)[0], (1, None));
        assert_eq!(voice_from_below(&[4, 4, 4, 8], 4)[0], (1, None));
    }
}

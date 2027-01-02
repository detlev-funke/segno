//! Groups staves that are played at the same time into systems, and staves of one instrument into parts.
//!
//! A line at the left edge connects all staves of a system. Barlines running from staff to staff connect
//! those of one instrument, such as the two staves of a piano.

use crate::barlines::{Barline, BarlineKind, PaleLine, dots_beside, pale_line_at, stroke_at};
use crate::binarize::INK_LEVEL;
use crate::corrections::Joint;
use crate::staff::{LINES, Staff};
use crate::symbols::CleanStaff;
use image::GrayImage;
use serde::{Deserialize, Serialize};
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct System {
    /// Indices of the staves from top to bottom.
    pub staves: Range<usize>,
    /// The same, divided by instruments.
    pub parts: Vec<Range<usize>>,
}

impl System {
    /// `joints`: how each staff belongs to the next one.
    pub fn from_joints(joints: &[Joint]) -> Vec<System> {
        split(0..joints.len() + 1, |i| joints[i] != Joint::Separate)
            .into_iter()
            .map(|staves| System {
                parts: split(staves.clone(), |i| joints[i] == Joint::Part),
                staves,
            })
            .collect()
    }
}

/// Marks between two staves of one instrument belong to both, so they are written at the upper one. Only if there is no
/// note where the lower one has one, they stay there. `times`: staff and column of all notes and rests
pub(crate) fn staff_of_mark(
    staff: usize,
    (x, y): (f32, f32),
    staves: &[Staff],
    systems: &[System],
    times: &[(usize, f32)],
) -> usize {
    /// So much closer, in staff spacings, a note of the lower staff has to be.
    const CLOSER: f32 = 1.5;
    let Some(upper) = staff.checked_sub(1) else {
        return staff;
    };
    let together = systems
        .iter()
        .flat_map(|s| &s.parts)
        .any(|p| p.contains(&upper) && p.contains(&staff));
    if !together || y > staves[staff].y_at(-2.0, x) {
        return staff;
    }
    let distance = |i: usize| {
        let own = times.iter().filter(|t| t.0 == i).map(|t| (t.1 - x).abs());
        own.fold(f32::MAX, f32::min)
    };
    let far = distance(upper) > distance(staff) + CLOSER * staves[staff].spacing_at(x);
    if far { staff } else { upper }
}

/// `level`: leveled gray image, see [`crate::binarize::level`].
pub fn detect_systems(level: &GrayImage, staves: &[Staff], barlines: &[Barline]) -> Vec<System> {
    let gaps = staves.len().saturating_sub(1);
    let joined = |i: usize| {
        let (a, b) = (&staves[i], &staves[i + 1]);
        let s = a.spacing_at(a.x0);
        let (from, to) = ((a.x0, a.center_y(a.x0)), (b.x0, b.center_y(b.x0)));
        let line = |from, to, reach| line_between(level, a, b, from, to, reach) && !is_dirty(level, a, b, from, to);
        // A staff seems to begin farther to the left at a thick bracket: then the line is straight above or below the
        // beginning of the other one.
        let slope = (a.center_y(a.x1) - a.center_y(a.x0)) / (a.x1 - a.x0);
        let x = a.x0.max(b.x0);
        let height = b.center_y(x) - a.center_y(x);
        let straight = if b.x0 > a.x0 {
            ((x + slope * height, a.center_y(x)), (x, b.center_y(x)))
        } else {
            ((x, a.center_y(x)), (x - slope * height, b.center_y(x)))
        };
        (a.x0 - b.x0).abs() < 2.0 * s && (line(from, to, 0.8) || line(straight.0, straight.1, 0.3))
    };
    let barred: Vec<bool> = (0..gaps)
        .map(|i| barlines_run_through(level, staves, barlines, i))
        .collect();
    let connected: Vec<bool> = (0..gaps).map(|i| barred[i] || joined(i)).collect();
    let mut usual = regular(&connected);
    for i in 0..gaps {
        // Fewer staves can play in some systems.
        usual[i] &= connected[i] || !have_other_measures(staves, barlines, i);
    }
    let mut connected = usual;
    join_by_measures(level, staves, barlines, &mut connected);
    let systems = split(0..staves.len(), |i| connected[i]);
    let barred = like_the_others(&systems, &barred);
    systems
        .into_iter()
        .map(|system| {
            // The same instruments play in all systems, but barlines may be missing in some gap.
            let parts = split(system.clone(), |i| barred[i]);
            System { staves: system, parts }
        })
        .collect()
}

/// In a pale copy, the barlines between both staves of a piano can have gaps in one of the systems. Its staves belong together as
/// in all the others of the same size. `barred`: do barlines join a staff to the next one?
fn like_the_others(systems: &[Range<usize>], barred: &[bool]) -> Vec<bool> {
    const MIN_OTHERS: usize = 2;
    let mut out = barred.to_vec();
    for system in systems {
        let others = || systems.iter().filter(|o| o.len() == system.len() && *o != system);
        for k in 0..system.len() - 1 {
            out[system.start + k] |= others().count() >= MIN_OTHERS && others().all(|o| barred[o.start + k]);
        }
    }
    out
}

/// Where the left edge was cut off or lies in the dark margin of a copy, nobody can see the line that joins the staves. There, a
/// voice belongs to the staves below it if its barlines stand at the same places and the system above is not much closer.
fn join_by_measures(level: &GrayImage, staves: &[Staff], barlines: &[Barline], connected: &mut [bool]) {
    const CUT: f32 = 2.5;
    const FURTHER: f32 = 1.2;
    let hidden = |i: usize| {
        let (a, b) = (&staves[i], &staves[i + 1]);
        let places = ((a.x0, a.center_y(a.x0)), (b.x0, b.center_y(b.x0)));
        let cut = [a, b].iter().any(|s| s.x0 < CUT * s.spacing_at(s.x0));
        cut || is_dirty(level, a, b, places.0, places.1)
    };
    let distance = |i: usize| {
        let (a, b) = (&staves[i], &staves[i + 1]);
        let x = a.x0.max(b.x0);
        b.center_y(x) - a.center_y(x)
    };
    for i in (0..connected.len()).rev() {
        // Two voices that are alone can be two systems.
        let alone = !connected[i] && connected.get(i + 1) == Some(&true) && (i == 0 || !connected[i - 1]);
        let near = i == 0 || distance(i) < FURTHER * distance(i - 1);
        connected[i] |= alone && near && hidden(i) && have_same_measures(staves, barlines, i);
    }
}

/// Where a barline of the staff `from` crosses the middle line of another one. On a tilted page, barlines are not
/// vertical.
pub(crate) fn continued(views: &[CleanStaff], from: usize, (x, y): (f32, f32), to: usize) -> (f32, f32) {
    let g = &views[from].geometry;
    let u = g.from_page(x, y).0;
    let (a, b) = (g.to_page(u, g.line_y(0)), g.to_page(u, g.line_y(LINES - 1)));
    let slant = (b.0 - a.0) / (b.1 - a.1);
    let x = x + slant * (views[to].staff.center_y(x) - y);
    (x, views[to].staff.center_y(x))
}

/// If the barlines of an instrument connect its staves, one that does not is a stem.
fn drop_unconnected(level: &GrayImage, systems: &[System], views: &[CleanStaff], barlines: &mut Vec<Barline>) {
    const MIN_LINES: usize = 3;
    const MIN_SHARE: f32 = 0.7;
    const CONNECTED: f32 = 0.85;
    const APART: f32 = 0.5;
    let mut stems: Vec<(usize, f32)> = Vec::new();
    for i in systems.iter().flat_map(|s| &s.parts).flat_map(|p| p.start..p.end - 1) {
        let (a, b) = (&views[i].staff, &views[i + 1].staff);
        let ink = |from: (f32, f32), to: (f32, f32)| ink_between(level, a, b, from, to, 0.5);
        let upper = barlines.iter().filter(|p| p.staff == i);
        let upper = upper.map(|p| (*p, ink((p.x, p.y), continued(views, i, (p.x, p.y), i + 1))));
        let lower = barlines.iter().filter(|q| q.staff == i + 1);
        let lower = lower.map(|q| (*q, ink(continued(views, i + 1, (q.x, q.y), i), (q.x, q.y))));
        let all: Vec<(Barline, f32)> = upper.chain(lower).collect();
        let connected = all.iter().filter(|b| b.1 >= CONNECTED).count();
        if connected >= 2 * MIN_LINES && connected as f32 >= MIN_SHARE * all.len() as f32 {
            stems.extend(all.iter().filter(|b| b.1 < APART).map(|(b, _)| (b.staff, b.x)));
        }
    }
    barlines.retain(|b| !stems.contains(&(b.staff, b.x)));
}

/// Barlines go through all staves of a system. Adds those that are missing in some of them, if there is a stroke in
/// the right place.
pub(crate) fn complete_barlines(
    level: &GrayImage,
    systems: &[System],
    views: &[CleanStaff],
    barlines: &mut Vec<Barline>,
) {
    drop_unconnected(level, systems, views, barlines);
    let mut added = Vec::new();
    for system in systems {
        for i in system.staves.clone() {
            let expected = |b: &Barline| continued(views, b.staff, (b.x, b.y), i).0;
            let near = |b: &Barline, x: f32| (expected(b) - x).abs() < 1.5 * views[i].staff.spacing_at(x);
            let others = barlines
                .iter()
                .filter(|b| b.staff != i && system.staves.contains(&b.staff));
            for b in others {
                let x = expected(b);
                let beside = barlines
                    .iter()
                    .chain(&added)
                    .filter(|o| system.staves.contains(&o.staff) && near(o, x));
                let mut with: Vec<usize> = beside.map(|o| o.staff).collect();
                with.sort_unstable();
                with.dedup();
                if with.contains(&i) || 2 * with.len() < system.staves.len() {
                    continue;
                }
                let sure = with.len() >= 2 && with.len() + 1 == system.staves.len();
                added.extend(stroke_at(&views[i], i, x, sure).map(|new| Barline { kind: b.kind, ..new }));
            }
        }
    }
    barlines.extend(added);
    add_pale_lines(systems, views, barlines);
    // Stems of notes with a cross as their head look like barlines, but only in one of the staves.
    let shared = |b: &Barline, staves: &Range<usize>| {
        let has = |i: &usize| {
            let x = continued(views, b.staff, (b.x, b.y), *i).0;
            let reach = 1.5 * views[*i].staff.spacing_at(x);
            barlines.iter().any(|o| o.staff == *i && (o.x - x).abs() < reach)
        };
        2 * staves.clone().filter(has).count() >= staves.len()
    };
    let mut stems: Vec<(usize, f32)> = Vec::new();
    for system in systems.iter().filter(|s| s.staves.len() > 2) {
        let own = barlines.iter().filter(|b| system.staves.contains(&b.staff));
        let (common, alone): (Vec<&Barline>, Vec<&Barline>) = own.partition(|b| shared(b, &system.staves));
        // Otherwise the staves do not belong together.
        if common.len() >= 2 * system.staves.len() {
            stems.extend(alone.iter().map(|b| (b.staff, b.x)));
        }
    }
    barlines.retain(|b| !stems.contains(&(b.staff, b.x)));
    barlines.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.x.total_cmp(&b.x)));
}

/// In a pale copy, thin barlines are found in only some of the staves. Adds them in the others, where the paper is at least a
/// little darker at the same place.
fn add_pale_lines(systems: &[System], views: &[CleanStaff], barlines: &mut Vec<Barline>) {
    for system in systems.iter().filter(|s| s.staves.len() > 1) {
        let own = barlines.iter().filter(|b| system.staves.contains(&b.staff));
        for b in own.copied().collect::<Vec<Barline>>() {
            // Those that were added make others certain.
            loop {
                let added = pale_lines(system, views, barlines, &b);
                if added.is_empty() {
                    break;
                }
                barlines.extend(added);
            }
        }
    }
}

/// The pale lines that belong to a barline in the other staves of its system
fn pale_lines(system: &System, views: &[CleanStaff], barlines: &[Barline], b: &Barline) -> Vec<Barline> {
    /// Contrast of a line compared with the barlines that were found: one that counts if half of several staves have a barline
    /// or if fewer have one, which could be a stem as well, and one that only all the other staves make certain
    const CLEAR: (f32, f32) = (0.25, 0.42);
    const TRACE: f32 = 0.05;
    /// No note fits between two barlines this close.
    const MIN_MEASURE: f32 = 2.5;
    /// From the last barline to where the lines of a worn staff end
    const END: f32 = 1.2;
    let size = system.staves.len();
    let place = |i: usize| continued(views, b.staff, (b.x, b.y), i).0;
    let near = |o: &&Barline| (o.x - place(o.staff)).abs() < 1.5 * views[o.staff].staff.spacing_at(o.x);
    let same = barlines
        .iter()
        .filter(|o| system.staves.contains(&o.staff))
        .filter(near);
    let mut with: Vec<usize> = same.map(|o| o.staff).collect();
    with.sort_unstable();
    with.dedup();
    let missing = system.staves.clone().filter(|i| !with.contains(i));
    let distance = |i: usize, x: f32| (x - place(i)).abs() / views[i].staff.spacing_at(x);
    let free = |i: &usize| {
        let mut own = barlines.iter().filter(|o| o.staff == *i);
        own.all(|o| distance(*i, o.x) >= MIN_MEASURE)
    };
    // At the end of the line, all staves end with the same barline, even if little of it is left in some of them.
    let most = size > 2 && 2 * with.len() >= size;
    let ends = |i: usize| most && distance(i, views[i].staff.x1) < END;
    let missing = missing.filter(|&i| is_within(&views[i].staff, place(i)) || ends(i));
    let missing: Vec<usize> = missing.filter(free).collect();
    if missing.is_empty() {
        return Vec::new();
    }
    let line = |i: usize| pale_line_at(&views[i], i, place(i));
    let mut found: Vec<f32> = with.iter().map(|&i| line(i).contrast).collect();
    found.sort_unstable_by(f32::total_cmp);
    let usual = found[found.len() / 2];
    let lines: Vec<PaleLine> = missing.into_iter().map(line).collect();
    let least = usual * if most { CLEAR.0 } else { CLEAR.1 };
    // Ties across a barline enclose white fields that look like noteheads, see `stroke_at`.
    let is_clear = |l: &PaleLine| (l.clear || most && l.whole) && l.contrast >= least;
    let count = with.len() + lines.iter().filter(|l| is_clear(l)).count();
    let sure = size > 2 && count + 1 >= size;
    let add =
        |l: &&PaleLine| 2 * count >= size && (is_clear(l) || sure && l.contrast >= TRACE * usual || ends(l.bar.staff));
    let lines = lines.iter().filter(add);
    lines.map(|l| Barline { kind: b.kind, ..l.bar }).collect()
}

/// Is this column behind the beginning of the staff and not behind its end?
fn is_within(staff: &Staff, x: f32) -> bool {
    let s = staff.spacing_at(x);
    (staff.x0 + 2.0 * s..staff.x1 + 0.5 * s).contains(&x)
}

/// Barlines are of the same kind in all staves of a system, so the majority corrects single mistakes, such as
/// notes that look like the dots of a repeat.
pub fn unify_barlines(systems: &[System], views: &[CleanStaff], barlines: &mut [Barline]) {
    unify_repeats(systems, views, barlines);
    let kinds: Vec<_> = barlines
        .iter()
        .map(|b| {
            let system = systems.iter().find(|s| s.staves.contains(&b.staff));
            let size = system.map_or(1, |s| s.staves.len());
            let reach = 2.0 * views[b.staff].staff.spacing_at(b.x);
            let beside =
                |o: &&Barline| system.is_some_and(|s| s.staves.contains(&o.staff)) && (o.x - b.x).abs() < reach;
            let votes: Vec<_> = barlines.iter().filter(beside).map(|o| o.kind).collect();
            let major = |k: &&BarlineKind| 2 * votes.iter().filter(|v| v == k).count() > size;
            let single = votes.contains(&BarlineKind::Single);
            let last = !barlines.iter().any(|o| o.staff == b.staff && o.x > b.x);
            match votes.iter().find(major) {
                Some(&kind) => kind,
                // One staff sees a second line or dots easily, but a single line that is thick is mostly smeared.
                None if b.kind == BarlineKind::Final && single && !last => BarlineKind::Single,
                None if single && last && votes.contains(&BarlineKind::Final) => BarlineKind::Final,
                None => b.kind,
            }
        })
        .collect();
    barlines.iter_mut().zip(kinds).for_each(|(b, kind)| b.kind = kind);
}

/// The dots of a repeat can be too pale or too close to something else in one staff, but not in all of them. The thick line of
/// a repeat is always found as the one of a final barline.
fn unify_repeats(systems: &[System], views: &[CleanStaff], barlines: &mut [Barline]) {
    use BarlineKind::*;
    /// Beside a thick line and without one, where a flat with its bowl looks a little like dots as well
    const MIN_DOTS: [f32; 2] = [0.25, 0.4];
    let is_thick = |b: &Barline| !matches!(b.kind, Single | Double);
    let dots: Vec<[[bool; 2]; 2]> = barlines
        .iter()
        .map(|b| {
            let [left, right] = dots_beside(&views[b.staff], b);
            let both = b.kind == RepeatBoth;
            MIN_DOTS.map(|min| {
                [
                    left >= min || both || b.kind == RepeatEnd,
                    right >= min || both || b.kind == RepeatStart,
                ]
            })
        })
        .collect();
    let kinds: Vec<BarlineKind> = barlines
        .iter()
        .map(|b| {
            let Some(system) = systems.iter().find(|s| s.staves.contains(&b.staff)) else {
                return b.kind;
            };
            let near = |o: &Barline| {
                let x = continued(views, b.staff, (b.x, b.y), o.staff).0;
                system.staves.contains(&o.staff) && (o.x - x).abs() < 1.5 * views[o.staff].staff.spacing_at(x)
            };
            let all: Vec<usize> = (0..barlines.len()).filter(|&k| near(&barlines[k])).collect();
            let thick = all.iter().any(|&k| is_thick(&barlines[k]));
            // The dots of two chords can lie like those of a repeat.
            let least = if thick { 2 } else { 3 };
            let seen = |side: usize| {
                let count = all.iter().filter(|&&k| dots[k][usize::from(!thick)][side]).count();
                count >= least && 4 * count >= 3 * all.len()
            };
            match (seen(0), seen(1)) {
                (true, true) => RepeatBoth,
                (true, false) => RepeatEnd,
                (false, true) => RepeatStart,
                _ => b.kind,
            }
        })
        .collect();
    barlines.iter_mut().zip(kinds).for_each(|(b, kind)| b.kind = kind);
}

/// Splits a range of staves wherever a staff is not connected to the next one.
fn split(range: Range<usize>, connected: impl Fn(usize) -> bool) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = range.start;
    for i in range.clone() {
        if i + 1 == range.end || !connected(i) {
            out.push(start..i + 1);
            start = i + 1;
        }
    }
    out
}

/// Usually all systems have the same number of staves; corrects single connections that contradict it.
fn regular(connected: &[bool]) -> Vec<bool> {
    const MIN_AGREEMENT: f32 = 0.85;
    let n = connected.len() + 1;
    let pattern = |size: usize| (0..n - 1).map(move |i| !(i + 1).is_multiple_of(size));
    let agreement = |size: usize| {
        pattern(size).zip(connected).filter(|(a, b)| a == *b).count() as f32 / connected.len().max(1) as f32
    };
    // Not a single system: with systems of different sizes, too, most staves are connected.
    let best = (1..n)
        .filter(|&size| n.is_multiple_of(size))
        .max_by(|&a, &b| agreement(a).total_cmp(&agreement(b)));
    match best {
        Some(size) if agreement(size) >= MIN_AGREEMENT => pattern(size).collect(),
        _ => connected.to_vec(),
    }
}

/// Do most barlines go on through the gap below staff `i`?
fn barlines_run_through(level: &GrayImage, staves: &[Staff], barlines: &[Barline], i: usize) -> bool {
    let (a, b) = (&staves[i], &staves[i + 1]);
    let below: Vec<&Barline> = barlines.iter().filter(|q| q.staff == i + 1).collect();
    let (mut pairs, mut through) = (0, 0);
    for p in barlines.iter().filter(|p| p.staff == i) {
        let s = a.spacing_at(p.x);
        let Some(q) = below.iter().find(|q| (q.x - p.x).abs() < 2.0 * s) else {
            continue;
        };
        pairs += 1;
        through += line_between(level, a, b, (p.x, p.y), (q.x, q.y), 0.4) as usize;
    }
    pairs > 0 && 2 * through > pairs
}

/// Do the barlines within staff `i` and the next one stand at different places? Then both are not played together.
fn have_other_measures(staves: &[Staff], barlines: &[Barline], i: usize) -> bool {
    const MIN_COUNT: usize = 3;
    let (count, other, shared) = shared_measures(staves, barlines, i);
    count.min(other) >= MIN_COUNT && 4 * shared <= count
}

/// Do most of them stand at the same places? Some can be missing in a pale copy.
fn have_same_measures(staves: &[Staff], barlines: &[Barline], i: usize) -> bool {
    const MIN_COUNT: usize = 2;
    let (count, other, shared) = shared_measures(staves, barlines, i);
    shared >= MIN_COUNT && 3 * shared >= 2 * count.min(other)
}

/// Number of barlines within staff `i`, within the next one, and of those that go through both
fn shared_measures(staves: &[Staff], barlines: &[Barline], i: usize) -> (usize, usize, usize) {
    const NEAR: f32 = 0.7;
    let inner = |k: usize| {
        let staff = &staves[k];
        let edge = 3.0 * staff.spacing_at(staff.x0);
        let own = barlines.iter().filter(move |b| b.staff == k);
        own.filter(move |b| b.x > staff.x0 + edge && b.x < staff.x1 - edge)
    };
    let (a, b) = (&staves[i], &staves[i + 1]);
    let slope = (a.center_y(a.x1) - a.center_y(a.x0)) / (a.x1 - a.x0);
    // On a tilted page, barlines are not vertical.
    let below = |x: f32| x - slope * (b.center_y(x) - a.center_y(x));
    let shared = |p: &&Barline| inner(i + 1).any(|q| (q.x - below(p.x)).abs() < NEAR * a.spacing_at(p.x));
    (inner(i).count(), inner(i + 1).count(), inner(i).filter(shared).count())
}

/// Is there a continuous line in the gap between the staves? It connects the given points on their middle lines,
/// up to `reach` staff spacings to the side.
/// The dark margin of a copy looks like a line that joins the staves, but it is dotted all over. To the right of a real
/// line the paper is white.
fn is_dirty(level: &GrayImage, a: &Staff, b: &Staff, from: (f32, f32), to: (f32, f32)) -> bool {
    const MAX_INK: f32 = 0.1;
    const CLEF: f32 = 1.8;
    let s = a.spacing_at(from.0);
    // Clefs reach into the gap.
    let (y0, y1) = (a.y_at(2.0, from.0) + CLEF * s, b.y_at(-2.0, to.0) - CLEF * s);
    if y1 - y0 < s {
        return false;
    }
    // Braces have white next to them somewhere, and dirt has only small gaps.
    let strip = |k: usize| {
        let (mut n, mut dark) = (0, 0);
        for y in y0 as i32..y1 as i32 {
            let x = from.0 + (to.0 - from.0) * (y as f32 - from.1) / (to.1 - from.1);
            let left = |k: usize| (x + (0.8 + 0.4 * k as f32) * s) as i32;
            for x in left(k)..left(k + 1) {
                let inside = x >= 0 && y >= 0 && x < level.width() as i32 && y < level.height() as i32;
                n += 1;
                dark += (inside && level.get_pixel(x as u32, y as u32)[0] < INK_LEVEL) as i32;
            }
        }
        dark as f32 / n.max(1) as f32
    };
    let mut strips = [0, 1, 2, 3].map(strip);
    strips.sort_by(f32::total_cmp);
    strips[1] > MAX_INK
}

fn line_between(level: &GrayImage, a: &Staff, b: &Staff, from: (f32, f32), to: (f32, f32), reach: f32) -> bool {
    const MIN_INK: f32 = 0.9;
    ink_between(level, a, b, from, to, reach) >= MIN_INK
}

/// Share of the gap between the staves that this line covers, 1 if there is no gap.
fn ink_between(level: &GrayImage, a: &Staff, b: &Staff, from: (f32, f32), to: (f32, f32), reach: f32) -> f32 {
    let s = a.spacing_at(from.0);
    let (y0, y1) = (a.y_at(2.0, from.0) + 0.3 * s, b.y_at(-2.0, to.0) - 0.3 * s);
    if y1 <= y0 {
        return 1.0;
    }
    let n = (y1 - y0).ceil() as usize;
    let dark = |x: f32, y: f32| {
        // Slight curl moves the line a little.
        let r = (0.1 * s).max(1.0) as i32;
        (-r..=r).any(|d| {
            let (x, y) = (x as i32 + d, y as i32);
            let inside = x >= 0 && y >= 0 && x < level.width() as i32 && y < level.height() as i32;
            inside && level.get_pixel(x as u32, y as u32)[0] < INK_LEVEL
        })
    };
    let ink = |dx: f32| {
        let hit = |i: &usize| {
            // Pages are tilted, so the line is not vertical.
            let y = y0 + *i as f32;
            dark(from.0 + (to.0 - from.0) * (y - from.1) / (to.1 - from.1) + dx, y)
        };
        (0..n).filter(hit).count() as f32 / n as f32
    };
    let steps = (reach * s) as i32;
    (-steps..=steps).map(|d| ink(d as f32)).fold(0.0, f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::Drawing;

    #[test]
    fn marks_between_the_staves_of_a_piano() {
        let staff = crate::drawing::Drawing::staff().views()[0].staff.clone();
        let mut lower = staff.clone();
        for p in lower.lines.iter_mut().flat_map(|l| &mut l.points) {
            p.1 += 200.0;
        }
        let (x, y) = (400.0, lower.center_y(400.0));
        let staves = [staff, lower];
        let place = |joint: Joint, y: f32, upper: f32| {
            let times = [(0, upper), (1, 400.0)];
            staff_of_mark(1, (x, y), &staves, &System::from_joints(&[joint]), &times)
        };
        assert_eq!(place(Joint::Part, y - 80.0, 410.0), 0);
        assert_eq!(place(Joint::System, y - 80.0, 410.0), 1);
        // Within the lower staff, and at a note that only the lower one has
        assert_eq!(place(Joint::Part, y - 10.0, 410.0), 1);
        assert_eq!(place(Joint::Part, y - 80.0, 480.0), 1);
    }

    #[test]
    fn staves_with_other_measures_are_not_joined() {
        let staff = crate::drawing::Drawing::staff().views()[0].staff.clone();
        let mut lower = staff.clone();
        for p in lower.lines.iter_mut().flat_map(|l| &mut l.points) {
            p.1 += 200.0;
        }
        let bar = |staff: usize, x: f32| Barline {
            staff,
            x,
            y: 0.0,
            kind: crate::BarlineKind::Single,
            u0: x,
            u1: x + 3.0,
        };
        let differ = |xs: [f32; 3]| {
            let bars = [400.0, 700.0, 1000.0].map(|x| bar(0, x)).into_iter();
            let bars: Vec<Barline> = bars.chain(xs.map(|x| bar(1, x))).collect();
            have_other_measures(&[staff.clone(), lower.clone()], &bars, 0)
        };
        assert!(differ([430.0, 740.0, 980.0]));
        // One of them can be a stem.
        assert!(!differ([400.0, 740.0, 1005.0]));
        assert!(!differ([400.0, 700.0, 1000.0]));
    }

    #[test]
    fn parts_as_in_the_other_systems() {
        let joined = |sizes: &[usize], barred: &[bool]| {
            let ends = sizes.iter().scan(0, |end, size| {
                *end += size;
                Some(*end - size..*end)
            });
            like_the_others(&ends.collect::<Vec<_>>(), barred)
        };
        // A voice and a piano: its barlines are pale in the last system.
        let barred = [false, true, false, false, true, false, false, false];
        assert!(joined(&[3, 3, 3], &barred)[7]);
        // Only one other system, or one of a different size
        assert!(!joined(&[3, 3], &[false, true, false, false, false])[4]);
        assert!(!joined(&[3, 3, 2], &barred[..7])[6]);
        // The others do not agree.
        let barred = [false, true, false, false, false, false, false, false];
        assert_eq!(joined(&[3, 3, 3], &barred), barred);
    }

    /// Staves of one system, each on a page of its own
    fn system(staves: &[Drawing]) -> (Vec<System>, Vec<CleanStaff>, Vec<Barline>) {
        let views: Vec<CleanStaff> = staves.iter().flat_map(Drawing::views).collect();
        let bars = crate::barlines::detect_barlines(&views);
        (System::from_joints(&vec![Joint::System; views.len() - 1]), views, bars)
    }

    #[test]
    fn all_staves_end_with_the_same_barline() {
        let count = |staves: &[Drawing]| {
            let (systems, views, mut bars) = system(staves);
            let found = bars.len();
            add_pale_lines(&systems, &views, &mut bars);
            (found, bars.len())
        };
        let end = Drawing::staff().views()[0].staff.x1 - 2.0;
        // Nothing is left of the line in the last staff.
        assert_eq!(count(&[lined(end), lined(end), Drawing::staff()]), (2, 3));
        assert_eq!(count(&[lined(end), Drawing::staff(), Drawing::staff()]), (1, 1));
        // The staff goes on.
        let before = end - 2.0 * crate::drawing::SPACING;
        assert_eq!(count(&[lined(before), lined(before), Drawing::staff()]), (2, 2));
    }

    /// On a tilted page, the barline of one staff points to a place beside that of another one.
    #[test]
    fn no_pale_line_beside_a_barline() {
        let both = || {
            let mut page = lined(742.0);
            let (top, bottom) = (page.y(4), page.y(-4));
            page.pale(120, |p| p.line((703.0, top), (703.0, bottom), 3.0));
            page
        };
        let (systems, views, mut bars) = system(&[lined(700.0), both()]);
        bars.retain(|b| b.staff == 0 || b.x > 720.0);
        add_pale_lines(&systems, &views, &mut bars);
        assert_eq!(bars.len(), 2);
    }

    /// Staff with a line, and one with pale dashes of it
    fn lined(x: f32) -> Drawing {
        let mut page = Drawing::staff();
        page.line((x, page.y(4)), (x, page.y(-4)), 3.0);
        page
    }

    fn dashed(x: f32, gray: u8, length: f32) -> Drawing {
        let mut page = Drawing::staff();
        let top = page.y(4) + 3.0;
        page.pale(gray, |p| {
            for y in (0..8).map(|k| top + 10.0 * k as f32) {
                p.line((x, y), (x, y + length), 3.0);
            }
        });
        page
    }

    #[test]
    fn pale_barlines_of_some_staves() {
        let count = |staves: &[Drawing]| {
            let (systems, views, bars) = system(staves);
            let mut all = bars.clone();
            add_pale_lines(&systems, &views, &mut all);
            (bars.len(), all.len())
        };
        let pale = || dashed(703.0, 40, 4.0);
        // One clear line shows what the pale ones are.
        assert_eq!(count(&[lined(700.0), pale(), pale(), pale()]), (1, 4));
        assert_eq!(count(&[lined(700.0), pale()]), (1, 2));
        // A paler one could be anything, unless half of the staves have a barline there.
        let paler = || dashed(700.0, 130, 4.0);
        assert_eq!(count(&[lined(700.0), paler()]), (1, 1));
        assert_eq!(count(&[lined(700.0), paler(), Drawing::staff()]), (1, 1));
        let four = [lined(700.0), lined(700.0), paler(), Drawing::staff()];
        assert_eq!(count(&four), (2, 3));
        // All the other staves make one certain that is hardly to be seen.
        let trace = || dashed(700.0, 200, 4.0);
        assert_eq!(count(&[lined(700.0), lined(700.0), trace()]), (2, 3));
        assert_eq!(count(&[lined(700.0), trace()]), (1, 1));
        // Nothing is added where the paper is white, or where the pale line is the stem of a note.
        assert_eq!(count(&[lined(700.0), lined(700.0), Drawing::staff()]), (2, 2));
        assert_eq!(count(&[lined(700.0), dashed(740.0, 40, 4.0)]), (1, 1));
        let stem = || {
            let mut page = pale();
            page.head(692.0, -3, 1.0);
            page
        };
        assert_eq!(count(&[lined(700.0), stem(), stem(), stem()]), (1, 1));
    }

    /// In one of the staves, the dots are smeared.
    #[test]
    fn dots_of_a_repeat_in_several_staves() {
        let repeat = |dot: f32, smeared: bool| {
            let mut page = Drawing::staff();
            page.line((700.0, page.y(4)), (700.0, page.y(-4)), 3.0);
            page.line((713.0, page.y(4)), (713.0, page.y(-4)), 9.0);
            for y in [page.y(1), page.y(-1)] {
                if smeared {
                    page.pale(120, |p| p.line((686.0, y), (686.0, y), 18.0));
                }
                page.line((686.0, y), (686.0, y), dot * crate::drawing::SPACING);
            }
            page
        };
        let kinds = |staves: &[Drawing]| {
            let (systems, views, mut bars) = system(staves);
            let before: Vec<BarlineKind> = bars.iter().map(|b| b.kind).collect();
            unify_barlines(&systems, &views, &mut bars);
            (before, bars.iter().map(|b| b.kind).collect::<Vec<_>>())
        };
        let (before, after) = kinds(&[repeat(0.4, false), repeat(0.4, true)]);
        assert_eq!(before, [BarlineKind::RepeatEnd, BarlineKind::Final]);
        assert_eq!(after, [BarlineKind::RepeatEnd; 2]);
        // Only one of the staves has dots.
        let (_, after) = kinds(&[repeat(0.4, false), repeat(0.0, false), repeat(0.0, false)]);
        assert_eq!(after, [BarlineKind::Final; 3]);
    }

    /// The left edge of the page was cut off, so that nobody can see which staves belong together.
    #[test]
    fn staves_at_a_cut_edge() {
        let staff = Drawing::staff().views()[0].staff.clone();
        // Another line, the voice, and both staves of the piano
        let joined = |left: f32, voice: [f32; 2], piano: bool, below: f32| {
            let mut staves = vec![staff.clone(); 4];
            for (s, y) in staves.iter_mut().zip([0.0, 250.0, 250.0 + below, 450.0 + below]) {
                let offset = staff.x0 - left;
                s.x0 -= offset;
                s.lines.iter_mut().flat_map(|l| &mut l.points).for_each(|p| {
                    p.0 -= offset;
                    p.1 += y;
                });
            }
            let bar = |(staff, x): (usize, f32)| Barline {
                staff,
                x,
                y: 0.0,
                kind: BarlineKind::Single,
                u0: x,
                u1: x + 3.0,
            };
            let places = voice.map(|x| (1, x)).into_iter();
            let places = places.chain([0, 2, 3].into_iter().flat_map(|i| [(i, 400.0), (i, 700.0)]));
            let bars: Vec<Barline> = places.map(bar).collect();
            let level = GrayImage::from_pixel(1400, 1300, image::Luma([255]));
            let mut connected = [false, false, piano];
            join_by_measures(&level, &staves, &bars, &mut connected);
            connected
        };
        assert_eq!(joined(20.0, [402.0, 700.0], true, 200.0)[1..], [true, true]);
        assert!(!joined(20.0, [402.0, 760.0], true, 200.0)[1]);
        // Further away, where the line would be visible, and for two lines of the same kind
        assert!(!joined(20.0, [402.0, 700.0], true, 350.0)[1]);
        assert!(!joined(100.0, [402.0, 700.0], true, 200.0)[1]);
        assert!(!joined(20.0, [402.0, 700.0], false, 200.0)[1]);
    }

    #[test]
    fn a_missing_connection_is_filled_in() {
        // Four systems of three staves, one line was not found.
        let mut connected: Vec<bool> = (0..11).map(|i| (i + 1) % 3 != 0).collect();
        let expected = connected.clone();
        connected[4] = false;
        assert_eq!(regular(&connected), expected);
        assert_eq!(split(0..6, |i| i != 2), vec![0..3, 3..6]);
        assert_eq!(regular(&[]), Vec::<bool>::new());
        // Systems of three, seven and seven staves
        let uneven: Vec<bool> = (0..16).map(|i| i != 2 && i != 9).collect();
        assert_eq!(regular(&uneven), uneven);
    }
}

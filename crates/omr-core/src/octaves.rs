//! Octave lines: an 8 with a dashed line above or below notes that sound an octave higher or lower than printed.

use crate::components::{Component, all_components, pale_components};
use crate::heads::NoteHead;
use crate::signatures::Clef;
use crate::symbols::{CleanStaff, TALLER};
use crate::systems::System;
use image::GrayImage;
use serde::{Deserialize, Serialize};

/// One that goes on in the next line has a part in each of them.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct OctaveLine {
    /// The staff whose notes are meant.
    pub staff: usize,
    /// It stands above the notes, which sound higher. Below them, they sound lower.
    pub above: bool,
    /// Left edge of the number and right end of the line, on the page.
    pub from: (f32, f32),
    pub to: (f32, f32),
    /// Share of the line that is well visible, 0..1.
    pub score: f32,
    /// Set by hand, see [`crate::corrections`].
    pub manual: bool,
}

impl OctaveLine {
    pub fn middle(&self) -> (f32, f32) {
        ((self.from.0 + self.to.0) / 2.0, (self.from.1 + self.to.1) / 2.0)
    }

    /// `s`: the staff spacing.
    pub fn contains(&self, head: &NoteHead, s: f32) -> bool {
        let staff = head.voice_staff.unwrap_or(head.staff);
        staff == self.staff && (self.from.0 - BEFORE * s..self.to.0 + AFTER * s).contains(&head.x)
    }

    /// How many octaves the notes are moved up.
    pub fn shift(&self) -> i32 {
        if self.above { 1 } else { -1 }
    }
}

/// The heads can begin so far left of the number, and end so far right of the line, in staff spacings.
pub(crate) const BEFORE: f32 = 1.2;
pub(crate) const AFTER: f32 = 0.3;

/// Sizes in staff spacings.
const DIGIT_HEIGHT: std::ops::Range<f32> = 0.8..2.4;
const DIGIT_WIDTH: std::ops::Range<f32> = 0.4..1.7;
const DASH: std::ops::Range<f32> = 0.15..1.5;
const THIN: f32 = 0.35;
const MIN_DASHES: usize = 3;
/// The same if the number is hardly readable. After words such as `cresc.`, there are letters in front of the last one.
const MANY_DASHES: usize = 12;
const SPACE: std::ops::Range<f32> = 0.05..1.4;
/// Distance of the line from the 8, with letters such as `va` between them.
const LABEL: f32 = 4.5;
/// Distance from the clef where one goes on in the next line, behind the key signature.
const AGAIN: f32 = 12.0;
/// No letters stand so close in front of the number.
const FREE: f32 = 0.8;
const HOOK: std::ops::Range<f32> = 0.4..3.2;

/// The line right of a number.
struct Dashes {
    y: f32,
    end: f32,
    count: usize,
    closed: bool,
    /// Length of the dashes and of the whole line
    ink: f32,
    length: f32,
}

pub(crate) fn detect_octaves(
    level: &GrayImage,
    views: &[CleanStaff],
    systems: &[System],
    clefs: &[Clef],
) -> Vec<OctaveLine> {
    let mut out: Vec<OctaveLine> = Vec::new();
    // The line, its number (`None` if it goes on from the line before), and whether it ends with a hook
    let mut open: Vec<(usize, bool)> = Vec::new();
    for (index, system) in systems.iter().enumerate() {
        let before = std::mem::take(&mut open);
        for staff in system.staves.clone() {
            // Lines that go on have the same height everywhere, even if the notes are lower now.
            let taller = before.iter().any(|b| b.0 == staff - system.staves.start);
            let taller = taller.then(|| views[staff].taller(level, TALLER));
            let view = taller.as_ref().unwrap_or(&views[staff]);
            if view.written || view.is_coarse() {
                continue;
            }
            let s = view.spacing;
            let (top, bottom) = (view.geometry.line_y(0), view.geometry.line_y(4));
            let outside = |mut all: Vec<Component>| {
                all.retain(|c| c.center().1 < top || c.center().1 > bottom);
                all.sort_by(|a, b| a.left.total_cmp(&b.left));
                all
            };
            let (all, pale) = (outside(all_components(view)), outside(pale_components(view)));
            let mut add = |x: f32, line: &Dashes, above: bool| {
                let place = |x: f32| view.geometry.to_page(x, line.y);
                // Between two staves, it belongs to the closer one.
                let (from, to) = (place(x), place(line.end));
                let far = |i: usize| (views[i].staff.center_y(from.0) - from.1).abs();
                if system.staves.clone().any(|i| far(i) < far(staff)) {
                    return;
                }
                let end = views[staff].staff.x1;
                if !line.closed && to.0 > end - 3.0 * views[staff].staff.spacing_at(end) {
                    open.push((staff - system.staves.start, above));
                }
                out.push(OctaveLine {
                    staff,
                    above,
                    from,
                    to,
                    score: (line.ink / line.length / 0.5).min(1.0),
                    manual: false,
                });
            };
            let mut taken = f32::MIN;
            for (i, c) in all.iter().enumerate() {
                let above = c.center().1 < top;
                // The g of a syllable has two holes as well, and hyphens can follow it.
                let in_word = |o: &Component| {
                    let beside = o.top < c.bottom && o.bottom > c.top;
                    let speck = o.width() < 0.2 * s && o.height() < 0.2 * s;
                    beside && !speck && o.left < c.left && (-0.3 * s..FREE * s).contains(&(c.left - o.right))
                };
                let clear = is_eight(c, view);
                // Those of the next staff are cut off at the edge.
                let whole =
                    |c: &Component| is_digit(c, s) && c.top > 1.0 && c.bottom < view.cover.height() as f32 - 1.0;
                if c.left < taken || !clear && !whole(c) || all[..i].iter().any(in_word) {
                    continue;
                }
                let line = dashes(&pale, c.right, c.top - 0.3 * s..c.bottom + 0.3 * s, LABEL, above, s);
                if let Some(line) = line.filter(|l| clear || l.count >= MANY_DASHES) {
                    add(c.left, &line, above);
                    taken = line.end;
                }
            }
            // The number can be repeated in brackets, or left out.
            for above in [true, false] {
                let same = index > 0 && systems[index - 1].staves.len() == system.staves.len();
                if !same || !before.contains(&(staff - system.staves.start, above)) {
                    continue;
                }
                let start = clefs[staff].end;
                let side = if above {
                    0.0..top
                } else {
                    bottom..view.cover.height() as f32
                };
                let own: Vec<Component> = pale.iter().filter(|c| c.left >= start - s).cloned().collect();
                if let Some(line) = dashes(&own, start, side, AGAIN, above, s).filter(|l| l.end > taken) {
                    add(start, &line, above);
                }
            }
        }
    }
    out.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.from.0.total_cmp(&b.from.0)));
    out
}

/// Black with two white areas, one above the other. Blur makes them gray.
fn is_eight(c: &Component, view: &CleanStaff) -> bool {
    [0.5, 0.65, 0.8].iter().any(|&limit| has_two_holes(c, view, limit))
}

/// Noise and blur close the holes. Then, only the size of the shape is known.
fn is_digit(c: &Component, s: f32) -> bool {
    let (w, h) = (c.width(), c.height());
    DIGIT_HEIGHT.contains(&(h / s)) && DIGIT_WIDTH.contains(&(w / s)) && w <= 0.9 * h
}

fn has_two_holes(c: &Component, view: &CleanStaff, limit: f32) -> bool {
    let s = view.spacing;
    if !DIGIT_HEIGHT.contains(&(c.height() / s)) || !DIGIT_WIDTH.contains(&(c.width() / s)) || c.width() > c.height() {
        return false;
    }
    let (w, h) = (c.width() as usize + 2, c.height() as usize + 2);
    let mut seen = vec![false; w * h];
    for y in c.top as usize..c.bottom as usize {
        for x in c.left as usize..c.right as usize {
            seen[(y + 1 - c.top as usize) * w + x + 1 - c.left as usize] = view.cover.at(x, y) >= limit;
        }
    }
    // Center and size
    let mut holes: Vec<(f32, f32, f32)> = Vec::new();
    for start in 0..w * h {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        let (mut stack, mut n, mut sum) = (vec![start], 0.0, (0.0, 0.0));
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            n += 1.0;
            sum = (sum.0 + x as f32, sum.1 + y as f32);
            let next = [
                (x > 0).then(|| i - 1),
                (x + 1 < w).then_some(i + 1),
                (y > 0).then(|| i - w),
                (y + 1 < h).then_some(i + w),
            ];
            for j in next.into_iter().flatten() {
                if !std::mem::replace(&mut seen[j], true) {
                    stack.push(j);
                }
            }
        }
        // The first one is the paper around it.
        if start > 0 && n >= 0.015 * s * s {
            holes.push((sum.0 / n, sum.1 / n, n));
        }
    }
    holes.sort_by(|a, b| b.2.total_cmp(&a.2));
    let (Some(a), Some(b)) = (holes.first(), holes.get(1)) else {
        return false;
    };
    // Specks
    if holes.get(2).is_some_and(|h| h.2 > 0.4 * b.2) {
        return false;
    }
    (b.1 - a.1).abs() > 0.3 * c.height() && (b.0 - a.0).abs() < 0.4 * c.width()
}

/// Dashes at the same height, the first one shortly after `start`.
fn dashes(
    all: &[Component],
    start: f32,
    rows: std::ops::Range<f32>,
    reach: f32,
    above: bool,
    s: f32,
) -> Option<Dashes> {
    let thin = |c: &Component| c.height() < THIN * s && DASH.contains(&(c.width() / s));
    let first = |c: &&Component| {
        let near = (-0.1 * s..reach * s).contains(&(c.left - start));
        near && thin(c) && rows.contains(&c.center().1)
    };
    for a in all.iter().filter(first) {
        let mut line = Dashes {
            y: a.center().1,
            end: a.right,
            count: 1,
            closed: false,
            ink: a.width(),
            length: a.width(),
        };
        let mut y = line.y;
        for c in all.iter().filter(|c| c.left > a.left) {
            let gap = (c.left - line.end) / s;
            if gap > SPACE.end || line.closed {
                break;
            }
            if gap < SPACE.start {
                continue;
            }
            let edge = if above { c.top } else { c.bottom };
            if thin(c) && (c.center().1 - y).abs() < 0.2 * s {
                y = c.center().1;
                line.count += 1;
            } else if HOOK.contains(&(c.height() / s)) && c.width() < DASH.end * s && (edge - y).abs() < 0.3 * s {
                let foot = if above { c.bottom - 1.0 } else { c.top };
                // The hook is at the right end, and nothing but a stroke.
                let Some((from, to)) = c.extent(foot as usize) else {
                    continue;
                };
                if (to - from) as f32 > 0.4 * s || c.right - to as f32 > 0.2 * s {
                    continue;
                }
                line.closed = true;
            } else {
                continue;
            }
            line.ink += c.width();
            line.end = c.right;
        }
        line.length = line.end - a.left;
        if line.count >= MIN_DASHES {
            return Some(line);
        }
    }
    None
}

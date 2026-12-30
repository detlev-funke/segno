//! Wavy lines behind the letters "tr", which last as long as the trill.

use serde::{Deserialize, Serialize};

use crate::articulations::{Articulation, ArticulationKind};
use crate::heads::NoteHead;
use crate::staff::Staff;
use crate::symbols::CleanStaff;
use crate::systems::System;

/// Largest distance of a line that goes on from the end of its system, in staff spacings
const REACH: f32 = 2.0;

/// The part of a wavy line that lies in one system
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrillLine {
    pub staff: usize,
    /// The note with the letters, or the first one below a line that goes on from the system before
    pub head: usize,
    /// Ends of the line on the page
    pub from: (f32, f32),
    pub to: (f32, f32),
    /// The line begins here. Otherwise it goes on from the system before.
    pub opens: bool,
    /// The line ends here. Otherwise it goes on in the next system.
    pub closes: bool,
    /// Set by hand
    #[serde(default)]
    pub manual: bool,
}

impl TrillLine {
    pub fn middle(&self) -> (f32, f32) {
        ((self.from.0 + self.to.0) / 2.0, (self.from.1 + self.to.1) / 2.0)
    }

    /// Can it go on in the next line? It says so, or ends close to the end of its staff.
    pub(crate) fn leaves(&self, staves: &[Staff]) -> bool {
        !self.closes || self.reaches(&staves[self.staff])
    }

    fn reaches(&self, staff: &Staff) -> bool {
        self.to.0 >= staff.x1 - REACH * staff.spacing_at(self.to.0)
    }

    /// The last note that is trilled
    pub(crate) fn last(&self, heads: &[NoteHead]) -> usize {
        let own = |h: &usize| {
            let head = &heads[*h];
            head.staff == self.staff && head.grace.is_none() && head.x < self.to.0
        };
        let last = (0..heads.len()).filter(own);
        let last = last.max_by(|&a, &b| heads[a].x.total_cmp(&heads[b].x));
        last.filter(|&l| heads[l].x > heads[self.head].x).unwrap_or(self.head)
    }
}

/// The lines behind these `trills`, and what follows of them in the next systems. In the first system there can also be the
/// rest of one from the page before.
pub(crate) fn detect_trill_lines(
    views: &[CleanStaff],
    systems: &[System],
    heads: &[NoteHead],
    trills: &[Articulation],
) -> Vec<TrillLine> {
    let mut out: Vec<TrillLine> = Vec::new();
    let trills = || trills.iter().filter(|a| a.kind == ArticulationKind::Trill);
    let lettered = |h: usize| trills().any(|t| t.head == Some(h));
    let unlettered = |staff: usize| first_head(heads, staff).filter(|&h| !lettered(h));
    let behind = trills().filter_map(|a| {
        Some(placed(
            &views[a.staff],
            a.staff,
            a.head?,
            &behind_letters(&views[a.staff], a)?,
        ))
    });
    let first = systems.first().map_or(0..0, |s| s.staves.clone());
    let from_before = first.filter_map(|staff| {
        let (view, h) = (&views[staff], unlettered(staff)?);
        let points = from_the_left(view, &heads[h]).filter(|line| is_regular(line, view.spacing))?;
        Some(TrillLine {
            opens: false,
            ..placed(view, staff, h, &points)
        })
    });
    for start in behind.chain(from_before) {
        let mut index = systems.iter().position(|s| s.staves.contains(&start.staff));
        out.push(start);
        // It goes on above the first notes of the staff at the same place.
        while let Some(i) = index {
            let line = &out[out.len() - 1];
            let place = line.staff - systems[i].staves.start;
            let Some(next) = systems.get(i + 1).filter(|n| n.staves.len() == systems[i].staves.len()) else {
                break;
            };
            let staff = next.staves.start + place;
            let end = &views[line.staff].staff;
            if !line.reaches(end) {
                break;
            }
            let Some((h, points)) = unlettered(staff).and_then(|h| Some((h, from_the_left(&views[staff], &heads[h])?)))
            else {
                break;
            };
            out.last_mut().expect("one is found").closes = false;
            out.push(TrillLine {
                opens: false,
                ..placed(&views[staff], staff, h, &points)
            });
            index = Some(i + 1);
        }
    }
    out.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.from.0.total_cmp(&b.from.0)));
    out
}

fn first_head(heads: &[NoteHead], staff: usize) -> Option<usize> {
    let own = (0..heads.len()).filter(|&h| heads[h].staff == staff && heads[h].grace.is_none());
    own.min_by(|&a, &b| heads[a].view.0.total_cmp(&heads[b].view.0))
}

fn placed(view: &CleanStaff, staff: usize, head: usize, points: &[(f32, f32)]) -> TrillLine {
    // The ends of a straight line through the waves
    let part = &points[..points.len().min((2.0 * view.spacing) as usize)];
    let end = &points[points.len() - part.len()..];
    let level = |p: &[(f32, f32)]| p.iter().map(|p| p.1).sum::<f32>() / p.len() as f32;
    let (first, last) = (points[0].0, points[points.len() - 1].0);
    TrillLine {
        staff,
        head,
        from: view.geometry.to_page(first, level(part)),
        to: view.geometry.to_page(last, level(end)),
        opens: true,
        closes: true,
        manual: false,
    }
}

/// The wavy line that begins at the right edge of the letters
fn behind_letters(view: &CleanStaff, a: &Articulation) -> Option<Vec<(f32, f32)>> {
    /// Largest gap between the letters and the line, in staff spacings
    const GAP: f32 = 1.0;
    let s = view.spacing;
    let zoom = s / view.staff.spacing_at(a.x);
    let (x, y) = view.geometry.from_page(a.x, a.y);
    let (right, high) = (x + a.half_width * zoom, a.half_height * zoom);
    let starts = (right - 0.1 * s) as i32..(right + GAP * s) as i32;
    longest(view, starts, (y - high - 0.3 * s) as i32..(y + high) as i32)
}

/// A wavy line above the first note of a system
fn from_the_left(view: &CleanStaff, first: &NoteHead) -> Option<Vec<(f32, f32)>> {
    /// Places where it can begin, seen from the note, in staff spacings
    const START: std::ops::Range<f32> = -3.0..1.0;
    let s = view.spacing;
    let x = first.view.0;
    let bottom = view.step_y(4).min(first.view.1 - 0.5 * s);
    longest(
        view,
        (x + START.start * s) as i32..(x + START.end * s) as i32,
        0..bottom as i32,
    )
}

/// The longest wavy line that begins in these columns and rows
fn longest(view: &CleanStaff, columns: std::ops::Range<i32>, rows: std::ops::Range<i32>) -> Option<Vec<(f32, f32)>> {
    let mut best: Option<Vec<(f32, f32)>> = None;
    for x in columns.step_by(2) {
        for (top, bottom) in strokes(view, x, rows.clone()) {
            let line = waves(view, x, (top + bottom) as f32 / 2.0);
            let length = |l: &[(f32, f32)]| l[l.len() - 1].0 - l[0].0;
            if let Some(line) = line
                && best.as_ref().is_none_or(|b| length(b) < length(&line))
            {
                best = Some(line);
            }
        }
    }
    best
}

/// First and last row of each stroke in a column
fn strokes(view: &CleanStaff, x: i32, rows: std::ops::Range<i32>) -> Vec<(i32, i32)> {
    let mut out: Vec<(i32, i32)> = Vec::new();
    if !(0..view.cover.width() as i32).contains(&x) {
        return out;
    }
    for y in rows.start.max(0)..rows.end.min(view.cover.height() as i32) {
        if view.cover.at(x as usize, y as usize) > 0.5 {
            match out.last_mut() {
                Some(l) if l.1 == y - 1 => l.1 = y,
                _ => out.push((y, y)),
            }
        }
    }
    out
}

/// Follows a thin line to the right as long as it goes up and down evenly. The points are the middle of its stroke.
fn waves(view: &CleanStaff, x: i32, y: f32) -> Option<Vec<(f32, f32)>> {
    /// Largest thickness of the stroke, and its largest step from one column to the next
    const THICK: f32 = 0.6;
    const STEP: f32 = 0.35;
    /// Longest part that is missing or below something else
    const GAP: f32 = 0.5;
    const MIN_TURNS: usize = 5;
    let s = view.spacing;
    let mut line = vec![(x as f32, y)];
    for x in x + 1..view.cover.width() as i32 {
        let last = line[line.len() - 1];
        if x as f32 - last.0 > GAP * s {
            break;
        }
        let near = (last.1 - s) as i32..(last.1 + s) as i32;
        let all = strokes(view, x, near).into_iter();
        let fine = all.filter(|r| (r.1 - r.0 + 1) as f32 <= THICK * s);
        let middle = fine.map(|r| (r.0 + r.1) as f32 / 2.0);
        let next = middle.min_by(|a, b| (a - last.1).abs().total_cmp(&(b - last.1).abs()));
        if let Some(y) = next.filter(|y| (y - last.1).abs() <= STEP * s) {
            line.push((x as f32, y));
        }
    }
    let turns = turns(&line, s);
    if turns.len() < MIN_TURNS {
        return None;
    }
    // Its ends are about half a wave away from the first and last turn.
    let (first, last) = (turns[0], turns[turns.len() - 1]);
    let half = (line[last].0 - line[first].0) / (turns.len() - 1) as f32;
    let (from, to) = (line[first].0 - half, line[last].0 + half);
    line.retain(|p| (from..=to).contains(&p.0));
    Some(line)
}

/// The points where a line turns up or down, as long as they are close to each other
fn turns(line: &[(f32, f32)], s: f32) -> Vec<usize> {
    /// Least height of a wave, and the largest distance of its turns
    const HEIGHT: f32 = 0.12;
    const HALF_WAVE: f32 = 1.0;
    let mut turns: Vec<usize> = Vec::new();
    let (mut extreme, mut down) = (0, None);
    for (i, p) in line.iter().enumerate() {
        let rise = p.1 - line[extreme].1;
        match down {
            None if rise.abs() >= HEIGHT * s => (extreme, down) = (i, Some(rise > 0.0)),
            Some(d) if (rise > 0.0) == d => extreme = i,
            Some(d) if rise.abs() >= HEIGHT * s => {
                if turns
                    .last()
                    .is_some_and(|&t| line[extreme].0 - line[t].0 > HALF_WAVE * s)
                {
                    break;
                }
                turns.push(extreme);
                (extreme, down) = (i, Some(!d));
            }
            _ => {}
        }
    }
    turns
}

/// Are all waves of a long line alike? The edges of words, beams and dirt also go up and down, but not evenly.
fn is_regular(line: &[(f32, f32)], s: f32) -> bool {
    const MIN_TURNS: usize = 12;
    /// Largest deviation of the lengths and heights of the waves from their mean
    const DEVIATION: f32 = 0.25;
    let turns = turns(line, s);
    let even = |size: fn((f32, f32), (f32, f32)) -> f32| {
        let all: Vec<f32> = turns.windows(2).map(|t| size(line[t[0]], line[t[1]])).collect();
        let n = all.len() as f32;
        let mean = all.iter().sum::<f32>() / n;
        (all.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / n).sqrt() <= DEVIATION * mean
    };
    turns.len() >= MIN_TURNS && even(|a, b| b.0 - a.0) && even(|a, b| (b.1 - a.1).abs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corrections::Joint;
    use crate::drawing::{Drawing, SPACING};
    use crate::heads::Known;
    use crate::ornaments::detect_trills;
    use crate::symbols::clean_staves;
    use crate::{Binarization, BinaryImage, detect_durations, detect_heads, detect_staves, glyphs, level};
    use image::imageops::replace;
    use image::{GrayImage, Luma};

    /// A line that goes up and down by `height` every half `wave`
    fn wavy(page: &mut Drawing, x: std::ops::Range<f32>, y: f32, height: f32, wave: f32) {
        let mut a = (x.start, y);
        let mut side = 1.0;
        while a.0 < x.end {
            let b = (a.0 + wave / 2.0, y + side * height / 2.0);
            page.line(a, b, 4.0);
            (a, side) = (b, -side);
        }
    }

    /// Two notes in each system
    fn page(draw: impl Fn(&mut Drawing, f32)) -> Drawing {
        let mut page = Drawing::staff();
        for x in [300.0, 700.0] {
            page.head(x, 1, 1.0);
            page.stem(x, 1, 1.0, page.y(-6));
        }
        let y = page.y(4) - 1.7 * SPACING;
        draw(&mut page, y);
        page
    }

    /// Several systems below each other
    fn views_of(pages: &[Drawing]) -> Vec<CleanStaff> {
        let (width, height) = pages[0].image().dimensions();
        let mut all = GrayImage::from_pixel(width, height * pages.len() as u32, Luma([255]));
        for (i, page) in pages.iter().enumerate() {
            replace(&mut all, page.image(), 0, i as i64 * height as i64);
        }
        let leveled = level(&all, Binarization::Auto);
        clean_staves(&leveled, &detect_staves(&BinaryImage::from_level(&leveled)))
    }

    fn lines(pages: &[Drawing]) -> (Vec<TrillLine>, f32) {
        let views = &views_of(pages)[..];
        let mut known = Known::default();
        let mut heads = detect_heads(views, &known);
        detect_durations(views, &mut known, &mut heads);
        let trills = detect_trills(views, &heads);
        let systems = System::from_joints(&vec![Joint::Separate; views.len() - 1]);
        let found = detect_trill_lines(views, &systems, &heads, &trills);
        for l in &found {
            assert!(heads[l.head].staff == l.staff);
        }
        (found, views[0].staff.x1)
    }

    const HEIGHT: f32 = 0.35 * SPACING;
    const WAVE: f32 = 0.9 * SPACING;

    #[test]
    fn wavy_line_behind_letters() {
        let read = |to: f32, height: f32, letters: bool| {
            lines(&[page(|p, y| {
                if letters {
                    p.letter(&glyphs::TRILL, (300.0, y));
                }
                wavy(p, 332.0..to, y, height, WAVE);
            })])
            .0
        };
        let found = read(600.0, HEIGHT, true);
        let [line] = &found[..] else { panic!("{found:?}") };
        assert!(line.opens && line.closes);
        assert!(
            (line.from.0 - 332.0).abs() < 12.0 && (line.to.0 - 600.0).abs() < 12.0,
            "{line:?}"
        );
        // An almost straight line, a short curl, and a wavy line without the letters
        assert_eq!(read(600.0, 0.06 * SPACING, true), []);
        assert_eq!(read(362.0, HEIGHT, true), []);
        assert_eq!(read(600.0, HEIGHT, false), []);
    }

    #[test]
    fn wavy_line_from_the_page_before() {
        // `uneven`: every other wave is longer
        let read = |x: f32, to: f32, uneven: f32, letters: bool| {
            let draw = |p: &mut Drawing, y: f32| {
                if letters {
                    p.letter(&glyphs::TRILL, (x - 32.0, y));
                }
                let (mut a, mut k) = ((x, y), 0);
                while a.0 < to {
                    let length = WAVE / 2.0 * if k % 4 < 2 { 1.0 + uneven } else { 1.0 - uneven };
                    let b = (a.0 + length, y + if k % 2 == 0 { HEIGHT } else { -HEIGHT } / 2.0);
                    p.line(a, b, 4.0);
                    (a, k) = (b, k + 1);
                }
            };
            let nothing = |_: &mut Drawing, _: f32| {};
            lines(&[page(draw), page(nothing)]).0
        };
        let found = read(260.0, 560.0, 0.0, false);
        let [line] = &found[..] else { panic!("{found:?}") };
        assert!(!line.opens && line.closes && line.staff == 0);
        assert!((line.from.0 - 260.0).abs() < 12.0 && (line.to.0 - 560.0).abs() < 12.0);
        // Too short, uneven, not above the first note
        assert_eq!(read(260.0, 330.0, 0.0, false), []);
        assert_eq!(read(260.0, 560.0, 0.45, false), []);
        assert_eq!(read(400.0, 660.0, 0.0, false), []);
        assert!(read(320.0, 560.0, 0.0, true)[0].opens);
        // The second system would show where it comes from.
        let below = lines(&[page(|_, _| {}), page(|p, y| wavy(p, 260.0..560.0, y, HEIGHT, WAVE))]).0;
        assert_eq!(below, []);
    }

    #[test]
    fn wavy_line_through_two_systems() {
        let read = |to: f32, trill: bool| {
            let first = page(|p, y| {
                p.letter(&glyphs::TRILL, (700.0, y));
                wavy(p, 732.0..to, y, HEIGHT, WAVE);
            });
            let second = page(|p, y| {
                if trill {
                    p.letter(&glyphs::TRILL, (280.0, y));
                    wavy(p, 312.0..500.0, y, HEIGHT, WAVE);
                } else {
                    wavy(p, 270.0..500.0, y, HEIGHT, WAVE);
                }
            });
            lines(&[first, second])
        };
        let end = read(900.0, false).1;
        let ends = |f: &[TrillLine]| f.iter().map(|l| (l.staff, l.opens, l.closes)).collect::<Vec<_>>();
        assert_eq!(ends(&read(end - 10.0, false).0), [(0, true, false), (1, false, true)]);
        // It ends long before the end of the system, or a new one begins there.
        assert_eq!(ends(&read(end - 100.0, false).0), [(0, true, true)]);
        assert_eq!(ends(&read(end - 10.0, true).0), [(0, true, true), (1, true, true)]);
    }
}

//! Staves of a single line, for clapping and other sounds without a pitch.
//!
//! They get the five lines of the usual staff with only the middle one printed, so that everything else can measure in
//! staff spacings as always. What tells such a line from extenders, brackets, underlines and what is left of a torn staff:
//! it is as long as the staff next to it, there is no other line beside it, and the same barlines cross it.

use crate::binarize::BinaryImage;
use crate::runs::ColumnRuns;
use crate::staff::{LINES, Polyline, Staff};
use std::ops::Range;

/// So many barlines inside the staff have to cross a line. A system of two measures has only one: there it needs a line of
/// the same size at the same side of another staff.
const MIN_COMMON: usize = 2;
const MAX_OTHER_SIZE: f32 = 0.1;

/// Adds the staves of a single line to the others, from top to bottom.
pub(crate) fn add_single_lines(img: &BinaryImage, staves: Vec<Staff>) -> Vec<Staff> {
    let runs = ColumnRuns::new(img);
    let finder = Finder { runs, staves: &staves };
    let middle = |s: &Staff| s.center_y((s.x0 + s.x1) / 2.0);
    let beside = (0..staves.len()).flat_map(|i| [(i, true), (i, false)]);
    let lines: Vec<Line> = beside.flat_map(|(i, below)| finder.lines_beside(i, below)).collect();
    let (certain, short): (Vec<Line>, Vec<Line>) = lines.into_iter().partition(|l| l.bars >= MIN_COMMON);
    let proven = |l: &Line| {
        let same = |c: &Line| c.below == l.below && (c.size - l.size).abs() <= MAX_OTHER_SIZE;
        certain.iter().any(same)
    };
    let short: Vec<Staff> = short.into_iter().filter(proven).map(|l| l.staff).collect();
    let mut found: Vec<Staff> = Vec::new();
    for line in certain.into_iter().map(|l| l.staff).chain(short) {
        let same = |o: &Staff| (middle(o) - middle(&line)).abs() < line.spacing_at(line.x0);
        if !found.iter().any(same) {
            found.push(line);
        }
    }
    if found.is_empty() {
        return staves;
    }
    found.extend(staves);
    found.sort_by(|a, b| middle(a).total_cmp(&middle(b)));
    found
}

/// Leaves out what has six lines: a tablature or a pattern for the strings of a guitar is no staff.
pub(crate) fn without_tablatures(img: &BinaryImage, mut staves: Vec<Staff>) -> Vec<Staff> {
    /// Share of the columns with ink of the sixth line, and the same compared with the clearest of the five. Ledger
    /// lines have gaps, and beams can hide some of the five.
    const MIN_SHARE: f32 = 0.6;
    const MIN_LIKE: f32 = 0.9;
    const MAX_AWAY: f32 = 0.15;
    let runs = ColumnRuns::new(img);
    staves.retain(|staff| {
        let most = (1.8 * staff.thickness + 1.0).round() as u32;
        let columns = staff.x0.max(0.0) as usize..(staff.x1 as usize).min(runs.width());
        let share = |line: f32| {
            let is_line = |x: &usize| {
                let middle = *x as f32 + 0.5;
                let (y, near) = (staff.y_at(line, middle), MAX_AWAY * staff.spacing_at(middle));
                let mut thin = runs.column(*x).iter().filter(|r| r.len <= most);
                thin.any(|r| (r.center() - y).abs() <= near.max(1.0))
            };
            columns.clone().filter(is_line).count() as f32 / columns.len().max(1) as f32
        };
        let sixth = share(-3.0).max(share(3.0));
        let clearest = (-2..=2).map(|line| share(line as f32)).fold(0.0, f32::max);
        sixth < MIN_SHARE || sixth < MIN_LIKE * clearest
    });
    staves
}

/// A line below or above a staff
struct Line {
    staff: Staff,
    below: bool,
    /// Compared with the staff
    size: f32,
    /// Number of common barlines
    bars: usize,
}

struct Finder<'a> {
    runs: ColumnRuns,
    staves: &'a [Staff],
}

impl Finder<'_> {
    /// Lines between a staff and the next one
    fn lines_beside(&self, i: usize, below: bool) -> Vec<Line> {
        /// Lyrics can be in between.
        const FAR: f32 = 16.0;
        const NEAR: f32 = 3.5;
        const SEEDS: usize = 7;
        let staff = &self.staves[i];
        let next = if below { i.checked_add(1) } else { i.checked_sub(1) };
        let next = next.and_then(|k| self.staves.get(k));
        let bars = self.barlines(staff);
        let mut out: Vec<Line> = Vec::new();
        for k in 1..=SEEDS {
            let x = staff.x0 + (staff.x1 - staff.x0) * k as f32 / (SEEDS + 1) as f32;
            let side = if below { 1.0 } else { -1.0 };
            let within = |y: f32| {
                let away = side * (y - staff.center_y(x)) / staff.spacing_at(x);
                let free = next.is_none_or(|n| side * (n.y_at(-side * NEAR, x) - y) > 0.0);
                (NEAR..FAR).contains(&away) && free
            };
            let ys: Vec<f32> = self.thin(staff, x).filter(|&y| within(y)).collect();
            for y in ys {
                if out
                    .iter()
                    .any(|o| (o.staff.center_y(x) - y).abs() < o.staff.spacing_at(x))
                {
                    continue;
                }
                let Some(line) = self.traced(staff, (x, y)) else {
                    continue;
                };
                out.extend(self.size(staff, &line, &bars).map(|(size, bars)| Line {
                    staff: sized(&line, size),
                    below,
                    size,
                    bars,
                }));
            }
        }
        out
    }

    /// Heights of the runs of a column that are as thin as the lines of a staff
    fn thin(&self, staff: &Staff, x: f32) -> impl Iterator<Item = f32> {
        let most = (1.8 * staff.thickness + 1.0).round() as u32;
        let column = (x.max(0.0) as usize).min(self.runs.width() - 1);
        let runs = self.runs.column(column).iter();
        runs.filter(move |r| r.len <= most).map(|r| r.center())
    }

    /// Follows a line to both ends. Only if it is as long as the staff and alone. All five lines are still the same.
    fn traced(&self, staff: &Staff, start: (f32, f32)) -> Option<Staff> {
        const MAX_AWAY: f32 = 0.15;
        /// Symbols on the line hide it.
        const MAX_GAP: f32 = 3.0;
        const MIN_SHARE: f32 = 0.6;
        const ENDS: f32 = 2.0;
        /// In a staff of five lines, there is always another one in this distance.
        const BESIDE: Range<f32> = 0.7..1.3;
        const MAX_BESIDE: f32 = 0.3;
        let s = staff.spacing_at(start.0);
        let step = (0.25 * s).max(1.0);
        let mut points = vec![start];
        for side in [-1.0, 1.0] {
            let (mut last, mut slope, mut x) = (start, staff.slope_at(start.0), start.0);
            loop {
                x += side * step;
                if (x - last.0).abs() > MAX_GAP * s || x < staff.x0 - ENDS * s || x > staff.x1 + ENDS * s {
                    break;
                }
                let y = last.1 + slope * (x - last.0);
                let near = self.thin(staff, x);
                let near = near.min_by(|a, b| (a - y).abs().total_cmp(&(b - y).abs()));
                if let Some(near) = near.filter(|near| (near - y).abs() <= MAX_AWAY * s) {
                    slope += 0.1 * ((near - last.1) / (x - last.0) - slope).clamp(-0.05, 0.05);
                    last = (x, near);
                    points.push(last);
                }
            }
        }
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (x0, x1) = (points[0].0, points[points.len() - 1].0);
        let share = points.len() as f32 * step / (staff.x1 - staff.x0);
        if share < MIN_SHARE || (x0 - staff.x0).abs() > ENDS * s || (x1 - staff.x1).abs() > ENDS * s {
            return None;
        }
        let beside = |side: f32| {
            let one = |&&(x, y): &&(f32, f32)| self.thin(staff, x).any(|o| BESIDE.contains(&(side * (o - y) / s)));
            points.iter().filter(one).count() as f32 / points.len() as f32
        };
        if beside(-1.0).max(beside(1.0)) > MAX_BESIDE {
            return None;
        }
        // Medians, since symbols that touch the line move it
        let middle = |part: &[(f32, f32)]| {
            let mut ys: Vec<f32> = part.iter().map(|p| p.1).collect();
            ys.sort_by(f32::total_cmp);
            (
                part.iter().map(|p| p.0).sum::<f32>() / part.len() as f32,
                ys[ys.len() / 2],
            )
        };
        let points: Vec<(f32, f32)> = points.chunks(8).map(middle).collect();
        Some(Staff {
            spacing: points.iter().map(|&(x, _)| (x, staff.spacing_at(x))).collect(),
            lines: std::array::from_fn(|_| Polyline { points: points.clone() }),
            x0,
            x1,
            thickness: staff.thickness,
            confidence: share.min(1.0),
            single: true,
        })
    }

    /// Columns of the strokes through all lines of a staff, without those at its ends
    fn barlines(&self, staff: &Staff) -> Vec<f32> {
        let s = staff.spacing_at(staff.x0);
        let (from, to) = ((staff.x0 + 2.0 * s) as usize, (staff.x1 - 2.0 * s).max(0.0) as usize);
        let through = |x: &usize| {
            let y = |t: f32| staff.y_at(t, *x as f32);
            self.stroke(*x, y(-1.8), y(1.8)).is_some()
        };
        let columns: Vec<usize> = (from..to.min(self.runs.width())).filter(through).collect();
        let groups = columns.chunk_by(|a, b| b - a <= 2);
        groups.map(|g| (g[0] + g[g.len() - 1]) as f32 / 2.0 + 0.5).collect()
    }

    /// Length of the run of a column that covers these rows
    fn stroke(&self, x: usize, top: f32, bottom: f32) -> Option<f32> {
        let mut runs = self.runs.column(x).iter();
        let own = runs.find(|r| r.start as f32 <= top && (r.start + r.len) as f32 >= bottom);
        own.map(|r| r.len as f32)
    }

    /// Staff spacing compared with the one of the staff next to it. Clapping is often printed smaller, but the barlines
    /// always go on for two spacings above and below the line. With the number of those that cross it, or `None` if
    /// most of them do not.
    fn size(&self, staff: &Staff, line: &Staff, bars: &[f32]) -> Option<(f32, usize)> {
        const MIN_SHARE: f32 = 0.5;
        const REACH: f32 = 0.7;
        const SIZES: Range<f32> = 0.5..1.15;
        let length = |x: &f32| {
            let s = staff.spacing_at(*x);
            let slant = -staff.slope_at(*x) * (line.center_y(*x) - staff.center_y(*x));
            let x = *x + slant;
            let columns = (x - REACH * s) as usize..((x + REACH * s) as usize + 1).min(self.runs.width());
            let lengths = columns.filter_map(|x| {
                let y = line.center_y(x as f32);
                self.stroke(x, y - REACH * s, y + REACH * s)
            });
            lengths.max_by(f32::total_cmp).map(|n| (n - line.thickness) / s)
        };
        let mut found: Vec<f32> = bars.iter().filter_map(length).collect();
        if found.is_empty() || (found.len() as f32) < MIN_SHARE * bars.len() as f32 {
            return None;
        }
        found.sort_by(f32::total_cmp);
        let size = found[found.len() / 2] / (LINES - 1) as f32;
        SIZES.contains(&size).then_some((size, found.len()))
    }
}

/// Puts the other four lines at their places.
fn sized(line: &Staff, size: f32) -> Staff {
    let spacing: Vec<(f32, f32)> = line.spacing.iter().map(|&(x, s)| (x, size * s)).collect();
    let moved = |k: usize| {
        let away = k as f32 - (LINES / 2) as f32;
        let points = spacing.iter().map(|&(x, s)| (x, line.center_y(x) + away * s));
        Polyline {
            points: points.collect(),
        }
    };
    Staff {
        lines: std::array::from_fn(moved),
        spacing: spacing.clone(),
        ..line.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::{Drawing, SPACING};
    use crate::{Verticals, detect_staves};

    const MIDDLE: f32 = 500.0;
    /// The line is printed smaller.
    const SMALL: f32 = 0.75 * SPACING;

    /// Middle and spacing of what is found below a staff with four measures
    fn found(draw: impl Fn(&mut Drawing)) -> Vec<(f32, f32)> {
        let mut page = Drawing::staff();
        for x in [340.0, 640.0, 940.0] {
            page.line((x, page.y(4)), (x, page.y(-4)), 3.0);
        }
        draw(&mut page);
        let img = BinaryImage::from_level(page.image());
        let staves = add_single_lines(&img, detect_staves(&img));
        assert_eq!(staves.iter().filter(|s| !s.single).count(), 1);
        let own = staves.iter().filter(|s| s.single);
        own.map(|s| (s.center_y(700.0), s.spacing_at(700.0))).collect()
    }

    fn line(page: &mut Drawing, y: f32, end: f32) {
        page.line((40.0, y), (end, y), 2.0);
    }

    fn bars(page: &mut Drawing) {
        bars_at(page, MIDDLE);
    }

    fn bars_at(page: &mut Drawing, middle: f32) {
        for x in [340.0, 640.0, 940.0] {
            bar(page, x, middle);
        }
    }

    fn bar(page: &mut Drawing, x: f32, middle: f32) {
        page.line((x, middle - 2.0 * SMALL), (x, middle + 2.0 * SMALL), 3.0);
    }

    #[test]
    fn line_with_the_same_barlines() {
        let read = found(|page| {
            line(page, MIDDLE, 1360.0);
            bars(page);
        });
        assert_eq!(read.len(), 1);
        let (y, s) = read[0];
        assert!((y - MIDDLE).abs() < 1.0 && (s - SMALL).abs() < 1.0, "{y} {s}");
    }

    #[test]
    fn line_above_the_staff() {
        const ABOVE: f32 = 120.0;
        let read = found(|page| {
            line(page, ABOVE, 1360.0);
            bars_at(page, ABOVE);
        });
        assert_eq!(read.len(), 1);
        assert!((read[0].0 - ABOVE).abs() < 1.0 && (read[0].1 - SMALL).abs() < 1.0);
    }

    /// A system with these barlines and a line below it that has the same ones
    fn system(xs: &[f32]) -> Drawing {
        let mut page = Drawing::staff();
        line(&mut page, MIDDLE, 1360.0);
        for &x in xs {
            page.line((x, page.y(4)), (x, page.y(-4)), 3.0);
            bar(&mut page, x, MIDDLE);
        }
        page
    }

    #[test]
    fn two_measures_need_another_system() {
        let singles = |systems: &[&[f32]]| {
            let mut page = image::GrayImage::new(1400, 600 * systems.len() as u32);
            for (i, xs) in systems.iter().enumerate() {
                image::imageops::replace(&mut page, system(xs).image(), 0, 600 * i as i64);
            }
            let img = BinaryImage::from_level(&page);
            let staves = add_single_lines(&img, detect_staves(&img));
            staves.iter().map(|s| s.single).collect::<Vec<_>>()
        };
        assert_eq!(singles(&[&[700.0]]), [false]);
        assert_eq!(singles(&[&[700.0], &[500.0]]), [false, false]);
        assert_eq!(singles(&[&[700.0], &[340.0, 640.0]]), [false, true, false, true]);
    }

    #[test]
    fn single_lines_tell_no_slant() {
        let mut page = Drawing::staff();
        line(&mut page, MIDDLE, 1360.0);
        for x in (1..12).map(|k| 110.0 * k as f32) {
            page.line((x, page.y(4)), (x, page.y(-4)), 3.0);
            page.line((x + 1.5, MIDDLE - 2.0 * SMALL), (x - 1.5, MIDDLE + 2.0 * SMALL), 3.0);
        }
        let img = BinaryImage::from_level(page.image());
        let staves = add_single_lines(&img, detect_staves(&img));
        assert_eq!(staves.len(), 2);
        let slope = |staves: &[Staff]| Verticals::estimate(&img, staves).slope_at(700.0, 400.0);
        assert_eq!(slope(&staves), slope(&staves[..1]));
    }

    #[test]
    fn six_lines_are_no_staff() {
        let count = |end: f32| {
            let mut page = Drawing::staff();
            let y = page.y(-6);
            page.line((40.0, y), (end, y), 2.0);
            let img = BinaryImage::from_level(page.image());
            let staves = detect_staves(&img);
            assert_eq!(staves.len(), 1);
            without_tablatures(&img, staves).len()
        };
        assert_eq!(count(1360.0), 0);
        // Ledger lines
        assert_eq!(count(500.0), 1);
    }

    #[test]
    fn many_ledger_lines_above_beams_on_the_middle_line() {
        let mut page = Drawing::staff();
        for k in 0..32 {
            let x = 60.0 + 40.0 * k as f32;
            page.line((x, page.y(6)), (x + 30.0, page.y(6)), 2.0);
            page.line((x, page.y(0)), (x + 30.0, page.y(0)), 9.0);
        }
        let img = BinaryImage::from_level(page.image());
        let staves = detect_staves(&img);
        assert_eq!(staves.len(), 1);
        assert_eq!(without_tablatures(&img, staves).len(), 1);
    }

    #[test]
    fn other_lines_are_no_staves() {
        let underline = found(|page| line(page, MIDDLE, 1360.0));
        assert_eq!(underline, []);
        let short = found(|page| {
            line(page, MIDDLE, 1000.0);
            bars(page);
        });
        assert_eq!(short, []);
        let torn = found(|page| {
            line(page, MIDDLE, 1360.0);
            line(page, MIDDLE + SPACING, 1360.0);
            bars(page);
        });
        assert_eq!(torn, []);
    }
}

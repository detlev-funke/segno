//! Hairpins (crescendo and diminuendo): two straight, thin lines above or below a staff that meet at one end.

use crate::symbols::CleanStaff;
use crate::systems::System;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HairpinKind {
    /// Opens to the right.
    Crescendo,
    Diminuendo,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hairpin {
    pub staff: usize,
    pub kind: HairpinKind,
    /// Left and right end of the line in the middle, on the page.
    pub from: (f32, f32),
    pub to: (f32, f32),
    /// Distance of the lines at the open end, in pixels of the page.
    pub opening: f32,
    /// Quality of the match, 0..1.
    pub score: f32,
    /// Set by hand, see [`crate::corrections`].
    pub manual: bool,
}

impl Hairpin {
    pub fn middle(&self) -> (f32, f32) {
        ((self.from.0 + self.to.0) / 2.0, (self.from.1 + self.to.1) / 2.0)
    }

    /// Both ends of the upper and of the lower line, on the page.
    pub(crate) fn lines(&self) -> [[(f32, f32); 2]; 2] {
        let half = self.opening / 2.0;
        let (left, right) = match self.kind {
            HairpinKind::Crescendo => (0.0, half),
            HairpinKind::Diminuendo => (half, 0.0),
        };
        [-1.0, 1.0].map(|k| {
            [
                (self.from.0, self.from.1 + k * left),
                (self.to.0, self.to.1 + k * right),
            ]
        })
    }
}

/// Ink coverage from which a pixel belongs to a line.
const INK: f32 = 0.3;
/// Largest thickness, printed and drawn by hand, in staff spacings.
const THICK: (f32, f32) = (0.32, 0.6);
/// Columns without the line that are skipped while following it: a stem or a barline.
const SKIP: f32 = 0.4;
/// Longest gap between two pieces of a line.
const GAP: f32 = 2.5;
/// The same between two pieces that lie on exactly the same line. A slur can run so close to it that both are one.
const LONG_GAP: f32 = 4.5;
const MIN_PIECE: f32 = 0.7;
/// Accents have the same shape, but are shorter.
const MIN_LENGTH: f32 = 2.6;
/// No accent opens to the right, so that two clear lines that do can be shorter.
const MIN_CRESCENDO: f32 = 1.5;
const MIN_SCORE: f32 = 0.6;
const MIN_SHORT: f32 = 0.75;
/// Two lines with this distance can be one stroke.
const MERGED: f32 = 0.6;
/// Steepest line.
const MAX_SLOPE: f32 = 0.45;
/// Largest distance of the points of a line from it, and the same in old prints and drawn by hand.
const MAX_OFF: (f32, f32) = (0.09, 0.16);
/// Distance of both lines at the closed and at the open end.
const CLOSED: f32 = 0.4;
/// The same if they go on as a single line from there.
const LINE_CLOSED: f32 = 0.6;
/// The same, drawn by hand with a thick pen.
const WIDE_CLOSED: f32 = 0.7;
/// They meet exactly.
const PERFECT: f32 = 0.12;
const OPEN: std::ops::Range<f32> = 0.45..2.6;
/// The same, drawn by hand.
const WIDE_OPEN: f32 = 3.4;
/// Share of the columns in which a line has to be visible. The upper edges of letters are not connected.
/// Less is enough for long lines.
const MIN_VISIBLE: (f32, f32) = (0.75, 0.65);
const LONG: f32 = 5.0;
/// Length from which the open ends can be further apart.
const LONG_ENDS: f32 = 15.0;

/// Straight piece of a line: y = y0 + slope * (x - x0), with the sums that are needed to add points.
#[derive(Clone, Debug)]
struct Line {
    points: Vec<(f32, f32)>,
    slope: f32,
    /// Height at the first point.
    y0: f32,
    /// Largest distance of the points from it, apart from a few.
    off: f32,
}

impl Line {
    fn new(points: Vec<(f32, f32)>) -> Self {
        let n = points.len() as f32;
        let (mx, my) = points.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0 / n, a.1 + p.1 / n));
        let sums = points.iter().fold((0.0, 0.0), |a, p| {
            let dx = p.0 - mx;
            (a.0 + dx * dx, a.1 + dx * (p.1 - my))
        });
        let slope = sums.1 / sums.0.max(1.0);
        let y0 = my + slope * (points[0].0 - mx);
        let mut line = Self {
            points,
            slope,
            y0,
            off: 0.0,
        };
        let mut off: Vec<f32> = line.points.iter().map(|p| (p.1 - line.at(p.0)).abs()).collect();
        off.sort_by(f32::total_cmp);
        line.off = off[(off.len() - 1) * 19 / 20];
        line
    }

    fn x0(&self) -> f32 {
        self.points[0].0
    }

    fn x1(&self) -> f32 {
        self.points[self.points.len() - 1].0
    }

    fn at(&self, x: f32) -> f32 {
        self.y0 + self.slope * (x - self.points[0].0)
    }
}

/// Searches all staves. `old`: see [`crate::clefs::Clef::old`].
pub(crate) fn detect_hairpins<'a>(views: impl Iterator<Item = (usize, &'a CleanStaff)>, old: bool) -> Vec<Hairpin> {
    let mut out: Vec<Hairpin> = Vec::new();
    for (i, view) in views {
        let (top, bottom) = (view.step_y(5), view.step_y(-5));
        let height = view.cover.height() as f32;
        for rows in [bottom..height, 0.0..top] {
            let loose = old || view.written;
            let lines = lines(view, rows.start as usize..rows.end as usize, loose);
            for new in pairs(view, i, &lines) {
                let s = view.staff.spacing_at(new.from.0);
                let same = |h: &Hairpin| {
                    (h.middle().1 - new.middle().1).abs() < s && h.from.0 < new.to.0 && new.from.0 < h.to.0
                };
                match out.iter().position(same) {
                    None => out.push(new),
                    Some(k) if out[k].staff == i && out[k].score < new.score => out[k] = new,
                    Some(_) => {}
                }
            }
        }
    }
    out
}

/// Between two staves of one instrument, a hairpin belongs to the upper one, and otherwise to the closer one.
pub(crate) fn assign_hairpins(hairpins: &mut [Hairpin], views: &[CleanStaff], systems: &[System]) {
    for h in hairpins {
        let (x, y) = h.middle();
        let above = |i: &usize| views[*i].staff.center_y(x) < y;
        let height = |i: usize| views[i].staff.center_y(x);
        let (over, under): (Vec<usize>, Vec<usize>) = (0..views.len()).partition(above);
        let over = over.into_iter().max_by(|&a, &b| height(a).total_cmp(&height(b)));
        let under = under.into_iter().min_by(|&a, &b| height(a).total_cmp(&height(b)));
        h.staff = match (over, under) {
            (Some(a), Some(b)) => {
                let mut parts = systems.iter().flat_map(|s| &s.parts);
                let together = parts.any(|p| p.contains(&a) && p.contains(&b));
                let upper = together || y - height(a) <= height(b) - y;
                if upper { a } else { b }
            }
            (a, b) => a.or(b).unwrap_or(h.staff),
        };
    }
}

/// All straight, thin lines within some rows.
fn lines(view: &CleanStaff, rows: std::ops::Range<usize>, loose: bool) -> Vec<Line> {
    let s = view.spacing;
    let thick = if view.written { THICK.1 } else { THICK.0 } * s;
    let cover = &view.cover;
    let mut open: Vec<Vec<(f32, f32)>> = Vec::new();
    let mut done: Vec<Vec<(f32, f32)>> = Vec::new();
    for x in 0..cover.width() {
        let mut runs: Vec<f32> = Vec::new();
        let mut y = rows.start;
        while y < rows.end {
            let (mut sum, mut weight) = (0.0, 0.0);
            while y < rows.end && cover.at(x, y) >= INK {
                sum += cover.at(x, y) * (y as f32 + 0.5);
                weight += cover.at(x, y);
                y += 1;
            }
            if weight > 0.0 && weight <= thick {
                runs.push(sum / weight);
            }
            y += 1;
        }
        let here = x as f32 + 0.5;
        let mut free = vec![true; runs.len()];
        for line in &mut open {
            let last = line[line.len() - 1];
            let recent = line[line.len().saturating_sub((1.5 * s) as usize)];
            let slope = if last.0 - recent.0 < 0.4 * s {
                0.0
            } else {
                ((last.1 - recent.1) / (last.0 - recent.0)).clamp(-0.6, 0.6)
            };
            let expected = last.1 + slope * (here - last.0);
            let distance = |i: &usize| (runs[*i] - expected).abs();
            let best = (0..runs.len()).min_by(|a, b| distance(a).total_cmp(&distance(b)));
            // Close to the end where they meet, both lines are one.
            if let Some(i) = best.filter(|i| distance(i) <= 1.3 + 0.05 * (here - last.0)) {
                line.push((here, runs[i]));
                free[i] = false;
            }
        }
        done.extend(open.extract_if(.., |l| here - l[l.len() - 1].0 > SKIP * s));
        open.extend((0..runs.len()).filter(|&i| free[i]).map(|i| vec![(here, runs[i])]));
    }
    done.extend(open);
    let min = MIN_PIECE * s;
    let mut pieces: Vec<Line> = done
        .into_iter()
        .filter(|l| l[l.len() - 1].0 - l[0].0 >= min && l.len() as f32 >= 0.7 * min)
        .flat_map(|l| straight(l, s, if loose { MAX_OFF.1 } else { MAX_OFF.0 }))
        .collect();
    pieces.sort_by(|a, b| a.x0().total_cmp(&b.x0()));
    // Joins what is interrupted by other symbols.
    let max_off = if view.written { MAX_OFF.1 } else { MAX_OFF.0 } * s;
    let mut i = 0;
    while i < pieces.len() {
        let next = (i + 1..pieces.len()).find_map(|k| {
            let (a, b) = (&pieces[i], &pieces[k]);
            let gap = b.x0() - a.x1();
            let (off, turn) = ((a.at(b.x0()) - b.y0).abs(), (a.slope - b.slope).abs());
            let same = off < 0.12 * s && turn < 0.05 && a.off.max(b.off) < 0.05 * s;
            let max_gap = if same { LONG_GAP } else { GAP };
            let fits = (-0.3 * s..max_gap * s).contains(&gap) && off < 0.3 * s && turn < 0.12;
            let joined = || {
                // A slur right beside it makes it too thick to be traced.
                let steps = (1..gap.max(1.0) as i32).map(|d| a.x1() + d as f32);
                let thick = steps.filter(|_| same && gap > GAP * s).map(|x| (x, a.at(x)));
                let between: Vec<(f32, f32)> = thick.collect();
                let whole = between.iter().all(|&p| ink_at(view, p));
                let between = between.into_iter().filter(|_| whole);
                Line::new(
                    a.points
                        .iter()
                        .copied()
                        .chain(between)
                        .chain(b.points.iter().copied())
                        .collect(),
                )
            };
            fits.then(joined).filter(|l| l.off <= max_off).map(|l| (k, l))
        });
        match next {
            Some((k, line)) => {
                pieces[i] = line;
                pieces.remove(k);
            }
            None => i += 1,
        }
    }
    let visible = |l: &Line| {
        let length = l.x1() - l.x0();
        let min = if length < LONG * s {
            MIN_VISIBLE.0
        } else {
            MIN_VISIBLE.1
        };
        l.points.len() as f32 >= min * length
    };
    pieces.retain(|l| l.slope.abs() <= MAX_SLOPE && visible(l));
    pieces
}

/// The straight parts of a traced line, which can be joined with a slur or a letter at its end.
fn straight(points: Vec<(f32, f32)>, s: f32, max_off: f32) -> Vec<Line> {
    let whole = Line::new(points);
    if whole.off <= max_off * s {
        return vec![whole];
    }
    let points = whole.points;
    let bend = |i: usize| {
        let (a, b) = (points[0], points[points.len() - 1]);
        (points[i].1 - a.1 - (b.1 - a.1) * (points[i].0 - a.0) / (b.0 - a.0)).abs()
    };
    let cut = (0..points.len())
        .max_by(|&a, &b| bend(a).total_cmp(&bend(b)))
        .unwrap_or(0);
    let mut out = Vec::new();
    for part in [&points[..cut], &points[cut..]] {
        if part.len() as f32 >= MIN_PIECE * s {
            out.extend(straight(part.to_vec(), s, max_off));
        }
    }
    out
}

/// Is there ink within a pixel above or below a point?
fn ink_at(view: &CleanStaff, (x, y): (f32, f32)) -> bool {
    let rows = (y as i32 - 1).max(0)..=(y as i32 + 1).min(view.cover.height() as i32 - 1);
    x >= 0.0 && rows.into_iter().any(|y| view.cover.at(x as usize, y as usize) >= INK)
}

/// How far there is ink along a line beyond its ends, within some columns
fn follow(view: &CleanStaff, line: &Line, (from, to): (f32, f32)) -> (f32, f32) {
    const REACH: f32 = 3.0;
    let reach = (REACH * view.spacing) as i32;
    let ink = |x: f32| (from..=to).contains(&x) && ink_at(view, (x, line.at(x)));
    let end = |x: f32, side: f32| {
        let steps = (1..=reach).map(|d| x + side * d as f32);
        steps.take_while(|&x| ink(x)).last().unwrap_or(x)
    };
    (end(line.x0(), -1.0), end(line.x1(), 1.0))
}

/// Where a stroke ends that goes on from a point to one side
fn run_on(view: &CleanStaff, start: (f32, f32), side: f32) -> (f32, f32) {
    const REACH: f32 = 3.0;
    /// Two strokes on each other
    const THICK: f32 = 0.5;
    /// Largest distance from the height at the start
    const DRIFT: f32 = 0.3;
    let (s, cover) = (view.spacing, &view.cover);
    let is_ink = |x: f32, y: i32| (0..cover.height() as i32).contains(&y) && cover.at(x as usize, y as usize) >= INK;
    let (mut end, mut first) = (start, None);
    for d in 1..=(REACH * s) as i32 {
        let (x, row) = (start.0 + side * d as f32, end.1 as i32);
        if x < 0.0 || x as usize >= cover.width() {
            break;
        }
        // The start lies between the two strokes, so not always on their ink.
        let rows = &[0, -1, 1, -2, 2][..if d == 1 { 5 } else { 3 }];
        let Some(y) = rows.iter().map(|d| row + d).find(|&y| is_ink(x, y)) else {
            break;
        };
        let top = (0..y).rev().find(|&y| !is_ink(x, y)).map_or(0, |y| y + 1);
        let bottom = (y..).find(|&y| !is_ink(x, y)).unwrap_or(y);
        let middle = (top + bottom) as f32 / 2.0;
        let first = *first.get_or_insert(middle);
        if (bottom - top) as f32 > THICK * s || (middle - first).abs() > DRIFT * s {
            break;
        }
        end = (x, middle);
    }
    end
}

/// Two lines that meet at one end.
fn pairs(view: &CleanStaff, staff: usize, lines: &[Line]) -> Vec<Hairpin> {
    let s = view.spacing;
    let mut out: Vec<(Hairpin, usize, usize)> = Vec::new();
    for (i, a) in lines.iter().enumerate() {
        for (k, b) in lines.iter().enumerate().skip(i + 1) {
            let (x0, x1) = (a.x0().min(b.x0()), a.x1().max(b.x1()));
            // An accent can be joined with a slur at its tip.
            let opens = (a.at(x1) - b.at(x1)).abs() > (a.at(x0) - b.at(x0)).abs();
            // Where they meet, both are one stroke for a while, which is traced as one of them.
            let start = a.x0().max(b.x0());
            let merged = opens && (a.at(start) - b.at(start)).abs() < MERGED * s;
            // A slur that touches one of two long lines that meet exactly makes it too thick to be traced to its end.
            let meet = opens && !view.written && (a.at(x0) - b.at(x0)).abs() < PERFECT * s && x1 - x0 >= LONG * s;
            let [ea, eb] = [a, b].map(|l| {
                if meet {
                    follow(view, l, (x0, x1))
                } else {
                    (l.x0(), l.x1())
                }
            });
            let common = ea.1.min(eb.1) - ea.0.max(eb.0);
            let min_common = match x1 - x0 < 5.0 * s {
                true if !opens => 0.8,
                _ if merged => 0.45,
                _ => 0.55,
            };
            if x1 - x0 < MIN_CRESCENDO * s || common < min_common * (x1 - x0) {
                continue;
            }
            let (up, down) = if a.at((x0 + x1) / 2.0) < b.at((x0 + x1) / 2.0) {
                (a, b)
            } else {
                (b, a)
            };
            let width = |x: f32| (down.at(x) - up.at(x)) / s;
            let kind = if width(x0) < width(x1) {
                HairpinKind::Crescendo
            } else {
                HairpinKind::Diminuendo
            };
            let (closed, open, ends) = match kind {
                HairpinKind::Crescendo => (width(x0), width(x1), (ea.1 - eb.1).abs()),
                HairpinKind::Diminuendo => (width(x1), width(x0), (a.x0() - b.x0()).abs()),
            };
            let (tilt, spread) = ((up.slope + down.slope).abs(), (up.slope - down.slope).abs());
            let loose = if view.written { 1.6 } else { 1.0 };
            let middle = |x: f32| (up.at(x) + down.at(x)) / 2.0;
            let ink = |x: f32| {
                let y = middle(x) as i32;
                (y - 2..=y + 2).any(|y| {
                    let inside =
                        x >= 0.0 && (x as usize) < view.cover.width() && (0..view.cover.height() as i32).contains(&y);
                    inside && view.cover.at(x as usize, y as usize) >= INK
                })
            };
            // Very flat hairpins are a single line for long, which is not traced.
            let single = |d: i32| match kind {
                HairpinKind::Crescendo => ink(x0 - d as f32),
                HairpinKind::Diminuendo => ink(x1 + d as f32),
            };
            let max_closed = if view.written {
                WIDE_CLOSED
            } else if (0..(1.5 * s) as i32).all(single) {
                LINE_CLOSED
            } else {
                CLOSED
            };
            // A long hairpin can be turned a little, and one with two perfect lines a little more.
            let off = up.off.max(down.off) / s;
            let perfect = closed.abs() < PERFECT && ends < 0.25 * s && off < 0.05;
            let short = x1 - x0 < MIN_LENGTH * s;
            if short && (kind == HairpinKind::Diminuendo || ends > 0.25 * s || view.written || view.is_coarse()) {
                continue;
            }
            let max_tilt = if perfect { 1.4 } else { 0.5 * loose };
            // One line of a long hairpin can fade away earlier.
            let fading = s.max((x1 - x0) / LONG_ENDS);
            let turned = tilt > max_tilt * spread && tilt / 2.0 * (x1 - x0) > 0.25 * s;
            if !(-0.35..max_closed).contains(&closed)
                || !(OPEN.start..if view.written { WIDE_OPEN } else { OPEN.end }).contains(&open)
                || ends > 0.6 * loose * fading
                || turned
            {
                continue;
            }
            let tilted = if perfect { 0.15 } else { 0.3 } * tilt / spread;
            let score = 1.0 - 2.0 * off - 0.3 * ends / fading - tilted - 0.3 * (1.0 - common / (x1 - x0));
            if score < if short { MIN_SHORT } else { MIN_SCORE } {
                continue;
            }
            // Close to the end where they meet, both lines are one, which is too thick or too short to be traced.
            let meet = closed.max(0.0) * s / (down.slope - up.slope).abs().max(0.01) + 0.5 * s;
            let steps = (0..meet as i32).map(|d| d as f32);
            let (x0, x1) = match kind {
                HairpinKind::Crescendo => (steps.map(|d| x0 - d).take_while(|&x| ink(x)).last().unwrap_or(x0), x1),
                HairpinKind::Diminuendo => (x0, steps.map(|d| x1 + d).take_while(|&x| ink(x)).last().unwrap_or(x1)),
            };
            // Behind that point, they can run on as a single one.
            let [mut from, mut to] = [x0, x1].map(|x| (x, middle(x)));
            match kind {
                _ if view.written || closed > CLOSED => {}
                HairpinKind::Crescendo => from = run_on(view, from, -1.0),
                HairpinKind::Diminuendo => to = run_on(view, to, 1.0),
            }
            let [from, to] = [from, to].map(|p| view.geometry.to_page(p.0, p.1));
            let opening = open * view.staff.spacing_at(from.0);
            let hairpin = Hairpin {
                staff,
                kind,
                from,
                to,
                opening,
                score,
                manual: false,
            };
            out.push((hairpin, i, k));
        }
    }
    out.sort_by(|a, b| b.0.score.total_cmp(&a.0.score));
    let mut used = vec![false; lines.len()];
    let free = |&(_, i, k): &(Hairpin, usize, usize)| {
        let free = !used[i] && !used[k];
        if free {
            (used[i], used[k]) = (true, true);
        }
        free
    };
    out.into_iter().filter(free).map(|h| h.0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::{Drawing, SPACING};

    #[test]
    fn both_strokes_run_on_as_one() {
        // How far the end is beyond the point where they meet, with a slur that begins there or a single stroke
        let read = |slur: bool| {
            let mut page = Drawing::staff();
            let (x, y, s) = (500.0, page.y(-10), SPACING);
            let tip = (x + 10.0 * s, y);
            for side in [-0.9, 0.9] {
                page.line((x, y + side * s), tip, 3.0);
            }
            page.line(tip, (tip.0 + 2.4 * s, if slur { y + 1.8 * s } else { y }), 6.0);
            let found = detect_hairpins(page.views().iter().enumerate(), false);
            assert_eq!(found.len(), 1);
            (found[0].to.0 - tip.0) / s
        };
        assert!((2.2..2.6).contains(&read(false)), "{}", read(false));
        assert!(read(true) < 1.0, "{}", read(true));
    }

    #[test]
    fn lines_of_old_prints_can_be_bent() {
        let mut page = Drawing::staff();
        let (x, y, s) = (500.0, page.y(-10), SPACING);
        // The upper line rises a little first.
        let bend = (x + 5.0 * s, y - 0.56 * s);
        page.line((x, y - 0.5 * s), bend, 2.0);
        page.line(bend, (x + 15.0 * s, y), 2.0);
        page.line((x, y + 0.5 * s), (x + 15.0 * s, y), 2.0);
        let views = page.views();
        let count = |old| detect_hairpins(views.iter().enumerate(), old).len();
        assert_eq!((count(false), count(true)), (0, 1));
    }

    #[test]
    fn hairpin_turned_beside_a_slur() {
        let s = SPACING;
        // Slope of both lines, and width of the gap in the lower one
        let count = |up: f32, down: f32, gap: f32| {
            let mut page = Drawing::staff();
            let (x, y) = (500.0, page.y(9));
            let at = |slope: f32, d: f32| (x + d * s, y + slope * d * s);
            page.line(at(up, 0.0), at(up, 12.0), 2.0);
            page.line(at(down, 0.0), at(down, 8.0 - gap), 2.0);
            page.line(at(down, 8.0), at(down, 12.0), 2.0);
            let views = page.views();
            detect_hairpins(views.iter().enumerate(), false).len()
        };
        assert_eq!(count(-0.1, 0.0, 0.0), 1);
        assert_eq!(count(-0.1, 0.0, 3.0), 1);
        assert_eq!(count(-0.1, 0.0, 5.0), 0);
        // Two lines that rise together
        assert_eq!(count(-0.2, -0.1, 0.0), 0);
    }

    #[test]
    fn short_hairpins_open_to_the_right() {
        let count = |length: f32, opens: bool| {
            let mut page = Drawing::staff();
            let (left, right, y) = (500.0, 500.0 + length * SPACING, page.y(-10));
            let (closed, open) = if opens { (left, right) } else { (right, left) };
            for side in [-0.6, 0.6] {
                page.line((closed, y), (open, y + side * SPACING), 2.0);
            }
            detect_hairpins(page.views().iter().enumerate(), false).len()
        };
        assert_eq!([count(2.4, true), count(4.0, true), count(4.0, false)], [1, 1, 1]);
        // An accent
        assert_eq!(count(2.4, false), 0);
    }

    #[test]
    fn lines_of_a_crescendo_that_meet_early() {
        // `open`: width at the open end, `gap`: where the lower line begins, both in staff spacings
        let count = |opens: bool, open: f32, gap: f32| {
            let mut page = Drawing::staff();
            let (y, length) = (page.y(-10), 10.0);
            let x = |d: f32| 500.0 + SPACING * if opens { d } else { length - d };
            let at = |d: f32, side: f32| (x(d), y + side * open / 2.0 * SPACING * d / length);
            page.line(at(0.0, -1.0), at(length, -1.0), 2.0);
            page.line(at(gap, 1.0), at(length, 1.0), 2.0);
            detect_hairpins(page.views().iter().enumerate(), false).len()
        };
        assert_eq!([count(true, 1.0, 1.0), count(true, 1.0, 5.0)], [1, 1]);
        // Far from each other where the shorter one begins, or open to the left
        assert_eq!([count(true, 1.6, 5.0), count(false, 1.0, 5.0)], [0, 0]);
    }

    #[test]
    fn slur_that_touches_a_hairpin() {
        // Where a slur lies on the lower line, from its start on, in staff spacings, and whether the line is there
        let count_of = |length: f32, from: f32, to: f32, line: bool| {
            let mut page = Drawing::staff();
            let (x, y) = (500.0, page.y(9));
            let at = |d: f32, side: f32| (x + d * SPACING, y + side * 0.1 * d * SPACING);
            page.line(at(0.0, -1.0), at(length, -1.0), 2.0);
            for (a, b) in [(0.0, from), (to, length)] {
                page.line(at(a, 1.0), at(b, 1.0), 2.0);
            }
            if line {
                page.line(at(from, 1.0), at(to, 1.0), 2.0);
                let below = |(x, y): (f32, f32)| (x, y + 3.0);
                page.line(below(at(from + 0.2, 1.0)), below(at(to - 0.2, 1.0)), 8.0);
            }
            detect_hairpins(page.views().iter().enumerate(), false).len()
        };
        let count = |from: f32, to: f32, line: bool| count_of(12.0, from, to, line);
        // In the middle, or at its end
        assert_eq!([count(3.9, 8.25, true), count(9.5, 12.0, true)], [1, 1]);
        assert_eq!(count(3.8, 8.3, false), 0);
        // The end of a short one is too uncertain.
        assert_eq!(count_of(4.8, 2.4, 4.8, true), 0);
    }

    #[test]
    fn one_line_of_a_long_hairpin_fades_away() {
        // Lines of a length in staff spacings, the upper one a little shorter
        let count = |length: f32| {
            let mut page = Drawing::staff();
            let (x, y) = (300.0, page.y(10));
            for (side, end) in [(-1.0, length - 0.8), (1.0, length)] {
                let at = |d: f32| (x + d * SPACING, y + side * 0.5 * d / length * SPACING);
                page.line(at(0.0), at(end), 2.0);
            }
            detect_hairpins(page.views().iter().enumerate(), false).len()
        };
        assert_eq!([count(25.0), count(10.0)], [1, 0]);
    }
}

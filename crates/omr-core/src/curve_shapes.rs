//! Smooth shapes for curves that lie on a staff line, where their ink cannot be told from the line in a single column.

use crate::curves::{is_clear, is_upright};
use crate::symbols::CleanStaff;

type Point = (f32, f32);

/// Ends and handles of a cubic curve, as which ties and slurs are engraved
type Bow = [Point; 4];

/// Number of places at which a bow is compared with the ink
const PLACES: usize = 40;

fn at(bow: &Bow, t: f32) -> Point {
    let u = 1.0 - t;
    let k = [u * u * u, 3.0 * t * u * u, 3.0 * t * t * u, t * t * t];
    let sum = |f: fn(&Point) -> f32| bow.iter().zip(k).map(|(p, k)| k * f(p)).sum();
    (sum(|p| p.0), sum(|p| p.1))
}

fn places(bow: &Bow, n: usize) -> Vec<Point> {
    (0..n).map(|i| at(bow, i as f32 / (n - 1) as f32)).collect()
}

fn far(a: Point, b: Point) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// Ink that is darker than the staff lines are there
struct Ink<'a> {
    view: &'a CleanStaff,
    /// For each row close to a staff line, how dark it usually is, one value for each of [`Ink::STEP`] columns
    usual: Vec<Option<Vec<f32>>>,
    /// Middle and size of the heads
    heads: &'a [(f32, f32, f32)],
    /// Left, top, right and bottom edge of other signs
    signs: &'a [[f32; 4]],
}

impl<'a> Ink<'a> {
    const STEP: usize = 20;

    fn new(view: &'a CleanStaff, heads: &'a [(f32, f32, f32)], signs: &'a [[f32; 4]], columns: [f32; 2]) -> Self {
        /// Half the height of the part around a line, and half the width of the part that tells how dark it is
        const AROUND: f32 = 0.45;
        const NEAR: f32 = 4.0;
        let (s, cover) = (view.spacing, &view.cover);
        let near_line = |y: usize| (0..5).any(|l| (view.geometry.line_y(l) - y as f32 - 0.5).abs() < AROUND * s);
        let row = |y: usize| {
            let median = |k: usize| {
                let x = (k * Self::STEP) as f32;
                if x < columns[0] - 2.0 * s || x > columns[1] + 2.0 * s {
                    return 0.0;
                }
                let part = (x - NEAR * s).max(0.0) as usize..((x + NEAR * s) as usize).min(cover.width());
                let mut values: Vec<f32> = part.map(|x| cover.at(x, y)).collect();
                values.sort_by(f32::total_cmp);
                values.get(values.len() / 2).copied().unwrap_or(0.0)
            };
            (0..cover.width() / Self::STEP + 2).map(median).collect()
        };
        let usual = (0..cover.height()).map(|y| near_line(y).then(|| row(y))).collect();
        Self {
            view,
            usual,
            heads,
            signs,
        }
    }

    /// Nothing shows on a line that is black itself.
    const BLACK: f32 = 0.9;

    /// Is the staff line that is closest to a place black over as many rows as a curve is thick?
    fn is_hidden(&self, (x, y): Point) -> bool {
        const AROUND: f32 = 0.3;
        const THICK: f32 = 0.17;
        let s = self.view.spacing;
        let lines = (0..5).map(|l| self.view.geometry.line_y(l));
        let Some(line) = lines.min_by(|a, b| (a - y).abs().total_cmp(&(b - y).abs())) else {
            return false;
        };
        let rows = (line - AROUND * s).max(0.0) as usize..=(line + AROUND * s).max(0.0) as usize;
        let usual = |y: usize| Some(self.usual.get(y)?.as_ref()?[x.max(0.0) as usize / Self::STEP]);
        rows.filter_map(usual).filter(|&u| u >= Self::BLACK).count() as f32 > THICK * s
    }

    /// Ink in a pixel, 0 to 1
    fn pixel(&self, x: i32, y: i32) -> f32 {
        let cover = &self.view.cover;
        if x < 0 || y < 0 || x as usize >= cover.width() || y as usize >= cover.height() {
            return 0.0;
        }
        let value = cover.at(x as usize, y as usize);
        match &self.usual[y as usize] {
            _ if value < 0.05 => 0.0,
            Some(row) => {
                let t = x as f32 / Self::STEP as f32;
                let k = t as usize;
                let usual = row[k] + (row[k + 1] - row[k]) * (t - k as f32);
                if usual < Self::BLACK {
                    ((value - usual) / (1.0 - usual)).max(0.0)
                } else {
                    0.0
                }
            }
            None => value,
        }
    }

    fn between(&self, (x, y): Point) -> f32 {
        let (x, y) = (x - 0.5, y - 0.5);
        let (u, v) = (x.floor(), y.floor());
        let (a, b, u, v) = (x - u, y - v, u as i32, v as i32);
        let row = |v: i32| self.pixel(u, v) * (1.0 - a) + self.pixel(u + 1, v) * a;
        row(v) * (1.0 - b) + row(v + 1) * b
    }

    fn in_head(&self, (x, y): Point) -> bool {
        const HALF: Point = (0.75, 0.62);
        let s = self.view.spacing;
        let inside = |h: &(f32, f32, f32)| {
            let (u, v) = ((x - h.0) / (HALF.0 * s * h.2), (y - h.1) / (HALF.1 * s * h.2));
            u * u + v * v < 1.0
        };
        self.heads.iter().any(inside)
    }

    fn in_sign(&self, (x, y): Point) -> bool {
        let inside = |b: &[f32; 4]| (b[0]..=b[2]).contains(&x) && (b[1]..=b[3]).contains(&y);
        self.signs.iter().any(inside)
    }

    /// Does ink go straight on above and below a place?
    fn on_stem(&self, (x, y): Point) -> bool {
        const HEIGHT: f32 = 0.6;
        const DARK: f32 = 0.3;
        let on =
            |up: f32| (1..=4).all(|i| self.between((x, y + up * i as f32 * HEIGHT / 4.0 * self.view.spacing)) >= DARK);
        on(1.0) && on(-1.0)
    }

    /// How dark the staff line in this row is, or one so close to it that it can be thicker here. 0 without one
    fn line(&self, y: f32) -> f32 {
        const NEAR: f32 = 0.1;
        let (y, near) = (y.max(0.0) as usize, (NEAR * self.view.spacing) as usize);
        let rows = (y.saturating_sub(near)..=y + near).filter_map(|y| self.usual.get(y)?.as_ref());
        rows.flatten().copied().fold(0.0, f32::max)
    }

    /// How well a line follows ink that is darker than both sides. A longer one is only better if there is ink.
    fn score(&self, line: &[Point]) -> f32 {
        const COST: f32 = 0.13;
        const HALF: f32 = 0.07;
        const BESIDE: f32 = 0.3;
        let s = self.view.spacing;
        let n = line.len();
        let part = |i: usize| {
            let (a, b) = (line[i.saturating_sub(1)], line[(i + 1).min(n - 1)]);
            let long = far(a, b).max(0.001);
            let side = ((a.1 - b.1) / long, (b.0 - a.0) / long);
            let value = |k: f32| self.between((line[i].0 + k * s * side.0, line[i].1 + k * s * side.1));
            let value = if self.in_head(line[i]) || self.in_sign(line[i]) {
                -1.0
            } else {
                let on = (2.0 * value(0.0) + value(HALF) + value(-HALF)) / 4.0;
                let on = if on > COST && self.on_stem(line[i]) { 0.0 } else { on };
                on - (value(BESIDE) + value(-BESIDE)) / 4.0 - COST
            };
            value * long / s * if i == 0 || i == n - 1 { 1.0 } else { 0.5 }
        };
        (0..n).map(part).sum()
    }
}

/// The bow with the same ends that is closest to a line
fn closest(points: &[Point]) -> Option<Bow> {
    const ROUNDS: usize = 8;
    let (a, b) = (*points.first()?, *points.last()?);
    let mut long = vec![0.0];
    for w in points.windows(2) {
        long.push(long[long.len() - 1] + far(w[0], w[1]));
    }
    let whole = long[long.len() - 1].max(1.0);
    let mut t: Vec<f32> = long.iter().map(|l| l / whole).collect();
    let mut bow = [a, a, b, b];
    for _ in 0..ROUNDS {
        // Least squares for both handles
        let (mut m, mut right) = ([0.0f32; 3], [(0.0f32, 0.0f32); 2]);
        for (p, &t) in points.iter().zip(&t) {
            let u = 1.0 - t;
            let (k0, k1, k2, k3) = (u * u * u, 3.0 * t * u * u, 3.0 * t * t * u, t * t * t);
            let rest = (p.0 - k0 * a.0 - k3 * b.0, p.1 - k0 * a.1 - k3 * b.1);
            m = [m[0] + k1 * k1, m[1] + k1 * k2, m[2] + k2 * k2];
            right[0] = (right[0].0 + k1 * rest.0, right[0].1 + k1 * rest.1);
            right[1] = (right[1].0 + k2 * rest.0, right[1].1 + k2 * rest.1);
        }
        let det = m[0] * m[2] - m[1] * m[1];
        if det < 1e-6 {
            return None;
        }
        let solve = |r: [f32; 2]| [(r[0] * m[2] - r[1] * m[1]) / det, (r[1] * m[0] - r[0] * m[1]) / det];
        let (x, y) = (solve([right[0].0, right[1].0]), solve([right[0].1, right[1].1]));
        bow = [a, (x[0], y[0]), (x[1], y[1]), b];
        let all = places(&bow, 200);
        for (p, t) in points.iter().zip(&mut t) {
            let near = (0..all.len()).min_by(|&i, &k| far(all[i], *p).total_cmp(&far(all[k], *p)))?;
            *t = near as f32 / (all.len() - 1) as f32;
        }
    }
    Some(bow)
}

/// Distance of a place from a line
fn aside(line: &[Point], p: Point) -> f32 {
    line.iter().map(|q| far(*q, p)).fold(f32::MAX, f32::min)
}

/// A line with points that are at most one pixel apart
pub(crate) fn dense(points: &[Point]) -> Vec<Point> {
    let between = |w: &[Point]| {
        let (a, b) = (w[0], w[1]);
        let n = far(a, b).ceil().max(1.0) as usize;
        let place = move |i: usize| {
            let t = i as f32 / n as f32;
            (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
        };
        (0..n).map(place)
    };
    points
        .windows(2)
        .flat_map(between)
        .chain(points.last().copied())
        .collect()
}

/// Follows both ends of a curve along its bend as long as there is ink, which can be pale or hidden behind a staff line for a
/// moment. Not into a stem, head, dot or sign. `dots`: middle and radius, `signs`: left, top, right and bottom edge
pub(crate) fn lengthened(
    view: &CleanStaff,
    points: &[Point],
    heads: &[(f32, f32, f32)],
    dots: &[(f32, f32, f32)],
    signs: &[[f32; 4]],
) -> Option<Vec<Point>> {
    /// Part of the curve that tells its bend
    const BEND: f32 = 1.6;
    const STEP: f32 = 0.05;
    /// Shortest and longest tip
    const TIP: (f32, f32) = (0.25, 1.2);
    /// How much darker than both sides it is, also compared with the curve, and how far away they are
    const LEAST: (f32, f32) = (0.1, 0.2);
    const BESIDE: f32 = 0.35;
    /// How far the ink can be beside the bend from one step to the next
    const PLAY: f32 = 0.02;
    /// Without any ink
    const GAP: usize = 5;
    /// Lines are not as dark everywhere, so that more ink is needed on one of this darkness. A tip on a darker one is only
    /// certain if it goes on behind it.
    const LINE: f32 = 0.25;
    const ON_LINE: f32 = 0.25;
    const DARK_LINE: f32 = 0.7;
    /// Where it crosses a staff line, its drawing can be beside the ink. This tip has to be longer, and the drawing comes to
    /// it over this length.
    const ASIDE: [f32; 4] = [0.1, -0.1, 0.2, -0.2];
    const ASIDE_TIP: f32 = 0.5;
    const BACK: f32 = 1.2;
    let s = view.spacing;
    let (first, last) = (*points.first()?, *points.last()?);
    if points.len() < 4 || last.0 - first.0 < s {
        return None;
    }
    let ink = Ink::new(view, heads, signs, [first.0, last.0]);
    let contrast = |p: Point, side: Point| {
        let value = |k: f32| ink.between((p.0 + k * s * side.0, p.1 + k * s * side.1));
        value(0.0) - value(BESIDE).max(value(-BESIDE))
    };
    let mut own: Vec<f32> = points
        .windows(2)
        .map(|w| {
            let long = far(w[0], w[1]).max(0.001);
            let side = ((w[0].1 - w[1].1) / long, (w[1].0 - w[0].0) / long);
            contrast(((w[0].0 + w[1].0) / 2.0, (w[0].1 + w[1].1) / 2.0), side)
        })
        .collect();
    own.sort_by(f32::total_cmp);
    let least = LEAST.0.max(LEAST.1 * own[own.len() / 2]);
    let other = |p: Point| {
        let dot = dots.iter().any(|d| far((d.0, d.1), p) < d.2 + 0.15 * s);
        dot || ink.in_sign(p) || ink.in_head(p) || is_upright(view, p.0 as i32, p.1 as i32) || ink.on_stem(p)
    };
    let mut out = points.to_vec();
    let mut changed = false;
    for _ in 0..2 {
        out.reverse();
        let end = out[out.len() - 1];
        let near: Vec<Point> = out
            .iter()
            .rev()
            .take_while(|p| far(**p, end) < BEND * s)
            .copied()
            .collect();
        let near = if near.len() < 4 {
            out.iter().rev().take(4).copied().collect()
        } else {
            near
        };
        // Least squares: end + a l + b l² for the distance l from the end
        let (mut m, mut right) = ([0.0f32; 3], [(0.0f32, 0.0f32); 2]);
        for p in &near {
            let l = -far(*p, end) / s;
            m = [m[0] + l * l, m[1] + l * l * l, m[2] + l * l * l * l];
            let d = (p.0 - end.0, p.1 - end.1);
            right[0] = (right[0].0 + l * d.0, right[0].1 + l * d.1);
            right[1] = (right[1].0 + l * l * d.0, right[1].1 + l * l * d.1);
        }
        let det = m[0] * m[2] - m[1] * m[1];
        if det < 1e-6 {
            continue;
        }
        let a = (
            (right[0].0 * m[2] - right[1].0 * m[1]) / det,
            (right[0].1 * m[2] - right[1].1 * m[1]) / det,
        );
        let b = (
            (right[1].0 * m[0] - right[0].0 * m[1]) / det,
            (right[1].1 * m[0] - right[0].1 * m[1]) / det,
        );
        let side_at = |l: f32| {
            let d = (a.0 + 2.0 * b.0 * l, a.1 + 2.0 * b.1 * l);
            let long = d.0.hypot(d.1).max(0.001);
            (-d.1 / long, d.0 / long)
        };
        let follow = |from: f32| {
            let (mut tip, mut off, mut missed) = (Vec::new(), from, 0);
            let mut whole = 0;
            for i in 1..=(TIP.1 / STEP) as usize {
                let l = i as f32 * STEP;
                let side = side_at(l);
                let place = |off: f32| {
                    let (x, y) = (end.0 + a.0 * l + b.0 * l * l, end.1 + a.1 * l + b.1 * l * l);
                    (x + off * s * side.0, y + off * s * side.1)
                };
                let best = [0.0, -PLAY, PLAY].map(|k| (contrast(place(off + k), side), off + k));
                let best = best.into_iter().fold(best[0], |a, b| if b.0 > a.0 { b } else { a });
                let p = place(best.1);
                if other(p) {
                    break;
                }
                let line = ink.line(p.1);
                if best.0 >= if line >= LINE { least.max(ON_LINE) } else { least } {
                    (off, missed) = (best.1, 0);
                    tip.push(p);
                    if line < DARK_LINE {
                        whole = tip.len();
                    }
                } else {
                    missed += 1;
                    tip.push(p);
                    if missed > GAP || is_clear(view, p.1 as i32) {
                        break;
                    }
                }
            }
            tip.truncate(whole);
            tip
        };
        let length = |tip: &[Point]| tip.last().map_or(0.0, |t| far(*t, end) / s);
        let tip = follow(0.0);
        if length(&tip) >= TIP.0 {
            out.extend(tip);
            changed = true;
            continue;
        }
        let tips = ASIDE.map(|off| (off, follow(off)));
        let longest = tips.into_iter().max_by(|a, b| length(&a.1).total_cmp(&length(&b.1)));
        let Some((off, tip)) = longest.filter(|(_, tip)| length(tip) >= ASIDE_TIP) else {
            continue;
        };
        let side = side_at(0.0);
        let moved = |p: Point| {
            let part = off * s * (1.0 - far(p, end) / (BACK * s)).max(0.0);
            (p.0 + part * side.0, p.1 + part * side.1)
        };
        // The way to it is not paler than the drawing before.
        let way = || near.iter().filter(|p| far(**p, end) < 0.5 * BACK * s);
        if way().map(|p| ink.between(moved(*p))).sum::<f32>() < 0.8 * way().map(|p| ink.between(*p)).sum::<f32>() {
            continue;
        }
        out.iter_mut().for_each(|p| *p = moved(*p));
        out.extend(tip);
        changed = true;
    }
    changed.then_some(out)
}

/// A curve on a staff line whose drawing is uneven, as a bow that follows its ink. The line around it is subtracted, so that the
/// ends show there as well. Not for the flat slurs of old prints, which have another shape. `heads`: middle and size, `signs`: the edges
pub(crate) fn smoothed(
    view: &CleanStaff,
    points: &[Point],
    heads: &[(f32, f32, f32)],
    signs: &[[f32; 4]],
) -> Option<Vec<Point>> {
    /// Distance from a line that counts as on it
    const ON_LINE: f32 = 0.3;
    /// How far the drawing of a smooth curve is away from a bow
    const UNEVEN: f32 = 0.05;
    /// So far can an end move.
    const MOVED: f32 = 1.1;
    /// Shortest distance of a handle from its end, compared with the width
    const HANDLE: f32 = 0.15;
    /// Largest and smallest step
    const STEPS: (f32, f32) = (0.25, 0.02);
    /// Where its ink is clear, the curve was right, also nearly at its ends.
    const PLAY: f32 = 0.12;
    const PLAY_AT_ENDS: f32 = 0.17;
    const ENDS: f32 = 1.2;
    /// The ends of the bow show at least a little.
    const LEAST: f32 = 0.1;
    let s = view.spacing;
    let (first, last) = (*points.first()?, *points.last()?);
    let on_line = |p: &Point| (0..5).any(|l| (view.geometry.line_y(l) - p.1).abs() < ON_LINE * s);
    if points.len() < 4 || last.0 - first.0 < s || !points.iter().any(on_line) {
        return None;
    }
    let start = closest(points)?;
    let line = places(&start, 200);
    if points.iter().all(|&p| aside(&line, p) < UNEVEN * s) {
        return None;
    }
    let ink = Ink::new(view, heads, signs, [first.0, last.0]);
    if points.iter().filter(|p| on_line(p)).any(|&p| ink.is_hidden(p)) {
        return None;
    }
    let fits = |b: &Bow| {
        let wide = b[3].0 - b[0].0;
        (b[0].0 - first.0).abs() < MOVED * s
            && (b[3].0 - last.0).abs() < MOVED * s
            && b[1].0 - b[0].0 > HANDLE * wide
            && b[3].0 - b[2].0 > HANDLE * wide
            && b[2].0 >= b[1].0
    };
    let mut bow = start;
    let mut best = ink.score(&places(&bow, PLACES));
    let mut step = STEPS.0 * s;
    while step > STEPS.1 * s {
        let mut better = false;
        for k in 0..4 {
            for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                let mut other = bow;
                other[k] = (bow[k].0 + step * dx, bow[k].1 + step * dy);
                if !fits(&other) {
                    continue;
                }
                let score = ink.score(&places(&other, PLACES));
                if score > best + 1e-4 {
                    (bow, best, better) = (other, score, true);
                }
            }
        }
        if !better {
            step /= 2.0;
        }
    }
    let line = places(&bow, 200);
    let stays = points.iter().all(|&p| {
        let (x, y) = (p.0 as i32, p.1 as i32);
        let clear = is_clear(view, y) && !is_upright(view, x, y) && view.cover.at(x as usize, y as usize) >= 0.5;
        let inner = p.0 - first.0 > ENDS * s && last.0 - p.0 > ENDS * s;
        let play = if inner { PLAY } else { PLAY_AT_ENDS };
        !clear || ink.in_head(p) || ink.in_sign(p) || aside(&line, p) < play * s
    });
    let shows = |p: &Point| ink.between(*p) >= LEAST && !ink.in_head(*p) && !ink.in_sign(*p);
    let (from, to) = (line.iter().position(shows)?, line.iter().rposition(shows)?);
    let line = line[from..=to].to_vec();
    (stays && best >= ink.score(points)).then_some(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::{Drawing, SPACING};

    /// A bow that crosses a staff line near both of its ends
    const BOW: Bow = [(400.0, 288.0), (440.0, 262.0), (520.0, 262.0), (560.0, 288.0)];

    /// A page with the bow, as dark as `gray`, and its points between two columns in the view
    fn drawn(gray: u8, draw: impl Fn(&mut Drawing)) -> CleanStaff {
        let mut page = Drawing::staff();
        draw(&mut page);
        page.pale(gray, |page| {
            places(&BOW, 300).windows(2).for_each(|w| page.line(w[0], w[1], 3.0));
        });
        page.views().remove(0)
    }

    fn part(view: &CleanStaff, columns: std::ops::Range<f32>) -> Vec<Point> {
        let all = places(&BOW, 161);
        let own = all.into_iter().filter(|p| columns.contains(&p.0));
        own.map(|p| view.geometry.from_page(p.0, p.1)).collect()
    }

    fn page_ends(view: &CleanStaff, points: &[Point]) -> [Point; 2] {
        [points[0], points[points.len() - 1]].map(|p| view.geometry.to_page(p.0, p.1))
    }

    /// Largest distance from the bow
    fn off(view: &CleanStaff, points: &[Point]) -> f32 {
        let bow = part(view, 0.0..1000.0);
        points.iter().map(|p| aside(&dense(&bow), *p)).fold(0.0, f32::max)
    }

    #[test]
    fn uneven_drawing_on_a_staff_line() {
        let view = drawn(0, |_| {});
        // On the line, nobody saw where its ends go.
        let mut uneven = part(&view, 400.0..561.0);
        let n = uneven.len();
        for i in (0..20).chain(n - 20..n) {
            uneven[i].1 = uneven[20].1 + 1.0;
        }
        assert!(off(&view, &uneven) > 0.3 * SPACING);
        let smooth = smoothed(&view, &uneven, &[], &[]).expect("a better shape");
        assert!(off(&view, &smooth) < 0.1 * SPACING, "{}", off(&view, &smooth));
        // An even one stays.
        assert!(smoothed(&view, &part(&view, 400.0..561.0), &[], &[]).is_none());
    }

    #[test]
    fn clear_end_stays() {
        // Its right end is flatter than that of the bow beside it.
        let end = [(532.0, 270.0), (562.0, 270.0)];
        let view = drawn(0, |page| page.line(end[0], end[1], 3.0));
        let mut points = part(&view, 400.0..531.0);
        for i in 0..30 {
            points[i].1 = points[30].1 + 1.0;
        }
        assert!(smoothed(&view, &points, &[], &[]).is_some());
        points.extend(dense(&end.map(|p| view.geometry.from_page(p.0, p.1))));
        assert!(smoothed(&view, &points, &[], &[]).is_none());
    }

    #[test]
    fn pale_ends_go_on_along_the_bend() {
        let view = drawn(150, |_| {});
        let short = part(&view, 412.0..548.0);
        let long = lengthened(&view, &short, &[], &[], &[]).expect("both ends go on");
        let [a, b] = page_ends(&view, &long);
        assert!((a.0 - 400.0).abs() < 4.0 && (b.0 - 560.0).abs() < 4.0, "{a:?} {b:?}");
        assert!(off(&view, &long) < 0.2 * SPACING);
        // A whole one, and a head, a dot or a sign at both ends
        assert!(lengthened(&view, &part(&view, 400.0..561.0), &[], &[], &[]).is_none());
        let ends = page_ends(&view, &short).map(|p| view.geometry.from_page(p.0, p.1));
        let heads = ends.map(|p| (p.0, p.1, 1.0));
        let dots = ends.map(|p| (p.0, p.1, 3.0));
        let signs = ends.map(|p| [p.0 - 8.0, p.1 - 8.0, p.0 + 8.0, p.1 + 8.0]);
        assert!(lengthened(&view, &short, &heads, &[], &[]).is_none());
        assert!(lengthened(&view, &short, &[], &dots, &[]).is_none());
        assert!(lengthened(&view, &short, &[], &[], &signs).is_none());
    }

    #[test]
    fn drawing_beside_the_ink_comes_back_to_it() {
        let view = drawn(0, |_| {});
        let s = view.spacing;
        let drawn = |aside: f32| {
            let mut short = part(&view, 400.0..544.0);
            let end = short[short.len() - 1].0;
            for p in &mut short {
                p.1 += aside * s * (1.0 - (end - p.0) / (1.5 * s)).max(0.0);
            }
            lengthened(&view, &short, &[], &[], &[])
        };
        for aside in [-0.18, 0.18] {
            let long = drawn(aside).expect("it goes on");
            let [_, b] = page_ends(&view, &long);
            assert!((b.0 - 560.0).abs() < 4.0, "{b:?}");
            assert!(off(&view, &long) < 0.16 * SPACING, "{}", off(&view, &long));
        }
        // Too far away
        assert!(drawn(0.6).is_none());
    }

    #[test]
    fn end_on_a_dark_line_is_not_followed() {
        // Its flat end meets a line that is thicker there.
        let bow = [(400.0, 281.0), (440.0, 270.0), (520.0, 270.0), (560.0, 281.0)];
        let mut page = Drawing::staff();
        places(&bow, 300).windows(2).for_each(|w| page.line(w[0], w[1], 3.0));
        page.line((350.0, 281.0), (400.0, 281.0), 5.0);
        let view = &page.views()[0];
        let points: Vec<Point> = places(&bow, 161)
            .iter()
            .map(|p| view.geometry.from_page(p.0, p.1))
            .collect();
        let long = lengthened(view, &points, &[], &[], &[]);
        let start = long.map_or(points[0], |l| l[0]);
        assert!(points[0].0 - start.0 < 0.2 * SPACING, "{start:?}");
    }
}

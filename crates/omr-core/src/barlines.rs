//! Barlines and their kind, detected right after the staff lines and before the noteheads.
//!
//! A barline runs without a gap from the top line to the bottom line. So do some stems, but unlike
//! those a barline never carries a notehead.

use crate::breaths::commas;
use crate::components::Component;
use crate::heads::Template;
use crate::symbols::{CleanStaff, Span, spans};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarlineKind {
    Single,
    Double,
    /// Thin and thick.
    Final,
    RepeatStart,
    RepeatEnd,
    /// End and new start in one.
    RepeatBoth,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Barline {
    /// Index of the staff.
    pub staff: usize,
    /// Where the center of the barline crosses the middle line, on the page.
    pub x: f32,
    pub y: f32,
    pub kind: BarlineKind,
    /// Left and right edge in the straightened staff.
    pub(crate) u0: f32,
    pub(crate) u1: f32,
}

/// Barlines of all staves, from left to right within each staff. The line that opens a system does not count.
pub fn detect_barlines(staves: &[CleanStaff]) -> Vec<Barline> {
    staves
        .iter()
        .enumerate()
        .flat_map(|(i, s)| Finder::new(s, i).find())
        .collect()
}

/// Stroke through the whole staff at about `x` on the page, whatever is printed beside it: ties across a barline
/// enclose white fields that look like noteheads.
pub(crate) fn stroke_at(staff: &CleanStaff, index: usize, x: f32) -> Option<Barline> {
    let finder = Finder::new(staff, index);
    let found = finder.strokes().into_iter().map(|s| finder.classify(&[s]));
    let distance = |b: &Barline| (b.x - x).abs() / staff.staff.spacing_at(x);
    found
        .filter(|b| distance(b) < 0.6)
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
}

/// Measure of a point: the number of barlines to its left in the same staff.
pub fn measure_index(barlines: &[Barline], staff: usize, x: f32) -> usize {
    barlines.iter().filter(|b| b.staff == staff && b.x < x).count()
}

struct Finder<'a> {
    staff: &'a CleanStaff,
    index: usize,
    s: f32,
    head: Template,
    dot: Vec<Span>,
    around_dot: Vec<Span>,
    /// Breath marks, often right above a barline
    commas: Vec<Component>,
}

#[derive(Clone, Copy, Debug)]
struct Stroke {
    u0: f32,
    u1: f32,
    /// Only darker than its surroundings
    pale: bool,
}

impl<'a> Finder<'a> {
    fn new(staff: &'a CleanStaff, index: usize) -> Self {
        let s = staff.spacing;
        Self {
            staff,
            index,
            s,
            head: Template::normal(s * staff.head_size),
            dot: spans(s as i32, |x, y| x.hypot(y) <= 0.16 * s),
            around_dot: spans(s as i32, |x, y| (0.33 * s..0.42 * s).contains(&x.hypot(y))),
            commas: commas(staff),
        }
    }

    fn find(&self) -> Vec<Barline> {
        // Double and repeat barlines are printed close together.
        const MAX_DISTANCE: f32 = 0.75;
        let strokes = self.strokes();
        let mut groups: Vec<Vec<Stroke>> = Vec::new();
        for (i, stroke) in strokes.iter().enumerate() {
            // Each stroke is judged on its own: a stem can stand right next to a barline.
            if self.is_ragged(&strokes, i) || !self.is_heavy(&strokes, i) && self.carries_head(&strokes, i) {
                continue;
            }
            match groups.last_mut() {
                Some(g) if stroke.u0 - g[g.len() - 1].u1 <= MAX_DISTANCE * self.s => g.push(*stroke),
                _ => groups.push(vec![*stroke]),
            }
        }
        let start = self.staff.geometry.left_edge() + 1.0 * self.s;
        let mut bars: Vec<Barline> = groups
            .iter()
            .map(|g| self.classify(g))
            .filter(|b| b.u0 > start || b.kind == BarlineKind::RepeatStart)
            .collect();
        self.without_narrow_measures(&mut bars);
        bars
    }

    /// No note fits between two barlines this close. One of them is a stem as long as the staff is high.
    fn without_narrow_measures(&self, bars: &mut Vec<Barline>) {
        const MIN_MEASURE: f32 = 2.0;
        let row = |step: i32| self.staff.step_y(step) as i32;
        let ink = |from: f32, to: f32| {
            let columns = from.max(0.0) as i32..to.max(0.0) as i32;
            self.staff.cover.total(columns, row(4)..row(-4))
        };
        let mut i = 1;
        while i < bars.len() {
            let (a, b) = (&bars[i - 1], &bars[i]);
            let single = a.kind == BarlineKind::Single && b.kind == BarlineKind::Single;
            if single && b.u0 - a.u1 < MIN_MEASURE * self.s {
                // The head is on the far side of its stem.
                let (gap, width) = (0.15 * self.s, 1.2 * self.s);
                let before = ink(a.u0 - gap - width, a.u0 - gap);
                let after = ink(b.u1 + gap, b.u1 + gap + width);
                bars.remove(if after > before { i } else { i - 1 });
            } else {
                i += 1;
            }
        }
    }

    /// Adjacent columns that are dark over the full height of the staff. Pale ones, as in small photos, count as well if
    /// there is nothing darker close by.
    fn strokes(&self) -> Vec<Stroke> {
        const DARK: f32 = 0.45;
        const MIN_DISTANCE: f32 = 0.6;
        let cover = &self.staff.cover;
        let side = (0.3 * self.s) as usize;
        let mut strokes = self.full_columns(|x, y| cover.at(x, y) >= DARK);
        for pale in self.full_columns(|x, y| !cover.known(y) || cover.stroke(x, y, DARK, side)) {
            // The blurred edges say nothing about the width.
            let x = (pale.u0 + pale.u1) / 2.0;
            let far = |s: &Stroke| (s.u0 - x).max(x - s.u1) > MIN_DISTANCE * self.s;
            if strokes.iter().all(far) {
                strokes.push(Stroke {
                    u0: x - 0.5,
                    u1: x + 0.5,
                    pale: true,
                });
            }
        }
        strokes.sort_by(|a, b| a.u0.total_cmp(&b.u0));
        strokes
    }

    fn full_columns(&self, dark: impl Fn(usize, usize) -> bool) -> Vec<Stroke> {
        const MIN_SHARE: f32 = 0.93;
        const MAX_GAP: f32 = 0.3;
        let (top, bottom) = (self.staff.step_y(4) as usize, self.staff.step_y(-4) as usize);
        let width = self.staff.cover.width();
        let full = |x: usize| {
            let (mut filled, mut gap, mut longest) = (0, 0, 0);
            for y in top..=bottom {
                // Slightly slanted strokes: neighboring columns count too.
                if (x - 1..=x + 1).any(|x| dark(x, y)) {
                    filled += 1;
                    gap = 0;
                } else {
                    gap += 1;
                    longest = longest.max(gap);
                }
            }
            filled as f32 >= MIN_SHARE * (bottom + 1 - top) as f32 && longest as f32 <= MAX_GAP * self.s
        };
        let mut out = Vec::new();
        let mut x = 1;
        while x + 1 < width {
            if !full(x) {
                x += 1;
                continue;
            }
            let from = x;
            while x + 1 < width && full(x) {
                x += 1;
            }
            // The neighboring columns widen each stroke by one pixel per side.
            let (u0, u1) = (from as f32 + 1.0, x as f32 - 1.0);
            out.push(if u1 > u0 {
                Stroke { u0, u1, pale: false }
            } else {
                Stroke {
                    u0: (u0 + u1) / 2.0 - 0.5,
                    u1: (u0 + u1) / 2.0 + 0.5,
                    pale: false,
                }
            });
        }
        out
    }

    /// Digits and clefs can cover the full height too, but their edges are not straight.
    fn is_ragged(&self, strokes: &[Stroke], i: usize) -> bool {
        const MAX_SHARE: f32 = 0.3;
        let Stroke { u0, u1, .. } = strokes[i];
        let free_left = i == 0 || u0 - strokes[i - 1].u1 > 0.4 * self.s;
        let free_right = i + 1 == strokes.len() || strokes[i + 1].u0 - u1 > 0.4 * self.s;
        // In photos barlines can lean a little. Then the columns next to them have to lean as well.
        const LEANS: [f32; 5] = [0.0, -0.15, 0.15, -0.3, 0.3];
        let height = (4.0 * self.s) as i32;
        let column = |x: f32, lean: f32| {
            let column: Vec<Span> = (0..height)
                .map(|dy| {
                    let x0 = (lean * self.s * (dy as f32 / height as f32 - 0.5)).round() as i32;
                    Span { dy, x0, x1: x0 + 1 }
                })
                .collect();
            self.staff.cover.mean(x, self.staff.step_y(4), &column)
        };
        let center = (u0 + u1) / 2.0;
        let lean = LEANS.into_iter().fold((0.0, column(center, 0.0)), |best, lean| {
            let dark = column(center, lean);
            if dark > best.1 + 0.02 { (lean, dark) } else { best }
        });
        let share = |x: f32| column(x, lean.0);
        (free_left && share(u0 - 0.2 * self.s) > MAX_SHARE) || (free_right && share(u1 + 0.2 * self.s) > MAX_SHARE)
    }

    /// Is there a notehead anywhere along the stroke, including above or below the staff?
    fn carries_head(&self, strokes: &[Stroke], i: usize) -> bool {
        let stroke = &strokes[i];
        const MIN_INK: f32 = 0.3;
        // Stems are much more frequent than pale barlines.
        let min_inside = if stroke.pale { 0.7 } else { 0.85 };
        let Stroke { u0, u1, .. } = *stroke;
        let reach = 0.55 * self.s;
        let (cover, solid) = (&self.staff.cover, &self.staff.cover_solid);
        let side = (0.3 * self.s) as usize;
        let dark = |x: usize, y: usize| x < cover.width() && cover.stroke(x, y, 0.45, side);
        let run = |from: f32, dir: i32| {
            let (mut y, mut last) = (from as i32, from as i32);
            // Follows slanted strokes.
            let mut column = (((u0 + u1) / 2.0) as usize).max(2);
            while (y - last).abs() as f32 <= 0.3 * self.s && y >= 0 && (y as usize) < cover.height() {
                let around = [column, column - 1, column + 1, column - 2, column + 2];
                if let Some(x) = around.into_iter().find(|&x| dark(x, y as usize)) {
                    (column, last) = (x.max(2), y);
                }
                y += dir;
            }
            last as f32
        };
        let (line_top, line_bottom) = (self.staff.step_y(4), self.staff.step_y(-4));
        let (top, bottom) = (run(line_top, -1), run(line_bottom, 1));
        let near = 0.2 * self.s;
        let above = |c: &Component| u1 > c.left - near && u0 < c.right + near && c.top <= line_top && top < c.bottom;
        let breath = self.commas.iter().any(above);
        let top = if breath { line_top } else { top };
        // Strokes leaving the view connect two staves. Whatever is printed next to them there does not count.
        let margin = 0.7 * self.s;
        let connects_up = top < margin;
        let connects_down = bottom > cover.height() as f32 - margin;
        // Barlines end at the staff or connect it with the next one.
        let overhang = 0.6 * self.s;
        if (!connects_up && top < line_top - overhang) || (!connects_down && bottom > line_bottom + overhang) {
            return true;
        }
        // There is no room for a head between the strokes of a repeat barline.
        let narrow = 0.9 * self.s;
        let room = |other: Option<&Stroke>| {
            other.is_none_or(|o| (o.u0 - u1).max(u0 - o.u1) > narrow || !self.is_thick(o) && !self.is_thick(stroke))
        };
        let room_left = room(i.checked_sub(1).map(|i| &strokes[i]));
        let room_right = room(strokes.get(i + 1));
        let from = if connects_up || breath { line_top } else { top } - if breath { 0.0 } else { margin };
        let to = if connects_down { line_bottom } else { bottom } + margin;
        (-16..=16).any(|step| {
            let y = self.staff.step_y(step);
            (from..=to).contains(&y)
                && [
                    (u0 - reach, &self.head.left, room_left),
                    (u1 + reach, &self.head.right, room_right),
                ]
                .into_iter()
                .filter(|side| side.2)
                .any(|(x, far, _)| {
                    (0..12).any(|d| {
                        let x = x + (d % 4 - 1) as f32 * 0.08 * self.s * if x < u0 { 1.0 } else { -1.0 };
                        let y = y + (d / 4 - 1) as f32 * 0.12 * self.s;
                        let inside = solid.mean(x, y, &self.head.inside);
                        // White fields enclosed by barline, stem and lines are filled like the hole of a head.
                        if cover.mean(x, y, &self.head.inside) < MIN_INK {
                            return false;
                        }
                        // An accidental may touch the far side; then the head itself has to be clear.
                        inside >= 0.93 || (inside >= min_inside && solid.mean(x, y, far) < 0.3)
                    })
                })
        })
    }

    /// No stem is as thick as the heavy line of a final or repeat barline, or as close to one as its thin line.
    fn is_heavy(&self, strokes: &[Stroke], i: usize) -> bool {
        const MAX_GAP: f32 = 0.7;
        let heavy = |k: usize| self.is_thick(&strokes[k]) && !self.is_ragged(strokes, k);
        let close = |a: usize, b: usize| strokes[b].u0 - strokes[a].u1 <= MAX_GAP * self.s;
        heavy(i) || i > 0 && close(i - 1, i) && heavy(i - 1) || i + 1 < strokes.len() && close(i, i + 1) && heavy(i + 1)
    }

    fn is_thick(&self, stroke: &Stroke) -> bool {
        const THICK: f32 = 0.3;
        stroke.u1 - stroke.u0 >= (THICK * self.s).max(1.8 * self.staff.line_widths[1])
    }

    fn classify(&self, group: &[Stroke]) -> Barline {
        let (u0, u1) = (group[0].u0, group[group.len() - 1].u1);
        let (left, right) = (self.has_dots(u0, -1.0), self.has_dots(u1, 1.0));
        let heavy = group.iter().any(|s| self.is_thick(s));
        let kind = match (left, right) {
            (true, true) => BarlineKind::RepeatBoth,
            (true, false) => BarlineKind::RepeatEnd,
            (false, true) => BarlineKind::RepeatStart,
            _ if heavy => BarlineKind::Final,
            _ if group.len() > 1 => BarlineKind::Double,
            _ => BarlineKind::Single,
        };
        let (x, y) = self.staff.geometry.to_page((u0 + u1) / 2.0, self.staff.step_y(0));
        Barline {
            staff: self.index,
            x,
            y,
            kind,
            u0,
            u1,
        }
    }

    /// Repeat dots in the two middle spaces.
    fn has_dots(&self, edge: f32, side: f32) -> bool {
        let steps = (0.25 * self.s) as i32..=(1.1 * self.s) as i32;
        let dot = |x: f32, step: i32| {
            (-2..=2).any(|dy| {
                let y = self.staff.step_y(step) + dy as f32;
                self.staff.cover.mean(x, y, &self.dot) >= 0.72 && self.staff.cover.mean(x, y, &self.around_dot) <= 0.3
            })
        };
        steps.into_iter().any(|d| {
            let x = edge + side * d as f32;
            // A thin line next to the thick one goes on in the other spaces.
            let line = |step: i32| self.staff.cover.mean(x, self.staff.step_y(step), &self.dot) > 0.4;
            (-1..=1).any(|shift| dot(x, 1) && dot(x + shift as f32, -1)) && !(line(3) && line(-3))
        })
    }
}

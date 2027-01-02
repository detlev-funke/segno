//! Barlines and their kind, detected right after the staff lines and before the noteheads.
//!
//! A barline runs without a gap from the top line to the bottom line. So do some stems, but unlike
//! those a barline never carries a notehead.

use crate::breaths::commas;
use crate::components::Component;
use crate::heads::Template;
use crate::symbols::{CleanStaff, Span, of_same_size, spans};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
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
    let finders: Vec<Finder> = staves.iter().enumerate().map(|(i, s)| Finder::new(s, i)).collect();
    let mut bars: Vec<Barline> = finders.iter().flat_map(Finder::find).collect();
    let widths: Vec<f32> = bars.iter().map(|b| finders[b.staff].line_width(b)).collect();
    // The lines of small staves are thicker compared with their spacing.
    for group in of_same_size(staves) {
        let (own, widths): (Vec<&mut Barline>, Vec<f32>) = bars
            .iter_mut()
            .zip(&widths)
            .filter(|(b, _)| group.contains(&b.staff))
            .unzip();
        thick_singles(own, &widths);
    }
    bars
}

/// The thick line of a final barline without its thin one is much thicker than the single barlines of these staves. Otherwise,
/// it is a single one with a little more ink. `widths` in staff spacings
fn thick_singles(bars: Vec<&mut Barline>, widths: &[f32]) {
    const MIN_RATIO: f32 = 1.5;
    const MIN_SINGLES: usize = 4;
    /// Together with the thin line, it is wider.
    const ALONE: f32 = 0.55;
    let all = bars.iter().zip(widths);
    let mut singles: Vec<f32> = all
        .filter(|(b, _)| b.kind == BarlineKind::Single)
        .map(|(_, &w)| w)
        .collect();
    if singles.len() < MIN_SINGLES {
        return;
    }
    singles.sort_unstable_by(f32::total_cmp);
    let usual = singles[singles.len() / 2];
    for (b, &w) in bars.into_iter().zip(widths) {
        if b.kind == BarlineKind::Final && w > 0.0 && w < ALONE.min(MIN_RATIO * usual) {
            b.kind = BarlineKind::Single;
        }
    }
}

/// Distance of a stroke from where the other staves have a barline, in staff spacings
const NEAR: f32 = 0.6;

/// Stroke through the whole staff at about `x` on the page, whatever is printed beside it: ties across a barline
/// enclose white fields that look like noteheads.
///
/// `sure`: all the other staves of the system have a barline there. Then a stroke that is missing in one of the spaces is
/// enough.
pub(crate) fn stroke_at(staff: &CleanStaff, index: usize, x: f32, sure: bool) -> Option<Barline> {
    let finder = Finder::new(staff, index);
    let mut strokes = finder.strokes();
    if sure && !strokes.iter().any(|s| finder.is_near(s, x)) {
        strokes = finder.torn_strokes();
    }
    let found = strokes.into_iter().map(|s| finder.classify(&[s]));
    let distance = |b: &Barline| (b.x - x).abs() / staff.staff.spacing_at(x);
    found
        .filter(|b| distance(b) < NEAR)
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
}

/// Line through the staff at about `x` on the page that can be as pale as the paper
pub(crate) struct PaleLine {
    pub bar: Barline,
    /// How much darker it is than the paper beside it, on average
    pub contrast: f32,
    /// It does so in all four spaces.
    pub whole: bool,
    /// And no notehead hangs on it, or it ends the staff.
    pub clear: bool,
}

pub(crate) fn pale_line_at(staff: &CleanStaff, index: usize, x: f32) -> PaleLine {
    const LEANS: [f32; 5] = [0.0, -0.15, 0.15, -0.3, 0.3];
    /// Share of the average that the two palest spaces need
    const MIN_SPACE: (f32, f32) = (0.1, 0.35);
    const END: f32 = 0.5;
    /// A line beside the expected place has to be darker.
    const FAR: f32 = 0.5;
    let finder = Finder::new(staff, index);
    let s = finder.s;
    let u = staff.geometry.from_page(x, staff.staff.center_y(x)).0;
    let reach = (NEAR * s) as i32;
    let places = (-reach..=reach).flat_map(|d| LEANS.map(|lean| (d as f32, lean)));
    let weight = |d: f32| 1.0 - FAR * d.abs() / reach as f32;
    let value = |spaces: &[f32; 4]| {
        let mut sorted = *spaces;
        sorted.sort_unstable_by(f32::total_cmp);
        2.0 * (sorted[0] + sorted[1]) + sorted[2] + sorted[3]
    };
    let all = places.map(|(d, lean)| (d, finder.contrast(u + d, lean)));
    let all = all.filter(|a| value(&a.1) > 0.0);
    let best = all.max_by(|a, b| (weight(a.0) * value(&a.1)).total_cmp(&(weight(b.0) * value(&b.1))));
    let (d, spaces) = best.unwrap_or((0.0, [0.0; 4]));
    let stroke = Stroke {
        u0: u + d - 0.5,
        u1: u + d + 0.5,
        pale: true,
    };
    let contrast = spaces.iter().sum::<f32>() / 4.0;
    let mut sorted = spaces;
    sorted.sort_unstable_by(f32::total_cmp);
    let whole = contrast > 0.0 && sorted[0] >= MIN_SPACE.0 * contrast && sorted[1] >= MIN_SPACE.1 * contrast;
    let (x, y) = staff.geometry.to_page(u + d, staff.step_y(0));
    let ends = staff.staff.x1 - x < END * staff.staff.spacing_at(x);
    PaleLine {
        bar: Barline {
            staff: index,
            x,
            y,
            kind: BarlineKind::Single,
            u0: stroke.u0,
            u1: stroke.u1,
        },
        contrast,
        whole,
        clear: whole && (ends || !finder.carries_head(&[stroke], 0)),
    }
}

/// How clearly the two dots of a repeat stand out to the left and to the right of a barline, whatever its lines look like
pub(crate) fn dots_beside(staff: &CleanStaff, bar: &Barline) -> [f32; 2] {
    let finder = Finder::new(staff, bar.staff);
    [finder.dots(bar.u0, -1.0), finder.dots(bar.u1, 1.0)]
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
    /// The kind of the barlines has to be judged by blurred lines.
    small: bool,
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
            small: staff.is_small(),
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
        let start = self.left_end();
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

    fn is_near(&self, stroke: &Stroke, x: f32) -> bool {
        let middle = ((stroke.u0 + stroke.u1) / 2.0, self.staff.step_y(0));
        let own = self.staff.geometry.to_page(middle.0, middle.1).0;
        (own - x).abs() < NEAR * self.staff.staff.spacing_at(x)
    }

    /// Thin strokes with a gap of up to one space of the staff.
    fn torn_strokes(&self) -> Vec<Stroke> {
        const DARK: f32 = 0.45;
        const MIN_SHARE: f32 = 0.7;
        const MAX_GAP: f32 = 1.1;
        const MAX_WIDTH: f32 = 0.4;
        let mut strokes = self.columns_with(MIN_SHARE, MAX_GAP, |x, y| self.staff.cover.at(x, y) >= DARK);
        strokes.retain(|s| s.u1 - s.u0 <= MAX_WIDTH * self.s);
        strokes
    }

    fn full_columns(&self, dark: impl Fn(usize, usize) -> bool) -> Vec<Stroke> {
        const MIN_SHARE: f32 = 0.93;
        const MAX_GAP: f32 = 0.3;
        self.columns_with(MIN_SHARE, MAX_GAP, dark)
    }

    /// `max_gap`: in staff spacings
    fn columns_with(&self, min_share: f32, max_gap: f32, dark: impl Fn(usize, usize) -> bool) -> Vec<Stroke> {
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
            filled as f32 >= min_share * (bottom + 1 - top) as f32 && longest as f32 <= max_gap * self.s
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

    /// Does a beam in the first or last space of the staff begin or end at the stroke?
    fn carries_beam(&self, stroke: &Stroke) -> bool {
        const LENGTH: f32 = 1.2;
        const MIN_SHARE: f32 = 0.9;
        const SHORT: f32 = 0.4;
        let s = self.s;
        let area = |half_height: f32, length: f32| -> Vec<Span> {
            let half = (half_height * s) as i32;
            let row = |dy| Span {
                dy,
                x0: 0,
                x1: (length * s) as i32,
            };
            (-half..=half).map(row).collect()
        };
        // Half the thickness of a beam, and as long as the space next to a head
        let band = area(0.17, LENGTH);
        let thin = area(0.07, SHORT);
        let cover = &self.staff.cover;
        let left = |y: f32| cover.mean(stroke.u0 - (0.15 + LENGTH) * s, y, &band);
        let right = |y: f32| cover.mean(stroke.u1 + 0.15 * s, y, &band);
        // A tie or slur that crosses the stroke goes on at the other side, but not at the same height.
        let goes_on = |x: f32, y: f32| (-5..=5).any(|k| cover.mean(x, y + 0.1 * s * k as f32, &thin) > 0.6);
        [(4, 1.0), (-4, -1.0)].into_iter().any(|(line, inwards)| {
            (0..=8).any(|k| {
                let y = self.staff.step_y(line) + inwards * 0.1 * s * k as f32;
                let (a, b) = (left(y), right(y));
                let other = if a > b {
                    stroke.u1 + 0.15 * s
                } else {
                    stroke.u0 - (0.15 + SHORT) * s
                };
                a.max(b) >= MIN_SHARE && a.min(b) < 0.5 && !goes_on(other, y)
            })
        })
    }

    /// Is there a notehead anywhere along the stroke, including above or below the staff?
    fn carries_head(&self, strokes: &[Stroke], i: usize) -> bool {
        let stroke = &strokes[i];
        const MIN_INK: f32 = 0.3;
        /// The same for a head with a thin rim whose round shape is clear
        const MIN_THIN: f32 = 0.2;
        const MAX_CORNERS: f32 = 0.25;
        const MIN_TOUCHING: f32 = 0.1;
        // Stems are much more frequent than pale barlines.
        let min_inside = if stroke.pale || self.carries_beam(stroke) {
            0.7
        } else {
            0.85
        };
        let Stroke { u0, u1, .. } = *stroke;
        let reach = 0.55 * self.s;
        let (cover, solid) = (&self.staff.cover, &self.staff.cover_solid);
        let side = (0.3 * self.s) as usize;
        let dark = |x: usize, y: usize| x < cover.width() && cover.stroke(x, y, 0.45, side);
        // A slur that passes by goes on at both sides.
        let crossed = |x: usize, y: i32| {
            let (away, near) = ((0.5 * self.s) as i32, (0.25 * self.s) as i32);
            [-away, away].into_iter().all(|dx| {
                let x = x as i32 + dx;
                let inside = |y: i32| x >= 0 && y >= 0 && (x as usize) < cover.width() && (y as usize) < cover.height();
                (y - near..=y + near).any(|y| inside(y) && cover.at(x as usize, y as usize) >= 0.45)
            })
        };
        let run = |from: f32, dir: i32| {
            let (mut y, mut last) = (from as i32, from as i32);
            // Follows slanted strokes.
            let mut column = (((u0 + u1) / 2.0) as usize).max(2);
            while (y - last).abs() as f32 <= 0.3 * self.s && y >= 0 && (y as usize) < cover.height() {
                let around = [column, column - 1, column + 1, column - 2, column + 2];
                if let Some(x) = around.into_iter().find(|&x| dark(x, y as usize)) {
                    if (y - last).abs() as f32 > 0.15 * self.s && crossed(x, y) {
                        break;
                    }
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
        // There is no room for a head between the strokes of a repeat barline, nor between two thin ones at the end.
        let narrow = 0.9 * self.s;
        let room = |other: Option<&Stroke>| {
            other.is_none_or(|o| {
                (o.u0 - u1).max(u0 - o.u1) > narrow || {
                    !self.is_thick(o) && !self.is_thick(stroke) && !(self.small && self.at_end(stroke.u0.min(o.u0)))
                }
            })
        };
        let room_left = room(i.checked_sub(1).map(|i| &strokes[i]));
        let room_right = room(strokes.get(i + 1));
        // A head begins at its stem, but an accidental is a bit further away.
        let strip: Vec<Span> = (-(0.35 * self.s) as i32..=(0.35 * self.s) as i32)
            .map(|dy| Span {
                dy,
                x0: 0,
                x1: (0.2 * self.s) as i32,
            })
            .collect();
        let touched = |left: bool, y: f32| {
            let x = if left { u0 - 0.3 * self.s } else { u1 + 0.1 * self.s };
            cover.mean(x, y, &strip) >= MIN_TOUCHING
        };
        let from = if connects_up || breath { line_top } else { top } - if breath { 0.0 } else { margin };
        let to = if connects_down { line_bottom } else { bottom } + margin;
        (-16..=16).any(|step| {
            let y = self.staff.step_y(step);
            (from..=to).contains(&y)
                && [
                    (u0 - reach, &self.head.left, &self.head.left_corners, room_left),
                    (u1 + reach, &self.head.right, &self.head.right_corners, room_right),
                ]
                .into_iter()
                .filter(|side| side.3)
                .any(|(x, far, corners, _)| {
                    (0..12).any(|d| {
                        let x = x + (d % 4 - 1) as f32 * 0.08 * self.s * if x < u0 { 1.0 } else { -1.0 };
                        let y = y + (d / 4 - 1) as f32 * 0.12 * self.s;
                        let inside = solid.mean(x, y, &self.head.inside);
                        let ink = cover.mean(x, y, &self.head.inside);
                        // White fields enclosed by barline, stem and lines are filled like the hole of a head, but up to
                        // their corners.
                        let round = || {
                            ink >= MIN_THIN
                                && inside >= 0.93
                                && solid.mean(x, y, far) < 0.1
                                && solid.mean(x, y, corners) < MAX_CORNERS
                        };
                        if ink < MIN_INK && !round() || !touched(x < u0, y) {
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

    /// Darkest place of a row next to `x`, and how wide it is there.
    fn row_width(&self, x: f32, y: usize, reach: i32, min: f32) -> Option<(i32, i32)> {
        let cover = &self.staff.cover;
        let at = |x: i32| {
            let inside = x >= 0 && (x as usize) < cover.width();
            if inside { cover.at(x as usize, y) } else { 0.0 }
        };
        let near = x as i32 - reach..=x as i32 + reach;
        let peak = near.max_by(|&a, &b| at(a).total_cmp(&at(b)))?;
        let limit = 0.5 * at(peak);
        let left = (1..20).take_while(|d| at(peak - d) >= limit).count() as i32;
        let right = (1..20).take_while(|d| at(peak + d) >= limit).count() as i32;
        (at(peak) >= min).then_some((peak - left, peak + right + 1))
    }

    /// Which of these lines are thick compared with the others? In blurred prints, thin ones are wide as well.
    fn thick_ones(&self, group: &[Stroke]) -> Vec<bool> {
        const THICK: f32 = 0.4;
        const MIN_SHARE: f32 = 0.67;
        let width = |s: &Stroke| s.u1 - s.u0;
        let min = group
            .iter()
            .map(|s| MIN_SHARE * width(s))
            .fold(THICK * self.s, f32::max);
        group.iter().map(|s| width(s) >= min).collect()
    }

    /// Does a repeat end or start here even without its dots? A final barline has one thick line, which is the last one.
    fn repeats(&self, group: &[Stroke]) -> (bool, bool) {
        // There it is a bracket.
        if group[0].u0 <= self.left_end() {
            return (false, false);
        }
        let thick = self.thick_ones(group);
        let two = thick.iter().filter(|t| **t).count() > 1;
        let starts = two || thick.contains(&true) && !thick[thick.len() - 1];
        (two || starts && !thick[0], starts)
    }

    /// Lines up to here belong to the beginning of the system.
    fn left_end(&self) -> f32 {
        self.staff.geometry.left_edge() + 1.0 * self.s
    }

    /// Average width of a barline, in staff spacings
    fn line_width(&self, bar: &Barline) -> f32 {
        let x = (bar.u0 + bar.u1) / 2.0;
        let rows = self.space_rows();
        let widths = rows
            .iter()
            .filter_map(|&y| self.row_width(x, y, (0.25 * self.s) as i32, 0.3));
        let widths: Vec<f32> = widths.map(|(a, b)| (b - a) as f32).collect();
        widths.iter().sum::<f32>() / widths.len().max(1) as f32 / self.s
    }

    /// Rows of the four spaces, without the edges of the lines.
    fn space_rows(&self) -> Vec<usize> {
        let around = |step: i32| {
            let y = self.staff.step_y(step) as usize;
            y - (0.2 * self.s) as usize..=y + (0.2 * self.s) as usize
        };
        [3, 1, -1, -3].into_iter().flat_map(around).collect()
    }

    /// Like [`Self::is_thick`], for small photos: slanted lines have only a few columns that are dark all the way.
    fn is_wide(&self, stroke: &Stroke) -> bool {
        const WIDE: f32 = 0.33;
        let x = (stroke.u0 + stroke.u1) / 2.0;
        let rows = self.space_rows();
        let mut widths: Vec<i32> = rows
            .iter()
            .filter_map(|&y| self.row_width(x, y, (0.25 * self.s) as i32, 0.45))
            .map(|(a, b)| b - a)
            .collect();
        widths.sort_unstable();
        widths.len() > rows.len() / 2 && widths[widths.len() / 2] as f32 >= WIDE * self.s
    }

    /// Is this so close to the end of the staff that no note can follow?
    fn at_end(&self, u: f32) -> bool {
        const REACH: f32 = 2.0;
        self.staff.geometry.from_page(self.staff.staff.x1, 0.0).0 - u < REACH * self.s
    }

    /// Outer edge of a second line beside the stroke that is too pale or broken to be found by itself.
    fn faint_line(&self, stroke: &Stroke, side: f32) -> Option<f32> {
        // Stems of the last notes are further away.
        const DISTANCES: (f32, f32) = (0.4, 0.7);
        /// Behind the last barline, there are no stems.
        const AT_END: f32 = 0.9;
        const MIN_ROWS: f32 = 0.75;
        const MIN_INK: f32 = 0.2;
        const LEANS: [f32; 5] = [0.0, -0.15, 0.15, -0.3, 0.3];
        let cover = &self.staff.cover;
        let edge = if side < 0.0 { stroke.u0 } else { stroke.u1 };
        let rows = self.space_rows();
        let middle = self.staff.step_y(0);
        let share = |d: i32, lean: f32| {
            let is_line = |y: usize| {
                let x = edge + side * d as f32 + lean * (y as f32 - middle) / 4.0;
                let gap = (0.2 * self.s) as usize;
                let x = x as usize;
                (x.saturating_sub(1)..=x + 1).any(|x| {
                    x >= gap && x + gap < cover.width() && {
                        let c = cover.at(x, y);
                        c >= MIN_INK && c - cover.at(x - gap, y).max(cover.at(x + gap, y)) >= 0.5 * c
                    }
                })
            };
            rows.iter().filter(|&&y| is_line(y)).count() as f32 / rows.len() as f32
        };
        let last = side > 0.0 && self.at_end(edge);
        let most = if last { AT_END } else { DISTANCES.1 };
        let distances = (DISTANCES.0 * self.s) as i32..=(most * self.s) as i32;
        let best = distances
            .flat_map(|d| LEANS.map(|lean| (share(d, lean), d)))
            .max_by(|a, b| a.0.total_cmp(&b.0))?;
        (best.0 >= MIN_ROWS).then_some(edge + side * best.1 as f32)
    }

    fn classify(&self, group: &[Stroke]) -> Barline {
        const MAX_AROUND: f32 = 0.3;
        /// The two flags of a sixteenth lie like dots, but go on to both sides.
        const MAX_AT_SINGLE: f32 = 0.12;
        let (mut u0, mut u1) = (group[0].u0, group[group.len() - 1].u1);
        let mut heavy = group.iter().any(|s| self.is_thick(s)) || self.thick_ones(group) == [false, true];
        let mut double = group.len() > 1;
        if self.small {
            heavy = group.iter().any(|s| self.is_wide(s));
            if !double {
                let partner = [-1.0, 1.0].map(|side| self.faint_line(&group[0], side));
                double = partner.iter().any(|p| p.is_some());
                u0 = partner[0].unwrap_or(u0);
                u1 = partner[1].unwrap_or(u1);
            }
        }
        // A single line never has dots.
        let dots = |edge: f32, side: f32, max_around: f32| {
            let sure = !self.small || heavy || double;
            sure && self.has_dots(edge, side, max_around) || heavy && self.has_pale_dots(edge, side)
        };
        // The stem and bowl of a flat after it look like dots as well.
        let start = self.staff.written || heavy || double;
        let max_around = if start { MAX_AROUND } else { MAX_AT_SINGLE };
        let (ends, starts) = self.repeats(group);
        let left = ends || dots(u0, -1.0, max_around);
        let right = starts || start && dots(u1, 1.0, max_around);
        // By hand, single lines are as thick as anything else.
        heavy &= double || !self.staff.written;
        let kind = match (left, right) {
            (true, true) => BarlineKind::RepeatBoth,
            (true, false) => BarlineKind::RepeatEnd,
            (false, true) => BarlineKind::RepeatStart,
            _ if heavy => BarlineKind::Final,
            _ if double => BarlineKind::Double,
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

    /// How much darker a vertical line is than what is on both sides of it, in each of the four spaces
    fn contrast(&self, u: f32, lean: f32) -> [f32; 4] {
        /// From the line to the paper beside it, and the height of the rows in each space
        const SIDE: f32 = 0.25;
        const HALF: f32 = 0.25;
        let cover = &self.staff.cover;
        let (middle, side) = (self.staff.step_y(0), (SIDE * self.s) as i32);
        let mean = |x: i32, y: usize| {
            let at = |x: i32| {
                let inside = x >= 0 && (x as usize) < cover.width();
                if inside { cover.at(x as usize, y) } else { 0.0 }
            };
            (x - 1..=x + 1).map(at).sum::<f32>() / 3.0
        };
        [3, 1, -1, -3].map(|step| {
            let (y, half) = (self.staff.step_y(step) as usize, (HALF * self.s) as usize);
            let rows = y - half..=y + half;
            let n = rows.clone().count() as f32;
            let mut sums = [0.0; 3];
            for y in rows {
                let x = (u + lean * (y as f32 - middle) / 4.0) as i32;
                let values = [x - side, x, x + side].map(|x| mean(x, y));
                sums.iter_mut().zip(values).for_each(|(s, v)| *s += v / n);
            }
            sums[1] - sums[0].max(sums[2])
        })
    }

    /// See [`dots_beside`].
    fn dots(&self, edge: f32, side: f32) -> f32 {
        const REACH: (f32, f32) = (0.25, 1.2);
        let cover = &self.staff.cover;
        let at = |d: i32| {
            let x = edge + side * d as f32;
            let most = |step: i32, area: &[Span]| {
                let y = self.staff.step_y(step);
                (-2..=2)
                    .map(|dy| cover.mean(x, y + dy as f32, area))
                    .fold(0.0, f32::max)
            };
            let dots = most(1, &self.dot).min(most(-1, &self.dot));
            let around = most(1, &self.around_dot).max(most(-1, &self.around_dot));
            dots - around.max(most(3, &self.dot)).max(most(-3, &self.dot))
        };
        let places = (REACH.0 * self.s) as i32..=(REACH.1 * self.s) as i32;
        places.map(at).fold(0.0, f32::max)
    }

    /// Repeat dots in the two middle spaces. `max_around`: ink around each of them
    fn has_dots(&self, edge: f32, side: f32, max_around: f32) -> bool {
        // In small photos the dots are blurred.
        self.has_dots_with(edge, side, if self.small { 0.4 } else { 0.72 }, max_around)
    }

    /// Dots of blurred or faded prints, on white paper beside a thick line. Nothing else stands there like this.
    fn has_pale_dots(&self, edge: f32, side: f32) -> bool {
        self.has_dots_with(edge, side, 0.5, 0.12)
    }

    fn has_dots_with(&self, edge: f32, side: f32, min_dot: f32, max_around: f32) -> bool {
        // There the second line is always known, so that the dots are close.
        let reach = if self.small { 0.6 } else { 1.1 };
        let steps = (0.25 * self.s) as i32..=(reach * self.s) as i32;
        let dot = |x: f32, step: i32| {
            (-2..=2).any(|dy| {
                let y = self.staff.step_y(step) + dy as f32;
                self.staff.cover.mean(x, y, &self.dot) >= min_dot
                    && self.staff.cover.mean(x, y, &self.around_dot) <= max_around
            })
        };
        steps.into_iter().any(|d| {
            let x = edge + side * d as f32;
            // A thin line next to the thick one goes on in the other spaces.
            // In small photos it can be pale, but not much paler than what looks like dots.
            let ink = |step: i32| self.staff.cover.mean(x, self.staff.step_y(step), &self.dot);
            let max = if self.small {
                0.4f32.min(0.5 * ink(1).min(ink(-1)))
            } else {
                0.4
            };
            let line = |step: i32| ink(step) > max;
            // Two dots are about equally dark, unlike parts of flags and heads.
            let alike = !self.small || ink(1).min(ink(-1)) >= 0.7 * ink(1).max(ink(-1));
            // The digits of a time signature have ink in only one of these spaces.
            let goes_on = if self.small {
                line(3) && line(-3)
            } else {
                line(3) || line(-3)
            };
            alike && !goes_on && (-1..=1).any(|shift| dot(x, 1) && dot(x + shift as f32, -1))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accidentals::AccidentalKind;
    use crate::drawing::Drawing;

    #[test]
    fn thick_lines_are_compared_with_the_others() {
        let kind = |width: f32, usual: f32| {
            let bar = |kind: BarlineKind| Barline {
                staff: 0,
                x: 0.0,
                y: 0.0,
                kind,
                u0: 0.0,
                u1: 0.0,
            };
            let mut bars = [[bar(BarlineKind::Single); 4].as_slice(), &[bar(BarlineKind::Final)]].concat();
            thick_singles(bars.iter_mut().collect(), &[usual, usual, usual, usual, width]);
            bars[4].kind
        };
        assert_eq!(kind(0.3, 0.22), BarlineKind::Single);
        assert_eq!(kind(0.3, 0.15), BarlineKind::Final);
        // With its thin line, or as thick as it should be
        assert_eq!(kind(0.6, 0.45), BarlineKind::Final);
    }

    /// Stems exactly as long as the staff is high, with heads that are too small for the usual test
    #[test]
    fn stems_with_a_beam_are_no_barlines() {
        let bars = |beam: bool| {
            let mut page = Drawing::staff();
            let mut stems = Vec::new();
            for x in [500.0, 620.0] {
                page.head(x, -3, 0.7);
                stems.push(page.stem(x, -3, 1.0, page.y(4)));
                page.line(
                    (stems[stems.len() - 1], page.y(-3)),
                    (stems[stems.len() - 1], page.y(-4)),
                    3.0,
                );
            }
            if beam {
                page.line((stems[0], page.y(4) + 6.0), (stems[1], page.y(4) + 6.0), 10.0);
            }
            page.line((900.0, page.y(4)), (900.0, page.y(-4)), 3.0);
            detect_barlines(&page.views()).len()
        };
        assert_eq!((bars(false), bars(true)), (3, 1));
    }

    /// The stem of a half note with a thin rim, exactly as long as the staff is high
    #[test]
    fn stem_of_a_thin_half_note_is_no_barline() {
        let mut page = Drawing::staff();
        let y = page.y(-3);
        let point = |k: i32| {
            let (sin, cos) = (k as f32 * std::f32::consts::TAU / 24.0).sin_cos();
            // Like a head, it leans to the right.
            (500.0 + 11.0 * cos, y - 7.5 * sin - 2.5 * cos)
        };
        for k in 0..24 {
            page.line(point(k), point(k + 1), 1.6);
        }
        page.line((511.0, page.y(4)), (511.0, page.y(-4)), 3.0);
        page.line((900.0, page.y(4)), (900.0, page.y(-4)), 3.0);
        let bars: Vec<i32> = detect_barlines(&page.views())
            .iter()
            .map(|b| b.x.round() as i32)
            .collect();
        assert_eq!(bars, [900]);
    }

    /// The field between a barline, the stems of a natural and its slanted strokes is as large as a head.
    #[test]
    fn a_natural_is_no_head() {
        // Whatever the line and the distance to the barline
        for (k, step) in (-3..=3).enumerate() {
            for distance in [14.0, 16.0, 18.0, 20.0] {
                let mut page = Drawing::staff();
                let x = 500.0 + 40.0 * k as f32;
                page.line((x, page.y(4)), (x, page.y(-4)), 3.0);
                page.sign(AccidentalKind::Natural, x + distance, step, 1.0);
                let bars = detect_barlines(&page.views());
                assert!(
                    bars.iter().any(|b| (b.x - x).abs() < 2.0),
                    "step {step}, distance {distance}"
                );
            }
        }
    }

    /// The bowls of a 3 above a 2 lie like repeat dots, but there is one more of them.
    #[test]
    fn digits_before_a_repeat_are_no_dots() {
        use crate::drawing::SPACING;
        let kind = |before: &[i32]| {
            let mut page = Drawing::staff();
            let x = 500.0;
            page.line((x, page.y(4)), (x, page.y(-4)), 0.5 * SPACING);
            page.line((x + 0.8 * SPACING, page.y(4)), (x + 0.8 * SPACING, page.y(-4)), 3.0);
            let mut dot = |x: f32, step: i32| page.line((x, page.y(step)), (x, page.y(step)), 0.45 * SPACING);
            before.iter().for_each(|&step| dot(x - SPACING, step));
            [1, -1].into_iter().for_each(|step| dot(x + 1.4 * SPACING, step));
            let bars = detect_barlines(&page.views());
            bars.iter().find(|b| b.x > 490.0).map(|b| b.kind)
        };
        assert_eq!(kind(&[1, -1]), Some(BarlineKind::RepeatBoth));
        assert_eq!(kind(&[3, 1, -1]), Some(BarlineKind::RepeatStart));
        assert_eq!(kind(&[1, -1, -3]), Some(BarlineKind::RepeatStart));
    }

    /// The two flags of a sixteenth lie like the dots of a repeat.
    #[test]
    fn flags_before_a_single_line_are_no_dots() {
        use crate::drawing::SPACING;
        let kind = |line: f32, flags: bool| {
            let mut page = Drawing::staff();
            page.line((500.0, page.y(4)), (500.0, page.y(-4)), line);
            for y in [page.y(1), page.y(-1)] {
                page.line((482.0, y), (482.0, y), 0.45 * SPACING);
                if flags {
                    page.line((468.0, y - 6.0), (490.0, y + 4.0), 2.5);
                }
            }
            detect_barlines(&page.views()).first().map(|b| b.kind)
        };
        assert_eq!(kind(3.0, true), Some(BarlineKind::Single));
        // The thick line of a repeat is not always found.
        assert_eq!(kind(3.0, false), Some(BarlineKind::RepeatEnd));
    }

    /// Lines and dots at the end, in the middle and at the beginning of a staff
    fn kind_of_lines(x: f32, widths: &[f32], dots: Option<(f32, u8)>) -> Option<BarlineKind> {
        use crate::drawing::SPACING;
        let mut page = Drawing::staff();
        let mut right = x;
        for width in widths {
            let x = right + width * SPACING / 2.0;
            page.line((x, page.y(4)), (x, page.y(-4)), width * SPACING);
            right += (width + 0.45) * SPACING;
        }
        if let Some((side, gray)) = dots {
            let at = if side < 0.0 {
                x - 0.6 * SPACING
            } else {
                right + 0.15 * SPACING
            };
            page.pale(gray, |page| {
                for y in [page.y(1), page.y(-1)] {
                    page.line((at, y), (at, y), 0.4 * SPACING);
                }
            });
        }
        let bars = detect_barlines(&page.views());
        bars.iter().find(|b| (b.x - x).abs() < 2.0 * SPACING).map(|b| b.kind)
    }

    /// Only a final barline ends with its thick line.
    #[test]
    fn order_of_the_lines_of_a_repeat() {
        let kind = |widths: &[f32]| kind_of_lines(700.0, widths, None);
        assert_eq!(kind(&[0.15, 0.5]), Some(BarlineKind::Final));
        assert_eq!(kind(&[0.5, 0.15]), Some(BarlineKind::RepeatStart));
        assert_eq!(kind(&[0.15, 0.5, 0.15]), Some(BarlineKind::RepeatBoth));
        assert_eq!(kind(&[0.5, 0.5]), Some(BarlineKind::RepeatBoth));
        // The bracket of a system
        assert_eq!(kind_of_lines(41.0, &[0.5, 0.15], None), None);
    }

    #[test]
    fn pale_dots_beside_a_thick_line() {
        let kind = |widths: &[f32], gray: u8| kind_of_lines(700.0, widths, Some((-1.0, gray)));
        assert_eq!(
            [0, 120].map(|gray| kind(&[0.15, 0.5], gray)),
            [Some(BarlineKind::RepeatEnd); 2]
        );
        assert_eq!(kind(&[0.15, 0.5], 160), Some(BarlineKind::Final));
        assert_eq!(kind(&[0.15, 0.15], 120), Some(BarlineKind::Double));
    }

    /// In blurred prints, the staff lines are nearly as thick.
    #[test]
    fn thick_line_beside_a_thin_one() {
        let kind = |second: f32, lines: f32| {
            use crate::drawing::SPACING;
            let mut page = Drawing::staff();
            for step in [-4, -2, 0, 2, 4] {
                page.line((100.0, page.y(step)), (1300.0, page.y(step)), lines * SPACING);
            }
            for (x, width) in [(700.0, 0.25), (700.0 + SPACING * (0.5 + second / 2.0), second)] {
                page.line((x, page.y(4)), (x, page.y(-4)), width * SPACING);
            }
            detect_barlines(&page.views()).first().map(|b| b.kind)
        };
        assert_eq!([0.1, 0.3].map(|lines| kind(0.48, lines)), [Some(BarlineKind::Final); 2]);
        assert_eq!(kind(0.3, 0.3), Some(BarlineKind::Double));
    }

    /// The stroke ends within the last space, as in worn prints.
    #[test]
    fn torn_barlines_need_the_other_staves() {
        let found = |end: i32, sure: bool| {
            let mut page = Drawing::staff();
            page.line((700.0, page.y(4)), (700.0, page.y(end)), 3.0);
            let bar = stroke_at(&page.views()[0], 0, 705.0, sure);
            bar.map(|b| (b.x / 10.0).round() as i32)
        };
        assert_eq!(found(-4, false), Some(70));
        assert_eq!((found(-2, false), found(-2, true)), (None, Some(70)));
        assert_eq!(found(0, true), None);
    }
}

//! Ties and slurs.
//!
//! In the straightened staff, a curve is a thin stroke that runs from left to right and bends to one side only. It
//! is followed column by column in the gray image. Where it crosses a staff line or a stem it cannot be told apart
//! from them, so the pieces on both sides are joined if one smooth curve fits both. Hairpins and ledger lines
//! are straight, beams are thick, and of everything else that is bent only ties and slurs begin and end at notes.

use crate::accidentals::{Accidental, AccidentalKind};
use crate::barlines::{Barline, BarlineKind};
use crate::components::{Component, all_components, components, pale_components};
use crate::curve_shapes::{dense, lengthened, smoothed};
use crate::directions::Direction;
use crate::document::lines;
use crate::hairpins::Hairpin;
use crate::heads::{Known, NoteHead, StemDirection};
use crate::rests::Rest;
use crate::rhythm::{Event, Rhythm, WHOLE, events, voices};
use crate::staff::{LINES, Staff};
use crate::symbols::CleanStaff;
use crate::systems::System;
use serde::{Deserialize, Serialize};
use std::ops::{Range, RangeInclusive};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CurveKind {
    /// Joins two notes of the same pitch into one.
    Tie,
    /// Phrasing over several notes.
    Slur,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    /// Staff of the first note.
    pub staff: usize,
    pub kind: CurveKind,
    pub above: bool,
    /// Indices of the first and last head.
    pub from: usize,
    pub to: usize,
    /// Points on the page from left to right; two parts if it goes on in the next line.
    pub parts: Vec<Vec<(f32, f32)>>,
    /// Quality of the match, 0..1.
    pub score: f32,
    /// Set by hand, see [`crate::corrections`].
    pub manual: bool,
    /// Is it printed as a dashed line? It is only for some of the verses, or added by the editor.
    pub dashed: bool,
}

/// Half of a curve at the edge of a page. The other one is on the page before or after it, or in front of a jump to a system.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenCurve {
    pub staff: usize,
    pub above: bool,
    /// Does it go on after this page?
    pub leaves: bool,
    /// Heads of its chord, each with the distance from the end of the curve in staff spacings.
    pub heads: Vec<(usize, f32)>,
    /// Is there no other note between the chord and the edge?
    pub next: bool,
    /// Points on the page from left to right.
    pub points: Vec<(f32, f32)>,
}

/// Ink coverage from which a pixel belongs to a stroke.
const INK: f32 = 0.3;
/// Largest height of a stroke within a column, in staff spacings.
const THICK: f32 = 0.42;
const WRITTEN_THICK: f32 = 0.5;
/// Columns without the stroke that are skipped while following it: a stem.
const SKIP: f32 = 0.3;
/// Longest gap that is closed between two pieces.
const GAP: f32 = 2.4;
/// The same if the top of a printed curve is hidden by a staff line.
const HIDDEN_GAP: f32 = 9.0;
/// The same for a flat curve that crosses it.
const LEVEL_GAP: f32 = 4.5;
/// Length at both sides of a gap that has to fit the same curve.
const FIT: f32 = 2.0;
/// The same for following a stroke beyond its ends.
const EXTEND_GAP: f32 = 3.0;
const EXTEND_FIT: f32 = 4.0;
/// Largest mean thickness of an end behind some paper.
const MAX_END: f32 = 0.27;
const MIN_LENGTH: f32 = 0.7;
/// Smallest height of the arch over the line between its ends, absolute and relative to the length.
const MIN_ARCH: (f32, f32) = (0.12, 0.025);
/// The same if one end is hidden.
const HALF_ARCH: f32 = 0.09;
/// Long curves are straight in their middle. They do not have to be higher than this.
const FLAT: f32 = 0.5;
/// Ties of old prints, and their slurs from the first to the last note under a beam: they are often hidden by a staff line
/// in part.
const FLAT_ARCH: (f32, f32) = (0.09, 0.012);
/// Least height of the arch of long slurs in old prints that can be followed without gaps
const LONG_ARCH: f32 = 0.28;
/// Farthest place of the first note of a line, after clef, key and meter.
const FIRST: f32 = 16.0;
/// Short curves that can be followed without gaps
const WHOLE_ARCH: (f32, f32) = (0.1, 0.025);
/// Slurs from a grace note to its main note are short and thus flatter.
const GRACE_ARCH: (f32, f32) = (0.07, 0.025);
/// Least share of the points that bend to the same side.
const MIN_ONE_SIDED: f32 = 0.9;
/// How far a curve can be from a parabola, as a share of its height
const ROUGH_ARCH: f32 = 0.07;
/// Largest total distance of both ends from their notes.
const MAX_COST: f32 = 2.2;
/// The same for a short curve in old prints of which only one end is visible.
const MAX_OPEN_COST: f32 = 1.5;
/// By hand, curves are drawn flatter and farther from the notes.
const WRITTEN_ARCH: (f32, f32) = (0.08, 0.025);
const WRITTEN_COST: f32 = 3.2;
/// The same for a short slur in print that a staff line hides in part.
const MAX_PRINTED_COST: f32 = 0.8;
/// Lengths of the slurs by hand that are searched as a whole.
const SHORT: Range<f32> = 0.9..3.4;

/// Part of a stroke: height in each column where it is visible.
#[derive(Clone, Debug)]
struct Stroke {
    points: Vec<(f32, f32)>,
}

impl Curve {
    /// Middle of the curve, or of its first part, which tells it from others.
    pub fn middle(&self) -> (f32, f32) {
        self.parts
            .first()
            .and_then(|p| p.get(p.len() / 2))
            .copied()
            .unwrap_or_default()
    }
}

/// Curve between two heads as it is usually drawn, for those that were set by hand.
pub(crate) fn drawn(views: &[CleanStaff], from: &NoteHead, to: &NoteHead, above: bool) -> Vec<Vec<(f32, f32)>> {
    let up = if above { -1.0 } else { 1.0 };
    let end = |h: &NoteHead, side: f32| {
        let s = views[h.staff].staff.spacing_at(h.x);
        (h.x + side * 0.4 * s, h.y + up * 0.9 * s, s)
    };
    let arc = |a: (f32, f32), b: (f32, f32), s: f32| -> Vec<(f32, f32)> {
        let high = up * (0.12 * (b.0 - a.0)).clamp(0.5 * s, 2.0 * s);
        let point = |i: usize| {
            let t = i as f32 / 12.0;
            (
                a.0 + t * (b.0 - a.0),
                a.1 + t * (b.1 - a.1) + high * 4.0 * t * (1.0 - t),
            )
        };
        (0..=12).map(point).collect()
    };
    let (a, b) = (end(from, 1.0), end(to, -1.0));
    let (first, last) = (&views[from.staff].staff, &views[to.staff].staff);
    // In the same line, the staves are side by side or connected.
    if to.x > from.x && (last.center_y(to.x) - first.center_y(to.x)).abs() < 14.0 * a.2 {
        return vec![arc((a.0, a.1), (b.0, b.1), a.2)];
    }
    vec![
        arc((a.0, a.1), (first.x1.max(a.0 + a.2), a.1), a.2),
        arc(((b.0 - 3.0 * b.2).max(last.x0), b.1), (b.0, b.1), b.2),
    ]
}

impl Stroke {
    fn middle(&self) -> (f32, f32) {
        self.points[self.points.len() / 2]
    }

    fn first(&self) -> (f32, f32) {
        self.points[0]
    }

    fn last(&self) -> (f32, f32) {
        self.points[self.points.len() - 1]
    }

    /// Height at the middle, relative to the line between the ends; negative for an arch that opens downwards.
    fn arch(&self) -> f32 {
        let ((x0, y0), (x1, y1)) = (self.first(), self.last());
        let line = |x: f32| y0 + (y1 - y0) * (x - x0) / (x1 - x0).max(1.0);
        let off = self.points.iter().map(|p| p.1 - line(p.0));
        off.fold(0.0, |a: f32, b| if b.abs() > a.abs() { b } else { a })
    }

    /// Share of the stroke on the side of its arch.
    fn one_sided(&self) -> f32 {
        let ((x0, y0), (x1, y1)) = (self.first(), self.last());
        let side = self.arch().signum();
        let line = |x: f32| y0 + (y1 - y0) * (x - x0) / (x1 - x0).max(1.0);
        let good = self.points.iter().filter(|p| (p.1 - line(p.0)) * side > -0.8);
        good.count() as f32 / self.points.len() as f32
    }
}

/// Least squares: coefficients of a + b x + c x² with x relative to `x0`, and the root mean square of the rest.
fn parabola(points: &[(f32, f32)], x0: f32) -> ([f32; 3], f32) {
    let mut m = [[0.0f64; 4]; 3];
    for &(x, y) in points {
        let x = (x - x0) as f64 / 20.0;
        let row = [1.0, x, x * x];
        for i in 0..3 {
            (0..3).for_each(|j| m[i][j] += row[i] * row[j]);
            m[i][3] += row[i] * y as f64;
        }
    }
    for i in 0..3 {
        m[i][i] += 1e-6;
        for k in 0..3 {
            if k != i {
                let f = m[k][i] / m[i][i];
                (i..4).for_each(|j| m[k][j] -= f * m[i][j]);
            }
        }
    }
    let c: [f32; 3] = std::array::from_fn(|i| (m[i][3] / m[i][i]) as f32);
    let sum: f32 = points.iter().map(|p| (value(&c, p.0 - x0) - p.1).powi(2)).sum();
    (c, (sum / points.len().max(1) as f32).sqrt())
}

fn value(c: &[f32; 3], x: f32) -> f32 {
    let x = x / 20.0;
    c[0] + x * (c[1] + x * c[2])
}

/// Areas of the straightened staff that belong to other symbols: center and half axes of the noteheads, and boxes.
struct Taken {
    heads: Vec<[f32; 4]>,
    boxes: Vec<[f32; 4]>,
    /// Ties that are already known, and how close to them a point belongs to them.
    ties: Vec<Stroke>,
    /// Heads of the grace notes of this staff.
    graces: Vec<(f32, f32)>,
    /// The lines of the hairpins
    hairpins: Vec<Stroke>,
    reach: f32,
    /// Known from [`Known::old`].
    old: bool,
    /// Free ends of the stems at both ends of a beam, left and right.
    beams: Vec<[(f32, f32); 2]>,
}

/// The part of a box from its center to the first row without ink, upwards and downwards
fn within_ink(view: &CleanStaff, [left, top, right, bottom]: [f32; 4]) -> [f32; 4] {
    let cover = &view.cover;
    let columns = left.max(0.0) as usize..(right.max(0.0) as usize + 1).min(cover.width());
    let empty = |y: f32| {
        let y = y as usize;
        y >= cover.height() || cover.known(y) && !columns.clone().any(|x| cover.at(x, y) >= 0.5)
    };
    let center = ((top + bottom) / 2.0).max(0.0) as usize;
    let rows = |from: f32, to: f32| from.max(0.0) as usize..to.max(0.0) as usize;
    let up = rows(top, center as f32).rev().find(|&y| empty(y as f32));
    let down = rows(center as f32, bottom).find(|&y| empty(y as f32));
    [
        left,
        up.map_or(top, |y| y as f32),
        right,
        down.map_or(bottom, |y| y as f32),
    ]
}

impl Taken {
    /// Does the way between two points lead through a head?
    fn head_between(&self, a: (f32, f32), b: (f32, f32), s: f32) -> bool {
        let steps = ((b.0 - a.0) / 2.0).max(1.0) as i32;
        let point = |i: i32| {
            let t = i as f32 / steps as f32;
            (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1))
        };
        let within = |p: (f32, f32)| {
            let inside = |h: &[f32; 4]| ((p.0 - h[0]) / h[2]).powi(2) + ((p.1 - h[1]) / h[3]).powi(2) < 1.0;
            self.heads.iter().any(inside)
        };
        (0..=steps).filter(|&i| within(point(i))).count() as f32 * 2.0 > 0.6 * s
    }

    fn new(views: &[CleanStaff], staff: usize, heads: &[NoteHead], known: &Known, hairpins: &[Hairpin]) -> Self {
        let view = &views[staff];
        let s = view.spacing;
        let near = |i: usize| i.abs_diff(staff) <= 1;
        let own: Vec<&NoteHead> = heads.iter().filter(|h| h.staff == staff).collect();
        let place = |x: f32, y: f32| view.geometry.from_page(x, y);
        let around = |i: usize, x: f32, y: f32, w: f32, above: f32, below: f32| {
            let ((u, v), k) = (place(x, y), s / views[i].staff.spacing_at(x));
            [u - w * k, v - above * k, u + w * k, v + below * k]
        };
        let heads = heads.iter().filter(|h| near(h.staff)).map(|h| {
            let (u, v) = if h.staff == staff { h.view } else { place(h.x, h.y) };
            let wide = if h.value == 1 { 1.0 } else { 0.78 };
            [u, v, wide * h.size * s, 0.62 * h.size * s]
        });
        // The last note under a beam
        let ends_beam = |h: &NoteHead| {
            let before = own.iter().filter(|o| o.stem == h.stem && o.x < h.x);
            let far = |o: &&&NoteHead| o.tip.zip(h.tip).is_some_and(|(a, b)| b.0 - a.0 > 0.3 * s);
            before
                .filter(far)
                .max_by(|a, b| a.x.total_cmp(&b.x))
                .is_some_and(|o| o.beam)
        };
        // Flags: beside the stem, from its free end towards the head.
        let flagged = |h: &&&NoteHead| h.value >= 8 && !h.beam && !ends_beam(h);
        let flags = own.iter().filter(flagged).filter_map(|h| {
            let (tip, head) = (h.tip?, h.view);
            let long = (3.3 * s).min((head.1 - tip.1).abs() - 0.5 * s);
            let (top, bottom) = if tip.1 < head.1 {
                (tip.1 - 0.1 * s, tip.1 + long)
            } else {
                (tip.1 - long, tip.1 + 0.1 * s)
            };
            Some([tip.0 - 0.1 * s, top, tip.0 + 1.3 * s, bottom])
        });
        let flags: Vec<[f32; 4]> = flags.collect();
        let signs = known.accidentals.iter().filter(|a| near(a.staff));
        let signs = signs.map(|a| {
            let whole = around(a.staff, a.x, a.y, a.half_width, a.above, a.below);
            // By hand, naturals end much earlier than in print, and a slur can follow right behind them.
            if view.written && a.kind == AccidentalKind::Natural {
                within_ink(view, whole)
            } else {
                whole
            }
        });
        let rests = known.rests.iter().filter(|r| near(r.staff));
        let rests = rests.map(|r| around(r.staff, r.x, r.y, r.half_width, r.half_height, r.half_height));
        let marks = known.dynamics.iter().filter(|d| near(d.staff));
        let marks = marks.map(|d| around(d.staff, d.x, d.y, d.half_width, d.half_height, d.half_height));
        let articulations = known.articulations.iter().filter(|a| near(a.staff));
        let articulations =
            articulations.map(|a| around(a.staff, a.x, a.y, a.half_width, a.half_height, a.half_height));
        let clefs = known.clef_changes.iter().filter(|c| near(c.staff));
        let clefs = clefs.map(|c| {
            let [top, bottom] = c.rows;
            around(c.staff, c.x, c.y, c.half_width, c.y - top, bottom - c.y)
        });
        let hairpins = hairpins.iter().filter(|h| near(h.staff)).flat_map(|h| h.lines());
        let hairpins = hairpins.map(|[a, b]| {
            let (a, b) = (place(a.0, a.1), place(b.0, b.1));
            let n = (b.0 - a.0).max(1.0) as usize;
            let point = |i: usize| {
                let t = i as f32 / n as f32;
                (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1))
            };
            Stroke {
                points: (0..=n).map(point).collect(),
            }
        });
        Self {
            heads: heads.collect(),
            boxes: signs
                .chain(rests)
                .chain(marks)
                .chain(articulations)
                .chain(clefs)
                .chain(flags)
                .collect(),
            ties: Vec::new(),
            graces: own.iter().filter(|h| h.grace.is_some()).map(|h| h.view).collect(),
            hairpins: hairpins.collect(),
            reach: 0.2 * s,
            old: known.old,
            beams: Vec::new(),
        }
    }

    /// Whether the arc reaches from one end of a beam to the other, right beside the free ends of the stems.
    fn over_beam(&self, a: &Stroke, s: f32) -> bool {
        let (p, q) = (a.first(), a.last());
        let height = |p: (f32, f32), y: f32| (y - p.1) * -a.arch().signum() / s;
        self.beams.iter().any(|[l, r]| {
            let ends = (p.0 - l.0).abs() < 2.4 * s && (q.0 - r.0).abs() < 2.4 * s;
            ends && (-0.4..2.2).contains(&height(p, l.1)) && (-0.4..2.2).contains(&height(q, r.1))
        })
    }

    fn in_box(&self, x: f32, y: f32) -> bool {
        let inside = |b: &[f32; 4]| (b[0]..b[2]).contains(&x) && (b[1]..b[3]).contains(&y);
        self.boxes.iter().any(inside)
    }

    /// The heads and boxes that reach between the columns of the heads `a` and `b`, without these two
    fn between(&self, a: (f32, f32), b: (f32, f32)) -> (Vec<[f32; 4]>, Vec<[f32; 4]>) {
        let same = |h: &[f32; 4], p: (f32, f32)| (h[0] - p.0).abs() < 0.3 * h[2] && (h[1] - p.1).abs() < 0.3 * h[3];
        let near = |h: &&[f32; 4]| h[0] + h[2] >= a.0 && h[0] - h[2] <= b.0;
        let heads = self.heads.iter().filter(near).filter(|h| !same(h, a) && !same(h, b));
        let boxes = self.boxes.iter().filter(|o| o[2] >= a.0 && o[0] <= b.0);
        (heads.copied().collect(), boxes.copied().collect())
    }

    fn contains(&self, (x, y): (f32, f32)) -> bool {
        // Most heads are far away.
        let near = |h: &[f32; 4]| (x - h[0]).abs() < h[2];
        let head = |h: &[f32; 4]| near(h) && ((x - h[0]) / h[2]).powi(2) + ((y - h[1]) / h[3]).powi(2) < 1.0;
        let tie = |t: &Stroke| {
            let i = t.points.partition_point(|p| p.0 < x);
            t.points.get(i).is_some_and(|p| i > 0 && (p.1 - y).abs() < self.reach)
        };
        self.heads.iter().any(head) || self.in_box(x, y) || self.ties.iter().chain(&self.hairpins).any(tie)
    }
}

/// Thin strokes of the straightened staff.
fn thin_lines(view: &CleanStaff, taken: &Taken) -> Vec<Stroke> {
    let s = view.spacing;
    let thick = if view.written || taken.old {
        WRITTEN_THICK
    } else {
        THICK
    };
    let (w, h) = (view.cover.width(), view.cover.height());
    let (top, bottom) = (view.geometry.line_y(0), view.geometry.line_y(LINES - 1));
    let on_line: Vec<bool> = (0..h)
        .map(|y| !view.cover.known(y) && (top - 0.5 * s..bottom + 0.5 * s).contains(&(y as f32)))
        .collect();
    struct Open {
        stroke: Stroke,
        missed: f32,
    }
    let mut open: Vec<Open> = Vec::new();
    let mut done = Vec::new();
    for x in 0..w {
        // Center of each stroke of the column, and whether it touches a staff line.
        let mut runs: Vec<(f32, bool)> = Vec::new();
        let mut y = 0;
        while y < h {
            if on_line[y] || view.cover.at(x, y) < INK {
                y += 1;
                continue;
            }
            let start = y;
            let (mut sum, mut weight) = (0.0, 0.0);
            while y < h && !on_line[y] && view.cover.at(x, y) >= INK {
                let c = view.cover.at(x, y);
                sum += c * (y as f32 + 0.5);
                weight += c;
                y += 1;
            }
            let touches = start > 0 && on_line[start - 1] || y < h && on_line[y];
            // A beam on a staff line leaves only a thin rest beside it, so the line and what is behind it count too.
            let ink = |y: usize| Some(view.cover.at(x, y)).filter(|&c| touches && c >= INK);
            let up: f32 = (0..start).rev().map_while(ink).sum();
            let down: f32 = (y..h).map_while(ink).sum();
            let height = up + weight + down;
            let center = (x as f32 + 0.5, sum / weight);
            if height <= thick * s && (!touches || weight > 1.2) && !taken.contains(center) {
                runs.push((sum / weight, touches));
            }
        }
        let mut free = vec![true; runs.len()];
        for o in &mut open {
            let points = &o.stroke.points;
            let (lx, ly) = o.stroke.last();
            let recent = &points[points.len().saturating_sub(8)..];
            let slope = if recent.len() < 3 {
                0.0
            } else {
                ((ly - recent[0].1) / (lx - recent[0].0)).clamp(-2.0, 2.0)
            };
            let steps = x as f32 + 0.5 - lx;
            let expected = ly + slope * steps;
            let reach = if recent.len() < 6 { 2.0 } else { 1.3 + 0.1 * steps };
            let best = (0..runs.len())
                .filter(|&i| free[i] && (runs[i].0 - expected).abs() <= reach)
                .min_by(|&a, &b| (runs[a].0 - expected).abs().total_cmp(&(runs[b].0 - expected).abs()));
            match best {
                Some(i) => {
                    free[i] = false;
                    o.stroke.points.push((x as f32 + 0.5, runs[i].0));
                    o.missed = 0.0;
                }
                None => o.missed += 1.0,
            }
        }
        open.retain(|o| {
            let ends = o.missed > SKIP * s;
            if ends && o.stroke.points.len() >= 5 {
                done.push(o.stroke.clone());
            }
            !ends
        });
        for (i, r) in runs.iter().enumerate() {
            if free[i] {
                open.push(Open {
                    stroke: Stroke {
                        points: vec![(x as f32 + 0.5, r.0)],
                    },
                    missed: 0.0,
                });
            }
        }
    }
    done.extend(open.into_iter().map(|o| o.stroke).filter(|s| s.points.len() >= 5));
    done
}

/// Pieces of curves, without ledger lines.
fn strokes(view: &CleanStaff, taken: &Taken) -> Vec<Stroke> {
    let mut all = thin_lines(view, taken);
    all.retain(|d| !ledger_line(view, d) || d.arch().abs() >= 1.5);
    all.into_iter().flat_map(|d| split(d, view.spacing)).collect()
}

/// Does a stroke lie at the height of a ledger line?
fn ledger_line(view: &CleanStaff, stroke: &Stroke) -> bool {
    let on = stroke.points.iter().filter(|p| !view.cover.known(p.1 as usize)).count();
    let (top, bottom) = stroke
        .points
        .iter()
        .fold((f32::MAX, 0.0f32), |a, p| (a.0.min(p.1), a.1.max(p.1)));
    on as f32 > 0.7 * stroke.points.len() as f32 && bottom - top < 0.25 * view.spacing
}

/// Slurs from the first grace note to the main note that are too pale or too close to a staff line to be followed as a
/// stroke: a curve is moved to all places where they can be.
fn grace_slurs(view: &CleanStaff, taken: &Taken, staff: usize, chords: &[Chord], known: &mut [Found]) -> Vec<Found> {
    let s = view.spacing;
    let mut out = Vec::new();
    for (i, a) in chords.iter().enumerate() {
        let first = !chords[..i]
            .iter()
            .rev()
            .find(|c| c.voice == a.voice)
            .is_some_and(|c| c.grace);
        if !a.grace || !first {
            continue;
        }
        let main = (i + 1..chords.len()).find(|&j| !chords[j].grace && chords[j].voice == a.voice);
        let Some(j) = main.filter(|&j| chords[j].x - a.x < 8.0 * s) else {
            continue;
        };
        // It never begins at the second one.
        let inside = |f: &&mut Found| f.to == End::Chord(j) && matches!(f.from, End::Chord(k) if (i..j).contains(&k));
        if let Some(f) = known.iter_mut().find(inside) {
            f.from = End::Chord(i);
        }
        if known.iter().any(|f| f.from == End::Chord(i)) {
            continue;
        }
        // Below the notes, away from the stems of the grace notes
        let b = &chords[j];
        if let Some((score, arc)) = a.tip.and_then(|tip| rising_slur(view, taken, tip, (b.x, b.top))) {
            out.push(Found {
                staff,
                arc,
                from: End::Chord(i),
                to: End::Chord(j),
                cost: 1.0 - score,
                above: true,
                dashed: false,
            });
            continue;
        }
        if let Some((score, arc)) = slur_between(view, taken, (a.x, a.bottom), (b.x, b.bottom)) {
            // The same one, taken for a tie of the notes before and after
            if let Some(f) = known.iter_mut().find(|f| !f.above && overlap(&f.arc, &arc, s)) {
                let near = |p: (f32, f32), q: (f32, f32)| (p.0 - q.0).abs() < 0.8 * s;
                if near(f.arc.first(), arc.first()) && near(f.arc.last(), arc.last()) {
                    (f.from, f.to) = (End::Chord(i), End::Chord(j));
                }
                continue;
            }
            out.push(Found {
                staff,
                arc,
                from: End::Chord(i),
                to: End::Chord(j),
                cost: 1.0 - score,
                above: false,
                dashed: false,
            });
        }
    }
    out
}

/// The best place for a slur that rises from the stem of a grace note to a much higher note close behind it, and how clear it
/// is there. It is too steep to be followed from the left to the right.
fn rising_slur(view: &CleanStaff, taken: &Taken, tip: (f32, f32), to: (f32, f32)) -> Option<(f32, Stroke)> {
    /// Height of the note above the end of the stem, in staff spacings
    const RISE: Range<f32> = 1.0..8.0;
    /// See [`slur_between`]
    const MIN_DARK: f32 = 0.85;
    const MIN_SEEN: f32 = 0.45;
    const MAX_BESIDE: f32 = 0.2;
    let s = view.spacing;
    let rise = tip.1 - to.1;
    if !RISE.contains(&(rise / s)) || to.0 - tip.0 > rise.max(2.5 * s) {
        return None;
    }
    let ink = |(x, y): (f32, f32)| {
        let inside = x >= 0.0 && y >= 0.0 && x < view.cover.width() as f32 && y < view.cover.height() as f32;
        let seen = inside && view.cover.known(y as usize) && !taken.contains((x, y));
        seen.then(|| view.cover.at(x as usize, y as usize))
    };
    let mut best: Option<(f32, Stroke)> = None;
    for k in 0..5 * 5 * 5 * 5 * 5 {
        let pick = |i: u32, from: f32, step: f32| (from + step * (k / 5usize.pow(i) % 5) as f32) * s;
        let a = (tip.0 + pick(0, -0.5, 0.2), tip.1 - pick(1, 0.2, 0.2));
        let b = (to.0 - pick(2, 0.5, 0.2), to.1 + pick(3, -0.6, 0.2));
        let length = (b.0 - a.0).hypot(b.1 - a.1);
        if b.0 - a.0 < 0.3 * s || a.1 - b.1 < 0.8 * s {
            continue;
        }
        // To the left of the straight line
        let (across, bow) = (((b.1 - a.1) / length, (a.0 - b.0) / length), pick(4, 0.2, 0.12));
        let n = length as usize;
        let point = |i: usize, off: f32| {
            let t = (i as f32 + 0.5) / n as f32;
            let off = off + bow * 4.0 * t * (1.0 - t);
            let line = (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1));
            (line.0 + off * across.0, line.1 + off * across.1)
        };
        let (mut seen, mut dark, mut beside) = (0.0, 0.0, 0.0);
        for i in 0..n {
            let Some(c) = ink(point(i, 0.0)) else { continue };
            seen += 1.0;
            let near = [-1.0, 1.0].map(|d| ink(point(i, d)).unwrap_or(c));
            dark += c.max(near[0].min(near[1]));
            let clear = [-0.35 * s, 0.35 * s].map(|d| ink(point(i, d)).unwrap_or(0.0));
            beside += clear[0].max(clear[1]);
        }
        if seen < MIN_SEEN * n as f32 || dark < MIN_DARK * seen || beside > MAX_BESIDE * seen {
            continue;
        }
        let score = dark / seen - 0.5 * beside / seen + 0.1 * seen / n as f32;
        if best.as_ref().is_none_or(|b| score > b.0) {
            let points = (0..n).map(|i| point(i, 0.0)).collect();
            best = Some((score, Stroke { points }));
        }
    }
    best
}

/// The best place for a slur below two notes, and how clear it is there.
fn slur_between(view: &CleanStaff, taken: &Taken, a: (f32, f32), b: (f32, f32)) -> Option<(f32, Stroke)> {
    /// Least darkness along the curve, and the least share of it that is not hidden by staff lines.
    const MIN_DARK: f32 = 0.6;
    const MIN_SEEN: f32 = 0.45;
    /// Largest darkness beside it.
    const MAX_BESIDE: f32 = 0.35;
    let s = view.spacing;
    let ink = |x: f32, y: f32| {
        let (x, y) = (x as i32, y as i32);
        let inside = x >= 0 && y >= 0 && x < view.cover.width() as i32 && y < view.cover.height() as i32;
        (inside && view.cover.known(y as usize)).then(|| view.cover.at(x as usize, y as usize))
    };
    let mut best: Option<(f32, Stroke)> = None;
    let starts = (0..5 * 6).map(|i| {
        (
            a.0 + (-0.3 + 0.2 * (i % 5) as f32) * s,
            a.1 + (0.6 + 0.15 * (i / 5) as f32) * s,
        )
    });
    let ends = (0..6 * 6).map(|i| {
        (
            b.0 - (0.2 * (i % 6) as f32) * s,
            b.1 + (0.5 + 0.17 * (i / 6) as f32) * s,
        )
    });
    let ends: Vec<(f32, f32)> = ends.collect();
    for (from, to) in starts.flat_map(|p| ends.iter().map(move |&q| (p, q))) {
        if to.0 - from.0 < 0.8 * s {
            continue;
        }
        let n = (to.0 - from.0) as usize;
        for belly in [0.2, 0.32, 0.44, 0.56].map(|k| k * s) {
            let point = |k: usize| {
                let t = (k as f32 + 0.5) / n as f32;
                let bend = belly * 4.0 * t * (1.0 - t);
                (from.0 + t * (to.0 - from.0), from.1 + t * (to.1 - from.1) + bend)
            };
            let max_white = (1.0 - MIN_DARK) * n as f32 + 0.01;
            let (mut seen, mut dark, mut beside) = (0.0, 0.0, 0.0);
            for (x, y) in (0..n).map(point) {
                if seen - dark > max_white {
                    break;
                }
                let Some(c) = ink(x, y).filter(|_| !taken.contains((x, y))) else {
                    continue;
                };
                seen += 1.0;
                dark += c.max(ink(x, y - 1.0).unwrap_or(c).min(ink(x, y + 1.0).unwrap_or(c)));
                let clear = |d: f32| ink(x, y + d).filter(|_| !taken.contains((x, y + d))).unwrap_or(0.0);
                beside += clear(-0.35 * s).max(clear(0.35 * s));
            }
            if seen - dark > max_white || seen < MIN_SEEN * n as f32 || seen < 0.6 * s {
                continue;
            }
            let score = dark / seen - 0.5 * beside / seen + 0.1 * seen / n as f32;
            let clear = dark / seen >= MIN_DARK && beside / seen < MAX_BESIDE;
            if clear && best.as_ref().is_none_or(|b| score > b.0) {
                let points = (0..n).map(point).collect();
                best = Some((score, Stroke { points }));
            }
        }
    }
    best
}

/// Divides a stroke where one curve ends and the next one begins: both bend to the same side, but the slope jumps
/// back at the note between them.
fn split(stroke: Stroke, s: f32) -> Vec<Stroke> {
    let p = &stroke.points;
    let n = (0.45 * s) as usize;
    if p.len() < 4 * n {
        return vec![stroke];
    }
    let slope = |p: &[(f32, f32)]| (p[p.len() - 1].1 - p[0].1) / (p[p.len() - 1].0 - p[0].0).max(1.0);
    let jump = |i: usize| slope(&p[i..i + n]) - slope(&p[i - n..i]);
    let Some(cut) = (2 * n..p.len() - 2 * n).max_by(|&a, &b| jump(a).abs().total_cmp(&jump(b).abs())) else {
        return vec![stroke];
    };
    let (a, b) = (
        Stroke {
            points: p[..cut].to_vec(),
        },
        Stroke {
            points: p[cut..].to_vec(),
        },
    );
    let back = -jump(cut).signum();
    if jump(cut).abs() < 0.4 || a.arch() * back > -0.04 * s || b.arch() * back > -0.04 * s {
        return vec![stroke];
    }
    vec![a, b]
}

/// The line through the middle of a short, straight stroke.
fn dash(c: &Component, length: &Range<f32>, s: f32) -> Option<Stroke> {
    const THICK: f32 = 0.45;
    let pixels = || {
        let row = |&(y, from, to): &(usize, usize, usize)| (from..to).map(move |x| (x as f32 + 0.5, y as f32 + 0.5));
        c.rows.iter().flat_map(row)
    };
    let n = pixels().count() as f32;
    let mean = |f: &dyn Fn((f32, f32)) -> f32| pixels().map(f).sum::<f32>() / n;
    let (x, y) = (mean(&|p| p.0), mean(&|p| p.1));
    let (xx, yy) = (mean(&|p| (p.0 - x).powi(2)), mean(&|p| (p.1 - y).powi(2)));
    let xy = mean(&|p| (p.0 - x) * (p.1 - y));
    let angle = 0.5 * (2.0 * xy).atan2(xx - yy);
    let (dx, dy) = (angle.cos(), angle.sin());
    // Extent of an evenly filled bar along and across its axis
    let along = (12.0 * (xx * dx * dx + 2.0 * xy * dx * dy + yy * dy * dy)).sqrt() / s;
    let across = (12.0 * (xx * dy * dy - 2.0 * xy * dx * dy + yy * dx * dx).max(0.0)).sqrt() / s;
    if !length.contains(&along) || across > THICK || along < 1.6 * across || dx < 0.25 {
        return None;
    }
    let point = |k: i32| {
        let t = k as f32 / 8.0 * along * s;
        (x + t * dx, y + t * dy)
    };
    Some(Stroke {
        points: (-4..=4).map(point).collect(),
    })
}

/// The next dash of a curve if it crosses a staff line, so that only its two ends beside the line can be seen: `end`
/// tells whether the curve goes on to the right (1) or to the left (-1), `side` whether it is open above (1) or below.
fn crossing_dash(
    view: &CleanStaff,
    from: (f32, f32),
    end: f32,
    side: f32,
    expected: &dyn Fn(f32) -> f32,
) -> Option<Stroke> {
    const REACH: Range<f32> = 0.1..1.5;
    const BESIDE: Range<f32> = 0.2..0.36;
    const MIN_INK: f32 = 0.3;
    const WIDTH: Range<f32> = 0.1..0.9;
    const MAX_LENGTH: f32 = 1.1;
    const MAX_OFF: f32 = 0.7;
    let (s, cover) = (view.spacing, &view.cover);
    let at = |x: i32, y: f32| {
        let inside = x >= 0 && y >= 0.0 && (x as usize) < cover.width() && (y as usize) < cover.height();
        if inside { cover.at(x as usize, y as usize) } else { 0.0 }
    };
    let first = (REACH.start * s) as i32;
    let column = |d: i32| (from.0 + end * d as f32) as i32;
    (0..LINES).find_map(|l| {
        let line = view.geometry.line_y(l);
        let beside = |x: i32, side: f32| {
            let rows = (BESIDE.start * s) as i32..=(BESIDE.end * s) as i32;
            rows.map(|d| at(x, line + side * d as f32)).fold(0.0, f32::max)
        };
        // Middle of the first stretch with ink on this side of the line
        let run = |side: f32, after: i32| {
            let last = (REACH.end * s) as i32 + after;
            let start = (after..last).find(|&d| beside(column(d), side) >= MIN_INK)?;
            let width = (start..)
                .take_while(|&d| beside(column(d), side) >= MIN_INK && d < last)
                .count() as i32;
            let middle = start + width / 2;
            // Stems and flags go on.
            let ends = at(column(middle), line + side * 0.7 * s) < MIN_INK;
            (ends && WIDTH.contains(&(width as f32 / s))).then_some(middle)
        };
        let inner = run(side, first)?;
        let outer = run(-side, inner)?;
        let (a, b) = (column(inner) as f32, column(outer) as f32);
        let fits = (outer - inner) as f32 <= MAX_LENGTH * s && (expected(a) - line).abs() <= MAX_OFF * s;
        let point = |k: i32| {
            let t = k as f32 / 4.0;
            (a + t * (b - a), line + side * (0.25 - 0.5 * t) * s)
        };
        let mut points: Vec<(f32, f32)> = (0..=4).map(point).collect();
        if end < 0.0 {
            points.reverse();
        }
        fits.then_some(Stroke { points })
    })
}

/// Instead of the number of other dashed curves, see [`dashed_arcs`]
const CONTINUED: usize = usize::MAX;
/// The same for dashes that stand far apart: the curve needs a note at each end.
const SPARSE: usize = usize::MAX - 1;

/// Dashed curves: short strokes of their own, one after the other on an arc. Each with the number of certain ones that the
/// page needs: a few dashes can be parts of letters or what a staff line leaves of a whole curve. [`CONTINUED`]: it needs its
/// other half in the next line; or [`SPARSE`].
fn dashed_arcs(view: &CleanStaff, taken: &Taken) -> Vec<(Stroke, usize)> {
    /// Length of a dash, and the gap between two of them
    const DASH: Range<f32> = 0.2..1.3;
    const SHAPE: Range<f32> = 0.33..1.4;
    /// What a staff line leaves of a dash. It can only continue a curve.
    const BIT: Range<f32> = 0.18..0.33;
    const MAX_BIT_GAP: f32 = 1.3;
    /// Size of a speck; noise is smaller.
    const SPECK: RangeInclusive<f32> = 0.12..=0.33;
    const SPACE: Range<f32> = 0.12..0.9;
    /// Those drawn by hand can be farther apart and less even. Many of them in the free space are still a curve.
    const WIDE_SPACE: f32 = 1.6;
    const WIDE_NEAR: f32 = 0.65;
    const WIDE_ROUGH: f32 = 0.15;
    const MANY_DASHES: usize = 5;
    /// Part of the dash can be hidden by a staff line.
    const HIDDEN: f32 = 2.6;
    const MIN_DASHES: usize = 3;
    /// Slope of a steep dash, and height of an arc that begins with one right before the end of the line
    const STEEP: f32 = 0.8;
    const MIN_BEGIN: f32 = 0.2;
    const NEAR: f32 = 0.45;
    const ROUGH: f32 = 0.09;
    const HIGH_ROUGH: f32 = 0.06;
    /// Height of the arc, at least and per length
    const MIN_BOW: (f32, f32) = (0.35, 0.08);
    const FLAT_BOW: f32 = 0.055;
    let s = view.spacing;
    // Letters are connected with other ink above or below their thin parts.
    let alone = |a: &Stroke| {
        let free = |&(x, y): &(f32, f32)| {
            [-0.45, 0.45].iter().all(|d| {
                let y = y + d * s;
                let inside = y >= 0.0 && (y as usize) < view.cover.height();
                !inside || !view.cover.known(y as usize) || view.cover.at(x as usize, y as usize) < INK
            })
        };
        a.points.iter().filter(|p| free(p)).count() as f32 > 0.7 * a.points.len() as f32
    };
    // A barline or a stem hides the dash that it runs through.
    let crossed = |a: (f32, f32), b: (f32, f32)| {
        let half = (0.6 * s) as i32;
        let y = ((a.1 + b.1) / 2.0) as i32;
        let dark = |x: i32| view.cover.mean_in(x..x + 1, y - half..y + half) >= 0.8;
        (a.0 as i32 + 1..b.0 as i32).any(dark)
    };
    let on_line = |p: (f32, f32)| (0..LINES).any(|l| (view.geometry.line_y(l) - p.1).abs() < 0.6 * s);
    let length = |a: &Stroke| a.last().0 - a.first().0;
    let slope_of = |a: &Stroke| (a.last().1 - a.first().1) / length(a).max(1.0);
    let mut dashes = thin_lines(view, taken);
    dashes.retain(|a| DASH.contains(&(length(a) / s)) && alone(a));
    // Outside of the staff and in its outer spaces, each dash is a shape of its own, so that steep ones can be seen as
    // well.
    let (top, bottom) = (view.geometry.line_y(1), view.geometry.line_y(LINES - 2));
    let all = all_components(view);
    let outside = |y0: f32, y1: f32| y1 < top || y0 > bottom;
    let own: Vec<Stroke> = all
        .iter()
        .filter(|c| outside(c.top, c.bottom))
        .filter_map(|c| dash(c, &SHAPE, s))
        .filter(|d| !taken.contains(d.middle()))
        .collect();
    let bits: Vec<Stroke> = all
        .iter()
        .filter(|c| outside(c.top, c.bottom))
        .filter_map(|c| dash(c, &BIT, s))
        .filter(|d| !taken.contains(d.middle()))
        .collect();
    // Specks that are left of the thin last dash
    let specks: Vec<(f32, f32)> = all
        .iter()
        .filter(|c| outside(c.top, c.bottom) && [c.width(), c.height()].iter().all(|d| SPECK.contains(&(d / s))))
        .map(|c| ((c.left + c.right) / 2.0, (c.top + c.bottom) / 2.0))
        .filter(|p| !taken.contains(*p))
        .collect();
    // Dashes at the end of the curve that are cut by a staff line
    let continued = |mut arc: Stroke| -> Stroke {
        let side = arc.arch().signum();
        for end in [1.0f32, -1.0] {
            loop {
                let (c, _) = parabola(&arc.points, arc.first().0);
                let from = if end > 0.0 { arc.last() } else { arc.first() };
                let x0 = arc.first().0;
                let fits = |d: &&Stroke| {
                    let (near, m) = (if end > 0.0 { d.first() } else { d.last() }, d.middle());
                    let gap = end * (near.0 - from.0) / s;
                    let slope = (d.last().1 - d.first().1) / (d.last().0 - d.first().0).max(1.0);
                    // At its ends, it is bent more than a parabola.
                    let off = -side * (m.1 - value(&c, m.0 - x0)) / s;
                    (0.1..MAX_BIT_GAP).contains(&gap) && (-0.25..0.6).contains(&off) && -side * end * slope > 0.2
                };
                let far = |d: &&Stroke| end * d.middle().0;
                let bit = bits
                    .iter()
                    .filter(fits)
                    .min_by(|a, b| far(a).total_cmp(&far(b)))
                    .cloned();
                let Some(next) = bit.or_else(|| {
                    let expected = |x: f32| value(&c, x - x0);
                    crossing_dash(view, from, end, side, &expected)
                }) else {
                    let speck = specks.iter().find(|p| {
                        let off = -side * (p.1 - value(&c, p.0 - x0)) / s;
                        (0.3..MAX_BIT_GAP).contains(&(end * (p.0 - from.0) / s)) && (-0.2..0.4).contains(&off)
                    });
                    match speck {
                        Some(p) if end > 0.0 => arc.points.push(*p),
                        Some(p) => arc.points.insert(0, *p),
                        None => {}
                    }
                    break;
                };
                if end > 0.0 {
                    arc.points.extend(&next.points);
                } else {
                    arc.points.splice(0..0, next.points.iter().copied());
                }
            }
        }
        arc
    };
    dashes.retain(|a| {
        let (x, y) = a.middle();
        let inside = |c: &&Component| (c.left..c.right).contains(&x) && (c.top..c.bottom).contains(&y);
        !all.iter().filter(|c| outside(c.top, c.bottom)).any(|c| inside(&c))
    });
    dashes.extend(own);
    dashes.sort_by(|a, b| a.first().0.total_cmp(&b.first().0));
    let mut used = vec![false; dashes.len()];
    let mut out = Vec::new();
    let staff = &view.staff;
    let right = view.geometry.from_page(staff.x1, staff.center_y(staff.x1)).0;
    // In a small picture, a staff line also cuts whole curves into dashes.
    let even = (0..dashes.len()).filter(|_| !view.is_coarse()).map(|i| (i, false));
    for (i, wide) in even.chain((0..dashes.len()).map(|i| (i, true))) {
        if used[i] {
            continue;
        }
        let is_free = |d: &Stroke| {
            let (_, y) = d.middle();
            y < view.geometry.line_y(0) - 0.5 * s || y > view.geometry.line_y(LINES - 1) + 0.5 * s
        };
        if wide && !is_free(&dashes[i]) {
            continue;
        }
        let mut chain = vec![i];
        loop {
            let last = &dashes[chain[chain.len() - 1]];
            // The direction at the end: over the last two dashes, bent on
            let before = chain.len().checked_sub(2).map(|k| dashes[chain[k]].middle());
            let (from, end) = (before.unwrap_or(last.first()), last.last());
            let slope = (end.1 - from.1) / (end.0 - from.0).max(1.0);
            let fits = |&j: &usize| {
                let next = &dashes[j];
                let (a, m) = (next.first(), next.middle());
                let gap = (a.0 - end.0) / s;
                let max = if wide {
                    WIDE_SPACE
                } else if on_line(a) || on_line(end) || crossed(end, a) {
                    HIDDEN
                } else {
                    SPACE.end
                };
                let expected = end.1 + slope * (m.0 - end.0);
                // A steep dash at the beginning says little about the next one, because the curve is bent most there.
                // The same holds behind a line that hides the way from the first dash to the second one.
                let steep = chain.len() == 1 && slope.abs() > STEEP || chain.len() == 2 && on_line(end) && on_line(a);
                // Behind a steep one, the second dash is already bent more than the way to it.
                let own = end.1 + slope_of(last) * (m.0 - end.0);
                let bent = chain.len() == 2 && slope_of(&dashes[chain[0]]).abs() > STEEP;
                let off = if steep {
                    (expected.min(end.1) - m.1).max(m.1 - expected.max(end.1))
                } else if bent {
                    (expected.min(own) - m.1).max(m.1 - expected.max(own))
                } else {
                    (m.1 - expected).abs()
                };
                let near = if wide { WIDE_NEAR } else { NEAR };
                let free = !used[j] && !chain.contains(&j) && (!wide || is_free(next));
                free && (SPACE.start..max).contains(&gap) && off < near * s * (1.0 + gap)
            };
            let next = (i + 1..dashes.len()).filter(fits);
            let Some(next) = next.min_by(|&a, &b| dashes[a].first().0.total_cmp(&dashes[b].first().0)) else {
                break;
            };
            chain.push(next);
        }
        if let [a, b] = chain[..]
            && !wide
        {
            // The beginning of a curve that goes on in the next line
            let points = dashes[a].points.iter().chain(&dashes[b].points).copied().collect();
            let arc = Stroke { points };
            let steep = slope_of(&dashes[a]) * arc.arch().signum() > STEEP;
            if steep && arc.arch().abs() > MIN_BEGIN * s && arc.last().0 > right - s {
                used[a] = true;
                used[b] = true;
                out.push((arc, CONTINUED));
            }
        }
        while chain.len() >= if wide { MANY_DASHES } else { MIN_DASHES } {
            let points = chain.iter().flat_map(|&k| dashes[k].points.iter().copied()).collect();
            let arc = Stroke { points };
            // Many dashes in a row are no accident.
            let flat = if chain.len() > 5 { FLAT_BOW } else { MIN_BOW.1 };
            let bow = MIN_BOW.0.max(flat * length(&arc) / s);
            // High arcs are bent more at their ends than a parabola.
            let rough = if wide {
                WIDE_ROUGH * arc.arch().abs()
            } else {
                (ROUGH * s).max(HIGH_ROUGH * arc.arch().abs())
            };
            if smooth(&arc) < rough && arc.arch().abs() > bow * s && arc.one_sided() > MIN_ONE_SIDED {
                chain.iter().for_each(|&k| used[k] = true);
                // Staff lines cut curves in pieces, too.
                let clear = |w: &&[usize]| !on_line(dashes[w[0]].last()) && !on_line(dashes[w[1]].first());
                let clear = chain.windows(2).filter(clear).count();
                let needed = match clear {
                    _ if wide => SPARSE,
                    _ if chain.len() > MIN_DASHES && clear > 1 => 0,
                    0 if chain.len() <= MIN_DASHES + 1 => 5,
                    _ => 2,
                };
                out.push((continued(arc), needed));
                break;
            }
            chain.pop();
        }
    }
    out
}

/// Is there a dashed curve that comes from the line before and fits this one?
fn goes_on(f: &Found, dashed: &[Found], lines: &Lines) -> bool {
    let line = |line: &Vec<Option<usize>>| line.iter().position(|&staff| staff == Some(f.staff));
    let here = lines.lines.iter().enumerate().find_map(|(i, l)| Some((i, line(l)?)));
    let next = here.and_then(|(i, line)| *lines.lines.get(i + 1)?.get(line)?);
    let other = |d: &Found| Some(d.staff) == next && d.from == End::Open && d.above == f.above;
    f.to == End::Open && dashed.iter().any(other)
}

fn smooth(stroke: &Stroke) -> f32 {
    parabola(&stroke.points, stroke.first().0).1
}

/// Two pieces of one slur, one from the beginning of a beam and one to its end.
fn join_over_beams(all: &mut Vec<Stroke>, taken: &Taken, s: f32) {
    let above = |p: (f32, f32), tip: (f32, f32), up: f32| {
        (p.0 - tip.0).abs() < 1.2 * s && (-0.4..2.2).contains(&((tip.1 - p.1) * up / s))
    };
    for [l, r] in &taken.beams {
        for up in [1.0, -1.0] {
            let first = all
                .iter()
                .position(|a| above(a.first(), *l, up) && a.last().0 < r.0 - 1.2 * s);
            let last = all
                .iter()
                .position(|a| above(a.last(), *r, up) && a.first().0 > l.0 + 1.2 * s);
            if let (Some(i), Some(j)) = (first, last)
                && i != j
                && (-0.2 * s..1.2 * s).contains(&(all[j].first().0 - all[i].last().0))
                && (all[j].first().1 - all[i].last().1).abs() < 0.35 * s
            {
                let mut points = all[i].points.clone();
                let end = all[i].last().0;
                points.extend(all[j].points.iter().filter(|p| p.0 > end));
                all[i] = Stroke { points };
                all.remove(j);
            }
        }
    }
}

/// Joins two parts of one curve that something written across it interrupts. Two curves that meet at a note come close to it
/// there, while a single one is farthest from the notes at this place.
fn join_at_belly(all: &mut Vec<Stroke>, s: f32) {
    const GAP: Range<f32> = -0.5..1.5;
    const MIN_LENGTH: f32 = 2.0;
    /// Least height of the belly over both ends, and largest height of the parts over it
    const HEIGHT: f32 = 0.7;
    const PLAY: f32 = 0.3;
    let fits = |a: &Stroke, b: &Stroke| {
        let (end, start) = (a.last(), b.first());
        let long = |c: &Stroke| c.last().0 - c.first().0 >= MIN_LENGTH * s;
        let bends = |c: &Stroke, side: f32| c.arch() * side > -0.1 * s;
        let is_belly = |side: f32| {
            let belly = side * (end.1 + start.1) / 2.0;
            let far = |c: &Stroke| c.points.iter().map(|p| side * p.1).fold(f32::MIN, f32::max);
            bends(a, side)
                && bends(b, side)
                && belly - side * a.first().1 >= HEIGHT * s
                && belly - side * b.last().1 >= HEIGHT * s
                && far(a).max(far(b)) <= belly + PLAY * s
        };
        GAP.contains(&((start.0 - end.0) / s))
            && (start.1 - end.1).abs() < PLAY * s
            && long(a)
            && long(b)
            && (is_belly(1.0) || is_belly(-1.0))
    };
    while let Some((i, j)) = (0..all.len())
        .flat_map(|i| (0..all.len()).map(move |j| (i, j)))
        .find(|&(i, j)| i != j && fits(&all[i], &all[j]))
    {
        let (a, b) = (all[i].clone(), all[j].clone());
        let mut points = a.points;
        points.retain(|p| p.0 < b.first().0);
        points.extend(b.points);
        all[i] = Stroke { points };
        all.remove(j);
    }
}

/// Long, smooth and without the gaps of a line through letters
fn long_and_whole(a: &Stroke, s: f32) -> bool {
    let length = a.last().0 - a.first().0;
    length > 6.0 * s && a.points.len() as f32 > 0.8 * length && smooth(a) < 0.08 * s
}

/// Whether the arc begins below a grace note.
fn at_grace(a: &Stroke, taken: &Taken, s: f32) -> bool {
    let below = |g: &(f32, f32)| {
        let (dx, dy) = ((a.first().0 - g.0) / s, (a.first().1 - g.1) / s);
        (-1.2..1.0).contains(&dx) && (0.4..2.0).contains(&dy)
    };
    a.arch() > 0.0 && taken.graces.iter().any(below)
}

/// Is this short stroke the lower end of a digit that stands free?
fn is_foot(view: &CleanStaff, stroke: &Stroke) -> bool {
    const LONGEST: f32 = 1.0;
    let s = view.spacing;
    let (from, to) = (stroke.first().0, stroke.last().0);
    let foot = stroke.points.iter().map(|p| p.1).fold(f32::MAX, f32::min);
    let dark = |columns: Range<f32>, above: f32| {
        let y = (foot - above * s).max(0.0) as usize;
        let columns = columns.start.max(0.0) as usize..(columns.end.max(0.0) as usize).min(view.cover.width());
        view.cover.known(y) && columns.into_iter().any(|x| view.cover.at(x, y) >= INK)
    };
    let hidden = |above: f32| !view.cover.known((foot - above * s).max(0.0) as usize);
    let rows = || (3..=8).map(|k| 0.1 * k as f32);
    let digit = rows().all(|k| hidden(k) || dark(from..to + 1.0, k));
    let beside = |k: f32| dark(from - 0.5 * s..from - 0.1 * s, k) || dark(to + 0.1 * s..to + 0.5 * s, k);
    // Stems are longer.
    let ends = (12..=18).any(|k| !hidden(0.1 * k as f32) && !dark(from..to + 1.0, 0.1 * k as f32));
    to - from < LONGEST * s && digit && ends && !rows().any(beside) && !rows().all(hidden)
}

/// Longest gap between two pieces of a very long curve whose top a staff line hides, in staff spacings
fn hidden_top(a: &Stroke, b: &Stroke, max_gap: f32, s: f32) -> f32 {
    const MIN_LENGTH: f32 = 4.0;
    const SHARE: f32 = 1.5;
    let [first, last] = [a, b].map(|c| (c.last().0 - c.first().0) / s);
    if max_gap <= GAP || first.min(last) < MIN_LENGTH || first.max(last) > 1.5 * first.min(last) {
        return 0.0;
    }
    SHARE * (first + last)
}

/// Cost of joining two strokes, or `None` if they are not one curve.
fn joint(view: &CleanStaff, a: &Stroke, b: &Stroke, max_gap: f32, old: bool) -> Option<f32> {
    let s = view.spacing;
    let (end, start) = (a.last(), b.first());
    let gap = start.0 - end.0;
    if !(0.0..=max_gap * s).contains(&gap) || (start.1 - end.1).abs() > 0.3 * s + 1.2 * gap {
        return None;
    }
    let reach = if gap > HIDDEN_GAP * s { gap / 3.0 } else { FIT * s };
    let near = |p: &&(f32, f32)| p.0 >= end.0 - reach && p.0 <= start.0 + reach;
    let points: Vec<(f32, f32)> = a.points.iter().chain(&b.points).filter(near).copied().collect();
    let (c, rest) = parabola(&points, end.0);
    if rest > 0.07 * s {
        return None;
    }
    let columns: Vec<usize> = (end.0 as usize + 1..start.0 as usize).collect();
    let is_empty = |x: usize| {
        let y = value(&c, x as f32 + 0.5 - end.0) as i32;
        let dark = |y: i32| (0..view.cover.height() as i32).contains(&y) && view.cover.at(x, y as usize) >= INK / 2.0;
        !(y - 1..=y + 1).any(dark)
    };
    if gap > GAP * s {
        if !old && (is_foot(view, a) || is_foot(view, b)) {
            return None;
        }
        // Only the top of a curve, or a very flat one, can run along a staff line for so long.
        let slope = |x: f32| (c[1] + 2.0 * c[2] * (x - end.0) / 20.0) / 20.0;
        let (before, after) = (slope(end.0), slope(start.0));
        let (steep, flat) = (before.abs().max(after.abs()), before.abs().min(after.abs()));
        let top = before * after < 0.0 && flat > 0.25 * steep;
        let level = before * after > 0.0 && steep < 0.2 && gap <= LEVEL_GAP * s;
        let outside = -c[2].signum() as i32;
        // Ledger lines are not everywhere.
        let staff = (view.geometry.line_y(0) - 0.3 * s) as i32..(view.geometry.line_y(LINES - 1) + 0.3 * s) as i32;
        let known = |y: i32| !staff.contains(&y) || view.cover.known(y as usize);
        let hidden = |x: &&usize| {
            let y = value(&c, **x as f32 + 0.5 - end.0) as i32;
            if (y - 3..=y + 3).any(|y| !known(y)) {
                return true;
            }
            // Real curves are flatter than a parabola, so that this one can be right beyond the line.
            let line = (1..=(0.8 * s) as i32).map(|d| y - d * outside).find(|&y| !known(y));
            line.is_some_and(|y| {
                let y = y + outside;
                (0..view.cover.height() as i32).contains(&y) && view.cover.at(**x, y as usize) >= INK / 2.0
            })
        };
        let share = columns.iter().filter(hidden).count() as f32 / columns.len().max(1) as f32;
        if (top || level) && rest <= 0.05 * s && share >= 0.92 {
            return Some(rest + 0.03 * gap);
        }
        // Where a hairpin runs close to the curve, both are one thick stroke.
        let on_line = |x: usize| {
            let y = value(&c, x as f32 + 0.5 - end.0) as i32;
            (y - 1..=y + 1).any(|y| !known(y))
        };
        let merged = !columns.iter().any(|&x| on_line(x) || is_empty(x));
        if !merged || gap > LEVEL_GAP * s || rest > 0.03 * s {
            return None;
        }
    }
    // Paper within the gap contradicts the curve.
    let empty = columns.iter().filter(|&&x| is_empty(x)).count() as f32;
    // Old prints have gaps.
    if empty > if old { 0.6 } else { 0.12 } * s + 0.1 * gap {
        return None;
    }
    // Both have to bend in the same direction.
    let bend = |p: &Stroke| {
        let arch = p.arch();
        if arch.abs() < 0.05 * s { 0.0 } else { arch.signum() }
    };
    if bend(a) * bend(b) < 0.0 || bend(a) * c[2] > 0.2 || bend(b) * c[2] > 0.2 {
        return None;
    }
    // Where two curves meet at a note, the slope jumps back.
    let slope = |p: &[(f32, f32)]| (p[p.len() - 1].1 - p[0].1) / (p[p.len() - 1].0 - p[0].0).max(1.0);
    let n = (0.6 * s) as usize;
    let before = slope(&a.points[a.points.len().saturating_sub(n)..]);
    let after = slope(&b.points[..n.min(b.points.len())]);
    let side = (bend(a) + bend(b)).signum();
    if bend(a) + bend(b) != 0.0 && (after - before) * side > 0.35 {
        return None;
    }
    Some(rest + 0.03 * gap + 0.3 * empty)
}

/// Follows a stroke beyond its ends, where it is faint or crosses a staff line at a small angle.
fn extend(view: &CleanStaff, taken: &Taken, stroke: &mut Stroke) {
    let s = view.spacing;
    let (w, h) = (view.cover.width() as f32, view.cover.height() as f32);
    let known = |y: f32| y >= 1.0 && y < h - 1.0 && view.cover.known(y as usize);
    let ink = |x: f32, y: f32| {
        if known(y) {
            view.cover.at(x as usize, y as usize)
        } else {
            0.0
        }
    };
    // Beside a staff line, part of the stroke is hidden, so that its center is not where it seems to be.
    let free = |y: f32| [-0.12, 0.0, 0.12].iter().all(|d| known(y + d * s));
    let reach = EXTEND_FIT * s;
    for side in [-1.0f32, 1.0] {
        // The end that is extended comes last.
        stroke.points.sort_by(|a, b| (side * a.0).total_cmp(&(side * b.0)));
        let mut points = stroke.points.clone();
        let sound = points.iter().rposition(|p| free(p.1)).unwrap_or(0) + 1;
        if (points.len() - sound) as f32 > EXTEND_GAP * s || sound < 12 {
            continue;
        }
        points.truncate(sound);
        let mut accepted = points.len();
        let (mut x, mut hidden, mut missed) = (points[sound - 1].0, 0.0, 0.0);
        let (mut run, mut thickness, mut apart_from_rest) = (0, 0.0, false);
        loop {
            x += side;
            if x < 1.0 || x >= w - 1.0 || hidden > EXTEND_GAP * s || missed > SKIP * s {
                break;
            }
            let recent: Vec<(f32, f32)> = points.iter().filter(|p| (p.0 - x).abs() <= reach).copied().collect();
            if recent.len() < 12 {
                break;
            }
            let (c, _) = parabola(&recent, x);
            let (y, slope) = (c[0], c[1] / 20.0);
            if !free(y) {
                // At the height of a ledger line, there does not have to be one.
                let row = (y.max(0.0) as usize).min(view.cover.height() - 1);
                let dark = (row.saturating_sub(2)..=row + 2)
                    .any(|y| y < view.cover.height() && view.cover.at(x as usize, y) >= INK);
                if dark {
                    hidden += 1.0;
                } else {
                    missed += 1.0;
                }
                continue;
            }
            // Center of the ink near the expected place, with paper on both sides.
            let rows = (-3..=3).map(|d| (y + d as f32).floor() + 0.5);
            let (sum, weight) = rows.fold((0.0, 0.0), |a, y| (a.0 + y * ink(x, y), a.1 + ink(x, y)));
            let center = sum / weight.max(0.01);
            let beside = |y: f32| if free(y) { ink(x, y) } else { 0.0 };
            let apart = 0.32 * s * (1.0 + slope * slope).sqrt();
            let clear = beside(center - apart).max(beside(center + apart)) < INK;
            if ink(x, center) >= 0.6 * INK && clear && !taken.contains((x, center)) {
                points.push((x, center));
                run += 1;
                apart_from_rest |= missed > 0.1 * s;
                missed = 0.0;
                let reach = (0.45 * s) as i32;
                thickness += (-reach..=reach).map(|d| ink(x, center + d as f32)).sum::<f32>();
                // A single speck proves nothing.
                let fresh = &points[points.len() - run..];
                let rise = (fresh[run - 1].1 - fresh[0].1) / (fresh[run - 1].0 - fresh[0].0 + side * 0.01);
                // Thick and short, it is the dot of a note.
                let thick = thickness / run as f32 > MAX_END * s && (run as f32) < 0.65 * s;
                let dot = apart_from_rest && !view.written && !taken.old && thick;
                if run >= 7 && (rise - slope).abs() < 0.3 && !dot {
                    accepted = points.len();
                    (hidden, apart_from_rest) = (0.0, false);
                }
            } else {
                missed += 1.0;
                (run, thickness) = (0, 0.0);
            }
        }
        if accepted > sound {
            points.truncate(accepted);
            stroke.points = points;
        }
    }
    stroke.points.sort_by(|a, b| a.0.total_cmp(&b.0));
}

/// Is most of the first stroke part of the second one?
fn within(a: &Stroke, b: &Stroke, written: bool, s: f32) -> bool {
    let on = a.points.iter().filter(|p| {
        let i = b.points.partition_point(|q| q.0 < p.0);
        let Some(&q) = b.points.get(i) else { return false };
        if i == 0 {
            return (q.0 - p.0).abs() < 2.0 && (q.1 - p.1).abs() < 2.0;
        }
        // Staff lines leave gaps in the strokes, and thick ones by hand have less exact centers.
        let o = b.points[i - 1];
        let level = o.1 + (p.0 - o.0) / (q.0 - o.0).max(0.01) * (q.1 - o.1);
        (level - p.1).abs() < if written { 0.3 } else { 0.15 } * s
    });
    on.count() as f32 > 0.5 * a.points.len() as f32
}

/// The uneven edge of a staff line in a small picture: a flat stroke that stays at the line, which is no thicker there than
/// elsewhere.
fn is_edge_of_line(view: &CleanStaff, stroke: &Stroke) -> bool {
    const MAX_ARCH: f32 = 0.45;
    const MAX_AWAY: f32 = 0.4;
    const DARK: f32 = 0.5;
    const MAX_THICKER: f32 = 0.1;
    let (s, cover) = (view.spacing, &view.cover);
    let close = |line: &usize| {
        let y = view.geometry.line_y(*line);
        stroke.points.iter().all(|p| (p.1 - y).abs() < MAX_AWAY * s)
    };
    let Some(line) = (0..LINES).find(close).filter(|_| stroke.arch().abs() < MAX_ARCH * s) else {
        return false;
    };
    let y = view.geometry.line_y(line);
    let rows = (y - 0.5 * s).max(0.0) as usize..((y + 0.5 * s) as usize).min(cover.height());
    let thickness = |columns: std::ops::Range<usize>| {
        let dark = |x: usize| rows.clone().filter(|&y| cover.at(x, y) >= DARK).count();
        let mut all: Vec<usize> = columns.map(dark).collect();
        all.sort();
        all.get(all.len() / 2).copied().unwrap_or(0) as f32
    };
    let (from, to) = (stroke.first().0, stroke.last().0);
    // The ends of a curve are thin.
    let middle = (0.75 * from + 0.25 * to) as usize..(0.25 * from + 0.75 * to) as usize + 1;
    thickness(middle.start.min(cover.width())..middle.end.min(cover.width()))
        < thickness(0..cover.width()) + MAX_THICKER * s
}

/// Joins the pieces of each curve and drops everything that is straight, too short or bent to both sides.
fn arcs(view: &CleanStaff, taken: &Taken) -> Vec<Stroke> {
    let s = view.spacing;
    let max_gap = if taken.old || view.written || view.is_coarse() {
        GAP
    } else {
        HIDDEN_GAP
    };
    let mut all = strokes(view, taken);
    for _ in 0..if max_gap > GAP { 6 } else { 3 } {
        let mut pairs = Vec::new();
        for i in 0..all.len() {
            // The slurs of grace notes are short.
            let short = at_grace(&all[i], taken, s);
            for j in 0..all.len() {
                let gap = if short {
                    GAP
                } else {
                    max_gap.max(hidden_top(&all[i], &all[j], max_gap, s))
                };
                if i != j
                    && let Some(cost) = joint(view, &all[i], &all[j], gap, taken.old)
                    && !(max_gap > GAP && taken.head_between(all[i].last(), all[j].first(), s))
                {
                    pairs.push((cost, i, j));
                }
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut used = vec![false; all.len()];
        let mut joined = Vec::new();
        for (_, i, j) in pairs {
            if !used[i] && !used[j] {
                (used[i], used[j]) = (true, true);
                let mut stroke = all[i].clone();
                stroke.points.extend(&all[j].points);
                joined.push(stroke);
            }
        }
        if joined.is_empty() {
            break;
        }
        let rest = all.into_iter().zip(used).filter(|(_, u)| !u).map(|(a, _)| a);
        joined.extend(rest);
        all = joined;
    }
    let long = |a: &Stroke| a.last().0 - a.first().0 >= 0.5 * s && a.arch().abs() > 0.5;
    all.retain(long);
    for a in &mut all {
        let short = a.clone();
        extend(view, taken, a);
        // The ends of slurs in old prints are bent most, what follows them is a line.
        let length = |a: &Stroke| a.last().0 - a.first().0;
        if taken.old && a.arch().abs() < 0.7 * short.arch().abs() && length(a) < 1.08 * length(&short) {
            *a = short.clone();
        }
        // In small photos, broken lines can lead away from the curve.
        if view.is_coarse() && short.one_sided() > MIN_ONE_SIDED && a.one_sided() <= MIN_ONE_SIDED {
            *a = short;
        }
    }
    let mut all: Vec<Stroke> = all
        .into_iter()
        .flat_map(|a| match taken.old && is_one_bow(&a, s) {
            true => vec![a],
            false => split(a, s),
        })
        .collect();
    all.sort_by_key(|a| std::cmp::Reverse(a.points.len()));
    let mut kept: Vec<Stroke> = Vec::new();
    for a in all {
        if !kept.iter().any(|k| within(&a, k, view.written, s)) {
            kept.push(a);
        }
    }
    let mut all = kept;
    if !taken.old && !view.written && !view.is_coarse() {
        join_at_belly(&mut all, s);
    }
    if taken.old {
        join_over_beams(&mut all, taken, s);
        // What is left of a staff line
        let line = |a: &Stroke| {
            let near = |p: &&(f32, f32)| (0..LINES).any(|i| (view.geometry.line_y(i) - p.1).abs() < 0.35 * s);
            a.points.iter().filter(near).count() as f32 > 0.7 * a.points.len() as f32
        };
        all.retain(|a| a.arch().abs() > 0.6 * s || taken.over_beam(a, s) || at_grace(a, taken, s) || !line(a));
    }
    if !taken.old && !view.written {
        all.retain(|a| !is_edge_of_line(view, a));
    }
    // A staff line can hide one end, so that the rest is flatter.
    let cut = |a: &Stroke| max_gap > GAP && [-1.0, 1.0].iter().any(|&side| hidden_ends(view, a, side).len() > 1);
    all.retain(|a| {
        let length = a.last().0 - a.first().0;
        let arch = a.arch().abs();
        let min_arch = match view.written {
            true => WRITTEN_ARCH,
            false if at_grace(a, taken, s) => GRACE_ARCH,
            false if taken.old => FLAT_ARCH,
            // A short one without any gap
            false if a.points.len() as f32 >= 0.95 * length && smooth(a) < 0.015 * s && length < 3.0 * s => WHOLE_ARCH,
            false => MIN_ARCH,
        };
        let flat = if taken.old && long_and_whole(a, s) {
            LONG_ARCH
        } else {
            FLAT
        };
        length >= MIN_LENGTH * s
            && !ledger_line(view, a)
            && arch
                >= (if cut(a) { HALF_ARCH.min(min_arch.0) } else { min_arch.0 } * s)
                    .max((min_arch.1 * length).min(flat * s))
            && a.one_sided() > MIN_ONE_SIDED
            // Very long ones are bent more at one end, so that no parabola fits them well.
            && smooth(a) < (0.2 * s).max(ROUGH_ARCH * arch)
    });
    all
}

/// Does the line go on beyond an end of the arc and bend until it is upright? Someone drew a circle around notes.
fn is_part_of_a_circle(view: &CleanStaff, chords: &[Chord], arc: &Stroke) -> bool {
    const STEP: f32 = 0.1;
    /// Largest change of the direction from step to step, and right at the end of the arc, whose last points are uncertain
    const TURN: (f32, f32) = (0.12, 0.4);
    /// So far does it go on at least, and so much does it bend there.
    const LENGTH: f32 = 1.8;
    const BEND: f32 = 0.35;
    const UPRIGHT: f32 = 1.2;
    const MAX_LENGTH: f32 = 4.0;
    /// Only the short top of a circle looks like a slur, and it is steep at its end.
    const WIDEST: f32 = 7.0;
    const STEEP: f32 = 0.6;
    /// So much of it has nothing beside it: the rest are notes and staff lines.
    const CLEAR: f32 = 0.57;
    /// Other signs can cross it, and staff lines
    const MAX_MISSED: f32 = 0.4;
    let s = view.spacing;
    let (width, height) = (view.cover.width() as f32, view.cover.height() as f32);
    let ink = |x: f32, y: f32| {
        let inside = x >= 0.0 && y >= 0.0 && x < width && y < height;
        if inside {
            view.cover.at(x as usize, y as usize)
        } else {
            0.0
        }
    };
    let down = arc.arch() < 0.0;
    let narrow = arc.last().0 - arc.first().0 < WIDEST * s;
    [false, true].into_iter().filter(|_| narrow).any(|right| {
        let n = arc.points.len();
        let place = |k: usize| if right { arc.points[n - 1 - k] } else { arc.points[k] };
        let Some(before) = (0..n).find(|&k| (place(k).0 - place(0).0).abs() > 0.4 * s) else {
            return false;
        };
        let (end, before) = (place(0), place(before));
        // The angle to the horizontal, upwards or downwards as the arc bends
        let (across, side) = (if right { 1.0 } else { -1.0 }, if down { 1.0 } else { -1.0 });
        let first = ((end.1 - before.1) * side).atan2((end.0 - before.0) * across);
        // A slur that ends at a stem goes on in that.
        let stands_at_stem = |c: &Chord| {
            let near =
                |t: (f32, f32)| (t.0 - end.0).abs() < 0.55 * s && (-0.3..1.0).contains(&((t.1 - end.1) * side / s));
            c.tip.is_some_and(near)
        };
        if first < STEEP || chords.iter().any(stands_at_stem) {
            return false;
        }
        let (mut angle, mut at, mut length, mut missed) = (first, end, 0.0, 0.0);
        let (mut upright, mut clear, mut steps) = (0.0, 0, 0);
        while length < MAX_LENGTH && missed <= MAX_MISSED {
            let next = |turn: f32| {
                let a = angle + turn;
                let (dx, dy) = (a.cos() * across * STEP * s, a.sin() * side * STEP * s);
                (a, (at.0 + dx, at.1 + dy))
            };
            // Ink there and a little farther on
            let dark = |turn: f32| {
                let (a, p) = next(turn);
                let far = |k: f32| ink(p.0 + k * s * a.cos() * across, p.1 + k * s * a.sin() * side);
                (far(0.0) + far(0.15) + far(0.3) + far(0.45)) / 4.0
            };
            let most = if length == 0.0 { TURN.1 } else { TURN.0 };
            let turns = [0.0, 0.5, 1.0, -0.5, -1.0].map(|t| (dark(t * most), t * most));
            let best = turns.into_iter().reduce(|a, b| if b.0 > a.0 + 0.01 { b } else { a });
            let (seen, turn) = best.unwrap_or_default();
            (angle, at) = next(turn);
            length += STEP;
            if seen < 0.4 {
                missed += STEP;
                continue;
            }
            missed = 0.0;
            let beside = |k: f32| ink(at.0 - k * s * angle.sin() * across, at.1 + k * s * angle.cos() * side);
            steps += 1;
            clear += (beside(0.35).max(beside(-0.35)) < 0.4) as i32;
            let on_stem = |c: &Chord| {
                c.tip.is_some_and(|t| (t.0 - at.0).abs() < 0.3 * s)
                    && c.top < at.1 + 4.0 * s
                    && c.bottom > at.1 - 4.0 * s
            };
            if angle > UPRIGHT && !chords.iter().any(on_stem) {
                upright = length;
            }
        }
        upright >= LENGTH && angle - first >= BEND && clear as f32 > CLEAR * steps as f32
    })
}

/// Removes what is left of a staff line beside a slur over a beam: a short, level piece at the height of a line, behind a gap and
/// beyond the end of the beam.
fn cut_line_ends(view: &CleanStaff, chords: &[Chord], f: &mut Found) {
    const GAP: f32 = 1.0;
    const LONGEST: f32 = 1.2;
    let s = view.spacing;
    let tip = |k: usize| {
        let side = if f.above {
            StemDirection::Up
        } else {
            StemDirection::Down
        };
        chords[k].tip.filter(|_| chords[k].stem == Some(side))
    };
    let near_line = |p: &(f32, f32)| (0..LINES).any(|i| (view.geometry.line_y(i) - p.1).abs() < 0.4 * s);
    let level = |piece: &[(f32, f32)]| {
        let (first, last) = (piece[0], piece[piece.len() - 1]);
        last.0 - first.0 < LONGEST * s && (last.1 - first.1).abs() < 0.12 * s && piece.iter().all(near_line)
    };
    let is_gap = |w: &[(f32, f32)]| w[1].0 - w[0].0 > GAP * s;
    for g in groups(chords) {
        let (i, j) = (g[0], g[g.len() - 1]);
        let (Some(l), Some(r)) = (tip(i), tip(j)) else {
            continue;
        };
        let points = &mut f.arc.points;
        let before = points
            .windows(2)
            .position(is_gap)
            .filter(|&k| level(&points[..=k]) && points[k].0 < l.0 && points[0].0 < l.0 - 0.6 * s);
        let after = points.windows(2).rposition(is_gap);
        let last = points[points.len() - 1].0;
        let after = after.filter(|&k| level(&points[k + 1..]) && points[k + 1].0 > r.0 && last > r.0 + 0.6 * s);
        let (from, to) = (before.map_or(0, |k| k + 1), after.map_or(points.len(), |k| k + 1));
        if (before, after) == (None, None) || from >= to {
            continue;
        }
        let (a, b) = (points[from].0, points[to - 1].0);
        // The slur is that of this beam.
        if a < l.0 - 0.6 * s || b > r.0 + 0.6 * s || b - a < 0.4 * (r.0 - l.0) {
            continue;
        }
        points.truncate(to);
        points.drain(..from);
        (f.from, f.to) = (End::Chord(i), End::Chord(j));
        // It comes down to the ends of the beam.
        if a > l.0 + 0.3 * s {
            f.arc.points.insert(0, l);
        }
        if b < r.0 - 0.3 * s {
            f.arc.points.push(r);
        }
        return;
    }
}

/// Chord with its place in the straightened staff.
#[derive(Clone)]
struct Chord {
    /// From the lowest to the highest note.
    heads: Vec<usize>,
    x: f32,
    top: f32,
    bottom: f32,
    /// Free end of the stem.
    tip: Option<(f32, f32)>,
    stem: Option<StemDirection>,
    voice: usize,
    /// Length in 768ths
    time: u32,
    beam: bool,
    grace: bool,
}

/// Chords of a staff from left to right.
fn chords(view: &CleanStaff, staff: usize, heads: &[NoteHead], rests: &[Rest], length: u32) -> Vec<Chord> {
    let mut out: Vec<Chord> = Vec::new();
    // Notes that belong to a voice of the neighboring staff stand alone here.
    let crossing = heads
        .iter()
        .enumerate()
        .filter(|(_, h)| h.staff == staff && h.voice_staff.is_some());
    out.extend(crossing.map(|(i, h)| Chord {
        x: h.view.0,
        heads: vec![i],
        top: view.step_y(h.step),
        bottom: view.step_y(h.step),
        tip: h.tip,
        stem: h.stem,
        voice: 0,
        time: 0,
        beam: h.beam,
        grace: h.grace.is_some(),
    }));
    let last = heads.iter().filter(|h| h.staff == staff).map(|h| h.measure).max();
    for measure in 0..last.map_or(0, |m| m + 1) {
        let events = events(&view.staff, staff, measure, heads, rests);
        let voices = voices(&events, length, &view.staff);
        let here = |e: &Event| e.heads.iter().any(|&h| heads[h].staff == staff);
        for (e, event) in events.iter().enumerate().filter(|(_, e)| here(e)) {
            let mut own = event.heads.clone();
            own.sort_by_key(|&h| heads[h].step);
            let y = |h: usize| view.step_y(heads[h].step);
            let mut xs: Vec<f32> = own.iter().map(|&h| heads[h].view.0).collect();
            xs.sort_by(f32::total_cmp);
            let (top, bottom) = (y(own[own.len() - 1]), y(own[0]));
            let tip = own.iter().find_map(|&h| heads[h].tip).or_else(|| {
                // Set by hand
                Some(match event.stem? {
                    StemDirection::Up => (xs[0] + 0.6 * view.spacing, top - 3.5 * view.spacing),
                    StemDirection::Down => (xs[0] - 0.6 * view.spacing, bottom + 3.5 * view.spacing),
                })
            });
            out.push(Chord {
                x: xs[xs.len() / 2],
                heads: own,
                top,
                bottom,
                tip,
                stem: event.stem,
                voice: voices.iter().position(|v| v.contains(&e)).unwrap_or(0),
                time: event.duration,
                beam: event.heads.iter().any(|&h| heads[h].beam),
                grace: event.grace,
            });
        }
    }
    out.sort_by(|a, b| a.x.total_cmp(&b.x));
    reach_beams(&mut out, view.spacing);
    out
}

/// Stems that are broken in the image end at the height of the others under the same beam.
fn reach_beams(chords: &mut [Chord], s: f32) {
    for group in groups(chords) {
        let up = chords[group[0]].stem == Some(StemDirection::Up);
        let ends = group.iter().filter_map(|&k| chords[k].tip.map(|t| t.1));
        let end = ends.fold(None, |a: Option<f32>, y| {
            Some(a.map_or(y, |a| if up { a.min(y) } else { a.max(y) }))
        });
        for k in group {
            if let (Some(tip), Some(end)) = (&mut chords[k].tip, end)
                && (tip.1 - end).abs() > 1.5 * s
            {
                tip.1 = end;
            }
        }
    }
}

/// The chords under each beam
fn groups(chords: &[Chord]) -> Vec<Vec<usize>> {
    let mut out = Vec::new();
    let mut used = vec![false; chords.len()];
    for start in 0..chords.len() {
        if used[start] || !chords[start].beam {
            continue;
        }
        let same = |c: &Chord| c.voice == chords[start].voice && c.stem == chords[start].stem;
        let mut group = vec![start];
        while let Some(&last) = group.last()
            && chords[last].beam
            && let Some(next) = (last + 1..chords.len()).find(|&k| same(&chords[k]))
        {
            group.push(next);
        }
        group.iter().for_each(|&k| used[k] = true);
        out.push(group);
    }
    out
}

/// Distance of the end of a curve from a chord in staff spacings. `side`: 1 at the beginning, -1 at the end of it.
fn distance(chord: &Chord, (x, y): (f32, f32), above: bool, side: f32, s: f32) -> f32 {
    // Curves begin over or a little behind the head and end over or a little before it.
    let dx = side * (x - chord.x) / s;
    let across = if dx < 0.0 { -1.6 * dx } else { (dx - 0.7).max(0.0) };
    // Along the stem, all heights are possible.
    let (mut high, mut low) = (chord.top - 1.0 * s, chord.bottom + 1.0 * s);
    let stem = chord.stem.zip(chord.tip);
    let mut beside = across;
    match stem {
        Some((StemDirection::Up, tip)) if above => {
            high = tip.1 - 0.8 * s;
            low = chord.bottom;
            beside = beside.min((x - tip.0).abs() / s);
        }
        Some((StemDirection::Down, tip)) if !above => {
            low = tip.1 + 0.8 * s;
            high = chord.top;
            beside = beside.min((x - tip.0).abs() / s);
        }
        _ if above => low = chord.bottom + 0.3 * s,
        _ => high = chord.top - 0.3 * s,
    }
    beside + 0.7 * ((high - y).max(y - low).max(0.0) / s)
}

/// Least share of ink along a tie, and of columns in which it is not hidden by a staff line.
const TIE: (f32, f32) = (0.8, 0.3);
/// Ledger lines end so far from the middle of their head, in staff spacings.
const LEDGER: f32 = 0.95;

/// Searches a tie between two heads of the same height. Its place is known well, so that it can be found even
/// if most of it lies on a staff line.
fn tie_between(
    view: &CleanStaff,
    taken: &Taken,
    (a, b): ((f32, f32), (f32, f32)),
    above: Option<bool>,
    (min_dark, min_seen): (f32, f32),
) -> Option<(f32, bool, Stroke)> {
    let s = view.spacing;
    let y = (a.1 + b.1) / 2.0;
    let ink = |x: f32, y: f32| {
        let (x, y) = (x as i32, y as i32);
        let inside = x >= 0 && y >= 0 && x < view.cover.width() as i32 && y < view.cover.height() as i32;
        if inside {
            view.cover.at(x as usize, y as usize)
        } else {
            0.0
        }
    };
    // Ledger lines only cross the heads and end right beside them.
    let (highest, lowest) = (
        view.geometry.line_y(0) - 0.5 * s,
        view.geometry.line_y(LINES - 1) + 0.5 * s,
    );
    let between = a.0 + LEDGER * s..b.0 - LEDGER * s;
    // Those of close heads can touch each other.
    let touching = b.0 - a.0 < 2.4 * LEDGER * s;
    let on_ledger = |p: f32| {
        let line = ((p - view.geometry.line_y(0)) / s).round();
        let off = p - view.geometry.line_y(0) - line * s;
        let outside = line < 0.0 && p > y - 0.25 * s || line >= LINES as f32 && p < y + 0.25 * s;
        touching && outside && off.abs() < 0.3 * s
    };
    let visible = |x: f32, y: f32| {
        let free = (y < highest || y > lowest) && between.contains(&x);
        y >= 0.0 && (y as usize) < view.cover.height() && (free || view.cover.known(y as usize))
    };
    let (heads, boxes) = taken.between(a, b);
    let in_box = |x: f32, y: f32| {
        boxes
            .iter()
            .any(|b| (b[0]..b[2]).contains(&x) && (b[1]..b[3]).contains(&y))
    };
    // Well inside a head
    let on_head = |x: f32, y: f32| {
        let head = |h: &[f32; 4]| ((x - h[0]) / h[2]).powi(2) + ((y - h[1]) / h[3]).powi(2) < 0.7;
        heads.iter().any(head)
    };
    // Between close heads, the ends alone can be the edges of these heads.
    const CLOSE: f32 = 1.5;
    const MIN_MIDDLE: f32 = 0.5;
    /// Heights of its ends beside the heads that are tried
    const STARTS: usize = 8;
    /// A thin stroke hardly covers a whole pixel; so much ink counts as a complete one.
    const FULL: f32 = 0.8;
    let mut best: Option<(f32, bool, Stroke)> = None;
    // Height of the arc at each point, for the lengths that occur.
    let mut arcs: Vec<(usize, Vec<f32>)> = Vec::new();
    for side in [-1.0f32, 1.0] {
        if above.is_some_and(|above| above != (side < 0.0)) {
            continue;
        }
        for i in 0..5 * 5 * STARTS * 7 {
            let from = a.0 + (0.4 + 0.22 * (i % 5) as f32) * s;
            let to = b.0 - (0.4 + 0.22 * (i / 5 % 5) as f32) * s;
            let start = 0.15 * (i / 25 % STARTS) as f32 * s;
            let belly = (0.22 + 0.11 * (i / 25 / STARTS) as f32) * s;
            if to - from < 0.7 * s || start < 0.4 * s && from < a.0 + 0.6 * s {
                continue;
            }
            let n = (to - from) as usize;
            let place = |k: usize| (k as f32 + 0.5) / n as f32;
            let arc = arcs.iter().position(|a| a.0 == n).unwrap_or_else(|| {
                let high = |k: usize| (1.0 - (2.0 * place(k) - 1.0).powi(2)).powf(0.8);
                arcs.push((n, (0..n).map(high).collect()));
                arcs.len() - 1
            });
            let high = &arcs[arc].1;
            let point = |k: usize| (from + place(k) * (to - from), y + side * (start + belly * high[k]));
            let middle = n / 3..n - n / 3;
            if to - from < CLOSE * s {
                let shown = middle.clone().filter(|&k| visible(point(k).0, point(k).1)).count();
                if (shown as f32) < MIN_MIDDLE * middle.len() as f32 {
                    continue;
                }
            }
            let (mut seen, mut dark, mut beside) = (0.0, 0.0, 0.0);
            // With more white than this, it cannot become dark enough.
            let max_white = (1.0 - min_dark) * n as f32 + 0.01;
            for (x, y) in (0..n).map(point) {
                if seen - dark > max_white {
                    break;
                }
                if !visible(x, y) || in_box(x, y) {
                    continue;
                }
                seen += 1.0;
                // Heads between them and those of the same chords are dark as well.
                if on_head(x, y) || on_ledger(y) {
                    continue;
                }
                let own = ink(x, y).max(ink(x, y - 1.0).min(ink(x, y + 1.0)));
                dark += (own / FULL).min(1.0);
                // Paper on both sides tells a tie from a blob.
                let clear = |d: f32| if visible(x, y + d) { ink(x, y + d) } else { 0.0 };
                beside += clear(-0.32 * s).max(clear(0.32 * s));
            }
            if seen - dark > max_white || seen < min_seen * n as f32 || seen < 0.3 * s {
                continue;
            }
            // The more of it is visible, the better.
            let score = dark / seen - 0.5 * beside / seen + 0.1 * seen / n as f32;
            if dark / seen >= min_dark && beside / seen < 0.35 && best.as_ref().is_none_or(|b| score > b.0) {
                let points = (0..n).map(point).collect();
                best = Some((score, side < 0.0, Stroke { points }));
            }
        }
    }
    best
}

/// Tie between two heads that nearly touch each other: a small half ellipse, which is as high as wide.
/// `stems`: whether both notes have stems up, or both down. Their tie lies on the other side.
fn tiny_tie(
    view: &CleanStaff,
    taken: &Taken,
    (a, b): ((f32, f32), (f32, f32)),
    stems: Option<StemDirection>,
) -> Option<(f32, bool, Stroke)> {
    /// Between the middles of the heads, like the others in staff spacings
    const DISTANCE: Range<f32> = 1.2..2.3;
    const WIDTHS: [f32; 4] = [0.28, 0.35, 0.42, 0.5];
    const HEIGHTS: [f32; 3] = [0.35, 0.5, 0.65];
    /// Points of the half ellipse
    const POINTS: usize = 16;
    const MIN_DARK: f32 = 0.85;
    const MIN_SEEN: f32 = 0.45;
    /// Share of ink inside, outside and on the open side
    const MAX_BESIDE: f32 = 0.2;
    const INK: f32 = 0.4;
    let s = view.spacing;
    if taken.old || view.written || view.is_coarse() || !DISTANCE.contains(&((b.0 - a.0) / s)) {
        return None;
    }
    let (heads, boxes) = taken.between(a, b);
    let on_ellipse = |h: &[f32; 4], x: f32, y: f32| ((x - h[0]) / h[2]).powi(2) + ((y - h[1]) / h[3]).powi(2) < 1.0;
    // The edges of both heads, a stem and what is left of a staff line can form an arc.
    let on_own = |x: f32, y: f32| [a, b].iter().any(|p| on_ellipse(&[p.0, p.1, 0.75 * s, 0.6 * s], x, y));
    // Also those of ledger lines
    let on_line = |y: f32| {
        let line = (y - view.geometry.line_y(0)) / s;
        (line - line.round()).abs() < 0.16
    };
    let visible = |x: f32, y: f32| {
        let inside = y >= 0.0 && (y as usize) < view.cover.height() && x >= 0.0 && (x as usize) < view.cover.width();
        let on_head = |h: &[f32; 4]| on_ellipse(h, x, y);
        let in_box = |b: &[f32; 4]| (b[0]..b[2]).contains(&x) && (b[1]..b[3]).contains(&y);
        inside && !on_line(y) && view.cover.known(y as usize) && !heads.iter().any(on_head) && !boxes.iter().any(in_box)
    };
    // Share of the points that are dark, and of those that are visible. On the heads, the arc itself is not dark, while the
    // paper around it is not visible.
    let share = |points: &mut dyn Iterator<Item = (f32, f32)>, reach: i32| {
        let (mut n, mut seen, mut dark) = (0, 0, 0);
        for (x, y) in points {
            n += 1;
            if visible(x, y) && (reach > 0 || !on_own(x, y)) {
                seen += 1;
                let near = (-reach..=reach).flat_map(|dx| (-reach..=reach).map(move |dy| (dx, dy)));
                let ink = |(dx, dy): (i32, i32)| {
                    let column = (x as i32 + dx).clamp(0, view.cover.width() as i32 - 1) as usize;
                    let row = (y as i32 + dy).clamp(0, view.cover.height() as i32 - 1) as usize;
                    view.cover.at(column, row)
                };
                dark += (!on_own(x, y) && near.map(ink).fold(0.0, f32::max) >= INK) as i32;
            }
        }
        (dark as f32 / seen.max(1) as f32, seen as f32 / n.max(1) as f32)
    };
    let y = (a.1 + b.1) / 2.0;
    // Between other notes of two chords, there is no room.
    let free = |side: &f32| {
        let beyond = |h: &[f32; 4]| (0.3..2.2).contains(&(side * (h[1] - y) / s));
        let on_stems = stems.is_some_and(|stem| (stem == StemDirection::Up) == (*side < 0.0));
        !on_stems && !heads.iter().any(beyond)
    };
    let mut best: Option<(f32, bool, Stroke)> = None;
    for (side, shift, tip) in [-1.0f32, 1.0]
        .into_iter()
        .filter(free)
        .flat_map(|side| (-3..=3).flat_map(move |x| (0..8).map(move |t| (side, 0.1 * x as f32, 0.8 + 0.1 * t as f32))))
    {
        let x = (a.0 + b.0) / 2.0 + shift * s;
        for (w, h) in WIDTHS.into_iter().flat_map(|w| HEIGHTS.map(|h| (w * s, h * s))) {
            let base = y + side * (tip * s - h);
            // Around the middle of the open side; `k` is the size, and below 0 it is the other half.
            let bow = |k: f32| {
                (0..=POINTS).map(move |i| {
                    let angle = std::f32::consts::PI * i as f32 / POINTS as f32;
                    (x - w * k.abs() * angle.cos(), base + side * h * k * angle.sin())
                })
            };
            let (dark, seen) = share(&mut bow(1.0), 1);
            if dark < MIN_DARK || seen < MIN_SEEN || best.as_ref().is_some_and(|b| dark <= b.0) {
                continue;
            }
            let away = 1.0 + 0.3 * s / w;
            if [0.35, away, -0.7, -1.0]
                .iter()
                .all(|&k| share(&mut bow(k), 0).0 <= MAX_BESIDE)
            {
                best = Some((
                    dark,
                    side < 0.0,
                    Stroke {
                        points: bow(1.0).collect(),
                    },
                ));
            }
        }
    }
    best
}

/// Two voices can share both heads, each with a tie on its own side. A flag or a stem often crosses one of them.
fn ties_of_shared_heads(view: &CleanStaff, taken: &Taken, heads: &[NoteHead], found: &mut [(Found, usize, usize)]) {
    /// See [`TIE`]
    const OTHER: (f32, f32) = (0.7, 0.3);
    let shared = |a: usize, b: usize| {
        let (p, q) = (&heads[a], &heads[b]);
        a != b && p.step == q.step && p.stem != q.stem && (p.view.0 - q.view.0).abs() < 0.3 * view.spacing
    };
    for k in 0..found.len() {
        let (_, from, to) = found[k];
        let side = heads[from].stem == Some(StemDirection::Up);
        let twin = |o: &(Found, usize, usize)| {
            shared(o.1, from) && (o.2 == to || shared(o.2, to)) && o.0.above == found[k].0.above
        };
        if found[k].0.above == side || !found.iter().any(twin) {
            continue;
        }
        let ends = (heads[from].view, heads[to].view);
        if let Some((score, above, arc)) = tie_between(view, taken, ends, Some(side), OTHER) {
            (found[k].0.arc, found[k].0.above) = (arc, above);
            found[k].0.cost = (1.1 - score).max(0.0);
        }
    }
}

/// Ties between neighboring chords of a staff.
fn ties(
    view: &CleanStaff,
    taken: &Taken,
    staff: usize,
    chords: &[Chord],
    heads: &[NoteHead],
) -> Vec<(Found, usize, usize)> {
    let mut out = Vec::new();
    for (i, a) in chords.iter().enumerate().filter(|c| !c.1.grace) {
        for &h in &a.heads {
            let step = heads[h].step;
            // Beside each other, notes of two voices begin at the same time.
            let beside = |c: &Chord| c.voice != a.voice && c.x - a.x < 2.4 * view.spacing;
            let own = |c: &&Chord| {
                !c.grace && !beside(c) && (c.voice == a.voice || c.heads.iter().any(|&o| heads[o].step == step))
            };
            let Some(j) = (i + 1..chords.len()).find(|&j| own(&&chords[j])) else {
                continue;
            };
            let Some(&o) = chords[j].heads.iter().find(|&&o| heads[o].step == step) else {
                continue;
            };
            // The lower edge of the beam of two short stems is no tie between their heads.
            let on_beam = |arc: &Stroke| {
                let top = arc.points.iter().map(|p| p.1).fold(f32::MAX, f32::min);
                let near = |c: &Chord, y: f32| {
                    let up = c.stem == Some(StemDirection::Up);
                    c.tip.is_some_and(|tip| up && y - top > 0.4 * (y - tip.1))
                };
                a.beam && near(a, heads[h].view.1) && near(&chords[j], heads[o].view.1)
            };
            let ends = (heads[h].view, heads[o].view);
            let tie = tie_between(view, taken, ends, None, TIE).or_else(|| {
                let stems = a.stem.filter(|_| a.stem == chords[j].stem);
                tiny_tie(view, taken, ends, stems)
            });
            if let Some((score, above, arc)) = tie.filter(|t| !t.1 || !on_beam(&t.2)) {
                let found = Found {
                    staff,
                    arc,
                    from: End::Chord(i),
                    to: End::Chord(j),
                    cost: (1.1 - score).max(0.0),
                    above,
                    dashed: false,
                };
                out.push((found, h, o));
            }
        }
    }
    ties_of_shared_heads(view, taken, heads, &mut out);
    out
}

/// If one note of a chord is tied, the others are mostly tied as well, with an arc of the same shape, also those of another
/// voice. A staff line can hide the greater part of it. `arcs`: curves that were followed from end to end.
fn ties_of_partners(
    view: &CleanStaff,
    chords: &[Chord],
    heads: &[NoteHead],
    arcs: &[Found],
    found: &mut Vec<(Found, usize, usize)>,
) {
    /// See [`same_arc`]
    const MIN_SEEN: f32 = 0.15;
    const BESIDE: f32 = 0.5;
    if view.written || view.is_coarse() {
        return;
    }
    let together = |i: usize| {
        let near = move |c: &Chord| !c.grace && (c.x - chords[i].x).abs() < BESIDE * view.spacing;
        (0..chords.len()).filter(move |&k| near(&chords[k]))
    };
    for k in 0..found.len() {
        let (tie, from, _) = found[k].clone();
        let (End::Chord(i), End::Chord(j)) = (tie.from, tie.to) else {
            continue;
        };
        let y = heads[from].view.1;
        let shape: Vec<(f32, f32)> = tie.arc.points.iter().map(|p| (p.0, p.1 - y)).collect();
        for (first, last) in together(i).flat_map(|a| together(j).map(move |b| (a, b))) {
            if chords[first].voice != chords[last].voice {
                continue;
            }
            for &h in &chords[first].heads {
                let same = |&&o: &&usize| heads[o].step == heads[h].step;
                let Some(&o) = chords[last].heads.iter().find(same) else {
                    continue;
                };
                if heads[h].step == heads[from].step || found.iter().any(|f| f.1 == h || f.2 == o) {
                    continue;
                }
                let others: Vec<Vec<(f32, f32)>> = found.iter().map(|f| f.0.arc.points.clone()).collect();
                if let Some((above, points)) = same_arc(view, &shape, heads[h].view.1, &others, MIN_SEEN) {
                    let arc = Stroke { points };
                    if arcs.iter().any(|f| overlap(&f.arc, &arc, view.spacing)) {
                        continue;
                    }
                    let (from, to) = (End::Chord(first), End::Chord(last));
                    found.push((
                        Found {
                            arc,
                            above,
                            from,
                            to,
                            ..tie.clone()
                        },
                        h,
                        o,
                    ));
                }
            }
        }
    }
}

/// Short halves of ties at the beginning and at the end of a staff, each with its head. They are too short and too close to
/// other symbols to be followed, but their place is known.
fn open_ties(
    view: &CleanStaff,
    taken: &Taken,
    staff: usize,
    chords: &[Chord],
    heads: &[NoteHead],
) -> Vec<(Found, usize)> {
    /// Largest distance of the last note from the end of the staff
    const REACH: f32 = 4.5;
    let s = view.spacing;
    let edge = view.staff.x1;
    let edge = view.geometry.from_page(edge, view.staff.center_y(edge)).0;
    let mut out = Vec::new();
    for leaves in [false, true] {
        let mut done: Vec<usize> = Vec::new();
        let order: Vec<usize> = if leaves {
            (0..chords.len()).rev().collect()
        } else {
            (0..chords.len()).collect()
        };
        for i in order {
            let chord = &chords[i];
            // The outermost chord of each voice
            if chord.grace || done.contains(&chord.voice) {
                continue;
            }
            done.push(chord.voice);
            let far = if leaves {
                edge - chord.x > REACH * s
            } else {
                chord.x > view.geometry.left_edge() + FIRST * s
            };
            if far {
                continue;
            }
            for &h in &chord.heads {
                if let Some((score, above, arc)) = half_tie(view, taken, heads[h].view, leaves.then_some(edge)) {
                    let (from, to) = if leaves {
                        (End::Chord(i), End::Open)
                    } else {
                        (End::Open, End::Chord(i))
                    };
                    let found = Found {
                        staff,
                        arc,
                        from,
                        to,
                        cost: (1.3 - score).max(0.0),
                        above,
                        dashed: false,
                    };
                    out.push((found, h));
                }
            }
        }
    }
    out
}

/// Long ties of old prints that lead into the next line. They are nearly straight and lie between two lines of the staff, which
/// hide the end of them.
fn long_open_ties(
    view: &CleanStaff,
    taken: &Taken,
    staff: usize,
    chords: &[Chord],
    heads: &[NoteHead],
) -> Vec<(Found, usize)> {
    const MIN_LENGTH: f32 = 8.0;
    const START: Range<f32> = 0.3..2.0;
    const MAX_GAP: f32 = 1.2;
    const MAX_JUMP: f32 = 0.3;
    /// Distance from the middle of the head
    const HEIGHT: Range<f32> = 0.3..1.7;
    /// Least share of the way to the end of the staff
    const MIN_SHARE: f32 = 0.55;
    let s = view.spacing;
    let edge = view.staff.x1;
    let edge = view.geometry.from_page(edge, view.staff.center_y(edge)).0;
    let Some(last) = chords.last().filter(|c| !c.grace && edge - c.x > MIN_LENGTH * s) else {
        return Vec::new();
    };
    let mut pieces = strokes(view, taken);
    pieces.sort_by(|a, b| a.first().0.total_cmp(&b.first().0));
    let mut out = Vec::new();
    for (&h, side) in last.heads.iter().flat_map(|h| [(h, -1.0f32), (h, 1.0)]) {
        let (x, y) = heads[h].view;
        let near = |p: &(f32, f32)| HEIGHT.contains(&(side * (p.1 - y) / s));
        let mut arc: Option<Stroke> = None;
        for piece in pieces.iter().filter(|p| p.points.iter().all(near)) {
            match &mut arc {
                None if START.contains(&((piece.first().0 - x) / s)) => arc = Some(piece.clone()),
                Some(arc) => {
                    let ((x0, y0), (x1, y1)) = (arc.last(), piece.first());
                    if (0.0..MAX_GAP * s).contains(&(x1 - x0)) && (y1 - y0).abs() < MAX_JUMP * s {
                        arc.points.extend(&piece.points);
                    }
                }
                None => {}
            }
        }
        // It moves away from the head.
        let bent = |a: &Stroke| side * (a.middle().1 - a.first().1) > 0.1 * s;
        let long = |a: &Stroke| {
            let length = a.last().0 - a.first().0;
            length > MIN_LENGTH * s && a.points.len() as f32 > 0.8 * length && length > MIN_SHARE * (edge - x)
        };
        if let Some(arc) = arc.filter(|a| bent(a) && long(a)) {
            let found = Found {
                staff,
                arc,
                from: End::Chord(chords.len() - 1),
                to: End::Open,
                cost: 0.5,
                above: side < 0.0,
                dashed: false,
            };
            out.push((found, h));
        }
    }
    out
}

/// The clearest arc that begins at a head and ends at the edge of the staff, or that comes from the left and ends at the
/// head.
fn half_tie(view: &CleanStaff, taken: &Taken, head: (f32, f32), edge: Option<f32>) -> Option<(f32, bool, Stroke)> {
    const MIN_DARK: f32 = 0.85;
    const MIN_SEEN: f32 = 0.5;
    const MAX_BESIDE: f32 = 0.25;
    let s = view.spacing;
    let ink = |x: f32, y: f32| {
        let (x, y) = (x as i32, y as i32);
        let inside = x >= 0 && y >= 0 && x < view.cover.width() as i32 && y < view.cover.height() as i32;
        (inside && view.cover.known(y as usize)).then(|| view.cover.at(x as usize, y as usize))
    };
    let mut best: Option<(f32, bool, Stroke)> = None;
    for side in [-1.0f32, 1.0] {
        for i in 0..5 * 8 * 9 * 6 {
            let near = (0.1 + 0.25 * (i % 5) as f32) * s;
            let length = (1.3 + 0.35 * (i / 5 % 8) as f32) * s;
            let start = (0.3 + 0.15 * (i / 40 % 9) as f32) * s;
            let belly = (0.22 + 0.11 * (i / 360) as f32) * s;
            if start < 0.6 * s && near < 0.6 * s {
                continue;
            }
            let (from, to) = match edge {
                Some(_) => (head.0 + near, head.0 + near + length),
                None => (head.0 - near - length, head.0 - near),
            };
            if edge.is_some_and(|x| !(x - 1.2 * s..x + 0.1 * s).contains(&to)) {
                continue;
            }
            let n = length as usize;
            let point = |k: usize| {
                let t = (k as f32 + 0.5) / n as f32;
                let high = (1.0 - (2.0 * t - 1.0).powi(2)).powf(0.8);
                (from + t * (to - from), head.1 + side * (start + belly * high))
            };
            let max_white = (1.0 - MIN_DARK) * n as f32 + 0.01;
            let (mut seen, mut dark, mut beside) = (0.0, 0.0, 0.0);
            for (x, y) in (0..n).map(point) {
                if seen - dark > max_white {
                    break;
                }
                let Some(c) = ink(x, y).filter(|_| !taken.contains((x, y))) else {
                    continue;
                };
                seen += 1.0;
                dark += c.max(ink(x, y - 1.0).unwrap_or(c).min(ink(x, y + 1.0).unwrap_or(c)));
                let clear = |d: f32| ink(x, y + d).filter(|_| !taken.contains((x, y + d))).unwrap_or(0.0);
                beside += clear(-0.35 * s).max(clear(0.35 * s));
            }
            if seen - dark > max_white || seen < MIN_SEEN * n as f32 {
                continue;
            }
            let score = dark / seen - 0.5 * beside / seen + 0.1 * seen / n as f32;
            let clear = dark / seen >= MIN_DARK && beside / seen < MAX_BESIDE;
            if clear && best.as_ref().is_none_or(|b| score > b.0) {
                best = Some((
                    score,
                    side < 0.0,
                    Stroke {
                        points: (0..n).map(point).collect(),
                    },
                ));
            }
        }
    }
    best
}

/// The end of a tie from the line before that is so short that it is only a mark before its note
fn stub(view: &CleanStaff, head: (f32, f32), above: bool) -> Option<Stroke> {
    /// Distance from the middle of the head, to the left and to the side of the tie
    const BEFORE: Range<f32> = 0.8..2.6;
    const HEIGHT: Range<f32> = 0.0..1.2;
    const LENGTH: Range<f32> = 0.5..1.5;
    const MAX_THICK: f32 = 0.5;
    /// Paper to the left of it
    const GAP: f32 = 0.4;
    let (s, side) = (view.spacing, if above { -1.0 } else { 1.0 });
    let rows = (HEIGHT.start * s) as i32..=(HEIGHT.end * s) as i32;
    let center = |x: i32| {
        let ink = |y: f32| {
            let inside = x >= 0 && (x as usize) < view.cover.width() && y >= 0.0 && (y as usize) < view.cover.height();
            if inside && view.cover.known(y as usize) {
                view.cover.at(x as usize, y as usize)
            } else {
                0.0
            }
        };
        let all = rows
            .clone()
            .map(|d| (head.1 + side * d as f32, ink(head.1 + side * d as f32)));
        let dark: Vec<(f32, f32)> = all.filter(|p| p.1 >= INK).collect();
        let weight: f32 = dark.iter().map(|p| p.1).sum();
        let whole = dark.windows(2).all(|w| (w[1].0 - w[0].0).abs() < 1.5);
        (weight > 0.0 && whole && weight < MAX_THICK * s).then(|| {
            (
                x as f32 + 0.5,
                dark.iter().map(|p| p.0 * p.1).sum::<f32>() / weight + 0.5,
            )
        })
    };
    let from = (head.0 - (BEFORE.end + GAP) * s) as i32;
    let columns: Vec<Option<(f32, f32)>> = (from..(head.0 - BEFORE.start * s) as i32).map(center).collect();
    // The last one, with paper before it
    let end = columns.iter().rposition(|c| c.is_some())?;
    let start = columns[..end].iter().rposition(|c| c.is_none())? + 1;
    let free = start >= (GAP * s) as usize && columns[start - (GAP * s) as usize..start].iter().all(|c| c.is_none());
    let length = (end - start) as f32 / s;
    (free && LENGTH.contains(&length)).then(|| Stroke {
        points: columns[start..=end].iter().flatten().copied().collect(),
    })
}

/// The systems of the page, the staff of each line of the score in them, and the barlines
struct Lines<'a> {
    systems: &'a [System],
    lines: &'a [Vec<Option<usize>>],
    barlines: &'a [Barline],
}

/// Can the music before the first note of a system be elsewhere than in the system before it? So it is at the top of the page and
/// behind a repeat or the end of a part, because second endings and codas follow a jump.
fn behind_jump(systems: &[System], barlines: &[Barline], i: usize) -> bool {
    let Some(before) = i.checked_sub(1) else {
        return true;
    };
    let last = |staff: usize| barlines.iter().rfind(|b| b.staff == staff).map(|b| b.kind);
    let ends = |staff: usize| matches!(last(staff), Some(BarlineKind::RepeatEnd | BarlineKind::Final));
    systems[before].staves.clone().all(ends)
}

/// Of the short halves of ties, those that have their other half: in the line before or after, or possibly on another page.
/// A half alone can be anything.
fn matching(
    halves: Vec<(Found, usize)>,
    found: &[Found],
    page: &Lines,
    views: &[CleanStaff],
    chords: &[Vec<Chord>],
    heads: &[NoteHead],
) -> Vec<Found> {
    let &Lines {
        systems,
        lines,
        barlines,
    } = page;
    let line = |staff: usize| {
        let i = systems.iter().position(|s| s.staves.contains(&staff))?;
        Some((i, lines[i].iter().position(|&s| s == Some(staff))?))
    };
    let other_staff = |f: &Found| {
        let (i, k) = line(f.staff)?;
        let i = if f.to == End::Open { i + 1 } else { i.checked_sub(1)? };
        *lines.get(i)?.get(k)?
    };
    let on_edge = |f: &Found| {
        let i = systems.iter().position(|s| s.staves.contains(&f.staff));
        i.is_some_and(|i| {
            if f.to == End::Open {
                i + 1 == systems.len()
            } else {
                behind_jump(systems, barlines, i)
            }
        })
    };
    let end = |f: &Found| if f.to == End::Open { f.from } else { f.to };
    let ends_at = |f: &Found, step: i32| {
        let End::Chord(i) = end(f) else { return false };
        chords[f.staff][i].heads.iter().any(|&h| heads[h].step == step)
    };
    let is_known = |f: &Found| {
        let open =
            |o: &&Found| (o.to == End::Open) == (f.to == End::Open) && (o.from == End::Open) == (f.from == End::Open);
        let same = |o: &Found| o.staff == f.staff && overlap(&o.arc, &f.arc, views[f.staff].spacing);
        found
            .iter()
            .filter(open)
            .any(|o| same(o) || o.staff == f.staff && end(o) == end(f) && o.above == f.above)
            || found.iter().any(same)
    };
    let has_other = |(f, h): &(Found, usize)| {
        let Some(staff) = other_staff(f).filter(|_| !on_edge(f)) else {
            return on_edge(f);
        };
        let step = heads[*h].step;
        let opposite = |o: &Found| o.staff == staff && o.above == f.above && (o.to == End::Open) != (f.to == End::Open);
        let half = |o: &(Found, usize)| opposite(&o.0) && heads[o.1].step == step;
        let long = |o: &Found| (o.from == End::Open || o.to == End::Open) && opposite(o) && ends_at(o, step);
        halves.iter().any(half) || found.iter().any(long)
    };
    let good = halves.iter().filter(|h| !is_known(&h.0) && has_other(h));
    good.map(|h| h.0.clone()).collect()
}

/// End of an arc: a chord of the staff, or the line break.
#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    Chord(usize),
    Open,
}

/// Arc with the notes it connects.
#[derive(Clone)]
struct Found {
    staff: usize,
    arc: Stroke,
    from: End,
    to: End,
    cost: f32,
    above: bool,
    dashed: bool,
}

/// Is this a single long curve? Two neighboring ones come back to their ends in between.
fn is_one_bow(a: &Stroke, s: f32) -> bool {
    const MIN_LENGTH: f32 = 10.0;
    let (p, q) = (a.first(), a.last());
    let away = |r: &(f32, f32)| r.1 - (p.1 + (q.1 - p.1) * (r.0 - p.0) / (q.0 - p.0));
    let middle = a.points.iter().filter(|r| {
        let t = (r.0 - p.0) / (q.0 - p.0);
        (0.15..0.85).contains(&t)
    });
    let least = middle.map(|r| away(r) * a.arch().signum()).fold(f32::MAX, f32::min);
    q.0 - p.0 > MIN_LENGTH * s && long_and_whole(a, s) && least > 0.3 * a.arch().abs()
}

/// A long clear curve that is printed far from its notes, because there are words or other marks in between.
fn far_slur(view: &CleanStaff, staff: usize, chords: &[Chord], arc: &Stroke) -> Option<Found> {
    const MIN_LENGTH: f32 = 10.0;
    /// In staff spacings
    const STEPS: [f32; 5] = [1.5, 3.0, 4.5, 6.0, 7.5];
    let s = view.spacing;
    if arc.last().0 - arc.first().0 < MIN_LENGTH * s || !long_and_whole(arc, s) || arc.one_sided() < 0.95 {
        return None;
    }
    // Along the staff, it is the rest of a line.
    let middle = arc.middle().1;
    if (view.geometry.line_y(0) - s..view.geometry.line_y(LINES - 1) + s).contains(&middle) {
        return None;
    }
    let nearer = |step: f32| {
        let shift = -arc.arch().signum() * step * s;
        let points = arc.points.iter().map(|p| (p.0, p.1 + shift)).collect();
        let found = connect(view, staff, chords, Stroke { points }, true, true)?;
        (found.cost <= MAX_COST).then(|| Found {
            arc: arc.clone(),
            cost: MAX_COST,
            ..found
        })
    };
    STEPS.into_iter().find_map(nearer)
}

/// Two chords can be joined by several curves at the same side. The outermost one belongs to the outermost notes, and the
/// next ones to those further inwards.
fn separate(curves: &mut [Curve], views: &[CleanStaff], heads: &[NoteHead], chords: &[Vec<Chord>]) {
    /// Least distance between two of them in staff spacings. Closer ones are found twice.
    const APART: f32 = 0.35;
    let chord = |h: usize| chords[heads[h].staff].iter().find(|c| c.heads.contains(&h));
    for i in 0..curves.len() {
        let inner = |a: &Curve, b: &Curve| {
            let (x, y) = a.middle();
            let (s, d) = (views[a.staff].staff.spacing_at(x), y - b.middle().1);
            a.above == b.above && (if a.above { d } else { -d }) > APART * s
        };
        let same = |a: &Curve, b: &Curve| a.kind == b.kind && a.from == b.from && a.to == b.to;
        while let Some(outer) = curves.iter().find(|o| same(o, &curves[i]) && inner(&curves[i], o)) {
            let (Some(first), Some(last)) = (chord(outer.from), chord(outer.to)) else {
                break;
            };
            let next = |c: &Chord, h: usize| {
                let k = c.heads.iter().position(|&o| o == h)?;
                c.heads
                    .get(if outer.above { k.checked_sub(1)? } else { k + 1 })
                    .copied()
            };
            let tie = curves[i].kind == CurveKind::Tie;
            let used = |a: usize, b: usize| {
                curves
                    .iter()
                    .any(|c| c.kind == curves[i].kind && c.from == a && c.to == b)
            };
            let mut from = next(first, outer.from);
            let pair = loop {
                let Some(a) = from else { break None };
                let to = if tie {
                    last.heads.iter().copied().find(|&b| heads[b].step == heads[a].step)
                } else {
                    next(last, outer.to)
                };
                match to {
                    Some(b) if !used(a, b) => break Some((a, b)),
                    None if !tie => break None,
                    _ => from = next(first, a),
                }
            };
            let Some((a, b)) = pair else { break };
            (curves[i].from, curves[i].to) = (a, b);
        }
    }
}

/// Finds ties and slurs. The heads have to be final, since the curves refer to them by index.
pub fn detect_curves(
    views: &[CleanStaff],
    systems: &[System],
    heads: &[NoteHead],
    known: &Known,
    hairpins: &[Hairpin],
    rhythm: &Rhythm,
) -> (Vec<Curve>, Vec<OpenCurve>) {
    let (mut curves, mut open) = curves_in(views, systems, heads, known, hairpins, rhythm);
    let drawn = |views: &[CleanStaff], c: &Curve| -> Vec<Vec<(f32, f32)>> {
        let part = |part: &Vec<(f32, f32)>| redrawn(&views[staff_of(views, systems, heads, c, part)], part);
        c.parts.iter().map(part).collect()
    };
    curves.iter_mut().for_each(|c| c.parts = drawn(views, c));
    open.iter_mut()
        .for_each(|c| c.points = redrawn(&views[c.staff], &c.points));
    if views.iter().any(|v| v.written) {
        return (curves, open);
    }
    let clear: Vec<Option<CleanStaff>> = views.iter().map(CleanStaff::beside_lines).collect();
    if clear.iter().any(Option::is_some) {
        // What shows only on the edges of the lines can also be a line that is not level, so that it only adds something.
        let clear: Vec<CleanStaff> = clear
            .into_iter()
            .zip(views)
            .map(|(c, v)| c.unwrap_or_else(|| v.clone()))
            .collect();
        for curve in curves_in(&clear, systems, heads, known, hairpins, rhythm).0 {
            let s = views[curve.staff].staff.spacing_at(curve.middle().0);
            let ends = [curve.from, curve.to].map(|h| (heads[h].x, heads[h].y));
            let parts = drawn(&clear, &curve);
            add_or_complete(&mut curves, curve, parts, ends, s);
        }
        curves.sort_by_key(|c| (c.from, c.to));
    }
    (curves, open)
}

/// Staff of a part of a curve: over a line break, each part belongs to its own line.
fn staff_of(views: &[CleanStaff], systems: &[System], heads: &[NoteHead], c: &Curve, part: &[(f32, f32)]) -> usize {
    let staves = [c.staff, heads[c.to].staff];
    let one_line = systems.iter().any(|y| staves.iter().all(|i| y.staves.contains(i)));
    let (x, y) = part[part.len() / 2];
    let far = |i: usize| (views[i].staff.center_y(x) - y).abs();
    staves[(!one_line && far(staves[1]) < far(staves[0])) as usize]
}

/// Draws the curves up to the ends of their ink. Only the drawing changes, and not that of curves that are not
/// printed.
pub(crate) fn complete(
    views: &[CleanStaff],
    systems: &[System],
    heads: &[NoteHead],
    signs: &[Accidental],
    curves: &mut Vec<Curve>,
    open: &mut [OpenCurve],
) {
    if views.iter().any(|v| v.written) {
        return;
    }
    let complete = |staff: usize, points: &mut Vec<(f32, f32)>, dashed: bool| {
        let view = &views[staff];
        let part = in_view(view, points);
        let near = heads_near(view, staff, heads, [part[0].0, part[part.len() - 1].0]);
        let dots = dots_near(view, staff, heads, [part[0], part[part.len() - 1]]);
        let grown = grown(view, &part, &near, &dots);
        let mut whole = grown.clone().unwrap_or(part);
        let signs: Vec<[f32; 4]> = signs.iter().filter(|a| a.staff == staff).map(|a| a.view).collect();
        let tips = !dashed && tips_behind_lines(view, &near, &signs, &mut whole);
        let mut smooth = (!dashed).then(|| smoothed(view, &whole, &near, &signs)).flatten();
        if !dashed {
            let found = lengthened(view, smooth.as_ref().unwrap_or(&whole), &near, &dots, &signs);
            smooth = found.or(smooth);
        }
        let changed = tips || grown.is_some() || smooth.is_some();
        if let Some(smooth) = smooth {
            whole = some(&dense(&smooth), whole[whole.len() / 2].0, view.spacing);
        }
        if changed {
            *points = whole.iter().map(|p| view.geometry.to_page(p.0, p.1)).collect();
        }
    };
    let by_hand = |c: &Curve| c.manual && c.parts == drawn(views, &heads[c.from], &heads[c.to], c.above);
    for c in curves.iter_mut().filter(|c| !by_hand(c)) {
        cut_behind_notes(c, heads, views[c.staff].staff.spacing_at(heads[c.to].x));
        let staves: Vec<usize> = c.parts.iter().map(|p| staff_of(views, systems, heads, c, p)).collect();
        staves
            .into_iter()
            .zip(&mut c.parts)
            .for_each(|(staff, part)| complete(staff, part, c.dashed));
    }
    open.iter_mut().for_each(|c| complete(c.staff, &mut c.points, false));
    join_halves(views, heads, curves);
    cut_at_common_note(views, heads, curves);
}

/// A tie ends at its notes: what goes on far behind them is a staff line.
fn cut_behind_notes(c: &mut Curve, heads: &[NoteHead], s: f32) {
    /// How far a tie can go past the middle of a note, and where a longer one is cut in front of it, in staff spacings
    const BEHIND: f32 = 1.0;
    const BESIDE: f32 = 0.6;
    if c.kind != CurveKind::Tie {
        return;
    }
    let (from, to) = (heads[c.from].x, heads[c.to].x);
    let last = c.parts.len() - 1;
    let keep = |part: &mut Vec<(f32, f32)>, inside: &dyn Fn(f32) -> bool| {
        if part.iter().filter(|p| inside(p.0)).count() > 2 {
            part.retain(|p| inside(p.0));
        }
    };
    if c.parts[0].first().is_some_and(|p| p.0 < from - BEHIND * s) {
        keep(&mut c.parts[0], &|x| x >= from + BESIDE * s);
    }
    if c.parts[last].last().is_some_and(|p| p.0 > to + BEHIND * s) {
        keep(&mut c.parts[last], &|x| x <= to - BESIDE * s);
    }
}

/// How far a curve comes back between two places that are farther out
fn dent(a: &Stroke) -> f32 {
    let (p, q) = (a.first(), a.last());
    let side = a.arch().signum();
    let away = |r: &(f32, f32)| side * (r.1 - p.1 - (q.1 - p.1) * (r.0 - p.0) / (q.0 - p.0).max(1.0));
    let heights: Vec<f32> = a.points.iter().map(away).collect();
    let most = |h: &[f32]| h.iter().copied().fold(f32::MIN, f32::max);
    (0..heights.len())
        .map(|i| most(&heights[..=i]).min(most(&heights[i..])) - heights[i])
        .fold(0.0, f32::max)
}

/// Joins two curves that meet at a note and are drawn along the same ink for some way there: what crosses or touches a single
/// curve has cut it. Two real ones come back to the note, so that there is a dent where one of them was followed too far.
fn join_halves(views: &[CleanStaff], heads: &[NoteHead], curves: &mut Vec<Curve>) {
    /// Least length of the way, and how far they can be apart there, in staff spacings
    const SHARED: f32 = 1.5;
    const PLAY: f32 = 0.15;
    /// Deepest dent in the whole one, in staff spacings
    const DENT: f32 = 0.08;
    let whole = |a: &Curve, b: &Curve| {
        let end = a.parts[0][a.parts[0].len() - 1].0;
        let rest = b.parts[0].iter().filter(|p| p.0 > end);
        Stroke {
            points: a.parts[0].iter().chain(rest).copied().collect(),
        }
    };
    let spacing = |c: &Curve| views[c.staff].staff.spacing_at(heads[c.to].x);
    let halves = |a: &Curve, b: &Curve| {
        let ([p], [q]) = (&a.parts[..], &b.parts[..]) else {
            return false;
        };
        let s = spacing(a);
        let (from, to) = (q[0].0, p[p.len() - 1].0);
        let shared: Vec<(f32, f32)> = p.iter().filter(|p| p.0 >= from).copied().collect();
        (a.staff, a.above) == (b.staff, b.above)
            && !(a.manual || b.manual || a.dashed || b.dashed)
            && (heads[a.to].x - heads[b.from].x).abs() < s
            && p[0].0 < from
            && to < q[q.len() - 1].0
            && to - from >= SHARED * s
            && all_along(q, &shared, PLAY * s)
            && dent(&whole(a, b)) <= DENT * s
    };
    while let Some((i, j)) = (0..curves.len())
        .flat_map(|i| (0..curves.len()).map(move |j| (i, j)))
        .find(|&(i, j)| i != j && halves(&curves[i], &curves[j]))
    {
        let b = curves[j].clone();
        let a = &mut curves[i];
        a.parts = vec![whole(a, &b).points];
        a.to = b.to;
        a.kind = CurveKind::Slur;
        a.score = a.score.min(b.score);
        curves.remove(j);
    }
}

/// The height of a line through these places
fn height_at(places: &[(f32, f32)], x: f32) -> f32 {
    let k = places
        .windows(2)
        .find(|w| x <= w[1].0)
        .unwrap_or(&places[places.len() - 2..]);
    k[0].1 + (x - k[0].0) / (k[1].0 - k[0].0) * (k[1].1 - k[0].1)
}

/// Ends the drawing of a curve at its note if it was followed from there into the next one, and the other way round.
fn cut_at_common_note(views: &[CleanStaff], heads: &[NoteHead], curves: &mut [Curve]) {
    /// Least way beyond the note, and how far both are apart there, in staff spacings
    const BEYOND: f32 = 0.5;
    const PLAY: f32 = 0.15;
    /// Where the next one is reached, compared with the note
    const NEAR: f32 = 1.0;
    let on = |line: &[(f32, f32)], p: &(f32, f32), s: f32| {
        let inside = line[0].0 <= p.0 && p.0 <= line[line.len() - 1].0;
        inside && (height_at(line, p.0) - p.1).abs() <= PLAY * s
    };
    let count = curves.len();
    for (i, j) in (0..count).flat_map(|i| (0..count).map(move |j| (i, j))) {
        let (a, b) = (&curves[i], &curves[j]);
        let (x, next) = (heads[a.to].x, heads[b.from].x);
        let s = views[heads[a.to].staff].staff.spacing_at(x);
        let meet = heads[a.to].staff == heads[b.from].staff && (x - next).abs() < s && a.above == b.above;
        if i == j || !meet || a.manual || b.manual {
            continue;
        }
        let (p, q) = (&a.parts[a.parts.len() - 1], &b.parts[0]);
        let (first, last) = (q[0].0, p[p.len() - 1].0);
        // The first place from which on the curve lies on the next one, and the last one up to which that one lies on it
        let from = p.iter().rposition(|k| !on(q, k, s)).map_or(0, |k| k + 1);
        let to = q.iter().position(|k| !on(p, k, s)).unwrap_or(q.len());
        let ends_late = last > x + BEYOND * s && from > 1 && from < p.len() && (p[from].0 - x).abs() < NEAR * s;
        let begins_early =
            first < next - BEYOND * s && to > 0 && to + 1 < q.len() && (q[to - 1].0 - next).abs() < NEAR * s;
        if ends_late {
            if let Some(part) = curves[i].parts.last_mut() {
                part.truncate(from + 1);
            }
        } else if begins_early {
            curves[j].parts[0].drain(..to - 1);
        }
    }
}

/// Adds a curve that was found on the edges of the staff lines if it is a clear bow and nothing else is there, or takes its place
/// for a shorter part of it. A new one has to be a bow where it was found, since `drawn` can have moved to other ink nearby.
/// `ends`: places of its notes
fn add_or_complete(curves: &mut Vec<Curve>, found: Curve, drawn: Vec<Vec<(f32, f32)>>, ends: [(f32, f32); 2], s: f32) {
    const MIN_ARCH: f32 = 0.35;
    const ROUGH: f32 = 0.1;
    /// So much longer it has to be to belong to other notes than the known part.
    const LONGER: f32 = 0.5;
    const PLAY: f32 = 0.3;
    const SAME: f32 = 0.7;
    let smooth = |part: &Vec<(f32, f32)>| part.len() < 3 || parabola(part, part[0].0).1 <= ROUGH * s;
    let points = found.parts[0].clone();
    let is_bow = smooth(&points);
    let arch = Stroke { points }.arch();
    let new = Curve { parts: drawn, ..found };
    let sides = |c: &Curve| c.parts.iter().map(|p| (p[0].0, p[p.len() - 1].0)).collect::<Vec<_>>();
    let width = |c: &Curve| sides(c).iter().map(|e| e.1 - e.0).sum::<f32>();
    let same = |c: &&mut Curve| (c.from, c.to, c.kind, c.above) == (new.from, new.to, new.kind, new.above);
    let mut known = curves.iter_mut().filter(same).peekable();
    if known.peek().is_some() {
        // Beyond its note, it follows something else.
        let (first, last) = (
            new.parts[0][0].1,
            new.parts[new.parts.len() - 1].last().map_or(0.0, |p| p.1),
        );
        let beyond = [first - ends[0].1, last - ends[1].1]
            .iter()
            .any(|&d| if new.above { d > 0.0 } else { d < 0.0 });
        for c in known {
            let along = c.parts.len() == new.parts.len()
                && c.parts.iter().zip(&new.parts).all(|(old, new)| goes_along(new, old, s));
            if along && !beyond && width(&new) >= width(c) && new.parts.iter().all(smooth) {
                c.parts = new.parts;
                break;
            }
        }
        return;
    }
    if new.parts.len() != 1 || new.dashed {
        return;
    }
    let arc = Stroke {
        points: new.parts[0].clone(),
    };
    let (a, b) = (arc.first().0, arc.last().0);
    // Only half of a curve, which leads to a note in another line
    if !(ends[0].0..ends[1].0).contains(&((a + b) / 2.0)) {
        return;
    }
    let near = |c: &Curve| {
        let close = |p: &(f32, f32)| {
            arc.points
                .iter()
                .any(|q| (p.0 - q.0).abs() < 0.3 * s && (p.1 - q.1).abs() < 0.6 * s)
        };
        c.from == new.from && c.to == new.to || c.parts.iter().flatten().any(close)
    };
    let others: Vec<usize> = (0..curves.len()).filter(|&i| near(&curves[i])).collect();
    // The notes of a chord are tied together, so that a flat tie is one as well beside another.
    let beside = |c: &Curve| {
        let along = |e: &(f32, f32)| (e.0 - a).abs().max((e.1 - b).abs()) < SAME * s;
        c.kind == CurveKind::Tie && c.staff == new.staff && sides(c).iter().any(along)
    };
    let confirmed = new.kind == CurveKind::Tie && curves.iter().any(beside);
    if arch.abs() < MIN_ARCH * s && !confirmed || !is_bow {
        return;
    }
    match others[..] {
        [] => curves.push(new),
        [i] => {
            let c = &curves[i];
            let (left, right) = sides(c)[0];
            let covers = c.parts.len() == 1 && a <= left + PLAY * s && b >= right - PLAY * s;
            let shared = (c.from == new.from) != (c.to == new.to) && c.above == new.above;
            if covers && shared && b - a >= width(c) + LONGER * s {
                curves[i] = new;
            }
        }
        _ => {}
    }
}

/// Is this slur between notes of two staves, or above a group of the staff below, the same print as a curve that was found in the
/// view of another staff, but with other notes?
fn is_same_print(wide: &Curve, other: &Curve, s: f32) -> bool {
    let whole = wide.parts.len() == 1 && other.parts.len() == 1;
    let differ = wide.staff != other.staff && (wide.from, wide.to) != (other.from, other.to);
    whole && differ && wide.above == other.above && goes_along(&wide.parts[0], &other.parts[0], s)
}

/// Does nearly all of the known part of a curve lie on this one?
fn goes_along(new: &[(f32, f32)], old: &[(f32, f32)], s: f32) -> bool {
    const PLAY: f32 = 0.12;
    all_along(new, old, PLAY * s)
}

/// Is nearly all of the second line so close to the first one?
fn all_along(new: &[(f32, f32)], old: &[(f32, f32)], play: f32) -> bool {
    const SHARE: f32 = 0.8;
    let height = |x: f32| {
        let w = new.windows(2).find(|w| w[0].0 <= x && x <= w[1].0)?;
        let t = (x - w[0].0) / (w[1].0 - w[0].0).max(0.01);
        Some(w[0].1 + t * (w[1].1 - w[0].1))
    };
    let on = |p: &&(f32, f32)| height(p.0).is_some_and(|y| (y - p.1).abs() <= play);
    old.iter().filter(on).count() as f32 >= SHARE * old.len() as f32
}

/// See [`detect_curves`]
fn curves_in(
    views: &[CleanStaff],
    systems: &[System],
    heads: &[NoteHead],
    known: &Known,
    hairpins: &[Hairpin],
    rhythm: &Rhythm,
) -> (Vec<Curve>, Vec<OpenCurve>) {
    let all: Vec<Vec<Chord>> = (0..views.len())
        .map(|i| chords(&views[i], i, heads, &known.rests, rhythm.length_at(i).unwrap_or(WHOLE)))
        .collect();
    let beams: Vec<Beam> = all.iter().zip(views).flat_map(|(c, v)| beams(c, v)).collect();
    let mut found = Vec::new();
    let mut short = Vec::new();
    let (mut wide, mut lined) = (Vec::new(), Vec::new());
    let mut dashed = Vec::new();
    let (mut halves, mut far) = (Vec::new(), Vec::new());
    let mut crossing = Vec::new();
    for (staff, view) in views.iter().enumerate() {
        let mut taken = Taken::new(views, staff, heads, known, hairpins);
        taken.beams = groups(&all[staff])
            .iter()
            .filter_map(|g| all[staff][g[0]].tip.zip(all[staff][g[g.len() - 1]].tip))
            .map(|(a, b)| [a, b])
            .collect();
        let ties = ties(view, &taken, staff, &all[staff], heads);
        taken.ties.extend(ties.iter().map(|t| t.0.arc.clone()));
        short.extend(ties);
        let is_tie = |f: &Found| match (f.from, f.to) {
            (End::Chord(i), End::Chord(j)) => tied(views, heads, &all, f, f, (i, j), known.old).is_some(),
            _ => false,
        };
        let is_flat = |a: &Stroke, s: f32| {
            let length = a.last().0 - a.first().0;
            let flat = if long_and_whole(a, s) { LONG_ARCH } else { FLAT };
            known.old
                && !at_grace(a, &taken, s)
                && a.arch().abs() < (MIN_ARCH.0 * s).max((MIN_ARCH.1 * length).min(flat * s))
        };
        let all_arcs = arcs(view, &taken);
        if known.old {
            let lost = all_arcs
                .iter()
                .filter(|a| connect(view, staff, &all[staff], (*a).clone(), true, true).is_none());
            let below = systems
                .iter()
                .any(|y| y.staves.contains(&staff) && y.staves.contains(&(staff + 1)));
            wide.extend(
                lost.clone()
                    .filter(|_| below)
                    .filter_map(|a| over_two_staves(views, &all, staff, a)),
            );
            far.extend(lost.clone().filter_map(|a| far_slur(view, staff, &all[staff], a)));
            lined.extend(ties_on_line(view, staff, &all[staff], heads));
        }
        if !known.old
            && !view.written
            && (systems.iter()).any(|y| y.staves.contains(&staff) && y.staves.contains(&(staff + 1)))
        {
            for arc in &all_arcs {
                if let Some((from, to)) = out_of_staff_below(views, &all, staff, arc)
                    && let Some(&to) = all[staff][to].heads.last()
                {
                    wide.push(crossing_slur(staff, from, to, vec![on_page(view, arc)]));
                    continue;
                }
                let Some((from, to)) = into_staff_below(views, &all, staff, arc) else {
                    continue;
                };
                match from {
                    End::Open => crossing.push((staff, arc.clone(), to)),
                    End::Chord(i) => {
                        let from = *all[staff][i].heads.last().unwrap_or(&to);
                        wide.push(crossing_slur(staff, from, to, vec![on_page(view, arc)]));
                    }
                }
            }
        }
        // How bent an uncertain one has to be: long ones are flat, but without the gaps of a line
        // through letters.
        let bend = |a: &Stroke| {
            if known.old && long_and_whole(a, view.spacing) {
                LONG_ARCH
            } else {
                0.4
            }
        };
        let joined = |a: Stroke| {
            let whole = known.old || at_grace(&a, &taken, view.spacing);
            let found = connect(view, staff, &all[staff], a, known.old, whole)?;
            Some(from_note_beside(found, &all[staff], heads, view.spacing))
        };
        let (mut led, mut lost) = (Vec::new(), Vec::new());
        for a in all_arcs {
            match joined(a.clone()) {
                Some(f) => led.push(f),
                None => lost.push(a),
            }
        }
        if known.old || view.written {
            lost.clear();
        }
        let mut own: Vec<Found> = led
            .into_iter()
            .map(|f| completed(f, &lost, &joined, view.spacing))
            .filter(|f| {
                let bent = f.arc.arch().abs() > bend(&f.arc) * view.spacing;
                f.cost <= MAX_COST || view.written || bent || is_tie(f)
            })
            // Only one end of a curve from another page tells that it is one. That end has to be close to its note.
            .filter(|f| {
                let open = f.from == End::Open || f.to == End::Open;
                let short = f.arc.last().0 - f.arc.first().0 < 5.0 * view.spacing;
                !(known.old && open && short) || f.cost <= MAX_OPEN_COST
            })
            .filter(|f| !is_flat(&f.arc, view.spacing) || taken.over_beam(&f.arc, view.spacing) || is_tie(f))
            .collect();
        if view.written {
            let short = short_slurs(view, &taken, staff, &all[staff]);
            let new = |f: &Found| !own.iter().any(|o| overlap(&f.arc, &o.arc, view.spacing));
            let short: Vec<Found> = short.into_iter().filter(new).collect();
            own.extend(short);
        }
        if !view.written && !known.old && !view.is_coarse() {
            // Short slurs that lie on a staff line for the most part
            let short = short_slurs(view, &taken, staff, &all[staff]);
            let new = |f: &Found| {
                let covered = !own.iter().any(|o| overlap(&f.arc, &o.arc, view.spacing));
                covered && f.cost <= MAX_PRINTED_COST && on_outer_line(view, &f.arc)
            };
            let short: Vec<Found> = short.into_iter().filter(new).collect();
            own.extend(short);
        }
        if view.written || view.is_coarse() || known.old {
            // Slurs of old prints can lie right on a beam, but the beam is straight.
            let s = view.spacing;
            let bent = |a: &Stroke| known.old && a.arch().abs() > 0.35 * s && a.last().0 - a.first().0 > 5.0 * s;
            own.retain(|f| bent(&f.arc) || arch_of_quarters(f, &all[staff], s) || !on_beam(&f.arc, view, &beams));
            let all = own.clone();
            own.retain(|f| !(known.old && is_beam_beside_slur(f, &all, view, &beams)));
        }
        if !view.written && !known.old && !view.is_coarse() {
            own.retain(|f| !within_beam(&f.arc, view, &beams));
        }
        // Brackets and stems are thin enough in a small picture.
        let is_other = |f: &Found| {
            let s = view.spacing;
            view.is_coarse() && (on_bracket(f, &all[staff], heads, s) || among_stems(f, &all[staff], s))
        };
        own.retain(|f| !is_other(f));
        if !view.written && !known.old {
            own.retain(|f| {
                // Hardly anything is left of some ties that lead into the next line, but there are no words between the lines.
                let open = (f.from == End::Open || f.to == End::Open) && is_between_lines(view, &f.arc);
                open || at_grace(&f.arc, &taken, view.spacing) || !is_text(&f.arc, view.spacing)
            });
            own.retain(|f| !has_corner(&f.arc, view.spacing) && !across_letters(&f.arc, view.spacing));
            own.retain(|f| !is_crossbar(view, &f.arc) && !is_part_of_a_circle(view, &all[staff], &f.arc));
        }
        if !view.written && !known.old {
            for (arc, needed) in dashed_arcs(view, &taken) {
                if needed == SPARSE {
                    dashed.extend(around(staff, &all[staff], arc, view.spacing).map(|f| (f, 0)));
                    continue;
                }
                let found = connect(view, staff, &all[staff], arc, false, true);
                dashed.extend(found.map(|f| (Found { dashed: true, ..f }, needed)));
            }
        }
        // In a small picture, a line hides as much as one of an old print does.
        if known.old || view.is_coarse() {
            let s = view.spacing;
            let tie = |f: &Found| lined.iter().any(|t| t.staff == staff && overlap(&t.arc, &f.arc, s));
            let lying = slurs_on_line(view, &taken, staff, &all[staff]);
            for (f, round) in lying.into_iter().filter(|l| !tie(&l.0) && !is_other(&l.0)) {
                // Its own ends are certain if both of them are visible, while the other way of following a curve can lose
                // its way along the line.
                let (a, b) = (f.arc.first().0, f.arc.last().0);
                let same = |o: &Found| {
                    let common = b.min(o.arc.last().0) - a.max(o.arc.first().0);
                    o.above == f.above && common > 0.5 * (b - a) && overlap(&o.arc, &f.arc, s)
                };
                if round && known.old {
                    own.retain(|o| !same(o));
                }
                if !own.iter().any(same) {
                    own.push(f);
                }
            }
        }
        if known.old {
            // The slur of grace notes is on the side of their heads. On the other side there is their beam.
            let along_beam = |f: &Found| {
                let (End::Chord(i), End::Chord(j)) = (f.from, f.to) else {
                    return false;
                };
                let (a, b) = (&all[staff][i], &all[staff][j]);
                a.grace && !b.grace && f.above && a.stem == Some(StemDirection::Up)
            };
            own.retain(|f| !along_beam(f));
            let tied: Vec<&Found> = short.iter().map(|t| &t.0).filter(|t| t.staff == staff).collect();
            own.retain(|f| !tied.iter().any(|t| is_beam_before_tie(f, t, view, &beams)));
            // An open curve below the slur of the same notes is their beam, too.
            let closed: Vec<Found> = own.iter().filter(|f| f.to != End::Open).cloned().collect();
            let middle = |f: &Found| f.arc.middle().1;
            own.retain(|f| {
                let same = |o: &Found| {
                    let common = f.arc.last().0.min(o.arc.last().0) - f.arc.first().0.max(o.arc.first().0);
                    let whole = common > 0.8 * (o.arc.last().0 - o.arc.first().0);
                    whole && o.above == f.above && (middle(o) - middle(f)).abs() < 1.2 * view.spacing
                };
                f.to != End::Open || !closed.iter().any(|o| o.from == f.from && same(o))
            });
            // Only now, because their ends tell that these are curves.
            own.iter_mut().for_each(|f| cut_line_ends(view, &all[staff], f));
        }
        let mut ties: Vec<_> = short.iter().filter(|t| t.0.staff == staff).cloned().collect();
        let certain = ties.len();
        ties_of_partners(view, &all[staff], heads, &own, &mut ties);
        short.extend(ties.drain(certain..));
        if !known.old && !view.written && !view.is_coarse() {
            separate_neighbors(&mut own, &all[staff], view.spacing);
        }
        let graces = grace_slurs(view, &taken, staff, &all[staff], &mut own);
        // A slur from a grace note to a main note of the same pitch as the note before is no tie between these two.
        let slurs = own.iter().chain(&graces);
        let slurs: Vec<&Found> = slurs
            .filter(|f| matches!(f.from, End::Chord(i) if all[staff][i].grace))
            .collect();
        short.retain(|t| t.0.staff != staff || !slurs.iter().any(|f| overlap(&t.0.arc, &f.arc, view.spacing)));
        found.extend(own);
        found.extend(graces);
        if !view.written && !view.is_coarse() {
            halves.extend(open_ties(view, &taken, staff, &all[staff], heads));
            if known.old {
                halves.extend(long_open_ties(view, &taken, staff, &all[staff], heads));
            }
        }
    }
    // Only what no other curve is, in the view of any staff
    for f in far {
        let ends = |f: &Found| {
            let page = |p: (f32, f32)| views[f.staff].geometry.to_page(p.0, p.1);
            [f.arc.first(), f.arc.middle(), f.arc.last()].map(page)
        };
        let new = ends(&f);
        let s = views[f.staff].staff.spacing_at(new[1].0);
        let same = |o: &Found| {
            let o = ends(o);
            o[0].0 < new[2].0 && o[2].0 > new[0].0 && (o[1].1 - new[1].1).abs() < 2.0 * s
        };
        let same_wide = |w: &Curve| {
            let points = || w.parts.iter().flatten();
            let inside = points().filter(|p| (new[0].0..new[2].0).contains(&p.0)).count();
            inside > 0 && (w.middle().1 - new[1].1).abs() < 2.0 * s
        };
        // The outer line of another staff
        let is_line = |v: &CleanStaff| {
            let (x, y) = new[1];
            (v.staff.y_at(-2.0, x) - s..v.staff.y_at(2.0, x) + s).contains(&y)
        };
        if !found.iter().any(same) && !wide.iter().any(same_wide) && !views.iter().any(is_line) {
            found.push(f);
        }
    }
    let lines = Lines {
        systems,
        lines: &lines(systems, &known.clefs, heads),
        barlines: &known.barlines,
    };
    found.extend(matching(halves, &found, &lines, views, &all, heads));
    // Short dashed curves are only certain if the page has longer ones.
    let certain = dashed.iter().filter(|d| d.1 == 0).count();
    let whole: Vec<Found> = dashed.iter().filter(|d| d.1 <= certain).map(|d| d.0.clone()).collect();
    dashed.retain(|(f, needed)| *needed <= certain || *needed == CONTINUED && goes_on(f, &whole, &lines));
    // Their pieces are no curves.
    let piece = |f: &Found, d: &Found| f.staff == d.staff && overlap(&f.arc, &d.arc, views[f.staff].spacing);
    found.retain(|f| !dashed.iter().any(|(d, _)| piece(f, d)));
    found.extend(dashed.into_iter().map(|d| d.0));
    // Between two staves, a curve is visible in both views: it belongs to the closer notes.
    found.sort_by(|a, b| a.cost.total_cmp(&b.cost));
    let mut kept: Vec<Found> = Vec::new();
    for f in found {
        let same = |k: &Found| {
            let middle = |f: &Found| {
                let p = f.arc.points[f.arc.points.len() / 2];
                views[f.staff].geometry.to_page(p.0, p.1)
            };
            let (a, b) = (middle(&f), middle(k));
            let s = views[f.staff].staff.spacing_at(a.0);
            let twin = k.staff != f.staff && (a.0 - b.0).abs() < 2.0 * s && (a.1 - b.1).abs() < 0.8 * s;
            twin || k.staff == f.staff
                && k.above == f.above
                && k.from == f.from
                && k.to == f.to
                && !is_tie_pair(k, &f, view_gap(views, f.staff))
        };
        match kept.iter().position(same) {
            None => kept.push(f),
            Some(k) if kept[k].staff == f.staff => {
                let whole = united(&kept[k].arc, &f.arc, views[f.staff].spacing);
                kept[k].arc = whole.unwrap_or_else(|| kept[k].arc.clone());
            }
            _ => {}
        }
    }
    lined.retain(|t: &LineTie| {
        let same = |k: &Found| k.staff == t.staff && overlap(&k.arc, &t.arc, views[t.staff].spacing);
        !kept.iter().any(same)
    });
    let (mut out, open) = finish(views, &lines, heads, &all, (kept, crossing), known.old);
    for tie in lined {
        // The outer notes come first, unless they are tied already.
        let used = |&(a, b): &(usize, usize)| out.iter().any(|c| c.from == a && c.to == b && c.kind == CurveKind::Tie);
        if let Some(&(from, to)) = tie.pairs.iter().find(|&p| !used(p)) {
            out.push(Curve {
                staff: tie.staff,
                kind: CurveKind::Tie,
                above: tie.above,
                from,
                to,
                parts: vec![on_page(&views[tie.staff], &tie.arc)],
                score: 0.6,
                manual: false,
                dashed: false,
            });
        }
    }
    out.retain(|c| {
        let s = views[c.staff].staff.spacing_at(c.middle().0);
        !wide.iter().any(|w| is_same_print(w, c, s))
    });
    out.extend(wide);
    for (f, from, to) in short {
        let view = &views[f.staff];
        let mut arc = on_ink(view, &f.arc);
        if let Some(better) = followed(view, &arc.points, [from, to].map(|h| heads[h].view)) {
            arc = better;
        }
        out.push(Curve {
            staff: f.staff,
            kind: CurveKind::Tie,
            above: f.above,
            from,
            to,
            parts: vec![on_page(view, &arc)],
            score: 1.0 - f.cost / 2.0,
            manual: false,
            dashed: false,
        });
    }
    if !known.old {
        partner_ties(views, heads, &all, &mut out);
    }
    separate(&mut out, views, heads, &all);
    one_tie_per_voice(&mut out, heads, &|h| views[h.staff].staff.spacing_at(h.x));
    out.sort_by_key(|c| (c.from, c.to));
    out.dedup_by_key(|c| (c.from, c.to, c.kind == CurveKind::Tie));
    (out, open)
}

/// Does nearly all of a curve lie in a box with this center?
pub(crate) fn is_inside(points: &[(f32, f32)], center: (f32, f32), half: (f32, f32)) -> bool {
    const MIN_SHARE: f32 = 0.8;
    const PLAY: f32 = 1.1;
    let inside = |p: &&(f32, f32)| (p.0 - center.0).abs() <= PLAY * half.0 && (p.1 - center.1).abs() <= PLAY * half.1;
    points.iter().filter(inside).count() as f32 >= MIN_SHARE * points.len() as f32
}

/// Drops open curves that are the bow of a letter in a printed word, such as a name at the beginning of a line.
pub(crate) fn without_letters(open: &mut Vec<OpenCurve>, words: &[Direction], staves: &[Staff]) {
    /// Widest bow of a letter in staff spacings; the box of a word can include the slur beside it.
    const WIDEST: f32 = 2.0;
    let is_letter = |c: &OpenCurve| {
        let (Some(a), Some(b)) = (c.points.first(), c.points.last()) else {
            return false;
        };
        let on_word = |d: &Direction| is_inside(&c.points, (d.x, d.y), (d.half_width, d.half_height));
        b.0 - a.0 < WIDEST * staves[c.staff].spacing_at(a.0) && words.iter().any(on_word)
    };
    open.retain(|c| !is_letter(c));
}

/// Both ends on the page of the part of a beam between two notes
struct Beam {
    tips: [(f32, f32); 2],
    /// Are the stems above the heads?
    up: bool,
}

fn beams(chords: &[Chord], view: &CleanStaff) -> Vec<Beam> {
    let page = |p: (f32, f32)| view.geometry.to_page(p.0, p.1);
    let part = |(i, a): (usize, &Chord)| {
        let b = chords[i + 1..].iter().find(|b| b.stem == a.stem)?;
        // The last note of a beam is not marked. In a small photo a beam can be too pale to be found as one.
        let joined = (a.beam || view.is_coarse()) && b.x - a.x < 9.0 * view.spacing;
        let tips = [page(a.tip?), page(b.tip?)];
        let up = a.stem == Some(StemDirection::Up);
        joined.then_some(Beam { tips, up })
    };
    chords.iter().enumerate().filter_map(part).collect()
}

/// Beams that are hard to see can look like a curve between the heads and the ends of the stems.
fn among_stems(f: &Found, chords: &[Chord], s: f32) -> bool {
    /// Beams are straight, and slurs between the heads and the ends of short stems are not.
    const MAX_ARCH: f32 = 0.45;
    let among = |end: End, y: f32| {
        let End::Chord(i) = end else { return false };
        chords[i].tip.is_some_and(|tip| match chords[i].stem {
            Some(StemDirection::Up) => f.above && y > tip.1 + 0.2 * s && y < chords[i].top,
            Some(StemDirection::Down) => !f.above && y < tip.1 - 0.2 * s && y > chords[i].bottom,
            None => false,
        })
    };
    let straight = f.arc.arch().abs() < MAX_ARCH * s;
    straight && among(f.from, f.arc.first().1) && among(f.to, f.arc.last().1)
}

/// Is it one half of the bracket of a triplet, beside its number?
fn on_bracket(f: &Found, chords: &[Chord], heads: &[NoteHead], s: f32) -> bool {
    const FLAT: f32 = 0.5;
    let group = |end: End| match end {
        End::Chord(i) => heads[chords[i].heads[0]].bracket,
        End::Open => 0,
    };
    group(f.from) > 0 && group(f.from) == group(f.to) && f.arc.arch().abs() < FLAT * s
}

/// Beams drawn by hand can be as thin as curves.
fn on_beam(arc: &Stroke, view: &CleanStaff, beams: &[Beam]) -> bool {
    share_on_beam(arc, view, beams) > 0.7
}

/// Does the arc run inside of a beam for the most part? Slurs can only touch it from outside.
fn within_beam(arc: &Stroke, view: &CleanStaff, beams: &[Beam]) -> bool {
    let inside = |p: &&(f32, f32)| {
        let (x, y) = view.geometry.to_page(p.0, p.1);
        let s = view.staff.spacing_at(x);
        beams.iter().any(|Beam { tips: [a, b], up }| {
            let level = a.1 + (x - a.0) / (b.0 - a.0).max(1.0) * (b.1 - a.1);
            let towards_heads = if *up { y - level } else { level - y };
            (a.0 - 0.3 * s..b.0 + 0.3 * s).contains(&x) && (0.1 * s..0.6 * s).contains(&towards_heads)
        })
    };
    arc.points.iter().filter(inside).count() as f32 > 0.6 * arc.points.len() as f32
}

/// The beam with the slur of the same notes beside it is none itself.
fn is_beam_beside_slur(f: &Found, all: &[Found], view: &CleanStaff, beams: &[Beam]) -> bool {
    let s = view.spacing;
    let (a, b) = (f.arc.first().0, f.arc.last().0);
    let middle = |a: &Stroke| a.points[a.points.len() / 2].1;
    let slur = |o: &Found| {
        let common = b.min(o.arc.last().0) - a.max(o.arc.first().0);
        let outside = (middle(&f.arc) - middle(&o.arc)) * if o.above { 1.0 } else { -1.0 };
        let over_it = o.above == f.above && common > 0.7 * (b - a) && (0.5 * s..3.0 * s).contains(&outside);
        let other_side = o.above != f.above && o.from == f.from && o.to == f.to;
        (over_it || other_side) && share_on_beam(&o.arc, view, beams) < 0.2
    };
    share_on_beam(&f.arc, view, beams) >= 0.4 && all.iter().any(slur)
}

/// Is it a tie, joined with the end of the beam before it?
fn is_beam_before_tie(f: &Found, tie: &Found, view: &CleanStaff, beams: &[Beam]) -> bool {
    let s = view.spacing;
    let inner = tie.above == f.above && tie.to == f.to && tie.from != f.from;
    let before = |p: &&(f32, f32)| p.0 < tie.arc.first().0;
    let points: Vec<(f32, f32)> = f.arc.points.iter().filter(before).copied().collect();
    inner && f.arc.arch().abs() < 0.5 * s && points.len() > 1 && share_on_beam(&Stroke { points }, view, beams) > 0.8
}

fn share_on_beam(arc: &Stroke, view: &CleanStaff, beams: &[Beam]) -> f32 {
    // The ends of the stems are less exact in small photos.
    let reach = if view.is_coarse() { 0.6 } else { 0.4 };
    // Stems by hand can be drawn beyond the beam, but only the beam itself is straight.
    let beyond = if arc.arch().abs() < 0.3 * view.spacing {
        2.5
    } else {
        1.0
    };
    let close = |p: &&(f32, f32)| {
        let (x, y) = view.geometry.to_page(p.0, p.1);
        let s = view.staff.spacing_at(x);
        beams.iter().any(|Beam { tips: [a, b], up }| {
            let level = a.1 + (x - a.0) / (b.0 - a.0).max(1.0) * (b.1 - a.1);
            let towards_heads = if *up { y - level } else { level - y };
            let inside = view.written && (0.0..beyond * s).contains(&towards_heads);
            (a.0 - 0.3 * s..b.0 + 0.3 * s).contains(&x) && ((y - level).abs() < reach * s || inside)
        })
    };
    arc.points.iter().filter(close).count() as f32 / arc.points.len() as f32
}

/// Of two voices, the upper one has its curves above and the lower one below. Costs more if it is not that one.
/// `apart`: distance between them
fn other_voice(chords: &[Chord], i: usize, above: bool, apart: std::ops::Range<f32>) -> f32 {
    let own = if above { StemDirection::Up } else { StemDirection::Down };
    let beside = |c: &Chord| apart.contains(&(c.x - chords[i].x).abs()) && c.grace == chords[i].grace;
    let better = |c: &Chord| beside(c) && c.stem == Some(own);
    if chords[i].stem != Some(own) && chords.iter().any(better) {
        0.5
    } else {
        0.0
    }
}

fn overlap(a: &Stroke, b: &Stroke, s: f32) -> bool {
    let near = |p: &(f32, f32)| b.points.iter().any(|q| (p.0 - q.0).hypot(p.1 - q.1) < 0.4 * s);
    a.points.iter().any(near)
}

/// Does the arc lie on the first or last line of the staff for the most part?
fn on_outer_line(view: &CleanStaff, arc: &Stroke) -> bool {
    let line = view.geometry.line_y(if arc.arch() < 0.0 { 0 } else { LINES - 1 });
    let near = arc
        .points
        .iter()
        .filter(|p| (p.1 - line).abs() < 0.4 * view.spacing)
        .count();
    near as f32 >= 0.5 * arc.points.len() as f32
}

/// Short slurs between neighboring notes, by hand or on an outer staff line. They are too steep at their ends to be followed
/// column by column, and a staff line can hide their middle. But they stand alone between the two notes.
fn short_slurs(view: &CleanStaff, taken: &Taken, staff: usize, chords: &[Chord]) -> Vec<Found> {
    let s = view.spacing;
    let free = |c: &Component| {
        let (w, h) = (c.width() / s, c.height() / s);
        let covered = |r: &&(usize, usize, usize)| taken.contains(((r.1 + r.2) as f32 / 2.0, r.0 as f32 + 0.5));
        w < SHORT.end
            && h < 2.2
            && c.area >= 0.03 * s * s
            && (c.rows.iter().filter(covered).count() as f32) < 0.2 * c.rows.len() as f32
    };
    let height = view.cover.height() as f32;
    // In print, they can be much thinner than everything else.
    let all = if view.written {
        components(view, 0.0..height)
    } else {
        pale_components(view)
    };
    let pieces: Vec<Component> = all.into_iter().filter(free).collect();
    // Two pieces at the same staff line can be the ends of one slur.
    let line = |y: f32| (0..LINES).find(|&l| (view.geometry.line_y(l) - y).abs() < 0.3 * s);
    let ends = |c: &Component| [(line(c.top), true), (line(c.bottom), false)];
    let mut groups: Vec<(Vec<&Component>, Option<f32>)> = pieces.iter().map(|c| (vec![c], None)).collect();
    for a in &pieces {
        for b in pieces.iter().filter(|b| b.left > a.right && b.left - a.right < 1.5 * s) {
            let touch = |x: &(Option<usize>, bool)| x.0.is_some() && ends(b).contains(x);
            if let Some((Some(l), _)) = ends(a).into_iter().find(touch) {
                groups.push((vec![a, b], Some(view.geometry.line_y(l))));
            }
        }
    }
    let mut out: Vec<Found> = Vec::new();
    for (group, hidden) in groups {
        let Some((arc, off)) = bow(&group, hidden, s) else {
            continue;
        };
        let above = arc.arch() < 0.0;
        let (from, to) = (arc.first(), arc.last());
        let mut best: Option<(f32, usize, usize)> = None;
        for (i, a) in chords.iter().enumerate() {
            let Some(j) = (i + 1..chords.len()).find(|&j| chords[j].voice == a.voice && chords[j].x > a.x + 0.8 * s)
            else {
                continue;
            };
            let b = &chords[j];
            if from.0 < a.x || to.0 > b.x + 0.2 * s || b.x - a.x > 7.0 * s {
                continue;
            }
            let other = other_voice(chords, i, above, 0.0..1.4 * s) + other_voice(chords, j, above, 0.0..1.4 * s);
            let cost = distance(a, from, above, 1.0, s) + distance(b, to, above, -1.0, s) + other;
            if best.is_none_or(|b| cost < b.0) {
                best = Some((cost, i, j));
            }
        }
        let Some((cost, i, j)) = best.filter(|b| b.0 <= 1.2 * MAX_COST) else {
            continue;
        };
        out.push(Found {
            staff,
            arc,
            from: End::Chord(i),
            to: End::Chord(j),
            cost: (cost / 2.0 + 4.0 * off).min(MAX_COST),
            above,
            dashed: false,
        });
    }
    // The longer one is the whole slur.
    out.sort_by_key(|f| std::cmp::Reverse(f.arc.points.len()));
    let mut kept: Vec<Found> = Vec::new();
    for f in out {
        if !kept.iter().any(|k| overlap(&f.arc, &k.arc, s)) {
            kept.push(f);
        }
    }
    kept
}

/// The curve through these pieces if they are a thin bow, and how far they are away from it. `hidden`: height of the
/// staff line that hides what is between them.
fn bow(pieces: &[&Component], hidden: Option<f32>, s: f32) -> Option<(Stroke, f32)> {
    let left = pieces.iter().map(|c| c.left).fold(f32::MAX, f32::min);
    let right = pieces.iter().map(|c| c.right).fold(0.0, f32::max);
    if !SHORT.contains(&((right - left) / s)) {
        return None;
    }
    // Center of each column
    let mut columns = vec![(0.0f32, 0.0f32); (right - left) as usize];
    for r in pieces.iter().flat_map(|c| &c.rows) {
        for c in &mut columns[r.1 - left as usize..r.2 - left as usize] {
            *c = (c.0 + r.0 as f32 + 0.5, c.1 + 1.0);
        }
    }
    let height = |c: &(f32, f32)| if c.1 > 0.0 { Some(c.0 / c.1) } else { hidden };
    let points: Vec<(f32, f32)> = (columns.iter().enumerate())
        .filter_map(|(i, c)| Some((left + i as f32 + 0.5, height(c)?)))
        .collect();
    let (c, off) = parabola(&points, left);
    let curve = Stroke {
        points: (0..columns.len())
            .map(|i| (left + i as f32 + 0.5, value(&c, i as f32 + 0.5)))
            .collect(),
    };
    let steps = curve
        .points
        .windows(2)
        .map(|p| (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1));
    let thick = pieces.iter().map(|c| c.area).sum::<f32>() / steps.sum::<f32>();
    let bent = curve.arch().abs() >= 0.12 * s;
    (off < 0.14 * s && thick < 0.45 * s && bent).then_some((curve, off / s))
}

fn view_gap(views: &[CleanStaff], staff: usize) -> f32 {
    views[staff].spacing
}

/// Ties of the same chord lie one above the other.
fn is_tie_pair(a: &Found, b: &Found, s: f32) -> bool {
    let y = |f: &Found| f.arc.points[f.arc.points.len() / 2].1;
    (y(a) - y(b)).abs() > 0.6 * s
}

/// The whole curve if these are its left and its right part, in any order. Where they meet, both can follow something else.
fn united(a: &Stroke, b: &Stroke, s: f32) -> Option<Stroke> {
    /// Each part has to be longer at its end by this much.
    const LONGER: f32 = 0.3;
    const MAX_GAP: f32 = 1.5;
    /// Largest distance from a parabola, and if more than such a gap is hidden, up to `MAX_HIDDEN`
    const ROUGH: (f32, f32) = (0.09, 0.05);
    const MAX_HIDDEN: f32 = 4.0;
    let (a, b) = if a.first().0 < b.first().0 { (a, b) } else { (b, a) };
    let (left, right) = (b.first().0 - a.first().0, b.last().0 - a.last().0);
    if left.min(right) < LONGER * s || b.first().0 - a.last().0 > MAX_GAP * s {
        return None;
    }
    // Ends of the left part and of the gap behind it, in steps
    let step = 0.2 * s;
    let steps = |c: &Stroke| 1..=((c.last().0 - c.first().0) / step) as usize;
    let gaps = 0..=(MAX_GAP * s / step) as usize;
    let mut best: Option<(f32, Stroke)> = None;
    for (i, k) in steps(a).flat_map(|i| gaps.clone().map(move |k| (i, k))) {
        let end = a.first().0 + i as f32 * step;
        let begin = end + k as f32 * step;
        let (before, after) = (|p: &&(f32, f32)| p.0 <= end, |p: &&(f32, f32)| p.0 > begin);
        let points: Vec<(f32, f32)> = a
            .points
            .iter()
            .filter(before)
            .chain(b.points.iter().filter(after))
            .copied()
            .collect();
        let whole = points.last().is_some_and(|p| *p == b.last()) && points[0] == a.first();
        if !whole || points.len() < 8 {
            continue;
        }
        let gap = points.windows(2).map(|w| w[1].0 - w[0].0).fold(0.0, f32::max);
        let most = if gap <= MAX_GAP * s { ROUGH.0 } else { ROUGH.1 };
        let rough = parabola(&points, end).1;
        if gap <= MAX_HIDDEN * s && rough < most * s && best.as_ref().is_none_or(|b| rough < b.0) {
            best = Some((rough, Stroke { points }));
        }
    }
    best.map(|b| b.1)
}

/// If one end of a curve is that of another sign, as of a parenthesis below it, its own part leads to no note. The whole curve,
/// if one of these arcs is that part and both together fit the same notes better.
fn completed(f: Found, lost: &[Stroke], joined: &dyn Fn(Stroke) -> Option<Found>, s: f32) -> Found {
    let fits = |w: &Found| w.cost < f.cost && (w.from, w.to, w.above) == (f.from, f.to, f.above);
    let whole = lost.iter().filter_map(|a| joined(united(&f.arc, a, s)?)).filter(fits);
    whole.min_by(|a, b| a.cost.total_cmp(&b.cost)).unwrap_or(f)
}

/// Points at which the curve can end if a staff line hides its last part, beginning with the last visible one.
fn hidden_ends(view: &CleanStaff, arc: &Stroke, side: f32) -> Vec<(f32, f32)> {
    const HIDDEN: f32 = 4.0;
    let s = view.spacing;
    let end = if side < 0.0 { arc.first() } else { arc.last() };
    let mut out = vec![end];
    if view.written || view.is_coarse() {
        return out;
    }
    let near: Vec<(f32, f32)> = arc
        .points
        .iter()
        .filter(|p| (p.0 - end.0).abs() <= FIT * s)
        .copied()
        .collect();
    let (c, _) = parabola(&near, end.0);
    for d in 1..=(HIDDEN * s) as i32 {
        let x = end.0 + side * d as f32;
        let y = value(&c, x - end.0);
        if !(0..LINES).any(|k| (view.geometry.line_y(k) - y).abs() <= 0.35 * s) {
            break;
        }
        out.push((x, y));
    }
    out
}

/// Dashes drawn by hand begin and end somewhere between the two notes.
fn around(staff: usize, chords: &[Chord], arc: Stroke, s: f32) -> Option<Found> {
    const INSIDE: f32 = 0.6;
    const AWAY: f32 = 2.6;
    const HIGH: f32 = 6.0;
    let above = arc.arch() < 0.0;
    let (a, b) = (arc.first(), arc.last());
    let from = chords.iter().rposition(|c| c.x < a.0 + INSIDE * s)?;
    let to = chords.iter().position(|c| c.x > b.0 - INSIDE * s)?;
    let over = |c: &Chord, p: (f32, f32)| {
        let high = if above { c.top - p.1 } else { p.1 - c.bottom };
        (p.0 - c.x).abs() < AWAY * s && (0.0..HIGH * s).contains(&high)
    };
    (from < to && over(&chords[from], a) && over(&chords[to], b)).then_some(Found {
        staff,
        arc,
        from: End::Chord(from),
        to: End::Chord(to),
        cost: MAX_COST,
        above,
        dashed: true,
    })
}

/// Notes at both ends of an arc.
/// `whole`: no staff line hides an end of the arc.
fn connect(view: &CleanStaff, staff: usize, chords: &[Chord], arc: Stroke, old: bool, whole: bool) -> Option<Found> {
    let s = view.spacing;
    let above = arc.arch() < 0.0;
    // Printed curves are more exact, and the ties of chords can bend to both sides.
    let (weight, apart) = if view.written { (1.0, 0.0) } else { (0.5, 0.6 * s) };
    let other = |i: usize| weight * other_voice(chords, i, above, apart..1.4 * s);
    let nearest = |p: (f32, f32), side: f32| {
        let ends = if whole { vec![p] } else { hidden_ends(view, &arc, -side) };
        let cost = |c: &Chord| {
            let hidden = |q: (f32, f32)| 0.3 * (q.0 - p.0).abs() / s;
            let all = ends.iter().map(|&q| distance(c, q, above, side, s) + hidden(q));
            all.min_by(f32::total_cmp).unwrap_or(f32::MAX)
        };
        let all = chords
            .iter()
            .enumerate()
            .map(|(i, c)| (cost(c) + other(i), End::Chord(i)));
        all.min_by(|a, b| a.0.total_cmp(&b.0))
    };
    let (first, last) = (chords.first()?, chords.last()?);
    let (a, b) = (arc.first(), arc.last());
    let edge = view
        .geometry
        .from_page(view.staff.x1, view.staff.center_y(view.staff.x1))
        .0;
    let mut from = nearest(a, 1.0)?;
    // After rests at the beginning, there is no curve from the line before.
    let left = view.geometry.left_edge();
    let mut to = nearest(b, -1.0)?;
    let whole_arc = passes_over(chords, &arc, (from.1, to.1), above, s);
    if a.0 < first.x - 0.5 * s && a.0 > left + 2.0 * s && first.x < left + FIRST * s && !whole_arc {
        from = (0.3, End::Open);
    }
    if b.0 > last.x + 0.8 * s && b.0 > edge - 3.5 * s {
        to = (0.3, End::Open);
    }
    let printed = !old && !view.written && !view.is_coarse();
    // Between two notes, a curve belongs to the one that it nearly reaches.
    if printed {
        if let End::Chord(i) = from.1
            && let Some(next) = chords.get(i + 1)
            && between_heads(&chords[i], next, a, above, 1.0, s)
        {
            from.1 = End::Chord(i + 1);
        }
        if let End::Chord(j) = to.1
            && let Some(before) = j.checked_sub(1).map(|j| &chords[j])
            && between_heads(&chords[j], before, b, above, -1.0, s)
        {
            to.1 = End::Chord(j - 1);
        }
    }
    // A slur that begins below a grace note, clearly behind the note before, is its own.
    if let (End::Chord(i), End::Chord(j)) = (from.1, to.1)
        && let Some(g) = (i + 1..j).find(|&k| chords[k].grace)
        && !chords[i].grace
        && !above
        && a.0 > chords[i].x + 0.9 * s
        && (chords[g].x - a.0) < 1.2 * s
        && (0.4 * s..2.0 * s).contains(&(a.1 - chords[g].bottom))
    {
        from.1 = End::Chord(g);
    }
    // A slur from a grace note leads to its main note, even if it ends beside the stem of that note.
    if let End::Chord(i) = from.1
        && let Some(main) = chords[i]
            .grace
            .then(|| (i..chords.len()).find(|&k| !chords[k].grace))
            .flatten()
        && b.0 < chords[main].x + 0.6 * s
        && b.0 > chords[main].x - 2.6 * s
    {
        to = (to.0.min(1.0), End::Chord(main));
    }
    // Slurs of old prints often end a little before the last note of the beam that they belong to.
    if old && b.0 - a.0 > 3.0 * s {
        let near = |k: usize, x: f32, side: f32| {
            let tip = chords[k]
                .tip
                .filter(|_| above == (chords[k].stem == Some(StemDirection::Up)));
            tip.is_some_and(|t| (-0.5 * s..2.4 * s).contains(&(side * (x - t.0))))
        };
        let spans = |g: &&Vec<usize>| near(g[0], a.0, 1.0) && near(g[g.len() - 1], b.0, -1.0);
        if let Some(group) = groups(chords).iter().find(spans) {
            from = (from.0.min(1.0), End::Chord(group[0]));
            to = (to.0.min(1.0), End::Chord(group[group.len() - 1]));
        }
    }
    let cost = from.0 + to.0;
    let forward = match (from.1, to.1) {
        (End::Chord(i), End::Chord(j)) => i < j,
        (End::Open, End::Open) => false,
        _ => true,
    };
    let max_cost = match view.written {
        true => WRITTEN_COST,
        // Letters have short arcs, too.
        false if b.0 - a.0 < 1.5 * s => 0.6 * MAX_COST,
        false if old && b.0 - a.0 > 6.0 * s => MAX_COST + 1.0,
        false if !view.is_coarse() && spans_gap(chords, &arc, (from.1, to.1), s) => MAX_COST + 1.5,
        false if passes_over(chords, &arc, (from.1, to.1), above, s) => MAX_COST + 2.0,
        false => MAX_COST,
    };
    if forward && cost <= max_cost {
        let (from, to) = (from.1, to.1);
        return Some(Found {
            staff,
            arc,
            from,
            to,
            cost,
            above,
            dashed: false,
        });
    }
    if !printed {
        return None;
    }
    let open = [from.1, to.1].map(|e| e == End::Open);
    let (from, to) = over_all(chords, &arc, open, above, s).filter(|_| open != [true, true])?;
    Some(Found {
        staff,
        arc,
        from,
        to,
        cost: MAX_COST,
        above,
        dashed: false,
    })
}

/// Where the notes of two voices stand beside each other, the closer one is not always that of the curve: it is the one of the
/// voice on its side if its other end has the same pitch.
fn from_note_beside(mut f: Found, chords: &[Chord], heads: &[NoteHead], s: f32) -> Found {
    const BESIDE: f32 = 1.4;
    const SHARED: f32 = 0.3;
    let (End::Chord(i), End::Chord(j)) = (f.from, f.to) else {
        return f;
    };
    let above = f.above;
    let (own, opposite) = match above {
        true => (Some(StemDirection::Up), Some(StemDirection::Down)),
        false => (Some(StemDirection::Down), Some(StemDirection::Up)),
    };
    // The note on the side of the curve
    let outer = |c: &Chord| if above { c.heads.last() } else { c.heads.first() }.map(|&h| heads[h].step);
    let same = |a: usize, b: usize| outer(&chords[a]) == outer(&chords[b]);
    let beside = |k: usize, other: usize| {
        let near = move |&o: &usize| (chords[o].x - chords[k].x).abs() < BESIDE * s && !chords[o].grace;
        let fits = move |&o: &usize| chords[o].stem == own && same(o, other);
        let free = chords[k].stem == opposite && chords[other].stem == own && !chords[k].grace && !same(i, j);
        (0..chords.len()).filter(near).find(fits).filter(|_| free)
    };
    // Two voices that share a note: it is that of the voice on the side of the curve, if the other end belongs to this too.
    let shared = |k: usize| {
        let same = |&o: &usize| {
            let c = &chords[o];
            c.stem == own && !c.grace && (c.x - chords[k].x).abs() < SHARED * s && same(o, k)
        };
        if chords[k].stem == own {
            Some(k)
        } else {
            (0..chords.len()).find(same)
        }
    };
    if let (Some(a), Some(b)) = (shared(i), shared(j)) {
        (f.from, f.to) = (End::Chord(a), End::Chord(b));
        return f;
    }
    let (from, to) = (beside(i, j), beside(j, i));
    f.from = End::Chord(from.unwrap_or(i));
    f.to = End::Chord(to.unwrap_or(j));
    f
}

/// Two slurs on the same side that meet at a note end and begin right at it. If only one of them does, and the other one has its
/// end over the note beside it, it belongs to that note.
fn separate_neighbors(found: &mut [Found], chords: &[Chord], s: f32) {
    /// Distances of an end from the note over which it is, from the one that both seem to share, and of the other curve from it
    const OVER: f32 = 0.4;
    const AWAY: f32 = 1.2;
    const AT: f32 = 0.8;
    // Note, column and side of the beginnings and ends
    let place = |end: End, p: (f32, f32), above: bool| match end {
        End::Chord(k) => Some((k, p.0, above)),
        End::Open => None,
    };
    let starts: Vec<_> = found
        .iter()
        .filter_map(|f| place(f.from, f.arc.first(), f.above))
        .collect();
    let ends: Vec<_> = found
        .iter()
        .filter_map(|f| place(f.to, f.arc.last(), f.above))
        .collect();
    // The note beside `k` that a curve belongs to whose end is at `x`
    let beside = |k: usize, x: f32, above: bool, next: Option<usize>, others: &[(usize, f32, bool)]| {
        let (c, n) = (&chords[k], chords.get(next?)?);
        let alike = !c.grace && !n.grace && n.stem == c.stem && n.voice == c.voice;
        let meets = |o: &(usize, f32, bool)| o.0 == k && o.2 == above && (o.1 - c.x).abs() <= AT * s;
        let over = (x - n.x).abs() <= OVER * s && (x - c.x).abs() >= AWAY * s;
        (alike && over && others.iter().any(meets)).then_some(next?)
    };
    for f in found.iter_mut() {
        if let (End::Chord(i), End::Chord(j)) = (f.from, f.to)
            && let Some(before) = beside(j, f.arc.last().0, f.above, j.checked_sub(1), &starts)
            && before > i
        {
            f.to = End::Chord(before);
        }
        if let (End::Chord(i), End::Chord(j)) = (f.from, f.to)
            && let Some(next) = beside(i, f.arc.first().0, f.above, Some(i + 1), &ends)
            && next < j
        {
            f.from = End::Chord(next);
        }
    }
}

/// A clear arc from a quarter or a longer note, which has no beam, even if a blurred photo seems to have one there
fn arch_of_quarters(f: &Found, chords: &[Chord], s: f32) -> bool {
    let quarter = |c: &Chord| !c.beam && c.time >= WHOLE / 4;
    f.arc.arch().abs() > 0.45 * s && matches!(f.from, End::Chord(i) if quarter(&chords[i]))
}

/// Is an end of a curve far away from one head and right outside of the next one? `side`: see [`distance`].
fn between_heads(from: &Chord, next: &Chord, (x, y): (f32, f32), above: bool, side: f32, s: f32) -> bool {
    const FAR: f32 = 1.3;
    const NEAR: f32 = 0.75;
    /// Over or under the head
    const ROOM: Range<f32> = 0.3..1.3;
    let stem = if above { StemDirection::Up } else { StemDirection::Down };
    let room = if above { next.top - y } else { y - next.bottom } / s;
    let (away, ahead) = (side * (x - from.x) / s, side * (next.x - x) / s);
    let heads = from.stem != Some(stem) && next.stem != Some(stem) && !from.grace && !next.grace;
    heads && away > FAR && (0.0..NEAR).contains(&ahead) && ROOM.contains(&room)
}

/// Does a clear arc with its ends right above or below two notes just clear the notes between them? Then it is farther
/// from the outer ones.
fn passes_over(chords: &[Chord], arc: &Stroke, ends: (End, End), above: bool, s: f32) -> bool {
    const MIN_ARCH: f32 = 1.0;
    const MAX_BESIDE: f32 = 1.0;
    /// From the middle of the closest head to the arc
    const ROOM: std::ops::Range<f32> = 0.3..2.2;
    let (End::Chord(i), End::Chord(j)) = ends else {
        return false;
    };
    let over = |p: (f32, f32), c: &Chord| (p.0 - c.x).abs() <= MAX_BESIDE * s;
    let room = |c: &Chord| {
        let height = |a: &&(f32, f32), b: &&(f32, f32)| (a.0 - c.x).abs().total_cmp(&(b.0 - c.x).abs());
        let y = arc.points.iter().min_by(height).map_or(0.0, |p| p.1);
        if above { c.top - y } else { y - c.bottom }
    };
    let closest = chords[(i + 1).min(j)..j].iter().map(room).fold(f32::MAX, f32::min);
    arc.arch().abs() >= MIN_ARCH * s
        && over(arc.first(), &chords[i])
        && over(arc.last(), &chords[j])
        && ROOM.contains(&(closest / s))
}

/// The first and the last note of all those that an arc passes over, if its ends are near them: the outer ones can lie much
/// lower than those between them. `open`: an end of the arc that leads to another line.
fn over_all(chords: &[Chord], arc: &Stroke, open: [bool; 2], above: bool, s: f32) -> Option<(End, End)> {
    const MIN_ARCH: f32 = 0.9;
    const MIN_NOTES: usize = 3;
    const BESIDE: f32 = 1.3;
    /// From the heads to the arc: of all of them, and of the closest one between the outer notes
    const ROOM: (f32, f32) = (0.3, 2.2);
    let (a, b) = (arc.first(), arc.last());
    let below: Vec<usize> = (0..chords.len())
        .filter(|&i| !chords[i].grace && (a.0 - BESIDE * s..b.0 + BESIDE * s).contains(&chords[i].x))
        .collect();
    let outwards = |(x, y): (f32, f32)| {
        let near = |p: &&(f32, f32)| (p.0 - x).abs();
        let p = arc.points.iter().min_by(|p, q| near(p).total_cmp(&near(q)));
        p.map_or(0.0, |p| if above { y - p.1 } else { p.1 - y }) / s
    };
    let room = |&i: &usize| outwards((chords[i].x, if above { chords[i].top } else { chords[i].bottom }));
    // The end of a stem that points to the arc keeps it away as well.
    let side = if above { StemDirection::Up } else { StemDirection::Down };
    let stem = |&i: &usize| {
        let tip = chords[i].tip.filter(|_| chords[i].stem == Some(side));
        tip.map(outwards).filter(|&r| r > 0.0)
    };
    let inner = |i: &usize| stem(i).unwrap_or(f32::MAX).min(room(i));
    let (&i, &j) = (below.first()?, below.last()?);
    let ends = [(chords[i].x - a.0, open[0]), (chords[j].x - b.0, open[1])];
    // An arc that keeps away from the notes between its ends is the tie of a note that was not found.
    let fits = below.len() >= MIN_NOTES
        && arc.arch().abs() >= MIN_ARCH * s
        && below.iter().all(|i| room(i) >= ROOM.0)
        && below[1..below.len() - 1].iter().any(|i| inner(i) < ROOM.1)
        && ends.iter().all(|&(dx, open)| open || dx.abs() <= BESIDE * s);
    let end = |open: bool, i: usize| if open { End::Open } else { End::Chord(i) };
    fits.then(|| (end(open[0], i), end(open[1], j)))
}

/// Is it a clear arc over nearly the whole way from one long note to the next? Its thin ends can be lost.
fn spans_gap(chords: &[Chord], arc: &Stroke, ends: (End, End), s: f32) -> bool {
    const MIN_LENGTH: f32 = 8.0;
    const MIN_ARCH: f32 = 0.5;
    const MIN_SHARE: f32 = 0.8;
    let (End::Chord(i), End::Chord(j)) = ends else {
        return false;
    };
    let length = arc.last().0 - arc.first().0;
    let gap = chords[j].x - chords[i].x;
    j == i + 1 && length >= MIN_LENGTH * s && arc.arch().abs() >= MIN_ARCH * s && length >= MIN_SHARE * gap
}

/// The shapes that are tried for a tie only resemble it. Moves the arc to the middle of the thin stroke below it.
fn on_ink(view: &CleanStaff, arc: &Stroke) -> Stroke {
    const REACH: f32 = 0.4;
    const THIN: f32 = 0.4;
    /// So much of it has to be visible.
    const MIN_SEEN: f32 = 0.6;
    /// Longest part that is missing at an end
    const LONGEST: f32 = 0.6;
    /// Where the print is broken: the longest gap, how much of the arc is left there at least, and how much ink it has
    const BROKEN: f32 = 0.5;
    const MIN_REST: f32 = 1.5;
    const MIN_DARK: f32 = 0.7;
    let s = view.spacing;
    let (width, height) = (view.cover.width() as i32, view.cover.height() as i32);
    let dark = |x: i32, y: i32| {
        (0..width).contains(&x) && (0..height).contains(&y) && view.cover.at(x as usize, y as usize) >= 0.5
    };
    // Middle of the stroke close to a height, if no line is there
    let middle = |x: f32, y: f32, reach: f32| {
        let (x, row) = (x as i32, y as i32);
        let first = (0..=(reach * s) as i32)
            .flat_map(|d| [row - d, row + d])
            .find(|&y| dark(x, y))?;
        let top = (0..=first).rev().take_while(|&y| dark(x, y)).last()?;
        let bottom = (first..height).take_while(|&y| dark(x, y)).last()?;
        let in_staff = |y: i32| {
            (view.geometry.line_y(0) - 0.5 * s..view.geometry.line_y(LINES - 1) + 0.5 * s).contains(&(y as f32))
        };
        let free = (top - 1..=bottom + 1).all(|y| !in_staff(y) || view.cover.known(y as usize));
        (free && ((bottom - top) as f32) < THIN * s).then_some((top + bottom + 1) as f32 / 2.0)
    };
    let seen: Vec<(f32, f32)> = arc
        .points
        .iter()
        .filter_map(|p| Some((p.0, middle(p.0, p.1, REACH)?)))
        .collect();
    if (seen.len() as f32) < MIN_SEEN * arc.points.len() as f32 {
        return arc.clone();
    }
    // Specks are away from their neighbors.
    let near = |p: &(f32, f32)| {
        let mut rows: Vec<f32> = seen
            .iter()
            .filter(|q| (q.0 - p.0).abs() < 0.2 * s)
            .map(|q| q.1)
            .collect();
        rows.sort_by(f32::total_cmp);
        (p.0, rows[rows.len() / 2])
    };
    let mut points: Vec<(f32, f32)> = seen.iter().map(near).collect();
    for side in [-1.0, 1.0] {
        points.sort_by(|a, b| (side * a.0).total_cmp(&(side * b.0)));
        for _ in 0..(LONGEST * s) as i32 {
            let (x, y) = points[points.len() - 1];
            let Some(next) = middle(x + side, y, 0.05).filter(|next| (next - y).abs() < 0.08 * s) else {
                break;
            };
            points.push((x + side, next));
        }
        // Where a line hides its end, it goes on beside the tried shape.
        let (x, y) = points[points.len() - 1];
        let mut rest: Vec<(f32, f32)> = arc.points.iter().copied().filter(|p| (p.0 - x) * side > 0.0).collect();
        rest.sort_by(|a, b| (side * a.0).total_cmp(&(side * b.0)));
        let off = rest.first().map_or(0.0, |p| y - p.1);
        let hidden = |p: &(f32, f32)| {
            let (x, y) = (p.0 as i32, (p.1 + off) as i32);
            (y - 2..=y + 2).any(|y| dark(x, y) || (0..height).contains(&y) && !view.cover.known(y as usize))
        };
        let mut end = rest.iter().take_while(|p| hidden(p)).count();
        let gap = rest[end..].iter().take_while(|p| !hidden(p)).count();
        let behind = &rest[end + gap..];
        let dark = behind.iter().filter(|p| hidden(p)).count() as f32;
        let long = (rest.len() - end) as f32 >= MIN_REST * s;
        if long && gap as f32 <= BROKEN * s && dark >= MIN_DARK * behind.len() as f32 {
            end = rest.len();
        }
        points.extend(rest[..end].iter().map(|p| (p.0, p.1 + off)));
    }
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    Stroke { points }
}

/// Fills the parts of an arc that a line hides: they are bent like the parts beside them, as far as the ink below allows it.
fn filled(view: &CleanStaff, arc: &Stroke) -> Vec<(f32, f32)> {
    /// Shorter gaps are nearly straight.
    const GAP: f32 = 0.6;
    /// So much of both sides tells how steep the arc is there.
    const SIDE: f32 = 0.6;
    /// So far to both sides, it is made smooth.
    const LEVEL: f32 = 0.7;
    /// How much of the expected arch the hidden part can have
    const SHARES: [f32; 7] = [1.0, 0.85, 1.15, 0.7, 0.55, 0.4, 0.0];
    let s = view.spacing;
    let points = &arc.points;
    let ink = |x: f32, y: f32| {
        let inside =
            x >= 0.0 && y >= 1.0 && (x as usize) < view.cover.width() && (y as usize) + 1 < view.cover.height();
        let at = |y: usize| view.cover.at(x as usize, y);
        if inside {
            at(y as usize).max(at(y as usize - 1).min(at(y as usize + 1)))
        } else {
            0.0
        }
    };
    let slope = |part: &[(f32, f32)]| {
        let n = part.len() as f32;
        let (x, y) = part.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0 / n, a.1 + p.1 / n));
        let (up, across) = part.iter().fold((0.0, 0.0), |a, p| {
            (a.0 + (p.0 - x) * (p.1 - y), a.1 + (p.0 - x) * (p.0 - x))
        });
        up / across.max(1.0)
    };
    let dashed = points.windows(2).filter(|w| w[1].0 - w[0].0 > GAP * s).count() > 1;
    let mut out: Vec<(f32, f32)> = Vec::new();
    for (i, &b) in points.iter().enumerate() {
        let a = if i > 0 { points[i - 1] } else { b };
        let gap = b.0 - a.0;
        if gap > GAP * s {
            let before = points[..i].iter().position(|p| p.0 >= a.0 - SIDE * s).unwrap_or(0);
            let after = points[i..].iter().take_while(|p| p.0 <= b.0 + SIDE * s).count();
            let line = (b.1 - a.1) / gap;
            // Height above the straight line, if the slopes at both ends are those of the visible parts
            let (from, to) = (slope(&points[before..i]) - line, slope(&points[i..i + after]) - line);
            let bend = |t: f32| gap * t * (1.0 - t) * (from * (1.0 - t) - to * t);
            let place = |k: usize, share: f32| {
                let t = k as f32 / gap;
                (a.0 + k as f32, a.1 + line * k as f32 + share * bend(t))
            };
            let columns = 1..gap as usize;
            let dark = |share: f32| {
                let all = columns.clone().map(|k| place(k, share));
                all.map(|(x, y)| ink(x, y).min(0.8)).sum::<f32>() / columns.len().max(1) as f32
            };
            // The expected one comes first.
            let mut best = (dark(SHARES[0]) + 0.05, SHARES[0]);
            for share in &SHARES[1..] {
                if dark(*share) > best.0 {
                    best = (dark(*share), *share);
                }
            }
            // A small piece behind the only gap, where none is hidden, belongs to something else, as to a letter.
            let empty = !dashed
                && best.0 < 0.45
                && columns.clone().all(|k| {
                    let y = place(k, best.1).1;
                    y >= 0.0 && (y as usize) < view.cover.height() && view.cover.known(y as usize)
                });
            if empty && a.0 - points[0].0 < 0.5 * gap {
                out.clear();
            } else if empty && points[points.len() - 1].0 - b.0 < 0.5 * gap {
                break;
            } else {
                out.extend(columns.map(|k| place(k, best.1)));
            }
        }
        out.push(b);
    }
    // Where it meets a staff line, its center seems to jump.
    let level = |&(x, y): &(f32, f32)| {
        let near = |p: &(f32, f32)| (p.0 - x).abs() <= LEVEL * s;
        let from = out.partition_point(|p| p.0 < x - LEVEL * s);
        let part: Vec<(f32, f32)> = out[from..].iter().take_while(|p| near(p)).copied().collect();
        if part.len() < 6 {
            (x, y)
        } else {
            (x, parabola(&part, x).0[0])
        }
    };
    out.iter().map(level).collect()
}

/// Can ink be seen in this row? Rows of ledger lines outside of the staff are only known to hide something beside heads.
pub(crate) fn is_clear(view: &CleanStaff, y: i32) -> bool {
    let (top, bottom) = (view.geometry.line_y(0), view.geometry.line_y(LINES - 1));
    let half = 0.5 * view.spacing;
    (0..view.cover.height() as i32).contains(&y)
        && (view.cover.known(y as usize) || !(top - half..bottom + half).contains(&(y as f32)))
}

/// Stems, barlines and heads go on so far above and below a place; at them, a curve cannot be told from the rest.
pub(crate) fn is_upright(view: &CleanStaff, x: i32, y: i32) -> bool {
    const LEAST: f32 = 0.6;
    let (width, height) = (view.cover.width() as i32, view.cover.height() as i32);
    let dark = |y: i32| !is_clear(view, y) || view.cover.at(x as usize, y as usize) >= 0.5;
    if !(0..width).contains(&x) || !(0..height).contains(&y) {
        return false;
    }
    let most = (LEAST * view.spacing) as usize;
    let up = (0..=y).rev().take_while(|&y| dark(y)).take(most).count();
    let down = (y..height).take_while(|&y| dark(y)).take(most).count();
    up + down > most
}

/// A line along the ink close to the arc of a tie between two heads, if that lies beside the ink for a good part: it was only
/// guessed from the notes, and both ends can be unlike. It ends where the ink does.
fn followed(view: &CleanStaff, points: &[(f32, f32)], heads: [(f32, f32); 2]) -> Option<Stroke> {
    /// How far it can be away from the arc, above and below it and beyond its ends
    const REACH: (f32, f32) = (0.8, 1.2);
    /// What a column on ink, on paper and on a hidden row adds, and what a step and the distance from the arc take away
    const GAIN: (f32, f32, f32) = (0.9, -0.7, -0.02);
    const STEP: f32 = 0.12;
    const PULL: f32 = 0.25;
    const MAX_STEP: usize = 2;
    const SEEN: f32 = 0.4;
    /// Half the size of a head with the ink close to it; there is no tie farther beyond its middle than this.
    const HEAD: (f32, f32) = (0.8, 0.8);
    /// So much of the arc is on paper at least, and nearly nothing of the new one, which is not much shorter.
    const BARE: f32 = 0.2;
    const MIN_SHARE: f32 = 0.6;
    const MAX_LOST: f32 = 0.5;
    /// So much more ink is on it at least, and so far can it turn back on the way from the middle to its ends.
    const MORE: f32 = 0.3;
    const MIN_SEEN: f32 = 0.4;
    const TURN: f32 = 0.12;
    let s = view.spacing;
    let (width, height) = (view.cover.width() as i32, view.cover.height() as i32);
    let (first, last) = (points[0], points[points.len() - 1]);
    let bounds = |f: fn(f32, f32) -> f32| points.iter().map(|p| p.1).reduce(f).unwrap_or(0.0);
    let (top, bottom) = (bounds(f32::min), bounds(f32::max));
    let left = (first.0 - REACH.1 * s).max(heads[0].0 - HEAD.0 * s).max(0.0) as i32;
    let right = ((last.0 + REACH.1 * s).min(heads[1].0 + HEAD.0 * s) as i32).min(width - 1);
    let columns = (right - left + 1).max(0) as usize;
    let upper = ((top - REACH.0 * s) as i32).max(0);
    let rows = (((bottom + REACH.0 * s) as i32).min(height - 1) - upper + 1).max(0) as usize;
    let known = |y: i32| is_clear(view, y);
    let ink = |x: i32, y: i32| view.cover.at(x as usize, y as usize);
    let value = |i: usize, k: usize| {
        let (x, y) = (left + i as i32, upper + k as i32);
        let inside = |h: &(f32, f32)| (x as f32 - h.0).abs() < HEAD.0 * s && (y as f32 - h.1).abs() < HEAD.1 * s;
        if heads.iter().any(inside) {
            return GAIN.1;
        }
        if !known(y) {
            return GAIN.2;
        }
        let near: Vec<f32> = (y - 1..=y + 1).filter(|&y| known(y)).map(|y| ink(x, y)).collect();
        let share = (near.iter().sum::<f32>() / near.len() as f32 / 0.8).min(1.0);
        if is_upright(view, x, y) {
            return 0.0;
        }
        GAIN.1 + (GAIN.0 - GAIN.1) * share
    };
    let gains: Vec<Vec<f32>> = (0..columns).map(|i| (0..rows).map(|k| value(i, k)).collect()).collect();
    let bare = |p: &(usize, usize)| gains[p.0][p.1] < 0.5 * GAIN.1;
    let places = points
        .iter()
        .map(|p| ((p.0 as i32 - left) as usize, (p.1 as i32 - upper) as usize));
    let old: Vec<(usize, usize)> = places.filter(|p| p.0 < columns && p.1 < rows).collect();
    if (old.iter().filter(|p| bare(p)).count() as f32) < BARE * s {
        return None;
    }
    let at = |x: f32| points[points.partition_point(|p| p.0 < x).min(points.len() - 1)].1;
    // The best line to each place, with the place before
    let mut best: Vec<Vec<(f32, Option<usize>)>> = Vec::new();
    for (i, gains) in gains.iter().enumerate() {
        let y = at((left + i as i32) as f32 + 0.5);
        let place = |(k, gain): (usize, &f32)| {
            let off = ((upper + k as i32) as f32 + 0.5 - y).abs() / s;
            if off > REACH.0 {
                return (f32::MIN / 2.0, None);
            }
            let mut from = (0.0, None);
            if let Some(before) = best.last() {
                let near = k.saturating_sub(MAX_STEP)..(k + MAX_STEP + 1).min(rows);
                for (j, place) in before.iter().enumerate().take(near.end).skip(near.start) {
                    let score = place.0 - STEP * j.abs_diff(k) as f32;
                    if score > from.0 {
                        from = (score, Some(j));
                    }
                }
            }
            (from.0 + gain - PULL * off, from.1)
        };
        let next: Vec<(f32, Option<usize>)> = gains.iter().enumerate().map(place).collect();
        best.push(next);
    }
    let all = (0..columns).flat_map(|i| (0..rows).map(move |k| (i, k)));
    let (mut i, mut k) = all.max_by(|a, b| best[a.0][a.1].0.total_cmp(&best[b.0][b.1].0))?;
    let mut path = vec![(i, k)];
    while let Some(j) = best[i][k].1 {
        (i, k) = (i - 1, j);
        path.push((i, k));
    }
    path.reverse();
    let seen = |p: &[(usize, usize)]| p.iter().filter(|p| gains[p.0][p.1] > SEEN).count();
    let white = path.iter().filter(|p| bare(p)).count() as f32;
    let short = (path.len() as f32) < MIN_SHARE * (last.0 - first.0);
    // The faint ends of the arc were there after all.
    let lost = |p: &&(usize, usize)| !(path[0].0..=path[path.len() - 1].0).contains(&p.0) && !bare(p);
    let faint = old.iter().filter(lost).count() as f32 > MAX_LOST * s;
    // Behind its end, there can be another head or an accent.
    let sign = if at((first.0 + last.0) / 2.0) < (first.1 + last.1) / 2.0 {
        1.0
    } else {
        -1.0
    };
    let heights: Vec<f32> = path.iter().map(|p| sign * p.1 as f32).collect();
    let peak = (0..heights.len()).min_by(|&a, &b| heights[a].total_cmp(&heights[b]))?;
    let back = |side: Vec<f32>| {
        let mut lowest = f32::MIN;
        side.into_iter().any(|y| {
            lowest = lowest.max(y);
            lowest - y > TURN * s
        })
    };
    let wavy = back(heights[peak..].to_vec()) || back(heights[..=peak].iter().rev().copied().collect());
    let better = seen(&path) as f32 >= seen(&old) as f32 + MORE * s;
    if white > 0.75 * BARE * s || !better || wavy || short || faint {
        return None;
    }
    // The middle of the ink, unless a line hides its edge
    let center = |&(i, k): &(usize, usize)| {
        let (x, y) = (left + i as i32, upper + k as i32);
        let inside = |y: &i32| (0..height).contains(y) && known(*y) && ink(x, *y) >= 0.35;
        // The path can run right beside the ink.
        let y = [y, y - 1, y + 1].into_iter().find(inside)?;
        let from = (0..=y).rev().take_while(inside).last()?;
        let to = (y..height).take_while(inside).last()?;
        let free = known(from - 1) && known(to + 1) && gains[i][k] > SEEN;
        free.then_some((x as f32 + 0.5, (from + to + 1) as f32 / 2.0))
    };
    let mut new: Vec<(f32, f32)> = path.iter().filter_map(center).collect();
    for (at, (i, k)) in [(0, path[0]), (new.len(), path[path.len() - 1])] {
        let end = ((left + i as i32) as f32 + 0.5, (upper + k as i32) as f32 + 0.5);
        let next = if at == 0 { new.first() } else { new.last() };
        if next.is_some_and(|p| (p.0 - end.0).abs() > 1.0) {
            new.insert(if at == 0 { 0 } else { new.len() }, end);
        }
    }
    // Of a tie that lies on a line for the most part, not enough is visible.
    (new.len() as f32 > MIN_SEEN * s).then_some(Stroke { points: new })
}

/// The points moved to the middle of the ink where a staff line hides an edge of it, so that only a part was seen.
fn centered(view: &CleanStaff, points: &mut [(f32, f32)]) {
    /// Above and below, and whether a line hides them
    type Edges = (f32, f32, bool, bool);
    const NEAR: f32 = 0.25;
    const MAX_THICK: f32 = 0.6;
    const FARTHEST: f32 = 0.3;
    const LEAST: f32 = 0.06;
    const LEVEL: f32 = 0.5;
    const ROUGH: f32 = 0.03;
    let s = view.spacing;
    let (width, height) = (view.cover.width() as i32, view.cover.height() as i32);
    let known = |y: i32| is_clear(view, y);
    let dark = |x: i32, y: i32| known(y) && view.cover.at(x as usize, y as usize) >= 0.5;
    // First and last row of the ink, also beyond a line, and whether a line hides its edges
    let ink = |&(x, y): &(f32, f32)| {
        let (x, y) = (x as i32, y as i32);
        if !(0..width).contains(&x) {
            return None;
        }
        let start = (0..=(NEAR * s) as i32)
            .flat_map(|d| [y - d, y + d])
            .find(|&y| dark(x, y))?;
        let follow = |step: i32| {
            let (mut at, mut last) = (start, start);
            while dark(x, at + step) || (0..height).contains(&(at + step)) && !known(at + step) {
                at += step;
                if known(at) {
                    last = at;
                }
            }
            (last, at != last)
        };
        let ((top, above), (bottom, below)) = (follow(-1), follow(1));
        ((bottom - top) as f32 + 1.0 <= MAX_THICK * s).then_some((top as f32, bottom as f32 + 1.0, above, below))
    };
    let all: Vec<_> = points.iter().map(ink).collect();
    // Together with a line right beside it, the ink is thicker.
    let free = |i: &Edges| (i.0 as i32..i.1 as i32).all(known);
    let whole = |alone: bool| -> Vec<f32> {
        let whole = all.iter().flatten().filter(|i| !i.2 && !i.3 && (!alone || free(i)));
        whole.map(|i| i.1 - i.0).collect()
    };
    let mut thick = whole(true);
    if thick.len() < 5 {
        thick = whole(false);
    }
    if thick.len() < 5 {
        return;
    }
    thick.sort_by(f32::total_cmp);
    let half = thick[thick.len() / 2] / 2.0;
    let middle = |(p, i): (&(f32, f32), &Option<Edges>)| {
        let y = match *i {
            Some(i @ (top, bottom, false, false)) if free(&i) || bottom - top < 3.0 * half => (top + bottom) / 2.0,
            Some((_, bottom, true, false)) => bottom - half,
            Some((top, _, false, true)) => top + half,
            _ => return (*p, false),
        };
        let close = (y - p.1).abs() <= FARTHEST * s;
        ((p.0, if close { y } else { p.1 }), close)
    };
    let moved: Vec<((f32, f32), bool)> = points.iter().zip(&all).map(middle).collect();
    let far = moved
        .iter()
        .zip(&*points)
        .filter(|(m, p)| (m.0.1 - p.1).abs() > LEAST * s);
    if (far.count() as f32) < 0.25 * points.len() as f32 {
        return;
    }
    let rough = |points: &[(f32, f32)]| parabola(points, points[0].0).1;
    let before = points.to_vec();
    for p in points.iter_mut() {
        let near = moved.iter().filter(|m| m.1 && (m.0.0 - p.0).abs() <= LEVEL * s);
        let near: Vec<(f32, f32)> = near.map(|m| m.0).collect();
        if near.len() >= 6 {
            p.1 = parabola(&near, p.0).0[0];
        }
    }
    // On paper, it is not in the middle of anything.
    let bare = |points: &[(f32, f32)]| {
        let paper = |p: &&(f32, f32)| known(p.1 as i32) && !dark(p.0.max(0.0) as i32, p.1 as i32);
        points.iter().filter(paper).count()
    };
    if rough(points) > rough(&before) + ROUGH * s || bare(points) > bare(&before) {
        points.copy_from_slice(&before);
    }
}

/// Without the ends that lie on paper, as behind a staff line at which the curve ends
fn trimmed(view: &CleanStaff, points: &mut Vec<(f32, f32)>) {
    const PAPER: f32 = 0.15;
    const INK: f32 = 0.4;
    /// So much paper is there at least; more than the longest end is no mistake at the end.
    const LEAST: f32 = 0.25;
    const LONGEST: f32 = 1.5;
    const FAINT: f32 = 0.5;
    let s = view.spacing;
    let ink = |p: &(f32, f32)| {
        let rows = (p.1 as i32 - 1).max(0) as usize..=(p.1 as i32 + 1).max(0) as usize;
        let x = p.0.max(0.0) as usize;
        if x >= view.cover.width()
            || *rows.end() >= view.cover.height()
            || !rows.clone().all(|y| is_clear(view, y as i32))
        {
            return None;
        }
        if is_upright(view, p.0 as i32, p.1 as i32) {
            return None;
        }
        Some(rows.map(|y| view.cover.at(x, y)).fold(0.0, f32::max))
    };
    for _ in 0..2 {
        points.reverse();
        let end = points[points.len() - 1].0;
        let Some(k) = points.iter().rposition(|p| ink(p).is_some_and(|v| v >= INK)) else {
            continue;
        };
        let paper = points[k..].iter().filter(|p| ink(p).is_some_and(|v| v < PAPER)).count() as f32;
        if paper >= LEAST * s && (points[k].0 - end).abs() <= LONGEST * s && k > 2 {
            points.truncate(k + 1);
            continue;
        }
        // The other side of a staff line has to be nearly as dark.
        if let Some(line) = points[k..].iter().position(|p| ink(p).is_none()) {
            let limit = FAINT * ink(&points[k]).unwrap_or(0.0);
            let faint = points[k + line..].iter().filter_map(ink).all(|v| v < limit);
            let beyond = points[k + line..].iter().any(|p| ink(p).is_some());
            if faint && beyond && (LEAST * s..=LONGEST * s).contains(&(points[k].0 - end).abs()) && k > 2 {
                points.truncate(k + line);
            }
        }
    }
}

/// The points of an arc on the page.
fn on_page(view: &CleanStaff, arc: &Stroke) -> Vec<(f32, f32)> {
    let to_page = |p: (f32, f32)| view.geometry.to_page(p.0, p.1);
    filled(view, arc).into_iter().map(to_page).collect()
}

/// Points on the page in the view. The way there and back is not exact, but a point has to stay in its pixel.
fn in_view(view: &CleanStaff, points: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let exact = |v: f32| (v * 64.0).round() / 64.0;
    let place = |p: &(f32, f32)| view.geometry.from_page(p.0, p.1);
    points.iter().map(place).map(|p| (exact(p.0), exact(p.1))).collect()
}

/// Some points of a curve, all of them on the page, moved to the middle of its ink and without the ends on paper.
fn redrawn(view: &CleanStaff, points: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut points = in_view(view, points);
    if !view.written && points.len() > 3 {
        centered(view, &mut points);
        trimmed(view, &mut points);
    }
    let step = (points.len() / 24).max(1);
    let some = points.iter().step_by(step).chain(points.last());
    some.map(|p| view.geometry.to_page(p.0, p.1)).collect()
}

/// Longer level ink is a line of a staff, in staff spacings.
const LEVEL: f32 = 1.5;

/// The ink around a curve, for following it beyond its ends
#[derive(Clone, Copy)]
struct Around<'a> {
    view: &'a CleanStaff,
    /// Middle and size of the heads close to it
    heads: &'a [(f32, f32, f32)],
    /// Middle and radius of the augmentation dots close to its ends
    dots: &'a [(f32, f32, f32)],
    /// Usual height of its ink in a column
    thick: f32,
    /// It lies on a staff line at this end, see [`Around::on_line`].
    along: bool,
}

impl Around<'_> {
    fn dark(&self, x: i32, y: i32) -> bool {
        const INK: f32 = 0.4;
        let inside = (0..self.view.cover.width() as i32).contains(&x) && is_clear(self.view, y);
        inside && self.view.cover.at(x as usize, y as usize) >= INK
    }

    /// Rows of ink above and below a place, also behind a staff line
    fn rows(&self, x: i32, y: i32) -> (i32, i32) {
        let height = self.view.cover.height() as i32;
        let on = |y: i32| self.dark(x, y) || (0..height).contains(&y) && !is_clear(self.view, y);
        let side = |step: i32| {
            let all = (1..=self.view.spacing as i32).take_while(|d| on(y + step * d));
            // A single row behind a line is only its rough edge.
            let edge = |d: i32| !is_clear(self.view, y + step * (d - 1)) && !on(y + step * (d + 1));
            let own = all.filter(|d| self.dark(x, y + step * d) && !(self.along && edge(*d)));
            own.last().unwrap_or(0)
        };
        (side(-1), side(1))
    }

    /// Columns of ink to the left and right of a place
    fn level(&self, x: i32, y: i32) -> usize {
        let side = |step: i32| {
            (1..=self.view.spacing as i32)
                .take_while(|d| self.dark(x + step * d, y))
                .count()
        };
        side(-1) + side(1)
    }

    /// Width of a stroke, across it
    fn width(&self, x: i32, y: i32) -> f32 {
        let (above, below) = self.rows(x, y);
        let (high, long) = ((above + below + 1) as f32, self.level(x, y) as f32 + 1.0);
        high * long / high.hypot(long)
    }

    /// Is it part of a beam or of something as large?
    fn is_blob(&self, x: i32, y: i32) -> bool {
        const HIGH: f32 = 0.42;
        const WIDE: f32 = 0.6;
        let s = self.view.spacing;
        let (above, below) = self.rows(x, y);
        (above + below) as f32 > (HIGH * s).max(1.6 * self.thick) && self.level(x, y) as f32 > WIDE * s
    }

    /// Is it in a head of `size` times its usual size, or in a dot?
    fn in_head(&self, x: f32, y: f32, size: f32) -> bool {
        /// Half the width and height of a head
        const HEAD: (f32, f32) = (0.8, 0.6);
        let s = size * self.view.spacing;
        self.heads.iter().any(|h| {
            let (width, height) = (HEAD.0 * h.2 * s, HEAD.1 * h.2.min(1.0) * s);
            ((x - h.0) / width).powi(2) + ((y - h.1) / height).powi(2) < 1.0
        }) || self.dots.iter().any(|d| (x - d.0).hypot(y - d.1) <= d.2 + 1.0)
    }

    /// Does this lead up or down to a head along its stem?
    fn on_stem(&self, x: f32, y: f32, step: i32) -> bool {
        /// Place of a stem from the middle of a head, how far it can be off, and its length
        const STEM: (f32, f32, f32) = (0.6, 0.25, 3.5);
        let s = self.view.spacing;
        self.heads.iter().any(|h| {
            let far = (h.1 - y) * step.signum() as f32;
            ((x - h.0).abs() - STEM.0 * h.2 * s).abs() < STEM.1 * s && (0.0..STEM.2 * s).contains(&far)
        })
    }

    /// Is it part of a stem, or of something else that goes far up and down?
    fn is_upright(&self, x: i32, y: i32) -> bool {
        /// Height of anything, and of something as thin as a stem
        const HIGH: (f32, f32) = (1.2, 0.8);
        const THIN: f32 = 0.3;
        let s = self.view.spacing;
        let high = |x: i32| {
            let (above, below) = self.rows(x, y);
            let thin = |y: i32| self.level(x, y) as f32 <= THIN * s;
            let both = thin(y - above + 1) && thin(y + below - 1);
            (above + below) as f32 > if both { HIGH.1 } else { HIGH.0 } * s
        };
        (x - 1..=x + 1).any(|x| self.dark(x, y) && high(x))
    }

    /// Is this beside a head outside the staff, where its ledger lines are?
    fn has_ledger(&self, p: (f32, f32)) -> bool {
        const BESIDE: f32 = 1.6;
        let s = self.view.spacing;
        let line = |i: usize| self.view.geometry.line_y(i);
        let outside = p.1 < line(0) - 0.7 * s || p.1 > line(LINES - 1) + 0.7 * s;
        let near = |h: &(f32, f32, f32)| (h.0 - p.0).abs() < BESIDE * s && (h.1 - p.1).abs() < 0.7 * s;
        outside && self.heads.iter().any(near)
    }

    fn is_bar(&self, x: i32) -> bool {
        let line = |i: usize| self.view.geometry.line_y(i) as i32;
        let rows = (line(0)..=line(LINES - 1)).filter(|&y| is_clear(self.view, y));
        let (all, on) = rows.fold((0, 0), |n, y| (n.0 + 1, n.1 + i32::from(self.dark(x, y))));
        on * 10 >= all * 9
    }

    /// Does the drawn curve lie on ink here that can be its own?
    fn is_on(&self, p: &(f32, f32)) -> bool {
        let (x, y) = (p.0 as i32, p.1 as i32);
        (y - 1..=y + 1).any(|y| self.dark(x, y)) && !self.is_blob(x, y)
    }

    /// Is there a trace of ink, as at the thin end of a curve?
    fn is_faint(&self, p: &(f32, f32)) -> bool {
        const TRACE: f32 = 0.1;
        let (x, y) = (p.0 as usize, p.1 as usize);
        let rows = y.saturating_sub(1)..(y + 2).min(self.view.cover.height());
        x < self.view.cover.width()
            && !self.is_blob(x as i32, y as i32)
            && rows.into_iter().any(|y| self.view.cover.at(x, y) >= TRACE)
    }

    /// The same if the curve and a staff line are one thick line at its end
    fn on_line(&self, (x, y): (f32, f32)) -> Option<Self> {
        let own = Self { along: true, ..*self };
        let place = (x as i32, y as i32);
        (own.is_on_line(place) && self.level(place.0, place.1) as f32 > LEVEL * self.view.spacing).then_some(own)
    }

    /// Is this the edge of a staff line and a curve? A line alone is thinner.
    fn is_on_line(&self, (x, y): (i32, i32)) -> bool {
        let (above, below) = self.rows(x, y);
        // A faint row can be between them.
        let line = (y - above - 2..=y + below + 2).any(|y| !is_clear(self.view, y));
        line && self.dark(x, y) && (above + below + 1) as f32 >= 0.9 * self.thick
    }

    /// [`Around::way_on`], again and again as long as the curve lies on a staff line
    fn way_along(&self, start: (f32, f32), slope: f32, out: i32, sign: i32) -> Vec<(i32, i32)> {
        let mut way = self.way_on(start, slope, out, sign);
        let mut from = start.0 as i32;
        while let Some(&(x, y)) = way.last() {
            let far = (x - from).abs() as f32 >= self.view.spacing;
            if !far || !self.is_on_line((x, y)) {
                break;
            }
            let next = self.way_on((x as f32, y as f32), 0.0, out, sign);
            if next.is_empty() {
                break;
            }
            way.extend(next);
            from = x;
        }
        way
    }

    /// The best way on along the ink from the end of a curve: to the left or right (`out` is -1 or 1), beginning with this
    /// slope and always bending to the same side (`sign` is 1 for downwards)
    fn way_on(&self, start: (f32, f32), slope: f32, out: i32, sign: i32) -> Vec<(i32, i32)> {
        /// Longest way
        const REACH: f32 = 3.0;
        /// Steps from one slope to the next, and the steepest one
        const TURN: f32 = 0.25;
        const STEEPEST: i32 = 12;
        /// What a column on ink, on paper and on a hidden row adds, and what a turn takes away
        const GAIN: (f32, f32, f32) = (0.9, -1.2, -0.05);
        const COST: f32 = 0.06;
        /// So many rows of paper, and hidden columns in staff spacings, can follow each other.
        const GAPS: (i32, f32) = (2, 1.0);
        /// An end that is as steep as this does not get much steeper.
        const BENT: (f32, i32) = (0.7, 3);
        /// Columns of ink that are needed behind so many without
        const BEHIND: (usize, usize) = (4, 3);
        const BEHIND_GAP: (f32, f32) = (0.25, 0.35);
        /// Behind a gap as long as this, the ink has this part of the usual width of the curve.
        const FAR: f32 = 0.6;
        const OWN: (f32, f32) = (0.2, 0.97);
        let (view, s) = (self.view, self.view.spacing);
        let height = view.cover.height() as i32;
        let begin = ((slope / TURN).round() as i32).clamp(-STEEPEST, STEEPEST);
        let steepest = if slope.abs() < BENT.0 {
            STEEPEST
        } else {
            STEEPEST.min(begin.abs() + BENT.1)
        };
        // The best way to each height with each slope, column by column
        let half = (2.0 * REACH * s) as i32;
        let (rows, slopes) = (2 * half + 1, 2 * STEEPEST + 1);
        let place = |row: i32, slope: i32| (row * slopes + slope + STEEPEST) as usize;
        let mut score = vec![f32::MIN; (rows * slopes) as usize];
        for m in (begin - 3).max(-STEEPEST)..=(begin + 3).min(STEEPEST) {
            score[place(half, m)] = -COST * (m - begin).abs() as f32;
        }
        let mut idle = vec![(0, 0); score.len()];
        let mut from: Vec<Vec<i32>> = Vec::new();
        let mut best = (0.0, 0, 0, 0);
        for i in 1..=(REACH * s) as i32 {
            let x = start.0 as i32 + out * i;
            let bar = self.is_bar(x);
            let mut next = vec![f32::MIN; score.len()];
            let mut back = vec![0; score.len()];
            let mut rest = vec![(0, 0); score.len()];
            // Only few of the rows are reached.
            let mut uprights: Vec<Option<bool>> = vec![None; rows as usize];
            let mut runs: Vec<Option<Option<(i32, i32)>>> = vec![None; rows as usize];
            let run = |y: i32| (self.dark(x, y) && !self.is_blob(x, y)).then(|| self.rows(x, y));
            for (row, m) in (0..rows).flat_map(|row| (-STEEPEST..=STEEPEST).map(move |m| (row, m))) {
                let old = score[place(row, m)];
                if old < best.0 - 4.0 {
                    continue;
                }
                for n in (m - 2).max(-steepest)..=(m + 2).min(steepest) {
                    // Parts of rows are passed on to the next column.
                    let step = (n as f32 * TURN * i as f32).round() - (n as f32 * TURN * (i - 1) as f32).round();
                    let to = row + step as i32;
                    let y = start.1 as i32 + to - half;
                    if (n - m) * sign < 0 || !(0..rows).contains(&to) || !(0..height).contains(&y) {
                        continue;
                    }
                    // Paper on a steep way to this row
                    let between = (1..(step as i32).abs()).map(|d| y - d * step.signum() as i32);
                    let skipped = between.filter(|&y| is_clear(view, y) && !self.dark(x, y)).count() as i32;
                    let steep = n.abs() as f32 * TURN > 1.5;
                    let (paper, hidden) = idle[place(row, m)];
                    let (gain, idle) =
                        if self.in_head(x as f32, y as f32, 1.0) || steep && self.on_stem(x as f32, y as f32, n) {
                            continue;
                        } else if bar || !is_clear(view, y) {
                            (GAIN.2, (paper + skipped, hidden + 1))
                        } else if *uprights[to as usize].get_or_insert_with(|| self.is_upright(x, y)) {
                            // It can lead across a stem, but not along it.
                            if n.abs() as f32 * TURN > 1.0 {
                                continue;
                            }
                            (GAIN.2, (paper + skipped, hidden + 1))
                        } else if let Some((above, below)) = *runs[to as usize].get_or_insert_with(|| run(y)) {
                            let limit = 1.6 * self.thick * (1.0 + (n as f32 * TURN).powi(2)).sqrt() + 2.0;
                            if (above + below) as f32 > limit.min(0.9 * s) {
                                continue;
                            }
                            // The rough edge of a line
                            let edge = n.abs() < 2 && (!is_clear(view, y - 1) || !is_clear(view, y + 1));
                            match (edge, skipped) {
                                (true, _) => (GAIN.2, (paper, hidden + 1)),
                                (_, 0) => (GAIN.0, (0, 0)),
                                _ => (GAIN.0, (paper + skipped, 0)),
                            }
                        } else if self.dark(x, y) {
                            continue;
                        } else {
                            (GAIN.1, (paper + skipped + 1, hidden))
                        };
                    let value = old + gain - COST * (n - m).abs() as f32;
                    let at = place(to, n);
                    if idle.0 <= GAPS.0 && idle.1 as f32 <= GAPS.1 * s && value > next[at] {
                        (next[at], back[at], rest[at]) = (value, place(row, m) as i32, idle);
                        if value > best.0 {
                            best = (value, i, to, n);
                        }
                    }
                }
            }
            (score, idle) = (next, rest);
            from.push(back);
        }
        let mut at = place(best.2, best.3) as i32;
        let mut way = Vec::new();
        for i in (1..=best.1).rev() {
            way.push((start.0 as i32 + out * i, start.1 as i32 + at / slopes - half));
            at = from[(i - 1) as usize][at as usize];
        }
        way.reverse();
        // Ink that only begins behind a stem is its flag.
        let on = |p: &(i32, i32)| self.dark(p.0, p.1);
        let stem = way.iter().position(|p| !self.is_bar(p.0) && self.is_upright(p.0, p.1));
        if let Some(i) = stem {
            let own = i - way[..i].iter().rev().take_while(|p| on(p)).count();
            if own > 0 && i - own < BEHIND.0 {
                way.truncate(own);
            }
        }
        // The rough edge of a line, or a line of another staff
        let edge = |y: i32| !is_clear(view, y - 1) || !is_clear(view, y + 1);
        let line = |p: (i32, i32)| self.level(p.0, p.1) as f32 > LEVEL * s && !(self.along && self.is_on_line(p));
        let trim = |way: &mut Vec<(i32, i32)>| {
            while let Some(&b) = way.last() {
                let flat = (way[way.len().saturating_sub(4)].1 - b.1).abs() <= 1;
                if on(&b) && !line(b) && !(flat && edge(b.1)) {
                    break;
                }
                way.pop();
            }
        };
        trim(&mut way);
        // A bit of ink behind a line or a gap can be anything.
        let dark = |p: &&(i32, i32)| self.dark(p.0, p.1);
        let last = way.iter().rev().take_while(dark).count();
        let before = &way[..way.len() - last];
        let gap = before.iter().rev().take_while(|p| !dark(p)).count();
        let paper = |p: &(i32, i32)| is_clear(view, p.1) && !self.is_bar(p.0);
        let papers = before[before.len() - gap..].iter().filter(|p| paper(p)).count();
        let least = match papers {
            0 if gap < BEHIND.1 => 0.0,
            0 => BEHIND.0 as f32,
            n if n < gap => BEHIND_GAP.0 * s,
            _ => BEHIND_GAP.1 * s,
        };
        // A flag or a dot is thicker than the end of a curve, and the edge of a line is thinner.
        let mut wide: Vec<f32> = way[before.len()..].iter().map(|&(x, y)| self.width(x, y)).collect();
        wide.sort_by(f32::total_cmp);
        let own = |w: &f32| (OWN.0 * self.thick..OWN.1 * self.thick).contains(w);
        let other = gap as f32 > FAR * s && !wide.get(last / 2).is_some_and(own);
        if (last as f32) < least || other {
            way.truncate(before.len() - gap);
            trim(&mut way);
        }
        way
    }
}

/// Middle and size of the heads of a staff and the ones beside it that are close to a part from the first to the second place
fn heads_near(view: &CleanStaff, staff: usize, heads: &[NoteHead], [left, right]: [f32; 2]) -> Vec<(f32, f32, f32)> {
    const FAR: f32 = 4.0;
    const WHOLE: f32 = 1.3;
    let size = |h: &NoteHead| {
        h.size
            * if h.kind[0].value == crate::HeadKind::Whole {
                WHOLE
            } else {
                1.0
            }
    };
    let own = heads.iter().filter(|h| h.staff.abs_diff(staff) <= 1);
    own.map(|h| (view.geometry.from_page(h.x, h.y), size(h)))
        .map(|((x, y), size)| (x, y, size))
        .filter(|h| (left - FAR * view.spacing..right + FAR * view.spacing).contains(&h.0))
        .collect()
}

/// Middle and radius of the dots of the dotted notes that are close to one of these places: small, round and on their own
fn dots_near(view: &CleanStaff, staff: usize, heads: &[NoteHead], ends: [(f32, f32); 2]) -> Vec<(f32, f32, f32)> {
    /// Where they are from the middle of the head, to the right and up or down
    const BESIDE: (f32, f32) = (0.7, 2.8);
    const OFF: f32 = 0.9;
    const SIZE: (f32, f32) = (0.3, 0.65);
    const NEAR: f32 = 1.5;
    let s = view.spacing;
    let (width, height) = (view.cover.width() as i32, view.cover.height() as i32);
    let dark = |x: i32, y: i32| {
        (0..width).contains(&x) && is_clear(view, y) && y < height && view.cover.at(x as usize, y as usize) >= 0.4
    };
    let dotted = heads.iter().filter(|h| h.dots > 0 && h.staff.abs_diff(staff) <= 1);
    let mut out: Vec<(f32, f32, f32)> = Vec::new();
    for (x, y) in dotted.map(|h| view.geometry.from_page(h.x, h.y)) {
        let places = ((x + BESIDE.0 * s) as i32..(x + BESIDE.1 * s) as i32)
            .flat_map(|q| ((y - OFF * s) as i32..=(y + OFF * s) as i32).map(move |r| (q, r)));
        for (q, r) in places {
            let is_near = ends.iter().any(|e| (e.0 - q as f32).hypot(e.1 - r as f32) < NEAR * s);
            let known = out.iter().any(|d| (d.0 - q as f32).hypot(d.1 - r as f32) < d.2 + 1.0);
            if !is_near || known || !dark(q, r) {
                continue;
            }
            // All of its ink, unless it is larger than a dot
            let mut ink = vec![(q, r)];
            let mut i = 0;
            let most = (SIZE.1 * s).powi(2) as usize;
            while i < ink.len() && ink.len() <= most {
                let (a, b) = ink[i];
                for p in [(a - 1, b), (a + 1, b), (a, b - 1), (a, b + 1)] {
                    if dark(p.0, p.1) && !ink.contains(&p) {
                        ink.push(p);
                    }
                }
                i += 1;
            }
            let side = |of: fn(&(i32, i32)) -> i32| {
                let all = ink.iter().map(of);
                let (a, b) = all.fold((i32::MAX, i32::MIN), |m, v| (m.0.min(v), m.1.max(v)));
                ((a + b + 1) as f32 / 2.0, (b - a + 1) as f32)
            };
            let ((x, wide), (y, high)) = (side(|p| p.0), side(|p| p.1));
            let fits = |v: f32| (SIZE.0 * s..=SIZE.1 * s).contains(&v);
            if ink.len() <= most && fits(wide) && fits(high) && wide < 2.0 * high {
                out.push((x, y, wide.max(high) / 2.0));
            }
        }
    }
    out
}

/// Follows both ends of a curve along its ink, behind staff lines and barlines and around the bend at its end, up to a head.
/// Gives nothing if both are whole. `heads` and `dots`: middle and size of those close to it
fn grown(
    view: &CleanStaff,
    part: &[(f32, f32)],
    heads: &[(f32, f32, f32)],
    dots: &[(f32, f32, f32)],
) -> Option<Vec<(f32, f32)>> {
    /// Longest end that can be wrong
    const LONGEST: f32 = 1.5;
    /// So much ink is on the way on, or so much paper on the end
    const LEAST: f32 = 0.25;
    const SMOOTH: f32 = 0.4;
    /// Part of the curve that tells its slope
    const SLOPE: f32 = 0.4;
    /// An end that leaves the curve is not longer; the slope before and how much less it is behind, and how far it is away
    const ASTRAY: f32 = 3.0;
    const BENT: (f32, f32) = (0.4, 0.3);
    const APART: f32 = 0.2;
    /// Largest height and least width of a part along a ledger line, and the slope before it
    const LEDGER: (f32, f32, f32) = (0.12, 0.5, 0.2);
    /// Most of its width that an end can add
    const GROWTH: f32 = 0.4;
    /// Length that is certain if all of it is ink
    const SHORT: f32 = 0.5;
    /// An end so close to a head lies along its edge.
    const CLOSE: f32 = 1.2;
    /// The end of a curve is this close to its note.
    const BESIDE: f32 = 2.0;
    let s = view.spacing;
    // One point for each column
    let mut points: Vec<(f32, f32)> = Vec::new();
    for w in part.windows(2) {
        let n = (w[1].0 - w[0].0).abs().ceil().max(1.0) as usize;
        let place = |a: f32, b: f32, i: usize| a + (b - a) * i as f32 / n as f32;
        points.extend((0..n).map(|i| (place(w[0].0, w[1].0, i), place(w[0].1, w[1].1, i))));
    }
    points.extend(part.last());
    if points.len() < 12 || part.windows(2).any(|w| w[1].0 < w[0].0) {
        return None;
    }
    let mut ink = Around {
        view,
        heads,
        dots,
        thick: 0.0,
        along: false,
    };
    let on = points
        .iter()
        .map(|p| (p.0 as i32, p.1 as i32))
        .filter(|p| ink.dark(p.0, p.1));
    let mut thick: Vec<i32> = on.map(|p| ink.rows(p.0, p.1)).map(|r| r.0 + r.1 + 1).collect();
    if thick.len() < 5 {
        return None;
    }
    thick.sort_unstable();
    ink.thick = (thick[thick.len() / 2] as f32).min(0.4 * s);
    let middle = points[points.len() / 2].1;
    let sign = if 2.0 * middle < points[0].1 + points[points.len() - 1].1 {
        1
    } else {
        -1
    };
    let width = points[points.len() - 1].0 - points[0].0;
    let mut changed = false;
    for _ in 0..2 {
        points.reverse();
        let whole = points.len();
        let end = points[whole - 1].0;
        let out = if end > points[0].0 { 1 } else { -1 };
        let slope = |k: usize| {
            let far = points[..k].iter().rfind(|p| (p.0 - points[k].0).abs() >= SLOPE * s);
            let before = far.unwrap_or(&points[0]);
            (points[k].1 - before.1) / (points[k].0 - before.0).abs().max(1.0)
        };
        let is_end = |k: usize| k >= 12 && (points[k].0 - end).abs() <= LONGEST * s;
        // Not in a head, and on its own ink
        let Some(outside) = points.iter().rposition(|p| !ink.in_head(p.0, p.1, 1.0)) else {
            continue;
        };
        let Some(k) = points[..=outside].iter().rposition(|p| ink.is_on(p)) else {
            continue;
        };
        if !is_end(k) {
            continue;
        }
        // The ink of a stem or barline at the end is none of its own, if there is only paper behind it.
        let upright = |p: &(f32, f32)| ink.is_upright(p.0 as i32, p.1 as i32);
        let own = |p: &(f32, f32)| ink.is_on(p) && is_clear(view, p.1 as i32) && !upright(p);
        let last = points[..=k].iter().rposition(own).filter(|&i| is_end(i));
        let beyond = points[k + 1..].iter().filter(|p| is_clear(view, p.1 as i32)).count();
        let past = last.filter(|&i| beyond > 1 && points[i + 1..=k].iter().any(upright));
        let k = past.unwrap_or(k);
        let seen = |way: &[(i32, i32)]| way.iter().filter(|p| ink.dark(p.0, p.1)).count() as f32 >= LEAST * s;
        // Behind the bend, it can have gone on along a line, while its own ink leads farther down.
        let steep = |k: usize| sign as f32 * slope(k);
        let first = points
            .partition_point(|p| (p.0 - end).abs() > ASTRAY * s)
            .max(12)
            .min(k);
        // The part along a ledger line, which begins behind the bend, is none of the curve.
        let ledger = (first..k)
            .rev()
            .take_while(|&i| (points[i].1 - points[k].1).abs() < LEDGER.0 * s)
            .last()
            .filter(|&i| (points[k].0 - points[i].0).abs() >= LEDGER.1 * s && ink.has_ledger(points[k]));
        let along = ledger.filter(|&i| (first..=i).any(|i| steep(i) >= LEDGER.2));
        let (last, outside) = (along.unwrap_or(k), along.unwrap_or(outside));
        let bend = (first..=last).rev().max_by(|&a, &b| steep(a).total_cmp(&steep(b)))?;
        let astray = steep(bend) >= BENT.0 && steep(k) < steep(bend) - BENT.1;
        let other = astray
            .then(|| ink.way_on(points[bend], slope(bend), out, sign))
            .filter(|way| {
                let at = |x: i32| points[bend..].iter().find(|p| p.0 as i32 == x).map(|p| p.1);
                let apart = |p: &&(i32, i32)| at(p.0).is_some_and(|y| (p.1 as f32 - y) * sign as f32 > APART * s);
                seen(way) && way.iter().filter(apart).any(|p| ink.dark(p.0, p.1))
            });
        let on_line = ink.on_line(points[k]);
        let (k, way) = match other {
            None if along.is_some() => {
                // Its own ink leaves that line before the drawn curve reaches it.
                let far = |i: &usize| (points[last].0 - points[*i].0).abs() >= SLOPE * s;
                let before = (first..last).rev().find(far).unwrap_or(first);
                match ink.way_on(points[before], slope(before), out, sign) {
                    way if seen(&way) => (before, way),
                    _ => (last, Vec::new()),
                }
            }
            Some(way) => (bend, way),
            None if astray || ink.in_head(points[k].0, points[k].1, CLOSE) => (k, Vec::new()),
            None => match &on_line {
                Some(ink) => (k, ink.way_along(points[k], slope(k), out, sign)),
                None => (k, ink.way_on(points[k], slope(k), out, sign)),
            },
        };
        let bare = |p: &&(f32, f32)| is_clear(view, p.1 as i32) && !ink.is_on(p) && !ink.is_faint(p);
        // One that is longer has to be ink wherever no line hides it, and to lead to a note.
        let whole_way = || {
            let clear = way.iter().filter(|p| is_clear(view, p.1));
            let on = way.iter().filter(|p| ink.dark(p.0, p.1)).count();
            let to_note = |p: &(i32, i32)| ink.in_head(p.0 as f32, p.1 as f32, BESIDE);
            on == clear.count() && way.last().is_some_and(to_note) && !ink.in_head(points[k].0, points[k].1, BESIDE)
        };
        // Ink as thick as the curve along a staff line is its own.
        let own = |p: &&(i32, i32)| on_line.is_some_and(|ink| ink.is_on_line(**p));
        let added = way.len() - way.iter().filter(own).count();
        // A short tie can be cut off at both sides of its belly.
        let short_way = || added as f32 <= SHORT * s && way.iter().all(|p| !is_clear(view, p.1) || ink.dark(p.0, p.1));
        if seen(&way) && (added as f32 <= GROWTH * width || short_way() || whole_way()) {
            points.truncate(k + 1);
            points.extend(way.iter().map(|&(x, y)| {
                let (above, below) = ink.rows(x, y);
                let free = ink.dark(x, y) && (above + below) as f32 <= 1.6 * ink.thick;
                let off = if free { (below - above) as f32 / 2.0 } else { 0.0 };
                (x as f32 + 0.5, y as f32 + 0.5 + off)
            }));
            let rough = points.clone();
            for p in &mut points[k.saturating_sub((SMOOTH * s) as usize)..] {
                let near = rough.iter().filter(|q| (q.0 - p.0).abs() <= SMOOTH * s);
                let near: Vec<(f32, f32)> = near.copied().collect();
                if near.len() >= 6 {
                    p.1 = parabola(&near, p.0).0[0];
                }
            }
            changed = true;
        } else {
            let paper = points[k + 1..].iter().filter(bare).count() as f32;
            points.truncate(
                if past.is_some() || paper >= LEAST * s {
                    k
                } else {
                    outside
                } + 1,
            );
            changed |= points.len() < whole;
        }
    }
    changed.then(|| some(&points, part[part.len() / 2].0, s))
}

/// Adds the faint tips of a curve that ends at a staff line but was printed up to the other side of it. Is there any?
fn tips_behind_lines(
    view: &CleanStaff,
    heads: &[(f32, f32, f32)],
    signs: &[[f32; 4]],
    points: &mut Vec<(f32, f32)>,
) -> bool {
    /// Distance of the end from the line, and of the tip
    const NEAR: f32 = 0.45;
    const TIP: Range<f32> = 0.15..0.65;
    /// How far away the tip is to the side, and how much farther it can be from one row to the next
    const ASIDE: Range<f32> = 0.0..1.2;
    const STEP: f32 = 0.2;
    /// How much darker it is than the paper at both sides, right behind the line and farther away, and how far away that is
    const CONTRAST: (f32, f32) = (0.12, 0.07);
    const PAPER: f32 = 0.45;
    const MIN_ROWS: f32 = 0.1;
    /// Slope of the tip, compared with the one of so much of the curve before it
    const STEEPER: f32 = 0.6;
    const BEFORE: f32 = 0.5;
    /// Height above the tip in which a stem goes on
    const BEYOND: f32 = 0.4;
    const DARK: f32 = 0.45;
    let s = view.spacing;
    if points.len() < 3 {
        return false;
    }
    let at = |x: f32, y: i32| {
        let inside = (0..view.cover.width() as i32).contains(&(x as i32)) && is_clear(view, y);
        if inside {
            view.cover.at(x as usize, y as usize)
        } else {
            0.0
        }
    };
    let ink = Around {
        view,
        heads,
        dots: &[],
        thick: 0.2 * s,
        along: false,
    };
    let bow = Stroke { points: points.clone() };
    let sign = if bow.arch() < 0.0 { 1.0 } else { -1.0 };
    let mut any = false;
    for _ in 0..2 {
        points.reverse();
        let end = points[points.len() - 1];
        let out = (end.0 - points[0].0).signum();
        // Its distance from the line towards the tip: the end is before it, on it or right behind it.
        let far = |l: &f32| sign * (end.1 - l) / s;
        let Some(line) = (0..LINES)
            .map(|l| view.geometry.line_y(l))
            .find(|l| (-NEAR..TIP.start).contains(&far(l)))
        else {
            continue;
        };
        let rows = (TIP.start * s) as i32..(TIP.end * s) as i32;
        let mut tip: Vec<(f32, f32)> = Vec::new();
        for y in rows
            .map(|d| (line + sign * d as f32) as i32)
            .filter(|&y| is_clear(view, y))
        {
            let contrast = |x: f32| at(x, y) - at(x - PAPER * s, y).max(at(x + PAPER * s, y));
            let from = tip.last().map_or(ASIDE.start * s, |t| out * (t.0 - end.0) - 1.0);
            let to = tip.last().map_or(ASIDE.end * s, |_| from + STEP * s + 1.0);
            let place = |d: i32| end.0 + out * d as f32;
            let best = (from as i32..=to as i32).max_by(|&a, &b| contrast(place(a)).total_cmp(&contrast(place(b))));
            // It fades. A head behind it does not.
            let fits = |x: &f32| {
                let least = if tip.is_empty() { CONTRAST.0 } else { CONTRAST.1 };
                let fades = tip.last().is_none_or(|t| at(*x, y) <= at(t.0, t.1 as i32));
                contrast(*x) >= least && fades && !ink.in_head(*x, y as f32, 1.0)
            };
            let Some(x) = best.map(place).filter(fits) else {
                break;
            };
            tip.push((x, y as f32 + 0.5));
        }
        // Free paper between the curve and the tip
        let apart = tip.first().is_some_and(|t| {
            let n = (t.0 - end.0).abs().max((t.1 - end.1).abs()) as i32;
            let on_way = |i: i32| {
                (
                    end.0 + (t.0 - end.0) * i as f32 / n as f32,
                    end.1 + (t.1 - end.1) * i as f32 / n as f32,
                )
            };
            let free = |(x, y): (f32, f32)| {
                let around = (-1..=1).flat_map(|a| (-1..=1).map(move |b| (a, b)));
                is_clear(view, y as i32)
                    && around
                        .into_iter()
                        .all(|(a, b)| at(x + a as f32, y as i32 + b) < CONTRAST.0)
            };
            (1..n).filter(|&i| free(on_way(i))).count() > 1
        });
        // Towards its ends, a curve only gets steeper.
        let steep = |a: (f32, f32), b: (f32, f32)| sign * (b.1 - a.1) / (out * (b.0 - a.0)).max(1.0);
        let before = points.iter().rev().find(|p| out * (end.0 - p.0) >= BEFORE * s);
        let bends = |last: (f32, f32)| before.is_none_or(|p| steep(end, last) >= STEEPER * steep(*p, end));
        let in_sign = tip.iter().any(|p| {
            let inside = |b: &[f32; 4]| (b[0] - 1.0..=b[2] + 1.0).contains(&p.0) && (b[1]..=b[3]).contains(&p.1);
            signs.iter().any(inside)
        });
        // A stem goes straight on beyond the tip, up to its head at the least.
        let stem = tip.first().zip(tip.last()).is_some_and(|(a, b)| {
            let rows = (TIP.end * s) as i32..((TIP.end + BEYOND) * s) as i32;
            let mut rows = rows
                .map(|d| (line + sign * d as f32) as i32)
                .filter(|&y| is_clear(view, y));
            let dark = |y: i32| !ink.in_head(a.0, y as f32, 1.0) && (-1..=1).any(|d| at(a.0 + d as f32, y) >= DARK);
            (a.0 - b.0).abs() <= 1.0 && rows.clone().count() > 1 && rows.all(dark)
        });
        let upright = stem || tip.iter().any(|p| ink.is_upright(p.0 as i32, p.1 as i32));
        if let [first, .., last] = tip[..]
            && tip.len() as f32 >= MIN_ROWS * s
            && !upright
            && !in_sign
            && !apart
            && bends(last)
            && out * (last.0 - end.0) >= 0.1 * s
            && out * (last.0 - first.0) >= 0.0
        {
            points.extend([first, last]);
            any = true;
        }
    }
    any
}

/// Some of the points of a curve, more of them close to its ends, which are bent. The one closest to `middle` is in the middle,
/// since corrections by hand find the curve there.
fn some(points: &[(f32, f32)], middle: f32, s: f32) -> Vec<(f32, f32)> {
    const MOST: usize = 30;
    /// Distance of the first two in staff spacings
    const FIRST: f32 = 0.2;
    let far = |i: &usize| (points[*i].0 - middle).abs();
    let k = (0..points.len()).min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(0);
    let sides = [k, points.len() - 1 - k];
    let n = (sides[0].min(sides[1]) / 2).clamp(1, MOST);
    let step = |side: usize, i: usize| {
        let bend = (side as f32 / (FIRST * s)).ln() / (n.max(2) as f32).ln();
        (side as f32 * (i as f32 / n as f32).powf(bend.clamp(1.0, 2.0))).round() as usize
    };
    let left = (0..n).map(|i| step(sides[0], i));
    let right = (0..n).rev().map(|i| points.len() - 1 - step(sides[1], i));
    left.chain([k]).chain(right).map(|i| points[i]).collect()
}

/// Two straight lines with a corner between them: the line of a glissando with the ledger line that it leads to.
fn has_corner(arc: &Stroke, s: f32) -> bool {
    const MIN_BOW: f32 = 0.5;
    /// The sides of a curve are about a quarter as high as the whole curve.
    const MAX_SIDES: f32 = 0.12;
    let bow = |a: (f32, f32), b: (f32, f32), p: (f32, f32)| {
        let length = (b.0 - a.0).hypot(b.1 - a.1).max(1.0);
        ((p.0 - a.0) * (b.1 - a.1) - (p.1 - a.1) * (b.0 - a.0)).abs() / length
    };
    let (Some(&a), Some(&b)) = (arc.points.first(), arc.points.last()) else {
        return false;
    };
    let highest = |points: &[(f32, f32)], a, b| {
        let all = points.iter().map(|&p| bow(a, b, p)).enumerate();
        all.fold((0, 0.0), |m, p| if p.1 > m.1 { p } else { m })
    };
    let (corner, height) = highest(&arc.points, a, b);
    let c = arc.points[corner];
    let sides = [(&arc.points[..=corner], a, c), (&arc.points[corner..], c, b)];
    height >= MIN_BOW * s && sides.iter().all(|&(p, a, b)| highest(p, a, b).1 <= MAX_SIDES * height)
}

/// Steep and almost straight, with a gap: strokes of two letters.
fn across_letters(arc: &Stroke, s: f32) -> bool {
    const MIN_SLOPE: f32 = 0.42;
    // Slurs at the end of a line can have a smaller one where they cross a staff line.
    const MIN_GAP: f32 = 0.4;
    const MAX_BOW: f32 = 0.25;
    let (Some(&a), Some(&b)) = (arc.points.first(), arc.points.last()) else {
        return false;
    };
    let width = (b.0 - a.0).max(1.0);
    let length = (b.0 - a.0).hypot(b.1 - a.1).max(1.0);
    let bow = |p: &(f32, f32)| ((p.0 - a.0) * (b.1 - a.1) - (p.1 - a.1) * (b.0 - a.0)).abs() / length;
    let gap = arc.points.windows(2).map(|w| w[1].0 - w[0].0).fold(0.0, f32::max);
    (b.1 - a.1).abs() >= MIN_SLOPE * width
        && gap >= MIN_GAP * width
        && arc.points.iter().map(bow).fold(0.0, f32::max) < MAX_BOW * s
}

/// Is it the bar of a letter like H, perhaps with that of the next letter: a short, flat line outside the staff that begins
/// or ends at an upright stroke and meets another one?
fn is_crossbar(view: &CleanStaff, arc: &Stroke) -> bool {
    const MAX_LENGTH: f32 = 3.0;
    const MAX_ARCH: f32 = 0.3;
    /// The strokes go on so far above and below, and stand so far beside the end.
    const HALF: f32 = 0.35;
    const REACH: f32 = 0.35;
    let s = view.spacing;
    let (a, b) = (arc.first(), arc.last());
    let outside = |p: (f32, f32)| p.1 < view.step_y(4) - 0.5 * s || p.1 > view.step_y(-4) + 0.5 * s;
    if b.0 - a.0 > MAX_LENGTH * s || arc.arch().abs() > MAX_ARCH * s || !outside(a) || !outside(b) {
        return false;
    }
    let half = (HALF * s) as i32;
    let size = (view.cover.width() as i32, view.cover.height() as i32);
    let dark = |x: i32, y: i32| {
        (0..size.0).contains(&x) && (0..size.1).contains(&y) && view.cover.at(x as usize, y as usize) >= 0.5
    };
    let reach = REACH * s;
    let upright = |x: i32| {
        let near = |p: &&(f32, f32)| (p.0 - x as f32).abs();
        let y = arc
            .points
            .iter()
            .min_by(|p, q| near(p).total_cmp(&near(q)))
            .map_or(a.1, |p| p.1);
        (-half..=half).all(|d| dark(x, y as i32 + d))
    };
    let columns: Vec<i32> = ((a.0 - reach) as i32..=(b.0 + reach) as i32)
        .filter(|&x| upright(x))
        .collect();
    let strokes = columns.chunk_by(|p, q| q - p <= 2).count();
    let at = |x: f32| columns.iter().any(|&c| (c as f32 - x).abs() <= reach);
    strokes >= 2 && (at(a.0) || at(b.0))
}

/// Does the whole arc lie between the lines of the staff?
fn is_between_lines(view: &CleanStaff, arc: &Stroke) -> bool {
    let lines = view.geometry.line_y(0)..view.geometry.line_y(LINES - 1);
    arc.points.iter().all(|p| lines.contains(&p.1))
}

/// Flat and wavy: the upper or lower edges of the letters of a word.
fn is_text(arc: &Stroke, s: f32) -> bool {
    const MAX_BOW: f32 = 0.3;
    /// Changes of the direction per staff space
    const MIN_WAVES: f32 = 2.0;
    /// The lowest part of a real curve is level, so that the smallest changes mean nothing if it is smooth.
    const MAX_ROUGH: f32 = 0.013;
    let (Some(&a), Some(&b)) = (arc.points.first(), arc.points.last()) else {
        return false;
    };
    let length = (b.0 - a.0).hypot(b.1 - a.1);
    let bow = |p: &(f32, f32)| ((p.0 - a.0) * (b.1 - a.1) - (p.1 - a.1) * (b.0 - a.0)).abs() / length.max(1.0);
    let flat = arc.points.iter().map(bow).fold(0.0, f32::max) < MAX_BOW * s;
    let turns = |w: &&[(f32, f32)]| (w[1].1 - w[0].1) * (w[2].1 - w[1].1) < 0.0;
    flat && smooth(arc) > MAX_ROUGH * s && arc.points.windows(3).filter(turns).count() as f32 >= MIN_WAVES * length / s
}

/// A tie that runs along the top or the bottom line
struct LineTie {
    staff: usize,
    above: bool,
    arc: Stroke,
    /// The notes that it can belong to, the outer ones first
    pairs: Vec<(usize, usize)>,
}

/// Long ties of old prints are straight, and some run so close along the outer lines of a staff that only their ends,
/// which cross the line, tell them from it.
fn ties_on_line(view: &CleanStaff, staff: usize, chords: &[Chord], heads: &[NoteHead]) -> Vec<LineTie> {
    const MIN_LENGTH: f32 = 5.0;
    let s = view.spacing;
    let cover = &view.cover;
    let ink = |x: usize, y: f32| y >= 0.0 && cover.known(y as usize) && cover.at(x, y as usize) >= 0.5;
    let mut out = Vec::new();
    for (line, side) in [(0, -1.0), (LINES - 1, 1.0)] {
        let y0 = view.geometry.line_y(line);
        if y0 - s < 0.0 || y0 + s >= cover.height() as f32 {
            continue;
        }
        let rows = |from: f32, to: f32| ((from * s) as usize..=(to * s) as usize).map(|d| d as f32);
        let outside = |x: usize| {
            let dark: Vec<f32> = rows(0.25, 0.6).map(|d| y0 + side * d).filter(|&y| ink(x, y)).collect();
            (!dark.is_empty()).then(|| dark.iter().sum::<f32>() / dark.len() as f32)
        };
        let hook = |x: usize| rows(0.15, 0.4).filter(|d| ink(x, y0 - side * d)).count() >= (0.12 * s) as usize;
        let hooks = |from: f32, to: f32| {
            let range = from.max(0.0) as usize..(to.max(0.0) as usize).min(cover.width());
            let all: Vec<usize> = range.clone().filter(|&x| hook(x)).collect();
            (all, range.len())
        };
        let band: Vec<Option<f32>> = (0..cover.width()).map(outside).collect();
        let mut x = 0;
        while x < band.len() {
            if band[x].is_none() {
                x += 1;
                continue;
            }
            let start = x;
            let mut end = x;
            while x < band.len() && x - end <= (0.3 * s) as usize {
                if band[x].is_some() {
                    end = x;
                }
                x += 1;
            }
            let (p, q) = (start as f32, end as f32);
            if q - p < MIN_LENGTH * s {
                continue;
            }
            let (left, right) = (hooks(p - 0.7 * s, p + 0.6 * s).0, hooks(q - 0.6 * s, q + 0.7 * s).0);
            let (crossed, columns) = hooks(p + s, q - s);
            let (Some(&a), Some(&b)) = (left.first(), right.last()) else {
                continue;
            };
            if crossed.len() as f32 > 0.1 * columns as f32 {
                continue;
            }
            let (a, b) = (a as f32, b as f32);
            let mut best: Option<(f32, Vec<(usize, usize)>)> = None;
            for (i, first) in chords.iter().enumerate().filter(|(_, c)| c.x < a && a - c.x < 6.0 * s) {
                let next = chords[i + 1..].iter().find(|c| c.voice == first.voice);
                let Some(last) = next.filter(|c| c.x > b - 0.3 * s && c.x - b < 3.0 * s) else {
                    continue;
                };
                let same = |&h: &usize| {
                    let other = last.heads.iter().find(|&&o| heads[o].step == heads[h].step)?;
                    Some((h, *other))
                };
                let mut pairs: Vec<(usize, usize)> = first.heads.iter().filter_map(same).collect();
                pairs.sort_by_key(|p| side as i32 * -heads[p.0].step);
                pairs.reverse();
                let far = a - first.x + last.x - b;
                if !pairs.is_empty() && best.as_ref().is_none_or(|b| far < b.0) {
                    best = Some((far, pairs));
                }
            }
            if let Some((_, pairs)) = best {
                let end = y0 - side * 0.35 * s;
                let middle = (a as usize + 1..b as usize).filter_map(|x| Some((x as f32, band[x]?)));
                let points = std::iter::once((a, end)).chain(middle).chain([(b, end)]).collect();
                out.push(LineTie {
                    staff,
                    above: side < 0.0,
                    arc: Stroke { points },
                    pairs,
                });
            }
        }
    }
    out
}

/// Beams of old prints lead from one staff to the other. A slur over all of them can begin and end above notes of the
/// lower staff.
fn over_two_staves(views: &[CleanStaff], chords: &[Vec<Chord>], staff: usize, arc: &Stroke) -> Option<Curve> {
    let s = views[staff].spacing;
    let slur = |from: usize, to: usize| Curve {
        staff,
        kind: CurveKind::Slur,
        above: true,
        from,
        to,
        parts: vec![on_page(&views[staff], arc)],
        score: 0.5,
        manual: false,
        dashed: false,
    };
    if let Some((from, to)) = over_group_below(views, chords, staff, arc) {
        return Some(slur(from, to));
    }
    if arc.arch() > -0.6 * s || arc.last().0 - arc.first().0 < 10.0 * s {
        return None;
    }
    // Distance of the end of the slur from the closest stem below it, measured on the page
    let nearest = |p: (f32, f32), range: std::ops::Range<f32>, side: f32| {
        let (x, _) = views[staff].geometry.to_page(p.0, p.1);
        let unit = views[staff].staff.spacing_at(x);
        let of = |k: usize| {
            let view = &views[k];
            let up = chords[k].iter().filter(|c| c.stem == Some(StemDirection::Up));
            up.filter_map(move |c| {
                let tip = c.tip?;
                let off = side * (x - view.geometry.to_page(tip.0, tip.1).0) / unit;
                Some((off, k, c.heads[c.heads.len() - 1]))
            })
        };
        let near = of(staff).chain(of(staff + 1)).filter(|t| range.contains(&t.0));
        near.min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
    };
    let to = nearest(arc.last(), -0.8..2.4, 1.0)?;
    // It can begin above a rest, before its first note.
    let from = nearest(arc.first(), -5.0..1.2, 1.0)?;
    let above_rest = from.0 < -0.8;
    (to.1 > staff && (above_rest || from.1 > staff)).then(|| slur(from.2, to.2))
}

/// Slur from the line before that ends in the staff below its own: its staff, and the head where it ends
type Crossing = (usize, Stroke, usize);

fn crossing_slur(staff: usize, from: usize, to: usize, parts: Vec<Vec<(f32, f32)>>) -> Curve {
    Curve {
        staff,
        kind: CurveKind::Slur,
        above: true,
        from,
        to,
        parts,
        score: 0.5,
        manual: false,
        dashed: false,
    }
}

/// Head of the chord in the staff below at whose top or upper stem a slur ends or begins, from the end of the slur in `view`.
fn head_below(view: &CleanStaff, below: &CleanStaff, chords: &[Chord], end: (f32, f32)) -> Option<usize> {
    // The slur can pass the tip of the stem a little.
    const HEIGHT: Range<f32> = -0.8..3.0;
    let end = view.geometry.to_page(end.0, end.1);
    let unit = view.staff.spacing_at(end.0);
    let distance = |c: &Chord| {
        let tip = c.tip.filter(|_| c.stem == Some(StemDirection::Up));
        let (x, y) = tip.unwrap_or((c.x, c.top));
        let (x, y) = below.geometry.to_page(x, y);
        let (dx, dy) = ((x - end.0).abs() / unit, (y - end.1) / unit);
        (dx < 1.5 && HEIGHT.contains(&dy)).then_some(dx + 0.5 * dy.abs())
    };
    let near = chords.iter().filter_map(|c| Some((distance(c)?, *c.heads.last()?)));
    near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|n| n.1)
}

/// Long slur that begins at a note of the staff below and goes up through the lines of this one: the head where it begins,
/// and the chord where it ends.
fn out_of_staff_below(
    views: &[CleanStaff],
    chords: &[Vec<Chord>],
    staff: usize,
    arc: &Stroke,
) -> Option<(usize, usize)> {
    let view = &views[staff];
    let s = view.spacing;
    let (a, b) = (arc.first(), arc.last());
    let up = a.1 >= view.step_y(2) && b.1 <= view.step_y(4);
    let alone = |c: &Chord| !(a.0 - 3.0 * s..a.0 + 5.0 * s).contains(&c.x);
    if !up || b.0 - a.0 < CROSSING_LENGTH * s || arc.arch() > -0.6 * s || !chords[staff].iter().all(alone) {
        return None;
    }
    let from = head_below(view, &views[staff + 1], &chords[staff + 1], a)?;
    let cost = |i: usize| self::distance(&chords[staff][i], b, true, -1.0, s);
    let to = (0..chords[staff].len()).min_by(|&i, &j| cost(i).total_cmp(&cost(j)))?;
    (cost(to) <= MAX_COST).then_some((from, to))
}

/// Least length of a slur between two staves in staff spacings
const CROSSING_LENGTH: f32 = 15.0;

/// Long slur above a staff that ends at a note of the staff below, because the music goes on there: where it begins in its
/// own staff, and the head where it ends.
fn into_staff_below(views: &[CleanStaff], chords: &[Vec<Chord>], staff: usize, arc: &Stroke) -> Option<(End, usize)> {
    let view = &views[staff];
    let s = view.spacing;
    let (a, b) = (arc.first(), arc.last());
    // It comes down through the lines.
    if b.0 - a.0 < CROSSING_LENGTH * s || arc.arch() > -0.6 * s || a.1 > view.step_y(4) || b.1 < view.step_y(2) {
        return None;
    }
    // Its own staff has no notes there.
    if chords[staff]
        .iter()
        .any(|c| (b.0 - 5.0 * s..b.0 + 3.0 * s).contains(&c.x))
    {
        return None;
    }
    let to = head_below(view, &views[staff + 1], &chords[staff + 1], b)?;
    let first = chords[staff].iter().position(|c| !c.grace)?;
    if a.0 < chords[staff][first].x - 0.5 * s && a.0 < view.geometry.left_edge() + FIRST * s {
        return Some((End::Open, to));
    }
    let cost = |i: usize| self::distance(&chords[staff][i], a, true, 1.0, s);
    let from = (0..chords[staff].len()).min_by(|&i, &j| cost(i).total_cmp(&cost(j)))?;
    (cost(from) <= MAX_COST).then_some((End::Chord(from), to))
}

/// The first and the last note under a beam of the staff below, if the arc spans just this beam. High notes of that staff
/// have their slurs in the view of the staff above.
fn over_group_below(views: &[CleanStaff], chords: &[Vec<Chord>], staff: usize, arc: &Stroke) -> Option<(usize, usize)> {
    if arc.arch() >= 0.0 {
        return None;
    }
    let (from, to) = (arc.first(), arc.last());
    let (below, all) = (&views[staff + 1], &chords[staff + 1]);
    let close = |p: (f32, f32), chord: &Chord| {
        let (x, y) = views[staff].geometry.to_page(p.0, p.1);
        let unit = views[staff].staff.spacing_at(x);
        let tip = chord.tip.filter(|_| chord.stem == Some(StemDirection::Up));
        tip.is_some_and(|t| {
            let t = below.geometry.to_page(t.0, t.1);
            (x - t.0).abs() < 0.8 * unit && (0.3 * unit..2.4 * unit).contains(&(t.1 - y))
        })
    };
    let spans = |g: &&Vec<usize>| close(from, &all[g[0]]) && close(to, &all[g[g.len() - 1]]);
    let group = groups(all).into_iter().find(|g| spans(&g))?;
    let outer = |i: usize| all[i].heads[all[i].heads.len() - 1];
    Some((outer(group[0]), outer(group[group.len() - 1])))
}

/// Slurs of old prints that lie on the outer line of a staff for the most part: between two neighboring notes, or from the
/// first to the last note under a beam. The line hides them, but not their ink outside of the staff, and mostly at least one
/// of their ends crosses the line. Each comes with whether both of them do.
fn slurs_on_line(view: &CleanStaff, taken: &Taken, staff: usize, chords: &[Chord]) -> Vec<(Found, bool)> {
    /// Least length of the part outside of the staff
    const MIN_OUTSIDE: f32 = 1.7;
    /// Longest end inside of the staff
    const MAX_END: f32 = 1.6;
    /// So far does an end go into the staff at least.
    const MIN_DEPTH: f32 = 0.27;
    /// How much higher its edge is in the middle than at its ends
    const MIN_FALL: f32 = 0.2;
    /// Largest part of the distance of two notes before and behind it
    const MAX_ROOM: f32 = 0.33;
    let s = view.spacing;
    let cover = &view.cover;
    let ink = |x: usize, y: f32| y >= 0.0 && cover.known(y as usize) && cover.at(x, y as usize) >= 0.5;
    let groups = groups(chords);
    let mut out = Vec::new();
    for (line, side) in [(0, -1.0), (LINES - 1, 1.0)] {
        let (y0, above) = (view.geometry.line_y(line), side < 0.0);
        if y0 - 1.5 * s < 0.0 || y0 + 1.5 * s >= cover.height() as f32 {
            continue;
        }
        let center = |x: usize, from: f32, to: f32| {
            let rows = ((from * s) as i32..=(to * s) as i32).map(|d| y0 + side * d as f32);
            let dark: Vec<f32> = rows.filter(|&y| ink(x, y) && !taken.contains((x as f32, y))).collect();
            (!dark.is_empty()).then(|| dark.iter().sum::<f32>() / dark.len() as f32)
        };
        let outside = |x: usize| center(x, 0.2, 0.7);
        let mut x = 0;
        while x < cover.width() {
            if outside(x).is_none() {
                x += 1;
                continue;
            }
            let start = x;
            let mut end = x;
            while x < cover.width() && x - end <= (0.6 * s) as usize {
                if outside(x).is_some() {
                    end = x;
                }
                x += 1;
            }
            if ((end - start) as f32) < MIN_OUTSIDE * s {
                continue;
            }
            // Letters and beams reach farther up.
            let high = (start..=end).filter(|&x| center(x, 0.95, 1.3).is_some()).count();
            if high as f32 > 0.1 * (end - start) as f32 {
                continue;
            }
            let middle: Vec<(f32, f32)> = (start..=end)
                .filter_map(|x| Some((x as f32 + 0.5, outside(x)?)))
                .collect();
            // The ends cross the line and come closer to the notes.
            let follow = |from: usize, step: i32| {
                let mut points = Vec::new();
                let (mut x, mut missed) = (from as i32, 0);
                // The edge of an uneven line stays close to it.
                let is_deep = |y: f32| side * (y0 - y) >= MIN_DEPTH * s;
                let mut left_line = false;
                while (x - from as i32).abs() as f32 <= MAX_END * s && missed <= (0.7 * s) as i32 {
                    x += step;
                    if !(0..cover.width() as i32).contains(&x) {
                        break;
                    }
                    match center(x as usize, -0.5, -0.15).filter(|&y| is_deep(y) || !left_line) {
                        Some(y) => {
                            left_line |= is_deep(y);
                            points.push((x as f32 + 0.5, y));
                            missed = 0;
                        }
                        None => missed += 1,
                    }
                }
                // Behind a gap, there can be the barline.
                let gap = points
                    .windows(2)
                    .rposition(|w: &[(f32, f32)]| (w[1].0 - w[0].0).abs() > 0.5 * s);
                let is_bar = |p: &(f32, f32)| center(p.0 as usize, -0.9, -0.65).is_some();
                if let Some(gap) = gap
                    && points[gap + 1..].iter().all(is_bar)
                {
                    points.truncate(gap + 1);
                }
                if !left_line {
                    points.clear();
                }
                points
            };
            let (left, right) = (follow(start, -1), follow(end, 1));
            let crosses = |end: &[(f32, f32)]| end.len() as f32 >= 0.25 * s;
            let (bent, round) = (crosses(&left) || crosses(&right), crosses(&left) && crosses(&right));
            let mut points: Vec<(f32, f32)> = left.into_iter().rev().chain(middle).collect();
            points.extend(right);
            let arc = Stroke { points };
            let on_beam = |[l, r]: &[(f32, f32); 2]| {
                let level = |p: &&(f32, f32)| {
                    let y = l.1 + (p.0 - l.0) / (r.0 - l.0).max(1.0) * (r.1 - l.1);
                    (l.0 - 0.5 * s..r.0 + 0.5 * s).contains(&p.0) && (y - p.1).abs() < 0.6 * s
                };
                arc.points.iter().filter(level).count() as f32 > 0.3 * arc.points.len() as f32
            };
            // With a slur outside of the staff, the beam itself is inside.
            let beam = (start..=end).filter(|&x| center(x, -0.8, -0.3).is_some()).count();
            // The edge of a slur comes down to the line at both ends, even if they are too steep to be seen in the staff. A
            // beam is as high there as in its middle.
            let height = |x: usize| {
                let rows = ((0.2 * s) as i32..=(0.95 * s) as i32).rev();
                rows.map(|d| d as f32).find(|d| ink(x, y0 + side * d)).unwrap_or(0.0)
            };
            let mut heights: Vec<f32> = (start..=end).map(height).collect();
            let lowest = height(start).max(height(end));
            heights.sort_by(f32::total_cmp);
            let falls = heights[heights.len() / 2] - lowest >= MIN_FALL * s;
            let beside = (round || bent && falls) && beam as f32 > 0.7 * (end - start) as f32;
            if !beside && taken.beams.iter().any(on_beam) {
                continue;
            }
            let (a, b) = (arc.first().0, arc.last().0);
            let mut best: Option<(f32, usize, usize)> = None;
            let mut consider = |i: usize, j: usize, p: f32, q: f32| {
                let (before, after) = ((a - p) / s, (q - b) / s);
                let cost = before.abs() + after.abs();
                // In a small picture, this can be the beam itself, with the stems as ends.
                let beamed = chords[i].beam && above == (chords[i].stem == Some(StemDirection::Up));
                if view.is_coarse() && beamed {
                    return;
                }
                // In the middle between distant notes, there can be more room.
                let between = (before - after).abs() < 0.6 && before.max(after) < MAX_ROOM * (q - p) / s;
                let near = before < 1.6 && after < 1.2 || between;
                if before.min(after) > -0.5 && near && best.is_none_or(|b| cost < b.0) {
                    best = Some((cost, i, j));
                }
            };
            for g in &groups {
                let (i, j) = (g[0], g[g.len() - 1]);
                let ours = |c: &Chord| above == (c.stem == Some(StemDirection::Up));
                if let Some((l, r)) = chords[i]
                    .tip
                    .zip(chords[j].tip)
                    .filter(|_| ours(&chords[i]) && ours(&chords[j]))
                {
                    consider(i, j, l.0, r.0);
                }
            }
            for (i, c) in chords.iter().enumerate().filter(|(_, c)| !c.grace) {
                let next = (i + 1..chords.len()).find(|&j| chords[j].voice == c.voice && !chords[j].grace);
                if let Some(j) = next {
                    consider(i, j, c.x, chords[j].x);
                }
            }
            // Without such an end, it has to fit very well.
            if let Some((_, i, j)) = best.filter(|b| bent || b.0 < 0.5) {
                let found = Found {
                    staff,
                    arc,
                    from: End::Chord(i),
                    to: End::Chord(j),
                    cost: 0.8,
                    above,
                    dashed: false,
                };
                out.push((found, round));
            }
        }
    }
    out
}

/// Joins the parts before and after a line break and decides between tie and slur.
fn finish(
    views: &[CleanStaff],
    page: &Lines,
    heads: &[NoteHead],
    chords: &[Vec<Chord>],
    (found, mut crossing): (Vec<Found>, Vec<Crossing>),
    old: bool,
) -> (Vec<Curve>, Vec<OpenCurve>) {
    let &Lines {
        systems,
        lines,
        barlines,
    } = page;
    /// Shorter open curves written by hand are dots of letters.
    const MIN_WRITTEN: f32 = 2.0;
    let mut found = found;
    found.retain(|f| {
        let open = f.from == End::Open || f.to == End::Open;
        let length = f.arc.last().0 - f.arc.first().0;
        !(open && views[f.staff].written && length < MIN_WRITTEN * views[f.staff].spacing)
    });
    let (open, closed): (Vec<Found>, Vec<Found>) = found
        .into_iter()
        .partition(|f| f.from == End::Open || f.to == End::Open);
    let mut pairs: Vec<(Found, Option<Found>)> = closed.into_iter().map(|f| (f, None)).collect();
    let (mut starts, mut ends): (Vec<Found>, Vec<Found>) = open.into_iter().partition(|f| f.to == End::Open);
    starts.sort_by_key(|f| f.staff);
    let half = |f: &Found, leaves: bool| {
        let all = &chords[f.staff];
        let (end, y) = if leaves {
            (f.from, f.arc.first().1)
        } else {
            (f.to, f.arc.last().1)
        };
        let End::Chord(i) = end else {
            return None;
        };
        let view = &views[f.staff];
        let distance = |&h: &usize| (h, (y - view.step_y(heads[h].step)).abs() / view.spacing);
        Some(OpenCurve {
            staff: f.staff,
            above: f.above,
            leaves,
            heads: all[i].heads.iter().map(distance).collect(),
            next: if leaves {
                i + 1 == all.len()
            } else {
                all[..i].iter().all(|c| c.grace)
            },
            points: on_page(view, &f.arc),
        })
    };
    // The ends of short arcs written by hand get lost easily, but their side tells how they are bent.
    for f in pairs.iter_mut().map(|p| &mut p.0).filter(|f| views[f.staff].written) {
        let (End::Chord(i), End::Chord(j)) = (f.from, f.to) else {
            continue;
        };
        let (view, all) = (&views[f.staff], &chords[f.staff]);
        if all[i].heads.len() + all[j].heads.len() == 2 {
            let head = |c: &Chord| view.step_y(heads[c.heads[0]].step);
            let (a, b) = (head(&all[i]), head(&all[j]));
            let gap = 0.3 * view.spacing;
            if f.arc.points.iter().all(|p| p.1 < a.min(b) - gap) {
                f.above = true;
            } else if f.arc.points.iter().all(|p| p.1 > a.max(b) + gap) {
                f.above = false;
            }
        }
    }
    let mut halves = Vec::new();
    let mut out = Vec::new();
    // The second part of a slur can begin far to the left of the first note of its line.
    let begins_before = |b: &Found| {
        let first = chords[b.staff].iter().position(|c| !c.grace);
        let view = &views[b.staff];
        !view.written
            && !old
            && first.is_some_and(|k| b.from == End::Chord(k) && chords[b.staff][k].x - b.arc.first().0 > view.spacing)
    };
    // One that comes down again beside the last note ends there if the next line has no second part of it.
    let ends_there = |a: &Found| {
        let view = &views[a.staff];
        let sign = if a.above { 1.0 } else { -1.0 };
        if old || view.written || view.is_coarse() || sign * (a.arc.last().1 - a.arc.first().1) <= -0.5 * view.spacing {
            return None;
        }
        let ends = over_all(&chords[a.staff], &a.arc, [false; 2], a.above, view.spacing);
        ends.filter(|e| e.0 == a.from).map(|e| e.1)
    };
    // The first note of a line, or one of another voice beside it that the curve can be tied to
    let first_with = |a: &Found, next: usize| {
        let all = &chords[next];
        let first = all.iter().position(|c| !c.grace)?;
        let End::Chord(i) = a.from else { return Some(first) };
        let steps = |c: &Chord| c.heads.iter().map(|&h| heads[h].step).collect::<Vec<_>>();
        let own = steps(&chords[a.staff][i]);
        let beside = |c: &&Chord| !c.grace && (c.x - all[first].x).abs() < views[next].spacing;
        let same = |c: &Chord| steps(c).iter().any(|step| own.contains(step));
        let fitting = all.iter().filter(beside).position(same);
        Some(first + fitting.unwrap_or(0))
    };
    let prints: Vec<(usize, bool, bool)> = starts.iter().map(|f| (f.staff, f.above, f.dashed)).collect();
    for a in starts {
        let Some(i) = systems.iter().position(|y| y.staves.contains(&a.staff)) else {
            continue;
        };
        let line = lines[i].iter().position(|&staff| staff == Some(a.staff));
        let next = line.and_then(|line| *lines.get(i + 1)?.get(line)?);
        // A dashed curve goes on dashed if there are both kinds.
        let print = |b: &Found| b.dashed == a.dashed || !prints.contains(&(a.staff, a.above, b.dashed));
        let same = |b: &Found| Some(b.staff) == next && b.above == a.above && print(b);
        // Of several ones the closest in height
        let height = |f: &Found, p: (f32, f32)| (p.1 - views[f.staff].step_y(0)) / views[f.staff].spacing;
        let far = |b: &Found| (height(b, b.arc.first()) - height(&a, a.arc.last())).abs();
        let fitting = (0..ends.len()).filter(|&k| same(&ends[k]));
        if let Some(k) = fitting.min_by(|&k, &l| far(&ends[k]).total_cmp(&far(&ends[l]))) {
            pairs.push((a, Some(ends.swap_remove(k))));
        } else if let Some(k) = pairs
            .iter()
            .position(|(b, rest)| rest.is_none() && same(b) && begins_before(b))
        {
            let rest = pairs.swap_remove(k).0;
            pairs.push((
                a,
                Some(Found {
                    from: End::Open,
                    ..rest
                }),
            ));
        } else if let Some(k) = crossing.iter().position(|c| Some(c.0) == next && a.above)
            && let End::Chord(i) = a.from
            && let Some(&from) = chords[a.staff][i].heads.last()
        {
            let (staff, arc, to) = crossing.swap_remove(k);
            let parts = vec![on_page(&views[a.staff], &a.arc), on_page(&views[staff], &arc)];
            out.push(crossing_slur(a.staff, from, to, parts));
        } else if let Some(to) = ends_there(&a) {
            pairs.push((Found { to, ..a }, None));
        } else if a.arc.last().0 - a.arc.first().0 > 4.0 * views[a.staff].spacing
            && a.arc.arch().abs() > 0.3 * views[a.staff].spacing
            && let Some(next) = next
            && let Some(first) = first_with(&a, next)
            && chords[next][first].x < views[next].geometry.left_edge() + FIRST * views[next].spacing
        {
            // The rest was not found, but the curve goes on at least to the first chord of the next line.
            let height = a.arc.first().1 - views[a.staff].step_y(0) + views[next].step_y(0);
            let from = match a.from {
                End::Chord(i) => chords[a.staff].get(i),
                _ => chords[a.staff].last(),
            };
            let own = from.map(|c| c.heads.iter().map(|&h| heads[h].step).collect::<Vec<_>>());
            let tied = |h: &&usize| own.as_ref().is_some_and(|own| own.contains(&heads[**h].step));
            let to = chords[next][first].heads.iter().find(tied);
            let arc = to
                .and_then(|&h| stub(&views[next], heads[h].view, a.above))
                .unwrap_or_else(|| Stroke {
                    points: vec![(chords[next][first].x, height)],
                });
            let rest = Found {
                staff: next,
                arc,
                from: End::Open,
                to: End::Chord(first),
                cost: 1.0,
                above: a.above,
                dashed: false,
            };
            pairs.push((a, Some(rest)));
        } else if i + 1 == systems.len() {
            halves.extend(half(&a, true));
        }
    }
    let tied_from_before = |b: &Found| {
        const MAX_LENGTH: f32 = 4.0;
        let (view, all) = (&views[b.staff], &chords[b.staff]);
        let End::Chord(j) = b.to else { return None };
        let i = systems.iter().position(|y| y.staves.contains(&b.staff))?;
        let line = lines[i].iter().position(|&staff| staff == Some(b.staff))?;
        let before = (*lines.get(i.checked_sub(1)?)?.get(line)?)?;
        if view.written
            || view.is_coarse()
            || all[..j].iter().any(|c| !c.grace)
            || b.arc.last().0 - b.arc.first().0 > MAX_LENGTH * view.spacing
        {
            return None;
        }
        let last = chords[before].iter().rfind(|c| !c.grace)?;
        let y = b.arc.last().1;
        let close = |h: usize| (y - view.step_y(heads[h].step)).abs();
        let to = all[j]
            .heads
            .iter()
            .copied()
            .min_by(|&g, &h| close(g).total_cmp(&close(h)))?;
        let from = last.heads.iter().copied().find(|&h| heads[h].step == heads[to].step)?;
        Some((from, to))
    };
    // If the first half of a tie was not found, the last note of the line before tells where it comes from.
    if !old {
        ends.retain(|b| {
            let from = tied_from_before(b);
            out.extend(from.map(|(from, to)| Curve {
                staff: heads[from].staff,
                kind: CurveKind::Tie,
                above: b.above,
                from,
                to,
                parts: vec![on_page(&views[b.staff], &b.arc)],
                score: 0.5,
                manual: false,
                dashed: false,
            }));
            from.is_none()
        });
    }
    let can_begin = |f: &Found| {
        let i = systems.iter().position(|y| y.staves.contains(&f.staff));
        i.is_some_and(|i| behind_jump(systems, barlines, i))
    };
    halves.extend(ends.iter().filter(|f| can_begin(f)).filter_map(|f| half(f, false)));
    let page = |f: &Found| on_page(&views[f.staff], &f.arc);
    for (a, b) in pairs {
        let last = b.as_ref().unwrap_or(&a);
        let (End::Chord(i), End::Chord(j)) = (a.from, last.to) else {
            continue;
        };
        if a.staff == last.staff && j <= i {
            continue;
        }
        let (from, to) = (&chords[a.staff][i], &chords[last.staff][j]);
        let tie = tied(views, heads, chords, &a, last, (i, j), old);
        let outer = |c: &Chord| {
            if a.above {
                c.heads[c.heads.len() - 1]
            } else {
                c.heads[0]
            }
        };
        let (kind, (from, to)) = match tie {
            Some(pair) => (CurveKind::Tie, pair),
            None => (CurveKind::Slur, (outer(from), outer(to))),
        };
        // Without its other part, a slur to a distant note is not certain enough.
        let steps = (heads[from].step - heads[to].step).abs();
        if tie.is_none() && steps > 5 && b.as_ref().is_some_and(|b| b.arc.points.len() == 1) {
            continue;
        }
        let cost = b.as_ref().map_or(a.cost, |b| a.cost.max(b.cost));
        let mut parts = vec![page(&a)];
        parts.extend(b.as_ref().filter(|b| b.arc.points.len() > 1).map(page));
        out.push(Curve {
            staff: a.staff,
            kind,
            above: a.above,
            from,
            to,
            parts,
            score: (1.0 - cost / (2.0 * MAX_COST)).max(0.1),
            manual: false,
            dashed: a.dashed || b.as_ref().is_some_and(|b| b.dashed),
        });
    }
    (out, halves)
}

/// Two voices can share a head. If both of its notes are tied to the same note, one of them belongs to the other voice there,
/// or there is only one tie.
fn one_tie_per_voice(curves: &mut Vec<Curve>, heads: &[NoteHead], spacing: &dyn Fn(&NoteHead) -> f32) {
    let shared = |a: usize, b: usize| {
        let (p, q) = (&heads[a], &heads[b]);
        a != b && (p.staff, p.step) == (q.staff, q.step) && p.stem != q.stem && (p.x - q.x).abs() < 0.3 * spacing(p)
    };
    let ends = |c: &Curve, first: bool| if first { (c.from, c.to) } else { (c.to, c.from) };
    for first in [true, false] {
        let mut k = 0;
        while k < curves.len() {
            // `a`: head that can be shared, `b`: the note that both are tied to
            let (a, b) = ends(&curves[k], first);
            let tie = |c: &Curve| c.kind == CurveKind::Tie && !c.manual;
            let double = |c: &Curve| tie(c) && ends(c, first).1 == b && shared(a, ends(c, first).0);
            let other = curves.iter().position(double).filter(|_| tie(&curves[k]));
            let Some(other) = other else {
                k += 1;
                continue;
            };
            let twin = (0..heads.len()).find(|&h| shared(b, h));
            if let Some(twin) = twin {
                let own = heads[a].stem == heads[twin].stem;
                let moved = &mut curves[if own { k } else { other }];
                if first {
                    moved.to = twin;
                } else {
                    moved.from = twin;
                }
                k += 1;
            } else {
                let worse =
                    curves[other].score < curves[k].score || curves[other].score == curves[k].score && other > k;
                curves.remove(if worse { other } else { k });
            }
        }
    }
}

/// If one note of a chord is tied over a line break, others are mostly tied as well. A staff line can hide the greater part of
/// such a tie, so that its visible points are compared with the shape of the one that was found.
fn partner_ties(views: &[CleanStaff], heads: &[NoteHead], chords: &[Vec<Chord>], curves: &mut Vec<Curve>) {
    const MIN_LENGTH: f32 = 2.5;
    /// See [`same_arc`]
    const MIN_SEEN: f32 = 0.3;
    let known: Vec<Curve> = curves.iter().filter(|c| c.kind == CurveKind::Tie).cloned().collect();
    for tie in known {
        let staves = [tie.from, tie.to].map(|h| heads[h].staff);
        let view = &views[staves[0]];
        if staves[0] == staves[1] || view.written || view.is_coarse() {
            continue;
        }
        let chord = |staff: usize, head: usize| chords[staff].iter().find(|c| c.heads.contains(&head));
        let (Some(first), Some(last)) = (chord(staves[0], tie.from), chord(staves[1], tie.to)) else {
            continue;
        };
        let shape = |k: usize| -> Vec<(f32, f32)> {
            let own = tie.parts[k]
                .iter()
                .map(|p| views[staves[k]].geometry.from_page(p.0, p.1));
            let y = heads[[tie.from, tie.to][k]].view.1;
            own.map(|p| (p.0, p.1 - y)).collect()
        };
        let arc = shape(0);
        if arc.len() < 3 || arc[arc.len() - 1].0 - arc[0].0 < MIN_LENGTH * view.spacing {
            continue;
        }
        for &from in &first.heads {
            let to = last.heads.iter().find(|&&h| heads[h].step == heads[from].step);
            let Some(&to) = to.filter(|&&h| !is_tied(curves, from, h)) else {
                continue;
            };
            let others: Vec<Vec<(f32, f32)>> = curves
                .iter()
                .filter(|c| c.staff == staves[0])
                .map(|c| c.parts[0].iter().map(|p| view.geometry.from_page(p.0, p.1)).collect())
                .collect();
            let Some((above, points)) = same_arc(view, &arc, heads[from].view.1, &others, MIN_SEEN) else {
                continue;
            };
            let on_page = |view: &CleanStaff, points: &[(f32, f32)]| -> Vec<(f32, f32)> {
                points.iter().map(|p| view.geometry.to_page(p.0, p.1)).collect()
            };
            let mut parts = vec![on_page(view, &points)];
            if tie.parts.len() > 1 {
                let side = if above == tie.above { 1.0 } else { -1.0 };
                let y = heads[to].view.1;
                let rest: Vec<(f32, f32)> = shape(1).iter().map(|p| (p.0, y + side * p.1)).collect();
                parts.push(on_page(&views[staves[1]], &rest));
            }
            curves.push(Curve {
                above,
                from,
                to,
                parts,
                ..tie.clone()
            });
        }
    }
}

fn is_tied(curves: &[Curve], from: usize, to: usize) -> bool {
    let mut ties = curves.iter().filter(|c| c.kind == CurveKind::Tie);
    ties.any(|c| c.from == from || c.to == to)
}

/// Finds an arc of this shape above or below the height `y`. `others`: arcs that are already known. `min_seen`: so much of
/// it is not on the height of a staff line.
fn same_arc(
    view: &CleanStaff,
    shape: &[(f32, f32)],
    y: f32,
    others: &[Vec<(f32, f32)>],
    min_seen: f32,
) -> Option<(bool, Vec<(f32, f32)>)> {
    /// Largest shift up or down, in staff spacings
    const REACH: f32 = 0.6;
    const MIN_DARK: f32 = 0.88;
    const MAX_BESIDE: f32 = 0.25;
    let s = view.spacing;
    let ink = |x: f32, y: f32| {
        let (x, y) = (x.round() as i32, y.round() as i32);
        let inside = x >= 0 && y >= 0 && x < view.cover.width() as i32 && y < view.cover.height() as i32;
        (inside && view.cover.known(y as usize)).then(|| view.cover.at(x as usize, y as usize))
    };
    let reach = (REACH * s) as i32;
    let mut best: Option<(f32, bool, Stroke)> = None;
    let curved_up = shape[shape.len() / 2].1 < shape[0].1;
    for (side, shift) in [1.0f32, -1.0]
        .into_iter()
        .flat_map(|side| (-reach..=reach).map(move |d| (side, d)))
    {
        let points: Vec<(f32, f32)> = shape.iter().map(|p| (p.0, y + side * p.1 + shift as f32)).collect();
        let is_known = |o: &Vec<(f32, f32)>| {
            let near = |p: &&(f32, f32)| {
                o.iter()
                    .any(|q| (q.0 - p.0).abs() < 0.5 * s && (q.1 - p.1).abs() < 0.3 * s)
            };
            points.iter().filter(near).count() * 2 > points.len()
        };
        let (mut seen, mut dark, mut beside) = (0.0, 0.0, 0.0);
        for (a, b) in points.iter().zip(&points[1..]) {
            let n = (b.0 - a.0).max(1.0) as usize;
            for t in (0..n).map(|k| k as f32 / n as f32) {
                let (x, y) = (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1));
                let Some(c) = ink(x, y) else { continue };
                seen += 1.0;
                let near = [y - 1.0, y + 1.0].map(|y| ink(x, y).unwrap_or(0.0));
                dark += f32::from(c.max(near[0]).max(near[1]) >= 0.5);
                let clear = [y - 0.35 * s, y + 0.35 * s].map(|y| ink(x, y).unwrap_or(0.0));
                beside += f32::from(clear[0].max(clear[1]) >= 0.5);
            }
        }
        let length = shape[shape.len() - 1].0 - shape[0].0;
        let score = dark / f32::max(seen, 1.0) - 0.5 * beside / f32::max(seen, 1.0) + 0.1 * seen / length;
        let clear = seen >= min_seen * length && dark >= MIN_DARK * seen && beside <= MAX_BESIDE * seen;
        if clear && best.as_ref().is_none_or(|b| score > b.0) && !others.iter().any(is_known) {
            best = Some((score, curved_up == (side > 0.0), Stroke { points }));
        }
    }
    best.map(|b| (b.1, b.2.points))
}

/// Does the next note begin while this one still sounds? There are measures with three voices, in which the order of the
/// notes does not tell which ones follow each other. But behind a longer note, its own voice never goes on right away.
fn sounds_on(chords: &[Chord], i: usize, s: f32) -> bool {
    /// In staff spacings
    const MAX_GAP: f32 = 1.8;
    let after = |k: usize| (k + 1..chords.len()).find(|&n| chords[n].x > chords[k].x + 0.4 * s && !chords[n].grace);
    let gap = |a: usize, b: usize| chords[b].x - chords[a].x;
    let Some((next, then)) = after(i).and_then(|n| Some((n, after(n)?))) else {
        return false;
    };
    let shortest = chords
        .iter()
        .filter(|c| (c.x - chords[next].x).abs() < 0.4 * s)
        .map(|c| c.time)
        .min();
    !chords[i].grace
        && shortest.is_some_and(|t| chords[i].time >= 2 * t)
        && gap(i, next) < gap(next, then).min(MAX_GAP * s)
}

/// Heads that a curve ties: the same pitch in two neighboring chords, at the height of both of its ends.
fn tied(
    views: &[CleanStaff],
    heads: &[NoteHead],
    chords: &[Vec<Chord>],
    a: &Found,
    b: &Found,
    (i, j): (usize, usize),
    old: bool,
) -> Option<(usize, usize)> {
    /// Distance of two heads that stand beside each other, in staff spacings
    const BESIDE_END: f32 = 1.4;
    // In blurred prints, both ends can be closest to the same chord.
    if a.staff == b.staff && j <= i {
        return None;
    }
    let (first, last) = (&chords[a.staff][i], &chords[b.staff][j]);
    let between = if a.staff == b.staff && sounds_on(&chords[a.staff], i, views[a.staff].spacing) {
        0
    } else if a.staff == b.staff {
        let s = views[a.staff].spacing;
        // Beside the second note, there can be one of another voice, and between two whole notes shorter ones.
        let beside = |c: &Chord| c.stem != last.stem && last.x - c.x < BESIDE_END * s;
        let own: Vec<&Chord> = chords[a.staff][i + 1..j]
            .iter()
            .filter(|c| c.voice == first.voice && !beside(c))
            .collect();
        let whole = first.stem.is_none() && last.stem.is_none();
        if whole && own.iter().map(|c| c.time).sum::<u32>() < first.time {
            0
        } else {
            own.len()
        }
    } else {
        let own = |c: &[Chord], voice: usize| c.iter().filter(|c| c.voice == voice).count();
        own(&chords[a.staff][i + 1..], first.voice) + own(&chords[b.staff][..j], last.voice)
    };
    if between > 0 {
        return None;
    }
    /// Usual distance of the ends from the middle of the head, in staff spacings
    const BESIDE: f32 = 0.6;
    let s = views[a.staff].spacing;
    let (start, end) = (a.arc.first().1, b.arc.last().1);
    let off = |step: i32| {
        let (ya, yb) = (views[a.staff].step_y(step), views[b.staff].step_y(step));
        ((start - ya).abs() + (end - yb).abs()) / s
    };
    // Ties begin and end above or below their heads, so that the ends are often closer to the next head of the chord.
    let beside = |step: i32| {
        let side = if a.above { -BESIDE * s } else { BESIDE * s };
        let (ya, yb) = (views[a.staff].step_y(step), views[b.staff].step_y(step));
        ((start - ya - side).abs() + (end - yb - side).abs()) / s
    };
    let same = first.heads.iter().filter_map(|&h| {
        let step = heads[h].step;
        let other = last.heads.iter().find(|&&o| heads[o].step == step)?;
        Some((off(step), h, *other, beside(step)))
    });
    let best = same.min_by(|a, b| a.3.total_cmp(&b.3))?;
    let max = match () {
        // The ends of the curve are often missing.
        () if old => 4.0,
        () if views[a.staff].is_small() => 3.6,
        () => 3.0,
    };
    (best.0 < max).then_some((best.1, best.2))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::{Drawing, SPACING};
    use crate::signatures::{Clef, ClefKind};
    use crate::{detect_durations, detect_heads};

    #[test]
    fn strokes_of_letters_have_a_wide_gap() {
        // Two pieces of a slanted line, `gap` is the part between them.
        let pieces = |gap: f32| {
            let side = (1.0 - gap) / 2.0;
            let own = (0..=10).map(move |k| k as f32 / 10.0 * side);
            let points = own.clone().chain(own.map(|t| t + side + gap));
            Stroke {
                points: points.map(|t| (30.0 * t, 15.0 * t)).collect(),
            }
        };
        assert!(across_letters(&pieces(0.45), 20.0));
        assert!(!across_letters(&pieces(0.33), 20.0));
    }

    #[test]
    fn slur_that_ends_over_the_note_before_the_next_one() {
        let s = 20.0;
        let chord = |k: usize| Chord {
            heads: vec![k],
            x: 100.0 + 40.0 * k as f32,
            top: 100.0,
            bottom: 100.0,
            tip: Some((90.0 + 40.0 * k as f32, 160.0)),
            stem: Some(StemDirection::Down),
            voice: 0,
            time: 64,
            beam: true,
            grace: false,
        };
        let chords: Vec<Chord> = (0..6).map(chord).collect();
        let slur = |(from, to): (usize, usize), (x0, x1): (f32, f32), above: bool| Found {
            staff: 0,
            arc: Stroke {
                points: vec![(x0, 80.0), ((x0 + x1) / 2.0, 65.0), (x1, 80.0)],
            },
            from: End::Chord(from),
            to: End::Chord(to),
            cost: 1.0,
            above,
            dashed: false,
        };
        let ends = |first: (f32, f32), second: (f32, f32), above: bool| {
            let mut found = [slur((0, 3), first, true), slur((3, 5), second, above)];
            separate_neighbors(&mut found, &chords, s);
            found.map(|f| (f.from, f.to))
        };
        let chord = End::Chord;
        let both = [(chord(0), chord(3)), (chord(3), chord(5))];
        // The first one ends over the third note, or the second one begins over the fifth.
        assert!(ends((100.0, 182.0), (225.0, 300.0), true) == [(chord(0), chord(2)), both[1]]);
        assert!(ends((100.0, 215.0), (258.0, 300.0), true) == [both[0], (chord(4), chord(5))]);
        // They meet, or leave out the same space, or lie on different sides.
        assert!(ends((100.0, 215.0), (225.0, 300.0), true) == both);
        assert!(ends((100.0, 182.0), (258.0, 300.0), true) == both);
        assert!(ends((100.0, 182.0), (225.0, 300.0), false) == both);
    }

    #[test]
    fn slur_between_two_stems_that_point_down() {
        // Two quarters of a lower voice, their stems at the left side
        let chord = |x: f32| Chord {
            heads: vec![0],
            x,
            top: 100.0,
            bottom: 100.0,
            tip: Some((x - 11.0, 160.0)),
            stem: Some(StemDirection::Down),
            voice: 1,
            time: 192,
            beam: false,
            grace: false,
        };
        let chords = [chord(100.0), chord(240.0)];
        let bent = |depth: f32| Found {
            staff: 0,
            arc: Stroke {
                points: (0..=100)
                    .map(|k| k as f32)
                    .map(|k| (120.0 + k, 125.0 + depth * (1.0 - (k / 50.0 - 1.0).powi(2))))
                    .collect(),
            },
            from: End::Chord(0),
            to: End::Chord(1),
            cost: 0.0,
            above: false,
            dashed: false,
        };
        assert!(!among_stems(&bent(0.8 * SPACING), &chords, SPACING));
        // The rest of a beam
        assert!(among_stems(&bent(0.25 * SPACING), &chords, SPACING));
    }

    /// The chords of a drawn staff, with everything that covers curves
    fn chords_of(page: &Drawing) -> (Vec<CleanStaff>, Vec<Chord>, Taken) {
        let (views, mut known) = (page.views(), Known::default());
        let mut heads = detect_heads(&views, &known);
        detect_durations(&views, &mut known, &mut heads);
        known.old = true;
        let taken = Taken::new(&views, 0, &heads, &known, &[]);
        let chords = chords(&views[0], 0, &heads, &[], WHOLE);
        (views, chords, taken)
    }

    #[test]
    fn ties_of_a_chord_look_alike() {
        let mut page = Drawing::staff();
        // From the middle of the lowest head: one arc below it, one that lies on a line for the most part, and one upside down
        let shape: Vec<(f32, f32)> = (0..=40)
            .map(|k| {
                (
                    600.0 + 5.0 * k as f32,
                    12.0 + 12.0 * (1.0 - (k as f32 / 20.0 - 1.0).powi(2)),
                )
            })
            .collect();
        let mut draw = |step: i32, side: f32| {
            let y = page.y(step);
            for w in shape.windows(2) {
                page.line((w[0].0, y + side * w[0].1), (w[1].0, y + side * w[1].1), 3.0);
            }
        };
        draw(-5, 1.0);
        draw(-1, 1.0);
        draw(3, -1.0);
        let view = &page.views()[0];
        let shift = view.geometry.from_page(600.0, page.y(0)).0 - 600.0;
        let shape: Vec<(f32, f32)> = shape.iter().map(|p| (p.0 + shift, p.1)).collect();
        let at = |step: i32, others: &[Vec<(f32, f32)>]| same_arc(view, &shape, view.step_y(step), others, 0.3);
        assert!(!at(-5, &[]).unwrap().0);
        let (above, found) = at(-1, &[]).unwrap();
        assert!(!above);
        assert!(at(3, &[]).unwrap().0);
        assert!(at(-1, &[found]).is_none());
        // Only the line of the staff
        assert!(at(1, &[]).is_none() && at(-8, &[]).is_none());
    }

    #[test]
    fn slur_on_the_top_line() {
        let mut page = Drawing::staff();
        let top = page.y(4);
        for (x, step) in [(300.0, 1), (380.0, 0), (600.0, 1), (680.0, 0), (900.0, 1), (980.0, 0)] {
            page.head(x, step, 1.0);
            page.stem(x, step, 1.0, page.y(step - 7));
        }
        // It begins below the line and lies right above it for the rest.
        page.line((312.0, top + 9.0), (336.0, top - 8.0), 3.0);
        page.line((336.0, top - 8.0), (378.0, top - 9.0), 3.0);
        // A line without an end that crosses the staff line, and something high
        page.line((625.0, top - 8.0), (665.0, top - 9.0), 3.0);
        page.line((912.0, top + 9.0), (936.0, top - 8.0), 3.0);
        page.line((936.0, top - 16.0), (978.0, top - 16.0), 18.0);
        let (views, chords, taken) = chords_of(&page);
        let found = slurs_on_line(&views[0], &taken, 0, &chords);
        assert_eq!(found.len(), 1);
        let (found, round) = &found[0];
        assert!(found.above && found.from == End::Chord(0) && found.to == End::Chord(1) && !round);
    }

    #[test]
    fn uneven_edge_of_a_line_is_no_curve() {
        let found = |width: f32| {
            let mut page = Drawing::staff();
            let y = page.y(-2);
            // It rises from the line and comes back to it.
            let point = |t: f32| (500.0 + 90.0 * t, y - 2.0 - 3.5 * (1.0 - (2.0 * t - 1.0).powi(2)));
            let points: Vec<(f32, f32)> = (0..=30).map(|k| point(k as f32 / 30.0)).collect();
            points.windows(2).for_each(|p| page.line(p[0], p[1], width));
            let (views, _, mut taken) = chords_of(&page);
            taken.old = false;
            arcs(&views[0], &taken).len()
        };
        // A tie on the line makes it thicker.
        assert_eq!([1.0, 1.5, 2.0, 3.0, 4.0].map(found), [0, 0, 1, 1, 1]);
    }

    #[test]
    fn long_slur_that_falls_at_its_end() {
        let mut page = Drawing::staff();
        let (a, b) = (150.0, 1350.0);
        let point = |t: f32| {
            (
                a + t * (b - a),
                page.y(15) - 10.0 * (1.0 - (1.0 - 5.0 * t).max(0.0).powi(2)) + 150.0 * t.powi(4),
            )
        };
        let points: Vec<(f32, f32)> = (0..=60).map(|k| point(k as f32 / 60.0)).collect();
        points.windows(2).for_each(|p| page.line(p[0], p[1], 3.0));
        let (views, _, taken) = chords_of(&page);
        let found = arcs(&views[0], &taken);
        assert_eq!(found.len(), 1);
        let rough = smooth(&found[0]) / SPACING;
        assert!(
            found[0].last().0 - found[0].first().0 > 1100.0 && rough > 0.2,
            "{rough}"
        );
    }

    #[test]
    fn long_slurs_of_old_prints_are_flat() {
        let mut page = Drawing::staff();
        // Below the staff: straight for the most part, with bent ends
        let (a, b, y) = (200.0, 1200.0, page.y(-9));
        page.line((a, y - 7.0), (a + 40.0, y), 3.0);
        page.line((a + 40.0, y), (b - 40.0, y), 3.0);
        page.line((b - 40.0, y), (b, y - 7.0), 3.0);
        let (views, _, taken) = chords_of(&page);
        let found = arcs(&views[0], &taken);
        assert_eq!(found.len(), 1);
        assert!(found[0].last().0 - found[0].first().0 > 900.0);
        assert!(long_and_whole(&found[0], SPACING));
    }

    #[test]
    fn curves_inside_of_a_beam() {
        let view = &Drawing::staff().views()[0];
        let s = view.spacing;
        let ends = [300.0, 420.0];
        let beam = |up: bool| {
            let tips = ends.map(|x| view.geometry.to_page(x, 150.0));
            [Beam { tips, up }]
        };
        // `below`: how far below the ends of the stems, in staff spacings
        let arc = |below: f32| Stroke {
            points: (290..=420).map(|x| (x as f32, 150.0 + below * s)).collect(),
        };
        assert!(within_beam(&arc(0.3), view, &beam(true)) && within_beam(&arc(-0.3), view, &beam(false)));
        // Slurs right beside it
        assert!(!within_beam(&arc(-0.3), view, &beam(true)) && !within_beam(&arc(0.0), view, &beam(true)));
        assert!(!within_beam(&arc(0.9), view, &beam(true)));
    }

    #[test]
    fn feet_of_digits_are_no_curves() {
        // Stroke with a foot right above the highest line
        let read = |height: f32, width: f32| {
            let mut page = Drawing::staff();
            let y = page.y(4) - 0.35 * SPACING;
            page.line((393.0, y), (407.0, y), 3.0);
            page.line((400.0, y), (400.0, y - height * SPACING), width);
            let view = &page.views()[0];
            let (from, to) = (view.geometry.from_page(393.0, y), view.geometry.from_page(407.0, y));
            let points = (from.0 as i32..=to.0 as i32).map(|x| (x as f32, from.1)).collect();
            is_foot(view, &Stroke { points })
        };
        assert!(read(1.2, 4.0));
        // A stem, the end of a curve without anything above it, and something wide
        assert!(!read(3.5, 4.0) && !read(0.1, 4.0) && !read(1.2, 24.0));
    }

    #[test]
    fn arcs_between_the_lines_of_the_staff() {
        let view = &Drawing::staff().views()[0];
        let arc = |step: i32| Stroke {
            points: (300..=320).map(|x| (x as f32, view.step_y(step))).collect(),
        };
        assert!(is_between_lines(view, &arc(3)) && is_between_lines(view, &arc(-3)));
        assert!(!is_between_lines(view, &arc(5)) && !is_between_lines(view, &arc(-5)));
    }

    #[test]
    fn beam_beside_its_slur() {
        let view = &Drawing::staff().views()[0];
        let s = view.spacing;
        // Flat arcs between the same notes, `up` spacings above the ends of the stems
        let arc = |up: f32, bow: f32| Found {
            staff: 0,
            arc: Stroke {
                points: (0..=100)
                    .map(|i| {
                        let t = i as f32 / 50.0 - 1.0;
                        (300.0 + 2.0 * i as f32, 150.0 - (up + bow * (1.0 - t * t)) * s)
                    })
                    .collect(),
            },
            from: End::Chord(0),
            to: End::Chord(3),
            cost: 1.0,
            above: true,
            dashed: false,
        };
        let tip = |x: f32| view.geometry.to_page(x, 150.0);
        let beams = [Beam {
            tips: [tip(300.0), tip(500.0)],
            up: true,
        }];
        let all = [arc(0.0, 0.15), arc(1.0, 0.5)];
        assert!(is_beam_beside_slur(&all[0], &all, view, &beams));
        assert!(!is_beam_beside_slur(&all[1], &all, view, &beams));
        assert!(!is_beam_beside_slur(&all[0], &all[..1], view, &beams));
    }

    #[test]
    fn far_slur_of_an_old_print() {
        let mut page = Drawing::staff();
        for x in [300.0, 500.0, 700.0] {
            page.head(x, 1, 1.0);
            page.stem(x, 1, 1.0, page.y(-6));
        }
        let (_, chords, _) = chords_of(&page);
        let view = &page.views()[0];
        let shift = chords[0].x - 300.0;
        let slur = |right: f32| Stroke {
            points: (300..right as i32)
                .map(|x| {
                    let t = (x as f32 - 300.0) / (right - 300.0) * 2.0 - 1.0;
                    (x as f32 + shift, view.step_y(4) - 90.0 - 20.0 * (1.0 - t.powi(4)))
                })
                .collect(),
        };
        assert!(is_one_bow(&slur(700.0), SPACING));
        assert!(connect(view, 0, &chords, slur(700.0), true, true).is_none());
        let found = far_slur(view, 0, &chords, &slur(700.0)).unwrap();
        assert!(found.above && found.from == End::Chord(0) && found.to == End::Chord(2));
        // In the staff, it is the rest of a line.
        let low = slur(700.0).points.iter().map(|p| (p.0, p.1 + 110.0)).collect();
        assert!(far_slur(view, 0, &chords, &Stroke { points: low }).is_none());
        // Short ones have to be close to their notes.
        assert!(far_slur(view, 0, &chords, &slur(490.0)).is_none());
    }

    #[test]
    fn two_bows_in_a_row() {
        let points = (0..400).map(|x| (x as f32, 20.0 * (x as f32 / 200.0 * std::f32::consts::PI).sin().abs()));
        assert!(!is_one_bow(
            &Stroke {
                points: points.collect()
            },
            SPACING
        ));
    }

    #[test]
    fn slur_that_touches_a_hairpin() {
        let s = SPACING;
        // `width`: of the place where both are one stroke
        let count = |width: f32| {
            let mut page = Drawing::staff();
            let top = page.y(12);
            let y = |d: f32| top + 0.02 * d * d * s;
            let points = (-60..=60).map(|k| (600.0 + 0.1 * k as f32 * s, y(0.1 * k as f32)));
            let points: Vec<(f32, f32)> = points.collect();
            for p in points.windows(2) {
                page.line(p[0], p[1], 3.0);
            }
            page.line(
                (600.0 - width / 2.0 * s, top - 7.0),
                (600.0 + width / 2.0 * s, top - 7.0),
                13.0,
            );
            let view = &page.views()[0];
            let taken = Taken::new(std::slice::from_ref(view), 0, &[], &Known::default(), &[]);
            arcs(view, &taken).len()
        };
        // If more is hidden, the ends are too flat to be curves.
        assert_eq!((count(2.8), count(6.0)), (1, 0));
    }

    #[test]
    fn half_tie_at_the_end_of_the_staff() {
        let mut page = Drawing::staff();
        page.head(1290.0, 0, 1.0);
        page.stem(1290.0, 0, 1.0, page.y(7));
        for k in 0..60 {
            let t = k as f32 / 30.0 - 1.0;
            let (x, y) = (1300.0 + 0.9 * k as f32, page.y(-2) + 4.0 + 8.0 * (1.0 - t * t));
            page.line((x, y), (x, y), 3.0);
        }
        let (views, chords, taken) = chords_of(&page);
        let heads = detect_heads(&views, &Known::default());
        let found = open_ties(&views[0], &taken, 0, &chords, &heads);
        assert_eq!(found.len(), 1);
        assert!(!found[0].0.above && found[0].0.to == End::Open);
    }

    /// Draws a flat arc
    fn thin_arc(page: &mut Drawing, (x0, x1): (f32, f32), end: f32, bend: f32, width: f32) {
        let point = |t: f32| (x0 + t * (x1 - x0), end + bend * 4.0 * t * (1.0 - t));
        for k in 0..20 {
            page.line(point(k as f32 / 20.0), point((k + 1) as f32 / 20.0), width);
        }
    }

    #[test]
    fn tiny_tie_between_heads_that_nearly_touch() {
        // The lower half of small circles below two heads, `stems`: direction that the search gets
        let below = |sizes: &[f32], stems: StemDirection| {
            let mut page = Drawing::staff();
            for x in [600.0, 640.0] {
                page.head(x, 1, 1.0);
                page.stem(x, 1, 1.0, page.y(8));
            }
            for w in sizes {
                let point = |k: i32| {
                    let angle = std::f32::consts::PI * k as f32 / 12.0;
                    (620.0 + w * angle.cos(), page.y(1) + 20.0 + w * angle.sin())
                };
                let points: Vec<(f32, f32)> = (0..=12).map(point).collect();
                points.windows(2).for_each(|p| page.line(p[0], p[1], 2.0));
            }
            let views = page.views();
            let mut heads = detect_heads(&views, &Known::default());
            heads.sort_by(|a, b| a.view.0.total_cmp(&b.view.0));
            let taken = Taken::new(&views, 0, &heads, &Known::default(), &[]);
            tiny_tie(&views[0], &taken, (heads[0].view, heads[1].view), Some(stems)).map(|t| !t.1)
        };
        use StemDirection::{Down, Up};
        assert_eq!(below(&[8.0], Up), Some(true));
        // A tie on the side of the stems, and a blob
        assert_eq!(below(&[8.0], Down), None);
        assert_eq!(below(&[0.5, 2.0, 3.5, 5.0, 6.5, 8.0], Up), None);
    }

    /// The ledger lines of two close heads touch each other.
    #[test]
    fn touching_ledger_lines_are_no_tie() {
        let read = |tied: bool| {
            let mut page = Drawing::staff();
            for (a, b) in [(600.0, 636.0), (700.0, 736.0)] {
                page.head(a, -6, 1.0);
                page.head(b, -6, 1.0);
                for x in [a, b] {
                    page.stem(x, -6, 1.0, page.y(1));
                }
                let y = page.y(-6) + 4.0;
                page.line((a - 19.0, y), (b + 19.0, y), 3.0);
                if tied {
                    let y = page.y(-6);
                    page.line((a + 8.0, y + 11.0), (a + 14.0, y + 15.0), 2.5);
                    page.line((a + 14.0, y + 15.0), (b - 14.0, y + 15.0), 3.0);
                    page.line((b - 14.0, y + 15.0), (b - 8.0, y + 11.0), 2.5);
                }
            }
            let (views, chords, taken) = chords_of(&page);
            let heads = detect_heads(&views, &Known::default());
            ties(&views[0], &taken, 0, &chords, &heads).len()
        };
        assert_eq!([read(false), read(true)], [0, 2]);
    }

    #[test]
    fn thin_ties_beside_chords() {
        let s = SPACING;
        // `gap`: distance of the heads; `start`: that of the ends from them; `width`: of the stroke in pixels
        let tie = |step: i32, gap: f32, start: f32, width: f32| {
            let mut page = Drawing::staff();
            let xs = [400.0, 400.0 + gap * s];
            for x in xs {
                page.head(x, step, 1.0);
                page.stem(x, step, 1.0, page.y(step) - 3.5 * s);
            }
            let end = page.y(step) + start * s;
            thin_arc(&mut page, (xs[0] + 0.8 * s, xs[1] - 0.8 * s), end, 0.3 * s, width);
            let (views, chords, taken) = chords_of(&page);
            let a: Vec<(f32, f32)> = chords.iter().map(|c| (c.x, c.top)).collect();
            tie_between(&views[0], &taken, (a[0], a[1]), None, TIE).map(|t| t.1)
        };
        // Its middle lies where the next ledger line would be.
        assert_eq!(tie(-6, 2.9, 0.75, 2.0), Some(false));
        // Farther from the heads, as those of a chord with a stem to the other side
        assert_eq!(tie(-3, 4.5, 1.05, 2.0), Some(false));
        assert_eq!(tie(-3, 4.5, 1.8, 2.0), None);
        assert_eq!(tie(-3, 4.5, 0.85, 1.4), Some(false));
    }

    #[test]
    fn two_ties_of_a_chord() {
        let mut page = Drawing::staff();
        for (x, step) in [(300.0, 1), (300.0, 4), (700.0, 1), (700.0, 4)] {
            page.head(x, step, 1.0);
        }
        for x in [300.0, 700.0] {
            page.stem(x, 1, 1.0, page.y(9));
        }
        let (views, _, _) = chords_of(&page);
        let mut heads = detect_heads(&views, &Known::default());
        detect_durations(&views, &mut Known::default(), &mut heads);
        let chords = chords(&views[0], 0, &heads, &[], WHOLE);
        assert_eq!(chords.len(), 2);
        let (from, to) = (chords[0].heads[1], chords[1].heads[1]);
        let curve = |y: f32| Curve {
            staff: 0,
            kind: CurveKind::Tie,
            above: true,
            from,
            to,
            parts: vec![vec![(320.0, y + 5.0), (500.0, y), (680.0, y + 5.0)]],
            score: 1.0,
            manual: false,
            dashed: false,
        };
        let mut curves = [curve(page.y(3)), curve(page.y(6))];
        separate(&mut curves, &views, &heads, &[chords]);
        assert_eq!((heads[curves[0].from].step, heads[curves[0].to].step), (1, 1));
        assert_eq!((heads[curves[1].from].step, heads[curves[1].to].step), (4, 4));
    }

    #[test]
    fn ties_below_the_heads_of_a_chord() {
        let mut page = Drawing::staff();
        for (x, step) in [(300.0, -1), (300.0, 1), (400.0, -1), (400.0, 1)] {
            page.head(x, step, 1.0);
        }
        for x in [300.0, 400.0] {
            page.stem(x, -1, 1.0, page.y(8));
        }
        let (views, _, _) = chords_of(&page);
        let mut heads = detect_heads(&views, &Known::default());
        detect_durations(&views, &mut Known::default(), &mut heads);
        let chords = [chords(&views[0], 0, &heads, &[], WHOLE)];
        let s = views[0].spacing;
        // Step of the head with a tie whose ends are 0.6 spacings beside this step
        let read = |step: i32, above: bool| {
            let y = views[0].step_y(step) + if above { -0.6 } else { 0.6 } * s;
            let tie = Found {
                staff: 0,
                arc: Stroke {
                    points: vec![(315.0, y), (385.0, y)],
                },
                from: End::Chord(0),
                to: End::Chord(1),
                cost: 0.0,
                above,
                dashed: false,
            };
            for same in 0..2 {
                assert_eq!(tied(&views, &heads, &chords, &tie, &tie, (same, same), false), None);
            }
            let (from, _) = tied(&views, &heads, &chords, &tie, &tie, (0, 1), false).unwrap();
            heads[from].step
        };
        assert_eq!([read(-1, false), read(1, false)], [-1, 1]);
        assert_eq!([read(-1, true), read(1, true)], [-1, 1]);
    }

    #[test]
    fn long_arc_whose_beginning_is_lost() {
        // Is an arc found that begins so far behind the first note, in staff spacings?
        let found = |start: f32, arch: f32| {
            let mut page = Drawing::staff();
            for x in [300.0, 800.0] {
                page.hollow_head(x, 5);
                page.stem(x, 5, 1.0, page.y(-2));
            }
            let (views, chords, _) = chords_of(&page);
            let (view, s) = (&views[0], views[0].spacing);
            let (a, b) = (chords[0].x + start * s, chords[1].x - 0.1 * s);
            let (first, last) = (view.step_y(7), view.step_y(6));
            let points = (0..=40).map(|k| k as f32 / 40.0).map(|t| {
                let bow = 4.0 * t * (1.0 - t) * arch * s;
                (a + (b - a) * t, first + (last - first) * t - bow)
            });
            let arc = Stroke {
                points: points.collect(),
            };
            let found = connect(view, 0, &chords, arc, false, true);
            found.map(|f| (f.from, f.to)) == Some((End::Chord(0), End::Chord(1)))
        };
        assert!(found(2.0, 1.2));
        assert!(found(3.4, 1.2));
        // Too far, or perhaps only a line
        assert!(!found(6.0, 1.2));
        assert!(!found(3.4, 0.3));
    }

    #[test]
    fn arc_that_clears_a_higher_note() {
        // Is an arc from the first to the last of three notes found? `middle`: step of the second one, `end`: step of both
        // ends, `beside`: how far it begins before the first note, in staff spacings
        let found = |middle: i32, end: i32, beside: f32| {
            let mut page = Drawing::staff();
            for (x, step) in [(300.0, 0), (400.0, middle), (500.0, 0)] {
                page.head(x, step, 1.0);
                page.stem(x, step, 1.0, page.y(step - 7));
            }
            let (views, chords, _) = chords_of(&page);
            let (view, s) = (&views[0], views[0].spacing);
            let (a, b) = (chords[0].x - beside * s, chords[2].x);
            let y = view.step_y(end);
            let points = (0..=40).map(|k| k as f32 / 40.0).map(|t| {
                let bow = 4.0 * t * (1.0 - t) * 1.4 * s;
                (a + (b - a) * t, y - bow)
            });
            let arc = Stroke {
                points: points.collect(),
            };
            let found = connect(view, 0, &chords, arc, false, true);
            found.map(|f| (f.from, f.to)) == Some((End::Chord(0), End::Chord(2)))
        };
        // Also a little before the first note of the line, where it could come from the line before
        assert!(found(6, 7, 0.0) && found(6, 6, 0.6));
        // It is too far from all of the notes, or from the outer ones.
        assert!(!found(1, 7, 0.0));
        assert!(!found(6, 5, 1.2));
    }

    #[test]
    fn long_ties_into_the_next_line() {
        let mut page = Drawing::staff();
        page.hollow_head(900.0, 0);
        page.stem(900.0, 0, 1.0, page.y(7));
        // In the space below the line under the head
        let y = page.y(0);
        page.line((914.0, y + 26.0), (930.0, y + 29.0), 3.0);
        page.line((930.0, y + 29.0), (1300.0, y + 31.0), 3.0);
        let (views, chords, taken) = chords_of(&page);
        let heads = detect_heads(&views, &Known::default());
        let found = long_open_ties(&views[0], &taken, 0, &chords, &heads);
        assert_eq!(found.len(), 1);
        assert!(!found[0].0.above && found[0].0.to == End::Open);
    }

    #[test]
    fn dashes_around_a_line_need_other_dashed_curves() {
        let found_of = |dashes: &[(f32, f32, f32, f32)], width: f32| {
            let mut page = Drawing::staff();
            let top = page.y(4);
            for &(x0, y0, x1, y1) in dashes {
                page.line((x0, top + y0), (x1, top + y1), width);
            }
            let views = page.views();
            let taken = Taken::new(&views, 0, &[], &Known::default(), &[]);
            let found = dashed_arcs(&views[0], &taken);
            found.iter().map(|f| f.1).collect::<Vec<_>>()
        };
        let found = |dashes: &[(f32, f32, f32, f32)]| found_of(dashes, 2.0);
        // The same arc above the staff and around its top line, which hides the parts between the dashes
        let clear = [
            (300.0, -40.0, 310.0, -46.0),
            (320.0, -50.0, 332.0, -53.0),
            (342.0, -53.0, 354.0, -50.0),
            (364.0, -46.0, 374.0, -40.0),
        ];
        assert_eq!(found(&clear), [0]);
        let around = [
            (300.0, 11.0, 308.0, 6.0),
            (326.0, -6.0, 341.0, -6.0),
            (359.0, 6.0, 367.0, 11.0),
        ];
        assert_eq!(found(&around), [5]);
        // Behind a steep dash through the line
        let y = |x: f32| 40.0 * ((x - 355.0) / 55.0).powi(2) - 28.0;
        let steep = [(300.0, 311.0), (326.0, 346.0), (361.0, 377.0)].map(|(a, b)| (a, y(a), b, y(b)));
        assert_eq!(found_of(&steep, 5.0), [2]);
        // Two of them are only the beginning of a curve at the end of the line.
        let begin = |x: f32| [(x, -14.0, x + 9.0, -33.0), (x + 26.0, -42.0, x + 38.0, -36.0)];
        assert_eq!(found_of(&begin(300.0), 5.0), []);
        assert_eq!(found_of(&begin(1315.0), 5.0), [CONTINUED]);
    }

    #[test]
    fn dashes_drawn_by_hand_connect_two_notes() {
        let dashes = [
            (300.0, -40.0, 309.0, -44.0),
            (329.0, -48.0, 349.0, -54.0),
            (369.0, -54.0, 388.0, -54.0),
            (418.0, -52.0, 435.0, -47.0),
            (445.0, -38.0, 456.0, -30.0),
        ];
        let arcs = |count: usize| {
            let mut page = Drawing::staff();
            let top = page.y(4);
            for &(x0, y0, x1, y1) in &dashes[..count] {
                page.line((x0, top + y0), (x1, top + y1), 4.0);
            }
            let views = page.views();
            let taken = Taken::new(&views, 0, &[], &Known::default(), &[]);
            dashed_arcs(&views[0], &taken)
        };
        assert!(arcs(4).is_empty());
        let mut found = arcs(5);
        assert_eq!(found.iter().map(|f| f.1).collect::<Vec<_>>(), [SPARSE]);
        let arc = found.remove(0).0;
        let (a, b) = (arc.first(), arc.last());
        let chord = |x: f32| Chord {
            heads: vec![0],
            x,
            top: a.1 + 50.0,
            bottom: a.1 + 50.0,
            tip: None,
            stem: None,
            voice: 0,
            time: 192,
            beam: false,
            grace: false,
        };
        let ends = |left: f32, right: f32| {
            let chords = [chord(a.0 - 200.0), chord(a.0 - left), chord(b.0 + right)];
            around(0, &chords, arc.clone(), 20.0).map(|f| (f.from, f.to, f.dashed))
        };
        assert!(ends(40.0, 20.0) == Some((End::Chord(1), End::Chord(2), true)));
        assert!(ends(70.0, 20.0).is_none() && ends(40.0, 70.0).is_none());
    }

    #[test]
    fn dashed_curve_goes_on_to_the_speck_at_its_end() {
        // `speck`: place from the top line, and size
        let end = |speck: Option<(f32, f32, f32)>| {
            let mut page = Drawing::staff();
            let top = page.y(4);
            for (x0, y0, x1, y1) in [
                (300.0, -40.0, 310.0, -46.0),
                (320.0, -50.0, 332.0, -53.0),
                (342.0, -53.0, 354.0, -50.0),
                (364.0, -46.0, 374.0, -40.0),
            ] {
                page.line((x0, top + y0), (x1, top + y1), 2.0);
            }
            if let Some((x, y, size)) = speck {
                page.line((x, top + y), (x, top + y), size);
            }
            let views = page.views();
            let taken = Taken::new(&views, 0, &[], &Known::default(), &[]);
            let end = dashed_arcs(&views[0], &taken)[0].0.last();
            views[0].geometry.to_page(end.0, end.1).0
        };
        let whole = end(None);
        assert!((whole - 374.0).abs() < 3.0, "{whole}");
        assert!((end(Some((390.0, -27.0, 4.0))) - 390.0).abs() < 2.0);
        // Noise of a scan, too large, and too far below
        assert_eq!(end(Some((390.0, -27.0, 1.0))), whole);
        assert_eq!(end(Some((390.0, -27.0, 9.0))), whole);
        assert_eq!(end(Some((390.0, -8.0, 4.0))), whole);
    }

    #[test]
    fn beginning_of_a_dashed_curve_needs_the_rest() {
        let curve = |staff: usize, from: End, to: End, above: bool| Found {
            staff,
            arc: Stroke {
                points: vec![(300.0, 60.0), (320.0, 50.0), (340.0, 60.0)],
            },
            from,
            to,
            cost: 0.1,
            above,
            dashed: true,
        };
        let lines = Lines {
            systems: &[],
            lines: &[vec![Some(0), Some(1)], vec![Some(2), Some(3)]],
            barlines: &[],
        };
        let begin = curve(1, End::Chord(5), End::Open, true);
        let rest = |staff: usize, above: bool| [curve(staff, End::Open, End::Chord(0), above)];
        assert!(goes_on(&begin, &rest(3, true), &lines));
        assert!(!goes_on(&begin, &rest(2, true), &lines) && !goes_on(&begin, &rest(3, false), &lines));
        assert!(!goes_on(
            &begin,
            &[curve(3, End::Chord(0), End::Chord(2), true)],
            &lines
        ));
    }

    #[test]
    fn slur_from_a_rest_to_the_staff_below() {
        // Both staves are at the same place, which does not matter here.
        let views = [Drawing::staff().views(), Drawing::staff().views()].concat();
        let chord = |k: usize, x: f32| Chord {
            heads: vec![k],
            x,
            top: 200.0,
            bottom: 200.0,
            tip: Some((x + 12.0, 130.0)),
            stem: Some(StemDirection::Up),
            voice: 0,
            time: 96,
            beam: true,
            grace: false,
        };
        let upper: Vec<Chord> = (0..4).map(|k| chord(k, 300.0 + 60.0 * k as f32)).collect();
        let chords = [upper, vec![chord(4, 540.0), chord(5, 600.0)]];
        let slur = |from: f32, to: f32| {
            let arc = Stroke {
                points: vec![(from, 60.0), ((from + to) / 2.0, 40.0), (to, 60.0)],
            };
            over_two_staves(&views, &chords, 0, &arc).map(|c| (c.from, c.to))
        };
        assert_eq!(slur(250.0, 615.0), Some((0, 5)));
        assert_eq!(slur(150.0, 615.0), None);
        assert_eq!(slur(250.0, 495.0), None);
        // It begins a little behind the first note, not above the second one.
        let lower = [400.0, 460.0, 700.0, 760.0].iter().enumerate();
        let chords = [Vec::new(), lower.map(|(k, &x)| chord(k, x)).collect()];
        let arc = Stroke {
            points: vec![(432.0, 60.0), (600.0, 40.0), (775.0, 60.0)],
        };
        let found = over_two_staves(&views, &chords, 0, &arc);
        assert_eq!(found.map(|c| (c.from, c.to)), Some((0, 3)));
    }

    #[test]
    fn slur_that_comes_down_into_the_staff_below() {
        // Both staves are at the same place, which does not matter here.
        let views = [Drawing::staff().views(), Drawing::staff().views()].concat();
        let (high, low) = (views[0].step_y(9), views[0].step_y(0));
        let chord = |k: usize, x: f32, tip: f32| Chord {
            heads: vec![k],
            x,
            top: tip + 60.0,
            bottom: tip + 60.0,
            tip: Some((x + 12.0, tip)),
            stem: Some(StemDirection::Up),
            voice: 0,
            time: 96,
            beam: true,
            grace: false,
        };
        let upper: Vec<Chord> = (0..3).map(|k| chord(k, 300.0 + 60.0 * k as f32, high + 20.0)).collect();
        let lower = |x: f32| vec![chord(3, x - 60.0, low + 20.0), chord(4, x, low + 20.0)];
        let slur = |from: f32, upper: &[Chord], x: f32| {
            let points = vec![(from, high), (from + 300.0, high - 25.0), (900.0, low)];
            into_staff_below(&views, &[upper.to_vec(), lower(x)], 0, &Stroke { points })
        };
        assert_eq!(slur(314.0, &upper, 890.0), Some((End::Chord(0), 4)));
        assert_eq!(slur(250.0, &upper, 890.0), Some((End::Open, 4)));
        // No note at its end, or one in its own staff
        assert_eq!(slur(314.0, &upper, 1000.0), None);
        let more = [upper.clone(), vec![chord(5, 880.0, low + 20.0)]].concat();
        assert_eq!(slur(314.0, &more, 890.0), None);
        let next = [upper.clone(), vec![chord(5, 1000.0, low + 20.0)]].concat();
        assert!(slur(314.0, &next, 890.0).is_some());
    }

    #[test]
    fn slur_that_comes_out_of_the_staff_below() {
        // Both staves are at the same place, which does not matter here.
        let views = [Drawing::staff().views(), Drawing::staff().views()].concat();
        let s = views[0].spacing;
        let (high, low) = (views[0].step_y(6), views[0].step_y(0));
        let chord = |k: usize, x: f32, tip: f32| Chord {
            heads: vec![k],
            x,
            top: tip + 60.0,
            bottom: tip + 60.0,
            tip: Some((x + 12.0, tip)),
            stem: Some(StemDirection::Up),
            voice: 0,
            time: 96,
            beam: false,
            grace: false,
        };
        let lower = [chord(0, 200.0, low), chord(1, 300.0, low + s)];
        // `upper`: places of the notes in the upper staff, `from`: beginning of the slur
        let slur = |from: (f32, f32), upper: &[f32]| {
            let upper = upper
                .iter()
                .enumerate()
                .map(|(k, &x)| chord(k + 2, x, high + 0.8 * s))
                .collect();
            let points = vec![from, (600.0, high - 40.0), (900.0, high)];
            out_of_staff_below(&views, &[upper, lower.to_vec()], 0, &Stroke { points })
        };
        assert_eq!(slur((312.0, low), &[700.0, 890.0]), Some((1, 1)));
        // It passes the tip of the stem a little.
        assert_eq!(slur((312.0, low + 1.5 * s), &[700.0, 890.0]), Some((1, 1)));
        // No note at its beginning or its end, or one in its own staff
        assert_eq!(slur((400.0, low), &[700.0, 890.0]), None);
        assert_eq!(slur((312.0, low), &[700.0]), None);
        assert_eq!(slur((312.0, low), &[330.0, 890.0]), None);
    }

    #[test]
    fn a_shared_head_has_one_tie_per_voice() {
        let mut page = Drawing::staff();
        page.head(300.0, 1, 1.0);
        page.stem(300.0, 1, 1.0, page.y(8));
        let head = detect_heads(&page.views(), &Known::default()).remove(0);
        let note = |x: f32, stem: StemDirection| NoteHead {
            x,
            stem: Some(stem),
            ..head.clone()
        };
        let (up, down) = (StemDirection::Up, StemDirection::Down);
        let tie = |from: usize, to: usize, score: f32| Curve {
            staff: 0,
            kind: CurveKind::Tie,
            above: false,
            from,
            to,
            parts: vec![vec![(0.0, 0.0)]],
            score,
            manual: false,
            dashed: false,
        };
        let left = |heads: &[NoteHead], ties: &[Curve]| {
            let mut curves = ties.to_vec();
            one_tie_per_voice(&mut curves, heads, &|_| 20.0);
            curves.iter().map(|c| (c.from, c.to)).collect::<Vec<_>>()
        };
        // Both notes of the first head are tied to the third note, whose head is shared as well.
        let heads = [note(300.0, up), note(301.0, down), note(400.0, up), note(401.0, down)];
        assert_eq!(left(&heads, &[tie(0, 2, 0.9), tie(1, 2, 0.8)]), [(0, 2), (1, 3)]);
        assert_eq!(left(&heads, &[tie(1, 2, 0.9), tie(1, 3, 0.8)]), [(0, 2), (1, 3)]);
        // Without a second voice there, only one tie is left.
        assert_eq!(left(&heads[..3], &[tie(0, 2, 0.7), tie(1, 2, 0.8)]), [(1, 2)]);
        assert_eq!(left(&heads, &[tie(0, 2, 0.7), tie(1, 3, 0.8)]).len(), 2);
    }

    #[test]
    fn a_tie_ends_at_its_notes() {
        let mut page = Drawing::staff();
        page.head(300.0, 1, 1.0);
        page.stem(300.0, 1, 1.0, page.y(8));
        page.head(500.0, 1, 1.0);
        page.stem(500.0, 1, 1.0, page.y(8));
        let heads = detect_heads(&page.views(), &Known::default());
        let ends = |kind: CurveKind, from: i32, to: i32| {
            let mut curve = Curve {
                staff: 0,
                kind,
                above: false,
                from: 0,
                to: 1,
                parts: vec![(from..=to).map(|x| (x as f32, 100.0)).collect()],
                score: 1.0,
                manual: false,
                dashed: false,
            };
            cut_behind_notes(&mut curve, &heads, 20.0);
            let part = &curve.parts[0];
            (part[0].0 as i32, part[part.len() - 1].0 as i32)
        };
        assert_eq!(ends(CurveKind::Tie, 290, 510), (290, 510));
        let (from, to) = ends(CurveKind::Tie, 270, 530);
        assert!((308..316).contains(&from) && (484..492).contains(&to), "{from} {to}");
        assert_eq!(ends(CurveKind::Slur, 270, 530), (270, 530));
    }

    #[test]
    fn dashed_halves_go_on_dashed() {
        use crate::corrections::Joint;
        let mut page = Drawing::staff();
        for x in [300.0, 1200.0] {
            page.head(x, 1, 1.0);
            page.stem(x, 1, 1.0, page.y(8));
        }
        let (view, _, _) = chords_of(&page);
        let views = [view.clone(), view].concat();
        // Each staff is a system, and both are at the same place, which does not matter here.
        let mut heads = detect_heads(&views[..1], &Known::default());
        detect_durations(&views[..1], &mut Known::default(), &mut heads);
        let below: Vec<NoteHead> = heads.iter().map(|h| NoteHead { staff: 1, ..h.clone() }).collect();
        heads.extend(below);
        let chords: Vec<Vec<Chord>> = (0..2).map(|k| chords(&views[k], k, &heads, &[], WHOLE)).collect();
        let half = |staff: usize, y: f32, dashed: bool| {
            let (from, to, x) = if staff == 0 {
                (End::Chord(1), End::Open, 1220.0)
            } else {
                (End::Open, End::Chord(0), 200.0)
            };
            let y = views[staff].step_y(1) + y;
            let points = (0..5).map(|k| (x + 20.0 * k as f32, y)).collect();
            Found {
                staff,
                arc: Stroke { points },
                from,
                to,
                cost: 0.1,
                above: false,
                dashed,
            }
        };
        let joints = [Joint::Separate];
        let page = Lines {
            systems: &System::from_joints(&joints),
            lines: &[vec![Some(0)], vec![Some(1)]],
            barlines: &[],
        };
        // The dashed half of the first line is closer to the other one of the second line.
        let found = vec![
            half(0, 25.0, true),
            half(0, 15.0, false),
            half(1, 27.0, false),
            half(1, 60.0, true),
        ];
        let (out, _) = finish(&views, &page, &heads, &chords, (found, Vec::new()), false);
        let mut prints: Vec<(bool, f32)> = out
            .iter()
            .map(|c| (c.dashed, c.parts[1][0].1 - c.parts[0][0].1))
            .collect();
        prints.sort_by_key(|p| p.0);
        assert_eq!(prints.len(), 2);
        assert!(
            !prints[0].0 && (prints[0].1 - 12.0).abs() < 3.0 && prints[1].0 && (prints[1].1 - 35.0).abs() < 3.0,
            "{prints:?}"
        );
    }

    #[test]
    fn music_before_a_system_can_be_elsewhere() {
        use crate::corrections::Joint;
        let joints = [Joint::System, Joint::Separate, Joint::System];
        let systems = System::from_joints(&joints);
        let bar = |staff: usize, x: f32, kind: BarlineKind| Barline {
            staff,
            x,
            y: 0.0,
            kind,
            u0: x,
            u1: x,
        };
        let mut bars = vec![
            bar(0, 500.0, BarlineKind::RepeatEnd),
            bar(0, 900.0, BarlineKind::RepeatEnd),
            bar(1, 900.0, BarlineKind::RepeatEnd),
        ];
        assert!(behind_jump(&systems, &[], 0) && behind_jump(&systems, &bars, 1));
        bars[1].kind = BarlineKind::Single;
        assert!(!behind_jump(&systems, &bars, 1));
    }

    #[test]
    fn long_notes_sound_on() {
        let chord = |(x, time): (f32, u32)| Chord {
            heads: vec![0],
            x,
            top: 200.0,
            bottom: 200.0,
            tip: None,
            stem: None,
            voice: 0,
            time,
            beam: false,
            grace: false,
        };
        let chords = |all: &[(f32, u32)]| all.iter().copied().map(chord).collect::<Vec<_>>();
        // A half note with triplets above it, and one before eighth notes in the same voice
        let above = chords(&[(100.0, 384), (125.0, 64), (160.0, 64), (195.0, 192)]);
        let before = chords(&[(100.0, 384), (190.0, 96), (230.0, 96), (270.0, 192)]);
        // Words below the notes can move them apart.
        let words = chords(&[(100.0, 384), (170.0, 96), (270.0, 96), (350.0, 192)]);
        assert!(sounds_on(&above, 0, 20.0));
        assert!(!sounds_on(&above, 1, 20.0) && !sounds_on(&before, 0, 20.0));
        assert!(!sounds_on(&words, 0, 20.0));
    }

    #[test]
    fn slur_in_the_view_of_the_staff_above() {
        // Both staves are at the same place, which does not matter here.
        let views = [Drawing::staff().views(), Drawing::staff().views()].concat();
        let chord = |k: usize| {
            let x = 300.0 + 50.0 * k as f32;
            Chord {
                heads: vec![k],
                x,
                top: 200.0,
                bottom: 200.0,
                tip: Some((x + 12.0, 130.0)),
                stem: Some(StemDirection::Up),
                voice: 0,
                time: 192,
                beam: k < 2,
                grace: false,
            }
        };
        let chords = [Vec::new(), (0..3).map(chord).collect()];
        let arc = |from: f32, to: f32| Stroke {
            points: vec![(from, 105.0), ((from + to) / 2.0, 95.0), (to, 105.0)],
        };
        assert_eq!(over_group_below(&views, &chords, 0, &arc(315.0, 410.0)), Some((0, 2)));
        assert_eq!(over_group_below(&views, &chords, 0, &arc(315.0, 365.0)), None);
    }

    #[test]
    fn slur_that_rises_from_a_grace_note() {
        // `bow`: to the left of the straight way, or none
        let read = |bow: Option<f32>, high: bool| {
            let mut page = Drawing::staff();
            let (tip, note) = ((500.0, page.y(-7)), (530.0, page.y(if high { 5 } else { -7 })));
            let (a, b) = ((tip.0 - 2.0, tip.1 - 9.0), (note.0 - 17.0, note.1 - 4.0));
            let point = |k: i32| {
                let t = k as f32 / 40.0;
                let off = bow.unwrap_or_default() * 4.0 * t * (1.0 - t);
                (a.0 + t * (b.0 - a.0) - off, a.1 + t * (b.1 - a.1))
            };
            if bow.is_some() {
                (0..40).for_each(|k| page.line(point(k), point(k + 1), 3.0));
            }
            let (views, _, taken) = chords_of(&page);
            let at = |p: (f32, f32)| views[0].geometry.from_page(p.0, p.1);
            rising_slur(&views[0], &taken, at(tip), at(note)).is_some()
        };
        assert!(read(Some(9.0), true));
        // Not without ink, and the main note has to be much higher.
        assert!(!read(None, true) && !read(Some(9.0), false));
    }

    #[test]
    fn ties_of_two_voices_with_the_same_notes() {
        let sides = |upper: bool| {
            let mut page = Drawing::staff();
            let (a, b, y) = (500.0, 600.0, page.y(-1));
            for x in [a, b] {
                page.head(x, -1, 1.0);
                page.stem(x, -1, 1.0, page.y(6));
                page.stem(x, -1, 1.0, page.y(-8));
            }
            for side in [-1.0, 1.0].into_iter().filter(|&side| upper || side > 0.0) {
                let point = |k: i32| {
                    let t = k as f32 / 20.0;
                    (a + 16.0 + t * 68.0, y + side * (8.0 + 9.0 * 4.0 * t * (1.0 - t)))
                };
                // A flag hides a part of the upper one.
                let drawn = |k: &i32| side > 0.0 || !(9..12).contains(k);
                (0..20)
                    .filter(drawn)
                    .for_each(|k| page.line(point(k), point(k + 1), 3.0));
            }
            let (views, mut known) = (page.views(), Known::default());
            let mut heads = detect_heads(&views, &known);
            detect_durations(&views, &mut known, &mut heads);
            let taken = Taken::new(&views, 0, &heads, &known, &[]);
            let chords = chords(&views[0], 0, &heads, &[], WHOLE);
            let mut found = ties(&views[0], &taken, 0, &chords, &heads);
            found.sort_by_key(|f| heads[f.1].stem == Some(StemDirection::Down));
            found.iter().map(|f| f.0.above).collect::<Vec<_>>()
        };
        assert_eq!(sides(true), [true, false]);
        assert_eq!(sides(false), [false, false]);
    }

    #[test]
    fn tie_of_a_chord_on_a_staff_line() {
        let count = |both: bool, followed: bool| {
            let mut page = Drawing::staff();
            let (a, b) = (500.0, 640.0);
            for x in [a, b] {
                page.head(x, -4, 1.0);
                page.head(x, -1, 1.0);
                page.stem(x, -4, 1.0, page.y(-11));
                page.stem(x, -1, 1.0, page.y(6));
            }
            // The upper one lies on a line apart from its ends.
            for (y, bow) in [(page.y(-4) + 10.0, 1.0), (page.y(-1) - 6.0, -1.0)] {
                if bow > 0.0 || both {
                    let points = [(0.0, 0.0), (16.0, 4.0), (88.0, 4.0), (104.0, 0.0)];
                    let points = points.map(|(x, d)| (a + 18.0 + x, y + bow * d));
                    points.windows(2).for_each(|w| page.line(w[0], w[1], 3.0));
                }
            }
            let (views, mut known) = (page.views(), Known::default());
            let mut heads = detect_heads(&views, &known);
            detect_durations(&views, &mut known, &mut heads);
            let taken = Taken::new(&views, 0, &heads, &known, &[]);
            let chords = chords(&views[0], 0, &heads, &[], WHOLE);
            let mut found = ties(&views[0], &taken, 0, &chords, &heads);
            ties_of_partners(&views[0], &chords, &heads, &[], &mut found);
            if followed {
                let arcs: Vec<Found> = found.drain(1..).map(|t| t.0).collect();
                ties_of_partners(&views[0], &chords, &heads, &arcs, &mut found);
            }
            found.len()
        };
        assert_eq!([count(true, false), count(false, false)], [2, 1]);
        // The arc itself was found, which can be longer than the one of the partner.
        assert_eq!(count(true, true), 1);
    }

    #[test]
    fn clefs_within_the_line_are_no_curves() {
        let views = Drawing::staff().views();
        let (x, y) = (500.0, views[0].staff.y_at(0.0, 500.0));
        let clef = Clef {
            staff: 0,
            kind: ClefKind::F,
            step: 2,
            octave: 0,
            x,
            y,
            half_width: 14.0,
            score: 1.0,
            old: false,
            end: 0.0,
            rows: [y - 10.0, y + 30.0],
        };
        let known = Known {
            clef_changes: vec![clef],
            ..Known::default()
        };
        let place = views[0].geometry.from_page(x, y + 20.0);
        let covers = |known: &Known| Taken::new(&views, 0, &[], known, &[]).contains(place);
        assert!(covers(&known) && !covers(&Known::default()));
    }

    #[test]
    fn whole_notes_tied_beside_other_notes() {
        // Two whole notes with a half note in between, which has the same number of a voice, and one right before the second
        let between = |time: u32, x: f32| {
            let mut page = Drawing::staff();
            for x in [300.0, 700.0] {
                page.head(x, -1, 1.0);
                page.stem(x, -1, 1.0, page.y(6));
            }
            let views = page.views();
            let heads = detect_heads(&views, &Known::default());
            assert_eq!(heads.len(), 2);
            let chord = |head: usize, x: f32, stem: Option<StemDirection>, time: u32| Chord {
                heads: vec![head],
                x: views[0].geometry.from_page(x, 300.0).0,
                top: 0.0,
                bottom: 0.0,
                tip: None,
                stem,
                voice: 0,
                time,
                beam: false,
                grace: false,
            };
            let all = vec![
                chord(0, 300.0, None, WHOLE),
                chord(0, x, Some(StemDirection::Up), time),
                chord(1, 700.0, None, WHOLE),
            ];
            let y = views[0].step_y(-1) + 14.0;
            let arc = Stroke {
                points: vec![(all[0].x + 20.0, y), (all[2].x - 20.0, y)],
            };
            let found = Found {
                staff: 0,
                arc,
                from: End::Chord(0),
                to: End::Chord(2),
                cost: 0.0,
                above: false,
                dashed: false,
            };
            tied(&views, &heads, &[all], &found, &found, (0, 2), false).is_some()
        };
        assert!(between(384, 500.0) && between(768, 680.0));
        assert!(!between(768, 500.0));
    }

    #[test]
    fn bow_of_a_letter() {
        let arc = |left: f32, y: f32| -> Vec<(f32, f32)> { (0..15).map(|x| (left + x as f32, y)).collect() };
        let inside = |points: &[(f32, f32)]| is_inside(points, (300.0, 200.0), (25.0, 14.0));
        assert!(inside(&arc(290.0, 190.0)));
        // Above the letters, and far beyond them
        assert!(!inside(&arc(290.0, 180.0)) && !inside(&arc(318.0, 190.0)));
    }

    #[test]
    fn bow_of_a_letter_at_the_edge() {
        let staff = Drawing::staff().views()[0].staff.clone();
        let s = staff.spacing_at(300.0);
        let kept = |from: f32, wide: f32, y: f32| {
            let mut open = vec![OpenCurve {
                staff: 0,
                above: true,
                leaves: false,
                heads: Vec::new(),
                next: true,
                points: (0..=10).map(|i| (from + wide * i as f32 / 10.0, y)).collect(),
            }];
            let word = Direction {
                staff: 0,
                text: "Ch.".into(),
                x: 300.0,
                y: 200.0,
                half_width: 2.0 * s,
                half_height: 0.8 * s,
                score: 0.9,
                framed: false,
                manual: false,
            };
            without_letters(&mut open, &[word], std::slice::from_ref(&staff));
            open.len()
        };
        let left = 300.0 - 1.8 * s;
        assert_eq!(kept(left, 1.5 * s, 200.0 - 0.5 * s), 0);
        // Above the word, beside it, and as long as a slur that was taken for a part of the word
        let others = [(left, 1.5, 1.2), (300.0 + 2.5 * s, 1.5, 0.5), (left, 3.0, 0.5)];
        for (from, wide, high) in others {
            assert_eq!(kept(from, wide * s, 200.0 - high * s), 1, "{wide} {high}");
        }
    }

    #[test]
    fn bar_of_a_letter() {
        let is_bar = |strokes: bool, y: i32| {
            let mut page = Drawing::staff();
            let y = page.y(y);
            page.line((500.0, y), (530.0, y - 1.0), 3.0);
            if strokes {
                for x in [500.0, 517.0] {
                    page.line((x, y - 14.0), (x, y + 14.0), 4.0);
                }
            }
            let view = &page.views()[0];
            let points = (0..=30).map(|x| view.geometry.from_page(500.0 + x as f32, y));
            is_crossbar(
                view,
                &Stroke {
                    points: points.collect(),
                },
            )
        };
        assert!(is_bar(true, -11));
        assert!(!is_bar(false, -11) && !is_bar(true, 1));
    }

    /// Chords with one head each at `x` and at a step, for tests without any picture.
    fn bare_chords(view: &CleanStaff, notes: &[(f32, i32)]) -> Vec<Chord> {
        let chord = |&(x, step): &(f32, i32)| Chord {
            heads: vec![0],
            x,
            top: view.step_y(step),
            bottom: view.step_y(step),
            tip: None,
            stem: Some(StemDirection::Down),
            voice: 0,
            time: 96,
            beam: false,
            grace: false,
        };
        notes.iter().map(chord).collect()
    }

    fn bow_between(a: (f32, f32), b: (f32, f32), height: f32) -> Stroke {
        let point = |k: i32| {
            let t = k as f32 / 60.0;
            (
                a.0 + t * (b.0 - a.0),
                a.1 + t * (b.1 - a.1) + height * 4.0 * t * (1.0 - t),
            )
        };
        Stroke {
            points: (0..=60).map(point).collect(),
        }
    }

    #[test]
    fn slur_over_low_and_high_notes() {
        let view = &Drawing::staff().views()[0];
        let s = view.spacing;
        // Low notes at both ends, high ones between them
        let steps = [-4, 5, -4, 5, -4, 5, -4];
        let notes: [(f32, i32); 7] = std::array::from_fn(|k| (400.0 + 2.0 * s * k as f32, steps[k]));
        let chords = bare_chords(view, &notes);
        let y = view.step_y(4);
        let arc = |shift: f32| bow_between((395.0 + shift, y), (405.0 + 12.0 * s + shift, y), -2.4 * s);
        let found = connect(view, 0, &chords, arc(0.0), false, false).unwrap();
        assert!(found.from == End::Chord(0) && found.to == End::Chord(6) && found.above);
        // Its ends are far from both notes, or it runs through a note.
        assert!(connect(view, 0, &chords[1..6], arc(0.0), false, false).is_none());
        let high = bare_chords(view, &[(400.0, -4), (400.0 + 6.0 * s, 9), (400.0 + 12.0 * s, -4)]);
        assert!(over_all(&high, &arc(0.0), [false; 2], true, s).is_none());
        // The tie of a low note whose head was not found, below other notes
        let tie = bow_between((405.0, view.step_y(-6)), (395.0 + 12.0 * s, view.step_y(-6)), 1.2 * s);
        let upper = [
            (400.0, 5),
            (400.0 + 4.0 * s, 4),
            (400.0 + 8.0 * s, 5),
            (400.0 + 12.0 * s, -4),
        ];
        assert!(over_all(&bare_chords(view, &upper), &tie, [false; 2], false, s).is_none());
    }

    #[test]
    fn curve_that_writing_cuts_in_two() {
        let s = 20.0;
        let whole = bow_between((100.0, 50.0), (400.0, 50.0), 30.0);
        let part = |from: f32, to: f32| {
            let points = whole
                .points
                .iter()
                .filter(|p| (from..to).contains(&p.0))
                .copied()
                .collect();
            Stroke { points }
        };
        let mut all = vec![part(0.0, 200.0), part(210.0, 500.0)];
        join_at_belly(&mut all, s);
        assert_eq!(all.len(), 1);
        assert!(all[0].first().0 < 101.0 && all[0].last().0 > 399.0);
        // Two slurs that meet at a note
        let (first, second) = ((100.0, 50.0), (245.0, 50.0));
        let mut two = vec![
            bow_between(first, (240.0, 50.0), 20.0),
            bow_between(second, (400.0, 50.0), 20.0),
        ];
        join_at_belly(&mut two, s);
        assert_eq!(two.len(), 2);
    }

    #[test]
    fn end_of_a_curve_on_a_staff_line() {
        let view = &Drawing::staff().views()[0];
        let s = view.spacing;
        let reach = |y: f32| {
            let points = (0..=60).map(|k| (400.0 + 2.0 * k as f32, y)).collect();
            hidden_ends(view, &Stroke { points }, 1.0).last().unwrap().0 - 520.0
        };
        let line = view.geometry.line_y(4);
        assert!(reach(line) > 3.0 * s && reach(line - 0.5 * s) < 0.1);
    }

    /// What is left of the curves that `found` gives for two lines with these notes, place on the page and step.
    fn joined(lines: [&[(f32, i32)]; 2], found: &dyn Fn(&CleanStaff) -> Vec<Found>) -> Vec<(CurveKind, usize, usize)> {
        let out = drawn(lines, None, found);
        out.iter().map(|c| (c.kind, c.from, c.to)).collect()
    }

    /// `mark`: the end of a tie, before and below a place
    fn drawn(
        lines: [&[(f32, i32)]; 2],
        mark: Option<(f32, i32)>,
        found: &dyn Fn(&CleanStaff) -> Vec<Found>,
    ) -> Vec<Curve> {
        use crate::corrections::Joint;
        let line = |notes: &&[(f32, i32)]| {
            let mut page = Drawing::staff();
            if let Some((x, step)) = mark {
                let y = page.y(step) + 0.6 * SPACING;
                page.line((x - 2.0 * SPACING, y), (x - 1.1 * SPACING, y), 3.0);
            }
            for &(x, step) in *notes {
                page.head(x, step, 1.0);
                // The stem of the lower one of two notes that stand side by side points down.
                let lower = notes.iter().any(|o| (o.0 - x).abs() < SPACING && o.1 > step);
                page.stem(x, step, 1.0, page.y(if lower { step - 7 } else { step + 7 }));
            }
            page.views()
        };
        let views: Vec<CleanStaff> = lines.iter().flat_map(line).collect();
        // Each staff is a system, and both are at the same place, which does not matter here.
        let of_staff = |staff: usize| {
            let known = &mut Known::default();
            let mut heads = detect_heads(&views[staff..=staff], known);
            detect_durations(&views[staff..=staff], known, &mut heads);
            heads.into_iter().map(move |h| NoteHead { staff, ..h })
        };
        let heads: Vec<NoteHead> = (0..2).flat_map(of_staff).collect();
        let chords: Vec<Vec<Chord>> = (0..2).map(|k| chords(&views[k], k, &heads, &[], WHOLE)).collect();
        let page = Lines {
            systems: &System::from_joints(&[Joint::Separate]),
            lines: &[vec![Some(0)], vec![Some(1)]],
            barlines: &[],
        };
        finish(&views, &page, &heads, &chords, (found(&views[0]), Vec::new()), false).0
    }

    #[test]
    fn curves_over_a_line_break_that_are_only_partly_clear() {
        let curve = |view: &CleanStaff, staff: usize, (from, to): (End, End), (x0, x1): (f32, f32)| {
            let y = view.step_y(1) + 0.8 * view.spacing;
            Found {
                staff,
                arc: bow_between((x0, y), (x1, y), 0.5 * view.spacing),
                from,
                to,
                cost: 0.1,
                above: false,
                dashed: false,
            }
        };
        let place = |view: &CleanStaff, x: f32| view.geometry.from_page(x, view.staff.center_y(x)).0;
        let notes = |step: i32| [(300.0, step), (1200.0, 1)];
        // The second part of a slur begins `before` the first note, by so many staff spacings.
        let slur = |before: f32| {
            joined([&notes(1); 2], &|view| {
                let (s, first, last) = (view.spacing, place(view, 300.0), place(view, 1200.0));
                vec![
                    curve(view, 0, (End::Chord(1), End::Open), (last, last + 3.0 * s)),
                    curve(view, 1, (End::Chord(0), End::Chord(1)), (first - before * s, last)),
                ]
            })
        };
        assert_eq!(slur(2.0), [(CurveKind::Slur, 1, 3)]);
        assert_ne!(slur(0.0), [(CurveKind::Slur, 1, 3)]);
        // Only the second half of a tie was found.
        let tie = |step: i32, length: f32| {
            joined([&notes(1), &notes(step)], &|view| {
                let (s, first) = (view.spacing, place(view, 300.0));
                vec![curve(view, 1, (End::Open, End::Chord(0)), (first - length * s, first))]
            })
        };
        assert_eq!(tie(1, 2.0), [(CurveKind::Tie, 1, 2)]);
        assert!(tie(3, 2.0).is_empty() && tie(1, 6.0).is_empty());
    }

    #[test]
    fn slur_that_comes_down_at_the_end_of_a_line() {
        let first = [(1000.0, 1), (1100.0, 1), (1200.0, 1)];
        // `rise`: how much higher it ends than it begins, in staff spacings, `goes_on`: with a second part
        let slur = |rise: f32, goes_on: bool| {
            joined([&first, &[(300.0, 1), (1200.0, 1)]], &|view| {
                let s = view.spacing;
                let place = |x: f32| view.geometry.from_page(x, view.staff.center_y(x)).0;
                let y = view.step_y(1) - s;
                let half = |staff: usize, (from, to): (End, End), (x0, x1): (f32, f32), rise: f32| Found {
                    staff,
                    arc: bow_between((x0, y), (x1, y - rise * s), -1.2 * s),
                    from,
                    to,
                    cost: 0.3,
                    above: true,
                    dashed: false,
                };
                let begin = (place(1000.0), place(1200.0) + s);
                let mut all = vec![half(0, (End::Chord(0), End::Open), begin, rise)];
                if goes_on {
                    let rest = (place(300.0) - 2.0 * s, place(1200.0));
                    all.push(half(1, (End::Open, End::Chord(1)), rest, 0.0));
                }
                all
            })
        };
        assert_eq!(slur(0.0, false), [(CurveKind::Slur, 0, 2)]);
        assert_eq!(slur(0.0, true), [(CurveKind::Slur, 0, 4)]);
        assert_ne!(slur(1.0, false), [(CurveKind::Slur, 0, 2)]);
    }

    #[test]
    fn very_long_tie_with_its_top_on_a_line() {
        // `length` of the arc, in staff spacings
        let longest = |length: f32| {
            let mut page = Drawing::staff();
            let (x, y) = (400.0, page.y(4) + 0.9 * SPACING);
            let point = |k: i32| {
                let t = k as f32 / 40.0;
                (x + t * length * SPACING, y - 0.9 * SPACING * 4.0 * t * (1.0 - t))
            };
            for k in 0..40 {
                page.line(point(k), point(k + 1), 3.0);
            }
            let (views, _, mut taken) = chords_of(&page);
            taken.old = false;
            let long = |a: &Stroke| (a.last().0 - a.first().0) / views[0].spacing / length;
            arcs(&views[0], &taken).iter().map(long).fold(0.0, f32::max)
        };
        assert!(longest(30.0) > 0.9, "{}", longest(30.0));
    }

    #[test]
    fn tie_to_another_voice_of_the_next_line() {
        // Places of the first notes of the next line
        let to = |xs: [f32; 2]| {
            let next = [(xs[0], -2), (xs[1], 1), (1200.0, 1)];
            let found = joined([&[(300.0, 1), (1200.0, 1)], &next], &|view| {
                let (y, s) = (view.step_y(1) + 0.8 * view.spacing, view.spacing);
                let x = view.geometry.from_page(1200.0, view.staff.center_y(1200.0)).0;
                vec![Found {
                    staff: 0,
                    arc: bow_between((x, y), (x + 5.0 * s, y), 0.6 * s),
                    from: End::Chord(1),
                    to: End::Open,
                    cost: 0.1,
                    above: false,
                    dashed: false,
                }]
            });
            found.first().map(|f| (f.0, f.2))
        };
        assert_eq!(to([300.0, 308.0]), Some((CurveKind::Tie, 3)));
        // One after the other
        assert_eq!(to([300.0, 400.0]), Some((CurveKind::Slur, 2)));
    }

    #[test]
    fn end_of_a_tie_that_begins_beside_another_voice() {
        // `other`: the note beside the tied one at the end of the line; is the end in the next line drawn?
        let read = |other: i32, mark: bool| {
            let last = [(300.0, 1), (1200.0, 1), (1208.0, other)];
            let mark = mark.then_some((300.0, 1));
            let found = drawn([&last, &[(300.0, 1), (1200.0, 1)]], mark, &|view| {
                let (y, s) = (view.step_y(1) + 0.8 * view.spacing, view.spacing);
                let x = view.geometry.from_page(1200.0, view.staff.center_y(1200.0)).0;
                vec![Found {
                    staff: 0,
                    arc: bow_between((x, y), (x + 5.0 * s, y), 0.6 * s),
                    from: End::Chord(1),
                    to: End::Open,
                    cost: 0.1,
                    above: false,
                    dashed: false,
                }]
            });
            assert_eq!((found.len(), found[0].kind), (1, CurveKind::Tie));
            found[0].parts.iter().filter(|p| p.len() > 1).count()
        };
        assert_eq!((read(5, true), read(5, false)), (2, 1));
    }

    #[test]
    fn slur_kept_away_by_a_stem() {
        // Is an arc from the first to the last of three notes found? `end`: step where the stems end
        let found = |end: i32| {
            let mut page = Drawing::staff();
            for x in [300.0, 400.0, 500.0] {
                page.head(x, -4, 1.0);
                page.stem(x, -4, 1.0, page.y(end));
            }
            let (views, chords, _) = chords_of(&page);
            let (view, s) = (&views[0], views[0].spacing);
            let arc = bow_between((chords[0].x, view.step_y(2)), (chords[2].x, view.step_y(2)), -1.2 * s);
            over_all(&chords, &arc, [false; 2], true, s) == Some((End::Chord(0), End::Chord(2)))
        };
        assert!(found(3));
        // The arc is too far from the notes.
        assert!(!found(-11));
    }

    #[test]
    fn arcs_of_quarters_are_no_beams() {
        // `value`: with flags or without, `height` of the arc in staff spacings
        let clear = |quarter: bool, height: f32| {
            let mut page = Drawing::staff();
            let end = page.y(3);
            let stems = [300.0, 400.0].map(|x| {
                page.head(x, -4, 1.0);
                page.stem(x, -4, 1.0, end)
            });
            if !quarter {
                page.line((stems[0], end), (stems[1], end), 9.0);
            }
            let (views, chords, _) = chords_of(&page);
            let (view, s) = (&views[0], views[0].spacing);
            let y = view.step_y(3);
            let found = Found {
                staff: 0,
                arc: bow_between((chords[0].x, y), (chords[1].x, y), -height * s),
                from: End::Chord(0),
                to: End::Chord(1),
                cost: 0.1,
                above: true,
                dashed: false,
            };
            arch_of_quarters(&found, &chords, s)
        };
        assert!(clear(true, 0.6));
        assert!(!clear(true, 0.3) && !clear(false, 0.6));
    }

    #[test]
    fn slur_that_begins_right_before_a_note() {
        // Notes that the slur connects if it begins so far behind the first one, in staff spacings
        let from = |behind: f32| {
            let mut page = Drawing::staff();
            for (x, step) in [(400.0, 4), (440.0, 5), (480.0, 3)] {
                page.head(x, step, 1.0);
                page.stem(x, step, 1.0, page.y(step + 7));
            }
            let (views, chords, _) = chords_of(&page);
            let (view, s) = (&views[0], views[0].spacing);
            let (a, b) = (chords[0].x + behind * s, chords[2].x - 0.3 * s);
            let y = |step: i32, down: f32| view.step_y(step) + down * s;
            let arc = bow_between((a, y(5, 0.8)), (b, y(3, 0.8)), 0.4 * s);
            connect(view, 0, &chords, arc, false, true).map(|f| (f.from, f.to))
        };
        assert_eq!(from(1.5), Some((End::Chord(1), End::Chord(2))));
        assert_eq!(from(0.6), Some((End::Chord(0), End::Chord(2))));
    }

    #[test]
    fn end_of_a_beam_that_touches_a_tie() {
        let view = &Drawing::staff().views()[0];
        let s = view.spacing;
        let found = |points: Vec<(f32, f32)>, from: usize| Found {
            staff: 0,
            arc: Stroke { points },
            from: End::Chord(from),
            to: End::Chord(2),
            cost: 0.5,
            above: true,
            dashed: false,
        };
        let tie = found((342..=380).map(|x| (x as f32, 150.0)).collect(), 1);
        // From the first note of the beam on, some spacings above it
        let along = |up: f32| found((300..=380).map(|x| (x as f32, 150.0 - up * s)).collect(), 0);
        let tip = |x: f32| view.geometry.to_page(x, 150.0);
        let beams = [Beam {
            tips: [tip(300.0), tip(340.0)],
            up: true,
        }];
        assert!(is_beam_before_tie(&along(0.0), &tie, view, &beams));
        assert!(!is_beam_before_tie(&along(0.8), &tie, view, &beams));
        assert!(!is_beam_before_tie(&tie, &tie, view, &beams));
    }

    #[test]
    fn slur_above_belongs_to_the_upper_voice() {
        // The first notes of two voices beside each other, with the slur right above the second one
        let from = |stem: StemDirection, apart: f32, behind: f32| {
            let mut page = Drawing::staff();
            for x in [400.0, 440.0, 500.0] {
                page.head(x, 0, 1.0);
                page.stem(x, 0, 1.0, page.y(7));
            }
            let (views, mut chords, _) = chords_of(&page);
            let (view, s) = (&views[0], views[0].spacing);
            chords[0].x = chords[1].x - apart * s;
            chords[1].stem = Some(stem);
            let (a, b) = (chords[1].x + behind * s, chords[2].x - 0.3 * s);
            let y = view.step_y(0) - 1.6 * s;
            let arc = bow_between((a, y), (b, y), -0.5 * s);
            connect(view, 0, &chords, arc, false, true).map(|f| f.from)
        };
        assert_eq!(from(StemDirection::Down, 1.3, 0.0), Some(End::Chord(0)));
        assert_eq!(from(StemDirection::Up, 1.3, 0.0), Some(End::Chord(1)));
        // Not if they are the two parts of one chord
        assert_eq!(from(StemDirection::Down, 0.5, 0.8), Some(End::Chord(1)));
    }

    #[test]
    fn slur_of_a_grace_note_begins_behind_the_note_before() {
        let from = |start: f32, grace: bool| {
            let mut page = Drawing::staff();
            for x in [400.0, 440.0, 474.0] {
                page.head(x, 0, 1.0);
                page.stem(x, 0, 1.0, page.y(-7));
            }
            let (views, mut chords, _) = chords_of(&page);
            let (view, s) = (&views[0], views[0].spacing);
            // It stands higher, with its stem up.
            chords[1].grace = grace;
            chords[1].stem = Some(StemDirection::Up);
            chords[1].top -= s;
            chords[1].bottom -= s;
            let (a, b) = (chords[0].x + start * s, chords[2].x);
            let y = view.step_y(0) + 0.7 * s;
            let arc = bow_between((a, y), (b, y), 0.3 * s);
            connect(view, 0, &chords, arc, true, true).map(|f| (f.from, f.to))
        };
        assert_eq!(from(1.0, true), Some((End::Chord(1), End::Chord(2))));
        assert_eq!(from(0.3, true), Some((End::Chord(0), End::Chord(2))));
        assert_eq!(from(1.0, false), Some((End::Chord(0), End::Chord(2))));
    }

    #[test]
    fn tie_of_the_upper_of_two_voices_beside_each_other() {
        // `step`: of the note that the tie leads to
        let read = |step: i32| {
            let mut page = Drawing::staff();
            page.head(400.0, 1, 1.0);
            page.stem(400.0, 1, 1.0, page.y(8));
            page.head(400.0 + 1.2 * SPACING, 0, 1.0);
            page.stem(400.0 + 1.2 * SPACING, 0, 1.0, page.y(-7));
            page.head(600.0, step, 1.0);
            page.stem(600.0, step, 1.0, page.y(step + 7));
            let (views, mut known) = (page.views(), Known::default());
            let mut heads = detect_heads(&views, &known);
            detect_durations(&views, &mut known, &mut heads);
            let chords = chords(&views[0], 0, &heads, &[], WHOLE);
            let s = views[0].spacing;
            let y = views[0].step_y(3);
            let last = chords.len() - 1;
            let found = Found {
                staff: 0,
                arc: bow_between((chords[1].x, y), (chords[last].x, y), -0.6 * s),
                from: End::Chord(1),
                to: End::Chord(last),
                cost: 0.5,
                above: true,
                dashed: false,
            };
            assert_eq!((chords.len(), chords[1].stem), (3, Some(StemDirection::Down)));
            from_note_beside(found, &chords, &heads, s).from
        };
        assert_eq!(read(1), End::Chord(0));
        assert_eq!(read(2), End::Chord(1));
    }

    #[test]
    fn stub_of_a_tie_before_its_note() {
        // `draw`: length and distance of the mark from the note, `more`: is there something else?
        let read_at = |(length, before, below): (f32, f32, f32), more: bool, above: bool| {
            let mut page = Drawing::staff();
            page.hollow_head(500.0, -1);
            let (x, y) = (500.0 - before * SPACING, page.y(-1) + below * SPACING);
            page.line((x - length * SPACING, y), (x, y), 4.0);
            if more {
                page.line((500.0 - 2.5 * SPACING, y), (500.0 - 1.95 * SPACING, y), 4.0);
            }
            let views = page.views();
            let view = &views[0];
            let head = view.geometry.from_page(500.0, page.y(-1));
            stub(view, head, above).map(|a| (a.last().0 - a.first().0) / view.spacing)
        };
        let read = |(length, before), more, above| read_at((length, before, 0.6), more, above);
        let found = read((0.8, 1.0), false, false).unwrap();
        assert!((found - 0.8).abs() < 0.35, "{found}");
        assert!(read((0.8, 1.0), false, true).is_none());
        assert!(read((0.2, 1.0), false, false).is_none() && read((3.0, 1.0), false, false).is_none());
        assert!(read((0.8, 1.0), true, false).is_none());
        // Farther away, and nearly as high as the note
        assert!(read((1.1, 1.3), false, false).is_some_and(|l| (l - 1.1).abs() < 0.35));
        assert!(read_at((0.8, 1.0, 0.08), false, false).is_some());
    }

    #[test]
    fn circle_goes_on_upright_with_nothing_beside_it() {
        // How far the circle is drawn, and how far another line beside it, as angles from the top
        let read = |whole: f32, beside: f32| {
            let mut page = Drawing::staff();
            let (middle, r) = ((500.0, page.y(6)), 3.0 * SPACING);
            let at = |a: f32, r: f32| (middle.0 + r * a.sin(), middle.1 - r * a.cos());
            for (r, end) in [(r, whole), (r + 0.35 * SPACING, beside)] {
                for side in [-1.0, 1.0] {
                    let angles = (0..100).map(|k| side * k as f32 / 40.0);
                    let seen = angles.filter(|a: &f32| a.abs() < end && (r == 3.0 * SPACING || a.abs() > 0.9));
                    seen.for_each(|a| page.line(at(a, r), at(a + side / 40.0, r), 3.0));
                }
            }
            let views = page.views();
            let view = &views[0];
            let points = (0..=60).map(|k| at((k as f32 / 30.0 - 1.0) * 0.9, r));
            let points = points.map(|p| view.geometry.from_page(p.0, p.1)).collect();
            is_part_of_a_circle(view, &[], &Stroke { points })
        };
        assert!(read(1.75, 0.0) && !read(1.4, 0.0));
        assert!(read(2.5, 1.3) && !read(2.5, 1.45));
    }

    #[test]
    fn curves_on_the_edges_of_lines_only_add_something() {
        // Curve between two notes, over this width, with this height
        let curve = |(from, to): (usize, usize), (a, b): (f32, f32), high: f32| Curve {
            staff: 0,
            kind: CurveKind::Slur,
            above: true,
            from,
            to,
            parts: vec![bow_between((a, 100.0), (b, 100.0), -high).points],
            score: 0.5,
            manual: false,
            dashed: false,
        };
        let read_at = |new: Curve, notes: [(f32, f32); 2]| {
            let mut all = vec![curve((1, 2), (100.0, 160.0), 12.0)];
            let drawn = new.parts.clone();
            add_or_complete(&mut all, new, drawn, notes, 20.0);
            let ends = |c: &Curve| {
                (
                    c.from,
                    c.to,
                    c.parts[0][0].0.round(),
                    c.parts[0].last().unwrap().0.round(),
                )
            };
            all.iter().map(ends).collect::<Vec<_>>()
        };
        let read = |new: Curve| read_at(new, [(80.0, 120.0), (360.0, 120.0)]);
        let old = (1, 2, 100.0, 160.0);
        // The same one, complete or shorter
        let longer = |off: f32| {
            let mut c = curve((1, 2), (90.0, 170.0), 21.3);
            c.parts[0].iter_mut().for_each(|p| p.1 += 9.3 + off);
            c
        };
        assert_eq!(read(longer(0.0)), [(1, 2, 90.0, 170.0)]);
        // Farther down than the last note
        assert_eq!(read_at(longer(0.0), [(80.0, 120.0), (180.0, 105.0)]), [old]);
        // That of another note of the chords, and one that goes on along something else
        assert_eq!(read(longer(8.0)), [old]);
        let mut bent = longer(0.0);
        let from = bent.parts[0][0];
        bent.parts[0].splice(0..0, (0..20).map(|k| (from.0 - 20.0 + k as f32, from.1)));
        assert_eq!(read(bent.clone()), [old]);
        // Without that end, it is drawn all the same.
        let mut all = vec![curve((1, 2), (100.0, 160.0), 12.0)];
        add_or_complete(&mut all, bent, longer(0.0).parts, [(80.0, 120.0), (360.0, 120.0)], 20.0);
        assert_eq!(all[0].parts[0][0].0.round(), 90.0);
        assert_eq!(read(curve((1, 2), (110.0, 150.0), 8.0)), [old]);
        // It leads to a farther note, and to a closer one.
        assert_eq!(read(curve((1, 3), (100.0, 190.0), 14.0)), [(1, 3, 100.0, 190.0)]);
        assert_eq!(read(curve((1, 3), (100.0, 150.0), 11.0)), [old]);
        // The other note is in the next line.
        assert_eq!(
            read_at(curve((1, 3), (100.0, 190.0), 14.0), [(90.0, 120.0), (40.0, 400.0)]),
            [old]
        );
        // Where nothing was: a bow or a line
        assert_eq!(read(curve((5, 6), (300.0, 350.0), 10.0)), [old, (5, 6, 300.0, 350.0)]);
        assert_eq!(read(curve((5, 6), (300.0, 350.0), 4.0)), [old]);
        // Whatever its points move to later, those that were found decide.
        let moved = |found: f32, drawn: f32| {
            let [found, drawn] = [found, drawn].map(|high| curve((5, 6), (300.0, 350.0), high));
            let mut all = Vec::new();
            add_or_complete(&mut all, found, drawn.parts, [(80.0, 120.0), (360.0, 120.0)], 20.0);
            all.len()
        };
        assert_eq!([moved(4.0, 10.0), moved(10.0, 4.0)], [0, 1]);
        // A flat tie needs another one beside it.
        let flat = |tied: bool| {
            let tie = |ends, y: f32| {
                let mut c = curve(ends, (300.0, 330.0), 4.0);
                c.parts[0].iter_mut().for_each(|p| p.1 += y);
                Curve {
                    kind: CurveKind::Tie,
                    ..c
                }
            };
            let mut all: Vec<Curve> = tied.then(|| tie((5, 7), 40.0)).into_iter().collect();
            let known = all.len();
            let tie = tie((6, 8), 0.0);
            let drawn = tie.parts.clone();
            add_or_complete(&mut all, tie, drawn, [(290.0, 120.0), (340.0, 120.0)], 20.0);
            all.len() > known
        };
        assert!(flat(true) && !flat(false));
    }

    #[test]
    fn curve_from_a_parenthesis_gets_its_own_left_part() {
        let view = &Drawing::staff().views()[0];
        let s = view.spacing;
        let chords = bare_chords(view, &[(400.0, 0), (400.0 + 6.0 * s, 0)]);
        let y = view.step_y(3);
        let whole = bow_between((400.0, y), (400.0 + 6.0 * s, y), -0.9 * s);
        let part = |from: f32, to: f32| -> Vec<(f32, f32)> {
            let inside = |p: &&(f32, f32)| (from..to).contains(&((p.0 - 400.0) / s));
            whole.points.iter().filter(inside).copied().collect()
        };
        // The top of a parenthesis below the slur, and the right end of that
        let sign = (0..6).map(|k| (400.0 + 2.2 * s + k as f32, y + 0.1 * s - 0.6 * k as f32));
        let wrong = Stroke {
            points: sign.chain(part(4.6, 6.1)).collect(),
        };
        let joined = |a: Stroke| connect(view, 0, &chords, a, false, false);
        let read = |lost: &[Stroke]| {
            let f = joined(wrong.clone()).unwrap();
            completed(f, lost, &joined, s).arc
        };
        let left = Stroke { points: part(0.0, 2.3) };
        let found = read(std::slice::from_ref(&left));
        assert_eq!((found.first(), found.last()), (whole.first(), whole.last()));
        assert!(found.points.iter().all(|p| whole.points.contains(p)));
        // Alone, or beside something else
        let low = left.points.iter().map(|p| (p.0, p.1 + 1.5 * s)).collect();
        assert_eq!(read(&[]).points, wrong.points);
        assert_eq!(read(&[Stroke { points: low }]).points, wrong.points);
        // If it leaves its note then
        let away = |a: Stroke| {
            let found = joined(a)?;
            Some(Found {
                from: End::Open,
                ..found
            })
        };
        let kept = completed(joined(wrong.clone()).unwrap(), std::slice::from_ref(&left), &away, s);
        assert_eq!(kept.arc.points, wrong.points);
    }

    #[test]
    fn tie_goes_on_behind_a_gap_in_the_print() {
        // A tie close below a line. Its end lies on that, or crosses it if `steep`; `gap`: where the print is broken
        let read = |gap: f32, steep: bool, printed: bool| {
            let mut page = Drawing::staff();
            let (y, h) = (page.y(2) + 6.0, SPACING);
            let up = |x: f32| match (x >= 8.0, steep) {
                (false, _) => 0.0,
                (true, false) => 3.0 + 3.5 * (x - 8.0),
                (true, true) => 12.0 * (x - 8.0),
            };
            let at = |x: f32| (400.0 + x * h, y - up(x));
            page.line(at(0.0), (400.0 + (8.0 - gap) * h, y), 3.0);
            if printed {
                page.line(at(8.0), at(10.0), 3.0);
            }
            let views = page.views();
            let view = &views[0];
            let place = |k: i32| {
                let p = at(k as f32 / 20.0);
                view.geometry.from_page(p.0, p.1)
            };
            let points = (0..=200).map(place).collect();
            let drawn = on_ink(view, &Stroke { points });
            (view.geometry.to_page(drawn.last().0, drawn.last().1).0 - 400.0) / h
        };
        assert!(read(0.3, false, true) > 9.8);
        // Too far away, or nothing there
        assert!(read(1.0, false, true) < 7.5 && read(0.3, true, false) < 8.5);
    }

    #[test]
    fn beam_on_the_line_in_a_small_picture_is_no_slur() {
        // Number of slurs on the line between two notes whose stems point up there
        let read = |small: bool, beam: bool| {
            let mut page = Drawing::staff();
            let top = page.y(4);
            for x in [300.0, 380.0] {
                page.head(x, 0, 1.0);
                page.stem(x, 0, 1.0, page.y(-7));
            }
            page.line((310.0, top - 8.0), (360.0, top - 9.0), 3.0);
            page.line((360.0, top - 9.0), (375.0, top + 9.0), 3.0);
            let (views, mut chords, taken) = chords_of(&page);
            (chords[0].beam, chords[0].stem) = (beam, Some(StemDirection::Up));
            let views = if small { page.small_views() } else { views };
            slurs_on_line(&views[0], &taken, 0, &chords).len()
        };
        assert_eq!([read(true, true), read(true, false), read(false, true)], [0, 1, 1]);
    }

    #[test]
    fn bracket_above_the_staff_in_a_small_picture_is_no_slur() {
        let mut page = Drawing::staff();
        let top = page.y(4);
        for x in [300.0, 380.0] {
            page.head(x, -4, 1.0);
            page.stem(x, -4, 1.0, page.y(0));
        }
        page.line((305.0, top - 8.0), (375.0, top - 8.0), 3.0);
        page.line((375.0, top - 8.0), (375.0, top + 9.0), 3.0);
        let views = page.small_views();
        let system = System {
            staves: 0..1,
            parts: vec![Range { start: 0, end: 1 }],
        };
        let clef = Clef {
            staff: 0,
            kind: ClefKind::G,
            step: -2,
            octave: 0,
            x: 0.0,
            y: 0.0,
            half_width: 1.0,
            score: 1.0,
            old: false,
            end: 0.0,
            rows: [0.0; 2],
        };
        let known = Known {
            clefs: vec![clef],
            ..Known::default()
        };
        let mut heads = detect_heads(&views, &known);
        assert_eq!(heads.len(), 2);
        let mut read = |bracket: u32| {
            heads.iter_mut().for_each(|h| h.bracket = bracket);
            let (systems, known) = (std::slice::from_ref(&system), &known);
            detect_curves(&views, systems, &heads, known, &[], &Rhythm::default())
                .0
                .len()
        };
        assert_eq!([read(0), read(1)], [1, 0]);
    }

    #[test]
    fn slur_in_the_views_of_two_staves() {
        let arc = |low: f32| bow_between((100.0, 80.0 + low), (240.0, 80.0 + low), -12.0).points;
        let wide = crossing_slur(0, 0, 4, vec![arc(0.0)]);
        let other = |staff: usize, low: f32| crossing_slur(staff, 0, 5, vec![arc(low)[2..].to_vec()]);
        assert!(is_same_print(&wide, &other(1, 1.0), SPACING));
        // Both of them join the same notes.
        let same = Curve { to: 4, ..other(1, 1.0) };
        assert!(!is_same_print(&wide, &same, SPACING));
        // Another one below it, and one of the same staff
        assert!(!is_same_print(&wide, &other(1, 10.0), SPACING) && !is_same_print(&wide, &other(0, 1.0), SPACING));
    }

    #[test]
    fn tie_with_unlike_ends_is_followed() {
        let mut page = Drawing::staff();
        let y = page.y(-12);
        let real = [
            (410.0, y - 10.0),
            (425.0, y - 21.0),
            (440.0, y - 24.0),
            (455.0, y - 16.0),
            (464.0, y - 4.0),
        ];
        real.windows(2).for_each(|w| page.line(w[0], w[1], 3.0));
        let views = page.views();
        let view = &views[0];
        let place = |x: f32, y: f32| view.geometry.from_page(x, y);
        let heads = [place(390.0, y), place(480.0, y)];
        let read = |from: f32, to: f32, high: f32| {
            let guess = bow_between(place(from, y - 4.0), place(to, y - 4.0), high);
            followed(view, &guess.points, heads)
        };
        let found = read(424.0, 460.0, -14.0).unwrap();
        let found: Vec<(f32, f32)> = found.points.iter().map(|p| view.geometry.to_page(p.0, p.1)).collect();
        assert!(found.iter().all(|p| (p.1 - height_at(&real, p.0)).abs() < 2.5));
        assert!(found[0].0 < 413.0 && found[found.len() - 1].0 > 461.0);
        // Nothing there, or already on it
        assert!(read(424.0, 460.0, 40.0).is_none());
        let known: Vec<(f32, f32)> = (409..466)
            .map(|x| place(x as f32, height_at(&real, x as f32)))
            .collect();
        assert!(followed(view, &known, heads).is_none());
        // Only its end is beside the ink.
        let mut known = known;
        let n = known.len();
        known[n - 4..].iter_mut().for_each(|p| p.1 += 7.0);
        assert!(followed(view, &known, heads).is_none());
    }

    #[test]
    fn tie_is_not_followed_into_an_accent() {
        // Is a tie moved onto its ink, with a line that goes up from its first end?
        let read = |line: bool| {
            let mut page = Drawing::staff();
            let y = page.y(-12);
            let real = [
                (410.0, y),
                (425.0, y - 11.0),
                (440.0, y - 14.0),
                (455.0, y - 6.0),
                (464.0, y + 6.0),
            ];
            real.windows(2).for_each(|w| page.line(w[0], w[1], 3.0));
            if line {
                page.line((410.0, y), (396.0, y - 9.0), 3.0);
            }
            let views = page.views();
            let place = |x: f32, y: f32| views[0].geometry.from_page(x, y);
            let guess = bow_between(place(424.0, y + 6.0), place(460.0, y + 6.0), -14.0);
            followed(
                &views[0],
                &guess.points,
                [place(385.0, y + 30.0), place(485.0, y + 30.0)],
            )
            .is_some()
        };
        assert_eq!([read(false), read(true)], [true, false]);
    }

    #[test]
    fn end_of_a_curve_on_paper_is_cut() {
        // Where a curve ends whose print ends at 500, with a faint end if `gray` tells one
        let read = |gray: Option<u8>| {
            let mut page = Drawing::staff();
            let y = page.y(-12);
            page.line((400.0, y), (500.0, y), 3.0);
            if let Some(gray) = gray {
                page.pale(gray, |p| p.line((500.0, y), (520.0, y), 3.0));
            }
            let views = page.views();
            let view = &views[0];
            let place = |x: i32| view.geometry.from_page(x as f32 + 0.5, y);
            let mut points: Vec<(f32, f32)> = (402..520).map(place).collect();
            trimmed(view, &mut points);
            let ends = [points[0], points[points.len() - 1]];
            ends.map(|p| view.geometry.to_page(p.0, p.1).0)
        };
        let [first, last] = read(None);
        assert!((first - 402.0).abs() < 1.5 && (last - 500.0).abs() < 3.0);
        assert!(read(Some(170))[1] > 518.0);
    }

    #[test]
    fn end_of_a_curve_behind_a_line_is_cut() {
        // Where a curve ends that begins below the lowest line; `gray`: its part above that, which is longer if it is `long`
        let read = |gray: u8, long: bool| {
            let mut page = Drawing::staff();
            let y = page.y(-4);
            let (a, b) = (
                (400.0, y + 20.0),
                if long { (560.0, y - 12.0) } else { (450.0, y - 12.0) },
            );
            let at = |y: f32| (a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0), y);
            page.line(a, at(y), 3.0);
            page.pale(gray, |p| p.line(at(y), b, 3.0));
            let views = page.views();
            let view = &views[0];
            let place = |x: i32| {
                let x = x as f32 + 0.5;
                view.geometry.from_page(x, a.1 + (x - a.0) / (b.0 - a.0) * (b.1 - a.1))
            };
            let mut points: Vec<(f32, f32)> = (402..b.0 as i32).map(place).collect();
            trimmed(view, &mut points);
            let end = points[points.len() - 1];
            view.geometry.to_page(end.0, end.1).0 - at(y).0
        };
        let paper = 180;
        assert!(read(paper, false) < 6.0);
        assert!(read(120, false) > 16.0 && read(paper, true) > 50.0);
    }

    #[test]
    fn curve_lies_in_the_middle_of_its_ink_on_a_line() {
        let mut page = Drawing::staff();
        let y = page.y(4);
        let real = bow_between((400.0, y + 8.0), (500.0, y + 8.0), -11.0).points;
        real.windows(2).for_each(|w| page.line(w[0], w[1], 7.0));
        let views = page.views();
        let view = &views[0];
        // As far below the middle as the visible part
        let off = |low: f32| {
            let mut points: Vec<(f32, f32)> = (402..498)
                .map(|x| view.geometry.from_page(x as f32, height_at(&real, x as f32) + low))
                .collect();
            centered(view, &mut points);
            let distance = |p: &(f32, f32)| {
                let q = view.geometry.to_page(p.0, p.1);
                (q.1 - height_at(&real, q.0)).abs()
            };
            points.iter().map(distance).sum::<f32>() / points.len() as f32
        };
        assert!(off(0.0) < 0.8 && off(2.5) < 1.0, "{} {}", off(0.0), off(2.5));
    }

    fn path(page: &mut Drawing, places: &[(f32, f32)], wide: f32) {
        places.windows(2).for_each(|w| page.line(w[0], w[1], wide));
    }

    /// The ends of a curve that was found from the first to the second place, after following its ink
    fn ends_of(page: &Drawing, found: &[(f32, f32)], heads: &[(f32, i32)]) -> Option<[(f32, f32); 2]> {
        let views = page.views();
        let view = &views[0];
        let columns = found[0].0 as i32..=found[found.len() - 1].0 as i32;
        let place = |x: i32| {
            view.geometry
                .from_page(x as f32 + 0.5, height_at(found, x as f32 + 0.5))
        };
        let part: Vec<(f32, f32)> = columns.map(place).collect();
        let head = |h: &(f32, i32)| (view.geometry.from_page(h.0, page.y(h.1)), 1.0);
        let heads: Vec<(f32, f32, f32)> = heads.iter().map(head).map(|(p, size)| (p.0, p.1, size)).collect();
        let whole = grown(view, &part, &heads, &[])?;
        Some([whole[0], whole[whole.len() - 1]].map(|p| view.geometry.to_page(p.0, p.1)))
    }

    /// A curve with bent ends that is 150 pixels wide, with its flat part above this height
    fn bent(y: f32) -> [(f32, f32); 6] {
        [
            (400.0, y + 9.0),
            (416.0, y - 5.0),
            (430.0, y - 8.0),
            (520.0, y - 8.0),
            (534.0, y - 5.0),
            (550.0, y + 9.0),
        ]
    }

    #[test]
    fn curve_along_a_staff_line_is_followed_to_its_end() {
        // For several spacings, both are one thick line, which is rough above.
        let mut page = Drawing::staff();
        let line = page.y(-2);
        for x in [800.0, 830.0, 860.0] {
            page.line((x, line - 1.0), (x + 3.0, line - 1.0), 3.0);
        }
        let real = [
            (400.0, line - 9.0),
            (416.0, line + 4.0),
            (880.0, line + 4.0),
            (900.0, line - 9.0),
        ];
        path(&mut page, &real, 6.0);
        let found = [real[0], real[1], (780.0, line + 4.0)];
        let [_, end] = ends_of(&page, &found, &[]).unwrap();
        assert!((end.0 - 900.0).abs() < 6.0 && end.1 < line, "{end:?}");
        // The line alone
        let mut page = Drawing::staff();
        path(&mut page, &found, 6.0);
        let end = ends_of(&page, &found, &[]).map_or(780.0, |e| e[1].0);
        assert!((end - 780.0).abs() < 6.0, "{end}");
    }

    #[test]
    fn faint_tips_behind_a_line_belong_to_the_curve() {
        // The belly of a tie below the lowest line, and what is above it: gray, how far it goes up and out, how wide it is and how
        // far beside the belly. `low`: how far the belly is from the line
        let tips = |gray: Option<u8>,
                    (up, slope): (f32, f32),
                    low: f32,
                    (wide, aside): (f32, f32),
                    (signs, heads): (&[[f32; 4]], &[(f32, f32)])| {
            let mut page = Drawing::staff();
            let line = page.y(-4);
            let belly = [
                (402.0, line + low),
                (414.0, line + low + 14.0),
                (466.0, line + low + 14.0),
                (478.0, line + low),
            ];
            path(&mut page, &belly, 3.0);
            if let Some(gray) = gray {
                page.pale(gray, |p| {
                    let (l, r) = (402.0 - aside, 478.0 + aside);
                    p.line((l, line), (l - slope, line - up), wide);
                    p.line((r, line), (r + slope, line - up), wide);
                });
            }
            let views = page.views();
            let mut points: Vec<(f32, f32)> = belly.map(|p| views[0].geometry.from_page(p.0, p.1)).to_vec();
            let head = |p: &(f32, f32)| {
                let (x, y) = views[0].geometry.from_page(p.0, line + p.1);
                (x, y, 1.0)
            };
            let heads: Vec<(f32, f32, f32)> = heads.iter().map(head).collect();
            let any = tips_behind_lines(&views[0], &heads, signs, &mut points);
            let ends = [points[0], points[points.len() - 1]].map(|p| views[0].geometry.to_page(p.0, p.1));
            (any, ends[0].0, ends[1].0, ends[0].1 - line, ends[1].1 - line)
        };
        let (any, left, right, a, b) = tips(Some(195), (9.0, 10.0), 3.0, (3.0, 0.0), (&[], &[]));
        assert!(
            any && (left - 393.0).abs() < 4.0 && (right - 487.0).abs() < 4.0,
            "{left} {right}"
        );
        assert!(a < -4.0 && b < -4.0, "{a} {b}");
        // Paper, and stems
        assert!(!tips(None, (9.0, 10.0), 3.0, (3.0, 0.0), (&[], &[])).0);
        assert!(!tips(Some(0), (18.0, 1.5), 3.0, (3.0, 4.0), (&[], &[])).0);
        assert!(!tips(Some(0), (23.0, 0.0), 3.0, (7.0, 4.0), (&[], &[])).0);
        // Stems with their heads
        let heads = [(386.0, -22.0), (494.0, -22.0)];
        assert!(!tips(Some(0), (60.0, 1.5), 3.0, (3.0, 4.0), (&[], &heads)).0);
        // Paper before the line
        assert!(!tips(Some(195), (9.0, 10.0), 8.0, (3.0, 0.0), (&[], &[])).0);
        // Something that is flatter than the curve, and a sign
        assert!(!tips(Some(195), (9.0, 20.0), 3.0, (3.0, 0.0), (&[], &[])).0);
        assert!(
            !tips(
                Some(195),
                (9.0, 10.0),
                3.0,
                (3.0, 0.0),
                (&[[0.0, 0.0, 2000.0, 1000.0]], &[])
            )
            .0
        );
    }

    #[test]
    fn short_tie_is_followed_from_its_belly() {
        // Columns of the ends if only the middle was found; `wide`: half of its whole width
        let ends = |wide: f32| {
            let mut page = Drawing::staff();
            let y = page.y(-8);
            let real: Vec<(f32, f32)> = (-8..=8)
                .map(|i| i as f32 / 8.0)
                .map(|t| (500.0 + t * wide, y - 5.0 * t * t))
                .collect();
            path(&mut page, &real, 3.0);
            let found: Vec<(f32, f32)> = (-9..=9)
                .map(|d| (500.0 + d as f32, height_at(&real, 500.0 + d as f32)))
                .collect();
            ends_of(&page, &found, &[]).map_or([491.0, 509.0], |e| e.map(|p| p.0))
        };
        let [a, b] = ends(17.0);
        assert!((a - 483.0).abs() < 3.0 && (b - 517.0).abs() < 3.0, "{a} {b}");
        // So much more can be another curve.
        let [a, b] = ends(32.0);
        assert!((a - 491.0).abs() < 3.0 && (b - 509.0).abs() < 3.0, "{a} {b}");
    }

    #[test]
    fn bent_end_of_a_curve_is_followed() {
        // The upper line hides the bends.
        let mut page = Drawing::staff();
        let real = bent(page.y(4));
        path(&mut page, &real, 3.0);
        let near = |found: &[(f32, f32)], page: &Drawing, heads: &[(f32, i32)]| {
            let [a, b] = ends_of(page, found, heads).unwrap();
            let off = |p: (f32, f32), q: (f32, f32)| (p.0 - q.0).abs().max((p.1 - q.1).abs());
            off(a, real[0]) < 3.0 && off(b, real[5]) < 3.0
        };
        assert!(near(&real[1..5], &page, &[]));
        // Up to a head, and not into it
        let heads = [(390.0, 2), (560.0, 2)];
        heads.iter().for_each(|h| page.head(h.0, h.1, 1.0));
        assert!(near(&real[1..5], &page, &heads));
        let mut into = real;
        (into[0], into[5]) = ((385.0, real[0].1 + 8.0), (565.0, real[0].1 + 8.0));
        assert!(near(&into, &page, &heads));
    }

    #[test]
    fn curve_is_followed_behind_a_barline_but_not_along_a_stem() {
        let y = Drawing::staff().y(3);
        // How far down the end of a curve is followed that goes down to this height behind a barline
        let behind = |high: f32| {
            let mut page = Drawing::staff();
            let real = [(400.0, y + 6.0), (420.0, y), (536.0, y), (560.0, y + high)];
            path(&mut page, &real, 3.0);
            page.line((544.0, page.y(4)), (544.0, page.y(-4)), 5.0);
            let end = ends_of(&page, &[real[0], real[1], (538.0, y + high / 12.0)], &[]);
            end.map_or(0.0, |e| e[1].1 - y)
        };
        assert!(behind(8.0) > 6.0 && behind(60.0) > 50.0);
        let real = [(400.0, y + 6.0), (420.0, y)];
        // How far down an end is followed at a stroke of this length
        let down = |long: f32, heads: &[(f32, i32)]| {
            let mut page = Drawing::staff();
            path(&mut page, &[real[0], real[1], (536.0, y), (540.0, y + 3.0)], 3.0);
            page.line((541.0, y + 2.0), (541.0, y + 2.0 + long), 3.0);
            let end = ends_of(&page, &[real[0], real[1], (530.0, y)], heads);
            end.map_or(0.0, |e| e[1].1 - y)
        };
        assert!(down(14.0, &[]) > 10.0);
        assert!(down(14.0, &[(529.0, -3)]) < 3.0);
        assert!(down(40.0, &[]) < 3.0);
    }

    #[test]
    fn curve_ends_before_the_stem_of_its_note() {
        // Last place of a curve that was followed from 400 to there, if its ink ends here
        let end = |ink: f32, there: f32, stem: bool| {
            let mut page = Drawing::staff();
            let y = page.y(3);
            let steep = |x: f32| (x, y + 0.8 * (x - 520.0));
            let real = [(400.0, y + 6.0), (420.0, y), (520.0, y), steep(ink)];
            path(&mut page, &real, 3.0);
            if stem {
                page.line((541.0, page.y(8)), (541.0, page.y(-3)), 3.0);
            }
            let found = [real[0], real[1], real[2], steep(there)];
            ends_of(&page, &found, &[]).map_or(there, |e| e[1].0)
        };
        let before = end(536.0, 556.0, true);
        assert!((530.0..540.0).contains(&before), "{before}");
        // One that really leads across it, and one that ends at a line
        assert!(end(555.0, 556.0, true) > 550.0);
        assert!(end(526.0, 534.0, false) > 532.0);
    }

    #[test]
    fn end_of_a_curve_along_another_line_is_taken_back() {
        let y = Drawing::staff().y(-7);
        let real = bent(y);
        let mut found = real.to_vec();
        found.splice(5.., [(540.0, y), (570.0, y)]);
        let mut page = Drawing::staff();
        path(&mut page, &real, 3.0);
        page.line((545.0, y), (575.0, y), 3.0);
        let [_, end] = ends_of(&page, &found, &[]).unwrap();
        assert!(end.0 < 553.0 && end.1 > y + 6.0);
        // Without its own ink below that line
        let mut page = Drawing::staff();
        path(&mut page, &found, 3.0);
        let end = ends_of(&page, &found, &[]);
        assert!(end.is_none_or(|e| e[1].0 > 565.0));
    }

    #[test]
    fn curve_ends_before_a_ledger_line() {
        // Last place of a curve that was followed along the line beside a head at this step, and the height of the line
        let end = |step: i32, down: f32, heads: &[(f32, i32)]| {
            let mut page = Drawing::staff();
            let y = page.y(step);
            let real = [
                (400.0, y + 9.0),
                (416.0, y - 5.0),
                (430.0, y - 9.0),
                (520.0, y - 9.0),
                (532.0, y - 6.0),
                (532.0 + down, y - 6.0 + down),
            ];
            path(&mut page, &real, 3.0);
            page.line((546.0, y), (580.0, y), 2.0);
            let mut found = real[..5].to_vec();
            found.extend([(538.0, y), (560.0, y)]);
            let end = ends_of(&page, &found, heads).map_or(found[6], |e| e[1]);
            (end.0, end.1 - y)
        };
        let head = [(575.0, 8)];
        let (x, y) = end(8, 10.0, &head);
        assert!(x < 545.0 && y > 1.0, "{x} {y}");
        // The end of the curve is hidden by that line.
        assert!(end(8, 5.0, &head).0 < 545.0);
        // Another line
        assert!(end(8, 5.0, &[]).0 > 555.0);
        assert!(end(8, 5.0, &[(575.0, 5)]).0 > 555.0);
        // Within the staff
        assert!(end(1, 5.0, &[(575.0, 1)]).0 > 555.0);
    }

    #[test]
    fn curve_begins_behind_the_dot_of_its_note() {
        let mut page = Drawing::staff();
        let step = -8;
        let y = page.y(step);
        page.head(380.0, step, 1.0);
        page.stem(380.0, step, 1.0, page.y(-1));
        page.line((407.0, y), (409.0, y), 7.0);
        let real = [
            (422.0, y + 4.0),
            (440.0, y + 12.0),
            (480.0, y + 16.0),
            (520.0, y + 12.0),
            (545.0, y),
        ];
        path(&mut page, &real, 3.0);
        let views = page.views();
        let view = &views[0];
        let mut heads = detect_heads(&views, &Known::default());
        assert_eq!(heads.len(), 1);
        let mut found = real.to_vec();
        found[0] = (404.0, y);
        let part = in_view(view, &found);
        // First place of the curve if the note has so many dots
        let mut first = |dots: u32| {
            heads[0].dots = dots;
            let near = heads_near(view, 0, &heads, [part[0].0, part[4].0]);
            let dots = dots_near(view, 0, &heads, [part[0], part[4]]);
            let whole = grown(view, &part, &near, &dots).unwrap_or(part.clone());
            view.geometry.to_page(whole[0].0, whole[0].1).0
        };
        let (with, without) = (first(1), first(0));
        assert!((412.0..424.0).contains(&with) && without < 412.0, "{with} {without}");
    }

    #[test]
    fn curves_set_by_hand_keep_their_drawing() {
        let mut page = Drawing::staff();
        for x in [380.0, 575.0] {
            page.head(x, -5, 1.0);
            page.stem(x, -5, 1.0, page.y(2));
        }
        let heads = detect_heads(&page.views(), &Known::default());
        assert_eq!(heads.len(), 2);
        let by_hand = super::drawn(&page.views(), &heads[0], &heads[1], false);
        // Only its middle is on ink.
        let (l, r) = (
            by_hand[0][0].0 as i32 + 24,
            by_hand[0][by_hand[0].len() - 1].0 as i32 - 24,
        );
        let place = |x: i32| (x as f32, height_at(&by_hand[0], x as f32));
        path(&mut page, &(l..r).map(place).collect::<Vec<_>>(), 3.0);
        let real = bent(page.y(-14));
        path(&mut page, &real, 3.0);
        let views = page.views();
        let changes = |parts: &[Vec<(f32, f32)>], manual: bool| {
            let mut curves = vec![Curve {
                staff: 0,
                kind: CurveKind::Tie,
                above: false,
                from: 0,
                to: 1,
                parts: parts.to_vec(),
                score: 1.0,
                manual,
                dashed: false,
            }];
            complete(&views, &[], &heads, &[], &mut curves, &mut []);
            curves[0].parts != parts
        };
        assert!(!changes(&by_hand, true));
        assert!(changes(&by_hand, false));
        // A printed one of which only the kind was changed
        let printed: Vec<(f32, f32)> = (405..545).map(|x| (x as f32, height_at(&real, x as f32))).collect();
        assert!(changes(&[printed], true));
    }

    #[test]
    fn curve_ends_where_the_next_one_begins() {
        let mut page = Drawing::staff();
        for x in [200.0, 400.0, 500.0] {
            page.head(x, -1, 1.0);
            page.stem(x, -1, 1.0, page.y(6));
        }
        let views = page.views();
        let heads = detect_heads(&views, &Known::default());
        let bow = |a: f32, b: f32| move |x: f32| 60.0 - 100.0 * (x - a) * (b - x) / (b - a).powi(2);
        let (left, right) = (bow(200.0, 405.0), bow(395.0, 500.0));
        let points = |from: i32, to: i32, y: &dyn Fn(f32) -> f32| -> Vec<(f32, f32)> {
            (from..=to).step_by(4).map(|x| (x as f32, y(x as f32))).collect()
        };
        let curve = |from: usize, part: Vec<(f32, f32)>| Curve {
            staff: 0,
            kind: CurveKind::Slur,
            above: true,
            from,
            to: from + 1,
            parts: vec![part],
            score: 1.0,
            manual: false,
            dashed: false,
        };
        let (one, two) = (points(200, 400, &left), points(396, 500, &right));
        let cut = |one: &[(f32, f32)], two: &[(f32, f32)]| {
            let mut all = [curve(0, one.to_vec()), curve(1, two.to_vec())];
            cut_at_common_note(&views, &heads, &mut all);
            all.map(|c| (c.parts[0][0].0, c.parts[0][c.parts[0].len() - 1].0))
        };
        // The first one goes on along the second one, and the second one begins on the first one.
        let far = [points(200, 400, &left), points(404, 480, &right)].concat();
        let early = [points(320, 400, &left), points(404, 500, &right)].concat();
        let (a, b) = (cut(&far, &two), cut(&one, &early));
        assert!((a[0].1 - 400.0).abs() < 8.0 && a[1] == (396.0, 500.0), "{a:?}");
        assert!((b[1].0 - 400.0).abs() < 8.0 && b[0] == (200.0, 400.0), "{b:?}");
        // Both end at their note, or the first one has ink of its own behind it.
        assert_eq!(cut(&one, &two), [(200.0, 400.0), (396.0, 500.0)]);
        let own = [one.clone(), (404..480).step_by(4).map(|x| (x as f32, 62.0)).collect()].concat();
        assert_eq!(cut(&own, &two)[0].1, 476.0);
    }

    #[test]
    fn halves_of_one_curve_are_joined() {
        let mut page = Drawing::staff();
        for x in [200.0, 400.0, 600.0] {
            page.head(x, -1, 1.0);
            page.stem(x, -1, 1.0, page.y(6));
        }
        let views = page.views();
        let heads = detect_heads(&views, &Known::default());
        assert_eq!(heads.len(), 3);
        // A bow between two places
        let bow = |a: f32, b: f32| move |x: f32| 60.0 - 160.0 * (x - a) * (b - x) / (b - a).powi(2);
        let points = |from: i32, to: i32, y: &dyn Fn(f32) -> f32| -> Vec<(f32, f32)> {
            (from..=to).step_by(4).map(|x| (x as f32, y(x as f32))).collect()
        };
        let curve = |ends: (usize, usize), part: Vec<(f32, f32)>| Curve {
            staff: 0,
            kind: CurveKind::Slur,
            above: true,
            from: ends.0,
            to: ends.1,
            parts: vec![part],
            score: 1.0,
            manual: false,
            dashed: false,
        };
        let joined = |a: Curve, b: Curve| {
            let mut all = vec![b, a];
            join_halves(&views, &heads, &mut all);
            all
        };
        let one = bow(200.0, 600.0);
        let (first, second) = (
            curve((0, 1), points(200, 440, &one)),
            curve((1, 2), points(380, 600, &one)),
        );
        let whole = joined(first.clone(), second.clone());
        assert_eq!(whole, [curve((0, 2), points(200, 600, &one))]);
        // Hardly any way together, on different sides, or drawn by hand
        let short = curve((1, 2), points(420, 600, &one));
        assert_eq!(joined(first.clone(), short).len(), 2);
        let below = Curve {
            above: false,
            ..second.clone()
        };
        assert_eq!(joined(first.clone(), below).len(), 2);
        let by_hand = Curve { manual: true, ..second };
        assert_eq!(joined(first, by_hand).len(), 2);
        // Two bows, and the first one was followed into the second one
        let (left, right) = (bow(200.0, 400.0), bow(390.0, 600.0));
        let mut far = points(200, 392, &left);
        far.extend(points(404, 480, &right));
        let two = joined(curve((0, 1), far), curve((1, 2), points(392, 600, &right)));
        assert_eq!(two.len(), 2);
        // Two bows that cross where they meet
        let (first, second) = (bow(200.0, 440.0), bow(380.0, 600.0));
        let two = joined(
            curve((0, 1), points(200, 440, &first)),
            curve((1, 2), points(380, 600, &second)),
        );
        assert_eq!(two.len(), 2);
    }

    #[test]
    fn curve_that_grows_at_one_end_keeps_its_middle() {
        let points: Vec<(f32, f32)> = (0..=1000).map(|x| (x as f32, 0.0)).collect();
        for middle in [450.0, 500.0, 520.0] {
            let some = some(&points, middle, 20.0);
            assert_eq!(some[some.len() / 2].0, middle);
            assert_eq!((some[0].0, some[some.len() - 1].0), (0.0, 1000.0));
            assert!(some.windows(2).all(|w| w[0].0 < w[1].0));
            // Closer together at the ends
            let step = |i: usize| some[i + 1].0 - some[i].0;
            let k = some.len() / 2;
            assert!(2.0 * step(0) <= step(k - 1) && 2.0 * step(some.len() - 2) <= step(k));
        }
    }

    #[test]
    fn curve_does_not_grow_much() {
        // Is the curve of this width followed along a stroke at its end that has such a gap and leads to a note or not?
        let grows = |wide: f32, gap: f32, note: bool| {
            let mut page = Drawing::staff();
            let y = page.y(-9);
            let real = [
                (400.0, y + 6.0),
                (406.0, y),
                (400.0 + wide, y),
                (430.0 + wide, y + 30.0),
            ];
            path(&mut page, &real[..3], 3.0);
            path(&mut page, &[real[2], (410.0 + wide, y + 10.0)], 3.0);
            path(&mut page, &[(410.0 + wide + gap, y + 10.0 + gap), real[3]], 3.0);
            let head = [(440.0 + wide, -14)];
            let end = ends_of(&page, &real[..3], if note { &head } else { &[] });
            end.is_some_and(|e| e[1].0 > real[3].0 - 5.0)
        };
        assert!(grows(100.0, 0.0, false) && !grows(40.0, 0.0, false));
        assert!(grows(40.0, 0.0, true) && !grows(40.0, 5.0, true));
        // An end that is steep already
        let mut page = Drawing::staff();
        let y = page.y(-9);
        let real = [(400.0, y), (430.0, y - 26.0), (470.0, y - 40.0), (520.0, y - 40.0)];
        path(&mut page, &real, 3.0);
        page.line((400.0, y), (392.0, y + 24.0), 3.0);
        let end = ends_of(&page, &[(403.0, y - 3.0), real[1], real[2], real[3]], &[]);
        assert!(end.is_none_or(|e| e[0].1 < y + 14.0));
    }

    #[test]
    fn curve_does_not_grow_into_other_ink() {
        type Stroke = ((f32, f32), (f32, f32), f32);
        // How far a curve grows whose end lies there, with these strokes beside that end
        let grows = |step: i32, strokes: &[Stroke], head: Option<(f32, i32)>| {
            let mut page = Drawing::staff();
            let y = page.y(step);
            let real = [
                (400.0, y + 8.0),
                (416.0, y - 6.0),
                (430.0, y - 9.0),
                (504.0, y - 9.0),
                (520.0, y),
            ];
            path(&mut page, &real, 3.0);
            for (a, b, wide) in strokes {
                page.line((520.0 + a.0, y + a.1), (520.0 + b.0, y + b.1), *wide);
            }
            let end = ends_of(&page, &real, head.as_slice());
            end.map_or(0.0, |e| e[1].0 - 520.0)
        };
        // More of the curve itself, and a beam
        assert!(grows(-9, &[((0.0, 0.0), (16.0, 14.0), 3.0)], None) > 13.0);
        assert!(grows(-9, &[((-90.0, 8.0), (40.0, 8.0), 9.0)], None) < 3.0);
        // The end of the curve and a spot, both behind some paper
        assert!(grows(-9, &[((6.0, 6.0), (18.0, 18.0), 3.0)], None) > 15.0);
        assert!(grows(-9, &[((5.0, 5.0), (7.0, 7.0), 2.0)], None) < 3.0);
        assert!(grows(-9, &[((7.0, 7.0), (19.0, 19.0), 3.0)], None) < 3.0);
        // The end of the curve, a dot and a flag behind a staff line
        assert!(grows(4, &[((9.0, 5.0), (19.0, 13.0), 3.0)], None) > 16.0);
        assert!(grows(4, &[((14.0, 7.0), (15.0, 7.0), 6.0)], None) < 3.0);
        let flag = [((14.0, 0.0), (14.0, 60.0), 3.0), ((14.0, 6.0), (30.0, 24.0), 4.0)];
        assert!(grows(4, &flag, None) < 3.0);
        // A line of another staff
        let line = [((0.0, 0.0), (8.0, 6.0), 3.0), ((-200.0, 6.0), (100.0, 6.0), 3.0)];
        assert!(grows(-9, &line, None) < 10.0);
        // The rough edge of a line beside a curve that ends there
        let mut page = Drawing::staff();
        let y = page.y(4);
        let real = [(400.0, y), (416.0, y + 8.0), (504.0, y + 8.0), (520.0, y)];
        path(&mut page, &real, 3.0);
        page.line((394.0, y + 2.0), (408.0, y + 2.0), 1.0);
        page.line((512.0, y + 2.0), (526.0, y + 2.0), 1.0);
        let found = [(402.0, y + 1.0), real[1], real[2], (518.0, y + 1.0)];
        assert_eq!(ends_of(&page, &found, &[]), None);
        // Up to the edge of a head, and away from another one
        let stroke = [((0.0, 0.0), (16.0, 14.0), 3.0)];
        assert!(grows(-9, &stroke, Some((508.0, -10))) < 3.0);
        assert!(grows(-9, &stroke, Some((506.0, -10))) > 13.0);
    }

    #[test]
    fn faint_end_belongs_to_a_curve() {
        let mut page = Drawing::staff();
        let y = page.y(-9);
        let real = [(400.0, y), (430.0, y - 9.0), (504.0, y - 9.0), (520.0, y)];
        path(&mut page, &real[..3], 3.0);
        page.pale(200, |page| page.line(real[2], real[3], 3.0));
        assert_eq!(ends_of(&page, &real, &[]), None);
    }

    #[test]
    fn points_stay_in_their_pixels_on_the_way_from_the_page() {
        let view = &Drawing::staff().views_with(13.0)[0];
        let points: Vec<(f32, f32)> = (50..1000).map(|x| (x as f32, (60 + x % 90) as f32)).collect();
        let page: Vec<(f32, f32)> = points.iter().map(|p| view.geometry.to_page(p.0, p.1)).collect();
        assert_eq!(in_view(view, &page), points);
    }

    #[test]
    fn curve_beside_other_ink_on_a_line_stays_there() {
        let mut page = Drawing::staff();
        let y = page.y(4);
        // It lies on the line in the middle, where something else is right below that.
        let real = [(400.0, y - 12.0), (430.0, y - 3.0), (490.0, y - 3.0), (520.0, y - 12.0)];
        real.windows(2).for_each(|w| page.line(w[0], w[1], 3.0));
        page.line((436.0, y + 3.0), (484.0, y + 3.0), 3.0);
        let views = page.views();
        let view = &views[0];
        // The ends are drawn too low.
        let low = |x: f32| if (425.0..495.0).contains(&x) { 0.0 } else { 1.8 };
        let place = |x: i32| {
            view.geometry
                .from_page(x as f32, height_at(&real, x as f32) + low(x as f32))
        };
        let mut points: Vec<(f32, f32)> = (402..518).map(place).collect();
        centered(view, &mut points);
        let off = |p: &(f32, f32)| {
            let q = view.geometry.to_page(p.0, p.1);
            (q.0, q.1 - height_at(&real, q.0))
        };
        let off: Vec<(f32, f32)> = points.iter().map(off).collect();
        let inside = off.iter().filter(|p| (440.0..480.0).contains(&p.0));
        assert!(inside.map(|p| p.1.abs()).fold(0.0, f32::max) < 0.5);
        let left = off.iter().filter(|p| p.0 < 424.0);
        assert!(left.map(|p| p.1.abs()).fold(0.0, f32::max) < 0.5);
    }

    #[test]
    fn curve_does_not_leave_its_ink_at_a_corner() {
        // Is a curve above it moved into this corner?
        let moved = |steep: f32| {
            let mut page = Drawing::staff();
            let y = page.y(-10);
            let real = [(400.0, y), (420.0, y + 20.0 * steep), (440.0, y)];
            real.windows(2).for_each(|w| page.line(w[0], w[1], 2.0));
            let views = page.views();
            let view = &views[0];
            let place = |x: i32| view.geometry.from_page(x as f32, height_at(&real, x as f32) - 1.6);
            let points: Vec<(f32, f32)> = (402..438).map(place).collect();
            let mut new = points.clone();
            centered(view, &mut new);
            new != points
        };
        assert!(moved(1.0) && !moved(2.0));
    }

    #[test]
    fn tie_that_a_line_hides_is_not_followed() {
        // Is the ink of a tie of this height found that begins on the line?
        let found = |high: f32| {
            let mut page = Drawing::staff();
            let y = page.y(4);
            let real = bow_between((410.0, y), (460.0, y), -high).points;
            real.windows(2).for_each(|p| page.line(p[0], p[1], 3.0));
            let views = page.views();
            let view = &views[0];
            let place = |x: f32, y: f32| view.geometry.from_page(x, y);
            let guess = bow_between(place(410.0, y - 6.0), place(460.0, y - 6.0), -8.0);
            followed(view, &guess.points, [place(392.0, y + 30.0), place(478.0, y + 30.0)]).is_some()
        };
        assert!(found(6.0) && !found(2.0));
    }

    #[test]
    fn slur_on_the_line_ends_before_an_uneven_line() {
        // The edge of the line is thicker from the end of the slur to the barline.
        let read = |uneven: bool| {
            let mut page = Drawing::staff();
            let top = page.y(4);
            for x in [300.0, 380.0] {
                page.head(x, 0, 1.0);
                page.stem(x, 0, 1.0, page.y(-7));
            }
            page.line((312.0, top + 9.0), (326.0, top - 8.0), 3.0);
            page.line((326.0, top - 8.0), (364.0, top - 9.0), 3.0);
            page.line((364.0, top - 9.0), (378.0, top + 9.0), 3.0);
            page.line((397.0, top), (397.0, page.y(-4)), 3.0);
            if uneven {
                page.line((380.0, top + 3.0), (396.0, top + 3.0), 4.0);
            }
            let (views, chords, taken) = chords_of(&page);
            let found = slurs_on_line(&views[0], &taken, 0, &chords);
            found.first().map(|f| {
                assert!(f.0.from == End::Chord(0) && f.0.to == End::Chord(1) && f.1);
                views[0].geometry.to_page(f.0.arc.last().0, top).0
            })
        };
        for uneven in [false, true] {
            assert!(read(uneven).is_some_and(|x| (x - 378.0).abs() < 4.0), "{uneven}");
        }
    }

    #[test]
    fn slur_on_the_line_above_a_beam() {
        // The beam lies right below the top line. What is on the line begins low or as high as it is in the middle.
        let read = |falls: bool| {
            let mut page = Drawing::staff();
            let top = page.y(4);
            page.line((306.0, top + 17.0), (428.0, top + 17.0), 8.0);
            if falls {
                page.line((311.0, top + 1.0), (330.0, top - 8.0), 4.0);
                page.line((330.0, top - 8.0), (404.0, top - 8.0), 4.0);
                page.line((404.0, top - 8.0), (423.0, top - 2.0), 4.0);
            } else {
                page.line((309.0, top - 8.0), (425.0, top - 8.0), 4.0);
            }
            // One end goes on to the beam.
            page.line((306.0, top + 10.0), (313.0, top), 4.0);
            let view = &page.views()[0];
            let place = |x: f32| view.geometry.from_page(x, top + 14.0);
            let notes = [300.0, 340.0, 380.0, 420.0].map(|x| (place(x).0, -1));
            let mut chords = bare_chords(view, &notes);
            for c in &mut chords {
                (c.stem, c.tip, c.beam) = (Some(StemDirection::Up), Some((c.x + 7.0, place(0.0).1)), true);
            }
            let mut taken = Taken::new(&page.views(), 0, &[], &Known::default(), &[]);
            // The beam was read together with what is on the line.
            taken.beams = vec![[308.0, 426.0].map(|x| view.geometry.from_page(x, top))];
            let found = slurs_on_line(view, &taken, 0, &chords);
            found.first().map(|f| (f.0.from, f.0.to, f.1))
        };
        assert_eq!(read(true), Some((End::Chord(0), End::Chord(3), false)));
        assert_eq!(read(false), None);
    }

    #[test]
    fn short_slur_on_the_line_between_distant_notes() {
        // Where the slur between two notes begins, if it is moved, and whether an edge of the line is thicker before it
        let read = |x: f32, thicker: bool| {
            let mut page = Drawing::staff();
            let top = page.y(4);
            for (x, step) in [(300.0, 2), (450.0, 0)] {
                page.head(x, step, 1.0);
                page.stem(x, step, 1.0, page.y(step - 7));
            }
            page.line((x, top - 8.0), (x + 55.0, top - 9.0), 3.0);
            page.line((x + 55.0, top - 9.0), (x + 70.0, top + 9.0), 3.0);
            if thicker {
                page.line((x - 25.0, top + 2.0), (x, top + 2.0), 4.0);
            }
            let (views, chords, taken) = chords_of(&page);
            let found = slurs_on_line(&views[0], &taken, 0, &chords);
            found.first().map(|f| {
                assert!(f.0.from == End::Chord(0) && f.0.to == End::Chord(1));
                views[0].geometry.to_page(f.0.arc.first().0, top).0 - x
            })
        };
        assert!(read(338.0, false).is_some_and(|d| d.abs() < 3.0));
        assert!(read(338.0, true).is_some_and(|d| d.abs() < 3.0));
        // Close to one of them
        assert!(read(365.0, false).is_none());
        // Not in the middle
        assert!(read(348.0, false).is_none());
    }

    #[test]
    fn two_parts_of_one_slur() {
        // Height of a slur over 100 pixels, whose parts bend away before they meet; `off`: how much lower the right one is
        let high = |x: f32| 0.012 * (x - 50.0) * (x - 50.0);
        let part = |from: i32, to: i32, bent: std::ops::Range<i32>, off: f32| {
            let y = |x: i32| high(x as f32) + if bent.contains(&x) { 8.0 } else { 0.0 } + off;
            Stroke {
                points: (from..to).map(|x| (x as f32, y(x))).collect(),
            }
        };
        let (left, right) = (part(0, 55, 45..55, 0.0), part(40, 100, 40..47, 0.0));
        for (a, b) in [(&left, &right), (&right, &left)] {
            let whole = united(a, b, 20.0).unwrap();
            assert_eq!((whole.first().0, whole.last().0), (0.0, 99.0));
            assert!(whole.points.iter().all(|p| (p.1 - high(p.0)).abs() < 0.01));
        }
        assert!(united(&left, &part(40, 100, 0..0, 30.0), 20.0).is_none());
        // One within the other
        assert!(united(&left, &part(10, 40, 0..0, 0.0), 20.0).is_none());
    }

    #[test]
    fn slur_of_a_shared_note_belongs_to_the_voice_on_its_side() {
        let mut page = Drawing::staff();
        for x in [400.0, 500.0] {
            page.head(x, 0, 1.0);
            page.stem(x, 0, 1.0, page.y(7));
        }
        let (views, mut known) = (page.views(), Known::default());
        let mut heads = detect_heads(&views, &known);
        detect_durations(&views, &mut known, &mut heads);
        let (chords, s) = (chords(&views[0], 0, &heads, &[], WHOLE), views[0].spacing);
        heads[1].step = -2;
        let stem = |c: &Chord, up: bool| Chord {
            stem: Some(if up { StemDirection::Up } else { StemDirection::Down }),
            grace: false,
            heads: c.heads.clone(),
            ..*c
        };
        let read = |above: bool, last: bool| {
            let mut all: Vec<Chord> = chords.iter().flat_map(|c| [stem(c, true), stem(c, false)]).collect();
            if !last {
                all.truncate(3);
            }
            let y = views[0].step_y(-6);
            let found = Found {
                staff: 0,
                arc: bow_between((all[0].x, y), (all[2].x, y), 0.5 * s),
                from: End::Chord(if above { 1 } else { 0 }),
                to: End::Chord(if above { 3 } else { 2 }),
                cost: 0.1,
                above,
                dashed: false,
            };
            let f = from_note_beside(found, &all, &heads, s);
            (f.from, f.to)
        };
        assert_eq!(read(false, true), (End::Chord(1), End::Chord(3)));
        assert_eq!(read(true, true), (End::Chord(0), End::Chord(2)));
        // The other end is only in the upper voice.
        assert_eq!(read(false, false), (End::Chord(0), End::Chord(2)));
    }

    #[test]
    fn curve_does_not_jump_where_it_meets_a_line() {
        let views = Drawing::staff().views();
        let arc = bow_between((400.0, 100.0), (500.0, 100.0), 14.0);
        let jump = |p: &(f32, f32)| (p.0, p.1 + if p.0 < 430.0 { 2.0 } else { 0.0 });
        let points = filled(
            &views[0],
            &Stroke {
                points: arc.points.iter().map(jump).collect(),
            },
        );
        let steps = points.windows(3).map(|w| (w[2].1 - 2.0 * w[1].1 + w[0].1).abs());
        assert!(steps.fold(0.0, f32::max) < 0.5);
        assert!(points.iter().zip(&arc.points).all(|(p, q)| (p.1 - q.1).abs() < 2.5));
    }

    #[test]
    fn small_piece_behind_a_visible_gap_is_not_drawn() {
        // Pieces of an arc above the staff as shares of its length
        let read = |pieces: &[(f32, f32)]| {
            let mut page = Drawing::staff();
            let y = page.y(-12);
            let ink = bow_between((400.0, y), (500.0, y), 0.8 * SPACING).points;
            let part = |x: f32| pieces.iter().any(|p| (p.0..=p.1).contains(&((x - 400.0) / 100.0)));
            let seen = ink.windows(2).filter(|w| part(w[0].0) && part(w[1].0));
            seen.for_each(|w| page.line(w[0], w[1], 3.0));
            let views = page.views();
            let view = &views[0];
            let arc = ink.iter().filter(|p| part(p.0));
            let points = arc.map(|p| view.geometry.from_page(p.0, p.1)).collect();
            let all = filled(view, &Stroke { points });
            let share = |p: &(f32, f32)| (view.geometry.to_page(p.0, p.1).0 - 400.0) / 100.0;
            (share(&all[0]), share(&all[all.len() - 1]))
        };
        let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 0.03 && (a.1 - b.1).abs() < 0.03;
        assert!(near(read(&[(0.0, 0.07), (0.35, 1.0)]), (0.35, 1.0)));
        assert!(near(read(&[(0.0, 0.65), (0.93, 1.0)]), (0.0, 0.65)));
        // Long pieces and dashed slurs
        assert!(near(read(&[(0.0, 0.3), (0.6, 1.0)]), (0.0, 1.0)));
        assert!(near(read(&[(0.0, 0.07), (0.35, 0.6), (0.85, 1.0)]), (0.0, 1.0)));
    }

    #[test]
    fn hidden_middle_of_an_arc_is_bent_like_its_ends() {
        // `drawn`, `ends`: arch of the ink and of the parts beside the gap, in staff spacings
        let read = |drawn: Option<f32>, ends: f32| {
            let mut page = Drawing::staff();
            let y = page.y(-12);
            if let Some(high) = drawn {
                let arc = bow_between((400.0, y), (500.0, y), high * SPACING).points;
                arc.windows(2).for_each(|w| page.line(w[0], w[1], 3.0));
            }
            let views = page.views();
            let (view, s) = (&views[0], views[0].spacing);
            let [a, b] = [400.0, 500.0].map(|x| view.geometry.from_page(x, y));
            let mut arc = bow_between(a, b, ends * s);
            let length = b.0 - a.0;
            arc.points.retain(|p| (p.0 - a.0).min(b.0 - p.0) < 0.2 * length);
            let middle = (a.0 + b.0) / 2.0;
            let all = filled(view, &arc);
            assert!(all.windows(2).all(|w| w[1].0 - w[0].0 < 0.2 * s));
            let highest = all
                .iter()
                .min_by(|p, q| (p.0 - middle).abs().total_cmp(&(q.0 - middle).abs()))
                .unwrap();
            (highest.1 - a.1) / s
        };
        // Nothing is known about the middle: it goes on like a parabola.
        assert!((read(None, 1.0) - 1.0).abs() < 0.1);
        assert!((read(Some(1.0), 1.0) - 1.0).abs() < 0.1);
        // The slur is flatter there than its ends tell.
        assert!((read(Some(0.8), 1.0) - 0.8).abs() < 0.1);
    }

    #[test]
    fn circle_around_notes_is_no_slur() {
        // `whole`: how much of a circle is drawn, `stem`: does a stem begin at the end?, `tip`: is it that of a note?
        let read = |whole: f32, stem: bool, tip: bool| {
            let mut page = Drawing::staff();
            let (middle, r) = ((500.0, page.y(6)), 3.0 * SPACING);
            let at = |a: f32| (middle.0 + r * a.sin(), middle.1 - r * a.cos());
            let place = |k: i32| at((k as f32 / 50.0 - 1.0) * whole);
            (0..100).for_each(|k| page.line(place(k), place(k + 1), 3.0));
            if stem {
                page.line(at(whole), (at(whole).0, at(whole).1 + 3.5 * SPACING), 3.0);
            }
            let views = page.views();
            let view = &views[0];
            let points = (0..=60).map(|k| at((k as f32 / 30.0 - 1.0) * 0.9));
            let points = points.map(|p| view.geometry.from_page(p.0, p.1)).collect();
            let ends = [at(-0.9), at(0.9)].map(|p| view.geometry.from_page(p.0, p.1));
            let chords = ends.map(|end| Chord {
                heads: vec![0],
                x: end.0,
                top: end.1 + 3.5 * view.spacing,
                bottom: end.1 + 3.5 * view.spacing,
                tip: tip.then_some((end.0 + 4.0, end.1 + 4.0)),
                stem: Some(StemDirection::Up),
                voice: 0,
                time: 96,
                beam: false,
                grace: false,
            });
            is_part_of_a_circle(view, &chords, &Stroke { points })
        };
        assert!(read(2.5, false, false));
        assert!(!read(0.9, false, false) && !read(0.9, true, false) && !read(1.1, false, false));
        assert!(!read(2.5, false, true), "the slur ends at a stem");
    }

    #[test]
    fn rest_of_a_staff_line_is_no_end_of_a_slur_over_a_beam() {
        let mut page = Drawing::staff();
        let places = [400.0, 440.0, 480.0, 520.0];
        let tips = places.map(|x| {
            page.head(x, -5, 1.0);
            (page.stem(x, -5, 1.0, page.y(2)), page.y(2) + 5.0)
        });
        page.line(tips[0], tips[3], 10.0);
        page.head(600.0, 1, 1.0);
        page.stem(600.0, 1, 1.0, page.y(-6));
        let (views, chords, _) = chords_of(&page);
        let (view, s) = (&views[0], views[0].spacing);
        let [l, r] = [0, 3].map(|k| chords[k].tip.unwrap());
        let line = view.geometry.line_y(1);
        // First chord, last chord and beginning of a slur with a level piece `gap` before the beam
        let read = |gap: f32, rise: f32, y: f32| {
            let mut arc = bow_between((l.0 + s, line - 0.8 * s), (r.0 - s, line - 0.8 * s), -0.2 * s);
            let piece = (0..10).map(|k| (l.0 - gap * s - 10.0 + k as f32, y + rise * k as f32));
            arc.points.splice(0..0, piece);
            let mut f = Found {
                staff: 0,
                arc,
                from: End::Chord(0),
                to: End::Chord(4),
                cost: 1.0,
                above: true,
                dashed: false,
            };
            cut_line_ends(view, &chords, &mut f);
            (f.from, f.to, ((l.0 - f.arc.first().0) / s).round())
        };
        assert_eq!(read(1.5, 0.0, line + 2.0), (End::Chord(0), End::Chord(3), 0.0));
        // At the beam, steep, or between the lines
        assert_eq!(read(0.0, 0.0, line + 2.0).1, End::Chord(4));
        assert_eq!(read(1.5, 0.5, line - 2.0).1, End::Chord(4));
        assert_eq!(read(1.5, 0.0, line + 0.5 * s).1, End::Chord(4));
    }

    #[test]
    fn tie_is_drawn_on_its_ink() {
        let mut page = Drawing::staff();
        let y = page.y(-14);
        // Flat, with short ends
        let real = [(400.0, y + 4.0), (406.0, y), (440.0, y), (446.0, y + 4.0)];
        real.windows(2).for_each(|w| page.line(w[0], w[1], 3.0));
        let views = page.views();
        let (view, s) = (&views[0], views[0].spacing);
        let [a, b] = [402.0, 434.0].map(|x| view.geometry.from_page(x, y + 7.0));
        let tried = bow_between(a, b, -7.0 / SPACING * s);
        let far = |arc: &Stroke| {
            let off = |p: &(f32, f32)| {
                let q = view.geometry.to_page(p.0, p.1);
                let k = real.windows(2).find(|w| q.0 <= w[1].0).unwrap_or(&real[2..]);
                (q.1 - k[0].1 - (q.0 - k[0].0) / (k[1].0 - k[0].0) * (k[1].1 - k[0].1)).abs()
            };
            arc.points.iter().map(off).fold(0.0, f32::max)
        };
        let drawn = on_ink(view, &tried);
        assert!(far(&tried) > 4.0 && far(&drawn) < 1.6);
        let [first, last] = [drawn.first(), drawn.last()].map(|p| view.geometry.to_page(p.0, p.1).0);
        assert!(first < 402.0 && last > 443.0);
        // The staff line hides both ends.
        let y = page.y(0);
        let real = bow_between((610.0, y), (670.0, y), -10.0).points;
        real.windows(2).for_each(|w| page.line(w[0], w[1], 3.0));
        let views = page.views();
        let view = &views[0];
        let [c, d] = [610.0, 670.0].map(|x| view.geometry.from_page(x, y));
        let drawn = on_ink(view, &bow_between(c, d, -10.0 / SPACING * s));
        let width = drawn.last().0 - drawn.first().0;
        assert!(width > 0.95 * (d.0 - c.0), "{width}, not {}", d.0 - c.0);
        // Nothing to lie on
        let empty = bow_between((a.0 + 200.0, a.1), (b.0 + 200.0, b.1), -5.0);
        assert_eq!(on_ink(view, &empty).points, empty.points);
    }
}

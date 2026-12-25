//! Arpeggios: vertical wavy lines in front of a chord whose notes are played one after the other.

use crate::articulations::{Articulation, ArticulationKind};
use crate::heads::NoteHead;
use crate::symbols::CleanStaff;
use crate::systems::System;
use std::f32::consts::TAU;

/// Size of the wave in staff spacings.
const WIDTH: std::ops::Range<f32> = 0.3..0.8;
/// Ink coverage from which a pixel belongs to the line.
const DARK: f32 = 0.5;
/// Largest extent of the stroke in a row.
const THICK: f32 = 0.6;
/// How far it can move to the side from one row to the next.
const SLOPE: f32 = 1.2;
const MIN_HEIGHT: f32 = 1.9;
/// Shorter ones have to be narrow and stand right beside a chord, because letters such as `s` and digits one above the
/// other have one or two waves as well.
const CLEAR_HEIGHT: f32 = 2.4;
const SHORT_WIDTH: f32 = 0.56;
/// Ink in a row between two digits
const WHITE: f32 = 0.17;
/// Higher than two digits that fill a staff
const HIGH: f32 = 4.3;
/// The same for short lines, which stand beside two heads or more.
const SHORT_BEYOND: f32 = 0.4;
/// Largest gap: a staff line.
const GAP: f32 = 0.45;
/// Length of a wave.
const PERIOD: (f32, f32) = (0.6, 1.3);
/// Smallest deflection to each side.
const MIN_SWING: f32 = 0.05;
/// Smallest change of the thickness of a line that swells
const MIN_SWELLING: f32 = 0.06;
/// Smallest height of such a line, in staff spacings. A blurred sharp is thicker at its two bars as well.
const MIN_SWELLING_HEIGHT: f32 = 4.0;
/// Width of the white strip around it, and how much ink can be there.
const BESIDE: f32 = 0.25;
const MAX_BESIDE: f32 = 0.1;
/// Share of the deflection that has to be one regular wave.
const MIN_REGULAR: f32 = 0.55;
/// Distance of the chord to the right, from the middle of the line to that of the heads.
const DISTANCE: std::ops::Range<f32> = 0.7..4.0;
/// Stems are closer to the middle of their head than this. A wave does not fit in between.
const BESIDE_HEAD: f32 = 0.9;
/// The line can end so far above or below the outer heads.
const BEYOND: f32 = 1.6;

/// A wavy line in the view of a staff.
struct Wave {
    x: f32,
    half_width: f32,
    top: f32,
    bottom: f32,
    regular: f32,
}

/// One mark for each staff in which there are notes of the chord. Where a line goes on across several staves, their
/// boxes touch each other.
/// Also returns the area of each one in the view of its staff: left, top, right and bottom edge.
pub(crate) fn detect_arpeggios(views: &[CleanStaff], heads: &[NoteHead]) -> Vec<(Articulation, [f32; 4])> {
    let mut out = Vec::new();
    for (i, view) in views.iter().enumerate().filter(|(_, v)| !v.written) {
        let s = view.spacing;
        for wave in waves(view) {
            let clear = wave.bottom - wave.top >= CLEAR_HEIGHT * s;
            let beyond = if clear { BEYOND } else { SHORT_BEYOND } * s;
            let own = heads.iter().enumerate().filter(|(_, h)| h.staff == i);
            let own = own.filter(|(_, h)| {
                DISTANCE.contains(&((h.view.0 - wave.x) / s))
                    && (wave.top - beyond..wave.bottom + beyond).contains(&h.view.1)
            });
            let own: Vec<(usize, &NoteHead)> = own.collect();
            let Some(first) = own.iter().map(|h| h.1.view.0).min_by(f32::total_cmp) else {
                continue;
            };
            // The chord right behind it
            let chord: Vec<_> = own.iter().filter(|h| h.1.view.0 < first + 1.3 * s).collect();
            // Flags and stems hang from a head. Noise can make a stem look wavy.
            let hangs = |h: &NoteHead| h.staff == i && (h.view.0 - wave.x).abs() < BESIDE_HEAD * s;
            let near = |h: &NoteHead| (wave.top - 1.5 * s..wave.bottom + 1.5 * s).contains(&h.view.1);
            let wide = 2.0 * wave.half_width > SHORT_WIDTH * s;
            if heads.iter().any(|h| hangs(h) && near(h)) || !clear && (wide || chord.len() < 2) {
                continue;
            }
            let Some(&&(head, _)) = chord.iter().max_by(|a, b| a.1.view.1.total_cmp(&b.1.view.1)) else {
                continue;
            };
            let (x, top) = view.geometry.to_page(wave.x, wave.top);
            let (_, bottom) = view.geometry.to_page(wave.x, wave.bottom);
            let area = [
                wave.x - wave.half_width,
                wave.top,
                wave.x + wave.half_width,
                wave.bottom,
            ];
            let mark = Articulation {
                staff: i,
                kind: ArticulationKind::Arpeggio,
                x,
                y: (top + bottom) / 2.0,
                half_width: wave.half_width * view.staff.spacing_at(x) / s,
                half_height: (bottom - top) / 2.0,
                above: true,
                head: Some(head),
                to: None,
                strokes: 0,
                rest: None,
                score: wave.regular,
                manual: false,
            };
            out.push((mark, area));
        }
    }
    out
}

/// A thin stroke followed from top to bottom: row, left and right edge.
struct Trace {
    rows: Vec<(f32, f32, f32)>,
}

impl Trace {
    fn last(&self) -> (f32, f32) {
        self.rows.last().map_or((0.0, 0.0), |r| (r.0, (r.1 + r.2) / 2.0))
    }
}

fn waves(view: &CleanStaff) -> Vec<Wave> {
    let (s, cover) = (view.spacing, &view.cover);
    let mut done: Vec<Trace> = Vec::new();
    let mut open: Vec<Trace> = Vec::new();
    let staff = view.step_y(5)..view.step_y(-5);
    for y in 0..cover.height() {
        let row = y as f32;
        let (keep, ended): (Vec<_>, Vec<_>) = open.into_iter().partition(|t| row - t.last().0 <= GAP * s);
        done.extend(ended.into_iter().filter(|t| t.rows.len() as f32 > 0.4 * MIN_HEIGHT * s));
        open = keep;
        // Staff lines hide what is there. Outside of the staff, there are hardly any lines beside a chord.
        if !cover.known(y) && staff.contains(&row) {
            continue;
        }
        let mut taken = vec![false; open.len()];
        let mut x = 0;
        while x < cover.width() {
            if cover.at(x, y) < DARK {
                x += 1;
                continue;
            }
            let from = x;
            while x < cover.width() && cover.at(x, y) >= DARK {
                x += 1;
            }
            let (left, right) = (from as f32, x as f32);
            // Whatever is wider is a rest of a staff line, or another symbol.
            if right - left > THICK * s {
                continue;
            }
            let center = (left + right) / 2.0;
            let off = |t: &Trace| (t.last().1 - center).abs() - SLOPE * (row - t.last().0);
            let near = (0..open.len()).filter(|&i| !taken[i] && off(&open[i]) < 0.05 * s);
            match near.min_by(|&a, &b| off(&open[a]).total_cmp(&off(&open[b]))) {
                Some(i) => {
                    taken[i] = true;
                    open[i].rows.push((row, left, right));
                }
                None => {
                    open.push(Trace {
                        rows: vec![(row, left, right)],
                    });
                    taken.push(true);
                }
            }
        }
    }
    done.extend(open);
    // Several digits one above the other can be as high as a long line, but there is white between them.
    let whole = |w: &Wave| {
        let (left, right) = ((w.x - w.half_width) as i32, (w.x + w.half_width) as i32);
        let rows = (w.top as i32..w.bottom as i32).filter(|&y| cover.known(y as usize));
        // A thin line that swings far has little ink in a row as well, but it is dark. A time signature is not so high.
        let high = w.bottom - w.top > HIGH * s;
        let dark = |y: i32| (left.max(0)..right).any(|x| cover.at(x as usize, y as usize) >= DARK);
        let is_white = |y: &i32| cover.mean_in(left..right, *y..y + 1) < WHITE && !(high && dark(*y));
        let white = rows.filter(is_white).count();
        2.0 * w.half_width <= SHORT_WIDTH * s || white < 2
    };
    let found = done.iter().filter_map(|t| wave(t, s));
    found.filter(|w| whole(w) && is_free(view, w)).collect()
}

/// Is there nothing else beside it? Parts of clefs, sharps and letters swing, too.
fn is_free(view: &CleanStaff, wave: &Wave) -> bool {
    let s = view.spacing;
    let (left, right) = (wave.x - wave.half_width, wave.x + wave.half_width);
    let ink = |x0: f32, x1: f32, y0: f32, y1: f32| {
        let range = |a: f32, b: f32| a.round() as i32..b.round() as i32;
        view.cover.mean_in(range(x0, x1), range(y0, y1))
    };
    let (near, far) = (0.1 * s, BESIDE * s);
    ink(left - far, left - near, wave.top, wave.bottom) < MAX_BESIDE
        && ink(right + near, right + far, wave.top, wave.bottom) < MAX_BESIDE
        // Slurs can touch the ends of long ones.
        && (wave.bottom - wave.top >= CLEAR_HEIGHT * s
            || ink(left, right, wave.top - far, wave.top - near) < MAX_BESIDE
                && ink(left, right, wave.bottom + near, wave.bottom + far) < MAX_BESIDE)
}

/// Is it a line that swings evenly to both sides?
fn wave(trace: &Trace, s: f32) -> Option<Wave> {
    let rows = &trace.rows;
    let (top, bottom) = (rows.first()?.0, rows.last()?.0 + 1.0);
    let left = rows.iter().map(|r| r.1).fold(f32::MAX, f32::min);
    let right = rows.iter().map(|r| r.2).fold(f32::MIN, f32::max);
    if !WIDTH.contains(&((right - left) / s)) || bottom - top < MIN_HEIGHT * s {
        return None;
    }
    // How far it swings, and how much of that is one regular wave
    let swings = |value: fn(&(f32, f32, f32)) -> f32| {
        let points: Vec<(f32, f32)> = rows.iter().map(|r| (r.0, value(r))).collect();
        let points = level(&points);
        let total: f32 = points.iter().map(|p| p.1 * p.1).sum::<f32>();
        let n = points.len() as f32;
        let steps = 24;
        let regular = (0..=steps).map(|k| {
            let period = (PERIOD.0 + (PERIOD.1 - PERIOD.0) * k as f32 / steps as f32) * s;
            let part = |f: fn(f32) -> f32| points.iter().map(|&(y, d)| d * f(TAU * y / period)).sum::<f32>();
            2.0 * (part(f32::sin).powi(2) + part(f32::cos).powi(2)) / (n * total.max(1e-6))
        });
        ((total / n).sqrt() / s, regular.fold(0.0, f32::max))
    };
    let (swing, regular) = swings(|r| (r.1 + r.2) / 2.0);
    // In some fonts, the line is straight and swells and thins instead.
    let (swelling, beads) = swings(|r| r.2 - r.1);
    let is_wave = swing >= MIN_SWING && regular >= MIN_REGULAR;
    let is_string = bottom - top >= MIN_SWELLING_HEIGHT * s && swelling >= MIN_SWELLING && beads >= MIN_REGULAR;
    let regular = if is_wave { regular } else { beads };
    (is_wave || is_string).then_some(Wave {
        x: (left + right) / 2.0,
        half_width: (right - left) / 2.0,
        top,
        bottom,
        regular: regular.min(1.0),
    })
}

/// Number of the arpeggio in front of each head: the same for all heads that belong to one line, others differ from it
/// if they are in the same measure.
pub(crate) fn arpeggio_numbers(marks: &[Articulation], heads: &[NoteHead], systems: &[System]) -> Vec<Option<usize>> {
    let own = marks.iter().filter(|a| a.kind == ArticulationKind::Arpeggio);
    let mut own: Vec<(&Articulation, &NoteHead)> = own.filter_map(|a| Some((a, &heads[a.head?]))).collect();
    own.sort_by(|a, b| a.0.x.total_cmp(&b.0.x).then(a.0.staff.cmp(&b.0.staff)));
    let mut numbers: Vec<usize> = Vec::new();
    for (i, (a, note)) in own.iter().enumerate() {
        let system = |h: &NoteHead| systems.iter().position(|s| s.staves.contains(&h.staff));
        let near = (0..i).filter(|&k| system(own[k].1) == system(note) && own[k].1.measure == note.measure);
        let near: Vec<usize> = near.collect();
        let joined = near.iter().find(|&&k| {
            let o = own[k].0;
            let beside = (o.x - a.x).abs() <= 2.0 * (o.half_width + a.half_width);
            o.staff.abs_diff(a.staff) == 1 && beside && (o.y - a.y).abs() <= o.half_height + a.half_height
        });
        numbers.push(match joined {
            Some(&k) => numbers[k],
            None => near.iter().map(|&k| numbers[k]).max().map_or(1, |n| n + 1),
        });
    }
    let mut out = vec![None; heads.len()];
    for ((a, _), n) in own.iter().zip(numbers) {
        out[a.head.unwrap_or_default()] = Some(n);
    }
    out
}

/// Deflection from a straight line through all points.
fn level(points: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let n = points.len() as f32;
    let mean = |f: fn(&(f32, f32)) -> f32| points.iter().map(f).sum::<f32>() / n;
    let (y, x) = (mean(|p| p.0), mean(|p| p.1));
    let slope = points.iter().map(|p| (p.0 - y) * (p.1 - x)).sum::<f32>()
        / points.iter().map(|p| (p.0 - y).powi(2)).sum::<f32>().max(1e-6);
    points.iter().map(|p| (p.0, p.1 - x - slope * (p.0 - y))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::{Drawing, SPACING};

    #[test]
    fn straight_line_that_swells() {
        let mut page = Drawing::staff();
        let (top, n) = (page.y(6), 7 * SPACING as usize);
        for k in 0..n {
            let y = top + k as f32;
            let phase = (y - top) / (0.9 * SPACING) * TAU;
            let half = 2.5 + 1.8 * phase.sin();
            page.line((400.0 - half, y), (400.0 + half, y), 1.0);
            // Without any change of its thickness, it is something else.
            page.line((800.0, y), (800.0, y), 4.5);
            // As short as a sharp
            if y - top < 2.8 * SPACING {
                page.line((600.0 - half, y), (600.0 + half, y), 1.0);
            }
        }
        let view = &page.views()[0];
        let found = waves(view);
        assert_eq!(found.len(), 1);
        let x = view.geometry.to_page(found[0].x, found[0].top).0;
        assert!((x - 400.0).abs() < 0.3 * SPACING);
    }

    #[test]
    fn thin_line_that_swings_far() {
        let mut page = Drawing::staff();
        let top = page.y(3);
        let wave = |y: f32| {
            let phase = (y - top) / (1.25 * SPACING) * TAU;
            400.0 + 5.2 * phase.sin()
        };
        for k in 0..(4.8 * SPACING) as usize {
            let y = top + k as f32;
            page.line((wave(y), y), (wave(y), y), 2.0);
        }
        // Several digits one above the other are not a line.
        for k in 0..(5.6 * SPACING) as usize {
            let y = top + k as f32;
            if [2.0, 4.0].iter().all(|gap| (k as f32 / SPACING - gap).abs() > 0.2) {
                page.line((wave(y) + 300.0, y), (wave(y) + 300.0, y), 3.0);
            }
        }
        let view = &page.views()[0];
        let found = waves(view);
        assert_eq!(found.len(), 1);
        assert!((view.geometry.to_page(found[0].x, found[0].top).0 - 400.0).abs() < 0.3 * SPACING);
    }
}

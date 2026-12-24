//! Arpeggios: vertical wavy lines in front of a chord whose notes are played one after the other.

use crate::articulations::{Articulation, ArticulationKind};
use crate::components::{Component, all_components};
use crate::heads::NoteHead;
use crate::symbols::CleanStaff;
use crate::systems::System;
use std::f32::consts::TAU;

/// Size of the wave in staff spacings.
const WIDTH: std::ops::Range<f32> = 0.3..0.85;
/// Letters such as `s` have only one or two waves.
const MIN_HEIGHT: f32 = 2.4;
/// Largest vertical gap between two pieces of a line: a staff line.
const GAP: f32 = 0.4;
/// Length of a wave.
const PERIOD: (f32, f32) = (0.6, 1.3);
/// Smallest deflection to each side.
const MIN_SWING: f32 = 0.05;
/// Share of the deflection that has to be one regular wave.
const MIN_REGULAR: f32 = 0.55;
/// Distance of the chord to the right, from the middle of the line to that of the heads.
const DISTANCE: std::ops::Range<f32> = 0.7..4.0;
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
pub(crate) fn detect_arpeggios(views: &[CleanStaff], heads: &[NoteHead]) -> Vec<Articulation> {
    let mut out: Vec<Articulation> = Vec::new();
    for (i, view) in views.iter().enumerate().filter(|(_, v)| !v.written) {
        let s = view.spacing;
        for wave in waves(view) {
            let own = heads.iter().enumerate().filter(|(_, h)| h.staff == i);
            let own = own.filter(|(_, h)| {
                DISTANCE.contains(&((h.view.0 - wave.x) / s))
                    && (wave.top - BEYOND * s..wave.bottom + BEYOND * s).contains(&h.view.1)
            });
            let own: Vec<(usize, &NoteHead)> = own.collect();
            let Some(first) = own.iter().map(|h| h.1.view.0).min_by(f32::total_cmp) else {
                continue;
            };
            // Of the chord right behind it, the lowest head
            let chord = own.iter().filter(|h| h.1.view.0 < first + 1.3 * s);
            let Some(&(head, _)) = chord.max_by(|a, b| a.1.view.1.total_cmp(&b.1.view.1)) else {
                continue;
            };
            let (x, top) = view.geometry.to_page(wave.x, wave.top);
            let (_, bottom) = view.geometry.to_page(wave.x, wave.bottom);
            out.push(Articulation {
                staff: i,
                kind: ArticulationKind::Arpeggio,
                x,
                y: (top + bottom) / 2.0,
                half_width: wave.half_width * view.staff.spacing_at(x) / s,
                half_height: (bottom - top) / 2.0,
                above: true,
                head: Some(head),
                rest: None,
                score: wave.regular,
                manual: false,
            });
        }
    }
    out
}

fn waves(view: &CleanStaff) -> Vec<Wave> {
    let s = view.spacing;
    let mut pieces: Vec<Component> = all_components(view);
    pieces.retain(|c| c.width() < WIDTH.end * s && c.height() > 0.25 * s);
    pieces.sort_by(|a, b| a.top.total_cmp(&b.top));
    let mut chains: Vec<Component> = Vec::new();
    for p in pieces {
        let below = |c: &&mut Component| {
            let gap = p.top - c.bottom;
            (-0.1 * s..GAP * s).contains(&gap)
                && (p.center().0 - c.center().0).abs() < 0.25 * s
                && p.right.max(c.right) - p.left.min(c.left) < WIDTH.end * s
        };
        match chains.iter_mut().find(below) {
            Some(c) => {
                c.left = c.left.min(p.left);
                c.right = c.right.max(p.right);
                c.bottom = c.bottom.max(p.bottom);
                c.area += p.area;
                c.rows.extend(p.rows);
            }
            None => chains.push(p),
        }
    }
    chains.iter().filter_map(|c| wave(c, s)).collect()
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

/// Is it a line that swings evenly to both sides?
fn wave(c: &Component, s: f32) -> Option<Wave> {
    if !WIDTH.contains(&(c.width() / s)) || c.height() < MIN_HEIGHT * s {
        return None;
    }
    let mut rows: Vec<usize> = c.rows.iter().map(|r| r.0).collect();
    rows.dedup();
    // A single stroke in each row
    if c.rows.len() as f32 > 1.15 * rows.len() as f32 {
        return None;
    }
    let points: Vec<(f32, f32)> = rows
        .iter()
        .filter_map(|&y| c.extent(y).map(|(a, b)| (y as f32, (a + b) as f32 / 2.0)))
        .collect();
    let points = level(&points);
    let total: f32 = points.iter().map(|p| p.1 * p.1).sum::<f32>();
    let n = points.len() as f32;
    let swing = (total / n).sqrt() / s;
    let steps = 24;
    let regular = (0..=steps).map(|k| {
        let period = (PERIOD.0 + (PERIOD.1 - PERIOD.0) * k as f32 / steps as f32) * s;
        let part = |f: fn(f32) -> f32| points.iter().map(|&(y, d)| d * f(TAU * y / period)).sum::<f32>();
        2.0 * (part(f32::sin).powi(2) + part(f32::cos).powi(2)) / (n * total.max(1e-6))
    });
    let regular = regular.fold(0.0, f32::max);
    (swing >= MIN_SWING && regular >= MIN_REGULAR).then_some(Wave {
        x: c.center().0,
        half_width: c.width() / 2.0,
        top: c.top,
        bottom: c.bottom,
        regular,
    })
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

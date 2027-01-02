//! Rests, detected before the noteheads: the hook of a quarter rest looks like a small head on a stem.

use crate::accidentals::{Accidental, CERTAIN};
use crate::barlines::{Barline, measure_index};
use crate::components::{Component, all_components, components};
use crate::glyphs;
use crate::heads::{COARSE, Known, NoteHead, StemDirection};
use crate::samples::Sample;
use crate::shapes::{self, Match, Shapes, Symbol};
use crate::staff::Staff;
use crate::symbols::{CleanStaff, Span, of_same_size};
use crate::systems::System;
use serde::{Deserialize, Serialize};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rest {
    /// Index of the staff.
    pub staff: usize,
    /// Measure within the staff, from 0.
    pub measure: usize,
    /// Half staff spacings above the middle line; not 0 in a staff with two voices.
    pub step: i32,
    /// 1 = whole, 4 = quarter, ... A whole rest can also stand for a whole measure.
    pub value: u32,
    pub dots: u32,
    /// Middle of its first dot on the page, see [`crate::dot_places`].
    pub dot: Option<(f32, f32)>,
    /// Part of a triplet, see [`crate::rhythm`].
    pub triplet: bool,
    /// Center on the page.
    pub x: f32,
    pub y: f32,
    pub half_width: f32,
    pub half_height: f32,
    /// Center in the straightened staff.
    pub(crate) view: (f32, f32),
    pub(crate) view_half_width: f32,
    /// Quality of the match, 0..1.
    pub score: f32,
    /// Too vague to count, unless the measure needs exactly this rest.
    pub(crate) doubtful: bool,
    /// Of the size of small notes.
    pub cue: bool,
    /// Set by hand, see [`crate::corrections`].
    pub manual: bool,
}

impl Rest {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        (x - self.x).abs() <= self.half_width && (y - self.y).abs() <= self.half_height
    }
}

const VALUES: [u32; 5] = [1, 2, 4, 8, 16];
/// Rests of a second voice move up or down by whole staff spacings.
const REACH: i32 = 10;
/// Small ones stand below the chords of the other voice.
const SMALL_REACH: i32 = 13;

/// Minimum quality of whole and half rests; the lower one holds where nothing else is printed.
const MIN_BLOCK: f32 = 0.66;
const MIN_CLEAR_BLOCK: f32 = 0.72;
const MIN_BLOCK_BELOW: f32 = 0.6;
const MIN_PALE_BLOCK: f32 = 0.4;
const MIN_SMALL_HALF: f32 = 0.5;
/// The same for the others.
const MIN_SHAPE: f32 = 0.5;
const MIN_DOUBTFUL: f32 = 0.3;
const MIN_COARSE_SHAPE: f32 = 0.4;

/// Is there paper at both sides, unlike in a clef? Words can stand right above or below it.
fn has_free_sides(staff: &CleanStaff, m: &Match) -> bool {
    const MAX_BESIDE: f32 = 0.2;
    let s = staff.spacing;
    let (near, far) = (m.half_width + 0.08 * s, m.half_width + 0.35 * s);
    let rows = (m.y - m.above) as i32..(m.y + m.below) as i32;
    let ink = |x0: f32, x1: f32| staff.cover.mean_in(x0 as i32..x1 as i32, rows.clone());
    ink(m.x - far, m.x - near).max(ink(m.x + near, m.x + far)) <= MAX_BESIDE
}

/// Is it an area of its own, unlike a part of a letter or the end of a flag?
fn is_whole(m: &Match, all: &[Component], s: f32) -> bool {
    const MAX_BEYOND: f32 = 0.5;
    let (left, right, top, bottom) = (m.x - m.half_width, m.x + m.half_width, m.y - m.above, m.y + m.below);
    let touches = |c: &&Component| c.left < right && c.right > left && c.top < bottom && c.bottom > top;
    let beyond = |c: &Component| {
        let across = (left - c.left).max(c.right - right);
        across.max(top - c.top).max(c.bottom - bottom)
    };
    all.iter().filter(touches).all(|c| beyond(c) <= MAX_BEYOND * s)
}

/// Is there paper around it, unlike around a part of a word or a flag?
fn has_margin(staff: &CleanStaff, m: &Match) -> bool {
    /// Share of ink in the frame
    const MAX_AROUND: f32 = 0.07;
    let within = |d: f32| {
        let (w, y0, y1) = (m.half_width + d, m.y - m.above - d, m.y + m.below + d);
        let columns = (m.x - w) as i32..(m.x + w) as i32;
        let area = 2.0 * w * (y1 - y0);
        (staff.cover.mean_in(columns, y0 as i32..y1 as i32) * area, area)
    };
    let (near, far) = (within(0.08 * staff.spacing), within(0.35 * staff.spacing));
    (far.0 - near.0) / (far.1 - near.1) <= MAX_AROUND
}

/// Adds quarter, eighth and sixteenth rests that look like the best ones in staves of the same size. Every print has its own shapes.
fn find_alike(
    staves: &[CleanStaff],
    group: &[usize],
    bars: &dyn Fn(usize) -> Vec<Barline>,
    old: bool,
    found: &mut [Vec<Match>],
) {
    const MIN_SAMPLE: f32 = 0.6;
    /// Rests reach 0.89, other symbols 0.85.
    const MIN_LIKENESS: f32 = 0.87;
    /// At the usual height in small photos, others only reach 0.72.
    const MIN_COARSE_LIKENESS: f32 = 0.76;
    /// The same for eighth rests in small staves, whose shape is simpler
    const MIN_SMALL_EIGHTH: f32 = 0.8;
    /// Below that, down to this one, they count only if the measure needs them.
    const MIN_DOUBTFUL_LIKENESS: f32 = 0.7;
    /// In old prints, all of them reach 0.84, other symbols 0.73.
    const MIN_OLD: f32 = 0.8;
    const LEANING: [f32; 3] = [-0.12, 0.12, 0.24];
    /// Without the clef.
    const START: f32 = 2.6;
    /// Small ones reach 0.92, letters 0.88.
    const MIN_SMALL: f32 = 0.9;
    /// Below that, they count only if the measure needs them.
    const MIN_DOUBTFUL_SMALL: f32 = 0.81;
    const MIN_EXACT_SMALL: f32 = 0.8;
    /// Share of ink in its box compared with that of the usual one: 1.05 at least, pale false ones reach 0.82.
    const MIN_INK_SMALL: f32 = 0.9;
    /// Everything resembles a rest a little where there is only paper.
    const MIN_INK: f32 = 0.4;
    /// Quarter rests of the usual size above small notes
    const MIN_HIGH: f32 = 0.85;
    const MIN_DOUBTFUL_HIGH: f32 = 0.77;
    /// The same up to a quarter of a spacing above or below them
    const MIN_NEAR_SMALL: f32 = 0.5;
    const SMALL: [f32; 6] = [0.55, 0.6, 0.65, 0.7, 0.75, 0.8];
    const MIN_OUTSIDE: i32 = 5;
    let usual = if old { MIN_OLD } else { MIN_LIKENESS };
    // An eighth rest of an old print is part of its sixteenth rest.
    for &symbol in if old { &[2, 4][..] } else { &[2, 3, 4] } {
        let all = group.iter().flat_map(|&i| found[i].iter().map(move |m| (i, *m)));
        let own = all.filter(|(_, m)| m.symbol == symbol && m.step.abs() <= 4 && m.score >= MIN_SHAPE);
        let mut own: Vec<(usize, Match)> = own.collect();
        own.sort_by(|a, b| b.1.score.total_cmp(&a.1.score));
        // Without a clear one, at least two have to look alike.
        let has_twin = |(i, m): &(usize, Match)| {
            let sample = Sample::new(&staves[*i], (m.x, m.step), m.half_width, m.above, m.below, &[1.0]);
            let same = |(k, o): &&(usize, Match)| (k, o.x) != (i, m.x);
            own.iter()
                .filter(same)
                .any(|(k, o)| sample.is_at(&staves[*k], (o.x, o.y), MIN_LIKENESS))
        };
        let clear =
            |(i, m): &&(usize, Match)| m.score >= MIN_SAMPLE || !old && !staves[*i].written && has_twin(&(*i, *m));
        let mut first = own.iter().find(clear).copied();
        if first.is_none() && !old && VALUES[symbol] == 4 {
            first = most_alike(staves, group, found, symbol);
        }
        let Some((i, best)) = first else {
            continue;
        };
        let half = best.half_width;
        // The likeness of pale places next to other symbols says little.
        let ink = |staff: &CleanStaff, m: &Match| {
            let columns = (m.x - m.half_width) as i32..(m.x + m.half_width) as i32;
            staff
                .cover
                .mean_in(columns, (m.y - m.above) as i32..(m.y + m.below) as i32)
        };
        let usual_ink = ink(&staves[i], &best);
        let sample = Sample::new(
            &staves[i],
            (best.x, best.step),
            half,
            best.above,
            best.below,
            &[0.95, 1.0, 1.05],
        );
        // The stems of the quarter rests in old prints are not always upright.
        let sample = if old && symbol == 2 {
            sample.with_leaning(&LEANING)
        } else {
            sample
        };
        // Beside the staff, where nothing else helps, they are compared with the most usual one.
        let several: Vec<(usize, Match)> = own.iter().filter(|o| o.1.score >= MIN_SHAPE).copied().collect();
        let (k, usual_one) = most_usual(staves, &several).unwrap_or((i, best));
        let copy = |sizes: &[f32]| {
            let m = &usual_one;
            Sample::new(&staves[k], (m.x, m.step), m.half_width, m.above, m.below, sizes)
        };
        let (typical, reduced) = (copy(&[0.95, 1.0, 1.05]), copy(&SMALL));
        for &i in group {
            let staff = &staves[i];
            let from = staff.geometry.from_page(staff.staff.x0, 0.0).0 + START * staff.spacing;
            // Some prints also move them by half a spacing. Small ones outside the staff belong to small notes.
            let clean = !old && !staff.written && !staff.is_coarse();
            let small = clean && staff.is_small();
            let odd = (1 - REACH..REACH).step_by(2).filter(|_| clean);
            let odd = odd.flat_map(|step| sample.find(staff, step, from, usual, &bars(i)));
            let outside = (-SMALL_REACH..=SMALL_REACH).filter(|step| clean && step.abs() >= MIN_OUTSIDE);
            // Beside the staff, no line tells how high they stand.
            let exact = |m: &Match| {
                let columns = m.x as i32 - 3..m.x as i32 + 4;
                reduced.best(staff, m.step, columns, (0.3 * staff.spacing) as i32, MIN_EXACT_SMALL)
            };
            let outside = outside.flat_map(|step| reduced.find(staff, step, from, MIN_NEAR_SMALL, &bars(i)));
            let outside = outside.filter_map(|m| match m.score {
                MIN_DOUBTFUL_SMALL.. => Some(m).filter(|m| {
                    ink(staff, m) >= MIN_INK * usual_ink
                        && (symbol != 3 || m.score >= MIN_SMALL || has_free_sides(staff, m))
                }),
                _ if symbol == 3 => {
                    exact(&m).filter(|m| ink(staff, m) >= MIN_INK_SMALL * usual_ink && has_margin(staff, m))
                }
                // Letters look too much like small quarter rests.
                _ => None,
            });
            // A rest of the usual size stands anywhere above a small note.
            let high = (4..=SMALL_REACH).filter(|_| clean && symbol == 2);
            let high = high.flat_map(|step| typical.find(staff, step, from, 0.6, &bars(i)));
            let high = high.filter_map(|m| {
                let columns = m.x as i32 - 3..m.x as i32 + 4;
                let m = typical.best(staff, m.step, columns, (0.3 * staff.spacing) as i32, MIN_DOUBTFUL_HIGH)?;
                (ink(staff, &m) >= MIN_INK_SMALL * usual_ink).then_some(m)
            });
            // The voice of another verse can pause far below the staff. This only counts at a note, see [`confirm_below_notes`].
            let low = (-SMALL_REACH..-REACH).filter(|_| clean && symbol == 3);
            let low = low.flat_map(|step| typical.find(staff, step, from, MIN_LIKENESS, &bars(i)));
            let low = low.filter(|m| ink(staff, m) >= MIN_INK_SMALL * usual_ink && has_margin(staff, m));
            let low = low.map(|m| Match {
                score: m.score.min(MIN_HIGH - 0.001),
                ..m
            });
            let mut more: Vec<Match> = odd
                .chain(high)
                .chain(low)
                .chain(outside.map(|m| Match { small: true, ..m }))
                .collect();
            more.sort_by(|a, b| b.score.total_cmp(&a.score));
            for m in more {
                let clash = |o: &Match| {
                    let apart = (o.x - m.x).abs() >= 0.8 * (o.half_width + m.half_width);
                    !apart && o.y - o.above < m.y + m.below && o.y + o.below > m.y - m.above
                };
                if m.small && m.score < MIN_SMALL || !m.small && m.score < MIN_HIGH {
                    if !found[i].iter().any(clash) {
                        let score = (MIN_SHAPE + MIN_DOUBTFUL) / 2.0;
                        found[i].push(Match { symbol, score, ..m });
                    }
                } else if !found[i].iter().any(|o| clash(o) && o.score >= MIN_SHAPE) {
                    found[i].retain(|o| !clash(o));
                    let score = MIN_SHAPE + 2.0 * (m.score - usual).max(0.0);
                    found[i].push(Match { symbol, score, ..m });
                }
            }
            for step in (-REACH..=REACH).step_by(2) {
                let min = match step {
                    0 if staff.is_coarse() || small && symbol == 2 => MIN_COARSE_LIKENESS,
                    0 if small => MIN_SMALL_EIGHTH,
                    _ => usual,
                };
                let lowest = if small && step == 0 { MIN_DOUBTFUL_LIKENESS } else { min };
                let likely = sample.find(staff, step, from, lowest, &bars(i)).into_iter();
                // In small photos, a head with its stem looks like a hook with its stroke, but it is thicker.
                for m in likely.filter(|m| symbol == 2 || !staff.is_coarse() || !has_head(staff, m)) {
                    let clash = |o: &Match| {
                        let apart = (o.x - m.x).abs() >= 0.8 * (o.half_width + m.half_width);
                        !apart && o.y - o.above < m.y + m.below && o.y + o.below > m.y - m.above
                    };
                    if m.score < min {
                        if !found[i].iter().any(|o| clash(o) && o.score >= MIN_DOUBTFUL) {
                            let score = (MIN_SHAPE + MIN_DOUBTFUL) / 2.0;
                            found[i].push(Match { symbol, score, ..m });
                        }
                        continue;
                    }
                    match found[i].iter().position(clash) {
                        Some(k) if VALUES[found[i][k].symbol] > 2 && found[i][k].score >= MIN_SHAPE => {}
                        k => {
                            k.map(|k| found[i].remove(k));
                            // The likeness is always higher than the quality of the shape.
                            let score = MIN_SHAPE + 2.0 * (m.score - usual).max(0.0);
                            found[i].push(Match { symbol, score, ..m });
                        }
                    }
                }
            }
        }
    }
}

/// In some prints, all quarter rests fit our shape badly. But if several doubtful ones at their usual height look alike, they
/// are the rests of this print, and the one that most others look like is the best sample.
fn most_alike(staves: &[CleanStaff], group: &[usize], found: &[Vec<Match>], symbol: usize) -> Option<(usize, Match)> {
    const MIN_ALIKE: f32 = 0.9;
    const MIN_OTHERS: usize = 2;
    let clean = |i: &&usize| !staves[**i].written && !staves[**i].is_coarse();
    let all = group.iter().filter(clean);
    let all = all.flat_map(|&i| found[i].iter().map(move |m| (i, *m)));
    let own: Vec<(usize, Match)> = all
        .filter(|(i, m)| m.symbol == symbol && m.step == 0 && !m.small && !has_head(&staves[*i], m))
        .collect();
    let count = |k: usize| {
        let (i, m) = own[k];
        let sample = Sample::new(&staves[i], (m.x, m.step), m.half_width, m.above, m.below, &[1.0]);
        let others = own.iter().enumerate().filter(|(j, _)| *j != k);
        others
            .filter(|(_, (i, o))| sample.is_at(&staves[*i], (o.x, o.y), MIN_ALIKE))
            .count()
    };
    let counts = (0..own.len()).map(|k| (count(k), k));
    let best = counts.max_by(|a, b| a.0.cmp(&b.0).then(own[a.1].1.score.total_cmp(&own[b.1].1.score)));
    best.filter(|b| b.0 >= MIN_OTHERS).map(|b| own[b.1])
}

/// The one that the others resemble most, if there are at least three. The clearest one can be bent or blurred at the edge of a
/// photo.
fn most_usual(staves: &[CleanStaff], own: &[(usize, Match)]) -> Option<(usize, Match)> {
    const MAX_COMPARED: usize = 10;
    let own = &own[..own.len().min(MAX_COMPARED)];
    let support = |(i, m): &(usize, Match)| -> f32 {
        let sample = Sample::new(&staves[*i], (m.x, m.step), m.half_width, m.above, m.below, &[1.0]);
        let likeness = |(k, o): &(usize, Match)| {
            let columns = o.x as i32 - 2..o.x as i32 + 3;
            sample
                .best(&staves[*k], o.step, columns, 2, 0.0)
                .map_or(0.0, |m| m.score)
        };
        own.iter().map(likeness).sum()
    };
    let most = own.iter().map(|o| (support(o), o));
    let most = most.max_by(|a, b| a.0.total_cmp(&b.0));
    most.filter(|_| own.len() >= 3).map(|m| *m.1)
}

/// The quarter rests of old prints look like black notes, but the stem of a note goes on below their end.
fn goes_on_below(staff: &CleanStaff, m: &Match) -> bool {
    const MIN_DARK: f32 = 0.45;
    const MIN_SHARE: f32 = 0.85;
    const ROWS: (f32, f32) = (0.2, 0.9);
    let (s, cover) = (staff.spacing, &staff.cover);
    let from = m.y + m.below;
    let rows = (from + ROWS.0 * s) as usize..((from + ROWS.1 * s) as usize).min(cover.height());
    let rows: Vec<usize> = rows.filter(|&y| cover.known(y)).collect();
    let columns = (m.x - m.half_width - 0.2 * s).max(1.0) as usize..(m.x as usize).min(cover.width() - 1);
    let dark = |x: usize, y: &usize| (x - 1..=x + 1).any(|x| cover.at(x, *y) >= MIN_DARK);
    let is_stem = |x: usize| rows.iter().filter(|y| dark(x, y)).count() as f32 >= MIN_SHARE * rows.len() as f32;
    rows.len() as f32 >= 0.25 * s && columns.into_iter().any(is_stem)
}

/// Is there an area as thick as a black head? The same chord several times in a row looks alike, too.
fn has_head(staff: &CleanStaff, m: &Match) -> bool {
    const MIN_INK: f32 = 0.9;
    let s = staff.spacing;
    let steps = |from: f32, to: f32| {
        (0..)
            .map(move |k| from + 0.1 * k as f32 * s)
            .take_while(move |v| *v < to)
    };
    steps(m.x - 0.9 * s, m.x + 0.05 * s).any(|x| {
        steps(m.y - m.above, m.y + m.below).any(|y| {
            let (columns, rows) = (x as i32..(x + s) as i32, y as i32..(y + 0.5 * s) as i32);
            staff.cover.mean_in(columns, rows) >= MIN_INK
        })
    })
}

/// Outside the staff, a block has a short line of its own, from which a whole rest hangs and on which a half rest lies.
/// `None` if there is no clear line.
fn hangs(staff: &CleanStaff, m: &Match) -> Option<bool> {
    const MIN_MORE: f32 = 0.12;
    let s = staff.spacing;
    // Ink just beside the block, at the height of its edge.
    let beside = |edge: f32| {
        let mut best = 0.0f32;
        for dy in (-0.15 * s).round() as i32..=(0.15 * s).round() as i32 {
            let y = m.y + edge + dy as f32;
            if y < 0.0 || y as usize >= staff.cover.height() {
                continue;
            }
            let (mut sum, mut n) = (0.0, 0);
            for dx in (0.05 * s) as i32..(0.3 * s) as i32 {
                for x in [m.x - m.half_width - dx as f32, m.x + m.half_width + dx as f32] {
                    if x >= 0.0 && (x as usize) < staff.cover.width() {
                        sum += staff.cover.at(x as usize, y as usize);
                        n += 1;
                    }
                }
            }
            best = best.max(sum / n.max(1) as f32);
        }
        best
    };
    let (top, bottom) = (beside(-m.above), beside(m.below));
    ((top - bottom).abs() >= MIN_MORE).then_some(top > bottom)
}

/// Whole and half rests are plain rectangles: filled up to the corners, unlike heads, and with nothing
/// beside them, unlike beams.
fn is_block(staff: &CleanStaff, m: &Match, min_corner: f32) -> bool {
    const MAX_BESIDE: f32 = 0.15;
    const MAX_ROW_BESIDE: f32 = 0.22;
    /// The ends of ties are thicker in small photos, but staff lines leave more behind.
    const MAX_COARSE_ROW_BESIDE: f32 = 0.35;
    /// Old prints have very thin stems.
    const MIN_STEM: f32 = 0.35;
    const MAX_BEYOND: f32 = 0.4;
    /// Darkness of all corners that a tie never has
    const SHARP: f32 = 0.97;
    const SHARP_ALONE: f32 = 0.85;
    /// The same compared with its middle, in gray prints
    const SHARP_GRAY: f32 = 0.92;
    let s = staff.spacing;
    let mean = |x0: f32, x1: f32, y0: f32, y1: f32| {
        let rows = (y0.round() as i32..y1.round() as i32).map(|dy| Span {
            dy,
            x0: x0.round() as i32,
            x1: x1.round() as i32,
        });
        staff.cover.mean(m.x, m.y, &rows.collect::<Vec<_>>())
    };
    let known = |y0: f32, y1: f32| {
        (y0.round() as i32..y1.round() as i32).any(|dy| staff.cover.known((m.y as i32 + dy).max(0) as usize))
    };
    let (w, top, bottom) = (m.half_width, -m.above, m.below);
    // Slightly inside, because the edges are blurred; rows at line height say nothing.
    let (inset, size) = (0.06 * s, 0.2 * s);
    let filled = [top + inset, bottom - inset - size].iter().all(|&y| {
        !known(y, y + size)
            || [-w + inset, w - inset - size]
                .iter()
                .all(|&x| mean(x, x + size, y, y + size) >= min_corner)
    });
    // The middle of a tie is round below or above.
    let has_corners = |min: f32| {
        [top + inset, bottom - inset - size].iter().all(|&y| {
            let ends = [-w + inset, w - inset - size];
            known(y, y + size) && ends.iter().all(|&x| mean(x, x + size, y, y + size) >= min)
        })
    };
    let middle = mean(-0.4 * w, 0.4 * w, top + inset, bottom - inset);
    // Beside a tie, there are notes.
    let sharp =
        has_corners(SHARP.min(SHARP_GRAY * middle)) || m.step == 0 && has_corners(SHARP_ALONE) && is_alone(staff, m);
    // A little higher than the block, so that slanted beams do not slip past.
    let (y0, y1) = (top - 0.3 * s, bottom + 0.3 * s);
    let free = |x0: f32, x1: f32| mean(x0, x1, y0, y1) <= MAX_BESIDE;
    // Short beams end at a stem, which goes on above or below.
    let edge = |side: f32| (-1..=2).map(move |i| side * (w - i as f32 * 0.08 * s));
    let stem = |x: f32| {
        let strip = |y0: f32, y1: f32| mean(x - 0.06 * s, x + 0.06 * s, y0, y1) >= MIN_STEM;
        strip(top - 1.1 * s, top - 0.2 * s) || strip(bottom + 0.2 * s, bottom + 1.1 * s)
    };
    // Heads go on above or below the block.
    let head = [top - 0.32 * s, bottom + 0.12 * s].iter().any(|&y| {
        let (y0, y1) = (y, y + 0.2 * s);
        mean(-0.5 * w, 0.5 * w, y0, y1) > MAX_BEYOND
    });
    let beam = edge(-1.0).chain(edge(1.0)).any(stem);
    // The middle of a short tie looks like a block, but its thin ends go on at both sides.
    let max_row = if staff.is_coarse() {
        MAX_COARSE_ROW_BESIDE
    } else {
        MAX_ROW_BESIDE
    };
    let goes_on = |x0: f32, x1: f32| {
        let rows = (y0.round() as i32..=y1.round() as i32).map(|dy| dy as f32);
        let mut rows = rows.filter(|&y| known(y, y + 1.0));
        // What a thick staff line leaves beside its height goes on farther away at both sides, without a gap.
        let line = |y: f32| {
            if !sharp {
                return 0.0;
            }
            let parts = (0..5).map(|k| (w + (1.0 + 0.2 * k as f32) * s, w + (1.2 + 0.2 * k as f32) * s));
            let both = parts.flat_map(|(a, b)| [(a, b), (-b, -a)]);
            both.map(|(a, b)| mean(a, b, y, y + 1.0)).fold(1.0, f32::min)
        };
        rows.any(|y| mean(x0, x1, y, y + 1.0) - line(y) > max_row)
    };
    let tie = goes_on(-w - 0.6 * s, -w - 0.15 * s) && goes_on(w + 0.15 * s, w + 0.6 * s);
    // A dot has white on both sides, but can be so close that only a narrow gap is left. So close, a tie ends at a stem.
    let gap = |from: f32, width: f32| free(w + from * s, w + (from + width) * s);
    let at_stem = || (0..=10).any(|i| stem(w + (0.1 + 0.1 * i as f32) * s));
    let narrow = || [0.05, 0.1].iter().any(|&d| gap(d, 0.1)) && gap(0.75, 0.3) && !at_stem();
    let dotted = || gap(1.1, 0.3) && (gap(0.15, 0.2) || narrow());
    let right = free(w + 0.15 * s, w + 0.6 * s) || dotted();
    filled && !head && !beam && !tie && free(-w - 0.6 * s, -w - 0.15 * s) && right
}

/// Is a block outside of the staff with its short line all that is printed there? The end of a tie is thinner and pointed.
fn is_whole_block(staff: &CleanStaff, m: &Match) -> bool {
    const WIDTH: Range<f32> = 1.3..1.9;
    const HEIGHT: Range<f32> = 0.4..0.65;
    const MIN_FILLED: f32 = 0.78;
    let s = staff.spacing;
    let y = m.y + (m.below - m.above) / 2.0;
    components(staff, y - 2.0 * s..y + 2.0 * s).iter().any(|c| {
        let at = (c.center().0 - m.x).abs() < 0.3 * s && (c.center().1 - y).abs() < 0.4 * s;
        let shaped = WIDTH.contains(&(c.width() / s)) && HEIGHT.contains(&(c.height() / s));
        at && shaped && c.filled() >= MIN_FILLED
    })
}

/// Is there another short, thin stroke right beside a block outside of the staff? Then it is a part of a dashed line.
fn is_dash(m: &Match, all: &[Component], s: f32) -> bool {
    const WIDTH: Range<f32> = 0.25..1.4;
    const THICK: Range<f32> = 0.08..0.5;
    /// The next one, sideways and up or down
    const GAP: Range<f32> = 0.1..1.0;
    const STEP: f32 = 0.8;
    let (left, right) = (m.x - m.half_width, m.x + m.half_width);
    let y = m.y + (m.below - m.above) / 2.0;
    all.iter().any(|c| {
        // Slanted ones are higher than thick.
        let thick = c.area / c.width() / s;
        let gap = (c.left - right).max(left - c.right) / s;
        let near = GAP.contains(&gap) && (c.center().1 - y).abs() < STEP * s;
        near && WIDTH.contains(&(c.width() / s)) && THICK.contains(&thick) && c.height() < STEP * s
    })
}

/// Whether the same shape fits one space higher as well, on the same slanted stroke. Some prints have a steeper
/// sixteenth rest with smaller hooks than our shape, so that only its lower part is found.
fn is_lower_hook(staff: &CleanStaff, hook: &Shapes, m: &Match) -> bool {
    const OFFSET: Range<f32> = 0.05..0.45;
    /// Above an eighth rest, nothing fits at all.
    const MIN_HOOK: f32 = 0.25;
    let column = |f: f32| (m.x + f * staff.spacing) as i32;
    hook.best_above(MIN_HOOK, staff, 0, m.step + 2, column(OFFSET.start)..column(OFFSET.end))
        .is_some()
}

/// Is there nothing else in this part of the staff? Then even a pale block is a rest for the whole measure.
fn is_alone(staff: &CleanStaff, m: &Match) -> bool {
    const MAX_INK: f32 = 0.06;
    let s = staff.spacing;
    let (near, far) = (m.half_width + 0.3 * s, 3.5 * s);
    let height = (1.9 * s) as i32;
    let mean = |x0: f32, x1: f32| {
        let row = |dy: i32| Span {
            dy,
            x0: x0 as i32,
            x1: x1 as i32,
        };
        staff
            .cover
            .mean(m.x, staff.step_y(0), &(-height..height).map(row).collect::<Vec<_>>())
    };
    mean(-far, -near) <= MAX_INK && mean(near, far) <= MAX_INK
}

/// Whole rests in measures where nothing else was found. There even a pale one with blurred corners is certain: it is the
/// only dark place between the lines, close to the middle of the measure, and hangs from the second line.
pub(crate) fn rests_in_empty_measures(
    staves: &[CleanStaff],
    barlines: &[Barline],
    starts: &[f32],
    heads: &[NoteHead],
    rests: &[Rest],
) -> Vec<Rest> {
    const WIDTH: Range<f32> = 0.8..1.9;
    const MIN_DARK: f32 = 0.35;
    const MIN_FILLED: f32 = 0.55;
    const MAX_OTHER: f32 = 0.17;
    /// Distance from the middle of the measure, compared to its width.
    const MAX_ASIDE: f32 = 0.2;
    const MIN_MEASURE: f32 = 4.0;
    let mut out = Vec::new();
    for (i, staff) in staves.iter().enumerate().filter(|(_, v)| !v.written && !v.is_coarse()) {
        let (s, cover) = (staff.spacing, &staff.cover);
        let mut from = starts[i];
        for (measure, bar) in barlines.iter().filter(|b| b.staff == i).enumerate() {
            let (left, right) = (from + 0.4 * s, bar.u0 - 0.4 * s);
            from = bar.u1;
            let used = heads.iter().any(|h| h.staff == i && h.measure == measure)
                || rests.iter().any(|r| r.staff == i && r.measure == measure);
            if used || right - left < MIN_MEASURE * s {
                continue;
            }
            let line = staff.step_y(2);
            let block = (line + 0.1 * s) as i32..(line + 0.45 * s) as i32;
            let dark: Vec<i32> = (left as i32..right as i32)
                .filter(|&x| cover.mean_in(x..x + 1, block.clone()) >= MIN_DARK)
                .collect();
            // The dots of a repeat, specks and the ends of ties are narrower.
            let mut runs = dark
                .chunk_by(|a, b| b - a <= 2)
                .map(|run| (run[0], run[run.len() - 1]))
                .filter(|(a, b)| (b - a) as f32 >= 0.55 * s)
                // The time signature
                .filter(|(_, b)| measure > 0 || *b as f32 > left + 0.25 * (right - left));
            let (Some((x0, x1)), None) = (runs.next(), runs.next()) else {
                continue;
            };
            let (width, x) = ((x1 + 1 - x0) as f32, (x0 + x1 + 1) as f32 / 2.0);
            let shaped = WIDTH.contains(&(width / s)) && cover.mean_in(x0..x1 + 1, block.clone()) >= MIN_FILLED;
            let central = (x - (left + right) / 2.0).abs() <= MAX_ASIDE * (right - left);
            // Nothing above and below it within the staff
            let other = [(-0.9, -0.2), (0.75, 1.85), (2.15, 2.9)]
                .map(|(a, b)| cover.mean_in(x0..x1 + 1, (line + a * s) as i32..(line + b * s) as i32));
            if !shaped || !central || other.iter().any(|&o| o > MAX_OTHER) {
                continue;
            }
            let view = (x, line + 0.25 * s);
            let page = staff.geometry.to_page(view.0, view.1);
            let zoom = staff.staff.spacing_at(page.0) / s;
            out.push(Rest {
                staff: i,
                measure,
                step: 2,
                value: 1,
                dots: 0,
                dot: None,
                triplet: false,
                x: page.0,
                y: page.1,
                half_width: width / 2.0 * zoom,
                half_height: 0.25 * s * zoom,
                view,
                view_half_width: width / 2.0,
                score: MIN_BLOCK,
                cue: false,
                doubtful: false,
                manual: false,
            });
        }
    }
    out
}

/// Two doubtful half rests at the same place in two staves of a system confirm each other.
pub(crate) fn confirm_together(rests: &mut [Rest], systems: &[System], staves: &[Staff]) {
    const REACH: f32 = 0.5;
    let system = |r: &Rest| systems.iter().position(|s| s.staves.contains(&r.staff));
    let half: Vec<Rest> = rests.iter().filter(|r| r.value == 2).copied().collect();
    for r in rests.iter_mut().filter(|r| r.doubtful && r.value == 2) {
        let reach = REACH * staves[r.staff].spacing_at(r.x);
        let same =
            |o: &Rest| o.staff != r.staff && o.step == r.step && system(o) == system(r) && (o.x - r.x).abs() < reach;
        r.doubtful = !half.iter().any(same);
    }
}

/// The same for smaller rests, but there one of them has to be clear, and no head may stand at the place of the other.
pub(crate) fn confirm_small(rests: &mut [Rest], heads: &[NoteHead], systems: &[System], staves: &[Staff]) {
    const REACH: f32 = 0.5;
    let system = |r: &Rest| systems.iter().position(|s| s.staves.contains(&r.staff));
    let clear: Vec<Rest> = rests.iter().filter(|r| !r.doubtful && !r.cue).copied().collect();
    for r in rests.iter_mut().filter(|r| r.doubtful && r.value > 2 && !r.cue) {
        let reach = REACH * staves[r.staff].spacing_at(r.x);
        let near = |o: &Rest| o.step == r.step && system(o) == system(r) && (o.x - r.x).abs() < reach;
        let same = |o: &Rest| o.staff != r.staff && o.value == r.value && near(o);
        r.doubtful = !clear.iter().any(same) || heads.iter().any(|h| r.contains(h.x, h.y));
    }
}

/// An eighth rest far below the staff, right below an eighth note: one verse pauses where another one has a note.
pub(crate) fn confirm_below_notes(rests: &mut [Rest], heads: &[NoteHead], staves: &[CleanStaff]) {
    const REACH_ASIDE: f32 = 0.5;
    for r in rests.iter_mut().filter(|r| r.value == 8 && !r.cue && r.step < -REACH) {
        let reach = REACH_ASIDE * staves[r.staff].spacing;
        let above = |h: &NoteHead| h.staff == r.staff && h.value == r.value && (h.view.0 - r.view.0).abs() <= reach;
        if heads.iter().any(above) {
            r.doubtful = false;
        }
    }
}

/// Without the pores of a worn copy, the notches of small rests are filled as well. Adds the `first` ones, which were found
/// before, where they are clearer.
pub(crate) fn add_first(first: &[Rest], barlines: &[Barline], staves: &[CleanStaff], rests: &mut Vec<Rest>) {
    // The staves can have been corrected since then.
    let on_staff = |r: &Rest| {
        let place = staves.iter().enumerate().find_map(|(i, staff)| {
            let view = staff.geometry.from_page(r.x, r.y);
            let near = (view.1 - staff.step_y(r.step)).abs() < staff.spacing;
            near.then_some((i, view))
        })?;
        Some(Rest {
            staff: place.0,
            measure: measure_index(barlines, place.0, r.x),
            view: place.1,
            ..*r
        })
    };
    for r in first.iter().filter(|r| r.value >= 8 && !r.manual).filter_map(on_staff) {
        let clash = |o: &Rest| {
            let apart = (o.x - r.x).abs() >= 0.8 * (o.half_width + r.half_width);
            o.staff == r.staff && !apart && (o.y - r.y).abs() < o.half_height + r.half_height
        };
        let clearer = |o: &Rest| o.doubtful && !r.doubtful && !o.manual;
        if rests.iter().any(|o| clash(o) && !clearer(o)) {
            continue;
        }
        rests.retain(|o| !clash(o));
        rests.push(r);
    }
}

/// Eighth rests without their stroke in worn prints: only the dot is left, where another staff of the system has the whole
/// rest. They still are doubtful.
pub(crate) fn torn_eighths(
    rests: &[Rest],
    systems: &[System],
    staves: &[CleanStaff],
    barlines: &[Barline],
) -> Vec<Rest> {
    const WIDTH: Range<f32> = 0.55..1.1;
    const HEIGHT: Range<f32> = 0.4..0.9;
    const MIN_FILLED: f32 = 0.6;
    /// Distance from the dot of the other rest, across and in height
    const REACH: (f32, f32) = (0.9, 0.25);
    /// Ink where its stroke would be
    const MAX_BELOW: f32 = 0.08;
    const CLEAR: f32 = 0.55;
    let mut out: Vec<Rest> = Vec::new();
    let whole = |r: &&Rest| r.value == 8 && !r.doubtful && !r.cue && r.step.abs() <= 2 && r.score >= CLEAR;
    for r in rests.iter().filter(whole) {
        let system = systems.iter().find(|s| s.staves.contains(&r.staff));
        let others = system
            .into_iter()
            .flat_map(|s| s.staves.clone())
            .filter(|&i| i != r.staff);
        for (i, staff) in others.map(|i| (i, &staves[i])) {
            if staff.written || staff.is_coarse() {
                continue;
            }
            let s = staff.spacing;
            let (_, page_y) = staff.geometry.to_page(0.0, staff.step_y(r.step));
            let at = (
                staff.geometry.from_page(r.x, page_y).0 - 0.2 * s,
                staff.step_y(r.step + 1),
            );
            let is_dot = |c: &Component| {
                let (x, y) = c.center();
                let near = (x - at.0).abs() <= REACH.0 * s && (y - at.1).abs() <= REACH.1 * s;
                let shaped = WIDTH.contains(&(c.width() / s)) && HEIGHT.contains(&(c.height() / s));
                let columns = c.left as i32..(c.right + 0.2 * s) as i32;
                let below = (at.1 + 0.7 * s) as i32..(at.1 + 1.3 * s) as i32;
                near && shaped && c.filled() >= MIN_FILLED && staff.cover.mean_in(columns, below) <= MAX_BELOW
            };
            let dots = components(staff, at.1 - s..at.1 + s).into_iter().filter(is_dot);
            for c in dots {
                let view = (c.center().0 + 0.2 * s, staff.step_y(r.step));
                let (x, y) = staff.geometry.to_page(view.0, view.1);
                out.push(Rest {
                    staff: i,
                    measure: measure_index(barlines, i, x),
                    x,
                    y,
                    view,
                    view_half_width: 0.5 * s,
                    score: (MIN_SHAPE + MIN_DOUBTFUL) / 2.0,
                    doubtful: true,
                    dots: 0,
                    manual: false,
                    ..*r
                });
            }
        }
    }
    out
}

/// Moves the doubtful rests out of `rests` if nothing else is printed there.
/// A quarter rest right above a small note: one voice pauses where the other text or the other instrument has a note.
pub(crate) fn confirm_above_small_notes(rests: &mut [Rest], heads: &[NoteHead], staves: &[CleanStaff]) {
    const MIN_STEP: i32 = 4;
    for r in rests
        .iter_mut()
        .filter(|r| r.value == 4 && !r.cue && r.step >= MIN_STEP)
    {
        let s = staves[r.staff].spacing;
        let below = |h: &NoteHead| {
            let own = h.staff == r.staff && h.size < 1.0 && h.stem == Some(StemDirection::Up);
            own && (h.view.0 - r.view.0).abs() <= 0.7 * s && h.view.1 > r.view.1 + 2.0 * s
        };
        if heads.iter().any(below) {
            r.doubtful = false;
        }
    }
}

pub(crate) fn free_doubtful(
    doubtful: Vec<Rest>,
    heads: &[NoteHead],
    known: &Known,
    staves: &[CleanStaff],
) -> Vec<Rest> {
    let free = |r: &Rest| {
        let s = staves[r.staff].spacing;
        let (x, y) = r.view;
        let beside = |x0: f32, x1: f32| x1 < x - r.view_half_width || x0 > x + r.view_half_width;
        let own = heads.iter().filter(|h| h.staff == r.staff);
        let near_head = own.clone().any(|h| {
            let half = 0.65 * h.size * s;
            let height = r.half_height * r.view_half_width / r.half_width;
            // A whole note of the other voice can touch it.
            let margin = if h.stem.is_none() { 0.0 } else { 0.5 * s };
            !beside(h.view.0 - half, h.view.0 + half) && (h.view.1 - y).abs() < height + margin
        });
        let stem = |h: &NoteHead| {
            h.tip
                .is_some_and(|(tx, ty)| !beside(tx, tx) && (ty.min(h.view.1)..ty.max(h.view.1)).contains(&y))
        };
        let sign =
            |a: &Accidental| a.staff == r.staff && !beside(a.view[0], a.view[2]) && (a.view[1]..a.view[3]).contains(&y);
        let mark = known.dynamics.iter().any(|d| d.contains(r.x, r.y));
        !near_head
            && !own.clone().any(stem)
            && !known.accidentals.iter().any(sign)
            && !mark
            && !known.rests.iter().any(|o| o.contains(r.x, r.y))
    };
    doubtful.into_iter().filter(free).collect()
}

/// Drops the blurred rests that were read a second time as the clear accidental of a note.
pub(crate) fn without_signs(rests: &mut Vec<Rest>, signs: &[Accidental]) {
    const CLEAR: f32 = 0.6;
    let is_sign = |r: &Rest, a: &Accidental| a.staff == r.staff && a.score >= CERTAIN && r.contains(a.x, a.y);
    rests.retain(|r| r.manual || r.value <= 2 || r.score >= CLEAR || !signs.iter().any(|a| is_sign(r, a)));
}

/// Drops doubtful and blurred rests that are broken sharps of a key signature. They would confirm each other in several staves.
pub(crate) fn without_key_signs(rests: &mut Vec<Rest>, signs: &[Accidental]) {
    const CLEAR: f32 = 0.6;
    let vague = |r: &Rest| r.doubtful || r.value > 2 && r.score < CLEAR;
    rests.retain(|r| r.manual || !vague(r) || !signs.iter().any(|a| a.contains(r.x, r.y)));
}

/// Drops the dashes right above or below noteheads: the note is to be held for its full length. A staccato dot can stand between.
pub(crate) fn without_dashes(rests: &mut Vec<Rest>, heads: &[NoteHead], staves: &[CleanStaff]) {
    /// Vertical distance of the centers in staff spacings.
    const MAX_DISTANCE: f32 = 1.7;
    const MAX_ABOVE_DOT: f32 = 2.6;
    const DOT: Range<f32> = 0.15..0.55;
    rests.retain(|r| {
        let staff = &staves[r.staff];
        let s = staff.staff.spacing_at(r.x);
        let near = |h: &NoteHead| (h.x - r.x).abs() < 0.5 * s && (h.y - r.y).abs() < MAX_DISTANCE * s;
        // Inside of the staff, rests of one voice can be close to the notes of the other one.
        let dash = r.value <= 2 && r.step.abs() >= 4 && !r.manual;
        let over_dot = |h: &NoteHead| {
            let (s, x) = (staff.spacing, r.view.0);
            let distance = (h.view.1 - r.view.1).abs();
            if (h.view.0 - x).abs() >= 0.5 * s || distance >= MAX_ABOVE_DOT * s {
                return false;
            }
            let is_dot = |c: &Component| {
                let shaped = DOT.contains(&(c.width() / s)) && DOT.contains(&(c.height() / s));
                let (from, to) = (h.view.1.min(r.view.1), h.view.1.max(r.view.1));
                shaped && (c.center().0 - x).abs() < 0.4 * s && c.top > from && c.bottom < to
            };
            all_components(staff).iter().any(is_dot)
        };
        !dash || !heads.iter().any(|h| h.staff == r.staff && (near(h) || over_dot(h)))
    });
}

/// Whole and half rests written by hand: flat blocks that hang from a staff line or lie on it, with sloping sides.
fn written_blocks(staff: &CleanStaff) -> impl Iterator<Item = Rest> {
    const WIDTH: Range<f32> = 0.9..1.6;
    const HEIGHT: Range<f32> = 0.3..0.65;
    const MIN_FILLED: f32 = 0.74;
    /// Distance from the middle of the line, and the least distance from the line on the other side.
    const MAX_GAP: f32 = 0.28;
    let s = staff.spacing;
    let block = |c: &Component| {
        let (x, y) = c.center();
        let shaped = WIDTH.contains(&(c.width() / s)) && HEIGHT.contains(&(c.height() / s)) && c.filled() >= MIN_FILLED;
        // Every second step is a line.
        let near = |edge: f32| {
            (-2..=2)
                .map(|k| 2 * k)
                .find(|&k| (staff.step_y(k) - edge).abs() <= MAX_GAP * s)
        };
        let (value, step) = match (near(c.top), near(c.bottom)) {
            (None, Some(line)) => (2, line),
            (Some(line), None) => (1, line),
            _ => return None,
        };
        let page = staff.geometry.to_page(x, y);
        let zoom = staff.staff.spacing_at(page.0) / s;
        shaped.then_some(Rest {
            staff: 0,
            measure: 0,
            step,
            value,
            dots: 0,
            dot: None,
            triplet: false,
            x: page.0,
            y: page.1,
            half_width: c.width() / 2.0 * zoom,
            half_height: c.height() / 2.0 * zoom,
            view: (x, y),
            view_half_width: c.width() / 2.0,
            score: 1.0,
            cue: false,
            doubtful: false,
            manual: false,
        })
    };
    let all = components(staff, staff.step_y(6)..staff.step_y(-6));
    // The line between the digits of a time signature looks the same.
    let digits = |c: &Component| {
        let near = |gap: f32, o: &Component| {
            let common = o.right.min(c.right) - o.left.max(c.left);
            (0.0..1.1 * s).contains(&gap) && o.height() > 0.6 * s && common > 0.25 * c.width()
        };
        all.iter().any(|o| near(c.top - o.bottom, o)) && all.iter().any(|o| near(o.top - c.bottom, o))
    };
    let rests: Vec<Rest> = all.iter().filter(|c| !digits(c)).filter_map(block).collect();
    rests.into_iter()
}

/// Whole and half rests of a second voice far outside the staff, on a ledger line of their own: some prints make them
/// narrower than those in the staff.
fn narrow_blocks(staff: &CleanStaff) -> Vec<Rest> {
    const LINE: Range<f32> = 1.2..2.8;
    const HEIGHT: Range<f32> = 0.35..0.85;
    const BLOCK: Range<f32> = 0.5..1.0;
    const MIN_BLOCK_HEIGHT: f32 = 0.22;
    /// Dirt on the other side of the line
    const MAX_OTHER_SIDE: f32 = 0.1;
    const MAX_ASIDE: f32 = 0.2;
    const MIN_FILLED: f32 = 0.85;
    const MIN_LINE: f32 = 0.6;
    let s = staff.spacing;
    let rest = |c: &Component| {
        if !LINE.contains(&(c.width() / s)) || !HEIGHT.contains(&(c.height() / s)) {
            return None;
        }
        // Rows of the block are much shorter than those of the line, and in one piece.
        let rows: Vec<(usize, usize, usize)> = (c.top as usize..c.bottom as usize)
            .map(|y| c.extent(y).map(|(from, to)| (y, from, to)))
            .collect::<Option<_>>()?;
        let width = |r: &(usize, usize, usize)| (r.2 - r.1) as f32;
        let is_line = |r: &(usize, usize, usize)| width(r) >= 0.8 * c.width();
        let (from, to) = (rows.iter().position(is_line)?, rows.iter().rposition(is_line)? + 1);
        let line = &rows[from..to];
        let above = from > rows.len() - to;
        let (block, other) = if above {
            (&rows[..from], &rows[to..])
        } else {
            (&rows[to..], &rows[..from])
        };
        let (first, last) = (block.first()?, block.last()?);
        let (top, bottom) = (first.0 as f32, last.0 as f32 + 1.0);
        let middle_of_line = line.iter().map(|r| r.0 as f32 + 0.5).sum::<f32>() / line.len() as f32;
        let widths: Vec<f32> = block.iter().map(width).collect();
        let mean = widths.iter().sum::<f32>() / widths.len() as f32;
        let x = block.iter().map(|r| (r.1 + r.2) as f32 / 2.0).sum::<f32>() / block.len() as f32;
        let filled = |part: &[(usize, usize, usize)]| {
            let own = c.rows.iter().filter(|r| part.iter().any(|p| p.0 == r.0));
            own.map(width).sum::<f32>() / part.iter().map(width).sum::<f32>()
        };
        // The open ends of a small tie are no line.
        let filled = filled(block).min(filled(line));
        let shaped = other.len() as f32 <= MAX_OTHER_SIDE * s
            && bottom - top >= MIN_BLOCK_HEIGHT * s
            && BLOCK.contains(&(mean / s))
            && (x - c.center().0).abs() <= MAX_ASIDE * s
            && filled >= MIN_FILLED;
        if !shaped {
            return None;
        }
        let near = |k: &i32| (staff.step_y(*k) - middle_of_line).abs() <= 0.3 * s;
        let step = (-7..=7i32).map(|k| 2 * k).filter(|k| k.abs() >= 8).find(near)?;
        // The ledger lines between it and the staff
        let is_ledger = |k: i32| {
            let y = staff.step_y(k) as i32;
            let reach = (0.2 * s) as i32;
            let rows = (y - reach).max(0) as usize..=(y + reach).min(staff.cover.height() as i32 - 1) as usize;
            let columns = (x - 0.6 * s) as usize..((x + 0.6 * s) as usize).min(staff.cover.width());
            let darkest = |x: usize| rows.clone().map(|y| staff.cover.at(x, y)).fold(0.0, f32::max);
            let count = columns.len().max(1) as f32;
            columns.map(darkest).sum::<f32>() / count >= MIN_LINE
        };
        if !(6..step.abs()).step_by(2).all(|k| is_ledger(k * step.signum())) {
            return None;
        }
        let y = (top + bottom) / 2.0;
        let page = staff.geometry.to_page(x, y);
        let zoom = staff.staff.spacing_at(page.0) / s;
        Some(Rest {
            staff: 0,
            measure: 0,
            step,
            value: if above { 2 } else { 1 },
            dots: 0,
            dot: None,
            triplet: false,
            x: page.0,
            y: page.1,
            half_width: mean / 2.0 * zoom,
            half_height: (bottom - top) / 2.0 * zoom,
            view: (x, y),
            view_half_width: mean / 2.0,
            score: filled.min(1.0),
            cue: false,
            doubtful: false,
            manual: false,
        })
    };
    all_components(staff).iter().filter_map(rest).collect()
}

/// Rests of all staves, sorted by staff and from left to right. `old`: with the shapes of old prints, where the quarter
/// rest is a mirrored eighth rest.
pub fn detect_rests(staves: &[CleanStaff], barlines: &[Barline], old: bool) -> Vec<Rest> {
    let symbols = VALUES.map(|v| {
        let (origin, rows) = match v {
            1 => (glyphs::REST_WHOLE.0, &glyphs::REST_WHOLE.1[..]),
            2 => (glyphs::REST_HALF.0, &glyphs::REST_HALF.1[..]),
            4 if old => (glyphs::OLD_REST_QUARTER.0, &glyphs::OLD_REST_QUARTER.1[..]),
            8 if old => (glyphs::OLD_REST_EIGHTH.0, &glyphs::OLD_REST_EIGHTH.1[..]),
            16 if old => (glyphs::OLD_REST_16TH.0, &glyphs::OLD_REST_16TH.1[..]),
            4 => (glyphs::REST_QUARTER.0, &glyphs::REST_QUARTER.1[..]),
            8 => (glyphs::REST_EIGHTH.0, &glyphs::REST_EIGHTH.1[..]),
            _ => (glyphs::REST_16TH.0, &glyphs::REST_16TH.1[..]),
        };
        Symbol {
            origin,
            rows,
            open: false,
            ends: true,
            min: if v <= 2 { MIN_PALE_BLOCK } else { MIN_DOUBTFUL },
            // A sixteenth rest contains an eighth rest.
            bonus: if v == 16 { 0.3 } else { 0.0 },
            floats: v > 2,
        }
    });
    let shapes = Shapes::new(&symbols);
    // The stroke of a sixteenth rest goes on beyond each of its two hooks.
    let hook = Shapes::new(&[Symbol {
        ends: false,
        ..symbols[3]
    }]);
    let mut out: Vec<Rest> = Vec::new();
    let bars = |i: usize| -> Vec<Barline> { barlines.iter().filter(|b| b.staff == i).copied().collect() };
    let find = |(i, staff): (usize, &CleanStaff)| shapes::find(staff, &shapes, (-REACH..=REACH).step_by(2), &bars(i));
    let mut found: Vec<Vec<Match>> = staves.iter().enumerate().map(find).collect();
    let without_notes = |found: &mut Vec<Vec<Match>>| {
        for (staff, found) in staves.iter().zip(found).filter(|_| old) {
            found.retain(|m| VALUES[m.symbol] != 4 || !goes_on_below(staff, m));
        }
    };
    // They must not be taken for the usual shape of a rest either.
    without_notes(&mut found);
    for group in of_same_size(staves) {
        find_alike(staves, &group, &bars, old, &mut found);
    }
    without_notes(&mut found);
    for (i, (staff, found)) in staves.iter().zip(found).enumerate() {
        let mut all: Option<Vec<Component>> = None;
        // Small photos are blurred, but there nothing else has the right height.
        let at_home = |m: &Match| staff.is_coarse() && m.step == 0 && is_alone(staff, m);
        if staff.written {
            out.extend(written_blocks(staff).map(|b| Rest {
                staff: i,
                measure: measure_index(barlines, i, b.x),
                ..b
            }));
        }
        for m in found.into_iter().filter(|m| VALUES[m.symbol] > 2 || !staff.written) {
            if VALUES[m.symbol] <= 2 {
                // Blurred blocks fit less well, but keep their corners. Ties do not have any.
                let corner = match m.score {
                    // The corners of small photos are ragged.
                    _ if staff.staff.spacing_at(m.x) < COARSE => 0.3,
                    ..MIN_CLEAR_BLOCK => 0.78,
                    _ => 0.6,
                };
                let clear = m.score >= MIN_BLOCK && is_block(staff, &m, corner);
                let pale = VALUES[m.symbol] == 1 && m.step == 2 && is_block(staff, &m, 0.3) && is_alone(staff, &m);
                // Blurred half rests of small staves only count if the measure needs them.
                let small_half = VALUES[m.symbol] == 2
                    && m.step == 0
                    && !old
                    && staff.is_small()
                    && m.score >= MIN_SMALL_HALF
                    && is_block(staff, &m, 0.3);
                // The rest of a lower voice below the staff, where nothing else has clean corners, except for ties in small
                // photos.
                let below = VALUES[m.symbol] == 1 && m.step == -4 && m.score >= MIN_BLOCK_BELOW;
                let below = below && !staff.is_coarse() && is_block(staff, &m, 0.78);
                // Above the staff on a line of its own, where nothing else touches it, even a badly blurred one is clear.
                let on_line = m.step >= 6 && !old && m.score >= MIN_BLOCK && !staff.is_coarse();
                let on_line = on_line && hangs(staff, &m) == Some(true) && is_block(staff, &m, 0.45);
                let on_line = on_line && is_whole_block(staff, &m);
                if !clear && !pale && !small_half && !below && !on_line
                    || m.step.abs() > 4 && is_dash(&m, all.get_or_insert_with(|| all_components(staff)), staff.spacing)
                {
                    continue;
                }
            }
            let value = if VALUES[m.symbol] <= 2 && m.step.abs() > 4 {
                hangs(staff, &m).map_or(VALUES[m.symbol], |hangs| if hangs { 1 } else { 2 })
            } else if VALUES[m.symbol] == 8 && !old && is_lower_hook(staff, &hook, &m) {
                16
            } else {
                VALUES[m.symbol]
            };
            // Far from the staff, letters look like them.
            let far = VALUES[m.symbol] >= 8 && m.step.abs() >= 8 && !old && !staff.written;
            if far && !is_whole(&m, all.get_or_insert_with(|| all_components(staff)), staff.spacing) {
                continue;
            }
            let view = (m.x, m.y + (m.below - m.above) / 2.0);
            // Before the staff, there are only brackets and names.
            if view.0 < staff.spacing {
                continue;
            }
            let min_shape = if at_home(&m) { MIN_COARSE_SHAPE } else { MIN_SHAPE };
            let page = m.to_page(staff);
            let (x, y) = staff.geometry.to_page(view.0, view.1);
            out.push(Rest {
                staff: i,
                measure: measure_index(barlines, i, x),
                step: m.step,
                value,
                dots: 0,
                dot: None,
                triplet: false,
                x,
                y,
                half_width: page.half_width,
                half_height: (page.above + page.below) / 2.0,
                view,
                view_half_width: m.half_width,
                score: m.score,
                cue: m.small,
                doubtful: value > 2 && m.score < min_shape || value == 2 && m.score < MIN_CLEAR_BLOCK,
                manual: false,
            });
        }
    }
    if !old {
        for (i, staff) in staves.iter().enumerate().filter(|(_, v)| !v.written && !v.is_coarse()) {
            for rest in narrow_blocks(staff) {
                let near =
                    |r: &Rest| r.staff == i && (r.view.0 - rest.view.0).hypot(r.view.1 - rest.view.1) < staff.spacing;
                if !out.iter().any(near) {
                    out.push(Rest {
                        staff: i,
                        measure: measure_index(barlines, i, rest.x),
                        ..rest
                    });
                }
            }
        }
    }
    out.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.x.total_cmp(&b.x)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accidentals::AccidentalKind;
    use crate::corrections::Joint;
    use crate::drawing::{Drawing, SPACING};
    use crate::heads::{CUE_SIZE, detect_heads};

    #[test]
    fn dot_of_a_torn_eighth_rest_below_a_whole_one() {
        let whole = |x: f32| {
            let mut page = Drawing::staff();
            let (origin, rows) = glyphs::REST_EIGHTH;
            page.symbol((origin, &rows), x, 0, 1.0);
            page.views().remove(0)
        };
        let torn = |stroke: bool| {
            let mut page = Drawing::staff();
            page.small_blot(698.0, page.y(1), 0.65);
            if stroke {
                page.line((702.0, page.y(0)), (698.0, page.y(-3)), 3.0);
            }
            page.views().remove(0)
        };
        let systems = System::from_joints(&[Joint::System]);
        let found = |views: [CleanStaff; 2]| {
            let rests = detect_rests(&views, &[], false);
            let own = torn_eighths(&rests, &systems, &views, &[]);
            own.iter()
                .map(|r| (r.staff, r.step, r.value, r.doubtful))
                .collect::<Vec<_>>()
        };
        assert_eq!(found([whole(700.0), torn(false)]), [(1, 0, 8, true)]);
        assert_eq!(found([whole(700.0), torn(true)]), []);
        assert_eq!(found([whole(800.0), torn(false)]), []);
    }

    #[test]
    fn eighth_rest_far_below_a_note() {
        let mut page = Drawing::staff();
        let (origin, rows) = glyphs::REST_EIGHTH;
        page.symbol((origin, &rows), 400.0, 0, 1.0);
        page.symbol((origin, &rows), 700.0, -12, 1.0);
        page.head(700.0, 5, 1.0);
        page.stem(700.0, 5, 1.0, page.y(-2));
        let views = page.views();
        let mut heads = detect_heads(&views, &Known::default());
        let mut far = |value: u32| {
            heads.iter_mut().for_each(|h| h.value = value);
            let mut rests = detect_rests(&views, &[], false);
            rests.retain(|r| r.x > 600.0);
            assert_eq!(
                rests.iter().map(|r| (r.step, r.cue, r.doubtful)).collect::<Vec<_>>(),
                [(-12, false, true)]
            );
            confirm_below_notes(&mut rests, &heads, &views);
            rests[0].doubtful
        };
        assert_eq!([far(8), far(4)], [false, true]);
    }

    #[test]
    fn half_rests_confirm_each_other() {
        let mut page = Drawing::staff();
        let y = page.y(0);
        page.line((693.0, y - 5.0), (707.0, y - 5.0), 9.0);
        let views = page.views();
        let own = detect_rests(&views, &[], false)[0];
        let at = |staff: usize, dx: f32| Rest {
            staff,
            x: own.x + dx,
            doubtful: true,
            ..own
        };
        let staves: Vec<Staff> = (0..3).map(|_| views[0].staff.clone()).collect();
        let doubtful = |mut rests: Vec<Rest>| -> Vec<bool> {
            let systems = System::from_joints(&[Joint::System, Joint::Separate]);
            confirm_together(&mut rests, &systems, &staves);
            rests.iter().map(|r| r.doubtful).collect()
        };
        assert_eq!(doubtful(vec![at(0, 0.0), at(1, 4.0)]), [false, false]);
        assert_eq!(doubtful(vec![at(0, 0.0), at(1, 40.0)]), [true, true]);
        // In another system
        assert_eq!(doubtful(vec![at(1, 0.0), at(2, 0.0)]), [true, true]);
    }

    #[test]
    fn clear_rest_confirms_a_pale_one_of_the_same_kind() {
        let mut page = Drawing::staff();
        let (origin, rows) = glyphs::REST_EIGHTH;
        page.symbol((origin, &rows), 700.0, 0, 1.0);
        let views = page.views();
        let own = detect_rests(&views, &[], false)[0];
        let staves: Vec<Staff> = (0..2).map(|_| views[0].staff.clone()).collect();
        let mut note = Drawing::staff();
        note.head(700.0, 1, 1.0);
        note.stem(700.0, 1, 1.0, note.y(8));
        let heads = detect_heads(&note.views(), &Known::default());
        assert_eq!(heads.len(), 1);
        let at_note = |heads: &[NoteHead], value: u32, dx: f32, pale: bool| {
            let other = Rest {
                staff: 1,
                value,
                x: own.x + dx,
                doubtful: pale,
                ..own
            };
            let mut rests = vec![Rest { doubtful: true, ..own }, other];
            confirm_small(&mut rests, heads, &System::from_joints(&[Joint::System]), &staves);
            rests[0].doubtful
        };
        let doubtful = |value: u32, dx: f32, pale: bool| at_note(&[], value, dx, pale);
        assert!(!doubtful(8, 4.0, false));
        assert!(at_note(&heads, 8, 4.0, false));
        assert!(doubtful(8, 4.0, true));
        assert!(doubtful(8, 40.0, false));
        assert!(doubtful(4, 4.0, false));
    }

    #[test]
    fn broken_sharp_of_a_key_signature_is_no_doubtful_rest() {
        let mut page = Drawing::staff();
        let (origin, rows) = glyphs::REST_QUARTER;
        page.symbol((origin, &rows), 700.0, 0, 1.0);
        let own = detect_rests(&page.views(), &[], false)[0];
        let sign = |x: f32| Accidental {
            staff: 0,
            step: 0,
            kind: AccidentalKind::Sharp,
            x,
            y: own.y,
            half_width: 8.0,
            above: 20.0,
            below: 20.0,
            view: [0.0; 4],
            score: 0.6,
            manual: false,
        };
        let left = |doubtful: bool, score: f32, x: f32| {
            let mut rests = vec![Rest { doubtful, score, ..own }];
            without_key_signs(&mut rests, &[sign(x)]);
            rests.len()
        };
        let beside = own.x + 30.0;
        assert_eq!([left(true, 0.9, own.x), left(true, 0.9, beside)], [0, 1]);
        assert_eq!([left(false, 0.9, own.x), left(false, 0.4, own.x)], [1, 0]);
    }

    #[test]
    fn half_rest_with_a_dot_close_to_it() {
        // A half rest between two notes with more ink beside it
        let found = |beside: &dyn Fn(&mut Drawing, f32, f32)| {
            let mut page = Drawing::staff();
            let y = page.y(0) - 5.0;
            page.line((693.0, y), (707.0, y), 9.0);
            beside(&mut page, 711.5, y);
            let rests = detect_rests(&page.views(), &[], false);
            rests.iter().map(|r| (r.value, r.step)).collect::<Vec<_>>()
        };
        assert_eq!(found(&|_, _, _| ()), [(2, 0)]);
        // Width of the gap
        for gap in [3.0, 5.0, 7.0] {
            assert_eq!(
                found(&|page, x, y| page.line((x + gap + 4.0, y), (x + gap + 4.0, y), 8.0)),
                [(2, 0)],
                "{gap}"
            );
        }
        // A beam or tie that goes on
        assert_eq!(found(&|page, x, y| page.line((x + 3.0, y), (x + 30.0, y), 6.0)), []);
        // The stem of the next note, which goes past the block
        for (from, to) in [(10.0, -60.0), (-10.0, 60.0)] {
            let stem = |page: &mut Drawing, x: f32, y: f32| page.line((x + 6.0, y + from), (x + 6.0, y + to), 3.0);
            assert_eq!(found(&stem), [], "{to}");
        }
    }

    #[test]
    fn gray_half_rest_between_notes() {
        let found = |middle: u8, ends: u8| {
            let mut page = Drawing::staff();
            let y = page.y(0) - 5.0;
            for x in [655.0, 745.0] {
                page.head(x, 1, 1.0);
                page.stem(x, 1, 1.0, page.y(-6));
            }
            page.pale(ends, |page| page.line((693.0, y), (707.0, y), 9.0));
            page.pale(middle, |page| page.line((700.0, y), (700.0, y), 9.0));
            let rests = detect_rests(&page.views(), &[], false);
            rests.iter().any(|r| r.value == 2 && !r.doubtful)
        };
        assert!(found(0, 0));
        for gray in [45, 70, 90] {
            assert!(found(gray, gray), "{gray}");
        }
        // The ends of a tie are paler than its middle.
        assert!(!found(0, 140));
    }

    #[test]
    fn rests_found_before_the_pores_were_filled() {
        let mut page = Drawing::staff();
        let (origin, rows) = glyphs::REST_EIGHTH;
        for x in [400.0, 700.0] {
            page.symbol((origin, &rows), x, 0, 1.0);
        }
        let views = page.views();
        let own = detect_rests(&views, &[], false);
        assert_eq!(own.len(), 2);
        let added = |now: Vec<Rest>| {
            let mut rests = now;
            add_first(&own, &[], &views, &mut rests);
            rests.sort_by(|a, b| a.x.total_cmp(&b.x));
            rests.iter().map(|r| (r.value, r.doubtful)).collect::<Vec<_>>()
        };
        let clear = [(8, false); 2];
        assert_eq!(added(vec![]), clear);
        assert_eq!(added(vec![own[0]]), clear);
        // At the same place, a clear one is better than a doubtful one, but no other.
        let quarter = |doubtful: bool| Rest {
            value: 4,
            doubtful,
            ..own[0]
        };
        assert_eq!(added(vec![quarter(true)]), clear);
        assert_eq!(added(vec![quarter(false)]), [(4, false), (8, false)]);
        // Larger ones have no notches.
        let mut rests = Vec::new();
        add_first(&[quarter(false)], &[], &views, &mut rests);
        assert!(rests.is_empty());
    }

    #[test]
    fn stem_of_a_note_goes_on_below_an_old_quarter_rest() {
        let (origin, rows) = glyphs::OLD_REST_QUARTER;
        let mut page = Drawing::staff();
        page.symbol((origin, &rows), 300.0, 0, 1.0);
        page.head(1000.0, 1, 1.0);
        let (x, y) = (990.0, page.y(1));
        page.pale(80, |page| {
            page.line((x, y - 0.6 * SPACING), (x, y + 3.0 * SPACING), 2.0)
        });
        let rests = detect_rests(&page.views(), &[], true);
        assert_eq!((rests.len(), rests[0].value), (1, 4));
        assert!((rests[0].x - 300.0).abs() < 3.0);
    }

    #[test]
    fn two_hooks_on_one_stroke_are_a_sixteenth_rest() {
        let (origin, rows) = glyphs::REST_EIGHTH;
        let found = |steps: &[i32]| {
            let mut page = Drawing::staff();
            for &step in steps {
                page.symbol((origin, &rows), 700.0 + 0.13 * step as f32 * SPACING, step, 1.0);
            }
            let rests = detect_rests(&page.views(), &[], false);
            rests.iter().map(|r| r.value).collect::<Vec<_>>()
        };
        assert_eq!(found(&[0]), [8]);
        assert_eq!(found(&[0, 2]), [16]);
    }

    #[test]
    fn small_eighth_rest_between_the_usual_heights() {
        let (origin, rows) = glyphs::REST_EIGHTH;
        let found = |low: f32| {
            let mut page = Drawing::staff();
            // As thick as in most prints
            for dx in [0.0, 1.0, 2.0] {
                page.symbol((origin, &rows), 300.0 + dx, 0, 1.0);
                let shift = low * glyphs::PER_SPACE_FINE / 0.7;
                page.symbol((origin - shift, &rows), 700.0 + dx, -7, 0.7);
            }
            let rests = detect_rests(&page.views(), &[], false);
            let own = rests.iter().filter(|r| r.x > 600.0);
            own.map(|r| (r.value, r.cue)).collect::<Vec<_>>()
        };
        for low in [0.0, 0.1, 0.2, 0.25, 0.3, 0.4] {
            assert_eq!(found(low), [(8, true)], "{low}");
        }
    }

    #[test]
    fn rest_below_the_staff_that_goes_on_is_a_letter() {
        let (origin, rows) = glyphs::REST_EIGHTH;
        let found = |stroke: &[(f32, f32)]| {
            let mut page = Drawing::staff();
            // As thick as in most prints
            for dx in [0.0, 1.0, 2.0] {
                page.symbol((origin, &rows), 300.0 + dx, 0, 1.0);
                page.symbol((origin, &rows), 700.0 + dx, -8, 1.0);
            }
            let at = |(dx, dy): (f32, f32)| (701.0 + dx * SPACING, page.y(-8) + dy * SPACING);
            let points: Vec<_> = stroke.iter().map(|&p| at(p)).collect();
            points.windows(2).for_each(|w| page.line(w[0], w[1], 3.0));
            let rests = detect_rests(&page.views(), &[], false);
            rests.iter().filter(|r| r.x > 600.0).count()
        };
        assert_eq!(found(&[]), 1);
        assert_eq!(found(&[(-0.1, 0.9), (-0.4, 1.8), (-1.0, 1.9)]), 0);
        assert_eq!(found(&[(0.3, -0.5), (0.8, -0.9), (1.2, -0.6)]), 0);
    }

    #[test]
    fn pale_places_are_no_small_rests() {
        let (origin, rows) = glyphs::REST_EIGHTH;
        let found = |gray: u8| {
            let mut page = Drawing::staff();
            // As thick as in most prints
            for dx in [0.0, 1.0, 2.0] {
                page.symbol((origin, &rows), 300.0 + dx, 0, 1.0);
                page.pale_symbol((origin, &rows), 700.0 + dx, -7, 0.7, gray);
            }
            detect_rests(&page.views(), &[], false).len()
        };
        assert_eq!([0, 200].map(found), [2, 1]);
    }

    #[test]
    fn quarter_rest_at_any_height_above_a_small_note() {
        let (origin, rows) = glyphs::REST_QUARTER;
        let found = |low: f32| {
            let mut page = Drawing::staff();
            page.symbol((origin, &rows), 300.0, 0, 1.0);
            page.symbol((origin - low * glyphs::PER_SPACE_FINE, &rows), 700.0, 8, 1.0);
            let rests = detect_rests(&page.views(), &[], false);
            let own = rests.iter().filter(|r| r.x > 600.0);
            own.map(|r| (r.value, r.cue, r.doubtful)).collect::<Vec<_>>()
        };
        for low in [0.0, 0.1, 0.2, 0.25, 0.3, 0.4] {
            assert_eq!(found(low), [(4, false, false)], "{low}");
        }
    }

    #[test]
    fn most_usual_rest_of_a_page() {
        let (origin, rows) = glyphs::REST_QUARTER;
        let mut page = Drawing::staff();
        let columns = [200.0, 350.0, 500.0, 650.0];
        for x in columns {
            page.symbol((origin, &rows), x, 0, 1.0);
        }
        // The first one is damaged.
        page.blot(200.0 + 0.4 * SPACING, page.y(2));
        let views = page.views();
        let shape = |x: f32| {
            let (x, y) = views[0].geometry.from_page(x, page.y(0));
            let s = views[0].spacing;
            let place = Match {
                symbol: 2,
                step: 0,
                x,
                y,
                half_width: 0.6 * s,
                above: 1.4 * s,
                below: 1.4 * s,
                score: 0.9,
                ink: 0.9,
                small: false,
            };
            (0, place)
        };
        let own = columns.map(shape);
        assert!(most_usual(&views, &own).unwrap().1.x > own[0].1.x);
        assert!(most_usual(&views, &own[..2]).is_none());
    }

    #[test]
    fn whole_note_right_below_a_rest() {
        let mut page = Drawing::staff();
        let (origin, rows) = glyphs::REST_QUARTER;
        page.symbol((origin, &rows), 700.0, 4, 1.0);
        let views = page.views();
        let rests = detect_rests(&views, &[], false);
        assert_eq!(rests.len(), 1);
        let free = |stem: Option<StemDirection>, below: f32| {
            let mut page = Drawing::staff();
            page.head(700.0, 0, 1.0);
            page.stem(700.0, 0, 1.0, page.y(7));
            let mut head = detect_heads(&page.views(), &Known::default()).remove(0);
            head.stem = stem;
            head.tip = None;
            head.view = (rests[0].view.0, rests[0].view.1 + below * views[0].spacing);
            free_doubtful(rests.clone(), &[head], &Known::default(), &views).len() == 1
        };
        assert!(free(None, 1.6));
        assert!(!free(None, 1.0));
        assert!(!free(Some(StemDirection::Up), 1.6));
    }

    #[test]
    fn dash_above_a_staccato_dot() {
        let mut page = Drawing::staff();
        let (origin, rows) = glyphs::REST_QUARTER;
        page.symbol((origin, &rows), 700.0, 8, 1.0);
        let rest = detect_rests(&page.views(), &[], false).remove(0);
        let left = |dot: bool, step: i32| {
            let mut page = Drawing::staff();
            page.head(700.0, 4, 1.0);
            page.stem(700.0, 4, 1.0, page.y(-3));
            if dot {
                page.small_blot(700.0, page.y(6), 0.3);
            }
            let views = page.views();
            let heads = detect_heads(&views, &Known::default());
            let y = page.y(step);
            let mut rests = vec![Rest {
                value: 1,
                step,
                y,
                view: (views[0].geometry.from_page(700.0, y).0, views[0].step_y(step)),
                ..rest
            }];
            without_dashes(&mut rests, &heads, &views);
            rests.len()
        };
        assert_eq!([left(true, 8), left(false, 8), left(true, 10)], [0, 1, 1]);
    }

    #[test]
    fn quarter_rest_right_above_a_small_note_is_certain() {
        let mut page = Drawing::staff();
        let (origin, rows) = glyphs::REST_QUARTER;
        page.symbol((origin, &rows), 700.0, 8, 1.0);
        for x in [300.0, 380.0, 460.0, 700.0] {
            page.head(x, -1, CUE_SIZE);
            page.stem(x, -1, CUE_SIZE, page.y(4));
        }
        let views = page.views();
        let heads = detect_heads(&views, &Known::default());
        let rest = detect_rests(&views, &[], false)
            .into_iter()
            .find(|r| r.x > 600.0)
            .unwrap();
        let doubtful = |shift: f32, value: u32| {
            let view = (rest.view.0 + shift * views[0].spacing, rest.view.1);
            let mut rests = [Rest {
                view,
                value,
                doubtful: true,
                ..rest
            }];
            confirm_above_small_notes(&mut rests, &heads, &views);
            rests[0].doubtful
        };
        assert_eq!(
            [doubtful(0.0, 4), doubtful(2.0, 4), doubtful(0.0, 8)],
            [false, true, true]
        );
    }

    #[test]
    fn words_below_small_rests_and_ink_beside_them() {
        let alone = |lines: &[(f32, f32)]| {
            let mut page = Drawing::staff();
            let y = page.y(-9);
            for (dx, dy) in lines {
                let (x, y) = (700.0 + dx * SPACING, y + dy * SPACING);
                page.line((x - 3.0, y), (x + 3.0, y), 10.0);
            }
            let views = page.views();
            let ((x, y), s) = (views[0].geometry.from_page(700.0, y), views[0].spacing);
            let place = Match {
                symbol: 3,
                step: -9,
                x,
                y,
                half_width: 0.35 * s,
                above: 0.6 * s,
                below: 0.8 * s,
                score: 0.85,
                ink: 0.85,
                small: true,
            };
            has_free_sides(&views[0], &place)
        };
        assert!(alone(&[]) && alone(&[(0.0, 1.1), (0.0, -0.9)]));
        assert!(!alone(&[(-0.6, 0.0)]) && !alone(&[(0.6, 0.0)]));
    }

    #[test]
    fn small_rests_have_a_margin() {
        let margin = |lines: &[f32]| {
            let mut page = Drawing::staff();
            let (origin, rows) = glyphs::REST_EIGHTH;
            page.symbol((origin, &rows), 700.0, -9, 0.7);
            let y = page.y(-9);
            for x in lines {
                page.line((700.0 + x * SPACING, y - 12.0), (700.0 + x * SPACING, y + 12.0), 3.0);
            }
            let views = page.views();
            let ((x, y), s) = (views[0].geometry.from_page(700.0, y), views[0].spacing);
            let place = Match {
                symbol: 3,
                ink: 1.0,
                small: true,
                step: -9,
                x,
                y,
                score: 1.0,
                half_width: 0.35 * s,
                above: 0.6 * s,
                below: 0.8 * s,
            };
            has_margin(&views[0], &place)
        };
        assert!(margin(&[]) && margin(&[1.2]));
        assert!(!margin(&[0.6]) && !margin(&[-0.6]));
    }

    #[test]
    fn small_staves_have_their_own_rests() {
        let shape = (glyphs::REST_EIGHTH.0, &glyphs::REST_EIGHTH.1[..]);
        let (mut large, mut small) = (Drawing::staff(), Drawing::staff());
        large.symbol(shape, 700.0, 0, 1.0);
        // Other proportions than in the large staff, and more and more ink
        for (x, width) in [(400.0, 2.0), (700.0, 4.0), (1000.0, 6.0)] {
            small.symbol(shape, x, 0, 0.8);
            let y = small.y(0);
            small.line((x, y - 8.0), (x, y + 8.0), width);
        }
        let views: Vec<CleanStaff> = large.views().into_iter().chain(small.views_with(12.0)).collect();
        let rests = detect_rests(&views, &[], false);
        let found = |staff: usize| {
            rests
                .iter()
                .filter(|r| r.staff == staff && r.value == 8 && !r.doubtful)
                .count()
        };
        assert_eq!((found(0), found(1)), (1, 3));
    }

    #[test]
    fn a_thick_line_goes_on_beside_a_half_rest() {
        const BLURRED: u8 = 40;
        let found = |gray: u8, beside: f32| {
            let mut page = Drawing::staff();
            let y = page.y(0);
            page.pale(gray, |page| {
                page.line((700.0 - 7.0, y - 5.0), (700.0 + 7.0, y - 5.0), 9.0)
            });
            // Every third point of the row below the line
            for k in 0..(beside * SPACING / 3.0) as i32 {
                for x in [715.0 + 3.0 * k as f32, 685.0 - 3.0 * k as f32] {
                    page.line((x, y + 3.0), (x, y + 3.0), 1.0);
                }
            }
            let rests = detect_rests(&page.views(), &[], false);
            rests.iter().map(|r| (r.value, r.step)).collect::<Vec<_>>()
        };
        // The corners of a blurred one are a little paler.
        for gray in [0, BLURRED] {
            assert_eq!(found(gray, 0.0), [(2, 0)]);
            assert_eq!(found(gray, 20.0), [(2, 0)]);
            // The thin ends of a tie
            assert!(found(gray, 0.9).is_empty());
        }
    }

    #[test]
    fn whole_rest_that_begins_at_the_upper_edge_of_its_line() {
        let found = |step: i32| {
            let mut page = Drawing::staff();
            let y = page.y(step) + 2.5;
            page.line((694.0, y), (706.0, y), 11.0);
            let rests = detect_rests(&page.views(), &[], false);
            rests.iter().map(|r| (r.value, r.step)).collect::<Vec<_>>()
        };
        assert_eq!(found(4), [(1, 4)]);
        assert_eq!(found(2), [(1, 2)]);
        // The middle of a short tie, which ends less abruptly
        let mut page = Drawing::staff();
        let top = page.y(0) - 2.0;
        for x in -14..=14 {
            let height = 8.0 * (1.0 - (x as f32 / 14.0).powi(4));
            page.line((700.0 + x as f32, top), (700.0 + x as f32, top + height), 1.0);
        }
        assert!(detect_rests(&page.views(), &[], false).is_empty());
        // Less clear, like the middle of a short tie
        let mut page = Drawing::staff();
        let y = page.y(2) + 2.0;
        page.line((698.0, y), (702.0, y), 11.0);
        assert!(detect_rests(&page.views(), &[], false).is_empty());
    }

    #[test]
    fn blurred_whole_rest_on_a_line_of_its_own() {
        // Half its width at the top and at the bottom
        let found = |top: f32, bottom: f32| {
            let mut page = Drawing::staff();
            for k in 0..10 {
                let (half, y) = (top + (bottom - top) * k as f32 / 9.0, page.y(8) + 3.0 + k as f32);
                page.line((700.0 - half, y), (700.0 + half, y), 1.0);
            }
            let rests = detect_rests(&page.views(), &[], false);
            rests.iter().map(|r| (r.value, r.step)).collect::<Vec<_>>()
        };
        assert_eq!(found(15.0, 8.5), [(1, 8)]);
        // Pointed like the end of a tie
        assert_eq!(found(16.0, 6.0), []);
    }

    #[test]
    fn slur_at_the_last_line_of_a_small_photo_is_no_rest() {
        let mut page = Drawing::staff();
        let at = |k: i32| {
            let u = k as f32 / 20.0;
            (700.0 + 17.0 * u, 8.0 * (1.0 - u * u) - 6.0 * u.min(0.0).powi(2))
        };
        let y = page.y(-4);
        for (a, b) in (-20..20).map(|k| (at(k), at(k + 1))) {
            page.line((a.0, y + a.1), (b.0, y + b.1), 4.0);
        }
        let rests = detect_rests(&page.small_views(), &[], false);
        assert!(rests.is_empty(), "{rests:?}");
    }

    #[test]
    fn blurred_whole_rest_below_the_staff() {
        let found = |step: i32, dark: f32| {
            let mut page = Drawing::staff();
            let y = page.y(step);
            let block = |page: &mut Drawing, half: f32, last: i32| {
                for k in 1..=last {
                    page.line((700.0 - half, y + k as f32), (700.0 + half, y + k as f32), 1.0);
                }
            };
            page.pale(130, |page| block(page, 14.0, 11));
            block(&mut page, dark, 7);
            let rests = detect_rests(&page.views(), &[], false);
            rests.iter().map(|r| (r.value, r.step)).collect::<Vec<_>>()
        };
        assert_eq!(found(-4, 9.0), [(1, -4)]);
        assert_eq!(found(-4, 8.0), [(1, -4)]);
        assert_eq!(found(0, 8.0), []);
    }

    fn quarter() -> (f32, &'static [&'static str]) {
        (glyphs::REST_QUARTER.0, &glyphs::REST_QUARTER.1[..])
    }

    /// Quarter rests with strokes at these distances and of these widths: value and whether each is doubtful
    fn smeared(places: &[(f32, f32)], spacing: f32) -> Vec<(u32, bool)> {
        let mut page = Drawing::staff();
        for (k, &(dx, width)) in places.iter().enumerate() {
            let x = 300.0 + 200.0 * k as f32;
            page.symbol(quarter(), x, 0, 1.0);
            if width > 0.0 {
                page.line((x + dx, page.y(2)), (x + dx, page.y(-2)), width);
            }
        }
        let rests = detect_rests(&page.views_with(spacing), &[], false);
        rests.iter().map(|r| (r.value, r.doubtful)).collect()
    }

    #[test]
    fn blurred_quarter_rests_of_small_staves() {
        let places = [(0.0, 0.0), (9.0, 5.0)];
        assert_eq!(smeared(&places, 11.4), [(4, false), (4, false)]);
        assert_eq!(smeared(&places, SPACING), [(4, false), (4, true)]);
        // It stays doubtful if it is even less clear.
        assert_eq!(smeared(&[(0.0, 0.0), (9.0, 7.0)], 11.4), [(4, false), (4, true)]);
    }

    #[test]
    fn blurred_rest_is_the_natural_of_a_note() {
        use crate::accidentals::{AccidentalKind, detect_accidentals, drawing};
        let page = |symbol: (f32, &'static [&'static str])| {
            let mut page = Drawing::staff();
            page.symbol(symbol, 700.0, 0, 1.0);
            page.views()
        };
        let first = detect_rests(&page(quarter()), &[], false).remove(0);
        let second = detect_accidentals(&page(drawing(AccidentalKind::Natural)), &[], false).remove(0);
        let count = |rest: f32, sign: f32, x: f32| {
            let mut rests = vec![Rest { score: rest, ..first }];
            without_signs(
                &mut rests,
                &[Accidental {
                    score: sign,
                    x,
                    ..second
                }],
            );
            rests.len()
        };
        assert_eq!(count(0.5, 0.45, second.x), 0);
        assert_eq!(count(0.8, 0.45, second.x), 1);
        assert_eq!(count(0.5, 0.35, second.x), 1);
        assert_eq!(count(0.5, 0.45, second.x + 40.0), 1);
    }

    #[test]
    fn several_unusual_quarter_rests_prove_each_other() {
        let unusual = (-11.0, 6.0);
        assert_eq!(smeared(&[unusual; 2], SPACING), [(4, true); 2]);
        assert_eq!(smeared(&[unusual; 3], SPACING), [(4, false); 3]);
    }

    #[test]
    fn chords_that_look_alike_are_no_rests() {
        let mut page = Drawing::staff();
        for k in 0..5 {
            let x = 300.0 + 100.0 * k as f32;
            for step in [-3, -1, 1] {
                page.head(x, step, 1.0);
            }
            page.stem(x, -3, 1.0, page.y(8));
        }
        let rests = detect_rests(&page.views(), &[], false);
        assert!(rests.iter().all(|r| r.doubtful));
        let view = &page.views()[0];
        let at = |x: f32, half: f32| Match {
            symbol: 2,
            step: 0,
            x: view.geometry.from_page(x, page.y(0)).0,
            y: view.step_y(0),
            half_width: half,
            above: 28.0,
            below: 28.0,
            score: 0.4,
            ink: 0.5,
            small: false,
        };
        assert!(has_head(view, &at(300.0, 8.0)));
        let mut page = Drawing::staff();
        page.symbol(quarter(), 300.0, 0, 1.0);
        assert!(!has_head(&page.views()[0], &at(300.0, 8.0)));
    }

    #[test]
    fn head_with_a_tilted_stem_is_no_eighth_rest_in_a_small_photo() {
        let mut page = Drawing::staff();
        let (origin, rows) = glyphs::REST_EIGHTH;
        for x in [300.0, 1000.0] {
            page.symbol((origin, &rows), x, 0, 1.0);
        }
        page.small_blot(600.0, page.y(1), 0.9);
        page.line((606.0, page.y(1)), (600.0, page.y(-3)), 3.0);
        let rests = detect_rests(&page.small_views(), &[], false);
        assert_eq!(rests.iter().map(|r| r.value).collect::<Vec<_>>(), [8, 8]);
    }

    #[test]
    fn half_rests_that_lost_their_ends_in_small_staves() {
        let found = |spacing: f32, width: f32| {
            let mut page = Drawing::staff();
            let (y, side) = (page.y(0) - 5.0, width / 2.0 - 4.5);
            page.line((700.0 - side, y), (700.0 + side, y), 9.0);
            let rests = detect_rests(&page.views_with(spacing), &[], false);
            rests.iter().map(|r| (r.value, r.doubtful)).collect::<Vec<_>>()
        };
        assert_eq!(found(11.4, 20.0), [(2, false)]);
        assert_eq!(found(11.4, 14.0), [(2, true)]);
        assert_eq!(found(SPACING, 14.0), []);
        assert_eq!(found(11.4, 10.0), []);
    }
}

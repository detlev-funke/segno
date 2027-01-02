//! Brackets above the measures that are only played in some repetitions, with their numbers.

use crate::barlines::{Barline, measure_index};
use crate::letters::{Letter, chord_fonts, fonts};
use crate::margin::{Blob, INK, Margin, Picture};
use crate::signatures::Clef;
use crate::symbols::CleanStaff;
use crate::systems::System;
use crate::words::{Vocabulary, Words};
use serde::{Deserialize, Serialize};

/// Bracket above a line. One that goes on in the next line has a part in each of them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ending {
    /// The staff below it.
    pub staff: usize,
    /// In which repetitions it is played, in ascending order.
    pub numbers: Vec<u32>,
    /// Both ends of the line on the page.
    pub from: (f32, f32),
    pub to: (f32, f32),
    /// First and last measure (index within the staff).
    pub first: usize,
    pub last: usize,
    /// It begins here, and does not go on from the line before.
    pub begins: bool,
    /// It has a hook at its right end.
    pub closed: bool,
    pub score: f32,
    /// Set by hand, see [`crate::corrections`].
    pub manual: bool,
    /// Place of the numbers: center on the page, half width and half height.
    pub(crate) label: [f32; 4],
}

impl Ending {
    pub fn middle(&self) -> (f32, f32) {
        ((self.from.0 + self.to.0) / 2.0, (self.from.1 + self.to.1) / 2.0)
    }
}

/// Length of a hook in staff spacings.
const HOOK: (f32, f32) = (0.6, 3.8);
/// The same for one that goes down to the staff
const MAX_TO_STAFF: f32 = 5.2;
/// So far do the numbers reach behind the hook.
const REACH: f32 = 9.0;

/// Everything above the staves that could be a bracket, from top to bottom: with numbers and a hook at the left, or a
/// line that could go on from the one before. The measures are not known yet.
pub(crate) fn find_brackets(margins: &[Margin], views: &[CleanStaff], clefs: &[Clef]) -> Vec<Ending> {
    let shapes = Shapes::new();
    let mut out = Vec::new();
    for m in margins {
        for line in lines(m) {
            let numbers = line.left.and_then(|_| line.numbers(m, &shapes));
            let begins = numbers.is_some();
            // Without a hook, only one at the beginning of the staff can go on from the line before.
            if !begins && line.x0 > clefs[m.staff].end + 6.0 * m.spacing {
                continue;
            }
            let start = Blob {
                x0: line.x0 as usize,
                x1: line.x0 as usize,
                y0: line.y as usize,
                y1: line.y as usize,
            };
            let (numbers, score, label) = numbers.unwrap_or((Vec::new(), 1.0, start));
            let (u0, v0) = m.to_page(views, label.x0 as f32, label.y0 as f32);
            let (u1, v1) = m.to_page(views, label.x1 as f32, label.y1 as f32);
            out.push(Ending {
                staff: m.staff,
                numbers,
                from: m.to_page(views, line.x0, line.y),
                to: m.to_page(views, line.x1, line.y),
                first: 0,
                last: 0,
                begins,
                closed: line.right.is_some(),
                score,
                manual: false,
                label: [(u0 + u1) / 2.0, (v0 + v1) / 2.0, (u1 - u0) / 2.0, (v1 - v0) / 2.0],
            });
        }
    }
    out
}

/// Those of the brackets that fit the barlines, one above each measure.
pub(crate) fn choose_brackets(
    found: &[Ending],
    views: &[CleanStaff],
    systems: &[System],
    barlines: &[Barline],
) -> Vec<Ending> {
    let mut out: Vec<Ending> = Vec::new();
    for (index, system) in systems.iter().enumerate() {
        // Is a bracket still open at the end of the line before?
        let open = out.last().filter(|e| {
            let staff = &views[e.staff].staff;
            !e.closed
                && index > 0
                && systems[index - 1].staves.contains(&e.staff)
                && e.to.0 > staff.x1 - 2.0 * staff.spacing_at(staff.x1)
        });
        let open = open.map(|e| e.numbers.clone());
        let mut own: Vec<Ending> = Vec::new();
        for e in found.iter().filter(|e| system.staves.contains(&e.staff)) {
            // The line before can be on another page.
            if !e.begins && open.is_none() && !(index == 0 && e.closed) {
                continue;
            }
            let mut new = e.clone();
            if !e.begins {
                new.numbers = open.clone().unwrap_or_default();
            }
            new.assign(views, barlines);
            if new.is_at_barlines(views, barlines) && !own.iter().any(|o| o.first <= new.last && new.first <= o.last) {
                own.push(new);
            }
        }
        own.sort_by(|a, b| a.from.0.total_cmp(&b.from.0));
        out.extend(own);
    }
    out
}

impl Ending {
    /// Finds the measures between the ends of the line.
    pub(crate) fn assign(&mut self, views: &[CleanStaff], barlines: &[Barline]) {
        // The hooks stand about where the barlines are.
        let inside = 1.5 * views[self.staff].staff.spacing_at(self.from.0);
        let (from, to) = (self.from.0 + inside, self.to.0 - inside);
        self.first = measure_index(barlines, self.staff, from);
        self.last = measure_index(barlines, self.staff, to.max(from));
    }

    /// Do both ends stand at barlines, or at the ends of the staff?
    fn is_at_barlines(&self, views: &[CleanStaff], barlines: &[Barline]) -> bool {
        const NEAR: f32 = 2.0;
        let staff = &views[self.staff].staff;
        let s = staff.spacing_at(self.from.0);
        let bars = || barlines.iter().filter(|b| b.staff == self.staff);
        let begins = self.first == 0 || bars().any(|b| (b.x - self.from.0).abs() < NEAR * s);
        let ends = self.to.0 > staff.x1 - NEAR * s || bars().any(|b| (b.x - self.to.0).abs() < NEAR * s);
        begins && ends
    }
}

/// Long horizontal line with the lengths of its hooks.
#[derive(Debug)]
struct Line {
    x0: f32,
    x1: f32,
    y: f32,
    /// Its lowest row above the numbers: in a photo, a line can be oblique.
    low: f32,
    left: Option<f32>,
    right: Option<f32>,
}

/// Thin horizontal lines in the margin.
fn lines(m: &Margin) -> Vec<Line> {
    const MIN_LENGTH: f32 = 4.0;
    const GAP: f32 = 0.4;
    const PALE: f32 = 0.2;
    /// Largest distance of the hooks of two brackets beside each other
    const BESIDE: f32 = 0.9;
    let s = m.spacing;
    let mut out: Vec<Line> = Vec::new();
    let mut used = vec![false; m.width * m.height];
    let dark = |x: i32, y: i32| m.at(x, y) >= INK;
    for x in 0..m.width as i32 {
        for y in 0..m.height as i32 {
            // Left end of a line that was not followed yet
            if !dark(x, y)
                || used[y as usize * m.width + x as usize]
                || dark(x - 1, y)
                || dark(x - 1, y - 1)
                || dark(x - 1, y + 1)
            {
                continue;
            }
            let (mut end, mut row, mut rows, mut thick, mut n) = (x, y, y as f32, 0, 1);
            let mut path = vec![(x, y)];
            let mut u = x + 1;
            while u < m.width as i32 && u - end <= (GAP * s) as i32 {
                let near = [row, row - 1, row + 1];
                // In a photo, a thin line that was clear so far can become pale.
                let pale = || {
                    let best = near.into_iter().max_by(|&a, &b| m.at(u, a).total_cmp(&m.at(u, b)));
                    best.filter(|&v| m.at(u, v) >= PALE)
                };
                if let Some(v) = near.into_iter().find(|&v| dark(u, v)).or_else(pale) {
                    (end, row) = (u, v);
                    path.push((u, v));
                    rows += v as f32;
                    n += 1;
                    // Beams and letters are higher than a line.
                    let high = (1..=(0.35 * s) as i32).all(|d| dark(u, v - d))
                        || (1..=(0.35 * s) as i32).all(|d| dark(u, v + d));
                    thick += high as i32;
                    for w in [v - 1, v, v + 1] {
                        if (0..m.height as i32).contains(&w) {
                            used[w as usize * m.width + u as usize] = true;
                        }
                    }
                }
                u += 1;
            }
            if ((end - x) as f32) < MIN_LENGTH * s || 5 * thick > n || !is_free(m, &path) || is_bowed(&path, s) {
                continue;
            }
            let y = rows / n as f32;
            // In a photo, the line can rise or fall by more than the thickness of a stroke.
            let row_at = |u: i32| path[path.partition_point(|p| p.0 < u).min(path.len() - 1)].1;
            // Two brackets beside each other can touch.
            let reach = (0.6 * s) as i32;
            let between = (x + reach..end - reach).filter(|&u| hook(m, u, row_at(u), 0).is_some());
            let mut start = (x, hook(m, x, row_at(x), reach / 2));
            for u in between.chain([end]) {
                let found = if u == end {
                    hook(m, u, row, reach / 2)
                } else {
                    hook(m, u, row_at(u), 0)
                };
                let long = (u - start.0) as f32 >= MIN_LENGTH * s;
                if !long && u != end && start.1.is_some() && (u - start.0) as f32 > BESIDE * s {
                    // The stem of a "1" that touches the line looks like a hook.
                    continue;
                }
                if long || u == end {
                    let above = path
                        .iter()
                        .filter(|p| (start.0..=start.0 + (REACH * s) as i32).contains(&p.0));
                    out.push(Line {
                        x0: start.0 as f32,
                        x1: u as f32 + 1.0,
                        y,
                        low: above.map(|p| p.1 as f32).fold(y, f32::max),
                        left: start.1,
                        right: found,
                    });
                }
                start = (u, found);
            }
        }
    }
    // The same line can be found from several beginnings.
    out.sort_by(|a, b| (b.x1 - b.x0).total_cmp(&(a.x1 - a.x0)));
    let mut kept: Vec<Line> = Vec::new();
    for line in out {
        let same = |o: &Line| (o.y - line.y).abs() < 0.5 * s && o.x0 < line.x1 - 0.5 * s && line.x0 < o.x1 - 0.5 * s;
        if !kept.iter().any(same) {
            kept.push(line);
        }
    }
    kept
}

/// Is the paper right above the line almost white? A staff has more lines.
fn is_free(m: &Margin, path: &[(i32, i32)]) -> bool {
    const MAX_INK: f32 = 0.2;
    let s = m.spacing;
    let share = |from: f32, to: f32| {
        let dark = |&&(x, y): &&(i32, i32)| (y + (from * s) as i32..=y + (to * s) as i32).any(|v| m.at(x, v) >= INK);
        path.iter().filter(dark).count() as f32 / path.len() as f32
    };
    // At its upper edge, the lowest line of the staff above can reach into the margin.
    let below_staff = !m.is_cut && path.iter().map(|p| p.1 as f32).sum::<f32>() < 0.5 * s * path.len() as f32;
    share(-0.9, -0.35) < MAX_INK && share(0.35, 0.6) < 0.5 && !below_staff
}

/// Is it the upper part of a slur?
fn is_bowed(path: &[(i32, i32)], s: f32) -> bool {
    /// For a short and for a long line, which a curved page can bend a little
    const MAX_BOW: (f32, f32) = (0.2, 0.3);
    const LONG: f32 = 20.0;
    let max = if path.len() as f32 > LONG * s {
        MAX_BOW.1
    } else {
        MAX_BOW.0
    };
    let third = path.len() / 3;
    let mean = |part: &[(i32, i32)]| part.iter().map(|p| p.1 as f32).sum::<f32>() / part.len().max(1) as f32;
    let outer = (mean(&path[..third]) + mean(&path[path.len() - third..])) / 2.0;
    outer - mean(&path[third..path.len() - third]) > max * s
}

/// Length of a stroke that goes down from a line, at most `reach` beside `x`, in staff spacings.
fn hook(m: &Margin, x: i32, y: i32, reach: i32) -> Option<f32> {
    let s = m.spacing;
    let length = |u: i32| {
        let dark = |x: i32, v: i32| (-1..=1).any(|d| m.at(x + d, v) >= INK);
        let (mut end, mut rows, mut v) = (y, 0, y);
        while v - end <= (0.15 * s) as i32 + 1 && v < m.height as i32 {
            if dark(u, v) {
                end = v;
                rows += 1;
            }
            v += 1;
        }
        // A digit is no straight, thin stroke.
        let aside = |d: i32| (y + 3..=end).filter(|&v| dark(u + d, v)).count() as f32;
        let side = (0.35 * s) as i32;
        let height = (end + 1 - y) as f32;
        let thin = aside(-side).min(aside(side)) <= 0.3 * height;
        if thin && rows as f32 >= 0.85 * height {
            (height / s, end + 2 >= m.height as i32)
        } else {
            (0.0, false)
        }
    };
    let best = (x - reach..=x + reach)
        .map(length)
        .fold((0.0, false), |a, b| if b.0 > a.0 { b } else { a });
    let max = if best.1 { MAX_TO_STAFF } else { HOOK.1 };
    // One that goes on up is a barline or a stem.
    let up = (x - reach..=x + reach).any(|u| (1..=(0.6 * s) as i32).all(|d| m.at(u, y - d) >= INK));
    (!up && (HOOK.0..=max).contains(&best.0)).then_some(best.0)
}

struct Shapes {
    /// The digits 1 to 9 in several fonts
    digits: Vec<(u32, Picture)>,
    /// Numbers with the signs between them
    texts: Vocabulary<Vec<u32>>,
}

impl Shapes {
    fn new() -> Self {
        /// Signs between two numbers and behind the last one
        const STYLES: [(&str, &str); 6] = [(".", "."), ("./", "."), (".,", "."), (".-", "."), (",", ""), ("-", "")];
        const MOST: u32 = 5;
        let digit = |l: &Letter| Some((l.char.to_digit(10).filter(|&d| d > 0)?, Picture::of_letter(l)));
        let digits = chord_fonts().iter().flatten().filter_map(digit).collect();
        let mut texts: Vec<(String, Vec<u32>)> = Vec::new();
        for first in 1..=9u32 {
            texts.push((format!("{first}."), vec![first]));
            texts.push((format!("{first}"), vec![first]));
            for last in first + 1..=(first + MOST - 1).min(9) {
                for (between, end) in STYLES {
                    let all: Vec<u32> = (first..=last).collect();
                    // A dash stands for the ones between.
                    let shown = if between.contains('-') {
                        vec![first, last]
                    } else {
                        all.clone()
                    };
                    let shown: Vec<String> = shown.iter().map(u32::to_string).collect();
                    texts.push((shown.join(between) + end, all));
                }
            }
        }
        // The fonts for chord symbols have no punctuation.
        let marks = fonts().swap_remove(0);
        let marks: Vec<Letter> = marks.into_iter().filter(|l| ".,-".contains(l.char)).collect();
        let with_marks = chord_fonts()
            .into_iter()
            .map(|f| f.into_iter().chain(marks.clone()).collect());
        Self {
            digits,
            texts: Vocabulary::new(with_marks, &texts),
        }
    }
}

impl Line {
    /// The numbers behind the left hook, and how well they fit.
    fn numbers(&self, m: &Margin, shapes: &Shapes) -> Option<(Vec<u32>, f32, Blob)> {
        const MIN_LIKENESS: f32 = 0.6;
        /// Digits in bold old fonts resemble the shapes less, but only one of them.
        const MIN_CLEAR: (f32, f32) = (0.5, 0.1);
        const MIN_CLEAR_HEIGHT: f32 = 1.3;
        /// Height of a digit in staff spacings
        const HEIGHT: (f32, f32) = (0.7, 2.4);
        const GAP: f32 = 1.6;
        let s = m.spacing;
        let depth = self.left.unwrap_or(HOOK.1);
        let mut end = self.x0 + 0.5 * s;
        let mut out: Vec<u32> = Vec::new();
        let mut score = 1.0f32;
        let mut label: Option<Blob> = None;
        // Everything that belongs to the text, and whether all of it was read
        let (mut text, mut complete) = (Vec::new(), true);
        // The line and the hook can touch the numbers.
        let window = Blob {
            x0: (self.x0 + 0.2 * s) as usize,
            x1: (self.x0 + REACH * s) as usize,
            y0: (self.low + 0.2 * s) as usize,
            y1: (self.low + (depth + 1.0) * s) as usize,
        };
        for b in whole_digits(m.blobs_in(window), HEIGHT.1 * s, s) {
            // Dots and commas are smaller than the number before them.
            let height = label.map_or(HEIGHT.0 * s, |l| 0.6 * l.height());
            let rest = b.x0 == window.x0 && b.width() < 0.35 * s || b.y0 == window.y0 && b.height() < 0.35 * s;
            if rest || b.x0 as f32 > end + GAP * s || b.height() > HEIGHT.1 * s {
                continue;
            }
            if b.height() < height {
                end = end.max(b.x1 as f32);
                text.push(b);
                continue;
            }
            let digit = read(m, &without_period(m, &b), &shapes.digits).filter(|d| {
                let clear = d.1 >= MIN_CLEAR.0 && d.2 >= MIN_CLEAR.1 && b.height() >= MIN_CLEAR_HEIGHT * s;
                (d.1 >= MIN_LIKENESS || clear) && out.last().is_none_or(|&l| l < d.0)
            });
            end = b.x1 as f32;
            text.push(b);
            let Some((digit, likeness, _)) = digit else {
                complete = false;
                continue;
            };
            if !complete {
                continue;
            }
            out.push(digit);
            score = score.min(likeness);
            label = Some(label.map_or(b, |l| l.with(b)));
        }
        let all = text.iter().copied().reduce(Blob::with)?;
        // In the next line, "(1)" says which bracket goes on.
        let closed = |l: Blob| text.iter().any(|b| b.x0 >= l.x1 && is_parenthesis(&l, b, s));
        if !complete && label.is_some_and(closed) {
            return None;
        }
        if !complete {
            // A stroke between the digits often touches them, so the text is read as a whole.
            let words = Words::new(&text)?;
            if let Some((numbers, score)) = shapes.texts.read_thoroughly(m, &words) {
                return Some((numbers, score, all));
            }
            if let Some((numbers, score)) = in_a_row(m, &words.letters, shapes, MIN_LIKENESS) {
                return Some((numbers, score, all));
            }
        }
        // Not all of it could be read.
        let score = if complete { score } else { 0.5 * score };
        label.map(|label| (out, score, label))
    }
}

/// A digit without the period that touches it in a blurred print
fn without_period(m: &Margin, b: &Blob) -> Blob {
    /// Compared with the height of the digit
    const HIGH: f32 = 0.3;
    const WIDE: std::ops::Range<f32> = 0.1..0.35;
    let low = b.y1 - (HIGH * b.height()) as usize;
    let is_low = |x: &usize| !(b.y0..low).any(|y| m.at(*x as i32, y as i32) >= INK);
    let width = (b.x0..b.x1).rev().take_while(is_low).count();
    let x1 = if WIDE.contains(&(width as f32 / b.height())) {
        b.x1 - width
    } else {
        b.x1
    };
    Blob { x1, ..*b }
}

/// Is it the closing one behind this digit? It is narrow and reaches further up or down.
fn is_parenthesis(digit: &Blob, b: &Blob, s: f32) -> bool {
    const MAX_WIDTH: f32 = 0.8;
    const MAX_GAP: f32 = 0.3;
    const HIGHER: f32 = 1.2;
    let near = b.x0 as f32 - (digit.x1 as f32) < MAX_GAP * s;
    let around = b.y0 <= digit.y0 && b.y1 > digit.y1 + (0.2 * digit.height()) as usize;
    near && around && b.width() < MAX_WIDTH * s && b.height() >= HIGHER * digit.height()
}

/// The thin strokes of old digits are often broken: joins pieces that lie on top of each other, up to a height.
fn whole_digits(mut blobs: Vec<Blob>, high: f32, s: f32) -> Vec<Blob> {
    const GAP: f32 = 0.3;
    const MIN_WIDTH: f32 = 0.35;
    let belong = |a: &Blob, b: &Blob| {
        let common = a.x1.min(b.x1) as f32 - a.x0.max(b.x0) as f32;
        let gap = b.y0 as f32 - a.y1 as f32;
        a.width().min(b.width()) >= MIN_WIDTH * s
            && common >= 0.6 * a.width().max(b.width())
            && gap <= GAP * s
            && gap > -0.5 * a.height().min(b.height())
            && a.with(*b).height() <= high
    };
    while let Some((i, j)) = (0..blobs.len())
        .flat_map(|i| (0..blobs.len()).map(move |j| (i, j)))
        .find(|&(i, j)| i != j && belong(&blobs[i], &blobs[j]))
    {
        blobs[i] = blobs[i].with(blobs[j]);
        blobs.remove(j);
    }
    blobs.sort_by_key(|b| b.x0);
    blobs
}

/// Numbers that follow each other, with exactly one sign that is no number between two of them: "3./4./5." where the
/// period touches the stroke
fn in_a_row(m: &Margin, letters: &[Blob], shapes: &Shapes, min: f32) -> Option<(Vec<u32>, f32)> {
    let high = letters.iter().map(Blob::height).fold(0.0, f32::max);
    let large: Vec<&Blob> = letters.iter().filter(|b| b.height() > 0.6 * high).collect();
    if large.len() < 3 || large.len().is_multiple_of(2) {
        return None;
    }
    let numbers: Option<Vec<(u32, f32, f32)>> = large.iter().step_by(2).map(|b| read(m, b, &shapes.digits)).collect();
    let numbers = numbers?;
    let follow = numbers.windows(2).all(|w| w[1].0 == w[0].0 + 1);
    let score = numbers.iter().map(|n| n.1).fold(1.0, f32::min);
    (follow && score >= min).then(|| (numbers.iter().map(|n| n.0).collect(), score))
}

/// The digit that is most similar, how much, and how far it is ahead of all others.
fn read(m: &Margin, b: &Blob, digits: &[(u32, Picture)]) -> Option<(u32, f32, f32)> {
    let own = m.picture(b);
    let like: Vec<(u32, f32)> = digits
        .iter()
        .filter(|(_, d)| (0.6..1.7).contains(&(own.ratio / d.ratio)))
        .map(|(n, d)| (*n, own.likeness(d)))
        .collect();
    let best = like.iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
    let others = like.iter().filter(|o| o.0 != best.0).map(|o| o.1);
    Some((best.0, best.1, best.1 - others.fold(0.0, f32::max)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::{Drawing, SPACING};

    /// Both ends and the width
    type Pen = ((f32, f32), (f32, f32), f32);

    /// Lines above the staff with their numbers. The digits are drawn from strokes, relative to the hook in staff spacings.
    fn numbers(oblique: f32, strokes: &[Pen]) -> Vec<(Option<Vec<u32>>, f32, f32)> {
        let mut page = Drawing::staff();
        let (x, y) = (300.0, page.y(4) - 3.5 * SPACING);
        page.line((x, y + oblique), (x + 700.0, y), 3.0);
        page.line((x, y + oblique), (x, y + oblique + 2.0 * SPACING), 3.0);
        for &(a, b, width) in strokes {
            let place = |p: (f32, f32)| (x + p.0 * SPACING, y + oblique + p.1 * SPACING);
            page.line(place(a), place(b), width);
        }
        let views = page.views();
        let margin = Margin::above(&page.level(), &views, 0).unwrap();
        let shapes = Shapes::new();
        let all = lines(&margin).into_iter().filter(|l| l.left.is_some());
        let mut all: Vec<_> = all
            .map(|l| (l.numbers(&margin, &shapes).map(|n| n.0), l.x0, l.x1))
            .collect();
        all.sort_by(|a, b| a.1.total_cmp(&b.1));
        all
    }

    #[test]
    fn digit_that_touches_the_line() {
        // Its stem looks like a hook.
        let one = [
            ((1.3, 0.0), (1.3, 1.75), 7.0),
            ((1.2, 0.1), (0.85, 0.7), 3.0),
            ((0.9, 1.75), (1.7, 1.75), 3.0),
        ];
        for oblique in [0.0, 6.0] {
            let found = numbers(oblique, &one);
            assert_eq!(found.len(), 1);
            assert!(
                found[0].0 == Some(vec![1]) && found[0].2 - found[0].1 > 650.0,
                "{found:?}"
            );
        }
    }

    #[test]
    fn two_brackets_that_touch() {
        // The hooks of the first one's end and of the second one stand beside each other.
        let hooks = [350.0, 350.0 + 0.6 * SPACING].map(|x| ((x / SPACING, 0.0), (x / SPACING, 2.0), 3.0));
        let found = numbers(0.0, &hooks);
        let ends: Vec<(f32, f32)> = found.iter().map(|f| (f.1, f.2)).collect();
        assert_eq!(found.len(), 2, "{found:?}");
        let width = ends[1].1 - ends[0].0;
        assert!(ends[1].0 - ends[0].1 > 0.01 * width, "{ends:?}");
    }

    #[test]
    fn period_that_touches_a_digit() {
        let mut m = Margin::above(&Drawing::staff().level(), &Drawing::staff().views(), 0).unwrap();
        m.ink.fill(0.0);
        let digit = |m: &mut Margin, x0: usize, x1: usize, y0: usize| {
            for y in y0..90 {
                (x0..x1).for_each(|x| m.ink[y * m.width + x] = 1.0);
            }
        };
        digit(&mut m, 100, 124, 54);
        digit(&mut m, 124, 131, 84);
        let b = m.blobs_in(Blob {
            x0: 90,
            x1: 150,
            y0: 40,
            y1: 95,
        })[0];
        assert_eq!((b.x1, without_period(&m, &b).x1), (131, 124));
        // The foot of a 2 is higher.
        digit(&mut m, 124, 131, 74);
        assert_eq!(without_period(&m, &b).x1, 131);
    }

    #[test]
    fn number_in_parentheses_goes_on() {
        let one = Blob {
            x0: 172,
            x1: 194,
            y0: 71,
            y1: 103,
        };
        let behind = |x0, x1, y0, y1| is_parenthesis(&one, &Blob { x0, x1, y0, y1 }, 20.0);
        assert!(behind(195, 208, 70, 112));
        // A period, a slash and another digit
        assert!(!behind(196, 201, 98, 103));
        assert!(!behind(195, 213, 66, 106));
        assert!(!behind(198, 220, 71, 103));
    }

    #[test]
    fn broken_digit() {
        let piece = |y0, y1, x0| Blob {
            x0,
            x1: x0 + 24,
            y0,
            y1,
        };
        // The bow and the foot of a "2", then a period and the hook beside them
        let period = Blob {
            x0: 40,
            x1: 45,
            y0: 30,
            y1: 35,
        };
        let hook = Blob {
            x0: 0,
            x1: 3,
            y0: 0,
            y1: 36,
        };
        let found = whole_digits(vec![hook, piece(0, 23, 10), piece(26, 35, 12), period], 48.0, 20.0);
        assert_eq!(
            found,
            [
                hook,
                Blob {
                    x0: 10,
                    x1: 36,
                    y0: 0,
                    y1: 35
                },
                period
            ]
        );
        // A digit of the fingering further below stays alone.
        assert_eq!(
            whole_digits(vec![piece(0, 30, 10), piece(40, 70, 10)], 48.0, 20.0).len(),
            2
        );
    }

    #[test]
    fn oblique_line_and_slur() {
        let one = [
            ((1.3, 0.5), (1.3, 2.25), 7.0),
            ((1.2, 0.6), (0.85, 1.2), 3.0),
            ((0.9, 2.25), (1.7, 2.25), 3.0),
        ];
        let found = numbers(18.0, &one);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].0 == Some(vec![1]) && found[0].2 - found[0].1 > 650.0,
            "{found:?}"
        );
        let path = |bow: f32| -> Vec<(i32, i32)> {
            let row = |x: i32| 40.0 - bow * (1.0 - (x as f32 / 100.0 - 1.0).powi(2));
            (0..200).map(|x| (x, row(x) as i32)).collect()
        };
        assert!(is_bowed(&path(1.0 * SPACING), SPACING) && !is_bowed(&path(0.2 * SPACING), SPACING));
    }

    #[test]
    fn long_hook_and_line_of_the_staff_above() {
        let views = Drawing::staff().views();
        let read = |row: usize, depth: f32, is_cut: bool| {
            let (width, height) = (1000, 200);
            let mut ink = vec![0.0; width * height];
            (300..900).for_each(|x| (row..row + 3).for_each(|y| ink[y * width + x] = 1.0));
            (row..row + (depth * SPACING) as usize).for_each(|y| (300..303).for_each(|x| ink[y * width + x] = 1.0));
            let mut margin = Margin::above(&Drawing::staff().level(), &views, 0).unwrap();
            (margin.width, margin.height, margin.ink, margin.is_cut, margin.spacing) =
                (width, height, ink, is_cut, SPACING);
            lines(&margin).iter().filter(|l| l.left.is_some()).count()
        };
        assert_eq!([read(60, 3.7, false), read(4, 2.0, true)], [1, 1]);
        assert_eq!([read(60, 4.0, false), read(4, 2.0, false)], [0, 0]);
        // Down to the staff
        assert_eq!([read(106, 4.7, false), read(100, 4.7, false)], [1, 0]);
    }
}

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
const HOOK: (f32, f32) = (0.6, 3.2);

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
    left: Option<f32>,
    right: Option<f32>,
}

/// Thin horizontal lines in the margin.
fn lines(m: &Margin) -> Vec<Line> {
    const MIN_LENGTH: f32 = 4.0;
    const GAP: f32 = 0.4;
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
            let mut u = x + 1;
            while u < m.width as i32 && u - end <= (GAP * s) as i32 {
                if let Some(v) = [row, row - 1, row + 1].into_iter().find(|&v| dark(u, v)) {
                    (end, row) = (u, v);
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
            if ((end - x) as f32) < MIN_LENGTH * s || 5 * thick > n || !is_free(m, x, end, rows / n as f32) {
                continue;
            }
            let y = rows / n as f32;
            // Two brackets beside each other can touch.
            let reach = (0.6 * s) as i32;
            let between = (x + reach..end - reach).filter(|&u| hook(m, u, y as i32, 0).is_some());
            let mut start = (x, hook(m, x, y as i32, reach / 2));
            for u in between.chain([end]) {
                let found = if u == end {
                    hook(m, u, row, reach / 2)
                } else {
                    hook(m, u, y as i32, 0)
                };
                if (u - start.0) as f32 >= MIN_LENGTH * s || u == end {
                    out.push(Line {
                        x0: start.0 as f32,
                        x1: u as f32 + 1.0,
                        y,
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
fn is_free(m: &Margin, x0: i32, x1: i32, y: f32) -> bool {
    const MAX_INK: f32 = 0.2;
    let s = m.spacing;
    let share = |from: f32, to: f32| {
        let dark = |x: &i32| ((y + from * s) as i32..=(y + to * s) as i32).any(|v| m.at(*x, v) >= INK);
        (x0..x1).filter(dark).count() as f32 / (x1 - x0) as f32
    };
    share(-0.9, -0.35) < MAX_INK && share(0.35, 0.6) < 0.5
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
            height / s
        } else {
            0.0
        }
    };
    let best = (x - reach..=x + reach).map(length).fold(0.0, f32::max);
    // One that goes on up is a barline or a stem.
    let up = (x - reach..=x + reach).any(|u| (1..=(0.6 * s) as i32).all(|d| m.at(u, y - d) >= INK));
    (!up && (HOOK.0..=HOOK.1).contains(&best)).then_some(best)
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
        /// Sizes in staff spacings: height of a digit, and how far they reach
        const HEIGHT: (f32, f32) = (0.7, 2.4);
        const REACH: f32 = 9.0;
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
            y0: (self.y + 0.2 * s) as usize,
            y1: (self.y + (depth + 1.0) * s) as usize,
        };
        for b in m.blobs_in(window) {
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
            let digit =
                read(m, &b, &shapes.digits).filter(|d| d.1 >= MIN_LIKENESS && out.last().is_none_or(|&l| l < d.0));
            end = b.x1 as f32;
            text.push(b);
            let Some((digit, likeness)) = digit else {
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
        if !complete {
            // A stroke between the digits often touches them, so the text is read as a whole.
            let words = Words { all, letters: text };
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

/// Numbers that follow each other, with exactly one sign that is no number between two of them: "3./4./5." where the
/// period touches the stroke
fn in_a_row(m: &Margin, letters: &[Blob], shapes: &Shapes, min: f32) -> Option<(Vec<u32>, f32)> {
    let high = letters.iter().map(Blob::height).fold(0.0, f32::max);
    let large: Vec<&Blob> = letters.iter().filter(|b| b.height() > 0.6 * high).collect();
    if large.len() < 3 || large.len().is_multiple_of(2) {
        return None;
    }
    let numbers: Option<Vec<(u32, f32)>> = large.iter().step_by(2).map(|b| read(m, b, &shapes.digits)).collect();
    let numbers = numbers?;
    let follow = numbers.windows(2).all(|w| w[1].0 == w[0].0 + 1);
    let score = numbers.iter().map(|n| n.1).fold(1.0, f32::min);
    (follow && score >= min).then(|| (numbers.iter().map(|n| n.0).collect(), score))
}

fn read(m: &Margin, b: &Blob, digits: &[(u32, Picture)]) -> Option<(u32, f32)> {
    let own = m.picture(b);
    let like = digits
        .iter()
        .filter(|(_, d)| (0.6..1.7).contains(&(own.ratio / d.ratio)));
    let like = like.map(|(n, d)| (*n, own.likeness(d)));
    like.max_by(|a, b| a.1.total_cmp(&b.1))
}

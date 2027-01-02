//! Lyrics below the staves: finds the lines of text, reads them and assigns the syllables to the notes.
//!
//! Reading takes much longer than everything else, so it uses the symbols as they were recognized. Only the assignment
//! depends on notes that were corrected by hand.

use crate::chords::ChordSymbol;
use crate::corrections::{self, Change, SyllableAt};
use crate::curves::{Curve, CurveKind};
use crate::dynamics::Dynamic;
use crate::heads::{Known, NoteHead, StemDirection};
use crate::letters::{Font, Hit, Line, X_HEIGHT, is_prose_word};
use crate::reading::{
    Again, Print, Typeset, is_hummed, is_known, is_vocalise, is_word, known_pairs, name_strokes, read_prose_rows,
    read_rows, size_fits, split_words, title_print, typical, whole_w,
};
use crate::staff::LINES;
use crate::symbols::{CleanStaff, coverage};
use crate::systems::System;
use crate::verse_numbers::{self, VerseNumber};
use image::GrayImage;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;

/// Straightened strip of paper below a staff, in the coordinates of its view but starting at the row `top`.
pub(crate) struct Strip {
    pub(crate) staff: usize,
    pub(crate) top: f32,
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) ink: Vec<f32>,
    /// Number of the piece that a pixel belongs to, from 1; 0 = none.
    pub(crate) owner: Vec<u32>,
    pub(crate) pieces: Vec<Piece>,
    /// Ink that is as large as letters, but that known symbols seem to cover, with its pixels
    covered: Vec<(Piece, Vec<usize>)>,
    /// The same for those that only a stem covers
    crossed: Vec<(Piece, Vec<usize>)>,
    /// The same for letters that touch a line, without that line
    touching: Vec<(Piece, Vec<usize>)>,
    /// The numbers of those that were found again
    pub(crate) cut: Vec<u32>,
}

/// Connected ink, as columns and rows of the strip; the ends are exclusive.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Piece {
    pub(crate) x0: usize,
    pub(crate) x1: usize,
    pub(crate) y0: usize,
    pub(crate) y1: usize,
    /// Number, see [`Strip::owner`].
    pub(crate) id: u32,
}

impl Piece {
    pub(crate) fn width(&self) -> f32 {
        (self.x1 - self.x0) as f32
    }

    pub(crate) fn height(&self) -> f32 {
        (self.y1 - self.y0) as f32
    }
}

const INK: f32 = 0.45;

/// Is it the sign of a coda? No letter has four holes, one in each quarter, and none is so high above and below the line.
/// `width`: that of the strip
fn is_crossed_ring(area: &[usize], p: &Piece, width: usize, s: f32) -> bool {
    const HEIGHT: Range<f32> = 1.8..3.5;
    const ROUND: Range<f32> = 0.75..1.33;
    /// Least size of a hole compared with the box
    const HOLE: f32 = 0.03;
    if !HEIGHT.contains(&(p.height() / s)) || !ROUND.contains(&(p.width() / p.height())) {
        return false;
    }
    let (w, h) = (p.x1 - p.x0, p.y1 - p.y0);
    // Ink, and white that was counted
    let mut seen = vec![false; w * h];
    area.iter()
        .for_each(|i| seen[(i / width - p.y0) * w + i % width - p.x0] = true);
    // The white that is connected with a pixel, unless it is open
    let mut hole = |from: usize| {
        let (mut open, mut count, mut closed) = (vec![from], 0, true);
        while let Some(i) = open.pop() {
            if std::mem::replace(&mut seen[i], true) {
                continue;
            }
            let (x, y) = (i % w, i / w);
            count += 1;
            if x == 0 || y == 0 || x + 1 == w || y + 1 == h {
                closed = false;
                continue;
            }
            open.extend([i - 1, i + 1, i - w, i + w]);
        }
        closed && count as f32 > HOLE * (w * h) as f32
    };
    let mut quarters = [0; 4];
    for i in 0..w * h {
        if hole(i) {
            quarters[usize::from(i % w > w / 2) + 2 * usize::from(i / w > h / 2)] += 1;
        }
    }
    quarters == [1; 4]
}

impl Strip {
    /// Strip below a staff. `whole`: down to the next staff, even if it is far away.
    fn new(level: &GrayImage, views: &[CleanStaff], staff: usize, whole: bool, taken: &[[f32; 4]]) -> Option<Strip> {
        // Three or four verses fit in between, even if no other staff follows.
        const MAX_HEIGHT: f32 = 13.0;
        let view = &views[staff];
        let (g, s) = (&view.geometry, view.spacing);
        let bottom = g.line_y(LINES - 1);
        let top = bottom + 0.3 * s;
        let next = views.get(staff + 1).map(|n| {
            let ends = [n.staff.x0, (n.staff.x0 + n.staff.x1) / 2.0, n.staff.x1];
            let above = ends.map(|x| g.from_page(x, n.staff.y_at(-2.0, x)).1);
            above.into_iter().fold(f32::MAX, f32::min) - 0.3 * s
        });
        let last = bottom + MAX_HEIGHT * s;
        let end = match next {
            Some(next) if whole => next,
            Some(next) => next.min(last),
            None => last,
        };
        // Letters are at most so high, in staff spacings, also if a `g` touches an `h`.
        const MAX_LETTER: f32 = 3.0;
        Strip::between(level, view, staff, (top, end), taken, MAX_LETTER)
    }

    /// Strip between two heights in the view of a staff. `highest`: letters are at most so high, in staff spacings.
    pub(crate) fn between(
        level: &GrayImage,
        view: &CleanStaff,
        staff: usize,
        (top, end): (f32, f32),
        taken: &[[f32; 4]],
        highest: f32,
    ) -> Option<Strip> {
        let (g, s) = (&view.geometry, view.spacing);
        if end <= top + s {
            return None;
        }
        let height = (end - top) as usize;
        Some(Strip::of_image(
            &g.part(level, top, height),
            staff,
            (top, s),
            taken,
            highest,
        ))
    }

    /// Strip that is straight already. `s`: about the height of the small letters.
    pub(crate) fn of_image(
        image: &GrayImage,
        staff: usize,
        (top, s): (f32, f32),
        taken: &[[f32; 4]],
        highest: f32,
    ) -> Strip {
        let (width, height) = (image.width() as usize, image.height() as usize);
        let mut out = Strip {
            staff,
            top,
            width,
            height,
            ink: coverage(image, s),
            owner: vec![0; width * height],
            pieces: Vec::new(),
            covered: Vec::new(),
            crossed: Vec::new(),
            touching: Vec::new(),
            cut: Vec::new(),
        };
        out.find_pieces(s, taken, highest);
        out
    }

    /// Collects connected ink that can be letters, and erases everything else.
    fn find_pieces(&mut self, s: f32, taken: &[[f32; 4]], highest: f32) {
        /// Height of the box of a stem compared with its width. Those of other symbols are less slender.
        const STEM: f32 = 3.0;
        /// Largest share of a letter that a symbol covers
        const COVERED: f32 = 0.3;
        // Hyphens and dashes, unlike the lines behind words
        let longest = 0.4 * highest;
        let (w, h) = (self.width, self.height);
        // Which pixels a symbol covers, and is it only a stem?
        let mut hidden: Vec<Option<bool>> = vec![None; w * h];
        for &[x0, y0, x1, y1] in taken {
            let row = |y: f32| (y - self.top).clamp(0.0, h as f32) as usize;
            let stem = y1 - y0 > STEM * (x1 - x0);
            for y in row(y0)..row(y1) {
                for h in &mut hidden[y * w + x0.clamp(0.0, w as f32) as usize..y * w + x1.clamp(0.0, w as f32) as usize]
                {
                    *h = Some(stem && *h != Some(false));
                }
            }
        }
        let mut seen = vec![false; w * h];
        for start in 0..w * h {
            if seen[start] || self.ink[start] < INK {
                continue;
            }
            seen[start] = true;
            let mut area = vec![start];
            let mut next = 0;
            let mut p = Piece {
                x0: w,
                x1: 0,
                y0: h,
                y1: 0,
                id: self.pieces.len() as u32 + 1,
            };
            while next < area.len() {
                let (x, y) = (area[next] % w, area[next] / w);
                next += 1;
                p = Piece {
                    x0: p.x0.min(x),
                    x1: p.x1.max(x + 1),
                    y0: p.y0.min(y),
                    y1: p.y1.max(y + 1),
                    id: p.id,
                };
                for v in y.saturating_sub(1)..(y + 2).min(h) {
                    for u in x.saturating_sub(1)..(x + 2).min(w) {
                        let j = v * w + u;
                        if !seen[j] && self.ink[j] >= INK {
                            seen[j] = true;
                            area.push(j);
                        }
                    }
                }
            }
            if is_crossed_ring(&area, &p, w, s) {
                continue;
            }
            for mut area in self.without_bars(area, &p, s) {
                p = self.piece(&area);
                self.cut_line(&mut area, &mut p, s);
                let words = self.without_line_between(area, &p, s);
                let parts = words.into_iter().flat_map(|a| self.cut_lines_apart(a, highest * s, s));
                for area in parts.collect::<Vec<_>>() {
                    let p = self.piece(&area);
                    let covered = |by: &dyn Fn(bool) -> bool| {
                        let count = area.iter().filter(|&&i| hidden[i].is_some_and(by)).count();
                        count as f32 >= COVERED * area.len() as f32
                    };
                    let (width, height) = (p.width() / s, p.height() / s);
                    // Letters can touch each other, but long thin strokes are something else.
                    let letter = height < highest
                        && (width < 6.0 || width < 14.0 && self.strokes(&area, &p, s) as f32 > 0.8 * width)
                        && (width < longest || height > 0.35)
                        && area.len() as f32 > 0.01 * s * s;
                    if letter && !covered(&|_| true) {
                        area.iter().for_each(|&i| self.owner[i] = p.id);
                        self.pieces.push(p);
                    } else if letter && !covered(&|stem| !stem) {
                        self.crossed.push((p, area));
                    } else if letter {
                        self.covered.push((p, area));
                    } else {
                        for area in self.without_line(&area, s) {
                            self.touching.push((self.piece(&area), area));
                        }
                    }
                }
            }
        }
        self.add_edges(1);
    }

    /// The soft edges belong to the letters as well. `first`: number of the first piece without its edges.
    fn add_edges(&mut self, first: u32) {
        let (w, h) = (self.width, self.height);
        let near = |i: usize| {
            let (x, y) = (i % w, i / w);
            let mut around = (y.saturating_sub(1)..(y + 2).min(h))
                .flat_map(|v| (x.saturating_sub(1)..(x + 2).min(w)).map(move |u| v * w + u));
            if self.owner[i] > 0 || self.ink[i] <= 0.0 {
                return self.owner[i];
            }
            around.find(|&j| self.owner[j] >= first).map_or(0, |j| self.owner[j])
        };
        self.owner = (0..w * h).map(near).collect();
    }

    /// Finds letters again that a symbol covers, because a stem that ends just above an `l` seems to go on in it: they stand
    /// on a baseline, directly beside another letter, or they are wider than a stem. `x`: height of the small letters.
    fn uncover(&mut self, baselines: &[f32], x: f32) {
        /// Largest gap between two letters, in x-heights
        const NEAR: f32 = 0.22;
        /// Two letters that touch each other are wider than a stem with a flag, in x-heights.
        const WIDE: f32 = 1.3;
        /// Smallest number of other letters in their line, because a stem can also touch a playing mark
        const LINE: usize = 6;
        let on = |p: &Piece, b: f32| (p.y1 as f32 - b).abs() <= 0.15 * x && (0.8 * x..1.8 * x).contains(&p.height());
        // With a tail below it, like a `g`
        let hangs = |p: &Piece, b: f32| {
            (b - p.y0 as f32 - x).abs() <= 0.15 * x && (0.2 * x..0.8 * x).contains(&(p.y1 as f32 - b))
        };
        let first = self.pieces.len() as u32 + 1;
        let is_line = |b: f32| self.pieces.iter().filter(|o| on(o, b)).count() >= LINE;
        let (letters, stems): (Vec<_>, Vec<_>) = std::mem::take(&mut self.crossed)
            .into_iter()
            .partition(|(p, _)| p.width() > WIDE * x && baselines.iter().any(|&b| on(p, b) && is_line(b)));
        for (mut p, area) in letters {
            p.id = self.pieces.len() as u32 + 1;
            area.iter().for_each(|&i| self.owner[i] = p.id);
            self.pieces.push(p);
        }
        self.covered.extend(stems);
        let covered = std::mem::take(&mut self.covered).into_iter().map(|c| (c, false));
        let touching = std::mem::take(&mut self.touching).into_iter().map(|c| (c, true));
        let mut open: Vec<_> = covered.chain(touching).collect();
        // No symbol consists of several letters side by side, but the serifs of a word can look like a slur.
        let hidden: Vec<Piece> = open.iter().filter(|o| !o.1).map(|o| o.0.0).collect();
        for word in words_among(&hidden, baselines, NEAR * x, on) {
            for p in word {
                let place = open
                    .iter()
                    .position(|o| o.0.0.id == p.id && o.0.0.x0 == p.x0 && o.0.0.y0 == p.y0);
                let Some(((mut p, area), _)) = place.map(|k| open.swap_remove(k)) else {
                    continue;
                };
                p.id = self.pieces.len() as u32 + 1;
                area.iter().for_each(|&i| self.owner[i] = p.id);
                self.pieces.push(p);
            }
        }
        // A letter that was found again can be the one beside another.
        loop {
            let count = open.len();
            for ((mut p, area), cut) in std::mem::take(&mut open) {
                let beside = |o: &Piece, b: f32| {
                    let gap = o.x0.max(p.x0) as f32 - o.x1.min(p.x1) as f32;
                    (on(o, b) || hangs(o, b)) && (0.0..NEAR * x).contains(&gap)
                };
                let found = p.y0 > 0
                    && p.width() < 1.8 * x
                    && baselines
                        .iter()
                        .any(|&b| (on(&p, b) || hangs(&p, b)) && self.pieces.iter().any(|o| beside(o, b)));
                if !found {
                    open.push(((p, area), cut));
                    continue;
                }
                p.id = self.pieces.len() as u32 + 1;
                if cut {
                    self.cut.push(p.id);
                }
                area.iter().for_each(|&i| self.owner[i] = p.id);
                self.pieces.push(p);
            }
            if open.len() == count {
                break;
            }
        }
        self.add_edges(first);
    }

    /// The next piece, with these pixels.
    fn piece(&self, area: &[usize]) -> Piece {
        let columns = area.iter().map(|i| i % self.width);
        let rows = area.iter().map(|i| i / self.width);
        Piece {
            x0: columns.clone().min().unwrap_or(0),
            x1: columns.max().map_or(0, |x| x + 1),
            y0: rows.clone().min().unwrap_or(0),
            y1: rows.max().map_or(0, |y| y + 1),
            id: self.pieces.len() as u32 + 1,
        }
    }

    /// A `p` can touch a `k` in the text line below: cuts pieces that are too high at their thinnest row.
    fn cut_lines_apart(&self, area: Vec<usize>, highest: f32, s: f32) -> Vec<Vec<usize>> {
        /// Ink in that row, in staff spacings.
        const THIN: f32 = 0.5;
        let p = self.piece(&area);
        if !(highest..2.0 * highest).contains(&p.height()) {
            return vec![area];
        }
        let mut rows = vec![0; p.y1 - p.y0];
        area.iter().for_each(|i| rows[i / self.width - p.y0] += 1);
        let inside = rows.len() * 3 / 10..rows.len() * 7 / 10;
        let thinnest = inside.min_by_key(|&y| rows[y]).filter(|&y| rows[y] as f32 <= THIN * s);
        let Some(row) = thinnest else {
            return vec![area];
        };
        let (above, below): (Vec<usize>, Vec<usize>) = area.into_iter().partition(|i| i / self.width - p.y0 < row);
        vec![above, below]
    }

    /// What is left of a piece without its long thin lines: letters can touch a slur, a hairpin or a staff line.
    fn without_line(&self, area: &[usize], s: f32) -> Vec<Vec<usize>> {
        /// Largest thickness and smallest length of a line, in staff spacings
        const THIN: f32 = 0.3;
        const LONG: f32 = 1.5;
        let p = self.piece(area);
        if p.width() < LONG * s {
            return Vec::new();
        }
        // The runs of ink of each column, with their chain if they are thin
        let mut rows: Vec<Vec<usize>> = vec![Vec::new(); p.x1 - p.x0];
        area.iter()
            .for_each(|i| rows[i % self.width - p.x0].push(i / self.width));
        let mut chains: Vec<usize> = Vec::new();
        let mut runs: Vec<Vec<(Range<usize>, Option<usize>)>> = Vec::new();
        for mut rows in rows {
            rows.sort_unstable();
            let ends = rows.chunk_by(|a, b| a + 1 == *b).map(|r| r[0]..r[r.len() - 1] + 1);
            let mut taken: Vec<usize> = Vec::new();
            let mut chained = |r: Range<usize>| {
                let before = runs.last().into_iter().flatten().find_map(|(o, chain)| {
                    let chain = chain.filter(|c| !taken.contains(c))?;
                    (o.start < r.end && r.start < o.end).then_some(chain)
                });
                let chain = (r.len() as f32 <= THIN * s).then(|| {
                    before.unwrap_or_else(|| {
                        chains.push(0);
                        chains.len() - 1
                    })
                });
                if let Some(c) = chain {
                    chains[c] += 1;
                    taken.push(c);
                }
                (r, chain)
            };
            let own = ends.map(&mut chained).collect();
            runs.push(own);
        }
        let line = |chain: Option<usize>| chain.is_some_and(|c| chains[c] as f32 >= LONG * s);
        let mut rest: Vec<usize> = Vec::new();
        for (x, runs) in runs.iter().enumerate() {
            for (r, _) in runs.iter().filter(|r| !line(r.1)) {
                rest.extend(r.clone().map(|y| y * self.width + p.x0 + x));
            }
        }
        // The line at a column beside some ink
        let beside = |x: Option<usize>, ink: &Piece| {
            let runs = runs.get(x?.checked_sub(p.x0)?)?;
            let near = |r: &Range<usize>| r.start <= ink.y1 && ink.y0 <= r.end;
            runs.iter().find(|r| line(r.1) && near(&r.0)).map(|r| r.0.clone())
        };
        let mut out = Vec::new();
        for ink in self.connected(rest) {
            let own = self.piece(&ink);
            let (left, right) = (beside(own.x0.checked_sub(1), &own), beside(Some(own.x1), &own));
            let Some((from, to)) = left.clone().or(right.clone()).zip(right.or(left)) else {
                continue;
            };
            // The line goes on behind the letter.
            let covers = |i: &usize| {
                let t = (i % self.width - own.x0) as f32 / own.width();
                let at = |a: usize, b: usize| a as f32 + (b as f32 - a as f32) * t;
                let y = (i / self.width) as f32 + 0.5;
                (at(from.start, to.start)..at(from.end, to.end)).contains(&y)
            };
            let letter = ink.into_iter().filter(|i| !covers(i)).collect();
            out.extend(self.connected(letter).into_iter().max_by_key(Vec::len));
        }
        out.retain(|a| a.len() as f32 > 0.05 * s * s);
        out
    }

    /// Removes the barlines that go through the whole strip from a piece, because a letter or a comma can touch them.
    fn without_bars(&self, area: Vec<usize>, p: &Piece, s: f32) -> Vec<Vec<usize>> {
        /// Smallest share of the height, of the bar and of each of its columns, and largest width in staff spacings
        const WHOLE: f32 = 0.9;
        const COLUMN: f32 = 0.35;
        const THIN: f32 = 0.5;
        let h = self.height as f32;
        if p.height() < WHOLE * h || p.width() <= THIN * s {
            return vec![area];
        }
        let mut columns: Vec<Vec<usize>> = vec![Vec::new(); p.x1 - p.x0];
        area.iter()
            .for_each(|i| columns[i % self.width - p.x0].push(i / self.width));
        let long: Vec<usize> = (0..columns.len())
            .filter(|&c| columns[c].len() as f32 > COLUMN * h)
            .collect();
        let mut bar = vec![false; columns.len()];
        for group in long.chunk_by(|a, b| a + 1 == *b) {
            let rows: HashSet<usize> = group.iter().flat_map(|&c| columns[c].iter().copied()).collect();
            if rows.len() as f32 > WHOLE * h && group.len() as f32 <= THIN * s {
                // with its blurred edges
                bar[group[0].saturating_sub(1)..(group[group.len() - 1] + 2).min(columns.len())].fill(true);
            }
        }
        if !bar.contains(&true) {
            return vec![area];
        }
        let rest = area.into_iter().filter(|i| !bar[i % self.width - p.x0]).collect();
        self.connected(rest)
    }

    /// The largest number of strokes side by side. Words have many, also if all of their letters touch one another. The
    /// ragged edge of a slur or a hairpin has many as well, but not in several rows of pixels.
    fn strokes(&self, area: &[usize], p: &Piece, s: f32) -> usize {
        /// Height of the strokes, in staff spacings
        const HIGH: f32 = 0.25;
        let mut rows: Vec<Vec<usize>> = vec![Vec::new(); p.y1 - p.y0];
        area.iter()
            .for_each(|i| rows[i / self.width - p.y0].push(i % self.width));
        let count = |row: &mut Vec<usize>| {
            row.sort_unstable();
            row.chunk_by(|a, b| a + 1 == *b).count()
        };
        let mut counts: Vec<usize> = rows.iter_mut().map(count).collect();
        counts.sort_unstable_by(|a, b| b.cmp(a));
        counts.get((HIGH * s) as usize).copied().unwrap_or(0)
    }

    /// Divides ink into its connected parts.
    fn connected(&self, area: Vec<usize>) -> Vec<Vec<usize>> {
        let mut open: HashSet<usize> = area.iter().copied().collect();
        let mut out = Vec::new();
        for start in area {
            if !open.remove(&start) {
                continue;
            }
            let mut part = vec![start];
            let mut next = 0;
            while next < part.len() {
                let (x, y) = (part[next] % self.width, part[next] / self.width);
                next += 1;
                for v in y.saturating_sub(1)..(y + 2).min(self.height) {
                    for u in x.saturating_sub(1)..(x + 2).min(self.width) {
                        if open.remove(&(v * self.width + u)) {
                            part.push(v * self.width + u);
                        }
                    }
                }
            }
            out.push(part);
        }
        out
    }

    /// Removes a short line on the baseline between two letters or in front of one: the last letter of a word and the first
    /// one of the next can touch the line that shows how long the word is held.
    fn without_line_between(&self, area: Vec<usize>, p: &Piece, s: f32) -> Vec<Vec<usize>> {
        /// Largest height and smallest length, in staff spacings. The serifs of two letters that touch each other are
        /// shorter.
        const THIN: f32 = 0.3;
        const LONG: f32 = 0.6;
        /// Longer ones are something else, like slurs and staff lines.
        const LONGEST: f32 = 4.0;
        /// Smallest height of the letters
        const HIGH: f32 = 0.7;
        /// Smallest height and largest width of the stroke of an `L`
        const CAPITAL: f32 = 1.2;
        const STROKE: f32 = 0.5;
        if p.width() < 1.2 * s || p.height() < HIGH * s {
            return vec![area];
        }
        let mut rows = vec![(usize::MAX, 0); p.x1 - p.x0];
        for &i in &area {
            let (row, y) = (&mut rows[i % self.width - p.x0], i / self.width);
            *row = (row.0.min(y), row.1.max(y + 1));
        }
        let level = |r: &(usize, usize)| r.1 > r.0 && (r.1 - r.0) as f32 <= THIN * s;
        let runs: Vec<Range<usize>> = (0..rows.len())
            .collect::<Vec<_>>()
            .chunk_by(|a, b| level(&rows[*a]) == level(&rows[*b]))
            .map(|r| r[0]..r[r.len() - 1] + 1)
            .collect();
        // Both letters stand on the line.
        let stands = |r: &Range<usize>, line: &Range<usize>| {
            let letter = &rows[r.clone()];
            let top = letter.iter().map(|r| r.0).min().unwrap_or(0) as f32;
            let bottom = letter.iter().map(|r| r.1).max().unwrap_or(0) as f32;
            let end = rows[(line.start + line.end) / 2].1 as f32;
            end - top > HIGH * s && (bottom - end).abs() < 0.2 * s
        };
        // A high stroke in front of it is an `L` with its foot.
        let is_l = |r: &Range<usize>| {
            let high = rows[r.clone()].iter().any(|r| (r.1 - r.0) as f32 > CAPITAL * s);
            high && r.len() as f32 <= STROKE * s
        };
        let is_line =
            |k: usize| level(&rows[runs[k].start]) && (LONG * s..LONGEST * s).contains(&(runs[k].len() as f32));
        let cuts: Vec<&Range<usize>> = (0..runs.len() - 1)
            .filter(|&k| {
                is_line(k)
                    && (k == 0 || stands(&runs[k - 1], &runs[k]) && !is_l(&runs[k - 1]))
                    && stands(&runs[k + 1], &runs[k])
            })
            .map(|k| &runs[k])
            .collect();
        if cuts.is_empty() {
            return vec![area];
        }
        let mut parts: Vec<Vec<usize>> = vec![Vec::new(); cuts.len() + 1];
        for i in area {
            let x = i % self.width - p.x0;
            if !cuts.iter().any(|c| c.contains(&x)) {
                parts[cuts.iter().filter(|c| c.end <= x).count()].push(i);
            }
        }
        parts.retain(|p| !p.is_empty());
        parts
    }

    /// Removes a line at the end of a piece: the last letter of a word can touch the line that shows how long it is held.
    fn cut_line(&self, area: &mut Vec<usize>, p: &mut Piece, s: f32) {
        /// Largest height and smallest length, in staff spacings.
        const THIN: f32 = 0.4;
        const LONG: f32 = 1.2;
        let long = (LONG * s) as usize;
        if p.width() < LONG * s || p.height() <= THIN * s {
            return;
        }
        let mut rows = vec![(usize::MAX, 0); p.x1 - p.x0];
        for &i in area.iter() {
            let (row, y) = (&mut rows[i % self.width - p.x0], i / self.width);
            *row = (row.0.min(y), row.1.max(y + 1));
        }
        // From the right end, how many columns are thin and as low as the end?
        let last = rows[rows.len() - 1];
        let level = |r: &&(usize, usize)| (r.1 - r.0) as f32 <= THIN * s && r.0.abs_diff(last.0) as f32 <= 0.15 * s;
        let thin = rows.iter().rev().take_while(level).count();
        if thin < long || thin == rows.len() {
            return;
        }
        let end = p.x1 - thin;
        area.retain(|i| i % self.width < end);
        *p = self.piece(area);
    }

    /// Is there as much ink as letters have between these columns, at the height of small ones?
    fn has_ink_between(&self, x0: f32, x1: f32, baseline: f32, x: f32) -> bool {
        const SHARE: f32 = 0.3;
        /// Smaller than any letter, in x-heights
        const NARROW: f32 = 0.2;
        let rows = (baseline - 0.9 * x).max(0.0) as usize..(baseline - 0.1 * x).clamp(0.0, self.height as f32) as usize;
        let columns = x0.max(0.0) as usize..(x1.max(0.0) as usize).min(self.width);
        let dark = columns
            .clone()
            .filter(|c| rows.clone().any(|y| self.ink[y * self.width + c] >= INK));
        x1 - x0 > NARROW * x && dark.count() as f32 > SHARE * columns.len() as f32
    }

    /// Does only the end of this piece reach above small letters, but not as far as a stem or a curve would?
    fn has_mark_on_its_end(&self, p: &Piece, baseline: f32, x: f32) -> bool {
        /// Largest width of the mark, in x-heights, and how high its top is
        const WIDTH: f32 = 0.35;
        const TOP: Range<f32> = 1.15..1.8;
        let top = (baseline - p.y0 as f32) / x;
        let above = p.y0..(baseline - 1.1 * x).max(0.0) as usize;
        let is_high = |c: &usize| above.clone().any(|y| self.owner[y * self.width + c] == p.id);
        let start = (p.x0..p.x1).find(is_high);
        TOP.contains(&top) && start.is_some_and(|c| ((p.x1 - c) as f32) < WIDTH * x && (c - p.x0) as f32 > 0.2 * x)
    }

    /// Hyphens between syllables that stand close together can touch the letters beside them: makes them pieces of their own.
    fn cut_hyphens(&mut self, baselines: &[f32], x: f32) {
        /// Largest height, and between which lengths and heights above the baseline, in x-heights. The bar of an `H` is
        /// higher.
        const THIN: f32 = 0.35;
        const LENGTH: Range<f32> = 0.3..0.9;
        const MIDDLE: Range<f32> = 0.25..0.65;
        /// Smallest width of the letter beside it
        const LETTER: f32 = 0.3;
        for i in 0..self.pieces.len() {
            let p = self.pieces[i];
            let near = |b: &&f32| (-0.2..0.8).contains(&((p.y1 as f32 - **b) / x)) && **b - p.y0 as f32 > 0.8 * x;
            let Some(&baseline) = baselines.iter().find(near) else {
                continue;
            };
            let flat = |c: usize| {
                let own = |y: &usize| self.owner[y * self.width + c] == p.id && self.ink[y * self.width + c] >= INK;
                let (Some(first), Some(last)) = ((p.y0..p.y1).find(own), (p.y0..p.y1).rev().find(own)) else {
                    return false;
                };
                let middle = baseline - (first + last + 1) as f32 / 2.0;
                (last + 1 - first) as f32 <= THIN * x && MIDDLE.contains(&(middle / x))
            };
            // Parts of the piece from left to right, and which of them are hyphens
            let mut ends = vec![p.x0];
            let mut hyphens: Vec<usize> = Vec::new();
            let mut c = p.x0;
            while c < p.x1 {
                let end = (c..p.x1).find(|&c| !flat(c)).unwrap_or(p.x1);
                let letters = |a: usize, b: usize| a == b || (b - a) as f32 > LETTER * x;
                let whole = (c, end) == (p.x0, p.x1);
                if !whole
                    && LENGTH.contains(&((end - c) as f32 / x))
                    && letters(ends[ends.len() - 1], c)
                    && letters(end, p.x1)
                {
                    if ends[ends.len() - 1] < c {
                        ends.push(c);
                    }
                    hyphens.push(ends.len() - 1);
                    ends.push(end);
                }
                c = end.max(c + 1);
            }
            if hyphens.is_empty() {
                continue;
            }
            if ends[ends.len() - 1] < p.x1 {
                ends.push(p.x1);
            }
            for (k, part) in ends.windows(2).enumerate() {
                let id = if k == 0 { p.id } else { self.pieces.len() as u32 + 1 };
                let mut area = Vec::new();
                for y in 0..self.height {
                    // The soft edges are beside the piece.
                    let from = if k == 0 { part[0].saturating_sub(1) } else { part[0] };
                    let to = if part[1] == p.x1 {
                        (p.x1 + 1).min(self.width)
                    } else {
                        part[1]
                    };
                    for i in y * self.width + from..y * self.width + to {
                        if self.owner[i] == p.id {
                            self.owner[i] = id;
                            if self.ink[i] >= INK {
                                area.push(i);
                            }
                        }
                    }
                }
                let new = Piece {
                    id,
                    ..self.piece(&area)
                };
                if k == 0 {
                    self.pieces[i] = new;
                } else {
                    self.pieces.push(new);
                }
            }
        }
    }

    /// Where a hyphen begins that touches the letter before it, at the end of this piece, or a line that shows how long the
    /// syllable is held. Tells also whether it is a hyphen.
    fn attached_hyphen(&self, p: &Piece, baseline: f32, x: f32) -> Option<(usize, bool)> {
        /// Largest height, and between which lengths, in x-heights
        const THIN: f32 = 0.35;
        const LENGTH: Range<f32> = 0.35..0.9;
        /// Height of its middle above the baseline. The arm of an `r` is higher.
        const MIDDLE: Range<f32> = 0.25..0.8;
        /// The same for lines
        const THIN_LINE: f32 = 0.22;
        const MIN_LINE: f32 = 0.7;
        const LOW: Range<f32> = -0.25..0.25;
        /// Smallest width of what is left, which can be a period
        const REST: f32 = 0.1;
        let row = |c: usize| {
            let own = |y: &usize| {
                let i = y * self.width + c;
                self.owner[i] == p.id && self.ink[i] >= INK
            };
            let (first, last) = ((p.y0..p.y1).find(own)?, (p.y0..p.y1).rev().find(own)?);
            let (height, middle) = ((last + 1 - first) as f32, baseline - (first + last + 1) as f32 / 2.0);
            Some((height / x, middle / x))
        };
        let length = |most: f32, middles: Range<f32>| {
            let flat = |c: &usize| row(*c).is_some_and(|(height, middle)| height <= most && middles.contains(&middle));
            (p.x0..p.x1).rev().take_while(flat).count()
        };
        let hyphen = length(THIN, MIDDLE);
        if LENGTH.contains(&(hyphen as f32 / x)) && hyphen < p.width() as usize / 2 + 1 {
            return Some((p.x1 - hyphen, true));
        }
        let held = length(THIN_LINE, LOW);
        let rest = p.width() - held as f32;
        // The foot of an `L`
        let foot = p.height() > 0.5 * x && rest < 0.5 * x;
        (held as f32 > MIN_LINE * x && rest > REST * x && !foot).then(|| (p.x1 - held, false))
    }

    /// The middles of all pieces of a line that can be hyphens, also of those that touch the letter before them. They count only
    /// where a syllable is known to have one, so that they can be small and blurred.
    fn hyphens(&self, baseline: f32, x: f32) -> Vec<(f32, f32)> {
        const LENGTH: Range<f32> = 0.2..0.85;
        const HEIGHT: Range<f32> = 0.14..0.6;
        const MIDDLE: Range<f32> = 0.3..0.75;
        let middle = |a: usize, b: usize| (a + b) as f32 / 2.0;
        let small = |p: &Piece| {
            let above = (baseline - middle(p.y0, p.y1)) / x;
            let size = LENGTH.contains(&(p.width() / x)) && HEIGHT.contains(&(p.height() / x));
            size && p.width() >= p.height() && MIDDLE.contains(&above)
        };
        let one = |p: &Piece| {
            if is_flat(p, baseline, x) || is_stubby(p, baseline, x) || small(p) {
                return Some((middle(p.x0, p.x1), middle(p.y0, p.y1)));
            }
            let (start, _) = self.attached_hyphen(p, baseline, x).filter(|a| a.1)?;
            let own = |y: &usize| {
                let i = y * self.width + (start + p.x1) / 2;
                self.owner[i] == p.id && self.ink[i] >= INK
            };
            let (first, last) = ((p.y0..p.y1).find(own)?, (p.y0..p.y1).rev().find(own)?);
            Some((middle(start, p.x1), middle(first, last + 1)))
        };
        on_line(self, baseline, x, None).iter().filter_map(one).collect()
    }

    /// Some pieces of a text line, scaled so that the letters have the usual size.
    pub(crate) fn line(&self, pieces: &[u32], x0: f32, x1: f32, baseline: f32, x_height: f32) -> Line {
        let mut own = vec![false; self.pieces.len() + 1];
        pieces.iter().for_each(|&i| own[i as usize] = true);
        let mut with_gray = own.clone();
        with_gray[0] = true;
        let zoom = x_height / X_HEIGHT;
        let (above, below) = (24i32, 8i32);
        let (width, height) = (((x1 - x0) / zoom).ceil() as usize, (above + below) as usize);
        let mut ink = vec![0.0; width * height];
        let mut faint = ink.clone();
        for y in 0..height {
            for x in 0..width {
                let (u0, v0) = (x0 + x as f32 * zoom, baseline + (y as i32 - above) as f32 * zoom);
                ink[y * width + x] = self.mean(&own, u0, u0 + zoom, v0, v0 + zoom);
                faint[y * width + x] = self.mean(&with_gray, u0, u0 + zoom, v0, v0 + zoom);
            }
        }
        Line {
            width,
            height,
            baseline: above,
            dy: 0,
            ink,
            faint,
        }
    }

    fn mean(&self, own: &[bool], x0: f32, x1: f32, y0: f32, y1: f32) -> f32 {
        let mut sum = 0.0;
        for y in y0.max(0.0) as usize..(y1.max(0.0).ceil() as usize).min(self.height) {
            let share = y1.min(y as f32 + 1.0) - y0.max(y as f32);
            for x in x0.max(0.0) as usize..(x1.max(0.0).ceil() as usize).min(self.width) {
                let i = y * self.width + x;
                if own[self.owner[i] as usize] {
                    sum += share * (x1.min(x as f32 + 1.0) - x0.max(x as f32)) * self.ink[i];
                }
            }
        }
        sum / ((x1 - x0) * (y1 - y0))
    }
}

/// Three or more pieces side by side on one of the baselines, with the dots above them. `near`: largest gap; `on`: does it
/// stand there?
fn words_among(all: &[Piece], baselines: &[f32], near: f32, on: impl Fn(&Piece, f32) -> bool) -> Vec<Vec<Piece>> {
    const LETTERS: usize = 3;
    let mut out = Vec::new();
    for &b in baselines {
        let mut line: Vec<Piece> = all.iter().filter(|p| p.y0 > 0 && on(p, b)).copied().collect();
        line.sort_by_key(|p| p.x0);
        for word in line.chunk_by(|a, b| a.x1 <= b.x0 && ((b.x0 - a.x1) as f32) < near) {
            if word.len() < LETTERS {
                continue;
            }
            let dot = |d: &&Piece| {
                let above =
                    |p: &Piece| d.x0 >= p.x0 && d.x1 <= p.x1 + 1 && d.y1 <= p.y0 && (p.y0 - d.y1) as f32 <= near;
                d.y0 > 0 && word.iter().any(above)
            };
            out.push(word.iter().chain(all.iter().filter(dot)).copied().collect());
        }
    }
    out
}

/// Boxes of all known symbols that can reach into the strip below a staff, in the coordinates of its view.
fn taken(
    views: &[CleanStaff],
    staff: usize,
    heads: &[NoteHead],
    known: &Known,
    curves: &[Curve],
    chords: &[ChordSymbol],
) -> Vec<[f32; 4]> {
    let view = &views[staff];
    let near = |i: usize| i == staff || i == staff + 1;
    let around = |i: usize, x: f32, y: f32, w: f32, above: f32, below: f32| {
        let ((u, v), k) = (
            view.geometry.from_page(x, y),
            view.spacing / views[i].staff.spacing_at(x),
        );
        [u - w * k, v - above * k, u + w * k, v + below * k]
    };
    let s = |i: usize, x: f32| views[i].staff.spacing_at(x);
    let mut out = Vec::new();
    for h in heads.iter().filter(|h| near(h.staff)) {
        let s = s(h.staff, h.x);
        out.push(around(h.staff, h.x, h.y, 0.8 * s, 0.6 * s, 0.6 * s));
        if let Some(tip) = h.tip {
            let (x, y) = views[h.staff].geometry.to_page(tip.0, tip.1);
            let (a, b) = (y.min(h.y), y.max(h.y));
            out.push(around(h.staff, x, y, 0.35 * s, y - a + 0.2 * s, b - y + 0.2 * s));
        }
    }
    // Marks in a staff only reach into the strip with an edge. Text is not read there.
    let in_staff = |d: &Dynamic| {
        let (staff, margin) = (&views[d.staff].staff, 0.8 * s(d.staff, d.x));
        (staff.y_at(-2.0, d.x) - margin..staff.y_at(2.0, d.x) + margin).contains(&d.y)
    };
    for d in known.dynamics.iter().filter(|d| near(d.staff) && !in_staff(d)) {
        out.push(around(d.staff, d.x, d.y, d.half_width, d.half_height, d.half_height));
    }
    for c in chords.iter().filter(|c| near(c.staff)) {
        out.push(around(c.staff, c.x, c.y, c.half_width, c.half_height, c.half_height));
    }
    for a in known.accidentals.iter().filter(|a| near(a.staff)) {
        out.push(around(a.staff, a.x, a.y, a.half_width, a.above, a.below));
    }
    for r in known.rests.iter().filter(|r| near(r.staff)) {
        out.push(around(r.staff, r.x, r.y, r.half_width, r.half_height, r.half_height));
    }
    for c in curves.iter().filter(|c| near(c.staff)) {
        for p in c.parts.iter().flatten() {
            let s = 0.3 * s(c.staff, p.0);
            out.push(around(c.staff, p.0, p.1, s, s, s));
        }
    }
    out
}

/// Is the syllable a whole word, or which part of a longer one?
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Syllabic {
    Single,
    Begin,
    Middle,
    End,
}

/// Syllable of the lyrics, with the center and half the size of its box on the page.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Syllable {
    /// The staff that it belongs to, usually the one above it.
    pub staff: usize,
    /// From 0
    pub verse: usize,
    pub text: String,
    /// The number of the verse in front of it
    pub number: Option<VerseNumber>,
    pub syllabic: Syllabic,
    /// Is there a hyphen before the next one?
    pub hyphen: bool,
    /// The printed ones on the page, more than one in a wide gap. None if it touches the letters or was added.
    pub hyphens: Vec<[f32; 2]>,
    pub x: f32,
    pub y: f32,
    pub half_width: f32,
    pub half_height: f32,
    /// One of the notes that it is sung to.
    pub head: Option<usize>,
    /// Confidence, 0..1, from the share of the ink that the letters explain.
    pub score: f32,
    /// Set by hand. It stays at its note.
    pub manual: bool,
    /// Not taken from the image, so it is drawn below its note.
    pub added: bool,
    /// Set by hand: does a line behind it show how long it is held?
    pub held: Option<bool>,
    /// This line on the page: left and right end, x and y each
    pub extender: Option<[f32; 4]>,
}

impl Syllable {
    /// Those that can hardly be read are left out of the score, and so are those without a note.
    pub fn is_certain(&self) -> bool {
        const MIN_SCORE: f32 = 0.3;
        self.head.is_some() && self.score >= MIN_SCORE
    }
}

/// Text line below a staff; positions are in pixels of the strip.
#[derive(Clone)]
pub(crate) struct Row {
    pub(crate) strip: usize,
    pub(crate) baseline: f32,
    /// Left and right end if there are other lines at almost the same height beside it, see [`parts`]
    pub(crate) own: Option<(f32, f32)>,
    pub(crate) chunks: Vec<Chunk>,
}

/// Ink without larger gaps, usually a syllable or a word.
#[derive(Clone)]
pub(crate) struct Chunk {
    pub(crate) x0: f32,
    pub(crate) x1: f32,
    pub(crate) pieces: Vec<u32>,
    pub(crate) line: Line,
    pub(crate) hits: Vec<Hit>,
    pub(crate) text: String,
    /// Ink that the letters explain, minus their prices.
    pub(crate) gain: f32,
    pub(crate) score: f32,
    /// How likely the text is right.
    pub(crate) sure: f32,
    /// Is there a hyphen before the next one?
    pub(crate) hyphen: bool,
    /// Is it only a part of a word, judging by the hyphens on both sides?
    pub(crate) part: bool,
    /// The syllable before it if that one is not read again as well, or nothing if it begins a word.
    pub(crate) follows: Option<String>,
    /// A mark behind it that its shape tells, and where it ends. It belongs to no letter.
    pub(crate) mark: Option<(char, f32)>,
    /// See [`take_around`]
    pub(crate) around: Around,
    /// Has it a mark like an apostrophe?
    pub(crate) shortened: bool,
    /// The texts that it can be, the chosen one first, and how much less ink they explain than that one
    pub(crate) others: Vec<(String, f32)>,
    /// Is it known in a language of the page?
    pub(crate) expected: bool,
    /// How much lower it stands than its line
    pub(crate) dy: f32,
    /// The number of the verse in front of it
    pub(crate) number: Option<VerseNumber>,
}

impl Chunk {
    /// Is at least half of it letters, like "la.)" and "a!)"?
    fn has_letters(&self) -> bool {
        let letters = self.text.chars().filter(|c| c.is_alphabetic()).count();
        letters > 0 && 2 * letters >= self.text.chars().filter(|c| !"()".contains(*c)).count()
    }

    /// Is it clearly a word, also where no others stand beside it? `held`: a long line begins behind it
    fn is_clear(&self, held: bool) -> bool {
        const SURE: f32 = 0.85;
        let word = bare(&self.text);
        let vocalise = is_vocalise(word);
        let known = || is_known(word) || is_known(&word.to_lowercase());
        held && vocalise || self.sure > SURE && (vocalise || known())
    }

    /// A word that is held with nothing beside it is more likely an "Oo" than an "On" if both look alike.
    fn prefer_vocalise(&mut self) {
        /// So much less ink can the vowel explain.
        const LESS: f32 = 1.0;
        let vocalise = |text: &str| is_vocalise(bare(text));
        let other = self.near(LESS).find(|o| vocalise(&o.0)).map(|o| o.0.clone());
        if let Some(other) = other.filter(|_| !vocalise(&self.text)) {
            self.text = other;
        }
    }

    /// Do its letters explain hardly any ink compared with the `usual` share? Then the text is no reading, for example at the
    /// name of an instrument in another font. Of one or two letters, this says little, but they explain something.
    fn is_guess(&self, usual: f32) -> bool {
        const MIN_SHARE: f32 = 0.27;
        let least = if self.text.chars().count() > 2 {
            MIN_SHARE * usual
        } else {
            0.0
        };
        !self.hyphen && self.score < least
    }

    /// Is it hardly readable ink below the clef or in front of it, like braces and the lines of brackets? `left`: where the
    /// staff begins, `s`: its spacing.
    fn is_margin(&self, left: f32, s: f32) -> bool {
        const CLEF: f32 = 2.2;
        const READ: f32 = 0.25;
        let sign = self.text.chars().filter(|c| c.is_alphabetic()).count() < 2;
        sign && self.sure < READ && (self.x0 + self.x1) / 2.0 < left + CLEF * s
    }

    /// Takes a small mark that was measured behind the letters instead of the one that was read, unless there is one with
    /// pieces of its own.
    pub(crate) fn set_measured(&mut self, mark: Option<char>) {
        let word = self.text.trim_end_matches(|c| ".,;:".contains(c)).len();
        let read = self.text.len() - word <= 1;
        if let Some(mark) = mark.filter(|m| read && self.mark.is_none() && !self.text[word..].contains(*m)) {
            self.text.truncate(word);
            self.mark = Some((mark, self.x1));
        }
    }

    /// Finds a period or comma that was not read, but has a piece of its own behind a known word.
    fn add_low_mark(&mut self, strip: &Strip, baseline: f32, x: f32, known: impl Fn(&str) -> bool) {
        /// Commas reach farther below the line, and letters over a mark, in x-heights. Narrower ones belong to a letter,
        /// unless they are pale ones that stand apart from it.
        const COMMA: f32 = 0.05;
        const OVER: f32 = 0.15;
        const NARROW: f32 = 0.15;
        const PALE: f32 = 0.1;
        if self.mark.is_some() || self.hyphen || self.around.1.is_some() || !known(&self.text) {
            return;
        }
        let pieces = self.pieces.iter().map(|&i| strip.pieces[i as usize - 1]);
        let Some(last) = pieces.clone().max_by_key(|p| p.x1) else {
            return;
        };
        let apart = |p: Piece| p.id == last.id || p.x1 as f32 <= last.x0 as f32 + OVER * x && p.x0 < last.x0;
        let end = pieces.clone().filter(|p| p.id != last.id).map(|p| p.x1).max();
        let space = end.map_or(0.0, |end| last.x0 as f32 - end as f32);
        let wide = last.width() > NARROW * x || last.width().min(space) > PALE * x;
        if wide && is_low_mark(&last, baseline, x) && pieces.clone().count() > 1 && pieces.clone().all(apart) {
            let mark = if last.y1 as f32 - baseline > COMMA * x {
                ','
            } else {
                '.'
            };
            self.mark = Some((mark, last.x1 as f32));
        }
    }

    /// Takes a period or comma that stands in front of the letters of the next word, right behind this one.
    fn add_mark_of(&mut self, next: &mut Chunk, strip: &Strip, baseline: f32, x: f32) {
        /// Distance from the letters of this word in x-heights, and how far commas reach below the line
        const NEAR: f32 = 0.4;
        const COMMA: f32 = 0.05;
        if self.mark.is_some() || self.hyphen || self.around.1.is_some() || !self.text.ends_with(char::is_alphabetic) {
            return;
        }
        let mut pieces: Vec<Piece> = next.pieces.iter().map(|&i| strip.pieces[i as usize - 1]).collect();
        pieces.sort_by_key(|p| p.x0);
        let [first, second, ..] = pieces[..] else { return };
        let apart = pieces[1..].iter().all(|p| p.x0 >= first.x1);
        // Two of them are a quotation mark.
        let single = is_low_mark(&first, baseline, x) && !is_low_mark(&second, baseline, x);
        if apart && single && first.x0 as f32 - self.x1 < NEAR * x {
            let low = first.y1 as f32 - baseline > COMMA * x;
            self.mark = Some((if low { ',' } else { '.' }, first.x1 as f32));
            next.pieces.retain(|&i| i != first.id);
            next.x0 = second.x0 as f32;
        }
    }

    /// Writes the mark that its shape tells behind the letters.
    fn add_mark(&mut self) {
        self.text = self.with_mark();
        self.x1 = self.mark.take().map_or(self.x1, |m| m.1);
    }

    /// Its text with the mark that was found behind it
    pub(crate) fn with_mark(&self) -> String {
        match self.mark {
            // As in "Arr.:"
            Some((':', _)) if self.text.ends_with('.') => format!("{}:", self.text),
            Some((mark, _)) => format!("{}{mark}", self.text.trim_end_matches(|c: char| ",.!;:?".contains(c))),
            None => self.text.clone(),
        }
    }

    /// Adds the rest of the same word.
    fn append(&mut self, rest: Chunk) {
        let (a, b) = (self.line.energy(), rest.line.energy());
        self.score = (self.score * a + rest.score * b) / (a + b).max(1.0);
        self.sure = self.sure.min(rest.sure);
        self.text += &rest.text;
        self.pieces.extend(rest.pieces);
        (self.x1, self.hyphen, self.mark) = (rest.x1, rest.hyphen, rest.mark);
        self.around.1 = rest.around.1;
    }

    /// The quotation mark or bracket in front of it. It can have been read as one of its letters.
    fn opening(&self) -> Option<char> {
        let read = || self.text.chars().next().filter(|c| "„“\"".contains(*c));
        self.around.0.map(|a| a.0).or_else(read)
    }

    /// Writes the marks around the word. `first`: the marks in front of words of the page
    fn add_around(&mut self, first: &[char]) {
        if self.text.is_empty() {
            return;
        }
        if let Some((sign, _)) = self.around.0 {
            self.text.insert(0, sign);
        }
        if let Some((sign, end)) = self.around.1 {
            // Those behind words are hard to tell from one another.
            let same = match sign {
                ')' => ')',
                _ if first.contains(&'„') => '“',
                _ if first.contains(&'"') && !first.contains(&'“') => '"',
                _ => '”',
            };
            // The mark can stand behind it, as in “word”! in German.
            let word = self.text.trim_end_matches(|c| ",.!;:?".contains(c)).len();
            self.text
                .insert(if end < self.x1 { word } else { self.text.len() }, same);
        }
    }

    /// Its place in a word: does it have a hyphen on any side, and one before it only?
    pub(crate) fn place(&self) -> (bool, bool) {
        (self.part, self.part && !self.hyphen)
    }

    /// The word "I", an exclamation mark or no letter at all
    pub(crate) fn is_stroke(&self) -> bool {
        matches!(self.text.trim_matches(|c: char| !c.is_alphabetic()), "l" | "I")
    }

    /// The text that explains the most ink, whether it is known or not
    fn clearest(&self) -> Option<&str> {
        let best = self.others.iter().min_by(|a, b| a.1.total_cmp(&b.1))?;
        self.near(f32::MAX).next().is_some().then_some(best.0.as_str())
    }

    /// The other texts that explain at most so much less ink, unless something was changed after reading
    fn near(&self, least: f32) -> impl Iterator<Item = &(String, f32)> {
        let same = self.others.first().is_some_and(|o| o.0 == self.text);
        self.others.iter().skip(1).filter(move |o| same && o.1 < least)
    }

    /// A single letter that explains hardly any of the ink
    fn is_speck(&self) -> bool {
        const MIN_SCORE: f32 = 0.2;
        self.text.chars().count() < 2 && self.score < MIN_SCORE
    }

    pub(crate) fn set(&mut self, gain: f32, hits: Vec<Hit>, font: &Font) {
        self.gain = gain;
        self.score = gain / self.line.energy().max(1.0);
        self.text = hits.iter().map(|h| font.letters[h.letter].char).collect();
        self.hits = hits;
    }

    /// Writes an apostrophe where a small high piece stands alone before, between or behind the letters. Its ink is too
    /// little to be worth a letter. `known`: is it a word or a syllable?
    fn add_apostrophe(&mut self, strip: &Strip, baseline: f32, x: f32, known: impl Fn(&str) -> bool) {
        let pieces = || self.pieces.iter().map(|&i| &strip.pieces[i as usize - 1]);
        let low = |p: &Piece| is_low(p, baseline, x);
        let own: Vec<Piece> = pieces().copied().collect();
        let all = apostrophes(&own, baseline, x);
        if all.is_empty() && !self.text.contains('’') {
            // It can touch the arm of an "r".
            let end = self.text.trim_end_matches([',', '.']).len();
            let last = own.iter().filter(|p| !low(p)).max_by_key(|p| p.x1);
            // The first part of a divided word has the pieces of the others as well.
            let last = last.filter(|p| p.x1 as f32 <= self.x1 + 0.2 * x);
            if self.text[..end].ends_with('r') && last.is_some_and(|p| strip.has_mark_on_its_end(p, baseline, x)) {
                self.text.insert(end, '’');
            }
        }
        // Two of them are quotation marks.
        let (&[mark], false) = (all.as_slice(), self.text.contains('’')) else {
            return;
        };
        if pieces().all(|p| p.x1 <= mark.x0 + 1 || p.id == mark.id || low(p) && p.x0 >= mark.x0) {
            let end = self.text.trim_end_matches([',', '.']).len();
            if self.text[..end].ends_with(char::is_alphabetic) {
                self.text.insert(end, '’');
            }
        } else if pieces().all(|p| p.x0 + 1 >= mark.x1 || p.id == mark.id) {
            // Specks stand beside whole words.
            if self.text.starts_with(char::is_alphabetic) && !is_word(&bare(&self.text).to_lowercase()) {
                self.text.insert(0, '’');
            }
        } else {
            // Between two letters, only if that makes a word
            let with = |i: usize| format!("{}’{}", &self.text[..i], &self.text[i..]);
            let share = ((mark.x0 + mark.x1) as f32 / 2.0 - self.x0) / (self.x1 - self.x0);
            let places = || self.text.char_indices().skip(1).map(|(i, _)| i);
            // or in front of a shortened word, as in "O’er" and "wir’s"
            let shortened = places().find(|&i| is_shortened(&self.text, i, share, &known));
            // or in front of the "s" of a word that is not known
            let others = || {
                let known = known(bare(&self.text));
                places().find(|&i| {
                    !known && is_shortened(&self.text, i, share, |t| t.len() > 2) && self.text[i..].starts_with('s')
                })
            };
            if let Some(i) = places().find(|&i| known(&with(i))).or(shortened).or_else(others) {
                self.text = with(i);
            } else if let Some(text) = instead_of_letter(&self.text, share, &known) {
                self.text = text;
            }
        }
    }
}

/// Can an apostrophe stand before the byte `i` of a word because a letter is left out there? `share`: where it was found
/// between the beginning (0) and the end (1) of the word.
fn is_shortened(text: &str, i: usize, share: f32, known: impl Fn(&str) -> bool) -> bool {
    /// What follows after it in German and English
    const ENDS: [&str; 10] = ["s", "n", "t", "m", "d", "st", "er", "ll", "re", "ve"];
    /// The letters differ in width.
    const NEAR: f32 = 0.17;
    let word = text.trim_end_matches(|c: char| !c.is_alphabetic());
    let (before, behind) = (&text[..i], word.get(i..).unwrap_or_default());
    let place = before.chars().count() as f32 / word.chars().count().max(1) as f32;
    ENDS.contains(&behind) && (place - share).abs() < NEAR && known(before)
}

/// The text with an apostrophe in place of the thin letter that it was taken for, as in "lid" for "I’d". `share`: see
/// [`is_shortened`]
fn instead_of_letter(text: &str, share: f32, known: impl Fn(&str) -> bool) -> Option<String> {
    let count = bare(text).chars().count();
    let thin = |&(k, (_, c)): &(usize, (usize, char))| k > 0 && k + 1 < count && "iltj".contains(c);
    text.char_indices().enumerate().filter(thin).find_map(|(k, (i, c))| {
        let near = ((k as f32 + 0.5) / count as f32 - share).abs() < 0.5 / count as f32;
        let (before, behind) = (&text[..i], &text[i + c.len_utf8()..]);
        // The word "I" looks like an "l".
        let before = if before == "l" { "I" } else { before };
        let whole = format!("{before}{behind}");
        let place = before.chars().count() as f32 / bare(&whole).chars().count() as f32;
        let shortened = || is_shortened(&whole, before.len(), place, |t| t == "I" || known(t));
        let with = format!("{before}’{behind}");
        (near && (known(&with) || shortened())).then_some(with)
    })
}

/// Text below the staves, not assigned to any notes yet.
#[derive(Clone, Default)]
pub(crate) struct Text {
    /// Height of the small letters in the views.
    x_height: f32,
    lines: Vec<TextLine>,
    /// What looks like a hyphen on their height, on the page
    hyphens: Vec<[f32; 2]>,
}

/// One verse below one staff.
#[derive(Clone)]
struct TextLine {
    staff: usize,
    verse: usize,
    /// Middle of the letters in the view.
    y: f32,
    words: Vec<Word>,
}

/// Syllable or word between two gaps.
#[derive(Clone)]
struct Word {
    x0: f32,
    x1: f32,
    text: String,
    score: f32,
    hyphen: bool,
    /// How much lower it stands than its line
    dy: f32,
    /// The number of the verse in front of it
    number: Option<VerseNumber>,
}

/// Joins words that were divided because both parts stand below notes of their own, if the page has the whole word elsewhere,
/// as "ye a" beside "yea". `x`: height of the small letters
fn join_torn(rows: &mut [Row], x: f32) {
    /// Largest gap, in x-heights
    const NEAR: f32 = 0.45;
    const SURE: f32 = 0.6;
    /// Smaller than between two words
    const TIGHT: f32 = 0.3;
    /// So sure are the beginning of a word and what is none
    const CERTAIN: f32 = 0.8;
    const GUESS: f32 = 0.3;
    /// A word can fall into so many parts.
    const PARTS: usize = 3;
    let text = |c: &Chunk| bare(&c.text).to_lowercase();
    let whole = rows.iter().flat_map(|r| &r.chunks).filter(|c| c.sure > SURE);
    let whole: HashSet<String> = whole.map(text).collect();
    let near = |p: &[Chunk]| {
        let apart = p[0].hyphen || p[0].mark.is_some() || p[1].x0 - p[0].x1 > NEAR * x;
        !apart && p[0].text.ends_with(char::is_alphabetic) && p[1].text.starts_with(char::is_alphabetic)
    };
    for r in rows {
        let mut k = 0;
        while k < r.chunks.len() {
            // Letters without any gap are one word at two notes. What was read there alone is a guess.
            let gap = |p: &[Chunk]| p[1].x0 - p[0].x1;
            let torn = |p: &&[Chunk]| near(p) && gap(p) < TIGHT * x && p[0].sure > CERTAIN && p[1].sure < GUESS;
            if let Some(clearest) = r.chunks.get(k..k + 2).filter(torn).and_then(|p| p[1].clearest()) {
                r.chunks[k + 1].text = clearest.to_string();
                let rest = r.chunks.remove(k + 1);
                r.chunks[k].append(rest);
            }
            let fits = |&n: &usize| {
                let parts = r.chunks.get(k..k + n);
                parts.is_some_and(|p| p.windows(2).all(near) && whole.contains(&p.iter().map(text).collect::<String>()))
            };
            let count = (2..=PARTS).rev().find(fits).unwrap_or(1);
            let rest: Vec<Chunk> = r.chunks.drain(k + 1..k + count).collect();
            rest.into_iter().for_each(|c| r.chunks[k].append(c));
            k += 1;
        }
    }
}

/// Removes headings and names of voices among lyrics in a language that the lists cover: hardly any of their words is known,
/// and most of them cannot be read well.
/// `played`: text below this strip belongs to an accompaniment if in doubt, see [`accompaniment`].
fn drop_unknown(rows: &mut Vec<Row>, played: impl Fn(usize) -> bool) {
    // Without a hyphen beside it, a syllable is a word.
    let is_known = |c: &&Chunk| {
        let known = |t: &str| if c.part { is_known(t) } else { is_word(t) };
        known(bare(&c.text)) || known(&bare(&c.text).to_lowercase())
    };
    let count: usize = rows.iter().map(|r| r.words().count()).sum();
    let all: usize = rows.iter().map(|r| r.words().filter(is_known).count()).sum();
    if 2 * all > count {
        let least = |r: &Row| r.words().count().div_ceil(if played(r.strip) { 2 } else { 3 });
        // Those that stand among known ones elsewhere are words of the song as well, even if no list has them.
        let text = |c: &Chunk| bare(&c.text).to_lowercase();
        let sung = rows
            .iter()
            .filter(|r| r.words().filter(is_known).count() >= least(r).max(2));
        let sung: HashSet<String> = sung.flat_map(|r| r.words().map(text)).collect();
        let known = |r: &Row| r.words().filter(is_known).count();
        // One of them alone can be there by chance.
        let familiar =
            |r: &Row| 2 * r.words().filter(|c| is_known(c) || sung.contains(&text(c))).count() > r.words().count();
        let clear = |r: &Row, sure: f32| 2 * r.words().filter(|c| c.sure >= sure).count() > r.words().count();
        // As in "fum fum fum, the night", where each of both is too few
        let clear_or_known =
            |r: &Row| 2 * r.words().filter(|c| c.sure >= 0.9 || is_known(c)).count() > r.words().count();
        // As in "fum, fum, fum!", unlike the names of voices and signs
        let repeated = |r: &Row| {
            let long = || r.words().filter(|c| bare(&c.text).chars().count() > 1);
            let again = |c: &&Chunk| long().filter(|o| text(o) == text(c)).count() > 1;
            long().any(|c| c.text.ends_with([',', '!', '?', ';']) && again(&c))
        };
        let kept: Vec<bool> = (rows.iter())
            .map(|r| {
                r.words().count() < 3
                    || known(r) >= least(r)
                    || clear_or_known(r)
                    || familiar(r)
                    || repeated(r) && clear(r, 0.6)
            })
            .collect();
        let mut kept = kept.into_iter();
        rows.retain(|_| kept.next().unwrap_or(false));
    }
}

/// Where nobody sings, numbers of measures and trills can look like a syllable or two. If no line of the page has more, only
/// clear words are sung.
fn drop_lonely(lines: &mut Vec<TextLine>) {
    const FEW: usize = 3;
    let clear = |w: &Word| {
        let word = bare(&w.text);
        w.score >= 0.9 && word.chars().count() > 1 && (is_word(word) || is_word(&word.to_lowercase()))
    };
    // Stems look like single strokes.
    let few = |l: &TextLine| l.words.iter().filter(|w| !matches!(bare(&w.text), "l" | "I")).count() < FEW;
    if lines.iter().all(few) {
        lines.retain(|l| l.words.iter().all(clear));
    }
}

/// Lines at different heights that only stand beside one another are not two verses if there are no two verses above one
/// another on the whole page.
fn join_verses(lines: &mut [TextLine]) {
    let ends = |l: &TextLine| {
        let x0 = l.words.iter().map(|w| w.x0).fold(f32::MAX, f32::min);
        (x0, l.words.iter().map(|w| w.x1).fold(f32::MIN, f32::max))
    };
    let meet = |a: &TextLine, b: &TextLine| {
        let ((a0, a1), (b0, b1)) = (ends(a), ends(b));
        a.staff == b.staff && a0 < b1 && b0 < a1
    };
    if (0..lines.len()).all(|i| lines[..i].iter().all(|l| !meet(l, &lines[i]))) {
        lines.iter_mut().for_each(|l| l.verse = 0);
    }
}

/// The strips between the two lowest staves of systems where others sing, like those of a piano below a choir, and whether
/// the two staves are certainly one instrument. If not, nothing may be sung below the lowest one.
fn accompaniment(rows: &[Row], strips: &[Strip], systems: &[System]) -> HashMap<usize, bool> {
    /// Words of a line that is certainly sung
    const SUNG: usize = 4;
    let words = |staff: usize| {
        let own = rows.iter().filter(|r| strips[r.strip].staff == staff);
        own.map(|r| r.words().count()).max().unwrap_or(0)
    };
    let one = |i: usize| {
        let staff = strips[i].staff;
        let system = systems.iter().find(|y| y.staves.contains(&staff))?;
        let part = system.parts.iter().any(|p| p.start == staff && p.end == staff + 2);
        let lowest = staff + 2 == system.staves.end && (part || words(staff + 1) == 0);
        let others = system.staves.start..staff;
        (lowest && others.clone().any(|o| words(o) >= SUNG)).then_some((i, part))
    };
    (0..strips.len()).filter_map(one).collect()
}

/// Does a misread word have all letters of a long term in their order, and hardly any others?
fn has_all_of(term: &str, word: &str) -> bool {
    const LONG: usize = 9;
    const OTHERS: usize = 2;
    let mut letters = word.chars();
    let (count, all) = (term.chars().count(), word.chars().count());
    count >= LONG && all <= count + OTHERS && term.chars().all(|t| letters.any(|l| l == t))
}

/// The word without the marks around it
pub(crate) fn bare(text: &str) -> &str {
    text.trim_matches(|c: char| !c.is_alphabetic())
}

/// Joins lines at slightly different heights that stand beside one another, see [`parts`]: lines of one verse stand a bit
/// higher where there is a second one below them.
fn join_parts(rows: &mut Vec<Row>, x: f32) {
    /// Largest distance of two lines of the same verse, in x-heights
    const NEAR: f32 = 2.4;
    /// Two verses stand about so far above and below a single one beside them.
    const LOWER: f32 = 0.7;
    let inside = |(x0, x1): (f32, f32), c: &Chunk| (x0..x1).contains(&((c.x0 + c.x1) / 2.0));
    let typical = typical(rows);
    rows.retain(|r| r.own.is_none() || r.is_clear(typical) && !r.is_direction(x));
    // What was read there at the height of the line beside them is no word.
    let parts: Vec<(usize, f32, (f32, f32))> = rows
        .iter()
        .filter_map(|r| Some((r.strip, r.baseline, r.own?)))
        .collect();
    for r in rows.iter_mut() {
        for &(strip, baseline, own) in &parts {
            let distance = (r.baseline - baseline).abs();
            if r.strip == strip && r.own != Some(own) && distance < HIDING * x {
                r.chunks.retain(|c| !inside(own, c));
            }
        }
    }
    rows.retain(|r| r.own.is_none() || !r.chunks.is_empty());
    let meets = |a: &Row, b: &Row| match (a.own, b.own) {
        (Some(own), _) => b.words().any(|c| inside(own, c)),
        (_, Some(own)) => a.words().any(|c| inside(own, c)),
        _ => true,
    };
    // The verse of each line
    let mut verses: Vec<usize> = Vec::new();
    for (i, r) in rows.iter().enumerate() {
        let above = || (0..i).filter(|&k| rows[k].strip == r.strip);
        let lowest = above().filter(|&k| meets(&rows[k], r)).map(|k| verses[k] + 1).max();
        let beside = above().filter(|&k| r.baseline - rows[k].baseline < NEAR * x && !meets(&rows[k], r));
        let next = above().map(|k| verses[k] + 1).max().unwrap_or(0);
        // Where only the lower one of two lines was found, it is still the second verse.
        let last = !rows.iter().any(|o| {
            o.strip == r.strip && o.baseline > r.baseline && o.baseline - r.baseline < NEAR * x && o.is_clear(typical)
        });
        let lower = |k: usize| r.own.is_some() && last && r.baseline - rows[k].baseline > LOWER * x;
        let beside = beside.map(|k| verses[k] + usize::from(lower(k)));
        let verse = lowest.or(beside.max()).unwrap_or(next);
        verses.push(verse);
    }
    let mut out: Vec<Row> = Vec::new();
    let mut places: HashMap<(usize, usize), usize> = HashMap::new();
    for (r, verse) in std::mem::take(rows).into_iter().zip(verses) {
        match places.get(&(r.strip, verse)) {
            Some(&k) => out[k].add(r),
            None => {
                places.insert((r.strip, verse), out.len());
                out.push(r);
            }
        }
    }
    *rows = out;
}

/// A "B" behind a vowel within a word is an "ß", as in "sü-ßes". `before`: the syllable before it in the same word
fn with_sharp_s(before: &str, text: &str) -> String {
    let mut last = before.chars().last();
    let mut chars = text.chars().peekable();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        let vowel = last.is_some_and(|l| l.is_lowercase() && (is_vowel(l) || "äöü".contains(l)));
        let small = chars.peek().is_none_or(|n| !n.is_uppercase());
        out.push(if c == 'B' && vowel && small { 'ß' } else { c });
        last = Some(c);
    }
    out
}

/// A hyphen can be missing in print, or touch a letter. Two syllables of a known word, or of one that mostly has its hyphen on
/// the page, belong together unless both are words themselves. So do those of one word that was divided at its notes.
fn add_hyphens(rows: &mut [Row], x: f32) {
    /// Between two words there is a wider gap, in x-heights.
    const NEAR: f32 = 0.22;
    let text = |c: &Chunk| bare(&c.text).replace('’', "'").to_lowercase();
    // How often each pair has one, compared with those without
    let mut divided: HashMap<(String, String), i32> = HashMap::new();
    for p in rows.iter().flat_map(|r| r.chunks.windows(2)) {
        *divided.entry((text(&p[0]), text(&p[1]))).or_default() += if p[0].hyphen { 1 } else { -1 };
    }
    for r in rows {
        // Behind the end of a sentence, it is only the line that shows how long the last syllable is held.
        if let Some(last) = r.chunks.last_mut() {
            last.hyphen &= last.mark.is_none_or(|m| m.0 != '.') && !last.text.ends_with('.');
        }
        for k in 1..r.chunks.len() {
            let (a, b) = (&r.chunks[k - 1], &r.chunks[k]);
            if a.hyphen || a.mark.is_some() || !a.text.ends_with(char::is_alphabetic) {
                continue;
            }
            let pair = (text(a), text(b));
            // Behind a word, a syllable with a hyphen begins the next one, as in "to re-joice".
            let words = is_word(&pair.0) && (b.hyphen || is_word(&pair.1));
            let part = |t: &str| is_known(t) && !is_word(t);
            let whole =
                b.x0 - a.x1 < NEAR * x && is_known(&pair.0) && is_known(&pair.1) && (part(&pair.0) || part(&pair.1));
            r.chunks[k - 1].hyphen = !words && (known_pairs().contains(&pair) || divided[&pair] > 0 || whole);
        }
    }
}

/// Corrects words and hyphens that differ from those of other staves. `place`: the staff of a strip and its system.
fn agree(strips: &[Strip], rows: &mut [Row], x: f32, place: impl Fn(usize) -> (usize, usize)) {
    agree_on_hyphens(rows, x, &place);
    complete_words(rows);
    agree_on_words(strips, rows, x, &place);
    // Only now all of them have the same words.
    agree_on_hyphens(rows, x, &place);
}

/// The staves of a choir often sing the same words at the same time, and then all of them have the same hyphens. `place`: as
/// for [`agree`]
fn agree_on_hyphens(rows: &mut [Row], x: f32, place: impl Fn(usize) -> (usize, usize)) {
    /// Largest distance of the middles, in x-heights
    const NEAR: f32 = 1.5;
    struct Syllable {
        place: (usize, usize),
        middle: f32,
        text: String,
        next: Option<String>,
        hyphen: bool,
    }
    let text = |c: &Chunk| bare(&c.text).to_lowercase();
    let all: Vec<Syllable> = rows
        .iter()
        .flat_map(|r| {
            r.chunks.iter().enumerate().map(|(i, c)| Syllable {
                place: place(r.strip),
                middle: (c.x0 + c.x1) / 2.0,
                text: text(c),
                next: r.chunks.get(i + 1).map(text),
                hyphen: c.hyphen,
            })
        })
        .collect();
    for (c, own) in rows.iter_mut().flat_map(|r| &mut r.chunks).zip(&all) {
        let same = |o: &&Syllable| {
            o.place.1 == own.place.1
                && o.place.0 != own.place.0
                && (o.text == own.text && o.next == own.next)
                && (o.middle - own.middle).abs() < NEAR * x
        };
        // Lines behind the last syllable of a word can look like hyphens.
        let ends = c.mark.is_some() || c.text.ends_with(|sign| ".,;:!?".contains(sign));
        if own.text.is_empty() || ends && !c.hyphen {
            continue;
        }
        let (with, without): (Vec<_>, Vec<_>) = all.iter().filter(same).chain([own]).partition(|o| o.hyphen);
        // Hyphens are overlooked more often than specks look like them, except between two words.
        let next = own.next.as_deref().unwrap_or("");
        let words =
            is_word(&own.text) && is_word(next) && !known_pairs().contains(&(own.text.clone(), next.to_string()));
        c.hyphen = with.len() * if words { 1 } else { 2 } >= without.len() && !with.is_empty();
    }
}

/// Takes the reading that other staves of a choir have at the same place, or that stands between the same syllables elsewhere,
/// if the print allows it. `place`: as for [`agree`]
fn agree_on_words(strips: &[Strip], rows: &mut [Row], x: f32, place: impl Fn(usize) -> (usize, usize)) {
    /// Largest distance of the beginnings, in x-heights
    const NEAR: f32 = 0.7;
    /// So many others have to agree, and so sure they have to be.
    const OTHERS: usize = 2;
    const SURE: f32 = 0.6;
    /// Nothing speaks for a reading that is less sure.
    const UNSURE: f32 = 0.5;
    /// Largest difference of the ink that the readings explain, and the same if both are known
    const ALIKE: f32 = 3.5;
    const BOTH_KNOWN: f32 = 1.0;
    struct Syllable {
        place: (usize, usize),
        ends: (f32, f32),
        text: String,
        before: Option<String>,
        next: Option<String>,
        /// Where the next one begins
        room: f32,
        sure: f32,
    }
    let text = |c: &Chunk| bare(&c.text).to_string();
    let all: Vec<Syllable> = rows
        .iter()
        .flat_map(|r| {
            r.chunks.iter().enumerate().map(|(i, c)| Syllable {
                place: place(r.strip),
                ends: (c.x0, c.x1),
                text: text(c),
                before: r.chunks[..i].last().map(text),
                next: r.chunks.get(i + 1).map(text),
                room: r.chunks.get(i + 1).map_or(f32::MAX, |c| c.x0),
                sure: c.sure,
            })
        })
        .collect();
    let chunks = rows.iter_mut().flat_map(|r| {
        let (strip, baseline) = (r.strip, r.baseline);
        r.chunks.iter_mut().map(move |c| (strip, baseline, c))
    });
    for ((strip, baseline, c), own) in chunks.zip(&all) {
        let same = |o: &&Syllable| {
            let beside =
                o.place.1 == own.place.1 && o.place.0 != own.place.0 && (o.ends.0 - own.ends.0).abs() < NEAR * x;
            let around = [(&o.before, &own.before), (&o.next, &own.next)];
            let around = around.iter().filter(|(a, b)| a == b && a.is_some()).count();
            o.sure > SURE && (beside && around > 0 || around == 2)
        };
        let others: Vec<&Syllable> = all.iter().filter(|o| !std::ptr::eq(*o, own)).filter(same).collect();
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for o in &others {
            *counts.entry(&o.text).or_default() += 1;
        }
        let Some((&most, &count)) = counts.iter().max_by_key(|c| c.1) else {
            continue;
        };
        if own.text.is_empty() || count < OTHERS || 2 * count <= others.len() || counts.contains_key(own.text.as_str())
        {
            continue;
        }
        let (small, other) = (own.text.to_lowercase(), most.to_lowercase());
        let least = if is_known(&small) { BOTH_KNOWN } else { ALIKE };
        let alike = small != other && c.near(least).any(|o| bare(&o.0) == most);
        let unsure = own.sure < UNSURE && distance(&small, &other) < 2;
        // The end of a word can be lost if something touches it.
        let widths = others.iter().filter(|o| o.text == most).map(|o| o.ends.1 - o.ends.0);
        let end = c.x0 + widths.fold(f32::MAX, f32::min);
        let touched =
            other.starts_with(&small) && end < own.room && strips[strip].has_ink_between(c.x1, end, baseline, x);
        if alike || unsure || touched {
            let marks = &c.text[c.text.trim_end_matches(|c: char| !c.is_alphabetic()).len()..];
            c.text = [most, marks].concat();
            if touched {
                c.x1 = end;
            }
        }
    }
}

/// The number of letters that differ, are missing or too many
pub(crate) fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, c) in a.chars().enumerate() {
        let mut last = i;
        row[0] = i + 1;
        for (j, other) in b.iter().enumerate() {
            let changed = last + usize::from(c != *other);
            last = row[j + 1];
            row[j + 1] = changed.min(last + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

/// Is it a word, or one with an "s" behind it? In small letters
fn is_whole(text: &str) -> bool {
    is_prose_word(text) || text.strip_suffix('s').is_some_and(is_prose_word)
}

/// Reads a syllable again if another reading that is nearly as good makes a known word together with those beside it.
fn complete_words(rows: &mut [Row]) {
    /// Largest difference of the ink that the readings explain
    const NEAR: f32 = 2.5;
    /// Short words resemble too many others.
    const LETTERS: usize = 6;
    for r in rows {
        let mut start = 0;
        for end in 1..=r.chunks.len() {
            if r.chunks[end - 1].hyphen && end < r.chunks.len() {
                continue;
            }
            let word = &mut r.chunks[start..end];
            start = end;
            let whole = |k: usize, text: &str| {
                let parts = word
                    .iter()
                    .enumerate()
                    .map(|(i, c)| bare(if i == k { text } else { &c.text }));
                let whole = parts.collect::<String>().to_lowercase();
                whole.chars().count() >= LETTERS && is_whole(&whole)
            };
            if word.len() < 2 || whole(0, &word[0].text) {
                continue;
            }
            let others = word.iter().enumerate().flat_map(|(k, c)| {
                c.near(NEAR)
                    .filter(|o| distance(&o.0, &c.text) == 1)
                    .map(move |o| (k, o))
            });
            // A syllable that is known can belong to a word that is not.
            let others = others.filter(|(k, o)| !word[*k].expected || o.1 < 0.0);
            let found = others
                .filter(|(k, o)| whole(*k, &o.0))
                .min_by(|a, b| a.1.1.total_cmp(&b.1.1));
            if let Some((k, text)) = found.map(|(k, o)| (k, o.0.clone())) {
                word[k].text = text;
            }
        }
    }
}

/// Reads the text below all staves. The symbols are needed to tell letters from them.
pub(crate) fn read_text(
    level: &GrayImage,
    views: &[CleanStaff],
    systems: &[System],
    heads: &[NoteHead],
    known: &Known,
    curves: &[Curve],
    chords: &[ChordSymbol],
) -> Text {
    // Handwriting has no fixed shapes.
    if views.is_empty() || views.iter().any(|v| v.written) {
        return Text::default();
    }
    let mut strips: Vec<Strip> = (0..views.len())
        .filter_map(|i| Strip::new(level, views, i, false, &taken(views, i, heads, known, curves, chords)))
        .collect();
    let s = views[0].spacing;
    let small = x_height(&strips, s);
    for strip in &mut strips {
        let i = strip.staff;
        let inside = systems
            .iter()
            .any(|s| s.staves.contains(&i) && s.staves.contains(&(i + 1)));
        let next = next_verse(&baselines(strip, small));
        if inside && let Some((at, room)) = next.filter(|(at, _)| *at > strip.height as f32) {
            let taken = taken(views, i, heads, known, curves, chords);
            let whole = Strip::new(level, views, i, true, &taken);
            let found = |w: &Strip| baselines(w, small).iter().any(|b| (b - at).abs() < room);
            if let Some(whole) = whole.filter(found) {
                *strip = whole;
            }
        }
    }
    darken(&mut strips);
    let x = size_of_letters(&strips, s);
    let sung = Notes::new(views, heads, curves);
    // Strip, baseline and ends
    let mut lines: Vec<(usize, f32, Ends)> = Vec::new();
    let all: Vec<Vec<f32>> = strips.iter().map(|strip| baselines(strip, x)).collect();
    let verse = verse_distance(&all, x);
    for (i, (strip, whole)) in strips.iter().zip(all).enumerate() {
        let mut parts = parts(strip, &whole, x);
        if let Some(verse) = verse {
            add_first_verses(strip, &whole, &mut parts, x, verse);
        }
        let mut own: Vec<_> = whole.into_iter().map(|b| (i, b, None)).collect();
        own.extend(parts.into_iter().map(|(b, own)| (i, b, Some(own))));
        own.sort_by(|a, b| a.1.total_cmp(&b.1));
        lines.extend(own);
    }
    for (i, strip) in strips.iter_mut().enumerate() {
        let own: Vec<f32> = lines.iter().filter(|l| l.0 == i).map(|l| l.1).collect();
        strip.uncover(&own, x);
        strip.cut_hyphens(&own, x);
    }
    let whole = lines.iter().filter(|l| l.2.is_none());
    let gap = word_gap(whole.map(|&(i, b, _)| on_line(&strips[i], b, x, None)), x);
    let row = |&(strip, baseline, own): &(usize, f32, Ends)| Row {
        strip,
        baseline,
        own,
        chunks: chunks(
            &strips[strip],
            (baseline, own),
            x,
            gap,
            &sung.below[strips[strip].staff],
            s,
        ),
    };
    let mut rows: Vec<Row> = lines.iter().map(row).collect();
    // Above the first staff, there is no other one whose strip has the words of its upper voice.
    let upmost = strips.len();
    if let Some((strip, own)) = words_above(
        level,
        views,
        &taken(views, 0, heads, known, curves, chords),
        &sung,
        (x, gap),
    ) {
        strips.push(strip);
        rows.extend(own.into_iter().map(|r| Row { strip: upmost, ..r }));
    }
    if rows.is_empty() {
        return Text::default();
    }
    let system: Vec<usize> = (0..views.len())
        .map(|i| systems.iter().position(|y| y.staves.contains(&i)).unwrap_or(usize::MAX))
        .collect();
    drop_specks(&strips, &mut rows, x);
    read_rows(&strips, &mut rows, x, &system, (&sung.below, s));
    split_words(&strips, &mut rows, (&sung.below, s), Again::Never);
    name_strokes(&strips, &mut rows, &sung.below, 0.7 * x, s);
    for r in &mut rows {
        for c in &mut r.chunks {
            c.add_apostrophe(&strips[r.strip], r.baseline, x, |t| {
                is_known(&t.replace('’', "'").to_lowercase())
            });
        }
    }
    for r in &mut rows {
        for c in &mut r.chunks {
            c.add_low_mark(&strips[r.strip], r.baseline, x, |t| {
                is_known(&t.replace('’', "'").to_lowercase())
            });
        }
        for i in 1..r.chunks.len() {
            let (words, next) = r.chunks.split_at_mut(i);
            words[i - 1].add_mark_of(&mut next[0], &strips[r.strip], r.baseline, x);
        }
    }
    join_torn(&mut rows, x);
    join_parts(&mut rows, x);
    add_hyphens(&mut rows, x);
    agree(&strips, &mut rows, x, |strip| {
        let staff = strips[strip].staff;
        (staff, system[staff])
    });
    for r in &mut rows {
        for i in 0..r.chunks.len() {
            let before = r.chunks[..i].last().filter(|c| c.hyphen).map(|c| c.text.clone());
            let c = &mut r.chunks[i];
            c.text = with_sharp_s(before.as_deref().unwrap_or(""), &c.text);
        }
    }
    let first: Vec<char> = rows.iter().flat_map(|r| &r.chunks).filter_map(Chunk::opening).collect();
    for c in rows.iter_mut().flat_map(|r| &mut r.chunks) {
        c.add_mark();
        c.add_around(&first);
    }
    let mut print = None;
    verse_numbers::find(&strips, views, &mut rows, x, &mut print);
    let system_of = |r: &Row| system[strips[r.strip].staff];
    let (terms, mut rows): (Vec<Row>, Vec<Row>) = rows.into_iter().partition(|r| r.is_direction(x));
    rows.retain(|r| !terms.iter().any(|t| system_of(t) == system_of(r) && r.is_part_of(t, x)));
    for r in &mut rows {
        let view = &views[strips[r.strip].staff];
        let left = view
            .geometry
            .from_page(view.staff.x0, view.staff.center_y(view.staff.x0))
            .0;
        r.chunks.retain(|c| !c.is_margin(left, s));
    }
    for r in &mut rows {
        r.chunks
            .retain(|c| c.hyphen || c.text.chars().count() < 3 || c.has_letters());
    }
    let title = |r: &Row| r.strip == upmost && !r.chunks.iter().any(|c| c.hyphen) && !is_repeated(r, &rows);
    let titles: Vec<bool> = rows.iter().map(title).collect();
    let mut titles = titles.into_iter();
    rows.retain(|_| !titles.next().unwrap_or(false));
    let played = accompaniment(&rows, &strips, systems);
    // One word that is not divided, like "Alle" above the next staff
    let sung_beside = |r: &Row| {
        let system = |r: &Row| system[strips[r.strip].staff];
        rows.iter()
            .any(|o| o.strip != r.strip && system(o) == system(r) && o.words().count() > 3)
    };
    let directions: Vec<bool> = rows.iter().map(|r| r.is_undivided(x) && sung_beside(r)).collect();
    let mut direction = directions.into_iter();
    rows.retain(|_| !direction.next().unwrap_or(false));
    drop_unknown(&mut rows, |strip| played.contains_key(&strip));
    // A few words between two staves of one instrument are directions.
    rows.retain(|r| r.words().count() > 3 || played.get(&r.strip) != Some(&true));
    let typical = typical(&rows);
    /// From the staff to its first verse, in staff spacings.
    const MAX_DISTANCE: f32 = 10.5;
    let mut verses = vec![0; views.len()];
    // Staves where the verses end, because text that is not sung follows
    let mut ended: HashSet<usize> = HashSet::new();
    let mut lines = Vec::new();
    let word = |c: &&Chunk| Word {
        x0: c.x0,
        x1: c.x1,
        // No syllable begins like that, but a W can look like it.
        text: whole_w(&c.text).replace("vv", "w").replace("Vh", "Wh"),
        score: c.sure,
        hyphen: c.hyphen,
        dy: c.dy,
        number: c.number.clone(),
    };
    // Those above the upper voice of a staff
    let mut upper: Vec<TextLine> = Vec::new();
    let pitch = line_pitch(&rows, x);
    // Songs with close notes can look like running text, but they have words in other systems, too.
    let last_one = |r: &Row| strips[r.strip].staff + 1 == views.len();
    // Stems are no words.
    let few = |r: &Row| r.words().filter(|c| !c.is_stroke()).count() < Row::TEXT;
    let footnotes = systems.len() > 1 && rows.iter().all(|r| last_one(r) || few(r));
    let kind = |staff: usize| {
        let own = systems.iter().find(|s| s.staves.contains(&staff));
        own.map(|s| (staff - s.staves.start, s.staves.len()))
    };
    // The notes of a line above it and below it
    let notes = |r: &Row| {
        let staff = strips[r.strip].staff;
        let ends: Vec<(f32, f32)> = r.words().map(|c| (c.x0, c.x1)).collect();
        let y = strips[r.strip].top + r.baseline - 0.6 * x;
        let here = assign(&ends, &sung.below[staff].iter().collect::<Vec<_>>(), s);
        let there: Vec<_> = ends.iter().map(|&e| beside(views, staff, e, y)).collect();
        let there = assign(&there, &sung.above[staff + 1].iter().collect::<Vec<_>>(), s);
        (ends, here, there)
    };
    let is_lower = |upper: &Row, r: &Row| {
        let events = &sung.above[strips[r.strip].staff + 1];
        r.is_line_for_next((&notes(upper), &notes(r)), events, typical)
    };
    // Kinds of staves with a line for the voices above it and one for those below it
    let shared: HashSet<Option<(usize, usize)>> = rows
        .windows(2)
        .filter(|p| p[0].strip == p[1].strip && p[0].strip != upmost && !last_one(&p[0]))
        .filter(|p| is_lower(&p[0], &p[1]))
        .map(|p| kind(strips[p[0].strip].staff))
        .collect();
    let mut last: Option<(usize, f32)> = None;
    // Lines of each strip, with their ends, and the pieces of their words
    let mut read: Vec<Place> = Vec::new();
    let mut taken: HashSet<(usize, u32)> = HashSet::new();
    for r in &rows {
        let staff = strips[r.strip].staff;
        let mut words: Vec<&Chunk> = r.words().collect();
        let ends: Vec<(f32, f32)> = words.iter().map(|c| (c.x0, c.x1)).collect();
        if r.strip == upmost {
            let places = assign(&ends, &sung.above[staff].iter().collect::<Vec<_>>(), s);
            if r.is_sung(&places, &sung.above[staff], typical) {
                let words = words.iter().filter(|c| !c.is_guess(typical));
                upper.push(TextLine {
                    staff,
                    verse: 0,
                    y: strips[r.strip].top + r.baseline - 0.6 * x,
                    words: joined(words.map(word).collect(), 0.7 * x),
                });
                read.push(r.place());
            }
            continue;
        }
        let mut places = assign(&ends, &sung.below[staff].iter().collect::<Vec<_>>(), s);
        let y = strips[r.strip].top + r.baseline - 0.6 * x;
        let next = staff + 1;
        let mut split = false;
        if next < views.len() && !words.is_empty() {
            // The same line in the view of the next staff
            let (from, to) = (&views[staff].geometry, &views[next].geometry);
            let middle = from.to_page((ends[0].0 + ends[ends.len() - 1].1) / 2.0, y);
            let ends: Vec<(f32, f32)> = ends.iter().map(|&e| beside(views, staff, e, y)).collect();
            let near = assign(&ends, &sung.above[next].iter().collect::<Vec<_>>(), s);
            let count = |places: &[Option<usize>]| places.iter().flatten().count();
            let sung_here = !ended.contains(&staff) && r.is_sung(&places, &sung.below[staff], typical);
            // Verses of the same staff stand close together.
            let apart = last.is_some_and(|(s, above)| s == staff && y - above > 1.6 * pitch);
            let own = to.from_page(middle.0, middle.1).1;
            let closer = to.line_y(0) - own < y - from.line_y(LINES - 1);
            let fits = r.is_sung(&near, &sung.above[next], typical);
            // The staff above can have rests.
            let elsewhere = !sung_here && (closer || count(&places) < count(&near));
            let second = shared.contains(&kind(staff)) && last.is_some_and(|l| l.0 == staff);
            let second = second && near.iter().all(Option::is_some);
            let to_next = |mut range: Range<usize>| {
                // The number of the verse or of the measure
                range.start += if range.start == 0 { labels(&words, &near) } else { 0 };
                let spots = words[range.clone()].iter().zip(&ends[range]);
                let words = spots.filter(|(c, _)| !c.is_guess(typical)).map(|(c, e)| Word {
                    x0: e.0,
                    x1: e.1,
                    ..word(c)
                });
                TextLine {
                    staff: next,
                    verse: 0,
                    y: own,
                    words: joined(words.collect(), 0.7 * x),
                }
            };
            // The staves can also take turns within the line.
            let turns = (!sung_here && !ended.contains(&staff) && r.is_text(typical)).then(|| turns(&places, &near));
            if let Some((here, there)) = turns.flatten() {
                upper.push(to_next(there));
                read.push(r.place());
                taken.extend(r.pieces());
                (words, places) = (words[here.clone()].to_vec(), places[here].to_vec());
                split = true;
            } else if fits && (elsewhere || second || closer && apart && count(&near) >= count(&places)) {
                upper.push(to_next(0..words.len()));
                read.push(r.place());
                taken.extend(r.pieces());
                if closer || second || ended.contains(&staff) || !sings_along(&places, &sung.below[staff]) {
                    continue;
                }
                words = words
                    .iter()
                    .zip(&places)
                    .filter(|w| w.1.is_some())
                    .map(|w| *w.0)
                    .collect();
                places.retain(Option::is_some);
                split = true;
            }
        }
        let running = footnotes && r.is_running(&sung.below[staff], x, s);
        if !split && (running || !r.is_sung(&places, &sung.below[staff], typical)) {
            if words.len() >= Row::TEXT && r.is_text(typical) {
                ended.insert(staff);
            }
            continue;
        }
        // The first verse stands close to its staff, unlike the imprint of the page.
        if verses[staff] == 0 && y - views[staff].geometry.line_y(LINES - 1) > MAX_DISTANCE * s {
            continue;
        }
        if ended.contains(&staff) {
            continue;
        }
        // The number of the verse, also in brackets
        let number = labels(&words, &places);
        let words = words[number..].iter().filter(|c| !c.is_guess(typical));
        let words = joined(words.map(word).collect(), 0.7 * x);
        if !words.is_empty() {
            lines.push(TextLine {
                staff,
                verse: verses[staff],
                y,
                words,
            });
            verses[staff] += 1;
            last = Some((staff, y));
            read.push(r.place());
            taken.extend(r.pieces());
        }
    }
    // A verse can begin with a single word at the end of a system.
    let below = |staff: usize| views[staff].geometry.line_y(LINES - 1) - 0.6 * x;
    let usual: Vec<(usize, f32)> = lines
        .iter()
        .filter(|l| l.words.len() > 2)
        .map(|l| (l.staff, l.y - below(l.staff)))
        .collect();
    let mut single: Vec<Row> = Vec::new();
    for (i, strip) in strips.iter().enumerate().filter(|s| s.0 != upmost && !usual.is_empty()) {
        let staff = strip.staff;
        let same = usual
            .iter()
            .filter(|l| kind(l.0) == kind(staff))
            .map(|l| below(staff) + l.1);
        // Words that stand closer to the next staff can be a direction for it.
        let middle = views.get(staff + 1).map(|_| {
            let g = &views[staff].geometry;
            let (px, py) = views[staff + 1]
                .geometry
                .to_page(0.0, views[staff + 1].geometry.line_y(0));
            (g.from_page(px, py).1 + g.line_y(LINES - 1)) / 2.0
        });
        let place = Usual {
            baselines: same.map(|y| y + 0.6 * x - strip.top).collect(),
            lowest: middle.map_or(f32::MIN, |y| y + 0.6 * x - strip.top),
        };
        let own: Vec<_> = read
            .iter()
            .filter(|r| r.strip == i)
            .map(|r| (r.baseline, r.ends))
            .collect();
        for (b, ends) in single_words(strip, &own, &place, x, &sung.below[staff], s) {
            single.push(Row {
                strip: i,
                baseline: b,
                own: None,
                chunks: chunks(strip, (b, Some(ends)), x, gap, &sung.below[staff], s),
            });
        }
        single.retain(|r| !r.pieces().any(|p| taken.contains(&p)));
    }
    if !single.is_empty() {
        /// Lines that show the font
        const SAMPLES: usize = 6;
        let mut samples: Vec<&Row> = rows.iter().filter(|r| r.strip != upmost).collect();
        samples.sort_by_key(|r| std::cmp::Reverse(r.chunks.len()));
        let places: Vec<(usize, f32)> = single.iter().map(|r| (r.strip, r.baseline)).collect();
        single.extend(samples.into_iter().take(SAMPLES).cloned());
        read_rows(&strips, &mut single, x, &system, (&sung.below, s));
        verse_numbers::find(&strips, views, &mut single, x, &mut print);
        for mut r in single.into_iter().filter(|r| places.contains(&(r.strip, r.baseline))) {
            let held = matches!(&r.chunks[..], [c] if is_held(&strips[r.strip], c.x1, r.baseline, x));
            r.chunks.iter_mut().for_each(|c| {
                if held {
                    c.prefer_vocalise();
                }
                c.add_mark();
                c.add_around(&first);
            });
            let sure = |c: &Chunk| c.is_clear(held) && !c.is_guess(typical);
            let long = |c: &Chunk| bare(&c.text).chars().count() > 1;
            // The end of a direction like "(without words)" whose beginning is known
            let signs = |sign: char| r.chunks.iter().filter(|c| c.text.contains(sign)).count();
            let is_whole = signs('(') == signs(')');
            let staff = strips[r.strip].staff;
            if is_whole && r.chunks.iter().all(sure) && r.chunks.iter().any(long) && !r.is_direction(x) {
                let y = strips[r.strip].top + r.baseline - 0.6 * x;
                let verse = lines.iter().filter(|l| l.staff == staff && l.y < y).count();
                let words = r.chunks.iter().map(|c| word(&c)).collect();
                for l in lines.iter_mut().filter(|l| l.staff == staff && l.verse >= verse) {
                    l.verse += 1;
                }
                lines.push(TextLine { staff, verse, y, words });
                read.push(r.place());
                verses[staff] += 1;
            }
        }
    }
    join_verses(&mut lines);
    // The syllables below a staff come first.
    for mut l in upper.into_iter().filter(|l| !l.words.is_empty()) {
        l.verse = verses[l.staff];
        verses[l.staff] += 1;
        lines.push(l);
    }
    drop_lonely(&mut lines);
    // Two staves can share a line, and so can single words.
    let mut found: Vec<[f32; 2]> = Vec::new();
    for r in &read {
        let strip = &strips[r.strip];
        for (u, v) in r.levels.iter().flat_map(|b| strip.hyphens(*b, x)) {
            let h: [f32; 2] = views[strip.staff].geometry.to_page(u, strip.top + v).into();
            let same = |o: &[f32; 2]| (o[0] - h[0]).abs().max((o[1] - h[1]).abs()) < 0.3 * x;
            if !found.iter().any(same) {
                found.push(h);
            }
        }
    }
    Text {
        x_height: x,
        lines,
        hyphens: found,
    }
}

/// The strip above the first staff and its lines, if these can be lyrics and no title: several syllables that stand above the
/// notes. `x`: height of the small letters; `gap`: see [`word_gap`]
fn words_above(
    level: &GrayImage,
    views: &[CleanStaff],
    taken: &[[f32; 4]],
    sung: &Notes,
    (x, gap): (f32, f32),
) -> Option<(Strip, Vec<Row>)> {
    /// Largest distance from the staff, in staff spacings
    const HEIGHT: f32 = 8.0;
    /// Letters are at most so high, as in [`Strip::new`].
    const LETTER: f32 = 3.0;
    let view = &views[0];
    let (top, s) = (view.geometry.line_y(0), view.spacing);
    let strip = Strip::between(level, view, 0, (top - HEIGHT * s, top - 0.3 * s), taken, LETTER)?;
    let mut strips = [strip];
    darken(&mut strips);
    let [strip] = strips;
    let row = |baseline: f32| Row {
        strip: 0,
        baseline,
        own: None,
        chunks: chunks(&strip, (baseline, None), x, gap, &sung.above[0], s),
    };
    let rows = baselines(&strip, x).into_iter().map(row);
    let rows: Vec<Row> = rows.filter(|r| follows_notes(&r.chunks, &sung.above[0], s)).collect();
    (!rows.is_empty()).then_some((strip, rows))
}

/// Can they be syllables? Nearly all have a note of their own, and some a hyphen. Without one, a few words that all have their
/// notes can still be a title, see [`is_repeated`].
fn follows_notes(words: &[Chunk], events: &[Sung], s: f32) -> bool {
    const MIN_WORDS: usize = 4;
    const FEW: Range<usize> = 3..7;
    const NEAR: f32 = 0.6;
    let ends: Vec<(f32, f32)> = words.iter().map(|c| (c.x0, c.x1)).collect();
    let events: Vec<&Sung> = events.iter().collect();
    let places = assign(&ends, &events, s);
    let near = |(e, p): (&(f32, f32), &Option<usize>)| p.is_some_and(|p| events[p].distance(e.0, e.1, s) < NEAR);
    let count = ends.iter().zip(&places).filter(|w| near(*w)).count();
    if words.iter().any(|c| c.hyphen) {
        words.len() >= MIN_WORDS && 5 * count >= 4 * words.len()
    } else {
        FEW.contains(&words.len()) && count == words.len()
    }
}

/// Do other lines have the same words in the same order?
fn is_repeated(row: &Row, rows: &[Row]) -> bool {
    let texts = |r: &Row| -> Vec<String> { r.words().map(|c| bare(&c.text).to_lowercase()).collect() };
    let own = texts(row);
    let others = rows.iter().filter(|o| o.strip != row.strip).map(texts);
    !own.is_empty() && { others }.any(|o| o.windows(own.len()).any(|w| w == own))
}

/// Reads lines of text that is not sung, one in each strip in `which`, where the small letters are up to `x` high above the
/// `baseline`. The result has one row for each strip with text. `sharp`, `print`: see [`read_prose_rows`]
pub(crate) fn read_lines(
    strips: &[Strip],
    which: &[usize],
    (baseline, x, sharp): (f32, f32, Option<Print>),
    print: &mut Option<Print>,
) -> Option<(Vec<Row>, Typeset)> {
    let row = |&strip: &usize| {
        let s = &strips[strip];
        let gap = prose_gap(&on_line(s, baseline, x, None), x);
        Row {
            strip,
            baseline,
            own: None,
            chunks: chunks(s, (baseline, None), x, gap, &[], x),
        }
    };
    let mut rows: Vec<Row> = which.iter().map(row).collect();
    rows.retain(|r| !r.chunks.is_empty());
    let typeset = read_prose_rows(strips, &mut rows, (x, sharp), print)?;
    Some((rows, typeset))
}

/// The same for the words of one line between two `ends`, which are printed in a type of their own. `title`: in a font that only
/// titles have
pub(crate) fn read_part(
    strips: &[Strip],
    (strip, ends): (usize, (f32, f32)),
    (baseline, x): (f32, f32),
    title: bool,
) -> Option<(Row, Typeset)> {
    let (s, ends) = (&strips[strip], Some(ends));
    let gap = prose_gap(&on_line(s, baseline, x, ends), x);
    let mut rows = vec![Row {
        strip,
        baseline,
        own: None,
        chunks: chunks(s, (baseline, ends), x, gap, &[], x),
    }];
    rows.retain(|r| !r.chunks.is_empty());
    let mut print = title.then(|| title_print(strips, &rows, x));
    let typeset = read_prose_rows(strips, &mut rows, (x, None), &mut print)?;
    Some((rows.pop()?, typeset))
}

/// The text of a line with the signs that belong to no letter, see [`read_lines`]
pub(crate) fn with_signs(strip: &Strip, row: &Row, x: f32) -> Row {
    let mut out = row.clone();
    for c in &mut out.chunks {
        c.add_apostrophe(strip, row.baseline, x, |t| {
            is_known(&t.replace('’', "'").to_lowercase())
        });
    }
    let first: Vec<char> = out.chunks.iter().filter_map(Chunk::opening).collect();
    for c in &mut out.chunks {
        c.add_mark();
        c.add_around(&first);
        // Now they belong to the word.
        let (start, end) = c.around;
        c.x0 = start.map_or(c.x0, |a| a.1.min(c.x0));
        c.x1 = end.map_or(c.x1, |a| a.1.max(c.x1));
    }
    out
}

/// The smallest gap between the words of a single line, in x-heights: the gaps between letters and those between words have a
/// clear distance, whether the letters nearly touch each other, as in narrow type, or are spaced out, as in many titles.
fn prose_gap(line: &[Piece], x: f32) -> f32 {
    const USUAL: f32 = 0.3;
    /// No gap between words is smaller, and wider ones say nothing more.
    const SMALLEST: f32 = 0.24;
    const WIDEST: f32 = 1.2;
    /// Differences between small gaps are by chance.
    const CHANCE: f32 = 0.15;
    /// How clear the distance has to be
    const CLEAR: f32 = 0.2;
    let mut gaps: Vec<f32> = Vec::new();
    let mut end = None;
    for p in line {
        gaps.extend(end.map(|e: usize| ((p.x0 as f32 - e as f32) / x).clamp(0.0, WIDEST)));
        end = end.max(Some(p.x1));
    }
    gaps.sort_by(f32::total_cmp);
    let clear = |p: &[f32]| {
        let middle = p[0] + 0.45 * (p[1] - p[0]);
        let unusual = 0.3 * (middle / USUAL).ln().abs();
        (((p[1] + CHANCE) / (p[0] + CHANCE)).ln() - unusual, middle)
    };
    let all = gaps.windows(2).filter(|p| p[1] >= SMALLEST && p[1] > p[0]).map(clear);
    let best = all.max_by(|a, b| a.0.total_cmp(&b.0)).filter(|b| b.0 > CLEAR);
    let median = gaps.get(gaps.len() / 2).copied().unwrap_or(0.0);
    best.map_or(USUAL.max(1.6 * median), |b| b.1)
}

/// How many of the first words are only the number of the verse or several ones, as in "1.-3.". `places`: their notes.
fn labels(words: &[&Chunk], places: &[Option<usize>]) -> usize {
    let label = |(i, (c, place)): &(usize, (&&Chunk, &Option<usize>))| {
        let letters = c.text.chars().filter(|c| c.is_alphabetic()).count();
        let short = c.text.ends_with(')') || c.text.chars().count() <= 3;
        place.is_none() && short && (*i == 0 || letters < 2 && !c.hyphen)
    };
    words.iter().zip(places).enumerate().take_while(label).count()
}

/// The words of a line that belong to the staff above it and to the one below it, if one sings while the other rests.
/// `above` and `below` are the notes of the words there.
fn turns(above: &[Option<usize>], below: &[Option<usize>]) -> Option<(Range<usize>, Range<usize>)> {
    const MIN_WORDS: usize = 3;
    let n = above.len();
    // Words with a note in their own staff, and those without one in the other
    let own = |staff: &[Option<usize>], range: &Range<usize>| staff[range.clone()].iter().flatten().count();
    let clear = |here: &Range<usize>, there: &Range<usize>| {
        let sung = own(above, here) + own(below, there);
        let resting = there.len() - own(above, there);
        // Otherwise all of it can belong to the staff below.
        sung + n / 10 >= n && sung >= own(below, &(0..n)) && 4 * resting >= 3 * there.len()
    };
    let splits = (MIN_WORDS..(n + 1).saturating_sub(MIN_WORDS)).flat_map(|k| [(0..k, k..n), (k..n, 0..k)]);
    splits
        .filter(|(here, there)| clear(here, there))
        .max_by_key(|(here, there)| 2 * own(above, here) + there.len() - own(above, there))
}

/// The ends of a word at the height `y` in the view of a staff, as they are in the view of the next one
fn beside(views: &[CleanStaff], staff: usize, ends: (f32, f32), y: f32) -> (f32, f32) {
    let (from, to) = (&views[staff].geometry, &views[staff + 1].geometry);
    let moved = |x: f32| {
        let (x, y) = from.to_page(x, y);
        to.from_page(x, y).0
    };
    (moved(ends.0), moved(ends.1))
}

/// The words of a line with their notes in the staff above it and in the one below it
type WithNotes = (Vec<(f32, f32)>, Vec<Option<usize>>, Vec<Option<usize>>);

/// Is a line for the voices below it, but the one above it for those above it? Then it has a note there for each word, also
/// where the voices above rest and have no word.
fn is_for_next((others, own, _): &WithNotes, (words, above, below): &WithNotes) -> bool {
    const MIN_WORDS: usize = 3;
    let free = |w: &(f32, f32)| others.iter().all(|o| o.1 < w.0 || w.1 < o.0);
    let rests = words.iter().zip(above).any(|(w, note)| note.is_none() && free(w));
    words.len() >= MIN_WORDS && rests && own.iter().chain(below).all(Option::is_some)
}

/// Do both staves sing the words of a line for the staff below it? Then the one above it rests during the other words, but has
/// a word for each of its notes.
fn sings_along(places: &[Option<usize>], events: &[Sung]) -> bool {
    const MIN_WORDS: usize = 3;
    let sung = |i: usize| events[i].held || places.contains(&Some(i));
    places.iter().flatten().count() >= MIN_WORDS && (0..events.len()).all(sung)
}

/// Usual distance between the lines of two verses.
fn line_pitch(rows: &[Row], x: f32) -> f32 {
    let mut all: Vec<f32> = rows
        .windows(2)
        .filter(|p| p[0].strip == p[1].strip)
        .map(|p| p[1].baseline - p[0].baseline)
        .filter(|d| *d < 3.5 * x)
        .collect();
    all.sort_by(f32::total_cmp);
    all.get(all.len() / 2).copied().unwrap_or(2.7 * x)
}

pub(crate) fn is_vowel(c: char) -> bool {
    "aeiouyäöüáàâéèêíìóòúùœæ".contains(c.to_ascii_lowercase()) || "ÄÖÜ".contains(c)
}

/// Adds single consonants to the syllable that they were torn from, and removes them if there is none.
fn joined(words: Vec<Word>, near: f32) -> Vec<Word> {
    /// Confidence of a single letter that is a syllable
    const NAMED: f32 = 0.5;
    let torn = |w: &Word| {
        let short = w.text.chars().filter(|c| c.is_alphabetic()).count() <= 2;
        let single = w.text.trim_matches(|c: char| !c.is_alphabetic()) == "i";
        let voiced = || w.text.chars().any(is_vowel) || is_hummed(bare(&w.text));
        short && !w.text.contains('’') && (single || !voiced())
    };
    let mut out: Vec<Word> = Vec::new();
    for w in words {
        let part = torn(&w);
        match out.last_mut() {
            Some(last) if (part || torn(last)) && !last.hyphen && w.number.is_none() && w.x0 - last.x1 < near => {
                let (a, b) = (last.x1 - last.x0, w.x1 - w.x0);
                last.score = (last.score * a + w.score * b) / (a + b);
                last.text += &w.text;
                (last.x1, last.hyphen) = (w.x1, w.hyphen);
            }
            _ => out.push(w),
        }
    }
    // A single letter with a hyphen is sung by its name, as in "X-mas".
    let named = |w: &Word| {
        let mut letters = bare(&w.text).chars();
        let single = letters.next().is_some_and(char::is_uppercase) && letters.next().is_none();
        single && w.hyphen && w.score >= NAMED
    };
    // Each letter of an abbreviation is one, too, as in "U. S. A.".
    let initial = |w: &Word| {
        let mut chars = w.text.chars();
        w.score >= NAMED && chars.next().is_some_and(char::is_uppercase) && chars.as_str() == "."
    };
    let short: Vec<bool> = out.iter().map(initial).collect();
    let abbreviated = |i: usize| short[i] && (i > 0 && short[i - 1] || short.get(i + 1) == Some(&true));
    let keep: Vec<bool> = (0..out.len())
        .map(|i| !torn(&out[i]) || named(&out[i]) || abbreviated(i))
        .collect();
    let mut keep = keep.into_iter();
    out.retain(|_| keep.next().unwrap_or(false));
    out
}

impl Text {
    fn syllables(&self, views: &[CleanStaff]) -> Vec<Syllable> {
        let one = |l: &TextLine, w: &Word, next: Option<&Word>| {
            let (x, y) = views[l.staff].geometry.to_page((w.x0 + w.x1) / 2.0, l.y + w.dy);
            let zoom = views[l.staff].staff.spacing_at(x) / views[l.staff].spacing;
            let half_width = (w.x1 - w.x0) / 2.0 * zoom;
            let end = next.map_or(f32::MAX, |n| views[l.staff].geometry.to_page(n.x0, l.y).0);
            let behind = |p: &&[f32; 2]| {
                let near = (p[1] - y).abs() < 0.5 * self.x_height * zoom;
                // It can touch the last letter, but the bar of a pale "e" has another one behind it.
                let start = x + half_width - (0.35 * self.x_height * zoom).min(half_width);
                w.hyphen && near && (start..end).contains(&p[0])
            };
            Syllable {
                hyphens: self.hyphens.iter().filter(behind).copied().collect(),
                staff: l.staff,
                verse: l.verse,
                text: w.text.clone(),
                number: w.number.clone(),
                syllabic: Syllabic::Single,
                hyphen: w.hyphen,
                x,
                y,
                half_width,
                half_height: self.x_height * zoom,
                head: None,
                score: w.score,
                manual: false,
                added: false,
                held: None,
                extender: None,
            }
        };
        let all = self.lines.iter().flat_map(|l| {
            let words = l.words.iter().enumerate();
            words.map(move |(i, w)| one(l, w, l.words.get(i + 1)))
        });
        all.collect()
    }

    /// Where a syllable without a place in the image is drawn, with half its width and height.
    fn below(&self, views: &[CleanStaff], staff: usize, verse: usize, x: f32, text: &str) -> [f32; 4] {
        let view = &views[staff];
        let (s, middle) = (view.spacing, view.staff.center_y(x));
        let height = if self.x_height > 0.0 { self.x_height } else { 0.9 * s };
        let own = self.lines.iter().filter(|l| l.staff == staff && l.verse <= verse);
        let y = match own.max_by_key(|l| l.verse) {
            Some(l) => l.y + (verse - l.verse) as f32 * 2.6 * height,
            None => view.geometry.line_y(LINES - 1) + 3.0 * s + verse as f32 * 2.6 * height,
        };
        let u = view.geometry.from_page(x, middle).0;
        let ((x, y), zoom) = (view.geometry.to_page(u, y), view.staff.spacing_at(x) / s);
        let half_width = 0.5 * height * text.chars().count().max(1) as f32;
        [x, y, half_width * zoom, height * zoom]
    }
}

/// The syllables with their notes, after the corrections by hand.
pub(crate) fn assign_lyrics(
    text: &Text,
    views: &[CleanStaff],
    systems: &[System],
    heads: &[NoteHead],
    curves: &[Curve],
    changes: &[Change<SyllableAt>],
) -> Vec<Syllable> {
    if text.lines.is_empty() && changes.is_empty() {
        return Vec::new();
    }
    let sung = Notes::new(views, heads, curves);
    let mut out = text.syllables(views);
    find_notes(&mut out, views, &sung);
    if !changes.is_empty() {
        let note_at = |staff: usize, x: f32| {
            let u = views[staff].geometry.from_page(x, views[staff].staff.center_y(x)).0;
            let all = sung.below[staff].iter().map(|e| ((e.x - u).abs(), e.head));
            let near = all.filter(|e| e.0 < SAME_TIME * views[staff].spacing);
            near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|e| e.1)
        };
        let below = |staff: usize, verse: usize, x: f32, new: &str| text.below(views, staff, verse, x, new);
        corrections::lyrics(&mut out, changes, views, note_at, below);
        // The others make room for them.
        find_notes(&mut out, views, &sung);
    }
    out.sort_by(|a, b| (a.staff, a.verse).cmp(&(b.staff, b.verse)).then(a.x.total_cmp(&b.x)));
    set_syllabics(&mut out, systems);
    out
}

/// Assigns the syllables of each verse to the notes that are not taken by those set by hand.
fn find_notes(syllables: &mut [Syllable], views: &[CleanStaff], sung: &Notes) {
    let mut verses: BTreeMap<_, Vec<_>> = BTreeMap::new();
    let mut fixed: HashSet<(usize, usize)> = HashSet::new();
    for (i, s) in syllables.iter().enumerate() {
        if let Some(head) = s.head.filter(|_| s.manual) {
            fixed.insert((s.verse, head));
            continue;
        }
        let view = &views[s.staff];
        let u = view.geometry.from_page(s.x, s.y).0;
        let half = s.half_width * view.spacing / view.staff.spacing_at(s.x);
        let own = verses.entry((s.staff, s.verse)).or_default();
        own.push((u - half, u + half, i));
    }
    for ((staff, verse), mut own) in verses {
        own.sort_by(|a, b| (a.0 + a.1).total_cmp(&(b.0 + b.1)));
        let free = |e: &&Sung| !fixed.contains(&(verse, e.head));
        // Above the middle of the staff?
        let above = own
            .iter()
            .filter(|w| syllables[w.2].y < views[staff].staff.center_y(syllables[w.2].x))
            .count();
        let sung = if 2 * above > own.len() {
            &sung.above
        } else {
            &sung.below
        };
        let events: Vec<&Sung> = sung[staff].iter().filter(free).collect();
        let ends: Vec<(f32, f32)> = own.iter().map(|w| (w.0, w.1)).collect();
        let places = assign(&ends, &events, views[staff].spacing);
        for (w, place) in own.iter().zip(places) {
            syllables[w.2].head = place.map(|e| events[e].head);
        }
    }
}

/// Notes of a staff that are closer together begin at the same time, in staff spacings.
const SAME_TIME: f32 = 0.9;

/// Notes that begin at the same time in a staff.
pub(crate) struct Sung {
    /// Place in the straightened staff.
    x: f32,
    head: usize,
    /// Within a slur or at the end of a tie, where rarely a new syllable begins.
    held: bool,
}

impl Sung {
    /// Of a syllable, in staff spacings: it is centered below the note or begins at its left edge.
    pub(crate) fn distance(&self, x0: f32, x1: f32, s: f32) -> f32 {
        let centered = ((x0 + x1) / 2.0 - self.x).abs();
        centered.min((x0 - (self.x - 0.6 * s)).abs()) / s
    }
}

/// The notes of each staff that syllables below it and above it can belong to.
struct Notes {
    below: Vec<Vec<Sung>>,
    above: Vec<Vec<Sung>>,
}

impl Notes {
    fn new(views: &[CleanStaff], heads: &[NoteHead], curves: &[Curve]) -> Notes {
        let all = |above: bool| {
            (0..views.len())
                .map(|i| events(i, views, heads, curves, above))
                .collect()
        };
        Notes {
            below: all(false),
            above: all(true),
        }
    }
}

fn events(staff: usize, views: &[CleanStaff], heads: &[NoteHead], curves: &[Curve], above: bool) -> Vec<Sung> {
    let view = &views[staff];
    let mut own: Vec<(f32, usize)> = (0..heads.len())
        .filter(|&h| heads[h].staff == staff && heads[h].grace.is_none())
        .map(|h| (view.geometry.from_page(heads[h].x, heads[h].y).0, h))
        .collect();
    own.sort_by(|a, b| a.0.total_cmp(&b.0));
    let upper = |h: usize| heads[h].stem != Some(StemDirection::Down);
    let mut out: Vec<Sung> = Vec::new();
    for (x, head) in own {
        let h = &heads[head];
        let held = curves.iter().any(|c| {
            let (from, to) = (&heads[c.from], &heads[c.to]);
            let after = from.staff != staff || h.x > from.x + 0.1;
            let before = to.staff != staff || h.x < to.x + 0.1;
            match c.kind {
                CurveKind::Tie => c.to == head,
                // The curve belongs to one of two voices only.
                CurveKind::Slur => c.staff == staff && c.from != head && after && before && h.stem == from.stem,
            }
        });
        // The heads of a second stand beside one another, with their stems in the middle.
        let second = |last: &Sung| {
            let o = &heads[last.head];
            is_second((o.stem, o.step), (h.stem, h.step), (x - last.x) / view.spacing)
        };
        match out.last_mut() {
            Some(last) if x - last.x < SAME_TIME * view.spacing || second(last) => {
                if above && upper(head) && !upper(last.head) {
                    *last = Sung { x, head, held };
                } else if !above || upper(head) {
                    last.held &= held;
                }
            }
            // The lower voice has other lyrics.
            _ => out.push(Sung {
                x,
                head,
                held: held || above && !upper(head),
            }),
        }
    }
    out
}

/// Do two voices form a second? `distance`: of the heads, in staff spacings
fn is_second(left: (Option<StemDirection>, i32), right: (Option<StemDirection>, i32), distance: f32) -> bool {
    const WIDEST: f32 = 1.5;
    let stems = (left.0, right.0) == (Some(StemDirection::Up), Some(StemDirection::Down));
    stems && (left.1 - right.1).abs() == 1 && distance < WIDEST
}

/// The note of each syllable, both from left to right. `words`: left and right end.
fn assign(words: &[(f32, f32)], events: &[&Sung], s: f32) -> Vec<Option<usize>> {
    /// Price of a syllable without a note, in staff spacings.
    const ALONE: f32 = 3.0;
    const HELD: f32 = 1.0;
    let cost =
        |w: usize, e: usize| events[e].distance(words[w].0, words[w].1, s) + if events[e].held { HELD } else { 0.0 };
    // Lowest price of the first words with the first notes.
    let n = events.len() + 1;
    let mut best = vec![0.0f32; (words.len() + 1) * n];
    for w in 1..=words.len() {
        for e in 0..n {
            let mut b = best[(w - 1) * n + e] + ALONE;
            if e > 0 {
                b = b
                    .min(best[w * n + e - 1])
                    .min(best[(w - 1) * n + e - 1] + cost(w - 1, e - 1));
            }
            best[w * n + e] = b;
        }
    }
    let mut out = vec![None; words.len()];
    let (mut w, mut e) = (words.len(), events.len());
    while w > 0 {
        if e > 0 && best[w * n + e] == best[w * n + e - 1] {
            e -= 1;
        } else if e > 0 && best[w * n + e] == best[(w - 1) * n + e - 1] + cost(w - 1, e - 1) {
            out[w - 1] = Some(e - 1);
            (w, e) = (w - 1, e - 1);
        } else {
            w -= 1;
        }
    }
    out
}

/// Where a line was read
struct Place {
    strip: usize,
    baseline: f32,
    ends: (f32, f32),
    /// Baselines of its words, if parts of a bent line were joined
    levels: Vec<f32>,
}

impl Row {
    /// The chunks without the number of the verse and stray signs.
    /// Lines with fewer words can also be directions.
    const TEXT: usize = 6;

    fn words(&self) -> impl Iterator<Item = &Chunk> {
        self.chunks.iter().filter(|c| c.text.chars().any(char::is_alphabetic))
    }

    /// Is it certainly text, even if it has only a few words?
    fn is_clear(&self, typical: f32) -> bool {
        let all = self.words().count();
        let sure = self.words().filter(|c| c.sure >= 0.6).count();
        all > 1 && 5 * sure >= 2 * all && self.is_text(1.1 * typical)
    }

    /// Is it a single word that was taken for two syllables?
    fn is_undivided(&self, x: f32) -> bool {
        let words: Vec<&Chunk> = self.words().collect();
        matches!(words[..], [a, b] if !a.hyphen && b.x0 - a.x1 < 0.34 * x)
    }

    /// The pieces of its words, with its strip
    fn pieces(&self) -> impl Iterator<Item = (usize, u32)> + '_ {
        self.chunks
            .iter()
            .flat_map(|c| c.pieces.iter().map(|&p| (self.strip, p)))
    }

    fn place(&self) -> Place {
        let mut levels: Vec<f32> = self.chunks.iter().map(|c| self.baseline + c.dy).collect();
        levels.sort_by(f32::total_cmp);
        levels.dedup();
        Place {
            strip: self.strip,
            baseline: self.baseline,
            ends: self.ends(),
            levels,
        }
    }

    /// Left end of its first word, and right end of its last one
    fn ends(&self) -> (f32, f32) {
        let ends = |a: (f32, f32), c: &Chunk| (a.0.min(c.x0), a.1.max(c.x1));
        self.chunks.iter().fold((f32::MAX, f32::MIN), ends)
    }

    /// Adds the words of another line that stands beside it.
    fn add(&mut self, other: Row) {
        let dy = other.baseline - self.baseline;
        let moved = other.chunks.into_iter().map(|c| Chunk { dy: c.dy + dy, ..c });
        self.chunks.extend(moved);
        self.chunks.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    }

    /// Is it a direction for the musicians like "poco rit."? They stand alone and are not divided into syllables. `x`: height
    /// of the small letters
    pub(crate) fn is_direction(&self, x: f32) -> bool {
        const MAX_WORDS: usize = 7;
        /// Smaller gaps, in x-heights, can also be between two letters.
        const TORN: f32 = 0.7;
        const TERMS: &str = " accel adagio allargando allegretto allegro andante andantino cres cresc decresc dim diminuendo crescendo div espr espress legato marc marcato maestoso \
            meno moderato molto mosso piu più poco rall rit ritard ritardando sempre senza sim simile sost sotto stacc staccato subito tenuto tempo tutti \
            unis vivace ";
        let word = |c: &Chunk| c.text.trim_matches(|c: char| !c.is_alphabetic()).to_lowercase();
        // They are often printed in italics, where some letters look like others.
        let plain = |word: &str| {
            word.replace(['l', 't', 'f', 'j'], "i")
                .replace('m', "n")
                .replace(['e', 'a', 'c', 'p'], "o")
        };
        let shape = |word: &str| {
            let parts = word
                .replace("cl", "d")
                .replace("ol", "d")
                .replace("al", "d")
                .replace("jo", "p")
                .replace('ö', "it")
                .replace('’', "");
            plain(&parts)
        };
        let alike = |t: &str, w: &str| shape(t) == shape(w) || plain(t) == plain(w);
        // An unknown word beside it is part of the direction, as in "Sw. rall.".
        let abbreviated = |c: &Chunk| c.text.ends_with('.') && self.words().any(|c| !c.part && !is_word(&word(c)));
        let similar = |w: &str| TERMS.split_whitespace().any(|t| alike(t, w) || has_all_of(t, w));
        let term = |c: &Chunk| {
            let word = word(c);
            word.len() > 2
                && (TERMS.contains(&format!(" {word} ")) || similar(&word) && (!is_known(&word) || abbreviated(c)))
        };
        // Notes on both sides can divide a word that is printed wide, as in "cre sc.".
        let torn = |p: &[Chunk]| {
            let whole = word(&p[0]) + &word(&p[1]);
            let near = !p[0].hyphen && p[1].x0 - p[0].x1 < TORN * x && whole.len() > 4;
            near && !is_known(&whole) && similar(&whole)
        };
        // As in "to Coda (p. 12)"
        let page = |c: &[Chunk]| {
            matches!(c[0].text.to_lowercase().as_str(), "p." | "(p.")
                && c[1].text.contains(|c: char| c.is_ascii_digit())
        };
        // As in "Slowly (dictated)"
        let mut inside = false;
        let outside = |c: &&Chunk| {
            let bracket = inside || c.text.starts_with('(');
            inside = bracket && !c.text.contains(')');
            !bracket
        };
        let whole: String = self.words().filter(outside).map(word).collect();
        if self.chunks.windows(2).any(page) || whole == "slowly" {
            return true;
        }
        let count = self.words().count();
        // Dashes can follow, as in "cresc. - - -".
        let one_word = self.words().all(term);
        // Specks between the words can look like hyphens.
        let whole_term = |c: &Chunk| term(c) && !c.part && word(c).len() > 3;
        count <= MAX_WORDS
            && (one_word || !self.words().any(|c| c.hyphen) || self.words().any(whole_term))
            && (self.words().any(term) || self.chunks.windows(2).any(torn))
    }

    /// Has the direction of another staff the same words at the same places? All voices have the same ones, but a curve can
    /// hide some letters. `x`: height of the small letters
    fn is_part_of(&self, direction: &Row, x: f32) -> bool {
        const MIN_LETTERS: usize = 3;
        let word = |c: &Chunk| c.text.trim_matches(|c: char| !c.is_alphabetic()).to_lowercase();
        let long = |w: &str| w.chars().count() >= MIN_LETTERS;
        let same = |a: &Chunk, b: &Chunk| {
            let (u, v) = (word(a), word(b));
            (a.x0 - b.x0).abs() < x && (u == v || long(&u) && long(&v) && (u.starts_with(&v) || v.starts_with(&u)))
        };
        let repeated = |c: &Chunk| direction.chunks.iter().any(|d| same(c, d));
        self.chunks.iter().all(repeated) && self.words().any(|c| long(&word(c)))
    }

    /// Lyrics stand below the notes and can be read; other text and symbols do not.
    fn is_sung(&self, places: &[Option<usize>], events: &[Sung], typical: f32) -> bool {
        let near = places.iter().filter(|p| p.is_some()).count();
        // Single strokes without a note, like stems, are no words, nor are single signs that hardly look like a letter.
        let stray = |(c, p): &(&Chunk, &Option<usize>)| p.is_none() && (c.is_stroke() || c.is_speck());
        let count = places.len() - self.words().zip(places).filter(stray).count();
        // In long lines, the numbers of verses count as words without a note: below the music, these can stand side by side.
        let count = if count >= Self::TEXT {
            count + self.numbers()
        } else {
            count
        };
        // Some words are torn.
        let most = events.len() + 2 + count / 10;
        // Of a few clear words, one note may be missing.
        let few = (3..=4).contains(&count) && near + 1 == count && self.is_text(1.25 * typical);
        // Figures and stray signs look a bit like letters, but none of them clearly.
        let clear = self
            .words()
            .any(|c| c.sure >= 0.7 && c.text.chars().any(is_vowel) && c.has_letters() && !c.is_stroke());
        // Signs that happen to look like one of them make no line.
        const MIN_CLEAR: f32 = 0.4;
        let most_clear = self.words().filter(|c| c.sure >= 0.6).count() as f32 >= MIN_CLEAR * count as f32;
        // Fingerings look like single letters.
        let long = self
            .words()
            .filter(|c| c.text.chars().filter(|c| c.is_alphabetic()).count() > 1);
        let digits = count > 1 && 2 * long.count() < count;
        clear
            && !digits
            && (count < 3 || most_clear)
            && self.is_text(typical)
            && (4 * near >= 3 * count || few)
            && count <= most
    }

    /// Is it below a line for the voices above, but for those below? `events`: their notes. Fingerings above them are read as
    /// a line of single letters.
    fn is_line_for_next(&self, (upper, own): (&WithNotes, &WithNotes), events: &[Sung], typical: f32) -> bool {
        self.is_sung(&own.2, events, typical) && is_for_next(upper, own)
    }

    /// Numbers of verses in front of its words
    fn numbers(&self) -> usize {
        self.words().filter(|c| c.number.is_some()).count()
    }

    /// Is it running text like a footnote? The gaps between its words are alike, it is not divided into syllables, and its
    /// words stand anywhere below the notes. `x`: height of the small letters
    fn is_running(&self, events: &[Sung], x: f32, s: f32) -> bool {
        const MIN_WORDS: usize = 16;
        /// Widest usual gap in x-heights, and the distance from the next note in staff spacings. In long lines of lyrics on
        /// scans and photos, the third quartile of the gaps is at least 2, and the median distance is at most 0.3.
        const GAP: f32 = 1.5;
        const DISTANCE: f32 = 0.34;
        let words: Vec<&Chunk> = self.words().collect();
        if words.len() + self.numbers() < MIN_WORDS || 10 * words.iter().filter(|c| c.hyphen).count() > words.len() {
            return false;
        }
        let share = |mut all: Vec<f32>, k: f32| {
            all.sort_by(f32::total_cmp);
            all.get((k * all.len() as f32) as usize).copied().unwrap_or(0.0)
        };
        let gaps = words.windows(2).map(|p| (p[1].x0 - p[0].x1) / x).collect();
        let nearest = |c: &&Chunk| {
            events
                .iter()
                .map(|e| e.distance(c.x0, c.x1, s))
                .fold(f32::MAX, f32::min)
        };
        share(gaps, 0.75) < GAP && share(words.iter().map(nearest).collect(), 0.5) > DISTANCE
    }

    /// Can it be read about as well as the other lines?
    fn is_text(&self, typical: f32) -> bool {
        const MIN_SCORE: f32 = 0.3;
        let mut scores: Vec<f32> = self.words().map(|c| c.score).collect();
        scores.sort_by(f32::total_cmp);
        // The refrain can be printed in another font.
        let good = scores.get(scores.len() * 2 / 3);
        good.is_some_and(|&m| m > MIN_SCORE.max(0.7 * typical))
    }
}

/// Finds out from the hyphens which syllables form a word, also from one line to the next.
fn set_syllabics(syllables: &mut [Syllable], systems: &[System]) {
    // Line, staff within the system and verse
    let place = |s: &Syllable| {
        let line = systems.iter().position(|y| y.staves.contains(&s.staff)).unwrap_or(0);
        (line, s.staff - systems.get(line).map_or(0, |y| y.staves.start), s.verse)
    };
    let mut open: HashMap<(usize, usize), (usize, bool)> = HashMap::new();
    for s in syllables {
        let (line, part, verse) = place(s);
        let last = open.insert((part, verse), (line, s.hyphen));
        let continued = last.is_some_and(|(l, hyphen)| hyphen && line <= l + 1);
        s.syllabic = match (continued, s.hyphen) {
            (false, false) => Syllabic::Single,
            (false, true) => Syllabic::Begin,
            (true, true) => Syllabic::Middle,
            (true, false) => Syllabic::End,
        };
    }
}

/// Thin letters are gray in small images, but the shapes that they are compared with are black.
pub(crate) fn darken(strips: &mut [Strip]) {
    let mut dark: Vec<f32> = strips
        .iter()
        .flat_map(|s| &s.ink)
        .copied()
        .filter(|i| *i >= INK)
        .collect();
    if dark.is_empty() {
        return;
    }
    let k = dark.len() * 3 / 4;
    let black = *dark.select_nth_unstable_by(k, f32::total_cmp).1;
    let ink = strips.iter_mut().flat_map(|s| &mut s.ink);
    ink.for_each(|i| *i = (*i / black).min(1.0));
}

/// Most frequent height of a piece: that of small letters without ascender.
fn x_height(strips: &[Strip], s: f32) -> f32 {
    let near = frequency(strips, s);
    let candidates = (9..36).map(|i| 0.05 * s * i as f32);
    let most = candidates.max_by(|&a, &b| near(a).total_cmp(&near(b))).unwrap_or(s);
    // In short words, and next to figures, tall letters can be more frequent than small ones.
    let ratios = (0..16).map(|i| 1.25 + 0.03 * i as f32);
    let ratio = ratios.max_by(|&a, &b| near(most / a).total_cmp(&near(most / b)));
    let small = ratio.filter(|r| *r > 1.4 && near(most / r) >= 0.4 * near(most));
    small.map_or(most, |r| most / r)
}

/// How many pieces have about a certain height
fn frequency(strips: &[Strip], s: f32) -> impl Fn(f32) -> f32 {
    let pieces = strips.iter().flat_map(|t| &t.pieces);
    let heights: Vec<f32> = pieces.map(|p| p.height()).filter(|h| *h > 0.45 * s).collect();
    move |h| {
        let near = |o: &f32| (1.0 - ((o - h) / (0.07 * s)).powi(2)).max(0.0);
        heights.iter().map(near).sum()
    }
}

/// The height of the small letters. With few words and many chord symbols, or dots of a screen, other heights are more frequent.
/// Then the letters themselves show the right one.
fn size_of_letters(strips: &[Strip], s: f32) -> f32 {
    /// So many pieces have the height of the small letters at least, compared with the most frequent one, or at all.
    const SOME: f32 = 0.12;
    const ENOUGH: f32 = 15.0;
    const MOST: usize = 4;
    /// Height of the letters with arms, and number of small letters that stand beside them even in a few short words
    const TALL: f32 = 1.45;
    const FEW: f32 = 5.0;
    /// Heights that are closer to one another than this are the same.
    const SAME: f32 = 0.12;
    /// So much more of the ink has to be explained with a smaller height than with the usual one, and with a larger one, which
    /// mostly is that of the tall letters.
    const SMALLER: f32 = 1.1;
    const LARGER: f32 = 1.6;
    let usual = x_height(strips, s);
    let near = frequency(strips, s);
    let height = |i: i32| 0.05 * s * i as f32;
    let is_peak = |i: &i32| (-2..3).all(|d| near(height(*i)) >= near(height(i + d)));
    let mut peaks: Vec<f32> = (9..36).filter(is_peak).map(height).collect();
    peaks.sort_by(|&a, &b| near(b).total_cmp(&near(a)));
    let least = ENOUGH.min(SOME * near(usual));
    let mut others: Vec<f32> = Vec::new();
    for h in peaks.into_iter().filter(|&h| near(h) > least) {
        if others.iter().chain([&usual]).all(|o| (h - o).abs() > SAME * o) {
            others.push(h);
        }
    }
    others.truncate(MOST);
    // With hardly any small letters, they are no peak.
    let small = usual / TALL;
    if near(small) >= FEW && others.iter().all(|o| (small - o).abs() > 0.5 * SAME * o) {
        others.push(small);
    }
    if others.is_empty() {
        return usual;
    }
    let fit = |x: f32| {
        let lines = strips.iter().enumerate();
        let lines: Vec<(usize, f32)> = lines
            .flat_map(|(i, t)| baselines(t, x).into_iter().map(move |b| (i, b)))
            .collect();
        let gap = word_gap(lines.iter().map(|&(i, b)| on_line(&strips[i], b, x, None)), x);
        let row = |&(strip, baseline): &(usize, f32)| Row {
            strip,
            baseline,
            own: None,
            chunks: chunks(&strips[strip], (baseline, None), x, gap, &[], s),
        };
        size_fits(strips, &lines.iter().map(row).collect::<Vec<_>>(), x)
    };
    let own = fit(usual);
    let least = |x: f32| own * if x < usual { SMALLER } else { LARGER };
    let better = others.into_iter().map(|x| (fit(x), x)).filter(|o| o.0 > least(o.1));
    better.max_by(|a, b| a.0.total_cmp(&b.0)).map_or(usual, |o| o.1)
}

/// Where another verse would be below these lines if they are verses, and how exactly that is known.
fn next_verse(lines: &[f32]) -> Option<(f32, f32)> {
    let [.., a, b, c] = lines else { return None };
    let (above, below, room) = (b - a, c - b, 0.2 * (c - b));
    ((above - below).abs() < room).then_some((c + below, room))
}

/// The baselines of the text lines of a strip from top to bottom.
fn baselines(strip: &Strip, x: f32) -> Vec<f32> {
    /// Letters that stand on the baseline.
    const MIN_LETTERS: f32 = 2.5;
    let small = |p: &&Piece| (0.8 * x..1.2 * x).contains(&p.height()) && p.width() < 6.0 * x;
    let tall = |p: &&Piece| (1.2 * x..2.0 * x).contains(&p.height()) && p.width() < 6.0 * x;
    // How many letters stand on each row of pixels.
    let on = |b: f32| {
        let near = |p: &&Piece| (p.y1 as f32 - b).abs() <= 0.12 * x;
        let count = |weight: f32, n: usize| weight * n as f32;
        count(1.0, strip.pieces.iter().filter(small).filter(near).count())
            + count(0.6, strip.pieces.iter().filter(tall).filter(near).count())
    };
    let mut lines: Vec<(f32, f32)> = (0..strip.height).map(|b| (on(b as f32), b as f32)).collect();
    lines.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut kept: Vec<f32> = Vec::new();
    for (n, b) in lines {
        if n >= MIN_LETTERS && kept.iter().all(|k| (k - b).abs() > 1.7 * x) {
            // The middle of the rows that are equally good.
            let same: Vec<f32> = (0..=(0.3 * x) as usize)
                .map(|d| b + d as f32)
                .take_while(|&b| on(b) >= n)
                .collect();
            kept.push((b + same[same.len() - 1]) / 2.0);
        }
    }
    kept.sort_by(f32::total_cmp);
    kept
}

/// Left and right end of a line that goes only over a part of the width
type Ends = Option<(f32, f32)>;

/// Lines closer to one another than this, in x-heights, cannot be read both at the same place.
const HIDING: f32 = 1.35;

/// Lines that go only over a part of the width at a height where others are found elsewhere: where two verses begin, the
/// first one can be higher than the line before it, and what two voices sing together can stand between their lines.
/// Returns their baselines with their left and right ends.
fn parts(strip: &Strip, lines: &[f32], x: f32) -> Vec<(f32, (f32, f32))> {
    /// Smallest number of letters without an arm or a tail, and of separate pieces
    const MIN_LETTERS: usize = 4;
    const MIN_PIECES: usize = 3;
    /// Largest gap between the letters, and to others where no other line goes on, in x-heights
    const GAP: f32 = 10.0;
    const WIDE_GAP: f32 = 30.0;
    /// So far may its letters be from their common baseline.
    const BENT: f32 = 0.35;
    /// The same from one letter to the next.
    const STEP: f32 = 0.2;
    /// Accents are wider than this, compared with their height.
    const ACCENT: f32 = 1.5;
    /// Smallest distance from another line
    const APART: f32 = 0.35;
    let small: Vec<&Piece> = strip
        .pieces
        .iter()
        .filter(|p| (0.8 * x..1.2 * x).contains(&p.height()) && p.width() < 6.0 * x)
        .collect();
    let on = |b: f32| small.iter().filter(move |p| (p.y1 as f32 - b).abs() <= 0.12 * x);
    // In blurred print, some of them touch one another.
    let count = |r: &[&Piece]| {
        r.iter()
            .map(|p| ((p.width() / x).round() as usize).max(1))
            .sum::<usize>()
    };
    let mut found: Vec<(f32, (f32, f32))> = Vec::new();
    // All rows of letters without a larger gap, with the longest ones first
    let mut all: Vec<Vec<&Piece>> = Vec::new();
    for b in 0..strip.height {
        let mut row: Vec<&Piece> = on(b as f32).copied().collect();
        row.sort_by_key(|p| p.x0);
        let runs = row.chunk_by(|a, b| b.x0 as f32 - (a.x1 as f32) < GAP * x);
        all.extend(
            runs.filter(|r| r.len() >= MIN_PIECES && count(r) >= MIN_LETTERS)
                .map(<[_]>::to_vec),
        );
    }
    all.sort_by_key(|r| std::cmp::Reverse(count(r)));
    for run in all {
        let mut ends: Vec<usize> = run.iter().map(|p| p.y1).collect();
        ends.sort();
        let b = ends[ends.len() / 2] as f32;
        let (x0, x1) = (run[0].x0 as f32, run[run.len() - 1].x1 as f32);
        let inside = |k: f32| {
            let own: Vec<&Piece> = on(k)
                .filter(|p| (p.x0 as f32) < x1 && x0 < p.x1 as f32)
                .copied()
                .collect();
            count(&own)
        };
        let others = lines
            .iter()
            .map(|&k| (k, true))
            .chain(found.iter().map(|&(k, (a, b))| (k, a < x1 && x0 < b)));
        let free = others.clone().filter(|o| o.1).all(|(k, _)| {
            let distance = (k - b).abs() / x;
            distance > 1.7
                || distance > HIDING && count(&run) > MIN_LETTERS
                || distance > APART && 5 * inside(k) <= count(&run)
        });
        if free {
            let (mut from, mut to) = (x0, x1);
            // The same line can go on behind a long gap.
            let near: Vec<f32> = others
                .clone()
                .map(|o| o.0)
                .filter(|k| (k - b).abs() < 2.0 * x)
                .collect();
            let alone = |from: f32, to: f32| {
                // Accents below the letters are flat.
                let flat = |p: &Piece| p.width() > ACCENT * p.height();
                let within = |p: &&&Piece| p.x1 as f32 > from && (p.x0 as f32) < to && !flat(p);
                near.iter().all(|&k| on(k).filter(within).count() == 0)
            };
            // It need not be quite straight.
            let mut row: Vec<&Piece> = small
                .iter()
                .filter(|p| (p.y1 as f32 - b).abs() <= BENT * x)
                .copied()
                .collect();
            row.sort_by_key(|p| p.x0);
            let follows = |p: &Piece, last: &Piece| (p.y1 as f32 - last.y1 as f32).abs() <= STEP * x;
            let mut last = run[run.len() - 1];
            for &p in row.iter().filter(|p| p.x0 as f32 > x1) {
                if p.x0 as f32 - to < WIDE_GAP * x && follows(p, last) && alone(to, p.x1 as f32) {
                    (to, last) = (p.x1 as f32, p);
                }
            }
            last = run[0];
            for &p in row.iter().rev().filter(|p| (p.x1 as f32) < x0) {
                if from - (p.x1 as f32) < WIDE_GAP * x && follows(p, last) && alone(p.x0 as f32, from) {
                    (from, last) = (p.x0 as f32, p);
                }
            }
            // The letters with arms and tails at both ends
            let (x0, x1) = (from, to);
            for p in on_line(strip, b, x, None).iter().rev().filter(|p| (p.x0 as f32) < x0) {
                if from - (p.x1 as f32) < 0.6 * x {
                    from = from.min(p.x0 as f32);
                }
            }
            for p in on_line(strip, b, x, None).iter().filter(|p| p.x1 as f32 > x1) {
                if p.x0 as f32 - to < 0.6 * x {
                    to = to.max(p.x1 as f32);
                }
            }
            found.push((b, (from, to)));
        }
    }
    found
}

/// Where a line of lyrics can stand
struct Usual {
    /// Those of the same staff in other systems
    baselines: Vec<f32>,
    /// Everything above belongs to this staff rather than to the next one.
    lowest: f32,
}

/// Words with hardly any others beside them, each below a note, with their baselines and their left and right ends. `lines`:
/// those that were found below the staff, with their ends
fn single_words(
    strip: &Strip,
    lines: &[(f32, (f32, f32))],
    usual: &Usual,
    x: f32,
    events: &[Sung],
    s: f32,
) -> Vec<(f32, (f32, f32))> {
    /// Gap between the letters, and to anything else beside them, in x-heights
    const GAP: f32 = 0.4;
    const ALONE: f32 = 2.5;
    /// So far may its letters be from their common baseline, and this one from the usual one.
    const LEVEL: f32 = 0.2;
    const OFF: f32 = 0.5;
    /// From the note, in staff spacings
    const NEAR: f32 = 0.8;
    /// Words in a row
    const MOST: usize = 3;
    let mut letters: Vec<&Piece> = strip.pieces.iter().collect();
    letters.retain(|p| (0.8 * x..2.0 * x).contains(&p.height()) && p.width() < 6.0 * x);
    letters.sort_by_key(|p| p.x0);
    let mut words: Vec<Vec<&Piece>> = Vec::new();
    for p in letters {
        let fits = |w: &&mut Vec<&Piece>| {
            let last = w[w.len() - 1];
            p.x0 as f32 - (last.x1 as f32) < GAP * x && (p.y1 as f32 - last.y1 as f32).abs() < LEVEL * x
        };
        match words.iter_mut().rev().find(fits) {
            Some(word) => word.push(p),
            None => words.push(vec![p]),
        }
    }
    let near = |(x0, x1): (f32, f32)| events.iter().any(|e| e.distance(x0, x1, s) < NEAR);
    let whole = |w: &Vec<&Piece>| {
        let b = w.iter().map(|p| p.y1 as f32).sum::<f32>() / w.len() as f32;
        // With the letters that have a tail, and the mark behind it
        let row = on_line(strip, b, x, None);
        let (mut x0, mut x1) = (w[0].x0, w[0].x1);
        while let Some(p) = row.iter().find(|p| {
            let gap = (p.x0 as f32 - x1 as f32).max(x0 as f32 - p.x1 as f32);
            gap < GAP * x && (p.x0 < x0 || p.x1 > x1)
        }) {
            (x0, x1) = (x0.min(p.x0), x1.max(p.x1));
        }
        (b, (x0 as f32, x1 as f32))
    };
    let words: Vec<(f32, (f32, f32))> = words.iter().map(whole).collect();
    let mut out: Vec<(f32, (f32, f32))> = Vec::new();
    for &(b, (mut x0, mut x1)) in words.iter().filter(|w| near(w.1)) {
        // The next ones if they have notes as well
        let mut count = 1;
        while let Some(next) = words.iter().find(|(k, (from, to))| {
            let gap = (from - x1).max(x0 - to);
            (k - b).abs() < LEVEL * x && (0.0..ALONE * x).contains(&gap) && near((*from, *to))
        }) {
            (x0, x1, count) = (x0.min(next.1.0), x1.max(next.1.1), count + 1);
        }
        let row = on_line(strip, b, x, None);
        let beside = |p: &Piece| {
            // The number of a verse
            let number = (p.x1 as f32) < x0 && p.width() < 1.1 * x && p.height() > 1.2 * x;
            let near = (p.x1 as f32) > x0 - ALONE * x && (p.x0 as f32) < x1 + ALONE * x;
            near && !number && p.height() > 0.6 * x && ((p.x0 as f32) < x0 || p.x1 as f32 > x1)
        };
        let free = |&(k, (from, to)): &(f32, (f32, f32))| {
            let apart = (k - b).abs() / x;
            apart > HIDING || apart > OFF && (to < x0 || from > x1)
        };
        let usual =
            b < usual.lowest || usual.baselines.iter().any(|k| (k - b).abs() < OFF * x) || is_held(strip, x1, b, x);
        let letters = row
            .iter()
            .filter(|p| p.x0 as f32 >= x0 && p.x1 as f32 <= x1 && p.height() > 0.8 * x);
        // Some of them touch one another.
        let letters = letters.map(|p| (p.width() / x).round().max(1.0)).sum::<f32>();
        if letters > 1.0
            && count <= MOST
            && usual
            && lines.iter().all(free)
            && !row.iter().any(beside)
            && out.iter().all(|o| o.1.0 != x0)
        {
            let hyphen = row
                .iter()
                .find(|p| is_flat(p, b, x) && (0.0..ALONE * x).contains(&(p.x0 as f32 - x1)));
            out.push((b, (x0, hyphen.map_or(x1, |p| p.x1 as f32))));
        }
    }
    out
}

/// Does a long line begin behind a word that ends at `x1`, which shows that it is held? Nothing stands above it.
fn is_held(strip: &Strip, x1: f32, baseline: f32, x: f32) -> bool {
    const LINE: Range<f32> = 0.8..5.0;
    /// Rows above and below the baseline that it can take, and rows that are empty
    const LEVEL: Range<f32> = -0.35..0.35;
    const ABOVE: Range<f32> = -1.1..-0.45;
    const THIN: f32 = 0.3;
    let ink = |u: usize, rows: &Range<f32>| {
        let row = |d: f32| (baseline + d * x).clamp(0.0, strip.height as f32) as usize;
        let rows = row(rows.start)..row(rows.end);
        rows.filter(|v| strip.ink[v * strip.width + u] >= INK).count()
    };
    let (from, to) = ((x1 + LINE.start * x) as usize, (x1 + LINE.end * x) as usize);
    let line = |u: &usize| (1..=(THIN * x) as usize).contains(&ink(*u, &LEVEL)) && ink(*u, &ABOVE) == 0;
    to <= strip.width && 10 * (from..to).filter(line).count() >= 9 * (to - from)
}

/// The usual distance of two verses, if some lines have both of them over the whole width
fn verse_distance(lines: &[Vec<f32>], x: f32) -> Option<f32> {
    let all = lines.iter().flat_map(|l| l.windows(2).map(|w| w[1] - w[0]));
    let mut all: Vec<f32> = all.filter(|d| (1.5 * x..3.0 * x).contains(d)).collect();
    all.sort_by(f32::total_cmp);
    all.get(all.len() / 2).copied()
}

/// Where a second verse was found that goes only over a part of the width, the first one stands above it, even if hardly
/// any of its letters stands alone. `verse`: their distance.
fn add_first_verses(strip: &Strip, lines: &[f32], found: &mut Vec<(f32, (f32, f32))>, x: f32, verse: f32) {
    /// Height of the letters with arms, and largest height of touching ones, in x-heights
    const TALL: f32 = 1.4;
    const HIGHEST: f32 = 2.2;
    const TAIL: f32 = 0.65;
    /// Largest gap between two words
    const GAP: f32 = 3.0;
    /// Difference from the usual distance
    const NEAR: f32 = 0.3;
    /// Smallest number of letters, which can touch one another, and of pieces
    const MIN_LETTERS: f32 = 6.0;
    const MIN_PIECES: usize = 3;
    // Letters stand on the line, or touching ones with a tail reach up to the same height as the others.
    let stands = |p: &Piece, b: f32| {
        let (top, bottom, height) = ((b - p.y0 as f32) / x, (p.y1 as f32 - b) / x, p.height() / x);
        bottom.abs() <= 0.12 && (0.8..2.0).contains(&height)
            || (top - TALL).abs() <= 0.15 && (0.0..TAIL).contains(&bottom) && height < HIGHEST
    };
    // The words around these ends
    let words = |b: f32, (x0, x1): (f32, f32)| -> Vec<&Piece> {
        let mut all: Vec<&Piece> = strip.pieces.iter().filter(|p| stands(p, b)).collect();
        all.sort_by_key(|p| p.x0);
        let mut groups: Vec<(f32, Vec<&Piece>)> = Vec::new();
        for p in all {
            match groups.last_mut().filter(|g| p.x0 as f32 - g.0 < GAP * x) {
                Some(g) => (g.0 = g.0.max(p.x1 as f32), g.1.push(p)).0,
                None => groups.push((p.x1 as f32, vec![p])),
            }
        }
        groups.retain(|g| g.0 > x0 && (g.1[0].x0 as f32) < x1);
        groups.into_iter().flat_map(|g| g.1).collect()
    };
    let letters = |words: &[&Piece]| words.iter().map(|p| (p.width() / x).round().max(1.0)).sum::<f32>();
    let ends = |words: &[&Piece]| {
        let end = words.iter().map(|p| p.x1).max().unwrap_or(0);
        (words[0].x0 as f32, end as f32)
    };
    for i in 0..found.len() {
        let (lower, own) = found[i];
        let Some(&line) = lines.iter().find(|&&k| k < lower - 0.5 * x && k > lower - verse) else {
            continue;
        };
        let rows = (-NEAR * x) as i32..=(NEAR * x) as i32;
        let all = rows
            .map(|d| (lower - verse).round() + d as f32)
            .map(|b| (b, words(b, own)));
        let Some((b, first)) = all.max_by(|a, b| letters(&a.1).total_cmp(&letters(&b.1))) else {
            continue;
        };
        if first.len() < MIN_PIECES || letters(&first) < MIN_LETTERS {
            continue;
        }
        let (x0, x1) = ends(&first);
        let meets = |p: &&&Piece| p.x1 as f32 > x0 && (p.x0 as f32) < x1;
        let others: Vec<&Piece> = words(line, (x0, x1)).iter().filter(meets).copied().collect();
        let free = found
            .iter()
            .all(|&(k, (a, c))| (k - b).abs() > HIDING * x || c < x0 || a > x1);
        if free && 5.0 * letters(&others) <= letters(&first) {
            // The second one has touching letters as well.
            let second = words(lower, own);
            if !second.is_empty() {
                let (a, c) = ends(&second);
                found[i].1 = (own.0.min(a), own.1.max(c));
            }
            found.push((b, (x0, x1)));
        }
    }
}

/// The pieces of a text line from left to right. `ends`: if it goes only over a part of the width
fn on_line(strip: &Strip, baseline: f32, x: f32, ends: Option<(f32, f32)>) -> Vec<Piece> {
    let own = |p: &&Piece| {
        let beside = ends.is_some_and(|(x0, x1)| !(x0..x1).contains(&((p.x0 + p.x1) as f32 / 2.0)));
        let (top, bottom) = (p.y0 as f32 - baseline, p.y1 as f32 - baseline);
        let middle = (top + bottom) / 2.0;
        !beside && top > -2.2 * x && bottom < 0.9 * x && (-1.7 * x..0.35 * x).contains(&middle)
    };
    let mut pieces: Vec<Piece> = strip.pieces.iter().filter(own).copied().collect();
    pieces.sort_by_key(|p| p.x0);
    pieces
}

/// The smallest gap between words, in x-heights: only few gaps are about as wide, those between letters are smaller.
fn word_gap(lines: impl Iterator<Item = Vec<Piece>>, x: f32) -> f32 {
    const USUAL: f32 = 0.34;
    /// Price of a gap that is larger or smaller by one x-height.
    const PRICE: f32 = 20.0;
    const NEAR: f32 = 0.06;
    let mut gaps: Vec<f32> = Vec::new();
    for line in lines {
        let mut end = None;
        for p in line {
            gaps.extend(end.map(|e: usize| (p.x0 as f32 - e as f32) / x));
            end = end.max(Some(p.x1));
        }
    }
    let price = |gap: f32| {
        let near: f32 = gaps.iter().map(|g| (1.0 - (g - gap).abs() / NEAR).max(0.0)).sum();
        near + PRICE * (gap - USUAL).abs()
    };
    let all = (0..=8).map(|i| 0.24 + 0.02 * i as f32);
    all.min_by(|a, b| price(*a).total_cmp(&price(*b))).unwrap_or(USUAL)
}

/// The pieces of a word, whether a hyphen follows, and the mark behind it with its end, see [`take_mark`]
struct Group {
    pieces: Vec<Piece>,
    hyphen: bool,
    mark: Option<(char, f32)>,
    around: Around,
}

/// A quotation mark or a bracket in front of a word and one behind it, with its outer end
pub(crate) type Around = (Option<(char, f32)>, Option<(char, f32)>);

/// Takes quotation marks and brackets off a word, so that they are not mistaken for letters.
fn take_around(strip: &Strip, pieces: &mut Vec<Piece>, baseline: f32, x: f32) -> Around {
    let mut around = (None, None);
    pieces.sort_by_key(|p| p.x0);
    let first: Vec<Piece> = pieces.iter().take(2).copied().collect();
    let sign = match first[..] {
        [a, b] if quotes(strip, &a, &b, baseline, x).is_some() => quotes(strip, &a, &b, baseline, x).map(|q| (q, 2)),
        [a, ..] if joined_quotes(strip, &a, baseline, x).is_some() => {
            joined_quotes(strip, &a, baseline, x).map(|q| (q, 1))
        }
        [a, ..] if bracket(strip, &a, baseline, x) == Some('(') => Some(('(', 1)),
        _ => None,
    };
    if let Some((sign, count)) = sign {
        let end = first[..count].iter().map(|p| p.x1).max().unwrap_or(0);
        let rest = &pieces[count..];
        // The dots of an "ü" stand above their letter.
        if !rest.is_empty() && rest.iter().all(|p| p.x0 + 1 >= end) {
            let sign = if sign == '”' { '"' } else { sign };
            around.0 = Some((sign, first[0].x0 as f32));
            pieces.drain(..count);
        }
    }
    around.1 = take_behind(strip, pieces, baseline, x);
    around
}

/// The same for those behind a word
fn take_behind(strip: &Strip, pieces: &mut Vec<Piece>, baseline: f32, x: f32) -> Option<(char, f32)> {
    // A period can stand below the marks behind it.
    let mut order = pieces.clone();
    order.sort_by_key(|p| std::cmp::Reverse(p.x1));
    let low = |p: &Piece| (p.y0 as f32) > baseline - 0.4 * x;
    let high: Vec<Piece> = order.iter().filter(|p| !low(p)).take(2).copied().collect();
    let sign = match high[..] {
        [b, a] if quotes(strip, &a, &b, baseline, x).is_some_and(|q| q != '„') => {
            quotes(strip, &a, &b, baseline, x).map(|q| (q, vec![a, b]))
        }
        [a, ..] if joined_quotes(strip, &a, baseline, x).is_some() => {
            joined_quotes(strip, &a, baseline, x).map(|q| (q, vec![a]))
        }
        [a, ..] if order[0].id == a.id && bracket(strip, &a, baseline, x) == Some(')') => Some((')', vec![a])),
        _ => None,
    };
    let (sign, taken) = sign?;
    let begin = taken.iter().map(|p| p.x0).min().unwrap_or(0);
    let rest: Vec<Piece> = pieces
        .iter()
        .filter(|p| taken.iter().all(|t| t.id != p.id))
        .copied()
        .collect();
    if !rest.iter().any(|p| !low(p)) || !rest.iter().all(|p| low(p) || p.x1 <= begin + 1) {
        return None;
    }
    *pieces = rest;
    let end = taken.iter().map(|p| p.x1).max().unwrap_or(begin);
    Some((sign, end as f32))
}

/// The same with the mark behind them, if its dot stands below them, as in italics: the mark, the sign, and the rest of the word
#[allow(clippy::type_complexity)]
fn take_slanted(
    strip: &Strip,
    pieces: &[Piece],
    baseline: f32,
    x: f32,
) -> Option<((char, f32), (char, f32), Vec<Piece>)> {
    let above = |y: usize| (baseline - y as f32) / x;
    let high = |p: &Piece| above(p.y1) > 0.7 && p.height() < 0.8 * x && p.width() < x;
    let (quotes, mut rest): (Vec<Piece>, Vec<Piece>) = pieces.iter().partition(|p| high(p));
    if quotes.is_empty() {
        return None;
    }
    let mark = take_mark(strip, &mut rest, baseline, x)?;
    rest.extend(quotes);
    let sign = take_behind(strip, &mut rest, baseline, x)?;
    Some((mark, sign, rest))
}

/// Are these two pieces beside one another a quotation mark? `“` is thicker at the bottom, and `”` and `"` are thicker at the top.
fn quotes(strip: &Strip, a: &Piece, b: &Piece, baseline: f32, x: f32) -> Option<char> {
    let above = |y: usize| (baseline - y as f32) / x;
    let near = |a: usize, b: usize| (above(a) - above(b)).abs() < 0.2;
    let small = |p: &Piece| (0.3..0.95).contains(&(p.height() / x)) && p.width() < 0.5 * x && p.width() < p.height();
    let gap = (b.x0 as f32 - a.x1 as f32) / x;
    let alike = (a.width() - b.width()).abs() < 0.2 * x;
    if !(small(a) && small(b) && near(a.y0, b.y0) && near(a.y1, b.y1) && alike && (-0.05..0.4).contains(&gap)) {
        return None;
    }
    if is_high(a, baseline, x) {
        Some(if heavy_below(strip, a) && heavy_below(strip, b) {
            '“'
        } else {
            '”'
        })
    } else {
        ((0.05..0.45).contains(&above(a.y0)) && above(a.y1) < -0.1).then_some('„')
    }
}

/// The same for a single piece, because both strokes can touch one another: there is less ink between them.
fn joined_quotes(strip: &Strip, p: &Piece, baseline: f32, x: f32) -> Option<char> {
    let size = (0.4..0.95).contains(&(p.width() / x)) && (0.35..0.95).contains(&(p.height() / x));
    if !size || !is_high(p, baseline, x) {
        return None;
    }
    let column = |c: usize| (p.y0..p.y1).map(|y| strip.ink[y * strip.width + c]).sum::<f32>();
    let ink: Vec<f32> = (p.x0..p.x1).map(column).collect();
    let third = ink.len() / 3;
    let most = |part: &[f32]| part.iter().copied().fold(0.0, f32::max);
    let between = ink[third..ink.len() - third].iter().copied().fold(f32::MAX, f32::min);
    let sides = most(&ink[..ink.len() / 2]).min(most(&ink[ink.len() / 2..]));
    // Slanted strokes share their columns, but not their rows.
    let mut gaps: Vec<f32> = (p.y0..p.y1)
        .map(|y| {
            let row = &strip.ink[y * strip.width + p.x0..y * strip.width + p.x1];
            let gap = |k: usize| row[k] / most(&row[..k]).min(most(&row[k + 1..])).max(0.01);
            (1..row.len() - 1).map(gap).fold(1.0, f32::min)
        })
        .collect();
    gaps.sort_by(f32::total_cmp);
    (between < 0.6 * sides || gaps[gaps.len() / 2] < 0.6).then(|| if heavy_below(strip, p) { '“' } else { '”' })
}

/// Does it stand at the top of the line, like an apostrophe?
fn is_high(p: &Piece, baseline: f32, x: f32) -> bool {
    let above = |y: usize| (baseline - y as f32) / x;
    (1.2..1.9).contains(&above(p.y0)) && above(p.y1) > 0.6
}

/// Is there more ink in the lower half of a piece, like in `“`, but not in `”` and `"`?
fn heavy_below(strip: &Strip, p: &Piece) -> bool {
    let ink = |rows: Range<usize>| -> f32 {
        let all = rows.flat_map(|y| y * strip.width + p.x0..y * strip.width + p.x1);
        all.filter(|&i| strip.owner[i] == p.id).map(|i| strip.ink[i]).sum()
    };
    let (half, odd) = ((p.y1 - p.y0) / 2, (p.y1 - p.y0) % 2);
    ink(p.y0 + half + odd..p.y1) > ink(p.y0..p.y0 + half)
}

/// The middle of the ink of a piece in some rows, as a column
fn middle(strip: &Strip, p: &Piece, rows: Range<usize>) -> f32 {
    let (mut sum, mut ink) = (0.0, 0.0);
    for i in rows.flat_map(|y| y * strip.width + p.x0..y * strip.width + p.x1) {
        if strip.owner[i] == p.id {
            sum += strip.ink[i] * (i % strip.width) as f32;
            ink += strip.ink[i];
        }
    }
    sum / f32::max(ink, 0.01)
}

/// Is it a bracket? Both of its ends bend to the same side, and it is higher than all letters.
fn bracket(strip: &Strip, p: &Piece, baseline: f32, x: f32) -> Option<char> {
    /// How far the ends stand aside, in x-heights
    const BENT: f32 = 0.07;
    let above = |y: usize| (baseline - y as f32) / x;
    // In some prints, it only reaches down to the baseline.
    let long = above(p.y0) > 1.3 && above(p.y1) < 0.1 && p.height() > 1.5 * x && p.width() < 0.7 * x;
    if !long {
        return None;
    }
    let middle = |rows: Range<usize>| middle(strip, p, rows);
    let part = (p.y1 - p.y0) / 5;
    let (top, bottom) = (middle(p.y0..p.y0 + part), middle(p.y1 - part..p.y1));
    let center = middle(p.y0 + 2 * part..p.y1 - 2 * part);
    if top.min(bottom) > center + BENT * x {
        Some('(')
    } else {
        (top.max(bottom) < center - BENT * x).then_some(')')
    }
}

/// Takes the brackets around a whole line in italics off its first and its last word, like "(only some of them)". Returns
/// whether there are any.
pub(crate) fn take_brackets(strip: &Strip, r: &mut Row, x: f32) -> bool {
    let (Some(first), Some(last)) = (r.chunks.first(), r.chunks.last()) else {
        return false;
    };
    // The brackets can stand a bit apart from their words, and behind a mark.
    let end = last.mark.map_or(last.x1, |m| m.1.max(last.x1));
    let ends = Some((first.x0 - x, end + x));
    let line = on_line(strip, r.baseline, x, ends);
    let is = |p: &&Piece, sign: char| leaning_bracket(strip, p, r.baseline, x) == Some(sign);
    let open = line.first().filter(|p| is(p, '('));
    let close = line.iter().max_by_key(|p| p.x1).filter(|p| is(p, ')'));
    let (Some(open), Some(close)) = (open, close) else {
        return false;
    };
    for c in &mut r.chunks {
        c.pieces.retain(|id| ![open.id, close.id].contains(id));
        let own = || c.pieces.iter().map(|&id| strip.pieces[id as usize - 1]);
        let (x0, x1) = (own().map(|p| p.x0).min(), own().map(|p| p.x1).max());
        (c.x0, c.x1) = (x0.map_or(c.x0, |x| x as f32), x1.map_or(c.x1, |x| x as f32));
    }
    r.chunks.retain(|c| !c.pieces.is_empty());
    let count = r.chunks.len();
    if count > 0 {
        r.chunks[0].around.0 = Some(('(', open.x0 as f32));
        r.chunks[count - 1].around.1 = Some((')', close.x1 as f32));
    }
    count > 0
}

/// The same as [`bracket`], but it can lean to the right.
fn leaning_bracket(strip: &Strip, p: &Piece, baseline: f32, x: f32) -> Option<char> {
    /// How far the ends stand aside, in x-heights
    const BENT: f32 = 0.07;
    let above = |y: usize| (baseline - y as f32) / x;
    if above(p.y0) < 1.3 || above(p.y1) > -0.05 || p.height() < 1.5 * x || p.width() > x {
        return None;
    }
    let middle = |rows: Range<usize>| middle(strip, p, rows);
    let part = (p.y1 - p.y0) / 5;
    let ends = (middle(p.y0..p.y0 + part) + middle(p.y1 - part..p.y1)) / 2.0;
    let center = middle(p.y0 + 2 * part..p.y1 - 2 * part);
    if (ends - center).abs() < BENT * x {
        return None;
    }
    Some(if ends > center { '(' } else { ')' })
}

/// Takes the last two pieces of a word if they are a mark that no letter looks like: a dot or a comma below a stroke or
/// another dot. Returns it with its right end.
fn take_mark(strip: &Strip, pieces: &mut Vec<Piece>, baseline: f32, x: f32) -> Option<(char, f32)> {
    /// Largest width and distance of the middles, in x-heights
    const WIDE: f32 = 0.55;
    const ASIDE: f32 = 0.25;
    const SLANTED: f32 = 0.35;
    /// Space in front of a mark that looks a bit like a letter, in x-heights
    const APART: f32 = 0.4;
    /// Largest distance of the middles without this space
    const STRAIGHT: f32 = 0.08;
    /// Share of the ink of a comma that is below the baseline, see `mark_behind`, and gray of the paper
    const COMMA: f32 = 0.1;
    const PAPER: f32 = 0.04;
    let mut order: Vec<usize> = (0..pieces.len()).collect();
    order.sort_by_key(|&i| pieces[i].x1);
    if let Some(last) = order
        .last()
        .map(|&i| pieces[i])
        .filter(|last| pieces.iter().all(|p| p.id == last.id || p.x1 <= last.x0))
        && let Some(mark) = joined_mark(strip, &last, baseline, x)
        && pieces
            .iter()
            .all(|p| p.id == last.id || last.x0 as f32 - p.x1 as f32 > APART * x)
    {
        pieces.retain(|p| p.id != last.id);
        return Some((mark, last.x1 as f32));
    }
    // The hook of a question mark can be broken: its two parts stand above one another and the dot.
    let mut three: Vec<Piece> = order.iter().rev().take(3).map(|&i| pieces[i]).collect();
    three.sort_by_key(|p| p.y0);
    let broken = match three[..] {
        [p, q, low] if p.y1.max(q.y1) < low.y0 => {
            let columns = p.x1.min(q.x1).saturating_sub(p.x0.max(q.x0));
            (2 * columns > p.width().min(q.width()) as usize).then_some((p, q, low))
        }
        _ => None,
    };
    let (mut up, part, low) = match (broken, order.as_slice()) {
        (Some((p, q, low)), _) => (p, Some(q), low),
        (None, &[.., a, b]) if pieces[a].y0 < pieces[b].y0 => (pieces[a], None, pieces[b]),
        (None, &[.., a, b]) => (pieces[b], None, pieces[a]),
        _ => return None,
    };
    if let Some(p) = part {
        (up.x0, up.x1) = (up.x0.min(p.x0), up.x1.max(p.x1));
        (up.y0, up.y1) = (up.y0.min(p.y0), up.y1.max(p.y1));
    }
    let own = |p: &Piece| p.id == up.id || p.id == low.id || part.is_some_and(|q| q.id == p.id);
    let middle = |p: Piece| (p.x0 + p.x1) as f32 / 2.0;
    let left = up.x0.min(low.x0);
    // Heights above the baseline, in x-heights
    let above = |y: usize| (baseline - y as f32) / x;
    let apart = pieces.iter().all(|p| own(p) || p.x1 <= left);
    let dot = low.height() < 0.5 * x && above(low.y1).abs() < 0.15;
    let pair = low.y0 > up.y1
        && up.width().max(low.width()) < WIDE * x
        // The dot of a slanted stroke is at its left.
        && (-ASIDE..if dot { SLANTED } else { ASIDE }).contains(&((middle(up) - middle(low)) / x))
        && low.height() > 0.1 * x
        && (0.1..0.55).contains(&above(low.y0));
    let row = |up: f32| (baseline - up * x).round().max(0.0) as usize;
    let ink = |rows: Range<usize>, columns: Range<usize>| {
        let rows = rows.start.min(strip.height)..rows.end.min(strip.height);
        let one = |y: usize| &strip.ink[y * strip.width..][columns.start..columns.end.min(strip.width)];
        rows.flat_map(one).map(|v| (v - PAPER).max(0.0)).sum::<f32>()
    };
    // The tail of a comma can be paler than its dot, and it reaches farther to the left.
    let tail = || {
        let columns = low.x0.saturating_sub((0.25 * x) as usize)..low.x1 + (0.1 * x) as usize;
        let below = ink(row(-0.08)..row(-0.5), columns.clone());
        below > COMMA * (below + ink(row(0.35)..row(-0.08), columns))
    };
    let long = low.height() < 0.9 * x && (-0.6..=-0.12).contains(&above(low.y1));
    let mark = if (0.8..1.6).contains(&(up.height() / x)) && (1.25..1.9).contains(&above(up.y0)) && dot {
        // The hook of a question mark leaves more paper in its box than a stroke, and is wide itself: the box of a slanted
        // stroke is, but none of its rows.
        let share = ink(up.y0..up.y1, up.x0..up.x1) / (up.width() * up.height());
        let widest = (up.y0..up.y1).map(|y| {
            let row = strip
                .ink
                .get(y * strip.width + up.x0..y * strip.width + up.x1)
                .unwrap_or(&[]);
            let dark = |v: &f32| *v >= INK;
            let ends = row.iter().position(dark).zip(row.iter().rposition(dark));
            ends.map_or(0, |(from, to)| to + 1 - from)
        });
        let widest = widest.max().unwrap_or(0) as f32;
        if widest > 0.35 * x && share < 0.55 {
            '?'
        } else if part.is_none() {
            '!'
        } else {
            return None;
        }
    } else if (0.1..0.5).contains(&(up.height() / x))
        && (0.6..1.15).contains(&above(up.y0))
        && (dot || long)
        && part.is_none()
    {
        if long || tail() { ';' } else { ':' }
    } else {
        return None;
    };
    // The end of a pale arm above a period looks like a colon, as in "by.", but the period is farther to the right.
    let space = |p: &Piece| own(p) || (left as f32 - p.x1 as f32) > APART * x;
    let straight = (middle(up) - middle(low)).abs() < STRAIGHT * x;
    if !(apart && pair) || ":;".contains(mark) && !straight && !pieces.iter().all(space) {
        return None;
    }
    let end = up.x1.max(low.x1) as f32;
    pieces.retain(|p| !own(p));
    Some((mark, end))
}

/// The same for a mark whose two parts touch each other: only a few pixels connect them.
fn joined_mark(strip: &Strip, p: &Piece, baseline: f32, x: f32) -> Option<char> {
    /// Width of the thinnest row compared with the rows above and below it
    const THIN: f32 = 0.5;
    /// Largest width of a row and of all rows of a slanted stroke, in x-heights
    const WIDE: f32 = 0.5;
    const SLANTED: f32 = 0.7;
    let above = |y: usize| (baseline - y as f32) / x;
    let tail = (-0.6..=-0.12).contains(&above(p.y1));
    let mark = match above(p.y0) {
        0.6..1.1 if tail => ';',
        1.25..1.9 if above(p.y1).abs() < 0.15 => '!',
        _ => return None,
    };
    if p.width() > if mark == '!' { SLANTED } else { WIDE } * x {
        return None;
    }
    let own = |y: usize| {
        let row = y * strip.width;
        let ink: Vec<usize> = (row + p.x0..row + p.x1)
            .filter(|&i| strip.owner[i] == p.id && strip.ink[i] >= INK)
            .collect();
        // The arms of a "y" have a gap between them.
        let whole = ink.last().zip(ink.first()).is_none_or(|(b, a)| b - a < ink.len());
        if whole { ink.len() } else { 0 }
    };
    let rows: Vec<usize> = (p.y0..p.y1).map(own).collect();
    // Between both parts, which is just above the dot below
    let row = |up: f32| ((baseline - up * x).max(0.0) as usize).clamp(p.y0 + 1, p.y1 - 1) - p.y0;
    let lowest = if mark == '!' { 0.1 } else { 0.2 };
    let thinnest = (row(0.6)..row(lowest)).min_by_key(|&y| rows[y])?;
    let widest = |rows: &[usize]| rows.iter().copied().max().unwrap_or(0) as f32;
    // A stroke gets thinner towards its dot, but the stems of letters are straight.
    let upper = if mark == '!' {
        &rows[row(1.0)..=row(0.8)]
    } else {
        &rows[..thinnest]
    };
    let least = widest(upper).min(widest(&rows[thinnest..]));
    (rows[thinnest] as f32 <= THIN * least && widest(&rows) <= WIDE * x).then_some(mark)
}

/// Does a word end in front of the piece `next` because its last piece is a comma, even if there is hardly any space behind it?
fn ends_with_comma(word: &[Piece], next: &Piece, baseline: f32, x: f32) -> bool {
    let above = |y: usize| (baseline - y as f32) / x;
    let Some(last) = word.last() else { return false };
    let comma = (0.05..0.4).contains(&above(last.y0))
        && (-0.65..-0.12).contains(&above(last.y1))
        && last.width() < 0.45 * x
        && last.height() > 0.25 * x;
    // The tails of letters are below them, and an arm reaches over the comma only a little.
    let middle = (last.x0 + last.x1) / 2;
    let free = |o: &Piece| o.x1 <= middle || o.x0 >= last.x1;
    // Two commas in front of a word are a quotation mark.
    let letters = word.iter().any(|p| above(p.y0) > 0.6);
    comma && letters && word[..word.len() - 1].iter().chain([next]).all(free)
}

/// Is it the number of a verse with its period, right in front of the first word?
fn is_number(first: &[Piece], next: &Piece, baseline: f32, x: f32) -> bool {
    let above = |y: usize| (baseline - y as f32) / x;
    let &[digit, dot] = first else { return false };
    let tall = |p: &Piece| above(p.y0) > 1.25 && above(p.y1).abs() < 0.2;
    let period = above(dot.y0) < 0.45 && above(dot.y1).abs() < 0.2 && dot.width() < 0.5 * x;
    tall(&digit) && digit.width() < 1.4 * x && period && dot.x0 + 1 >= digit.x1 && dot.x1 <= next.x0 && tall(next)
}

/// Does it have the shape and the height of a hyphen?
fn is_flat(p: &Piece, baseline: f32, x: f32) -> bool {
    let middle = baseline - (p.y0 + p.y1) as f32 / 2.0;
    p.height() < 0.4 * x && p.width() > 1.4 * p.height() && (0.2 * x..0.8 * x).contains(&middle)
}

/// Is it a hyphen that is hardly longer than high, as in old prints? The dots that show there how long a syllable is held
/// stand on the baseline, and those of an i are higher.
fn is_stubby(p: &Piece, baseline: f32, x: f32) -> bool {
    let middle = (baseline - (p.y0 + p.y1) as f32 / 2.0) / x;
    (0.25 * x..=0.6 * x).contains(&p.height())
        && (0.25 * x..=0.7 * x).contains(&p.width())
        && p.width() > 0.95 * p.height()
        && (0.33..0.7).contains(&middle)
}

/// Takes the hyphens away that are not longer than the dots of a screen or the dirt around the lines.
fn drop_specks(strips: &[Strip], rows: &mut [Row], x: f32) {
    const LENGTH: Range<f32> = 0.25..0.95;
    const HEIGHT: Range<f32> = 0.1..0.5;
    /// No hyphen and no dot of an "i" is so far above or below a baseline, in x-heights.
    const ABOVE: f32 = 1.9;
    const BELOW: f32 = 0.45;
    /// Fewer say nothing. In a screen, most dots are smaller than any hyphen, and they are at least such a share of all pieces.
    /// Other copies have less dust, so that the larger pieces there are strokes of the music, or hyphens of other lines.
    const MANY: usize = 6;
    const DUST: f32 = 0.2;
    /// A hyphen is longer than most of them by so much.
    const LONGER: f32 = 1.3;
    let speck = |p: &Piece| {
        let (length, height) = (p.width() / x, p.height() / x);
        LENGTH.contains(&length) && HEIGHT.contains(&height) && length > 0.95 * height
    };
    let (mut lengths, mut dust, mut all): (Vec<f32>, usize, usize) = (Vec::new(), 0, 0);
    for (i, strip) in strips.iter().enumerate() {
        let lines: Vec<f32> = rows.iter().filter(|r| r.strip == i).map(|r| r.baseline).collect();
        let apart = |p: &&Piece| {
            let above = |b: &f32| (b - (p.y0 + p.y1) as f32 / 2.0) / x;
            !lines.is_empty() && lines.iter().map(above).all(|a| a > ABOVE || a < -BELOW)
        };
        all += if lines.is_empty() { 0 } else { strip.pieces.len() };
        for p in strip.pieces.iter().filter(apart) {
            dust += usize::from(p.width().max(p.height()) < LENGTH.start * x);
            lengths.extend(speck(p).then(|| p.width()));
        }
    }
    if lengths.len() < MANY || (dust as f32) < DUST * all as f32 {
        return;
    }
    lengths.sort_by(f32::total_cmp);
    let least = LONGER * lengths[lengths.len() / 2];
    for r in rows {
        let pieces = on_line(&strips[r.strip], r.baseline, x, None);
        let hyphen = |p: &&Piece| is_flat(p, r.baseline, x) || is_stubby(p, r.baseline, x);
        let starts: Vec<f32> = r.chunks.iter().skip(1).map(|c| c.x0).chain([f32::MAX]).collect();
        for (c, next) in r.chunks.iter_mut().zip(starts).filter(|(c, _)| c.hyphen) {
            let between = pieces.iter().filter(hyphen);
            let between = between.filter(|p| p.x0 as f32 >= c.x1 - 1.0 && (p.x1 as f32) < next + 1.0);
            let longest = between.map(|p| p.width()).max_by(f32::total_cmp);
            if longest.is_some_and(|l| l < least) {
                (c.hyphen, c.part) = (false, false);
            }
        }
    }
}

/// Can it be a period or a comma?
fn is_low(p: &Piece, baseline: f32, x: f32) -> bool {
    baseline - (p.y0 as f32) < 0.45 * x
}

/// Does it have the size and the place of a period or a comma?
fn is_low_mark(p: &Piece, baseline: f32, x: f32) -> bool {
    let above = |y: usize| (baseline - y as f32) / x;
    let size = p.width() < 0.45 * x && p.height() > 0.12 * x;
    size && (0.12..0.5).contains(&above(p.y0)) && (-0.6..0.15).contains(&above(p.y1))
}

/// The marks of a word that have the size and the place of an apostrophe
fn apostrophes(pieces: &[Piece], baseline: f32, x: f32) -> Vec<Piece> {
    // A period or a comma can stand below it, as in "goin’,".
    let below = |o: &Piece, p: &Piece| o.x1 <= p.x0 + 1 || p.x1 <= o.x0 + 1 || is_low(o, baseline, x);
    let alone = |p: &Piece| pieces.iter().all(|o| o.id == p.id || below(o, p));
    let high = |p: &&Piece| {
        let (top, bottom) = (baseline - p.y0 as f32, baseline - p.y1 as f32);
        (1.1 * x..1.8 * x).contains(&top) && bottom > 0.6 * x && p.height() > 0.3 * x && p.width() < 0.6 * x && alone(p)
    };
    pieces.iter().filter(high).copied().collect()
}

/// Splits a text line at its gaps and hyphens.
fn chunks(
    strip: &Strip,
    (baseline, own): (f32, Option<(f32, f32)>),
    x: f32,
    gap: f32,
    events: &[Sung],
    s: f32,
) -> Vec<Chunk> {
    /// From the end of a word to that of its mark, in x-heights. The space in front of a "!" can be wide.
    const MARK_BEHIND: f32 = 1.4;
    const STROKE_BEHIND: f32 = 2.1;
    const PERIOD_BEHIND: f32 = 0.9;
    /// Smallest gap if the words belong to different notes, in x-heights, and how close they have to be to these, in staff spacings.
    const SMALL_GAP: f32 = 0.22;
    const NEAR: f32 = 0.6;
    /// Smaller than any dot
    const SPECK: f32 = 0.2;
    /// Largest width of a period or a comma. Even short lines behind held syllables are longer.
    const MARK: f32 = 0.4;
    let pieces = on_line(strip, baseline, x, own);
    let speck = |p: &Piece| p.height() < SPECK * x && p.width() < SPECK * x;
    let stubby = |i: usize| {
        let apart =
            |o: &Piece| o.x1 as f32 + gap * x < pieces[i].x0 as f32 || o.x0 as f32 > pieces[i].x1 as f32 + gap * x;
        let others = pieces.iter().enumerate().filter(|(k, o)| *k != i && !speck(o));
        is_stubby(&pieces[i], baseline, x) && { others }.all(|(_, o)| apart(o))
    };
    let marks: Vec<bool> = pieces
        .iter()
        .map(|p| {
            // Not the dot of an exclamation mark, and not the foot of another letter
            let above = |o: &Piece| o.x0 < p.x1 && p.x0 < o.x1 && o.y1 <= p.y0;
            is_low_mark(p, baseline, x) && !pieces.iter().any(above)
        })
        .collect();
    let hyphens: Vec<bool> = (0..pieces.len())
        .map(|i| is_flat(&pieces[i], baseline, x) || stubby(i))
        .collect();
    // Lines at the baseline show how long the last syllable is held.
    let extender = |p: &Piece| {
        let low = baseline - (p.y0 as f32) < 0.35 * x;
        let short = p.height() < 0.22 * x || p.width() > 2.2 * p.height();
        p.height() < 0.35 * x && (p.width() > 1.2 * x || low && short && p.width() > 0.6 * x)
    };
    let mut groups: Vec<(Vec<Piece>, bool)> = Vec::new();
    let mut end = f32::MIN;
    for ((p, hyphen), mark) in pieces.into_iter().zip(hyphens).zip(marks) {
        let above = |o: &Piece| o.x0 < p.x1 && p.x0 < o.x1 && !speck(o);
        if hyphen || extender(&p) {
            let covered = groups.last().is_some_and(|g| g.0.iter().any(above));
            if !covered {
                let mut words = groups.iter_mut().rev().filter(|g| !g.0.iter().all(speck));
                if let Some(last) = words.next().filter(|_| hyphen && p.width() < 1.6 * x) {
                    last.1 = true;
                }
                end = f32::MIN;
                continue;
            }
        }
        let first = groups
            .iter()
            .rev()
            .nth(1)
            .and_then(|g| g.0.last())
            .is_none_or(|o| groups.last().is_some_and(|g| g.0[0].x0 as f32 - o.x1 as f32 > 3.0 * x));
        let numbered = first && groups.last().is_some_and(|g| is_number(&g.0, &p, baseline, x));
        // Old prints have a space in front of a period or comma as well. Below notes, such dots can be specks.
        let mark = mark && events.is_empty() && p.x0 as f32 - end < PERIOD_BEHIND * x;
        if p.x0 as f32 - end > gap * x && !mark
            || numbered
            || groups.last().is_some_and(|g| ends_with_comma(&g.0, &p, baseline, x))
        {
            groups.push((Vec::new(), false));
        }
        end = end.max(p.x1 as f32);
        groups.last_mut().expect("just added").0.push(p);
    }
    // Words that are printed close together, but below different notes.
    let nearest = |x0: usize, x1: usize| {
        let distance = |e: usize| events[e].distance(x0 as f32, x1 as f32, s);
        let best = (0..events.len()).min_by(|&a, &b| distance(a).total_cmp(&distance(b)))?;
        (distance(best) < NEAR).then_some(best)
    };
    // The widest gap of a group that can stand between two words
    let between = |g: &[Piece]| {
        let gap = |k: usize| g[k].x0 as f32 - g[..k].iter().map(|p| p.x1).max().unwrap_or(0) as f32;
        let apart = |&k: &usize| {
            let end = g[..k].iter().map(|p| p.x1).max().unwrap_or(0);
            let next = g[k..].iter().map(|p| p.x1).max().unwrap_or(0);
            let (a, b) = (nearest(g[0].x0, end), nearest(g[k].x0, next));
            // The words after the next one do not belong to the note any more.
            let b = b.or_else(|| nearest(g[k].x0, g[k].x0 + s as usize));
            // A period belongs to the word in front of it, even if that is held until the next note.
            let mark = matches!(g[k..], [p] if p.width() < MARK * x && is_low(&p, baseline, x));
            !mark && gap(k) > SMALL_GAP * x && a.is_some() && b.is_some() && a != b
        };
        let all = (1..g.len()).filter(apart);
        all.max_by(|&a, &b| gap(a).total_cmp(&gap(b)).then(b.cmp(&a)))
    };
    let mut split: Vec<(Vec<Piece>, bool)> = Vec::new();
    let mut open: Vec<(Vec<Piece>, bool)> = groups.into_iter().rev().collect();
    while let Some((mut g, hyphen)) = open.pop() {
        match between(&g) {
            Some(k) => {
                let rest = g.split_off(k);
                open.extend([(rest, hyphen), (g, false)]);
            }
            None => split.push((g, hyphen)),
        }
    }
    let mut groups: Vec<Group> = Vec::new();
    for (mut pieces, hyphen) in split {
        let mut around = take_around(strip, &mut pieces, baseline, x);
        let mut mark = take_mark(strip, &mut pieces, baseline, x);
        if mark.is_some() && around.1.is_none() {
            around.1 = take_behind(strip, &mut pieces, baseline, x);
        } else if mark.is_none()
            && around.1.is_none()
            && let Some((found, sign, rest)) = take_slanted(strip, &pieces, baseline, x)
        {
            (mark, around.1, pieces) = (Some(found), Some(sign), rest);
        }
        match groups.last_mut() {
            // Old prints have a space in front of it.
            Some(last) if pieces.is_empty() => {
                let end = last.pieces.iter().map(|p| p.x1).max().unwrap_or(0) as f32;
                let near = mark.is_some_and(|(mark, x1)| {
                    let most = if mark == '!' { STROKE_BEHIND } else { MARK_BEHIND };
                    x1 - end < most * x
                });
                if near && last.mark.is_none() && !last.hyphen {
                    last.mark = mark;
                    // Without letters, a quotation mark in front of this mark belongs to the word as well.
                    let behind = around.0.filter(|q| "“”\"".contains(q.0));
                    last.around.1 = last.around.1.or(behind);
                }
            }
            _ => groups.push(Group {
                pieces,
                hyphen,
                mark,
                around,
            }),
        }
    }
    // Specks and the dots of notes are no letters.
    groups.retain(|g| g.pieces.iter().any(|p| p.height() > 0.6 * x));
    groups
        .into_iter()
        .map(
            |Group {
                 pieces: g,
                 hyphen,
                 mark,
                 around,
             }| {
                let (x0, x1) = (g[0].x0 as f32, g.iter().map(|p| p.x1).max().unwrap_or(0) as f32);
                let pieces: Vec<u32> = g.iter().map(|p| p.id).collect();
                let last = g.iter().max_by_key(|p| p.x1);
                let attached = last.and_then(|p| strip.attached_hyphen(p, baseline, x));
                let (x1, hyphen) = attached.map_or((x1, hyphen), |(end, own)| (end as f32, own));
                let mut line = strip.line(&pieces, x0 - 0.25 * x, x1 + 0.25 * x, baseline, x);
                if attached.is_some() {
                    let end = ((x1 - x0) / x + 0.25) * X_HEIGHT;
                    line.clear(end.ceil() as usize..line.width);
                }
                Chunk {
                    x0,
                    x1,
                    shortened: apostrophes(&g, baseline, x).len() == 1,
                    others: Vec::new(),
                    expected: false,
                    follows: None,
                    mark,
                    around,
                    dy: 0.0,
                    number: None,
                    line,
                    pieces,
                    hits: Vec::new(),
                    text: String::new(),
                    gain: 0.0,
                    score: 0.0,
                    sure: 0.0,
                    hyphen,
                    part: hyphen,
                }
            },
        )
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::reading::fit_row;

    /// Pieces of 10 pixels width side by side, with their distances from the baseline to the top and the bottom edge
    fn strip(edges: &[(i32, i32)]) -> Strip {
        let piece = |(i, &(top, bottom)): (usize, &(i32, i32))| Piece {
            x0: 15 * i,
            x1: 15 * i + 10,
            y0: (50 - top) as usize,
            y1: (50 - bottom) as usize,
            id: i as u32 + 1,
        };
        Strip {
            staff: 0,
            top: 0.0,
            width: 15 * edges.len(),
            height: 60,
            ink: Vec::new(),
            owner: Vec::new(),
            covered: Vec::new(),
            crossed: Vec::new(),
            touching: Vec::new(),
            cut: Vec::new(),
            pieces: edges.iter().enumerate().map(piece).collect(),
        }
    }

    #[test]
    fn small_letters_give_the_size_even_if_tall_ones_are_more_frequent() {
        // As in "la la la" above figures
        let short_words = [(30, 0), (30, 0), (21, 0)].repeat(8);
        assert!((x_height(&[strip(&short_words)], 20.0) - 21.0).abs() < 1.5);
        let words = [(21, 0), (21, 0), (30, 0)].repeat(8);
        assert!((x_height(&[strip(&words)], 20.0) - 21.0).abs() < 1.5);
        // A few stray parts below the size of the small letters do not count.
        let torn = [[(21, 0)].repeat(20), [(14, 0)].repeat(4)].concat();
        assert!((x_height(&[strip(&torn)], 20.0) - 21.0).abs() < 1.5);
    }

    #[test]
    fn specks_are_no_hyphens() {
        // "na na" twice, with a dash of so many pixels in the first gap and a longer one in the second
        let words = [0, 80, 160].map(|x| (100 + x..140 + x, 30..50));
        let hyphens = |length: usize, specks: usize, dust: usize| {
            let dashes = [(150..150 + length, 38..43), (228..242, 38..43)];
            let dirt: Vec<_> = (0..specks).map(|i| (60 + 30 * i..67 + 30 * i, 6..11)).collect();
            let dots: Vec<_> = (0..dust).map(|i| (5 + 9 * i..8 + 9 * i, 0..3)).collect();
            let strips = [drawn(&[&words[..], &dashes, &dirt, &dots].concat())];
            let mut rows = [Row {
                strip: 0,
                baseline: 50.0,
                own: None,
                chunks: chunks(&strips[0], (50.0, None), 20.0, 0.34, &[], 20.0),
            }];
            drop_specks(&strips, &mut rows, 20.0);
            rows[0].chunks.iter().map(|c| c.hyphen).collect::<Vec<_>>()
        };
        assert_eq!(hyphens(8, 3, 40), [true, true, false]);
        assert_eq!(hyphens(8, 8, 40), [false, true, false]);
        assert_eq!(hyphens(12, 8, 40), [true, true, false]);
        // Strokes of the music, with hardly any dust
        assert_eq!(hyphens(8, 8, 2), [true, true, false]);
    }

    #[test]
    fn letters_show_their_size_among_many_tall_ones() {
        let few = [("Hal le lu jah", 40, 60, 0), ("Hal le lu", 700, 60, 0)];
        let chords = [
            ("F Bb C F Bb F C", 40, 110, 1),
            ("Bb F Bb C F C Bb", 500, 110, 1),
            ("C F Bb F", 960, 110, 1),
            ("F F F C F F F C F F F C F F F C F F F C", 40, 160, 1),
            ("F F F C F F F C F F F C F F F C F F F C", 40, 210, 1),
        ];
        // The tall letters have 26 pixels, the small ones 18.
        let strips = [typeset(&[&few[..], &chords].concat())];
        let usual = x_height(&strips, 20.0);
        assert!(usual > 24.0, "{usual}");
        let size = size_of_letters(&strips, 20.0);
        assert!((16.5..19.5).contains(&size), "{size}");
        let usual = [typeset(&[
            ("When all the birds are singing in the morning", 40, 60, 0),
            chords[0],
        ])];
        assert_eq!(size_of_letters(&usual, 20.0), x_height(&usual, 20.0));
    }

    #[test]
    fn running_text_does_not_follow_the_notes() {
        let events: Vec<Sung> = (0..24)
            .map(|i| Sung {
                x: 50.0 * i as f32,
                head: i,
                held: false,
            })
            .collect();
        let row = |place: &dyn Fn(usize) -> f32| Row {
            strip: 0,
            baseline: 0.0,
            own: None,
            chunks: (0..20)
                .map(|i| chunk("word", place(i) - 15.0, place(i) + 15.0))
                .collect(),
        };
        // Spaces of 8 pixels between the words of a footnote
        assert!(row(&|i| 20.0 + 38.0 * i as f32).is_running(&events, 12.0, 12.0));
        assert!(!row(&|i| 50.0 * i as f32).is_running(&events, 12.0, 12.0));
        // Two verses side by side, with and without their numbers
        let columns = |number: Option<VerseNumber>| {
            let mut row = row(&|i| 20.0 + 38.0 * i as f32);
            row.chunks.truncate(14);
            for i in [0, 7] {
                row.chunks[i].number = number.clone();
            }
            row.is_running(&events, 12.0, 12.0)
        };
        let number = VerseNumber {
            text: "3.".to_string(),
            x: 0.0,
            y: 0.0,
            half_width: 5.0,
        };
        assert!(columns(Some(number)) && !columns(None));
        // Syllables at the notes, even if these stand close together
        let events: Vec<Sung> = events.into_iter().map(|e| Sung { x: 0.76 * e.x, ..e }).collect();
        assert!(!row(&|i| 38.0 * i as f32).is_running(&events, 12.0, 12.0));
    }

    #[test]
    fn words_are_apart_if_their_gaps_are_wider_than_the_others() {
        let words = |gaps: &[usize]| {
            let mut x = 0;
            let mut line = strip(&[(20, 0)]).pieces;
            for (i, gap) in gaps.iter().enumerate() {
                x += 10 + gap;
                line.push(Piece {
                    x0: x,
                    x1: x + 10,
                    id: i as u32 + 2,
                    ..line[0]
                });
            }
            let least = prose_gap(&line, 20.0);
            1 + gaps.iter().filter(|g| **g as f32 / 20.0 >= least).count()
        };
        assert_eq!(words(&[2, 3, 2, 10, 2, 3, 9, 2]), 3);
        // Narrow type
        assert_eq!(words(&[0, 1, 0, 5, 1, 0, 6, 1]), 3);
        // Spaced out, in one word and in two
        assert_eq!(words(&[9, 10, 8, 9, 10]), 1);
        assert_eq!(words(&[9, 10, 8, 22, 9, 10]), 2);
    }

    /// The word made of pieces with these edges, with an apostrophe if there is one
    fn with_apostrophe(text: &str, edges: &[(i32, i32)]) -> String {
        with_apostrophe_in(strip(edges), text)
    }

    fn with_apostrophe_in(strip: Strip, text: &str) -> String {
        let mut chunk = chunk(text, 0.0, strip.width as f32);
        chunk.pieces = strip.pieces.iter().map(|p| p.id).collect();
        chunk.add_apostrophe(&strip, 50.0, 21.0, |t| t == "it’s");
        chunk.text
    }

    #[test]
    fn commas_can_stand_below_an_apostrophe() {
        let (letter, mark, comma) = ((21, 0), (30, 18), (4, -6));
        assert_eq!(with_apostrophe("an,", &[letter, letter, mark, comma]), "an’,");
        assert_eq!(with_apostrophe("an,", &[letter, letter, comma]), "an,");
        let mut near = strip(&[letter, letter, mark, comma]);
        near.pieces[3].x0 -= 9;
        assert_eq!(with_apostrophe_in(near, "an,"), "an’,");
    }

    #[test]
    fn apostrophes_can_touch_an_r() {
        let read = |text: &str, mark: (Range<usize>, Range<usize>)| {
            with_apostrophe_in(
                drawn(&[(20..35, 30..50), (40..44, 30..50), (44..51, 30..34), mark]),
                text,
            )
        };
        assert_eq!(read("or", (48..51, 21..30)), "or’");
        assert_eq!(read("or,", (48..51, 21..30)), "or’,");
        assert_eq!(read("or", (48..51, 29..30)), "or");
        // The stem of a "d", another letter, and a curve
        assert_eq!(read("or", (40..44, 21..30)), "or");
        assert_eq!(read("od", (48..51, 21..30)), "od");
        assert_eq!(read("or", (48..51, 5..30)), "or");
        // The "d" of "ordered" at the end of a divided word
        let strip = drawn(&[(20..35, 30..50), (40..51, 30..50), (80..95, 30..50), (92..95, 20..50)]);
        let mut first = chunk("or", 20.0, 51.0);
        first.pieces = strip.pieces.iter().map(|p| p.id).collect();
        first.add_apostrophe(&strip, 50.0, 21.0, |_| false);
        assert_eq!(first.text, "or");
    }

    #[test]
    fn commas_can_stand_right_in_front_of_the_next_word() {
        let read = |first: &str, marks: &[(Range<usize>, Range<usize>)]| {
            let word = [(10..25, 30..50), (28..43, 30..50)];
            let strip = drawn(&[&word, marks, &[(56..70, 30..50)]].concat());
            let part = |text: &str, x0: usize, x1: usize| {
                let own = strip.pieces.iter().filter(|p| p.x0 >= x0 && p.x1 <= x1);
                Chunk {
                    pieces: own.map(|p| p.id).collect(),
                    ..chunk(text, x0 as f32, x1 as f32)
                }
            };
            let (mut a, mut b) = (part(first, 10, 43), part("on", 46, 70));
            a.add_mark_of(&mut b, &strip, 50.0, 20.0);
            (a.with_mark(), b.x0)
        };
        assert_eq!(read("he", &[(46..51, 45..54)]), ("he,".to_string(), 56.0));
        assert_eq!(read("he", &[(46..51, 45..50)]), ("he.".to_string(), 56.0));
        // A number, a letter, and quotation marks
        assert_eq!(read("2", &[(46..51, 45..54)]).0, "2");
        assert_eq!(read("he", &[(46..51, 30..50)]).0, "he");
        assert_eq!(read("he", &[(46..49, 45..54), (51..54, 45..54)]).0, "he");
    }

    #[test]
    fn apostrophes_stand_in_front_of_an_s_behind_unknown_syllables() {
        let (letter, mark) = ((21, 0), (30, 18));
        let edges = [letter, letter, letter, letter, mark, letter];
        assert_eq!(with_apostrophe("vours", &edges), "vour’s");
        // Another letter, and a word that needs none
        assert_eq!(with_apostrophe("voure", &edges), "voure");
        let strip = strip(&edges);
        let mut word = chunk("vours", 0.0, strip.width as f32);
        word.pieces = strip.pieces.iter().map(|p| p.id).collect();
        word.add_apostrophe(&strip, 50.0, 21.0, |t| t == "vours");
        assert_eq!(word.text, "vours");
    }

    #[test]
    fn apostrophes_can_look_like_a_letter() {
        let (tall, mark) = ((30, 0), (30, 18));
        assert_eq!(with_apostrophe("lid", &[tall, mark, tall]), "I’d");
        assert_eq!(with_apostrophe("lad", &[tall, mark, tall]), "lad");
        assert_eq!(with_apostrophe("lid", &[tall, tall, tall]), "lid");
    }

    #[test]
    fn apostrophe_is_a_small_high_piece_beside_the_letters() {
        let read = with_apostrophe;
        let (letter, tall, mark) = ((21, 0), (30, 0), (30, 18));
        assert_eq!(read("an", &[letter, letter, mark]), "an’");
        assert_eq!(read("Tis", &[mark, tall, tall, letter]), "’Tis");
        assert_eq!(read("its", &[tall, tall, mark, letter]), "it’s");
        // That makes no word.
        assert_eq!(read("ins", &[tall, letter, mark, letter]), "ins");
        // Quotation marks, and an apostrophe that was read
        assert_eq!(read("Tis", &[mark, mark, tall, tall, letter]), "Tis");
        assert_eq!(read("’Tis", &[mark, tall, tall, letter]), "’Tis");
        // A speck beside a whole word
        assert_eq!(read("the", &[mark, tall, tall, letter]), "the");
        // A small one, and the dot of a letter
        assert_eq!(read("an", &[letter, letter, (30, 23)]), "an’");
        assert_eq!(read("an", &[letter, letter, (30, 25)]), "an");
        // A letter, a comma and a hyphen
        assert_eq!(read("an", &[letter, letter]), "an");
        assert_eq!(read("an", &[letter, letter, (4, -6)]), "an");
        assert_eq!(read("an", &[letter, letter, (12, 8)]), "an");
    }

    /// A piece at these columns and heights above a baseline at 100
    fn piece(id: u32, columns: Range<usize>, above: Range<i32>) -> Piece {
        Piece {
            x0: columns.start,
            x1: columns.end,
            y0: (100 - above.end) as usize,
            y1: (100 - above.start) as usize,
            id,
        }
    }

    #[test]
    fn hyphens_can_be_short() {
        let hyphen = |columns: Range<usize>, above: Range<i32>| is_stubby(&piece(1, columns, above), 100.0, 20.0);
        assert!(hyphen(50..58, 6..13) && hyphen(50..60, 5..14));
        // The dots of held notes, those of an i, specks and strokes
        assert!(!hyphen(50..58, -1..7) && !hyphen(50..57, 24..31));
        assert!(!hyphen(50..53, 8..11) && !hyphen(50..54, 4..15));
    }

    #[test]
    fn hyphens_are_found_beside_specks() {
        let word = [(30..45, 30..50), (50..65, 30..50)];
        let read = |others: &[(Range<usize>, Range<usize>)]| {
            let strip = drawn(&[&word, others, &[(110..125, 30..50)]].concat());
            let found = chunks(&strip, (50.0, None), 20.0, 0.34, &[], 20.0);
            found.iter().map(|c| (c.pieces.len(), c.hyphen)).collect::<Vec<_>>()
        };
        let (blot, speck) = ((80..92, 37..45), (95..97, 32..34));
        assert_eq!(read(&[]), [(2, false), (1, false)]);
        assert_eq!(read(std::slice::from_ref(&blot)), [(2, true), (1, false)]);
        assert_eq!(read(&[blot, speck]), [(2, true), (1, false)]);
    }

    #[test]
    fn numbered_verses_side_by_side_are_not_sung() {
        let events: Vec<Sung> = (0..16)
            .map(|i| Sung {
                x: 40.0 * i as f32,
                head: i,
                held: false,
            })
            .collect();
        // `near`: words at a note, out of 12
        let is_sung = |near: usize, numbers: &[usize]| {
            let mut chunks: Vec<Chunk> = (0..12)
                .map(|_| Chunk {
                    score: 0.9,
                    sure: 0.9,
                    ..chunk("word", 0.0, 10.0)
                })
                .collect();
            for &i in numbers {
                chunks[i].number = Some(VerseNumber {
                    text: "3.".to_string(),
                    x: 0.0,
                    y: 0.0,
                    half_width: 5.0,
                });
            }
            let row = Row {
                strip: 0,
                baseline: 0.0,
                own: None,
                chunks,
            };
            let places: Vec<Option<usize>> = (0..12).map(|i| (i < near).then_some(i)).collect();
            row.is_sung(&places, &events, 0.8)
        };
        assert!(is_sung(9, &[]) && !is_sung(9, &[0, 6]));
        assert!(is_sung(12, &[0, 6]));
    }

    #[test]
    fn specks_do_not_count_as_words() {
        let row = |speck: f32| Row {
            strip: 0,
            baseline: 0.0,
            own: None,
            chunks: [("t", speck, 0.3), ("Its", 0.7, 0.9), ("a", 0.8, 1.0)]
                .map(|(text, score, sure)| Chunk {
                    score,
                    sure,
                    ..chunk(text, 0.0, 10.0)
                })
                .into(),
        };
        let sung = |x: f32| Sung {
            x,
            head: 0,
            held: false,
        };
        let events = [0.0, 20.0, 40.0].map(sung);
        let is_sung = |speck: f32| row(speck).is_sung(&[None, Some(1), Some(2)], &events, 0.8);
        // Two of three single letters would be fingerings.
        assert!(is_sung(0.05) && !is_sung(0.7));
    }

    #[test]
    fn periods_belong_to_held_words() {
        // The word is held until the note above its period.
        let sung = |x: f32| Sung {
            x,
            head: 0,
            held: false,
        };
        let events = [15.0, 45.0].map(sung);
        let end = |blocks: &[(Range<usize>, Range<usize>)]| {
            let strip = drawn(&[&[(10..23, 30..50), (24..37, 30..50)], blocks].concat());
            chunks(&strip, (50.0, None), 20.0, 0.34, &events, 20.0)[0].x1
        };
        assert_eq!(end(&[(42..47, 45..50)]), 47.0);
        // The line behind it, and the next word
        assert_eq!(end(&[(42..53, 45..50)]), 37.0);
        assert_eq!(end(&[(42..55, 30..50)]), 37.0);
        // Several specks
        assert_eq!(end(&[(42..46, 45..50), (48..52, 45..50)]), 37.0);
    }

    #[test]
    fn commas_end_words() {
        let end = |last: Piece, next: Piece| {
            let word = [piece(1, 0..10, 0..20), piece(2, 11..22, 0..20), last];
            ends_with_comma(&word, &next, 100.0, 20.0)
        };
        let letter = || piece(4, 31..42, 0..20);
        assert!(end(piece(3, 23..29, -7..4), letter()));
        // A letter, a period, and the tail of a letter
        assert!(!end(piece(3, 23..29, 0..20), letter()));
        assert!(!end(piece(3, 23..29, 0..5), letter()));
        assert!(!end(piece(3, 14..20, -7..4), letter()));
    }

    #[test]
    fn apostrophes_stand_for_letters_in_front_of_endings() {
        let known = |t: &str| ["O", "wir", "geh", "of"].contains(&t);
        let place = |text: &str, share: f32| (1..text.len()).find(|&i| is_shortened(text, i, share, known));
        assert_eq!(place("Oer", 0.42), Some(1));
        assert_eq!(place("wirs,", 0.8), Some(3));
        assert_eq!(place("gehn", 0.7), Some(3));
        // Something else, and at another place
        assert_eq!(place("often", 0.4), None);
        assert_eq!(place("wirs", 0.3), None);
    }

    #[test]
    fn all_hyphens_up_to_the_next_syllable_are_known() {
        let views = crate::drawing::Drawing::staff().views();
        let word = |text: &str, x0: f32, hyphen: bool| Word {
            dy: 0.0,
            number: None,
            x0,
            x1: x0 + 20.0,
            text: text.to_string(),
            score: 1.0,
            hyphen,
        };
        let on_page = |(u, v): (f32, f32)| <[f32; 2]>::from(views[0].geometry.to_page(u, v));
        let found = |hyphen: bool| {
            let line = TextLine {
                staff: 0,
                verse: 0,
                y: 200.0,
                words: vec![word("mor", 100.0, hyphen), word("ning", 300.0, hyphen)],
            };
            let text = Text {
                x_height: 12.0,
                lines: vec![line],
                // One within a letter, one at the end of it, two between them, one of another verse and one behind the last
                // syllable of the line
                hyphens: [
                    (113.0, 200.0),
                    (117.0, 200.0),
                    (160.0, 200.0),
                    (230.0, 201.0),
                    (230.0, 230.0),
                    (400.0, 200.0),
                ]
                .map(on_page)
                .to_vec(),
            };
            text.syllables(&views)
                .iter()
                .map(|s| s.hyphens.len())
                .collect::<Vec<_>>()
        };
        assert_eq!(found(true), [3, 1]);
        assert_eq!(found(false), [0, 0]);
    }

    #[test]
    fn sign_of_a_coda_is_no_letter() {
        // A ring with a cross that is longer, beside a letter with four holes that is not so high
        let sign = [(10..40, 14..17), (10..40, 33..36), (12..15, 14..36), (35..38, 14..36)];
        let cross = [(5..45, 24..26), (24..26, 5..45)];
        let letter = [
            (60..90, 20..23),
            (60..90, 37..40),
            (60..90, 29..31),
            (60..63, 20..40),
            (74..76, 20..40),
            (87..90, 20..40),
        ];
        let count = |parts: &[&[(Range<usize>, Range<usize>)]]| drawn(&parts.concat()).pieces.len();
        assert_eq!(count(&[&sign, &cross, &letter]), 1);
        assert_eq!(count(&[&sign, &letter]), 2);
    }

    #[test]
    fn places_of_hyphens_are_measured() {
        // The baseline is at 50, and small letters are 20 high. The second hyphen touches its letter.
        let strip = drawn(&[
            (30..45, 30..50),
            (55..65, 40..43),
            (100..115, 30..50),
            (115..126, 39..43),
            (140..155, 30..50),
        ]);
        assert_eq!(strip.hyphens(50.0, 20.0), [(60.0, 41.5), (120.5, 41.0)]);
        // A pale one and a thick one, but no period, which is lower
        let strip = drawn(&[
            (30..45, 30..50),
            (55..59, 38..42),
            (75..90, 30..50),
            (95..102, 45..50),
            (115..130, 30..50),
            (140..155, 35..45),
        ]);
        assert_eq!(strip.hyphens(50.0, 20.0), [(57.0, 40.0), (147.5, 40.0)]);
        // The parts of a bent line have baselines of their own.
        let word = |dy: f32| Chunk {
            dy,
            ..chunk("word", 0.0, 40.0)
        };
        let row = Row {
            strip: 0,
            baseline: 50.0,
            own: None,
            chunks: vec![word(0.0), word(0.0), word(-9.0)],
        };
        assert_eq!(row.place().levels, [41.0, 50.0]);
    }

    #[test]
    fn a_single_capital_with_a_hyphen_is_a_syllable() {
        let with = |text: &str, hyphen: bool, score: f32, next: &str| {
            let word = |text: &str, x0: f32, hyphen: bool, score: f32| Word {
                dy: 0.0,
                number: None,
                x0,
                x1: x0 + 20.0,
                text: text.to_string(),
                score,
                hyphen,
            };
            let words = vec![word(text, 0.0, hyphen, score), word(next, 60.0, false, 0.9)];
            joined(words, 10.0).len()
        };
        let left = |text: &str, hyphen: bool, score: f32| with(text, hyphen, score, "mas");
        assert_eq!(left("X", true, 0.9), 2);
        // Hummed
        assert_eq!((left("Hm", false, 0.9), left("Hn", false, 0.9)), (2, 1));
        // A stray sign, a torn letter and one that is hardly read
        assert_eq!(left("X", false, 0.9), 1);
        assert_eq!(left("x", true, 0.9), 1);
        assert_eq!(left("X", true, 0.4), 1);
        // An abbreviation
        assert_eq!((with("S.", false, 0.9, "A."), with("S.", false, 0.9, "mas")), (2, 1));
    }

    #[test]
    fn braces_are_no_words() {
        let margin = |text: &str, x0: f32, sure: f32| {
            let c = Chunk {
                sure,
                ..chunk(text, x0, x0 + 10.0)
            };
            c.is_margin(100.0, 10.0)
        };
        assert!(margin("U", 98.0, 0.2) && margin("U", 60.0, 0.2));
        // A word can begin below the clef.
        assert!(!margin("A", 98.0, 0.3) && !margin("A", 98.0, 0.9));
        assert!(!margin("ret", 98.0, 0.2) && !margin("U", 130.0, 0.2));
    }

    #[test]
    fn numbers_of_verses_are_no_words() {
        let count = |texts: &[&str], places: &[Option<usize>]| {
            let all: Vec<Chunk> = texts.iter().map(|t| chunk(t, 0.0, 10.0)).collect();
            labels(&all.iter().collect::<Vec<_>>(), places)
        };
        assert_eq!(count(&["i.", "Deck", "the"], &[None, Some(0), Some(1)]), 1);
        // "1.-3."
        assert_eq!(count(&["L", "I.", "Whis"], &[None, None, Some(0)]), 2);
        // Words without a note
        assert_eq!(count(&["L", "the", "day"], &[None, None, Some(0)]), 1);
        assert_eq!(count(&["O", "come"], &[Some(0), Some(1)]), 0);
    }

    #[test]
    fn a_piano_below_a_choir_accompanies() {
        let view = |i: usize| Strip {
            staff: i,
            ..strip(&[(20, 0)])
        };
        let strips: Vec<Strip> = (0..4).map(view).collect();
        // Words below each of four staves
        let played = |words: [usize; 4], parts: Vec<Range<usize>>| {
            let row = |(i, &n): (usize, &usize)| Row {
                strip: i,
                baseline: 0.0,
                own: None,
                chunks: vec![chunk("la", 0.0, 10.0); n],
            };
            let rows: Vec<Row> = words.iter().enumerate().map(row).collect();
            let found = accompaniment(&rows, &strips, &[System { staves: 0..4, parts }]);
            found.into_iter().collect::<Vec<_>>()
        };
        let piano = || vec![0..1, 1..2, 2..4];
        assert_eq!(played([5, 5, 2, 0], piano()), [(2, true)]);
        // Without a brace, only if nothing stands below the lowest staff
        let alone = || vec![0..1, 1..2, 2..3, 3..4];
        assert_eq!(played([5, 5, 2, 0], alone()), [(2, false)]);
        assert_eq!(played([5, 5, 2, 5], alone()), []);
        // Nobody else sings.
        assert_eq!(played([2, 0, 5, 0], piano()), []);
    }

    #[test]
    fn the_second_line_can_be_for_the_voices_below() {
        // Four notes in both staves, but the upper voices rest during the third one.
        let words = |places: &[f32]| places.iter().map(|&x| (x, x + 30.0)).collect::<Vec<_>>();
        let upper = (
            words(&[0.0, 50.0, 150.0]),
            vec![Some(0), Some(1), Some(2)],
            vec![Some(0); 3],
        );
        let above = vec![Some(0), Some(1), None, Some(2)];
        let lower =
            |places: &[f32], above: &[Option<usize>]| (words(places), above.to_vec(), vec![Some(0); places.len()]);
        assert!(is_for_next(&upper, &lower(&[0.0, 50.0, 100.0, 150.0], &above)));
        // A second verse, and a note that was not found above the words of both
        assert!(!is_for_next(
            &upper,
            &lower(&[0.0, 50.0, 150.0], &[Some(0), Some(1), Some(2)])
        ));
        assert!(!is_for_next(
            &upper,
            &lower(&[0.0, 50.0, 150.0], &[Some(0), Some(1), None])
        ));
        // Notes are missing below, too.
        let mut torn = lower(&[0.0, 50.0, 100.0, 150.0], &above);
        torn.2[1] = None;
        assert!(!is_for_next(&upper, &torn));
    }

    #[test]
    fn fingerings_are_no_line_for_the_voices_below() {
        let words = |places: &[f32]| places.iter().map(|&x| (x, x + 30.0)).collect::<Vec<_>>();
        let notes = |places: &[f32]| places.iter().map(|_| Some(0)).collect::<Vec<_>>();
        let (few, all) = ([0.0, 50.0, 150.0], [0.0, 50.0, 100.0, 150.0]);
        let upper = (words(&few), notes(&few), notes(&few));
        let lower = (words(&all), vec![Some(0), Some(1), None, Some(2)], notes(&all));
        let events = all.map(|x| Sung {
            x,
            head: 0,
            held: false,
        });
        let is_lower = |texts: [&str; 4]| {
            let word = |text: &str| Chunk {
                score: 0.8,
                sure: 0.9,
                ..chunk(text, 0.0, 10.0)
            };
            let row = Row {
                strip: 0,
                baseline: 0.0,
                own: None,
                chunks: texts.map(word).into(),
            };
            row.is_line_for_next((&upper, &lower), &events, 0.8)
        };
        assert!(is_lower(["all", "the", "way", "Oh"]));
        assert!(!is_lower(["a", "t", "a", "t"]));
    }

    #[test]
    fn directions_are_no_lyrics() {
        let is_direction = |texts: &[&str], hyphen: bool| {
            let place = |(i, t): (usize, &&str)| Chunk {
                hyphen,
                part: hyphen,
                ..chunk(t, 50.0 * i as f32, 50.0 * i as f32 + 40.0)
            };
            let row = Row {
                strip: 0,
                baseline: 0.0,
                own: None,
                chunks: texts.iter().enumerate().map(place).collect(),
            };
            row.is_direction(10.0)
        };
        assert!(is_direction(&["sempre", "cresc."], false));
        assert!(is_direction(&["poco", "a", "poco", "rit."], false));
        assert!(is_direction(&["cresc."], true));
        // Italics that were misread, and a page
        assert!(is_direction(&["olim."], false));
        assert!(is_direction(&["alim."], false));
        assert!(is_direction(&["allargando"], false));
        assert!(is_direction(&["allacrgaundo"], false));
        assert!(is_direction(&["rö."], false));
        assert!(is_direction(&["cut", "to", "(p.", "12)"], false));
        assert!(is_direction(&["cut", "to", "(p.", "Z7):"], false));
        assert!(is_direction(&["Sw.", "roll."], false));
        assert!(is_direction(&["mit.", "o", "temoo."], false));
        assert!(is_direction(&["Slow", "ly", "(dictated)"], false));
        assert!(!is_direction(&["Slow", "ly", "falls"], true));
        assert!(is_direction(&["Allegro"], false));
        assert!(!is_direction(&["all", "aglow"], false));
        assert!(!is_direction(&["they", "roll."], false));
        assert!(!is_direction(&["la", "la", "la"], false));
        // "in tem-po-re"
        assert!(!is_direction(&["in", "tempo", "re"], true));
    }

    #[test]
    fn part_of_a_direction_is_one() {
        let row = |words: &[(&str, f32)]| Row {
            strip: 0,
            baseline: 0.0,
            own: None,
            chunks: words.iter().map(|(t, x)| chunk(t, *x, x + 40.0)).collect(),
        };
        let whole = row(&[("rit.", 0.0), ("a", 200.0), ("tempo.", 250.0)]);
        assert!(row(&[("a.", 198.0), ("tem", 252.0)]).is_part_of(&whole, 10.0));
        assert!(!row(&[("a", 198.0), ("tree", 252.0)]).is_part_of(&whole, 10.0));
        assert!(!row(&[("a", 298.0), ("tem", 352.0)]).is_part_of(&whole, 10.0));
        assert!(!row(&[("a", 198.0)]).is_part_of(&whole, 10.0));
    }

    #[test]
    fn directions_can_be_divided_at_notes() {
        let is_direction = |texts: &[&str], gap: f32| {
            let place = |(i, t): (usize, &&str)| {
                let x = (40.0 + gap) * i as f32;
                chunk(t, x, x + 40.0)
            };
            let row = Row {
                strip: 0,
                baseline: 0.0,
                own: None,
                chunks: texts.iter().enumerate().map(place).collect(),
            };
            row.is_direction(10.0)
        };
        assert!(is_direction(&["cre", "se", "I"], 5.0));
        assert!(!is_direction(&["cre", "se", "I"], 12.0));
        assert!(!is_direction(&["sleep", "ing", "I"], 5.0));
    }

    #[test]
    fn torn_words_are_joined_if_the_page_has_them_whole() {
        let clear = |c: Chunk| Chunk { sure: 0.9, ..c };
        let row = |words: &[(&str, f32, f32)]| Row {
            strip: 0,
            baseline: 0.0,
            own: None,
            chunks: words.iter().map(|&(t, x0, x1)| clear(chunk(t, x0, x1))).collect(),
        };
        let torn = |x0: f32| {
            let chunks = [("ye", 100.0, 120.0), ("a", x0, x0 + 10.0), ("my", 200.0, 220.0)];
            let mut rows = vec![row(&[("Yea,", 0.0, 40.0)]), row(&chunks)];
            join_torn(&mut rows, 20.0);
            rows[1].chunks.iter().map(|c| c.text.clone()).collect::<Vec<_>>()
        };
        assert_eq!(torn(125.0), ["yea", "my"]);
        assert_eq!(torn(135.0), ["ye", "a", "my"]);
        let mut three = vec![
            row(&[("Yeah,", 0.0, 40.0), ("ah", 50.0, 60.0)]),
            row(&[("Ye", 100.0, 120.0), ("a", 125.0, 135.0), ("h,", 140.0, 150.0)]),
        ];
        join_torn(&mut three, 20.0);
        assert_eq!((three[1].chunks.len(), three[1].chunks[0].text.as_str()), (1, "Yeah,"));
        let mut other = vec![row(&[("ye", 100.0, 120.0), ("a", 125.0, 135.0)])];
        join_torn(&mut other, 20.0);
        assert_eq!(other[0].chunks.len(), 2);
    }

    #[test]
    fn words_alone_have_to_be_clear() {
        let is_clear = |text: &str, sure: f32, held: bool| {
            Chunk {
                sure,
                ..chunk(text, 0.0, 30.0)
            }
            .is_clear(held)
        };
        assert!(is_clear("sing", 0.93, false) && is_clear("Ooh", 0.93, false));
        assert!(!is_clear("To", 0.77, true) && !is_clear("sgni", 0.99, true));
        assert!(is_clear("Oo", 0.5, true) && !is_clear("Oo", 0.5, false));
        let held = |less: f32| {
            let mut c = chunk("On", 0.0, 30.0);
            c.others = [("On", 0.0), ("Or", 0.5), ("Oo", less)]
                .map(|o| (o.0.to_string(), o.1))
                .to_vec();
            c.prefer_vocalise();
            c.text
        };
        assert_eq!((held(-0.3).as_str(), held(2.5).as_str()), ("Oo", "On"));
    }

    #[test]
    fn words_above_all_staves_are_sung_elsewhere() {
        let row = |strip: usize, text: &str| Row {
            strip,
            baseline: 0.0,
            own: None,
            chunks: text.split(' ').map(|w| chunk(w, 0.0, 10.0)).collect(),
        };
        let rows = ["the birds sing with me,", "Sing with you"].map(|t| row(0, t));
        assert!(is_repeated(&row(1, "Sing with me"), &rows));
        assert!(!is_repeated(&row(1, "Sing with us"), &rows));
        assert!(!is_repeated(&row(0, "Sing with me"), &rows));
    }

    #[test]
    fn rows_without_a_known_word_are_no_lyrics() {
        let left_below = |texts: &[&str], sure: &dyn Fn(&str) -> f32, played: bool| {
            let word = |w: &str| Chunk {
                sure: sure(w),
                ..chunk(w, 0.0, 10.0)
            };
            let row = |t: &&str| Row {
                strip: 0,
                baseline: 0.0,
                own: None,
                chunks: t.split(' ').map(word).collect(),
            };
            let mut rows: Vec<Row> = texts.iter().map(row).collect();
            drop_unknown(&mut rows, |_| played);
            rows.len()
        };
        let left_if = |texts: &[&str], sure: f32| left_below(texts, &|_| sure, false);
        let left = |texts: &[&str]| left_if(texts, 0.5);
        let lyrics = "When the night is dark, and all the world";
        assert_eq!(left(&[lyrics, "Onuxus. Sopxano. sotro"]), 1);
        assert_eq!(left_if(&[lyrics, "Fum fum fum"], 0.95), 2);
        // The same word several times, with a mark
        assert_eq!(left_if(&[lyrics, "Fum, fum, fum"], 0.7), 2);
        assert_eq!(left_if(&[lyrics, "Fum fum fum"], 0.7), 1);
        assert_eq!(left_if(&[lyrics, "Fum, fum, fum"], 0.5), 1);
        assert_eq!(left(&[lyrics, "Onuxus. the sotro"]), 2);
        // Below a choir, between the staves of a piano
        assert_eq!(left_below(&[lyrics, "Onuxus. the sotro"], &|_| 0.5, true), 1);
        assert_eq!(left(&[lyrics, "Onuxus. the sotro vxoe."]), 1);
        // Some words are clear, and others known.
        let clear = |w: &str| if w == "fum" { 0.95 } else { 0.5 };
        assert_eq!(
            left_below(&[lyrics, "fum fum fum the night sotro vxoe"], &clear, false),
            2
        );
        assert_eq!(left(&[lyrics, "fum fum fum the night sotro vxoe"]), 1);
        // One word can be a rare one, and the lists do not have all languages.
        assert_eq!(left(&[lyrics, "Onuxus."]), 2);
        assert_eq!(left(&["Qxa zwu vrk", "Onuxus. Sopxano. sotro"]), 2);
        // It stands among known words elsewhere.
        let sotro = format!("{lyrics} sotro");
        assert_eq!(left(&[&sotro, "Sotro, sotro, vxoe."]), 2);
        assert_eq!(left(&[&sotro, "Onuxus. sotro vxoe."]), 1);
    }

    #[test]
    fn hyphen_can_touch_the_last_letter() {
        // A letter of 20 by 20 pixels, and a bar of this length and height with its middle so far above the baseline
        let start = |length: usize, height: usize, middle: usize| {
            let (width, rows, baseline) = (20 + length, 60, 50);
            let inside = |i: usize| {
                let (x, y) = (i % width, i / width);
                let top = baseline - middle - height / 2;
                x < 20 && (30..50).contains(&y) || x >= 20 && (top..top + height).contains(&y)
            };
            let piece = Piece {
                x0: 0,
                x1: width,
                y0: 30,
                y1: 50,
                id: 1,
            };
            let strip = Strip {
                staff: 0,
                top: 0.0,
                width,
                height: rows,
                ink: (0..width * rows).map(|i| f32::from(inside(i))).collect(),
                owner: (0..width * rows).map(|i| u32::from(inside(i))).collect(),
                pieces: Vec::new(),
                covered: Vec::new(),
                crossed: Vec::new(),
                touching: Vec::new(),
                cut: Vec::new(),
            };
            strip.attached_hyphen(&piece, baseline as f32, 20.0)
        };
        assert_eq!(start(10, 4, 10), Some((20, true)));
        // The end of a letter, and something thick
        assert_eq!(start(4, 4, 10), None);
        assert_eq!(start(10, 12, 10), None);
        // A line below the word shows how long it is held, but the foot of a letter does not.
        assert_eq!(start(24, 4, 2), Some((20, false)));
        assert_eq!(start(10, 4, 2), None);
        assert_eq!(start(24, 8, 4), None);
    }

    #[test]
    fn covered_letters_come_back_beside_others() {
        // Small letters with their left edges, and one that a stem covers: left edge, top and bottom above the baseline
        let found = |letters: &[usize], (x0, top, bottom): (usize, usize, i32)| {
            let piece = |x0: usize, top: usize, bottom: i32, id: usize| Piece {
                x0,
                x1: x0 + 10,
                y0: 50 - top,
                y1: (50 - bottom) as usize,
                id: id as u32,
            };
            let mut strip = strip(&[]);
            (strip.width, strip.height) = (400, 60);
            strip.ink = vec![0.0; 400 * 60];
            strip.owner = vec![0; 400 * 60];
            strip.pieces = letters
                .iter()
                .enumerate()
                .map(|(i, &x)| piece(x, 20, 0, i + 1))
                .collect();
            let covered = piece(x0, top, bottom, 0);
            strip.covered = vec![(covered, vec![(50 - top) * 400 + x0])];
            strip.uncover(&[50.0], 20.0);
            assert_eq!(
                strip.owner.contains(&(letters.len() as u32 + 1)),
                strip.pieces.len() > letters.len()
            );
            strip.pieces.len() > letters.len()
        };
        let line: Vec<usize> = (1..10).map(|i| 30 * i).collect();
        // The first letter of a word
        assert!(found(&line, (17, 28, 0)));
        // Far from the others, not on the baseline, and from the upper edge like a real stem
        assert!(!found(&line, (290, 28, 0)));
        assert!(!found(&line, (17, 34, 6)));
        assert!(!found(&line, (17, 50, 0)));
        // With a tail, like a `g`
        assert!(found(&line, (17, 20, -8)));
    }

    #[test]
    fn a_stem_can_go_on_in_a_letter() {
        // Letters that are 20 high, and one syllable below a stem that seems to end in it
        let found = |letters: usize, width: usize, symbol: [f32; 4]| {
            let line = (0..letters).map(|i| (20 + 30 * i..32 + 30 * i, 30..50));
            let blocks: Vec<_> = line.chain([(300..300 + width, 22..50)]).collect();
            let mut strip = strip(&[]);
            (strip.width, strip.height) = (400, 60);
            strip.ink = drawn(&blocks).ink;
            strip.owner = vec![0; 400 * 60];
            strip.find_pieces(20.0, &[symbol], 3.0);
            strip.uncover(&[50.0], 20.0);
            strip.pieces.len() > letters
        };
        let stem = [298.0, -40.0, 312.0, 52.0];
        assert!(found(8, 32, stem));
        // A stem with its flag, another symbol, and a playing mark
        assert!(!found(8, 20, stem));
        assert!(!found(8, 32, [298.0, 20.0, 330.0, 52.0]));
        assert!(!found(2, 32, stem));
    }

    #[test]
    fn covered_words_come_back() {
        let piece = |x0: usize, width: usize, top: usize, bottom: usize| Piece {
            x0,
            x1: x0 + width,
            y0: 50 - top,
            y1: 50 - bottom,
            id: 0,
        };
        let (large, small, dot) = (piece(20, 18, 28, 0), piece(41, 14, 20, 0), piece(59, 4, 28, 24));
        let found = |last: Piece| {
            let mut strip = strip(&[]);
            (strip.width, strip.height) = (400, 60);
            strip.ink = vec![0.0; 400 * 60];
            strip.owner = vec![0; 400 * 60];
            strip.covered = [dot, last, large, small].map(|p| (p, vec![p.y0 * 400 + p.x0])).to_vec();
            strip.uncover(&[50.0], 20.0);
            strip.pieces.len()
        };
        assert_eq!(found(piece(58, 6, 20, 0)), 4);
        // Two of them, or not on the same line
        assert_eq!(found(piece(70, 6, 20, 0)), 0);
        assert_eq!(found(piece(58, 6, 24, 4)), 0);
    }

    /// Strip of 400 by 60 pixels with ink in these columns and rows
    fn drawn(blocks: &[(Range<usize>, Range<usize>)]) -> Strip {
        let inside = |i: usize| {
            let (x, y) = (i % 400, i / 400);
            blocks.iter().any(|b| b.0.contains(&x) && b.1.contains(&y))
        };
        let mut strip = strip(&[]);
        (strip.width, strip.height) = (400, 60);
        strip.ink = (0..400 * 60).map(|i| f32::from(inside(i))).collect();
        strip.owner = vec![0; 400 * 60];
        strip.find_pieces(20.0, &[], 3.0);
        strip
    }

    #[test]
    fn covered_letters_come_back_one_after_another() {
        let mut strip = drawn(&[(30..40, 30..50)]);
        let letter = |x0: usize| Piece {
            x0,
            x1: x0 + 10,
            ..strip.pieces[0]
        };
        // Only the second one stands beside the letter that was found at first.
        strip.covered = [4, 17].map(|x0| (letter(x0), vec![40 * 400 + x0])).to_vec();
        strip.uncover(&[50.0], 20.0);
        let mut found: Vec<usize> = strip.pieces.iter().map(|p| p.x0).collect();
        found.sort();
        assert_eq!(found, [4, 17, 30]);
    }

    #[test]
    fn letters_can_touch_a_line() {
        // A letter with a tail stands beside another one and touches a line below it.
        let (letter, tail, line) = ((200..212, 30..58), (216..228, 30..50), (5..360, 55..58));
        let mut touching = drawn(&[letter.clone(), tail.clone(), line.clone()]);
        assert_eq!(touching.pieces.len(), 1);
        touching.uncover(&[50.0], 20.0);
        let found = touching.pieces[1];
        assert_eq!((found.x0, found.x1, found.y0, found.y1), (200, 212, 30, 55));
        // The line alone, and with a stem
        assert!(drawn(std::slice::from_ref(&line)).touching.is_empty());
        let mut stem = drawn(&[(200..203, 0..58), tail, line]);
        stem.uncover(&[50.0], 20.0);
        assert_eq!(stem.pieces.len(), 1);
    }

    #[test]
    fn a_line_can_touch_the_words_on_both_sides() {
        let ends = |s: Strip| s.pieces.iter().map(|p| (p.x0, p.x1)).collect::<Vec<_>>();
        let words = |gap: usize, line: Range<usize>| {
            let (left, right) = ((200..220, 30..50), (220 + gap..240 + gap, 30..50));
            ends(drawn(&[left, right, (210..230 + gap, line)]))
        };
        assert_eq!(words(14, 47..50), [(200, 220), (234, 254)]);
        // Serifs, the arch of an m, and something thick
        assert_eq!(words(6, 47..50), [(200, 246)]);
        assert_eq!(words(10, 47..50), [(200, 250)]);
        assert_eq!(words(14, 30..33), [(200, 254)]);
        assert_eq!(words(14, 40..50), [(200, 254)]);
        // An L that touches the next letter
        assert_eq!(
            ends(drawn(&[(200..206, 20..50), (206..222, 47..50), (222..240, 30..50)])),
            [(200, 240)]
        );
        // Only the next word
        assert_eq!(ends(drawn(&[(180..200, 47..50), (200..220, 30..50)])), [(200, 220)]);
        assert_eq!(ends(drawn(&[(190..200, 47..50), (200..220, 30..50)])), [(190, 220)]);
        // Behind a word, but not touching it
        let word = drawn(&[(200..220, 30..50), (225..240, 47..50)]);
        let found = chunks(&word, (50.0, None), 20.0, 0.34, &[], 20.0);
        let ends = |all: &[Chunk]| all.iter().map(|c| (c.x0, c.x1)).collect::<Vec<_>>();
        assert_eq!(ends(&found), [(200.0, 220.0)]);
        // A blurred one is thicker, and too wide for a period.
        let word = drawn(&[(200..220, 30..50), (225..240, 45..51)]);
        let found = chunks(&word, (50.0, None), 20.0, 0.34, &[], 20.0);
        assert!(found.len() == 1 && found[0].x1 == 220.0 && found[0].mark.is_none());
        // The wide foot of an L
        let l = drawn(&[(200..204, 20..50), (204..220, 47..50)]);
        assert_eq!(ends(&chunks(&l, (50.0, None), 20.0, 0.34, &[], 20.0)), [(200.0, 220.0)]);
    }

    #[test]
    fn apostrophes_stand_high_and_alone() {
        // The baseline is at 50, and small letters are 20 high.
        let shortened = |mark: (Range<usize>, Range<usize>)| {
            let word = drawn(&[(10..15, 20..50), (24..39, 30..50), mark]);
            let found = chunks(&word, (50.0, None), 20.0, 0.34, &[], 20.0);
            found[0].shortened
        };
        assert!(shortened((18..21, 21..30)));
        // The dot of an i, and a comma
        assert!(!shortened((29..34, 20..25)));
        assert!(!shortened((41..44, 46..55)));
    }

    #[test]
    fn marks_can_stand_apart_from_their_word() {
        // The baseline is at 50, and small letters are 20 high.
        let word = [(10..25, 30..50), (30..45, 30..50)];
        let mark = |blocks: &[(Range<usize>, Range<usize>)]| {
            let strip = drawn(&[&word, blocks].concat());
            let found = chunks(&strip, (50.0, None), 20.0, 0.34, &[], 20.0);
            assert_eq!(found[0].x0, 10.0);
            let mut first = found[0].clone();
            first.text = "word".to_string();
            first.add_mark();
            (first.text, found.len())
        };
        let read = |blocks: &[(Range<usize>, Range<usize>)]| mark(blocks).0;
        let (dot, stroke) = ((55..60, 45..50), (55..60, 20..42));
        assert_eq!(mark(&[stroke.clone(), dot.clone()]), ("word!".to_string(), 1));
        assert_eq!(read(&[(55..60, 32..37), dot.clone()]), "word:");
        assert_eq!(read(&[(55..60, 32..37), (55..60, 45..55)]), "word;");
        // The hook of a question mark
        assert_eq!(
            read(&[
                (53..63, 20..23),
                (60..63, 20..32),
                (56..59, 30..42),
                (56..63, 29..32),
                dot.clone()
            ]),
            "word?"
        );
        // Its hook is broken.
        let broken = [(53..62, 20..23), (59..62, 23..26), (58..61, 27..34), (56..59, 33..42)];
        assert_eq!(read(&[&broken[..], std::slice::from_ref(&dot)].concat()), "word?");
        // A slanted stroke
        let slanted = [(58..62, 20..28), (56..60, 27..35), (54..58, 34..42)];
        assert_eq!(read(&[&slanted[..], std::slice::from_ref(&dot)].concat()), "word!");
        // Close to the word, but one part is straight above the other
        assert_eq!(read(&[(48..53, 32..37), (48..53, 45..50)]), "word:");
        // The end of the arm of a "y" above a period
        assert_eq!(read(&[(46..50, 30..50), (53..58, 30..38), (55..60, 45..50)]), "word");
        // A "y"
        assert_eq!(
            read(&[
                (64..67, 30..38),
                (71..74, 30..38),
                (66..72, 36..40),
                (68..70, 40..46),
                (64..70, 46..58)
            ]),
            "word"
        );
        // Its parts touch each other in one place.
        assert_eq!(read(&[stroke.clone(), (57..58, 42..45), dot]), "word!");
        assert_eq!(read(&[(55..61, 32..38), (57..58, 38..44), (55..61, 44..55)]), "word;");
        // An "i" and an "l"
        assert_eq!(mark(&[(55..59, 30..50), (55..59, 20..24)]), ("word".to_string(), 2));
        assert_eq!(mark(&[(55..59, 20..50)]), ("word".to_string(), 2));
        // Behind a space, and far away
        assert_eq!(read(&[(75..80, 20..42), (75..80, 45..50)]), "word!");
        assert_eq!(read(&[(95..100, 20..42), (95..100, 45..50)]), "word");
    }

    #[test]
    fn quotation_marks_and_brackets_stand_around_words() {
        // The baseline is at 50, and small letters are 20 high.
        let word = [(30..45, 30..50), (50..65, 30..50)];
        let read = |blocks: &[(Range<usize>, Range<usize>)]| {
            let strip = drawn(&[&word, blocks].concat());
            let mut found = chunks(&strip, (50.0, None), 20.0, 0.34, &[], 20.0);
            assert_eq!((found.len(), found[0].x0, found[0].x1), (1, 30.0, 65.0));
            found[0].text = "word".to_string();
            found[0].add_mark();
            let first: Vec<char> = found[0].around.0.map(|a| a.0).into_iter().collect();
            found[0].add_around(&first);
            found[0].text.clone()
        };
        let straight = |x: usize, y: usize| [(x..x + 4, y..y + 12), (x + 8..x + 12, y..y + 12)];
        // Both marks have their dots at the bottom.
        let dots = |x: usize, y: usize| [(x..x + 5, y + 7..y + 12), (x + 8..x + 13, y + 7..y + 12)];
        assert_eq!(read(&[]), "word");
        assert_eq!(read(&[straight(15, 22), straight(70, 22)].concat()), "\"word\"");
        assert_eq!(read(&straight(70, 22)), "word”");
        assert_eq!(
            read(&[straight(15, 22), dots(15, 22), straight(70, 22)].concat()),
            "“word”"
        );
        assert_eq!(read(&[straight(15, 44), straight(70, 22)].concat()), "„word“");
        // An exclamation mark behind them, and one in front of them
        let stroke = |x: usize| [(x..x + 5, 20..42), (x..x + 5, 45..50)];
        assert_eq!(
            read(&[&straight(15, 44)[..], &straight(70, 22), &stroke(88)].concat()),
            "„word“!"
        );
        assert_eq!(
            read(&[&straight(15, 44)[..], &stroke(70), &straight(80, 22)].concat()),
            "„word!“"
        );
        // In italics, the dot is at the left of its stroke, and both can touch each other. The quotation mark is a single piece.
        let slanted = |ends: [usize; 2], rows: Range<usize>| -> Vec<(Range<usize>, Range<usize>)> {
            let (height, all) = (rows.len(), rows.clone());
            let left = |y: usize| ends[0] + (ends[1] - ends[0]) * (all.end - 1 - y) / height;
            rows.map(|y| (left(y)..left(y) + 4, y..y + 1)).collect()
        };
        let quote = [
            slanted([69, 73], 21..32),
            slanted([74, 78], 21..32),
            vec![(70..76, 28..29)],
        ]
        .concat();
        for neck in [0, 1] {
            let mark = [
                slanted([83, 89], 21..46),
                vec![(80..84, 47..50), (83..84, 46..46 + neck)],
            ]
            .concat();
            assert_eq!(read(&[&straight(15, 44)[..], &quote, &mark].concat()), "„word“!");
        }
        // Farther away, so that they are a group of their own
        assert_eq!(
            read(&[&straight(15, 44)[..], &straight(73, 22), &stroke(90)].concat()),
            "„word“!"
        );
        // The one in front of it was read as a letter.
        let mut word = Chunk {
            around: (None, Some(('”', 74.0))),
            ..chunk("„word", 30.0, 65.0)
        };
        word.add_around(&word.opening().into_iter().collect::<Vec<_>>());
        assert_eq!(word.text, "„word“");
        let bracket = |x: [usize; 2]| {
            let [end, middle] = x.map(|x| x..x + 3);
            [(end.clone(), 20..28), (middle, 26..44), (end, 42..54)]
        };
        assert_eq!(read(&[bracket([24, 22]), bracket([70, 72])].concat()), "(word)");
        let higher = |blocks: [(Range<usize>, Range<usize>); 3]| blocks.map(|(x, y)| (x, y.start - 4..y.end - 4));
        assert_eq!(read(&higher(bracket([24, 22]))), "(word");
    }

    #[test]
    fn signs_belong_to_the_place_of_their_word() {
        let strip = drawn(&[(30..45, 30..50), (50..65, 30..50)]);
        let word = Chunk {
            around: (Some(('(', 22.0)), Some((')', 74.0))),
            ..chunk("word", 30.0, 65.0)
        };
        let row = Row {
            strip: 0,
            baseline: 50.0,
            own: None,
            chunks: vec![word],
        };
        let c = &with_signs(&strip, &row, 20.0).chunks[0];
        assert_eq!((c.text.as_str(), c.x0, c.x1), ("(word)", 22.0, 74.0));
    }

    #[test]
    fn brackets_of_a_line_can_stand_behind_a_mark() {
        let bracket = |end: usize, middle: usize| {
            let [end, middle] = [end, middle].map(|x| x..x + 3);
            [(end.clone(), 20..28), (middle, 26..44), (end, 42..54)]
        };
        let (word, mark) = (
            [(30..45, 30..50), (50..65, 30..50)],
            [(78..83, 20..42), (78..83, 45..50)],
        );
        let strip = drawn(&[&bracket(24, 22)[..], &word, &mark, &bracket(90, 92)].concat());
        let mut row = Row {
            strip: 0,
            baseline: 50.0,
            own: None,
            chunks: vec![Chunk {
                pieces: on_line(&strip, 50.0, 20.0, Some((28.0, 67.0)))
                    .iter()
                    .map(|p| p.id)
                    .collect(),
                mark: Some(('!', 83.0)),
                ..chunk("word", 30.0, 65.0)
            }],
        };
        // The print is that of the words without them.
        let width = |words: &[&Chunk]| Some(words[0].line.width);
        let before = row.chunks[0].line.width;
        let after = crate::reading::print_in_brackets(&strip, &mut row, 20.0, width);
        assert!(after != Some(before) && after == Some(row.chunks[0].line.width));
        assert_eq!(row.chunks[0].around, (Some(('(', 22.0)), Some((')', 95.0))));
    }

    #[test]
    fn dots_above_a_letter_are_no_quotation_marks() {
        let strip = drawn(&[(30..45, 30..50), (32..36, 20..27), (39..43, 20..27), (50..65, 30..50)]);
        let found = chunks(&strip, (50.0, None), 20.0, 0.34, &[], 20.0);
        assert_eq!(found[0].around, (None, None));
        assert_eq!(found[0].pieces.len(), 4);
    }

    /// A syllable with the other texts that it can be, and how much less ink they explain
    type Unsure<'a> = (&'a str, &'a [(&'a str, f32)]);

    /// A row with a syllable at every 100 columns, with the other texts that each one can be. A "?" makes it unsure.
    fn row_with_others(strip: usize, words: &[Unsure]) -> Row {
        let word = |(i, (text, others)): (usize, &Unsure)| {
            let x = 100.0 * i as f32;
            let mut c = chunk(text.trim_end_matches(['-', '?']), x, x + 40.0);
            (c.hyphen, c.sure) = (text.ends_with('-'), if text.ends_with('?') { 0.1 } else { 0.9 });
            let all = [(c.text.as_str(), 0.0)].into_iter().chain(others.iter().copied());
            c.others = all.map(|o| (o.0.to_string(), o.1)).collect();
            c
        };
        Row {
            strip,
            baseline: 50.0,
            own: None,
            chunks: words.iter().enumerate().map(word).collect(),
        }
    }

    #[test]
    fn staves_of_a_choir_agree_on_words() {
        /// The ink behind the second syllable of the first staff
        type Ink = Option<Range<usize>>;
        let agreed = |word: Unsure, other: &str, count: usize, ink: Ink| {
            let row = |i: usize, word| row_with_others(i, &[("the", &[]), word, ("blow", &[])]);
            let mut rows: Vec<Row> = (1..=count).map(|i| row(i, (other, &[]))).collect();
            rows.iter_mut().for_each(|r| r.chunks[1].x1 = 170.0);
            rows.push(row(0, word));
            let blocks: Vec<_> = ink.into_iter().map(|x| (x, 20..50)).collect();
            let strips: Vec<Strip> = (0..=count).map(|_| drawn(&blocks)).collect();
            agree_on_words(&strips, &mut rows, 20.0, |strip| (strip, 0));
            rows.pop().map(|r| r.chunks[1].text.clone()).unwrap_or_default()
        };
        assert_eq!(agreed(("wimd,", &[("wind,", 2.0)]), "wind", 2, None), "wind,");
        // One other staff is not enough, and the print can speak against it.
        assert_eq!(agreed(("wimd", &[("wind", 2.0)]), "wind", 1, None), "wimd");
        assert_eq!(agreed(("wimd", &[("wind", 5.0)]), "wind", 2, None), "wimd");
        assert_eq!(agreed(("wimd", &[]), "wind", 2, None), "wimd");
        // Nothing is certain about this one.
        assert_eq!(agreed(("wimd?", &[]), "wind", 2, None), "wind");
        assert_eq!(agreed(("rose?", &[]), "wind", 2, None), "rose");
        // Between two words, the ink decides.
        assert_eq!(agreed(("now", &[("how", 2.0)]), "how", 2, None), "now");
        // The end of the word touches something, or there is none.
        assert_eq!(agreed(("win", &[]), "winds", 2, Some(145..165)), "winds");
        assert_eq!(agreed(("win", &[]), "winds", 2, None), "win");
    }

    #[test]
    fn syllables_make_known_words() {
        let read = |words: &[Unsure], expected: bool| {
            let mut rows = vec![row_with_others(0, words)];
            rows[0].chunks.iter_mut().for_each(|c| c.expected = expected);
            complete_words(&mut rows);
            rows[0]
                .chunks
                .iter()
                .map(|c| c.text.clone())
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(
            read(&[("chll-", &[("chil", 1.0)]), ("dren,", &[])], false),
            "chil dren,"
        );
        assert_eq!(
            read(&[("chll-", &[("chil", 4.0)]), ("dren,", &[])], false),
            "chll dren,"
        );
        // Without a hyphen, they are two words.
        assert_eq!(read(&[("chll", &[("chil", 1.0)]), ("dren", &[])], false), "chll dren");
        // A known syllable of a word that is not known
        assert_eq!(read(&[("chll-", &[("chil", 1.0)]), ("dren,", &[])], true), "chll dren,");
        assert_eq!(
            read(&[("chll-", &[("chil", -1.0)]), ("dren,", &[])], true),
            "chil dren,"
        );
        // One that was known as it is, and a short one
        assert_eq!(read(&[("moth-", &[("math", 1.0)]), ("er", &[])], false), "moth er");
        assert_eq!(read(&[("o-", &[("a", 1.0)]), ("go", &[])], false), "o go");
    }

    #[test]
    fn letters_without_a_gap_are_one_word() {
        let read = |first: &str, x0: f32, sure: f32| {
            let mut rows = vec![row_with_others(0, &[(first, &[]), ("li", &[("ll", -3.0)])])];
            (rows[0].chunks[1].x0, rows[0].chunks[1].sure) = (x0, sure);
            join_torn(&mut rows, 20.0);
            rows[0]
                .chunks
                .iter()
                .map(|c| c.text.clone())
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(read("Fa", 44.0, 0.1), "Fall");
        assert_eq!(read("Fa", 44.0, 0.9), "Fa li");
        assert_eq!(read("Fa", 48.0, 0.1), "Fa li");
        // Both are guesses, as in signs that are no text.
        assert_eq!(read("Fa?", 44.0, 0.1), "Fa li");
    }

    #[test]
    fn syllables_of_one_word_get_a_hyphen() {
        // A hyphen in the line stands for one that was seen.
        let divided = |line: &str, gap: f32| {
            let word = |(i, text): (usize, &str)| {
                let x = (50.0 + gap) * i as f32;
                let mut c = chunk(text.trim_end_matches('-'), x, x + 50.0);
                c.hyphen = text.ends_with('-');
                c
            };
            let mut row = Row {
                strip: 0,
                baseline: 50.0,
                own: None,
                chunks: line.split(' ').enumerate().map(word).collect(),
            };
            add_hyphens(std::slice::from_mut(&mut row), 20.0);
            let shown = |c: &Chunk| c.text.clone() + if c.hyphen { "-" } else { "" };
            row.chunks.iter().map(shown).collect::<Vec<_>>().join(" ")
        };
        let read = |line: &str| divided(line, 50.0);
        assert_eq!(read("vom Him mel hoch"), "vom Him- mel hoch");
        // More than one syllable
        assert_eq!(read("al ready"), "al- ready");
        // Known from the same page only
        assert_eq!(read("bla blub bla- blub bla- blub"), "bla- blub bla- blub bla- blub");
        assert_eq!(read("bla bla bla- bla"), "bla bla bla- bla");
        assert_eq!(read("Him, mel"), "Him, mel");
        assert_eq!(read("ding dong.-"), "ding dong.");
        // Two words
        assert_eq!(read("to re- joice"), "to re- joice");
        assert_eq!(read("be fore a way"), "be- fore a way");
        // Too close for two words, if one of them is only known as a part
        assert_eq!(divided("vi our", 2.0), "vi- our");
        assert_eq!(divided("vi our", 10.0), "vi our");
        assert_eq!(divided("the our", 2.0), "the our");
    }

    #[test]
    fn staves_of_a_choir_agree_on_hyphens() {
        let agreed = |words: &str, hyphens: &[bool], shift: f32| {
            let (text, next) = words.split_once(' ').expect("two words");
            let row = |(i, hyphen): (usize, &bool)| {
                let at = if i == 0 { 0.0 } else { shift };
                let mut first = chunk(text, 10.0 + at, 30.0 + at);
                first.hyphen = *hyphen;
                Row {
                    strip: i,
                    baseline: 50.0,
                    own: None,
                    chunks: vec![first, chunk(next, 60.0 + at, 100.0 + at)],
                }
            };
            let mut rows: Vec<Row> = hyphens.iter().enumerate().map(row).collect();
            agree_on_hyphens(&mut rows, 20.0, |strip| (strip, 0));
            rows.iter().map(|r| r.chunks[0].hyphen).collect::<Vec<bool>>()
        };
        assert_eq!(agreed("Be fore", &[true, false, false], 0.0), [true; 3]);
        assert_eq!(agreed("Be fore", &[true, false, false, false], 0.0), [false; 4]);
        // The end of a word
        assert_eq!(agreed("Be. fore", &[true, false, false], 0.0), [true, false, false]);
        // Somewhere else in the measure
        assert_eq!(agreed("Be fore", &[true, false], 50.0), [true, false]);
        // Two words
        assert_eq!(agreed("by and", &[true, false, false], 0.0), [false; 3]);
    }

    #[test]
    fn hyphens_follow_the_corrected_words() {
        let row = |i: usize, word| row_with_others(i, &[("hush", &[]), word, ("and", &[])]);
        let mut rows = [row(0, ("hy?", &[])), row(1, ("by", &[])), row(2, ("by", &[]))];
        rows[0].chunks[1].hyphen = true;
        let strips: Vec<Strip> = (0..3).map(|_| drawn(&[])).collect();
        agree(&strips, &mut rows, 20.0, |strip| (strip, 0));
        assert!(rows.iter().all(|r| r.chunks[1].text == "by" && !r.chunks[1].hyphen));
    }

    #[test]
    fn some_lines_go_over_a_part_of_the_width() {
        // Small letters are 10 high. The lines are at 20 and 50, and other letters stand on 35.
        let edges = [vec![(40, 30); 6], vec![(10, 0); 6], vec![(25, 15); 4]].concat();
        let lines = |x0: usize| {
            let mut strip = strip(&edges);
            for (i, p) in strip.pieces.iter_mut().enumerate() {
                p.x0 = if i < 12 { i % 6 * 15 } else { x0 + (i - 12) * 15 };
                p.x1 = p.x0 + 10;
            }
            let whole = baselines(&strip, 10.0);
            assert_eq!(whole.len(), 2);
            parts(&strip, &whole, 10.0).iter().map(|p| p.1).collect::<Vec<_>>()
        };
        assert_eq!(lines(100), [(100.0, 155.0)]);
        assert_eq!(lines(20), []);
    }

    #[test]
    fn ragged_lines_have_no_strokes() {
        let strokes = |blocks: &[(Range<usize>, Range<usize>)]| {
            let mut found = strip(&[]);
            found.width = 200;
            let at = |(x, y): &(Range<usize>, Range<usize>)| -> Vec<usize> {
                let row = |y: usize| x.clone().map(move |x| y * found.width + x);
                y.clone().flat_map(row).collect()
            };
            let area: Vec<usize> = blocks.iter().flat_map(at).collect();
            let p = Piece {
                x0: 0,
                x1: 200,
                y0: 10,
                y1: 30,
                id: 1,
            };
            found.strokes(&area, &p, 20.0)
        };
        // Ten strokes on a line, as high as letters or as a ragged edge
        let line = (0..200, 26..30);
        let on_line = |high: usize| -> Vec<_> {
            let block = |k: usize| (k * 20..k * 20 + 8, 26 - high..26);
            (0..10).map(block).chain([line.clone()]).collect()
        };
        assert_eq!(strokes(&on_line(14)), 10);
        assert_eq!(strokes(&on_line(2)), 1);
    }

    #[test]
    fn lines_go_on_behind_a_long_gap() {
        // The line in the middle rises a bit. Letters in the gap at the height of another line end it, an accent does not.
        let edges = [
            vec![(40, 30); 6],
            vec![(10, 0); 6],
            vec![(25, 15); 4],
            vec![(23, 13); 2],
            vec![(40, 31)],
        ]
        .concat();
        let end = |others: usize| {
            let mut strip = strip(&edges);
            strip.width = 500;
            for (i, p) in strip.pieces.iter_mut().enumerate() {
                p.x0 = match i {
                    0..12 => others + i % 6 * 15,
                    12..16 => 100 + (i - 12) * 15,
                    18 => 230,
                    _ => 300 + (i - 16) * 15,
                };
                p.x1 = p.x0 + if i == 18 { 18 } else { 10 };
            }
            parts(&strip, &baselines(&strip, 10.0), 10.0)[0].1.1
        };
        assert_eq!(end(0), 325.0);
        assert_eq!(end(180), 155.0);
    }

    #[test]
    fn lines_beside_one_another_can_have_other_heights() {
        let row = |baseline: f32, own: bool, texts: &[&str], x0: f32| {
            let place = |(i, text): (usize, &&str)| Chunk {
                score: 0.8,
                sure: 0.9,
                ..chunk(text, x0 + 60.0 * i as f32, x0 + 60.0 * i as f32 + 40.0)
            };
            Row {
                strip: 0,
                baseline,
                own: own.then_some((x0, x0 + 60.0 * texts.len() as f32)),
                chunks: texts.iter().enumerate().map(place).collect(),
            }
        };
        let joined = |mut rows: Vec<Row>| -> Vec<String> {
            join_parts(&mut rows, 20.0);
            let text = |r: &Row| r.chunks.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join(" ");
            rows.iter().map(text).collect()
        };
        let whole = |baseline: f32| row(baseline, false, &["la", "la"], 10.0);
        // Two voices share the end of their line.
        let shared = row(85.0, true, &["one", "day"], 200.0);
        assert_eq!(
            joined(vec![whole(70.0), shared, whole(104.0)]),
            ["la la one day", "la la"]
        );
        // Two verses begin behind a line that both have in common.
        let first = || row(48.0, true, &["one", "day"], 200.0);
        let second = || row(92.0, true, &["two", "men"], 200.0);
        assert_eq!(
            joined(vec![first(), whole(70.0), second()]),
            ["la la one day", "two men"]
        );
        assert_eq!(joined(vec![whole(70.0), second()]), ["la la", "two men"]);
        // What was read there on the line between them is no word.
        let line = row(70.0, false, &["la", "la", "la", "xx"], 10.0);
        assert_eq!(joined(vec![first(), line]), ["la la la one day"]);
    }

    #[test]
    fn verses_can_begin_right_behind_their_number() {
        // The baseline is at 50, and small letters are 20 high.
        let [digit, dot, capital, small] = [(10..24, 20..50), (26..31, 44..50), (33..58, 20..50), (62..77, 30..50)];
        let found = |blocks: &[(Range<usize>, Range<usize>)]| {
            let found = chunks(&drawn(blocks), (50.0, None), 20.0, 0.34, &[], 20.0);
            found.iter().map(|c| c.x0).collect::<Vec<_>>()
        };
        assert_eq!(
            found(&[digit.clone(), dot, capital.clone(), small.clone()]),
            [10.0, 33.0]
        );
        assert_eq!(found(&[digit, capital, small]).len(), 2);
    }

    #[test]
    fn text_that_explains_hardly_any_ink_is_a_guess() {
        let guess = |text: &str, score: f32| {
            let word = Chunk {
                score,
                ..chunk(text, 0.0, 10.0)
            };
            word.is_guess(0.7)
        };
        assert!(guess("Lit!", 0.1) && guess("I", -0.15));
        // Blurred words fit badly as well, and so do single letters.
        assert!(!guess("Lit!", 0.25) && !guess("Lit!", 0.7) && !guess("a", 0.1));
    }

    #[test]
    fn many_verses_go_on() {
        assert_eq!(next_verse(&[20.0, 50.0, 85.0, 120.0]).map(|n| n.0), Some(155.0));
        // Other text follows.
        assert_eq!(next_verse(&[50.0, 85.0, 145.0]), None);
        assert_eq!(next_verse(&[85.0, 120.0]), None);
    }

    #[test]
    fn two_staves_can_share_a_line() {
        let events = [0.0, 500.0, 600.0].map(note);
        let places = [Some(0), None, None, Some(1), Some(2)];
        assert!(sings_along(&places, &events));
        // A note without a word
        assert!(!sings_along(&[Some(0), None, None, None, Some(2)], &events));
        assert!(!sings_along(&places, &[0.0, 500.0, 600.0, 700.0].map(note)));
        // Within a slur
        let mut held = [0.0, 500.0, 600.0, 700.0].map(note);
        held[3].held = true;
        assert!(sings_along(&places, &held));
        // The words of the other staff can stand below a single note by chance.
        assert!(!sings_along(&[None, Some(0), None, None], &events[..1]));
    }

    #[test]
    fn single_words_stand_at_the_usual_height() {
        // "The" with the number of the verse, 20 pixels high
        let word = [(200..212, 20..50), (216..230, 20..50), (234..248, 30..50)];
        let number = [(170..176, 20..50), (182..186, 46..50)];
        let found =
            |more: &[(Range<usize>, Range<usize>)], lines: &[(f32, (f32, f32))], usual: &[f32], note_at: f32| {
                let page = drawn(&[&word[..], &number, more].concat());
                let usual = Usual {
                    baselines: usual.to_vec(),
                    lowest: 40.0,
                };
                single_words(&page, lines, &usual, 20.0, &[note(note_at)], 20.0)
            };
        assert_eq!(found(&[], &[], &[52.0], 224.0), [(50.0, (200.0, 248.0))]);
        assert!(found(&[], &[], &[52.0], 300.0).is_empty());
        // It could belong to the next staff.
        assert!(found(&[], &[], &[90.0], 224.0).is_empty());
        // Other text beside it
        assert!(found(&[(280..294, 30..50)], &[], &[52.0], 224.0).is_empty());
        assert!(found(&[(150..164, 30..50)], &[], &[52.0], 224.0).is_empty());
        // The same line was read already, or one that ends before it a bit higher.
        assert!(found(&[], &[(51.0, (0.0, 150.0))], &[52.0], 224.0).is_empty());
        assert_eq!(found(&[], &[(35.0, (0.0, 150.0))], &[52.0], 224.0).len(), 1);
        assert!(found(&[], &[(35.0, (0.0, 230.0))], &[52.0], 224.0).is_empty());
        // Touching letters, as in "uh", and a single one
        let found = |width: usize| {
            let usual = Usual {
                baselines: vec![52.0],
                lowest: 40.0,
            };
            let page = drawn(&[(200..200 + width, 30..50)]);
            single_words(&page, &[], &usual, 20.0, &[note(200.0 + width as f32 / 2.0)], 20.0).len()
        };
        assert_eq!((found(36), found(20)), (1, 0));
        // "The sea -", each with a note, and the same without the second note
        let next = [(284..300, 30..50), (302..318, 30..50), (336..348, 38..42)];
        let page = drawn(&[&word[..], &next].concat());
        let usual = Usual {
            baselines: vec![52.0],
            lowest: 40.0,
        };
        let found = |notes: &[f32]| {
            let events: Vec<Sung> = notes.iter().map(|&n| note(n)).collect();
            single_words(&page, &[], &usual, 20.0, &events, 20.0)
        };
        assert_eq!(found(&[224.0, 301.0]), [(50.0, (200.0, 348.0))]);
        // Lower than usual: only the line behind "sea" shows that it is sung. A dash is shorter, and a beam thicker.
        let low = |blocks: &[(Range<usize>, Range<usize>)]| {
            let usual = Usual {
                baselines: Vec::new(),
                lowest: 40.0,
            };
            let page = drawn(&[&word[..], blocks].concat());
            single_words(&page, &[], &usual, 20.0, &[note(224.0)], 20.0).len()
        };
        assert_eq!((low(&[(260..390, 48..51)]), low(&[])), (1, 0));
        assert_eq!((low(&[(260..300, 48..51)]), low(&[(260..390, 42..53)])), (0, 0));
        assert!(found(&[224.0]).is_empty());
    }

    #[test]
    fn staves_can_take_turns_within_a_line() {
        let (note, rest) = (Some(0), None);
        let (first, second) = ([rest; 4], [note; 3]);
        let above = [&first[..], &second[..]].concat();
        // The lower staff sings all the time, or only first.
        assert_eq!(turns(&above, &[note; 7]), Some((4..7, 0..4)));
        let below = [&[note; 4][..], &[rest; 3][..]].concat();
        assert_eq!(turns(&above, &below), Some((4..7, 0..4)));
        assert_eq!(turns(&below, &above), Some((0..4, 4..7)));
        // Words without any notes
        assert_eq!(turns(&above, &above), None);
        assert_eq!(turns(&[note; 7], &[note; 7]), None);
    }

    #[test]
    fn lone_stroke_is_a_word_at_a_note_of_its_own_and_an_exclamation_mark_otherwise() {
        // A word is 40 wide and begins every 50. The notes are at the centers of the words with these numbers.
        let named = |texts: &[&str], notes: &[usize]| {
            let place = |(i, t): (usize, &&str)| chunk(t, 50.0 * i as f32, 50.0 * i as f32 + 40.0);
            let mut rows = [Row {
                strip: 0,
                baseline: 0.0,
                own: None,
                chunks: texts.iter().enumerate().map(place).collect(),
            }];
            let sung = |&i: &usize| Sung {
                x: 50.0 * i as f32 + 20.0,
                head: i,
                held: false,
            };
            let notes: Vec<Sung> = notes.iter().map(sung).collect();
            name_strokes(&[strip(&[])], &mut rows, &[notes], 15.0, 10.0);
            rows[0].chunks.iter().map(|c| c.text.clone()).collect::<Vec<_>>()
        };
        assert_eq!(named(&["night", "l", "when"], &[0, 2]), ["night!", "when"]);
        assert_eq!(named(&["when", "l", "sing"], &[0, 1, 2]), ["when", "I", "sing"]);
        assert_eq!(named(&["when", "’l", "sing"], &[0, 1, 2]), ["when", "I", "sing"]);
        assert_eq!(named(&["now", "l’m"], &[0, 1]), ["now", "I’m"]);
        assert_eq!(named(&["Pll,", "Pan"], &[0, 1]), ["I’ll,", "Pan"]);
        assert_eq!(named(&["schenkl"], &[0]), ["schenkt"]);
        assert_eq!(named(&["llush.", "when"], &[0, 1]), ["Hush.", "when"]);
        assert_eq!(named(&["Vyind", "when"], &[0, 1]), ["Wind", "when"]);
        assert_eq!(named(&["pe", "nsleigh"], &[0, 1]), ["pen", "sleigh"]);
        assert_eq!(named(&["the", "night"], &[0, 1]), ["the", "night"]);
        // Part of a torn word
        assert_eq!(named(&["wil", "l"], &[0]), ["wil", "l"]);
    }

    pub(crate) fn chunk(text: &str, x0: f32, x1: f32) -> Chunk {
        Chunk {
            x0,
            x1,
            shortened: false,
            others: Vec::new(),
            expected: false,
            follows: None,
            mark: None,
            around: (None, None),
            dy: 0.0,
            number: None,
            pieces: Vec::new(),
            line: no_line(),
            hits: Vec::new(),
            text: text.to_string(),
            gain: 0.0,
            score: 0.0,
            sure: 0.0,
            hyphen: false,
            part: false,
        }
    }

    fn no_line() -> Line {
        Line {
            width: 0,
            height: 0,
            baseline: 0,
            dy: 0,
            ink: Vec::new(),
            faint: Vec::new(),
        }
    }

    #[test]
    fn large_pictures_keep_thin_strokes() {
        use crate::staff::{Polyline, Staff};
        // Four times as large as the straight image of the staff
        const SIZE: f32 = 80.0;
        let line = |k: usize| 200.0 + k as f32 * SIZE;
        let strokes = (0..40).map(|i| 200 + 45 * i);
        let mut page = GrayImage::from_pixel(2200, 1400, image::Luma([255]));
        for k in 0..LINES {
            (100..2100).for_each(|x| (0..8).for_each(|d| page.put_pixel(x, line(k) as u32 + d, image::Luma([0]))));
        }
        for x in strokes.clone() {
            (700..760).for_each(|y| (0..6).for_each(|d| page.put_pixel(x + d, y, image::Luma([0]))));
        }
        let staff = Staff {
            lines: std::array::from_fn(|k| Polyline {
                points: [100.0, 2100.0].map(|x| (x, line(k) + 4.0)).to_vec(),
            }),
            spacing: vec![(100.0, SIZE), (2100.0, SIZE)],
            x0: 100.0,
            x1: 2100.0,
            thickness: 8.0,
            confidence: 1.0,
            single: false,
        };
        let views = crate::symbols::clean_staves(&page, &[staff]);
        let strip = Strip::new(&page, &views, 0, false, &[]).unwrap();
        let g = &views[0].geometry;
        let ink = |x: u32| {
            let (x, y) = g.from_page(x as f32 + 3.0, 730.0);
            let row = (y - strip.top) as usize * strip.width;
            strip.ink[row + x as usize - 3..row + x as usize + 4]
                .iter()
                .sum::<f32>()
        };
        let all: Vec<f32> = strokes.map(ink).collect();
        let (least, most) = all.iter().fold((f32::MAX, 0.0f32), |a, &v| (a.0.min(v), a.1.max(v)));
        assert!(least > 0.5 && most < 1.3 * least, "{least} {most}");
    }

    fn note(x: f32) -> Sung {
        Sung {
            x,
            head: 0,
            held: false,
        }
    }

    #[test]
    fn words_that_run_together_are_divided_at_their_notes() {
        use crate::letters::{HALO, Hit};
        // Three words with narrow gaps, each centered below its note
        let words = [("them", 0, 90), ("and", 94, 160), ("sun", 164, 224)];
        let mut found = strip(&[(20, 0); 3]);
        let mut hits = Vec::new();
        for (p, (i, (text, x0, x1))) in found.pieces.iter_mut().zip(words.into_iter().enumerate()) {
            (p.id, p.x0, p.x1) = (i as u32 + 1, x0, x1);
            let place = |k: usize| x0 + k * (x1 - x0) / text.len();
            // The margin of a line is a bit wider than 4 pixels.
            hits.extend((0..text.len()).map(|k| Hit {
                letter: 0,
                x: place(k) + 4 - HALO,
                gain: 1.0,
            }));
        }
        let mut line = no_line();
        line.width = 224 + 8;
        let glued = Chunk {
            pieces: vec![1, 2, 3],
            line,
            hits,
            ..chunk("themandsun", 0.0, 224.0)
        };
        let divided = |notes: &[f32]| -> Vec<String> {
            let mut rows = [Row {
                strip: 0,
                baseline: 50.0,
                own: None,
                chunks: vec![glued.clone()],
            }];
            let sung = [notes.iter().map(|&x| note(x)).collect()];
            split_words(std::slice::from_ref(&found), &mut rows, (&sung, 20.0), Again::All);
            rows[0].chunks.iter().map(|c| c.text.clone()).collect()
        };
        // "the" is a word as well, and the rest of the line has its center near a note.
        assert_eq!(divided(&[45.0, 127.0, 194.0]), ["them", "and", "sun"]);
        assert_eq!(divided(&[45.0]).len(), 1);
    }

    #[test]
    fn two_letters_m_can_look_like_three_others() {
        use crate::letters::{HALO, Hit};
        let mut found = strip(&[(20, 0)]);
        (found.pieces[0].id, found.pieces[0].x0, found.pieces[0].x1) = (1, 0, 140);
        let mut line = no_line();
        line.width = 140 + 8;
        let hits = (0..7).map(|k| Hit {
            letter: 0,
            x: k * 20 + 4 - HALO,
            gain: 1.0,
        });
        let glued = Chunk {
            pieces: vec![1],
            line,
            hits: hits.collect(),
            ..chunk("Hinunel", 0.0, 140.0)
        };
        let ends = |notes: &[f32]| -> Vec<f32> {
            let mut rows = [Row {
                strip: 0,
                baseline: 50.0,
                own: None,
                chunks: vec![glued.clone()],
            }];
            let sung = [notes.iter().map(|&x| note(x)).collect()];
            split_words(std::slice::from_ref(&found), &mut rows, (&sung, 20.0), Again::Known);
            rows[0].chunks.iter().map(|c| c.x1).collect()
        };
        // The letters "nun" go from 40 to 100.
        assert_eq!(ends(&[35.0, 105.0]), [70.0, 140.0]);
        assert_eq!(ends(&[70.0]), [140.0]);
    }

    #[test]
    fn the_widest_gap_divides_words_first() {
        // The baseline is at 50, and small letters are 20 high.
        let found = drawn(&[(10..30, 30..50), (35..55, 30..50), (61..81, 30..50)]);
        let begins = |notes: &[f32]| -> Vec<f32> {
            let notes: Vec<Sung> = notes.iter().map(|&x| note(x)).collect();
            let all = chunks(&found, (50.0, None), 20.0, 0.34, &notes, 20.0);
            all.iter().map(|c| c.x0).collect()
        };
        assert_eq!(begins(&[20.0, 68.0]), [10.0, 61.0]);
        assert_eq!(begins(&[20.0]), [10.0]);
    }

    /// Prints lines of text with the built-in letters, `(text, left end, baseline, font)`.
    pub(crate) fn typeset(lines: &[(&str, usize, usize, usize)]) -> Strip {
        typeset_in(lines, |_| 1.0)
    }

    /// The same with the widths of the letters of each line
    fn typeset_in(lines: &[(&str, usize, usize, usize)], widths: impl Fn(usize) -> f32) -> Strip {
        const SIZE: f32 = 1.5;
        let mut fonts = crate::letters::fonts();
        fonts.extend(crate::letters::prose_fonts().into_iter().skip(fonts.len()));
        let accents = crate::letters::accents();
        fonts.iter_mut().zip(accents).for_each(|(f, own)| f.extend(own));
        fonts.push(crate::letters::title_font());
        let mut page = strip(&[]);
        (page.width, page.height) = (1400, 300);
        page.ink = vec![0.0; page.width * page.height];
        for (i, &(text, left, baseline, font)) in lines.iter().enumerate() {
            let letters = crate::letters::stretched(&fonts[font], widths(i));
            let mut x = left;
            for c in text.chars() {
                if c == '-' {
                    let rows = baseline - 9..baseline - 6;
                    rows.for_each(|y| page.ink[y * page.width + x..][..9].fill(1.0));
                    x += 9;
                }
                let Some(l) = letters.iter().find(|l| l.char == c) else {
                    x += 14;
                    continue;
                };
                let l = l.resized(SIZE, 0.0);
                for (i, &ink) in l.ink.iter().enumerate() {
                    let y = (baseline as i32 - l.top) as usize + i / l.width;
                    let spot = &mut page.ink[y * page.width + x + i % l.width];
                    *spot = ink.max(*spot);
                }
                x += l.width + 2;
            }
        }
        page.owner = vec![0; page.width * page.height];
        page.find_pieces(20.0, &[], 3.0);
        page
    }

    /// Reads lines `(baseline, ends)` of printed text.
    fn read_lines(page: Strip, lines: &[(f32, Option<(f32, f32)>)]) -> Vec<(f32, String)> {
        const X: f32 = 18.0;
        let row = |&(baseline, own): &(f32, Option<(f32, f32)>)| Row {
            strip: 0,
            baseline,
            own,
            chunks: chunks(&page, (baseline, own), X, 0.34, &[], 20.0),
        };
        let mut rows: Vec<Row> = lines.iter().map(row).collect();
        read_rows(&[page], &mut rows, X, &[0], (&[Vec::new()], 20.0));
        let text = |c: &Chunk| {
            let mut c = c.clone();
            c.add_mark();
            c.add_around(&[]);
            c.text
        };
        let line = |r: &Row| r.chunks.iter().map(text).collect::<Vec<_>>().join(" ");
        rows.iter().map(|r| (r.baseline, line(r))).collect()
    }

    const TEXT: &str = "the night and the day will come again for all of them";

    #[test]
    fn words_that_run_together_are_divided() {
        const X: f32 = 18.0;
        let read = |second: &str, gap: usize| {
            let first = typeset(&[("Himmel", 20, 100, 0)]);
            let end = first.pieces.iter().map(|p| p.x1).max().unwrap();
            let strips = [typeset(&[
                (TEXT, 20, 200, 0),
                ("Himmel", 20, 100, 0),
                (second, end + gap, 100, 0),
            ])];
            let row = |baseline: f32, gap: f32| Row {
                strip: 0,
                baseline,
                own: None,
                chunks: chunks(&strips[0], (baseline, None), X, gap, &[], 20.0),
            };
            let mut rows = vec![row(200.0, 0.34), row(100.0, 1.0)];
            let typeset = read_prose_rows(&strips, &mut rows, (X, None), &mut None).unwrap();
            let mut row = rows.pop().unwrap();
            assert_eq!(row.chunks.len(), 1);
            fit_row(&strips[0], &mut row, &typeset);
            row.chunks.iter().map(|c| c.text.clone()).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(read("Engel", 5), "Himmel Engel");
        // No capital shows where the second one begins.
        assert_eq!(read("engel", 5), "Himmelengel");
    }

    #[test]
    fn syllables_above_the_first_staff_follow_its_notes() {
        let words = |gap: f32, hyphen: bool| {
            let word = |i: usize| Chunk {
                hyphen: hyphen && i == 1,
                ..chunk("la", gap * i as f32, gap * i as f32 + 20.0)
            };
            (0..5).map(word).collect::<Vec<_>>()
        };
        let note = |i: usize| Sung {
            x: 60.0 * i as f32 + 10.0,
            head: i,
            held: false,
        };
        let notes: Vec<Sung> = (0..5).map(note).collect();
        assert!(follows_notes(&words(60.0, true), &notes, 20.0));
        // Without hyphens, each word needs its note.
        assert!(follows_notes(&words(60.0, false), &notes, 20.0));
        assert!(!follows_notes(&words(60.0, false), &notes[1..], 20.0));
        // A title that stands anywhere, and a few words
        assert!(!follows_notes(&words(40.0, true), &notes, 20.0));
        assert!(!follows_notes(&words(60.0, true)[..3], &notes, 20.0));
    }

    #[test]
    fn hyphens_can_touch_the_letters_beside_them() {
        // The baseline is at 50, and small letters are 20 high.
        let parts = |hyphen: (Range<usize>, Range<usize>)| {
            let mut strip = drawn(&[(10..30, 30..50), hyphen, (40..60, 30..50)]);
            strip.cut_hyphens(&[50.0], 20.0);
            let found = chunks(&strip, (50.0, None), 20.0, 0.34, &[], 20.0);
            found.iter().map(|c| (c.x0, c.x1, c.hyphen)).collect::<Vec<_>>()
        };
        assert_eq!(parts((30..40, 38..43)), [(10.0, 30.0, true), (40.0, 60.0, false)]);
        // Only on one side
        assert_eq!(parts((33..40, 38..42)), [(10.0, 30.0, true), (40.0, 60.0, false)]);
        // The bar of an "H", and letters that touch at their feet
        assert_eq!(parts((30..40, 32..37)), [(10.0, 60.0, false)]);
        assert_eq!(parts((30..40, 47..50)), [(10.0, 60.0, false)]);
    }

    #[test]
    fn two_voices_can_form_a_second() {
        let (up, down) = (Some(StemDirection::Up), Some(StemDirection::Down));
        assert!(is_second((up, 2), (down, 1), 1.2));
        // Two notes one after another
        assert!(!is_second((up, 2), (down, 1), 2.0) && !is_second((up, 2), (up, 1), 1.2));
        assert!(!is_second((up, 2), (down, 0), 1.2));
    }

    #[test]
    fn periods_with_a_piece_of_their_own_are_not_lost() {
        let mark = |mark: (Range<usize>, Range<usize>), text: &str| {
            let strip = drawn(&[(10..25, 30..50), (28..43, 30..50), mark]);
            let mut c = Chunk {
                pieces: strip.pieces.iter().map(|p| p.id).collect(),
                ..chunk(text, 10.0, 51.0)
            };
            c.add_low_mark(&strip, 50.0, 20.0, |t| t == "he");
            c.with_mark()
        };
        assert_eq!(mark((46..51, 45..50), "he"), "he.");
        assert_eq!(mark((46..51, 45..54), "he"), "he,");
        // Blurred ones reach a bit higher.
        assert_eq!(mark((46..51, 41..48), "he"), "he.");
        assert_eq!(mark((46..51, 40..48), "he"), "he");
        // A sliver of the last letter, another letter, and the foot of one that is torn
        assert_eq!(mark((44..46, 45..50), "he"), "he");
        assert_eq!(mark((46..60, 30..50), "he"), "he");
        // A pale period is as narrow as a sliver, but stands apart.
        assert_eq!(mark((47..50, 46..49), "he"), "he.");
        assert_eq!(mark((46..51, 45..50), "hr"), "hr");
    }

    #[test]
    fn marks_with_pieces_of_their_own_are_kept() {
        let measured = |text: &str, own: Option<(char, f32)>, mark: char| {
            let mut c = Chunk {
                mark: own,
                ..chunk(text, 0.0, 1.0)
            };
            c.set_measured(Some(mark));
            c.with_mark()
        };
        assert_eq!(
            (measured("Hill", None, '.'), measured("Hill,", None, '.')),
            ("Hill.".into(), "Hill.".into())
        );
        assert_eq!(measured("Arr.", Some((':', 1.0)), ','), "Arr.:");
    }

    #[test]
    fn a_vowel_with_a_hyphen_is_a_syllable() {
        use crate::letters::{HALO, Hit};
        let mut found = strip(&[(20, 0); 5]);
        // A gap in front of the last letter
        let place = |k: usize| 20 * k + k / 4 * 10..20 * k + k / 4 * 10 + 20;
        for (k, p) in found.pieces.iter_mut().enumerate() {
            (p.id, p.x0, p.x1) = (k as u32 + 1, place(k).start, place(k).end);
        }
        let divided = |text: &str, hyphen: bool| {
            let mut line = no_line();
            line.width = 110 + 8;
            let hits = (0..5).map(|k| Hit {
                letter: 0,
                x: place(k).start + 4 - HALO,
                gain: 1.0,
            });
            let mut rows = [Row {
                strip: 0,
                baseline: 50.0,
                own: None,
                chunks: vec![Chunk {
                    pieces: (1..=5).collect(),
                    line,
                    hits: hits.collect(),
                    hyphen,
                    ..chunk(text, 0.0, 110.0)
                }],
            }];
            let sung = [vec![note(40.0), note(108.0)]];
            split_words(std::slice::from_ref(&found), &mut rows, (&sung, 20.0), Again::Never);
            rows[0].chunks.iter().map(|c| c.text.clone()).collect::<Vec<_>>()
        };
        assert_eq!(divided("weitü", true), ["weit", "ü"]);
        assert_eq!((divided("weitü", false).len(), divided("bluei", true).len()), (1, 1));
    }

    #[test]
    fn periods_can_stand_apart_from_their_word() {
        // The baseline is at 50, and small letters are 20 high.
        let end = |mark: (Range<usize>, Range<usize>)| {
            let strip = drawn(&[(10..25, 30..50), (30..45, 30..50), mark]);
            chunks(&strip, (50.0, None), 20.0, 0.34, &[], 20.0)[0].x1
        };
        assert_eq!((end((55..60, 45..50)), end((55..60, 45..57))), (60.0, 60.0));
        // A dot above the line, and one that is too far
        assert_eq!((end((55..60, 37..42)), end((65..70, 45..50))), (45.0, 45.0));
        // The torn foot of the next letter
        let strip = drawn(&[(10..25, 30..50), (30..45, 30..50), (53..58, 45..50), (54..74, 30..43)]);
        let words = chunks(&strip, (50.0, None), 20.0, 0.34, &[], 20.0);
        assert_eq!(words.iter().map(|c| c.x0).collect::<Vec<_>>(), [10.0, 53.0]);
    }

    #[test]
    fn texts_can_be_printed_in_other_fonts_than_lyrics() {
        for font in [4, 8, 9] {
            let page = typeset(&[("Winter Hill", 20, 60, font)]);
            let mut print = None;
            super::read_lines(&[page], &[0], (60.0, 18.0, None), &mut print).unwrap();
            assert_eq!(print.unwrap().0, font);
        }
    }

    #[test]
    fn titles_can_be_bold() {
        let bold = |font: usize| {
            let page = typeset(&[("Winter Hill", 20, 60, font)]);
            let mut print = None;
            super::read_lines(&[page], &[0], (60.0, 18.0, None), &mut print).unwrap();
            print.unwrap().0 >= crate::letters::BOOK_FONTS
        };
        assert!(bold(crate::letters::BOOK_FONTS) && !bold(0) && !bold(4));
    }

    #[test]
    fn a_letter_without_a_dot_between_clear_ones_is_no_i() {
        let read = |printed: &str, texts: &[&str]| {
            let page = [typeset(&[(printed, 20, 60, 4)])];
            let (mut rows, _) = super::read_lines(&page, &[0], (60.0, 18.0, None), &mut None).unwrap();
            let mut words = rows.remove(0).chunks;
            assert_eq!(words.len(), texts.len());
            // Some letters are taken for others.
            words.iter_mut().zip(texts).for_each(|(w, t)| w.text = t.to_string());
            crate::reading::dots_as_beside(&mut words);
            words.into_iter().map(|w| w.text).collect::<Vec<_>>()
        };
        assert_eq!(read("Winter Bleak", &["Winter", "Bieak"]), ["Winter", "Bleak"]);
        // Without a dot to compare with
        assert_eq!(read("Garden Bleak", &["Garden", "Bieak"]), ["Garden", "Bieak"]);
    }

    #[test]
    fn two_pieces_are_two_letters() {
        let read = |printed: &str, text: &str| {
            let page = [typeset(&[
                (printed, 20, 60, 4),
                ("on the hill in the evening", 200, 60, 4),
            ])];
            let (mut rows, typeset) = super::read_lines(&page, &[0], (60.0, 18.0, None), &mut None).unwrap();
            let row = rows.remove(0);
            let mut word = row.chunks[0].clone();
            assert_eq!(word.text, printed);
            // Taken for one letter
            if text.len() < printed.len() {
                word.hits.remove(3);
            }
            word.text = text.to_string();
            crate::reading::in_two_pieces(&page[0], &row, &word, &typeset)
        };
        assert_eq!(read("MELING", "MEUNG").as_deref(), Some("MELING"));
        assert_eq!(read("HUND", "HUND"), None);
        assert_eq!(read("Werhof", "Wemof").as_deref(), Some("Werhof"));
        // At the end of a word
        assert_eq!(read("Wern", "Wem").as_deref(), Some("Wern"));
    }

    #[test]
    fn an_m_with_a_broken_arch_is_two_letters() {
        // The letters touch each other at the bottom, so that they are one piece.
        let read = |printed: &str, text: &str| {
            let mut page = typeset(&[(printed, 20, 60, 4), ("on the hill in the evening", 200, 60, 4)]);
            for y in 58..60 {
                page.ink[y * page.width + 22..][..60].fill(1.0);
            }
            page.pieces.clear();
            page.owner.fill(0);
            page.find_pieces(20.0, &[], 3.0);
            let page = [page];
            let (mut rows, typeset) = super::read_lines(&page, &[0], (60.0, 18.0, None), &mut None).unwrap();
            let row = rows.remove(0);
            let mut word = row.chunks[0].clone();
            if text.len() < printed.len() {
                word.hits.remove(3);
            }
            word.text = text.to_string();
            crate::reading::in_two_pieces(&page[0], &row, &word, &typeset)
        };
        assert_eq!(read("Garnot", "Gamot").as_deref(), Some("Garnot"));
        assert_eq!(read("Gamot", "Gamot"), None);
    }

    #[test]
    fn the_print_of_a_title_is_not_that_of_its_number() {
        for font in [0, 1, 4, 5, 6, 7, 9, 11] {
            let page = typeset(&[("11. WANDERLIEDCHEN", 20, 60, font)]);
            let (rows, _) = super::read_lines(&[page], &[0], (60.0, 18.0, None), &mut None).unwrap();
            assert_eq!(rows[0].chunks[1].text, "WANDERLIEDCHEN", "{font}");
        }
    }

    #[test]
    fn the_font_of_capitals_is_found_with_capitals() {
        let read = |text: &'static str, font: usize| {
            let page = typeset(&[(text, 20, 60, font)]);
            let (rows, _) = super::read_lines(&[page], &[0], (60.0, 18.0, None), &mut None).unwrap();
            let words: Vec<&str> = rows[0].chunks.iter().map(|c| c.text.as_str()).collect();
            words.join(" ")
        };
        for font in [0, 2, 5, 10, 11] {
            assert_eq!(read("GARDEN SONGS", font), "GARDEN SONGS", "{font}");
        }
        // Small letters like "l" explain much of these.
        for font in [1, 2, 5, 7, 8, 9, 11] {
            assert_eq!(read("WINTER HILL", font), "WINTER HILL", "{font}");
        }
    }

    /// The same as an image with large pixels shows it that was made larger
    fn coarse(mut page: Strip) -> Strip {
        const PIXEL: usize = 6;
        for step in [1, page.width] {
            let ink = page.ink.clone();
            let mean =
                |i: usize| (0..PIXEL).map(|k| ink[(i + k * step).min(ink.len() - 1)]).sum::<f32>() / PIXEL as f32;
            page.ink = (0..ink.len()).map(mean).collect();
        }
        page.owner.fill(0);
        page.pieces.clear();
        darken(std::slice::from_mut(&mut page));
        page.find_pieces(20.0, &[], 3.0);
        page
    }

    #[test]
    fn letters_of_a_coarse_image_are_soft() {
        let text = [
            "Gelbrand",
            "for",
            "Chor",
            "RITELUNG,",
            "Harfenbruck",
            "Eslingen",
            "Berndorf",
        ];
        // How many words are read right, and those that are read as blurred ones if they can be
        let read = |page: Strip| {
            let words = |rows: &[Row]| {
                let words = rows[0].chunks.iter().filter(|c| text.contains(&c.text.as_str()));
                words.count()
            };
            let mut sharp = None;
            let page = [page];
            let (rows, _) = super::read_lines(&page, &[0], (57.0, 18.0, None), &mut sharp).unwrap();
            let blurred = super::read_lines(&page, &[0], (57.0, 18.0, sharp), &mut None);
            (words(&rows), blurred.map(|b| words(&b.0)))
        };
        let page = |text: &str| typeset(&[(text, 20, 60, 4)]);
        let all = text.join(" ");
        let (sharp, blurred) = read(coarse(page(&all)));
        assert!(sharp <= 2 && blurred.is_some_and(|b| b >= 5), "{sharp} {blurred:?}");
        // A single word fits by chance.
        assert!(read(coarse(page(text[0]))).1.is_none());
        // Clear print is not blurred.
        assert!(read(page(&all)).1.is_none());
        // Mirrored ones are not read either, although blurred letters explain more of them than sharp ones.
        let mut mirrored = coarse(page(&all));
        let width = mirrored.width;
        mirrored.ink.chunks_mut(width).for_each(<[f32]>::reverse);
        let sharp = Some((4, 0.9, 0.7, 1.3, 18.0));
        assert!(super::read_lines(&[mirrored], &[0], (57.0, 18.0, sharp), &mut None).is_none());
    }

    #[test]
    fn two_songs_can_have_different_fonts() {
        let other = ["dass sie leise sein", "stille Nacht so klar"];
        let lines = [TEXT, TEXT, TEXT, TEXT, other[0], other[1]];
        let height = |i: usize| 40 + 48 * i;
        let print = |(i, text): (usize, &&'static str)| (*text, 20, height(i), if i < 4 { 7 } else { 4 });
        let page = typeset(&lines.iter().enumerate().map(print).collect::<Vec<_>>());
        let places: Vec<_> = (0..lines.len()).map(|i| (height(i) as f32, None)).collect();
        let found: Vec<String> = read_lines(page, &places).into_iter().map(|r| r.1).collect();
        assert_eq!(found, lines);
    }

    #[test]
    fn translations_in_italics_have_letters_of_their_own() {
        let groups = |fonts: [usize; 4]| {
            let texts = [
                "wenn der Tag vergeht, ja, ja!",
                "say, my day may stay, yea!",
                "ja, da war der Garten klar",
                "yea, any way may vary, yea!",
            ];
            let height = |i: usize| 40 + 48 * i;
            let lines: Vec<_> = (0..4).map(|i| (texts[i], 20, height(i), fonts[i])).collect();
            let page = typeset(&lines);
            let row = |i: usize| Row {
                strip: 0,
                baseline: height(i) as f32,
                own: None,
                chunks: chunks(&page, (height(i) as f32, None), 18.0, 0.34, &[], 20.0),
            };
            let rows: Vec<Row> = (0..4).map(row).collect();
            let print = (0, 0.95, 0.4, 1.25, 18.0);
            crate::reading::two_styles(&[page], &rows, &crate::letters::fonts(), print)
        };
        let [upright, italic] = groups([0, 3, 0, 3]).unwrap();
        assert_eq!([upright.0, italic.0], [vec![0, 2], vec![1, 3]]);
        // Letters that were learned from the wrong style explain nearly as much.
        for better in [upright.1, italic.1] {
            assert!(crate::reading::has_own_style(better, 0.68, 0.67), "{better}");
            assert!(!crate::reading::has_own_style(better, 0.66, 0.67));
        }
        assert!(!crate::reading::has_own_style(1.1, 0.68, 0.67));
        // One line can be an instruction, and other fonts are no other style.
        assert_eq!(groups([0, 0, 0, 3]), None);
        assert_eq!(groups([0, 1, 0, 1]), None);
    }

    #[test]
    fn words_can_stand_lower_or_higher_than_their_line() {
        let found = |word: &str, lower: i32| {
            let page = typeset(&[
                (TEXT, 20, 60, 0),
                (TEXT, 20, 120, 0),
                ("the night and the", 20, 180, 0),
                (word, 420, (180 + lower) as usize, 0),
            ]);
            read_lines(page, &[(60.0, None), (120.0, None), (180.0, None)])
                .remove(2)
                .1
        };
        assert_eq!(found("his", 5), "the night and the his");
        assert_eq!(found("sprichst", -4), "the night and the sprichst");
    }

    #[test]
    fn lines_beside_one_another_are_one_verse() {
        let line = |&(staff, verse, x0, x1): &(usize, usize, f32, f32)| TextLine {
            staff,
            verse,
            y: 0.0,
            words: vec![Word {
                x0,
                x1,
                text: "la".into(),
                score: 1.0,
                hyphen: false,
                dy: 0.0,
                number: None,
            }],
        };
        let joined = |all: &[(usize, usize, f32, f32)]| {
            let mut lines: Vec<TextLine> = all.iter().map(line).collect();
            join_verses(&mut lines);
            lines.iter().map(|l| l.verse).collect::<Vec<_>>()
        };
        let beside = [(0, 0, 0.0, 50.0), (0, 1, 200.0, 400.0), (1, 0, 0.0, 400.0)];
        assert_eq!(joined(&beside), [0, 0, 0]);
        // Another staff has two verses.
        let two = (1, 1, 100.0, 300.0);
        assert_eq!(joined(&[&beside[..], &[two]].concat()), [0, 1, 0, 1]);
    }

    #[test]
    fn single_unclear_syllables_are_no_lyrics_where_nobody_sings() {
        let left = |lines: &[&[(&str, f32)]]| -> Vec<usize> {
            let word = |&(text, score): &(&str, f32)| Word {
                x0: 0.0,
                x1: 10.0,
                text: text.to_string(),
                score,
                hyphen: false,
                dy: 0.0,
                number: None,
            };
            let line = |words: &&[(&str, f32)]| TextLine {
                staff: 0,
                verse: 0,
                y: 0.0,
                words: words.iter().map(word).collect(),
            };
            let mut lines: Vec<TextLine> = lines.iter().map(line).collect();
            drop_lonely(&mut lines);
            lines.iter().map(|l| l.words.len()).collect()
        };
        // Like the numbers 10 and 15 and a trill
        let numbers: [&[(&str, f32)]; 2] = [&[("ro", 0.95), ("or", 0.3)], &[("o", 0.99)]];
        assert!(left(&numbers).is_empty());
        assert_eq!(left(&[numbers[0], &[("night,", 0.98)]]), [1]);
        let lyrics: &[(&str, f32)] = &[("the", 0.9), ("ro", 0.4), ("night", 0.9)];
        assert_eq!(left(&[numbers[0], numbers[1], lyrics]), [2, 1, 3]);
        // Stems
        let stems: &[(&str, f32)] = &[("ro", 0.5), ("l", 0.9), ("I", 0.9), ("l", 0.9)];
        assert!(left(&[stems]).is_empty());
    }

    #[test]
    fn lines_beside_others_have_to_be_text() {
        let own = Some((20.0, 400.0));
        let page = |other: &str| typeset(&[(TEXT, 20, 60, 0), (other, 20, 120, 0)]);
        let found = read_lines(page("when the light"), &[(60.0, None), (120.0, own)]);
        assert_eq!(found[1].1, "when the light");
        // Ink of other signs
        let mut page = page("");
        for (k, x) in (30..380).step_by(35).enumerate() {
            for i in 0..18 * 22 {
                let (dx, dy) = (i % 22, i / 22);
                if (dx * (k + 2) + dy * 3) % 7 < 4 {
                    page.ink[(102 + dy) * 1400 + x + dx] = 1.0;
                }
            }
        }
        page.pieces.clear();
        page.owner.fill(0);
        page.find_pieces(20.0, &[], 3.0);
        assert!(chunks(&page, (120.0, own), 18.0, 0.34, &[], 20.0).len() > 3);
        let found = read_lines(page, &[(60.0, None), (120.0, own)]);
        assert_eq!(found.iter().map(|l| l.0).collect::<Vec<_>>(), [60.0]);
    }

    #[test]
    fn single_lines_in_italics_are_instructions_unless_they_stand_in_brackets() {
        let printed = |other: &str, width: f32| {
            let lines = [(TEXT, 20, 60, 0), (TEXT, 20, 120, 0), (other, 20, 180, 3)];
            let page = typeset_in(&lines, |i| if i == 2 { width } else { 1.0 });
            read_lines(page, &[(60.0, None), (120.0, None), (180.0, None)])[2]
                .1
                .clone()
        };
        let found = |other: &str| printed(other, 1.0);
        assert_eq!(found("second time to the end"), "");
        assert_eq!(found("(the day for - ever)"), "(the day for ever)");
        assert_eq!(found("(the day for - ever!)"), "(the day for ever!)");
        // With other widths, so few words hardly show which one it is.
        for width in [0.72, 1.1] {
            assert_eq!(printed("(all we a - re!)", width), "(all we a re!)");
        }
        assert_eq!(found("(the day for ever)"), "");
    }

    /// The parts of a word of one piece whose letters stand 20 pixels apart, with the notes at these places
    fn parts_of(text: &str, notes: &[f32], again: Again) -> Vec<f32> {
        use crate::letters::{HALO, Hit};
        let count = text.chars().count();
        let end = 20 * count;
        let mut found = strip(&[(20, 0)]);
        (found.pieces[0].id, found.pieces[0].x0, found.pieces[0].x1) = (1, 0, end);
        let mut line = no_line();
        line.width = end + 8;
        let hits = (0..count).map(|k| Hit {
            letter: 0,
            x: k * 20 + 4 - HALO,
            gain: 1.0,
        });
        let mut rows = [Row {
            strip: 0,
            baseline: 50.0,
            own: None,
            chunks: vec![Chunk {
                pieces: vec![1],
                line,
                hits: hits.collect(),
                ..chunk(text, 0.0, end as f32)
            }],
        }];
        let sung = [notes.iter().map(|&x| note(x)).collect()];
        split_words(std::slice::from_ref(&found), &mut rows, (&sung, 20.0), again);
        rows[0].chunks.iter().map(|c| c.x1.round()).collect()
    }

    #[test]
    fn numbers_of_verses_belong_to_no_word() {
        assert_eq!(parts_of("2.Kommt", &[90.0], Again::Known), [40.0, 140.0]);
        assert_eq!(parts_of("12.Kommt", &[110.0], Again::Known), [60.0, 160.0]);
        assert_eq!(parts_of("2.", &[20.0], Again::Known), [40.0]);
        assert_eq!(parts_of("Kommt.", &[60.0], Again::Known), [120.0]);
    }

    #[test]
    fn first_verses_stand_above_second_ones() {
        assert_eq!(verse_distance(&[vec![50.0, 90.0], vec![50.0]], 18.0), Some(40.0));
        assert_eq!(verse_distance(&[vec![50.0, 150.0], vec![50.0]], 18.0), None);
        // The letters of the first verse are glued to one another, and a line was found between both.
        let found = |glued: &[(usize, usize)]| {
            let piece = |(i, &(x0, x1, y0, y1)): (usize, &(usize, usize, usize, usize))| Piece {
                x0,
                x1,
                y0,
                y1,
                id: i as u32 + 1,
            };
            let mut all: Vec<_> = glued.iter().map(|g| (g.0, g.1, 82, 100)).collect();
            all.push((20, 30, 122, 140));
            let mut page = strip(&[]);
            page.pieces = all.iter().enumerate().map(piece).collect();
            let mut found = vec![(140.0, (20.0, 200.0))];
            add_first_verses(&page, &[120.0], &mut found, 18.0, 40.0);
            found.iter().map(|f| f.0).collect::<Vec<f32>>()
        };
        let first = found(&[(20, 60), (80, 130), (150, 190)]);
        assert!(first.len() == 2 && (first[1] - 100.0).abs() < 4.0, "{first:?}");
        assert_eq!(found(&[(20, 60)]), [140.0]);
    }

    #[test]
    fn a_capital_b_within_a_word_is_a_sharp_s() {
        assert_eq!(with_sharp_s("sü", "Bes"), "ßes");
        assert_eq!(with_sharp_s("", "süB,"), "süß,");
        assert_eq!(with_sharp_s("", "Bes"), "Bes");
        assert_eq!(with_sharp_s("Al", "Bert"), "Bert");
        assert_eq!(with_sharp_s("", "SATB"), "SATB");
    }

    #[test]
    fn marks_and_brackets_are_no_letters() {
        assert!(chunk("a!)", 0.0, 1.0).has_letters() && chunk("la.)", 0.0, 1.0).has_letters());
        assert!(!chunk("(!", 0.0, 1.0).has_letters() && !chunk("a.,!", 0.0, 1.0).has_letters());
        let marked = Chunk {
            mark: Some((';', 5.0)),
            ..chunk("day,", 0.0, 1.0)
        };
        assert_eq!(marked.with_mark(), "day;");
        let short = Chunk {
            mark: Some((':', 5.0)),
            ..chunk("Arr.", 0.0, 1.0)
        };
        assert_eq!(short.with_mark(), "Arr.:");
    }

    #[test]
    fn unknown_words_can_follow_two_known_ones() {
        // "night" stands at the second note.
        assert_eq!(parts_of("thenightxq", &[30.0, 106.0], Again::All)[0], 60.0);
        assert_eq!(parts_of("thenightxq", &[30.0], Again::All), [200.0]);
    }

    #[test]
    fn repeated_lines_are_certain() {
        use crate::reading::confirm;
        let line = |text: &str| -> Vec<String> { text.split(' ').map(str::to_string).collect() };
        let sure = |text: &str| -> Vec<bool> {
            let mut row = Row {
                strip: 0,
                baseline: 0.0,
                own: None,
                chunks: line(text).iter().map(|t| chunk(t, 0.0, 1.0)).collect(),
            };
            confirm(&mut row, &[line("we sing and dance all day")]);
            row.chunks.iter().map(|c| c.sure > 0.5).collect()
        };
        assert_eq!(sure("so sing and dance all"), [false, true, true, true, true]);
        assert_eq!(sure("sing and dance we"), [false; 4]);
        assert_eq!(sure("and dance"), [false; 2]);
        // Of the same words, one can be read wrongly.
        let read_with = |text: &str, sure: f32, other: &str| -> String {
            let mut row = Row {
                strip: 0,
                baseline: 0.0,
                own: None,
                chunks: line(text).iter().map(|t| chunk(t, 0.0, 1.0)).collect(),
            };
            row.chunks.iter_mut().for_each(|c| c.sure = sure);
            confirm(&mut row, &[line(other)]);
            row.chunks.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join(" ")
        };
        let read = |text: &str| read_with(text, 0.9, "we sing and dance all day!");
        assert_eq!(read("sing and ance all day"), "sing and dance all day");
        assert_eq!(read("sing and run all day"), "sing and run all day");
        assert_eq!(read("sing and ance ll day"), "sing and ance ll day");
        // Another verse can have a shorter word, unless it is hardly readable.
        let other = "we sing and then all day";
        assert_eq!(read_with("sing and the all day", 0.9, other), "sing and the all day");
        assert_eq!(read_with("sing and the all day", 0.3, other), "sing and then all day");
    }
}

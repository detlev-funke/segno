//! "da capo" written by hand behind the last barline. The letters of a hand have no fixed shapes, but the outline of the
//! two words is known: a short one that begins with a tall letter, and a longer one with a long stroke below the line.

use crate::jumps::{Jump, JumpKind, Until};
use crate::margin::{Blob, Margin};
use crate::symbols::{CleanStaff, coverage};
use crate::systems::System;
use image::{GrayImage, imageops::crop_imm};

/// Finds the words beside the systems of a page that is written by hand.
pub(crate) fn detect_da_capo(level: &GrayImage, views: &[CleanStaff], systems: &[System]) -> Vec<Jump> {
    systems.iter().filter_map(|s| beside(level, views, s)).collect()
}

fn beside(level: &GrayImage, views: &[CleanStaff], system: &System) -> Option<Jump> {
    let staves = system.staves.clone().map(|i| &views[i].staff);
    let end = staves.clone().map(|s| s.x1).fold(0.0, f32::max);
    let (first, last) = (&views[system.staves.start].staff, &views[system.staves.end - 1].staff);
    let s = first.spacing_at(end);
    let (top, bottom) = (first.y_at(-4.0, end), last.y_at(4.0, end));
    // The paper from the end of the staves to the edge
    let x = (end + 0.4 * s) as u32;
    let y = top.max(0.0) as u32;
    let width = level.width().checked_sub(x)?;
    let height = (bottom as u32).min(level.height()).checked_sub(y)?;
    if (width as f32) < 2.0 * s || height == 0 {
        return None;
    }
    let image = crop_imm(level, x, y, width, height).to_image();
    let paper = Margin {
        staff: system.staves.start,
        top: 0.0,
        width: width as usize,
        height: height as usize,
        ink: coverage(&image, s),
        spacing: s,
        is_cut: false,
    };
    let all = find_words(&paper)?;
    let half = |a: usize, b: usize| (b - a) as f32 / 2.0;
    let (half_width, half_height) = (half(all.x0, all.x1), half(all.y0, all.y1));
    let (u, v) = (
        x as f32 + all.x0 as f32 + half_width,
        y as f32 + all.y0 as f32 + half_height,
    );
    let distance = |i: &usize| (views[*i].staff.y_at(0.0, u) - v).abs();
    let staff = system
        .staves
        .clone()
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))?;
    Some(Jump {
        staff,
        kind: JumpKind::DaCapo(Until::End),
        measure: 0,
        x: u,
        y: v,
        half_width,
        half_height,
        below: false,
        // Only the outline is known.
        score: 0.65,
        manual: false,
    })
}

/// Box around the two words if there is nothing else.
fn find_words(paper: &Margin) -> Option<Blob> {
    let s = paper.spacing;
    // Dirt is smaller than letters.
    let letters: Vec<Blob> = paper
        .blobs()
        .into_iter()
        .filter(|b| b.height().max(b.width()) > 0.4 * s)
        .collect();
    let (one, two) = split(&letters, |b| (b.y0, b.y1)).or_else(|| split(&letters, |b| (b.x0, b.x1)))?;
    (is_da(&Outline::new(paper, one)?) && is_capo(&Outline::new(paper, two)?)).then(|| one.with(two))
}

/// Two words, divided at the largest gap in one direction.
fn split(letters: &[Blob], range: impl Fn(&Blob) -> (usize, usize)) -> Option<(Blob, Blob)> {
    let mut sorted = letters.to_vec();
    sorted.sort_by_key(|b| range(b).0);
    let all = |part: &[Blob]| part.iter().copied().reduce(Blob::with);
    let gap = |&i: &usize| {
        let before = sorted[..i].iter().map(|b| range(b).1).max().unwrap_or(0);
        range(&sorted[i]).0 as i64 - before as i64
    };
    let i = (1..sorted.len()).max_by_key(gap).filter(|i| gap(i) > 0)?;
    Some((all(&sorted[..i])?, all(&sorted[i..])?))
}

/// Form of a word. Lengths are given as multiples of the height of its small letters.
#[derive(Debug)]
struct Outline {
    width: f32,
    /// Farthest ink above and below the small letters, and where that is, from 0 at the left to 1 at the right
    above: (f32, f32),
    below: (f32, f32),
    /// The same above the last third of the word
    end: f32,
}

impl Outline {
    fn new(paper: &Margin, word: Blob) -> Option<Self> {
        /// The rows of the small letters are at least so full, compared with the fullest ones.
        const FULL: f32 = 0.5;
        // Many strokes cross the rows of the small letters, but only one or two the rows of a tall one.
        let dark = |x: usize, y: usize| paper.at(x as i32, y as i32) >= crate::margin::INK;
        let row = |y: usize| (word.x0..word.x1).filter(|&x| dark(x, y)).count() as f32;
        let rows: Vec<f32> = (word.y0..word.y1).map(row).collect();
        let most = rows.iter().copied().fold(0.0, f32::max);
        let first = rows.iter().position(|&n| n >= FULL * most)?;
        let last = rows.iter().rposition(|&n| n >= FULL * most)?;
        let size = (last + 1 - first) as f32;
        let place = |y: usize| {
            let own: Vec<usize> = (word.x0..word.x1).filter(|&x| dark(x, y)).collect();
            let middle = own.iter().sum::<usize>() as f32 / own.len().max(1) as f32;
            (middle - word.x0 as f32) / word.width()
        };
        let end = word.x0 + 2 * (word.x1 - word.x0) / 3;
        let highest = (word.y0..word.y1).find(|&y| (end..word.x1).any(|x| dark(x, y)))?;
        Some(Self {
            end: (first as f32 - (highest - word.y0) as f32) / size,
            width: word.width() / size,
            above: (first as f32 / size, place(word.y0)),
            below: ((rows.len() - 1 - last) as f32 / size, place(word.y1 - 1)),
        })
    }
}

fn is_da(word: &Outline) -> bool {
    (1.2..4.0).contains(&word.width) && word.above.0 > 0.4 && word.above.1 < 0.6 && word.end < 0.4 && word.below.0 < 0.3
}

fn is_capo(word: &Outline) -> bool {
    // Written by hand, the first letter can begin a little higher.
    let (above, below) = (word.above.0, word.below.0);
    (2.8..7.5).contains(&word.width) && below > (1.5 * above).max(0.4) && (0.35..0.8).contains(&word.below.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::letters::{Letter, fonts};
    use crate::words::slanted;

    /// Prints words below or beside each other.
    fn paper(font: &[Letter], lines: &[&str], beside: bool) -> Option<Margin> {
        const SIZE: usize = 400;
        let mut ink = vec![0.0; SIZE * SIZE];
        let (mut left, mut line) = (20, 100);
        for text in lines {
            let mut x = left;
            for c in text.chars() {
                let l = font.iter().find(|l| l.char == c && l.dots == 0)?;
                for (i, v) in l.ink.iter().enumerate() {
                    let (u, w) = (x + i % l.width, line as i32 - l.top + (i / l.width) as i32);
                    ink[w as usize * SIZE + u] = f32::max(ink[w as usize * SIZE + u], *v);
                }
                x += l.width + 2;
            }
            if beside {
                left = x + 16;
            } else {
                line += 70;
            }
        }
        Some(Margin {
            staff: 0,
            top: 0.0,
            width: SIZE,
            height: SIZE,
            ink,
            spacing: 20.0,
            is_cut: false,
        })
    }

    #[test]
    fn the_outline_tells_the_words() {
        const OTHERS: [[&str; 2]; 15] = [
            ["al", "Fine"],
            ["al", "Coda"],
            ["To", "Coda"],
            ["dal", "segno"],
            ["a", "tempo"],
            ["Solo", "Tutti"],
            ["poco", "rit"],
            ["dolce", "mezzo"],
            ["2", "mal"],
            ["zur", "Strophe"],
            ["Alt", "Sopran"],
            ["bitte", "wenden"],
            ["da", "Fine"],
            ["so", "capo"],
            ["1", "x"],
        ];
        let mut count = 0;
        for font in fonts() {
            for slant in [0.0, 0.2] {
                let font: Vec<Letter> = font.iter().map(|l| slanted(l, slant)).collect();
                for beside in [false, true] {
                    let found = |lines: &[&str]| paper(&font, lines, beside).map(|p| find_words(&p).is_some());
                    if let Some(yes) = found(&["da", "capo"]) {
                        assert!(yes, "slant {slant}, beside {beside}");
                        count += 1;
                    }
                    for words in OTHERS {
                        assert_ne!(found(&words), Some(true), "{words:?}, slant {slant}, beside {beside}");
                    }
                }
            }
        }
        assert!(count > 3, "{count}");
    }
}

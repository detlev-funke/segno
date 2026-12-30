//! Signs and words that tell where to go on after a repetition: segno, coda, "D.C. al Fine" and the like.

use crate::barlines::{Barline, measure_index};
use crate::glyphs;
use crate::letters::{Letter, fonts};
use crate::margin::{Blob, Margin, Picture};
use crate::staff::Staff;
use crate::symbols::CleanStaff;
use crate::systems::System;
use crate::words::{Vocabulary, Words, slanted};
use serde::{Deserialize, Serialize};

/// Where a repetition from the beginning or from the segno ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Until {
    End,
    Fine,
    Coda,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum JumpKind {
    /// Signs at the beginning of a measure
    Segno,
    Coda,
    /// Words at the end of a measure
    ToCoda,
    Fine,
    DaCapo(Until),
    DalSegno(Until),
}

impl JumpKind {
    pub const ALL: [JumpKind; 10] = [
        JumpKind::Segno,
        JumpKind::Coda,
        JumpKind::ToCoda,
        JumpKind::Fine,
        JumpKind::DaCapo(Until::End),
        JumpKind::DaCapo(Until::Fine),
        JumpKind::DaCapo(Until::Coda),
        JumpKind::DalSegno(Until::End),
        JumpKind::DalSegno(Until::Fine),
        JumpKind::DalSegno(Until::Coda),
    ];

    /// Its usual text; the signs have names.
    pub fn text(self) -> &'static str {
        match self {
            JumpKind::Segno => "segno",
            JumpKind::Coda => "coda",
            JumpKind::ToCoda => "To Coda",
            JumpKind::Fine => "Fine",
            JumpKind::DaCapo(Until::End) => "D.C.",
            JumpKind::DaCapo(Until::Fine) => "D.C. al Fine",
            JumpKind::DaCapo(Until::Coda) => "D.C. al Coda",
            JumpKind::DalSegno(Until::End) => "D.S.",
            JumpKind::DalSegno(Until::Fine) => "D.S. al Fine",
            JumpKind::DalSegno(Until::Coda) => "D.S. al Coda",
        }
    }

    pub fn from_text(text: &str) -> Option<JumpKind> {
        Self::ALL.into_iter().find(|k| k.text() == text)
    }

    /// Does it belong to the beginning of a measure?
    pub fn begins(self) -> bool {
        matches!(self, JumpKind::Segno | JumpKind::Coda)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Jump {
    /// The staff below it, or the one above it at the end of a system.
    pub staff: usize,
    pub kind: JumpKind,
    /// Index of the measure within the staff.
    pub measure: usize,
    /// Center on the page, half width and half height.
    pub x: f32,
    pub y: f32,
    pub half_width: f32,
    pub half_height: f32,
    /// Is it below its staff?
    pub below: bool,
    pub score: f32,
    /// Set by hand, see [`crate::corrections`].
    pub manual: bool,
}

impl Jump {
    /// Finds its measure.
    pub(crate) fn assign(&mut self, views: &[CleanStaff], barlines: &[Barline]) {
        let staff = &views[self.staff].staff;
        let s = staff.spacing_at(self.x);
        let (from, to) = (self.x - self.half_width, self.x + self.half_width);
        // A sign can stand a bit before its measure, and words can reach beyond the last barline.
        let x = if self.kind.begins() {
            from + 2.0 * s
        } else {
            from.max(to - 4.0 * s)
        };
        let bars: Vec<f32> = barlines.iter().filter(|b| b.staff == self.staff).map(|b| b.x).collect();
        // Nothing is played behind a barline at the end of the staff.
        let closed = bars.last().is_some_and(|&b| b > staff.x1 - 2.0 * s);
        let last = bars.len() - closed as usize;
        self.measure = measure_index(barlines, self.staff, x).min(last);
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        (x - self.x).abs() <= self.half_width && (y - self.y).abs() <= self.half_height
    }
}

/// Different spellings. Spaces do not matter.
const WORDS: [(&str, JumpKind); 23] = [
    ("Coda", JumpKind::Coda),
    ("CODA", JumpKind::Coda),
    ("ToCoda", JumpKind::ToCoda),
    ("toCoda", JumpKind::ToCoda),
    ("toCODA", JumpKind::ToCoda),
    ("TOCODA", JumpKind::ToCoda),
    ("Fine", JumpKind::Fine),
    ("FINE", JumpKind::Fine),
    ("D.C.", JumpKind::DaCapo(Until::End)),
    ("D.C.alFine", JumpKind::DaCapo(Until::Fine)),
    ("D.C.alCoda", JumpKind::DaCapo(Until::Coda)),
    ("DaCapo", JumpKind::DaCapo(Until::End)),
    ("dacapo", JumpKind::DaCapo(Until::End)),
    ("DaCapoalFine", JumpKind::DaCapo(Until::Fine)),
    ("dacapoalFine", JumpKind::DaCapo(Until::Fine)),
    ("DaCapoalCoda", JumpKind::DaCapo(Until::Coda)),
    ("D.S.", JumpKind::DalSegno(Until::End)),
    ("D.S.alFine", JumpKind::DalSegno(Until::Fine)),
    ("D.S.alCoda", JumpKind::DalSegno(Until::Coda)),
    ("DalSegno", JumpKind::DalSegno(Until::End)),
    ("dalsegno", JumpKind::DalSegno(Until::End)),
    ("DalSegnoalFine", JumpKind::DalSegno(Until::Fine)),
    ("DalSegnoalCoda", JumpKind::DalSegno(Until::Coda)),
];

/// `above` and `below`: the margins of the staves.
/// Other words that look similar.
const OTHERS: [&str; 6] = ["atempo", "Tempo", "rit.", "cresc.", "dim.", "accel."];

pub(crate) fn detect_jumps(above: &[Margin], below: &[Margin], views: &[CleanStaff], systems: &[System]) -> Vec<Jump> {
    let signs = signs();
    // Such words are often slanted.
    let upright = fonts();
    let slant = |a: f32| {
        upright
            .iter()
            .map(move |f| f.iter().map(|l| slanted(l, a)).collect::<Vec<Letter>>())
    };
    let texts = WORDS.iter().map(|&(text, kind)| (text, Some(kind)));
    let texts = texts.chain(OTHERS.map(|text| (text, None)));
    let texts: Vec<(String, Option<JumpKind>)> = texts.map(|(text, kind)| (text.to_string(), kind)).collect();
    let vocabulary = Vocabulary::new([0.0, 0.2].into_iter().flat_map(slant), &texts);
    let staves: Vec<Staff> = views.iter().map(|v| v.staff.clone()).collect();
    let mut out: Vec<Jump> = Vec::new();
    for system in systems {
        let within = above.iter().filter(|m| system.staves.contains(&m.staff));
        let bottom = below.iter().filter(|m| m.staff + 1 == system.staves.end);
        for (m, below) in within.map(|m| (m, false)).chain(bottom.map(|m| (m, true))) {
            // Between the staves of a system, most words are lyrics.
            let is_outside = below || m.staff == system.staves.start;
            // The staves above and below this paper
            let lower = if below { m.staff + 1 } else { m.staff };
            let blobs = m.blobs();
            let signs = blobs.iter().filter(|_| is_outside).filter_map(|b| sign(m, b, &signs));
            let mut own: Vec<(JumpKind, Blob, f32)> = signs.collect();
            // Words on the paper around the signs
            let (short, long) = words(m, &blobs);
            for group in &short {
                if own.iter().any(|(kind, b, _)| kind.begins() && overlap(b, &group.all)) {
                    continue;
                }
                // Such an instruction can also be a part of a longer one.
                let parts = group.abbreviations();
                let texts = is_outside.then_some(Words::clone(group)).into_iter().chain(parts);
                let read = |t: Words| {
                    vocabulary
                        .read(m, &t)
                        .and_then(|(kind, score)| Some((kind?, t.all, score)))
                };
                own.extend({ texts }.find_map(read));
            }
            for pair in long
                .iter()
                .chain(&short)
                .filter(|_| is_outside)
                .flat_map(|w| pairs(w, m.spacing))
            {
                if own.iter().any(|(_, b, _)| overlap(b, &pair.all)) {
                    continue;
                }
                if let Some((Some(JumpKind::ToCoda), score)) = vocabulary.read(m, &pair) {
                    own.push((JumpKind::ToCoda, pair.all, score));
                }
            }
            for (kind, b, score) in joined(own, m.spacing) {
                let (x0, y0) = m.to_page(views, b.x0 as f32, b.y0 as f32);
                let (x1, y1) = m.to_page(views, b.x1 as f32, b.y1 as f32);
                let (x, y) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
                // Signs are always above their measure, words are at the closest staff.
                let distance = |i: usize, step: f32| (y - staves[i].y_at(step, x)).abs() / staves[i].spacing_at(x);
                let from_top = (lower < staves.len()).then(|| distance(lower, -2.0));
                let from_bottom = lower.checked_sub(1).map(|i| distance(i, 2.0));
                let below = match (from_bottom, from_top) {
                    (Some(a), Some(b)) => !kind.begins() && a < b,
                    (_, b) => b.is_none(),
                };
                let staff = if below { lower - 1 } else { lower };
                let new = Jump {
                    staff,
                    kind,
                    measure: 0,
                    x,
                    y,
                    half_width: (x1 - x0) / 2.0,
                    half_height: (y1 - y0) / 2.0,
                    below,
                    score,
                    manual: false,
                };
                // It was also seen from the other staff.
                match out.iter_mut().find(|o| o.contains(x, y)) {
                    Some(o) if o.score < score => *o = new,
                    Some(_) => {}
                    None => out.push(new),
                }
            }
        }
    }
    out
}

fn overlap(a: &Blob, b: &Blob) -> bool {
    a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1
}

/// A sign stands beside the words that name it: "To Coda" with the sign of the coda, or the coda with its name.
fn joined(all: Vec<(JumpKind, Blob, f32)>, s: f32) -> Vec<(JumpKind, Blob, f32)> {
    const GAP: f32 = 6.5;
    let mut out: Vec<(JumpKind, Blob, f32)> = Vec::new();
    let (words, signs): (Vec<_>, Vec<_>) = all.into_iter().partition(|a| !a.0.begins());
    out.extend(words);
    for (kind, b, score) in signs {
        let beside = |o: &&mut (JumpKind, Blob, f32)| {
            let gap = b.x0.max(o.1.x0) as f32 - b.x1.min(o.1.x1) as f32;
            let level = b.y0.max(o.1.y0) < b.y1.min(o.1.y1);
            let same = o.0 == kind || kind == JumpKind::Coda && o.0 == JumpKind::ToCoda;
            same && level && gap < GAP * s
        };
        match out.iter_mut().find(beside) {
            Some(o) => (o.1, o.2) = (o.1.with(b), o.2.max(score)),
            None => out.push((kind, b, score)),
        }
    }
    out.sort_by_key(|a| a.1.x0);
    out
}

/// Pictures of the signs, and of what only looks similar
fn signs() -> [(Option<JumpKind>, Picture); 4] {
    [
        (Some(JumpKind::Segno), Picture::of_rows(&glyphs::SEGNO)),
        (Some(JumpKind::Segno), Picture::of_rows(&glyphs::OLD_SEGNO)),
        (Some(JumpKind::Coda), Picture::of_rows(&glyphs::CODA)),
        // The star where a pedal is released
        (None, Picture::of_rows(&glyphs::RELEASE)),
    ]
}

fn sign(m: &Margin, b: &Blob, signs: &[(Option<JumpKind>, Picture)]) -> Option<(JumpKind, Blob, f32)> {
    const HEIGHT: std::ops::Range<f32> = 1.7..5.0;
    const MIN_LIKENESS: f32 = 0.6;
    if !HEIGHT.contains(&(b.height() / m.spacing)) {
        return None;
    }
    let own = m.picture(b);
    let like = signs
        .iter()
        .filter(|(_, p)| (0.7..1.4).contains(&(own.ratio / p.ratio)));
    let like = like.map(|(kind, p)| (*kind, own.likeness(p)));
    let (kind, score) = like.max_by(|a, b| a.1.total_cmp(&b.1))?;
    (score >= MIN_LIKENESS).then_some((kind?, *b, score))
}

/// Two words in a row that could be "to Coda", in a sentence like "2nd time to Coda"
fn pairs(sentence: &Words, s: f32) -> Vec<Words> {
    /// Smallest space between two words, in staff spacings
    const SPACE: f32 = 0.5;
    let mut letters = sentence.letters.clone();
    letters.sort_by_key(|b| b.x0);
    let words: Vec<&[Blob]> = letters
        .chunk_by(|a, b| (b.x0 as f32 - a.x1 as f32) < SPACE * s)
        .collect();
    let of_length = |w: &&[&[Blob]]| words.len() > 2 && (1..=2).contains(&w[0].len()) && (2..=4).contains(&w[1].len());
    words
        .windows(2)
        .filter(of_length)
        .filter_map(|w| Words::new(&w.concat()))
        .collect()
}

/// Letters beside each other at the same height: those as wide as one of the texts, and longer sentences.
fn words(m: &Margin, blobs: &[Blob]) -> (Vec<Words>, Vec<Words>) {
    /// Sizes in staff spacings
    const HIGHEST: f32 = 3.0;
    const GAP: f32 = 1.3;
    const HEIGHT: std::ops::Range<f32> = 0.8..3.2;
    const WIDTH: std::ops::Range<f32> = 1.5..25.0;
    let s = m.spacing;
    let mut open: Vec<Words> = Vec::new();
    for b in blobs.iter().filter(|b| b.height() < HIGHEST * s && b.width() < 8.0 * s) {
        let near = |o: &&mut Words| {
            let last = o.letters.iter().rev().take(3).fold(*b, |a, l| a.with(*l));
            // Lines can be printed at a slight angle.
            let both = o.all.y1.min(b.y1) as f32 - o.all.y0.max(b.y0) as f32;
            b.x0 as f32 - (o.all.x1 as f32) < GAP * s
                && both > 0.5 * b.height().min(o.all.height())
                && last.height() < HIGHEST * s
        };
        match open.iter_mut().rfind(near) {
            Some(o) => {
                o.all = o.all.with(*b);
                o.letters.push(*b);
            }
            None => open.extend(Words::new(&[*b])),
        }
    }
    open.retain(|o| HEIGHT.contains(&(o.height() / s)) && o.all.width() >= WIDTH.start * s);
    open.into_iter().partition(|o| o.all.width() < WIDTH.end * s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::Drawing;

    #[test]
    fn star_of_the_pedal_is_no_coda() {
        // The signs below the staff that are read with all pictures and without the last one
        let read = |rows: &[&str]| {
            let mut page = Drawing::staff();
            // As thick as on a photo
            for (dx, dy) in (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (dx, dy))) {
                page.letter(rows, (700.0 + dx as f32, 440.0 + dy as f32));
            }
            let views = page.views();
            let below = Margin::below(&page.level(), &views, 0).unwrap();
            let all = signs();
            [&all[..], &all[..3]].map(|signs| {
                let found = below
                    .blobs()
                    .into_iter()
                    .filter_map(|b| sign(&below, &b, signs))
                    .map(|s| s.0);
                found.collect::<Vec<_>>()
            })
        };
        // The other picture is larger.
        let coda: Vec<String> = glyphs::CODA
            .iter()
            .step_by(2)
            .map(|r| r.chars().step_by(2).collect())
            .collect();
        let coda: Vec<&str> = coda.iter().map(|r| r.as_str()).collect();
        assert_eq!(read(&coda), [[JumpKind::Coda], [JumpKind::Coda]]);
        assert_eq!(read(&glyphs::RELEASE), [vec![], vec![JumpKind::Coda]]);
    }

    #[test]
    fn pairs_within_a_sentence() {
        // Letters 10 wide, 2 apart, words 14 apart, at a staff spacing of 20
        let sentence = |lengths: &[usize]| {
            let (mut x, mut letters) = (0, Vec::new());
            for &n in lengths {
                for _ in 0..n {
                    letters.push(Blob {
                        x0: x,
                        x1: x + 10,
                        y0: 0,
                        y1: 20,
                    });
                    x += 12;
                }
                x += 12;
            }
            Words::new(&letters).unwrap()
        };
        let count = |lengths: &[usize]| {
            pairs(&sentence(lengths), 20.0)
                .iter()
                .map(|w| w.letters.len())
                .collect::<Vec<_>>()
        };
        assert_eq!(count(&[3, 5, 3, 2, 4, 2, 3]), [6, 5]);
        // On its own it is read as a whole.
        assert_eq!(count(&[2, 4]), [0; 0]);
        assert_eq!(count(&[6, 7, 5]), [0; 0]);
    }
}

//! Reads the numbers of the verses in front of the lyrics, as in "1. Silent", "(2.) God" and "1.–3. Du": the ink on the left of
//! a syllable is compared with all of them.

use crate::letters::{BOOK_FONTS, Fits, Font, Hit, Letter, Line, Texts, printed, prose_fonts, read_as, stretched};
use crate::lyrics::{Chunk, Piece, Row, Strip, bare};
use crate::reading::is_known;
use crate::symbols::CleanStaff;
use serde::{Deserialize, Serialize};
use std::ops::Range;
use std::sync::LazyLock;

/// The number of a verse, or of several ones, with the center and half the width of its box on the page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VerseNumber {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub half_width: f32,
}

/// Highest number that is looked for
const LAST: usize = 9;

/// Share of the ink that a number has to explain. Other words explain up to 0.4 of it.
const CLEAR: f32 = 0.49;
const WITHIN_LINE: f32 = 0.56;
/// How well each of its characters has to fit
const PART: f32 = 0.2;

/// All numbers that can stand in front of a syllable. A single one always has a period or brackets, because the numbers of
/// measures and fingers have none.
fn texts() -> Vec<String> {
    let mut out = Vec::new();
    for n in 1..=LAST {
        out.extend([format!("{n}."), format!("({n}.)"), format!("({n})")]);
        for m in n + 1..=LAST {
            for dash in ['–', '-'] {
                out.extend([
                    format!("{n}.{dash}{m}."),
                    format!("{n}{dash}{m}."),
                    format!("({n}.{dash}{m}.)"),
                ]);
            }
        }
        if n < LAST {
            let m = n + 1;
            out.extend(['/', ',', '+'].map(|c| format!("{n}.{c}{m}.")));
        }
    }
    out
}

/// Does ink belong to a line of text, and not to the ones above and below it? The top of a digit can be torn off.
fn is_level(p: &Piece, baseline: f32, x: f32) -> bool {
    let above = |y: usize| (baseline - y as f32) / x;
    (0.1..2.4).contains(&above(p.y0)) && (-0.9..1.25).contains(&above(p.y1))
}

/// Ends of the ink on the left of a word that can be its number
fn before(strip: &Strip, (baseline, x): (f32, f32), chunks: &[Chunk], k: usize) -> Option<(f32, f32)> {
    /// Largest gaps to the word and within the number, also with a pale dash, and smallest one in front of it, in x-heights
    const TO_WORD: f32 = 3.6;
    const WITHIN: f32 = 0.7;
    const DASH: f32 = 1.5;
    const FREE: f32 = 1.0;
    const WIDEST: f32 = 6.0;
    /// Score of a word that is certainly none. Digits look like letters only vaguely.
    const SURE: f32 = 0.35;
    let c = &chunks[k];
    let mut all: Vec<&Piece> = strip.pieces.iter().filter(|p| is_level(p, baseline, x)).collect();
    all.retain(|p| p.x1 as f32 <= c.x0 + 1.0 && !c.pieces.contains(&p.id));
    all.sort_by_key(|p| std::cmp::Reverse(p.x1));
    let mut ends: Option<(f32, f32)> = None;
    for p in all {
        let (x0, x1) = (p.x0 as f32, p.x1 as f32);
        let Some(e) = &mut ends else {
            if c.x0 - x1 > TO_WORD * x {
                return None;
            }
            ends = Some((x0, x1));
            continue;
        };
        let gap = (e.0 - x1) / x;
        if gap > WITHIN && !(gap < DASH && has_dash(strip, x1, e.0, baseline, x)) {
            if gap < FREE {
                return None;
            }
            break;
        }
        e.0 = e.0.min(x0);
        if e.1 - e.0 > WIDEST * x {
            return None;
        }
    }
    let is_word = |o: &Chunk| {
        let letters = o.text.chars().filter(|c| c.is_alphabetic()).count();
        letters > 1 && o.score > SURE && is_known(&bare(&o.text).to_lowercase())
    };
    let within = |o: &&Chunk| ends.is_some_and(|e| o.x0 < e.1 && o.x1 > e.0);
    ends.filter(|_| !chunks[..k].iter().filter(within).any(is_word))
}

/// The end of a pale period behind `x0` that belongs to no piece
fn pale_period(strip: &Strip, x0: f32, before: f32, baseline: f32, x: f32) -> Option<f32> {
    const PALE: f32 = 0.2;
    const NEAR: f32 = 0.6;
    const WIDEST: f32 = 0.4;
    let rows = (baseline - 0.3 * x).max(0.0) as usize..((baseline + 0.1 * x).max(0.0) as usize).min(strip.height);
    let end = (x0 + (NEAR + WIDEST) * x).min(before - 0.2 * x).max(x0) as usize;
    let dark = |c: &usize| rows.clone().any(|y| strip.ink[y * strip.width + c] > PALE);
    let first = (x0 as usize + 1..end).find(dark)?;
    let last = (first..end).take_while(dark).last()?;
    let fits = (first as f32 - x0) < NEAR * x && ((last - first) as f32) < WIDEST * x;
    fits.then_some(last as f32 + 1.0)
}

/// The same if it is so close to the word that both are one: a digit and a period, before other letters
fn within(strip: &Strip, c: &Chunk, baseline: f32, x: f32) -> Option<(f32, f32)> {
    const SMALL: f32 = 0.4;
    let mut own: Vec<&Piece> = strip.pieces.iter().filter(|p| c.pieces.contains(&p.id)).collect();
    own.sort_by_key(|p| p.x0);
    let is_period = |p: &Piece| {
        let low = (baseline - p.y0 as f32) < SMALL * x && baseline - p.y1 as f32 > -SMALL * x;
        low && p.width() < SMALL * x && p.height() < SMALL * x
    };
    let behind = own.iter().skip(2).any(|p| p.height() > 0.8 * x);
    let digit = own.first().is_some_and(|p| p.height() > 0.8 * x && p.width() < x);
    (digit && behind && is_period(own[1])).then(|| (own[0].x0 as f32, own[1].x1 as f32))
}

/// Is there a dash between two columns, also a pale one that belongs to no piece?
fn has_dash(strip: &Strip, x0: f32, x1: f32, baseline: f32, x: f32) -> bool {
    const PALE: f32 = 0.2;
    let rows = (baseline - 0.8 * x).max(0.0) as usize..((baseline - 0.2 * x).max(0.0) as usize).min(strip.height);
    let columns = x0 as usize..(x1 as usize).min(strip.width);
    let dark = |c: &usize| rows.clone().any(|y| strip.ink[y * strip.width + c] > PALE);
    2 * columns.clone().filter(dark).count() > columns.len()
}

/// Number of the font, width, edge and thickness of its letters, see [`printed`], and their size
pub(crate) type Print = (usize, f32, f32, f32, f32);

/// The fonts with only the characters of the numbers
static FONTS: LazyLock<Vec<Vec<Letter>>> = LazyLock::new(|| {
    let mut all = prose_fonts();
    all.truncate(BOOK_FONTS);
    all.iter_mut()
        .for_each(|f| f.retain(|l| "0123456789.,()–-+/".contains(l.char)));
    all
});

/// Ink that can be a number
struct Place {
    row: usize,
    chunk: usize,
    ends: (f32, f32),
    /// See [`Place::can_be_number`]
    shaped: bool,
    /// Its left end is as high as a digit.
    high: bool,
}

/// Ink of the pieces of one line of text
struct Ink<'a> {
    strip: &'a Strip,
    ids: Vec<u32>,
    baseline: f32,
    x: f32,
}

impl Ink<'_> {
    fn new(strip: &Strip, (x0, x1): (f32, f32), baseline: f32, x: f32) -> Ink<'_> {
        let own = |p: &&Piece| p.x0 as f32 >= x0 && p.x1 as f32 <= x1 && is_level(p, baseline, x);
        let ids = strip.pieces.iter().filter(own).map(|p| p.id).collect();
        Ink {
            strip,
            ids,
            baseline,
            x,
        }
    }

    /// Is there ink in a column that is so far above the baseline at least?
    fn is_above(&self, column: usize, above: f32) -> bool {
        const TOP: f32 = 1.8;
        const DARK: f32 = 0.45;
        let row = |above: f32| (self.baseline - above * self.x).max(0.0) as usize;
        (row(TOP)..row(above)).any(|y| {
            let i = y * self.strip.width + column;
            self.strip.ink[i] > DARK && self.ids.contains(&self.strip.owner[i])
        })
    }

    /// Is there ink between two columns that is higher than small letters?
    fn is_high(&self, x0: f32, x1: f32) -> bool {
        const HIGH: f32 = 1.12;
        let mut columns = x0.max(0.0) as usize..(x1 as usize).min(self.strip.width);
        columns.any(|c| self.is_above(c, HIGH))
    }
}

impl Place {
    /// Digits are higher than an "a" or "o", and above a period there is nothing, unlike at the right end of an "I".
    fn can_be_number(&self, ink: &Ink) -> bool {
        const PERIOD: f32 = 0.16;
        const ABOVE: f32 = 0.5;
        const DIGIT: f32 = 0.6;
        let (x0, x1) = (self.ends.0 as usize, self.ends.1 as usize);
        let Some(end) = (x0..x1).rev().find(|&c| ink.is_above(c, ABOVE)) else {
            return false;
        };
        let digit = end as f32 + 1.0 - DIGIT * ink.x;
        (x1 - 1 - end) as f32 >= PERIOD * ink.x && ink.is_high(digit.max(self.ends.0), end as f32 + 1.0)
    }

    /// `x`: height of the small letters, and that of the letters of the number
    fn line(&self, strips: &[Strip], rows: &[Row], (x, size): (f32, f32)) -> Line {
        const MARGIN: f32 = 0.35;
        let r = &rows[self.row];
        let (strip, (x0, x1)) = (&strips[r.strip], self.ends);
        let baseline = r.baseline + r.chunks[self.chunk].dy;
        let ink = Ink::new(strip, self.ends, baseline, x);
        let mut line = strip.line(&ink.ids, x0 - MARGIN * x, x1 + MARGIN * x, baseline, size * x);
        // With the gray between the pieces, because thin digits are torn easily
        line.ink.clone_from(&line.faint);
        line.sharpen();
        line
    }
}

/// All numbers, and the most frequent ones, which show the font
static TEXTS: LazyLock<Vec<String>> = LazyLock::new(texts);
static SOME: LazyLock<Vec<String>> = LazyLock::new(|| {
    let frequent = |t: &&String| {
        t.starts_with("1.–")
            || t.as_str() == "1./2."
            || t.ends_with('.') && t.len() < 4
            || t.ends_with(".)") && t.len() < 6
    };
    texts().iter().filter(frequent).cloned().collect()
});

/// The numbers that fit best, each with the share of the ink that it explains
fn read(lines: &[Line], (font, width, edge, bold, _): Print, texts: &[String]) -> Vec<(f32, String)> {
    let font = Font::without_prices(printed(&stretched(&FONTS[font], width), edge, bold));
    let index = |c: char| font.letters.iter().position(|l| l.char == c);
    let all = texts.iter().filter_map(|t| t.chars().map(index).collect()).collect();
    let all = Texts::new(all);
    let one = |line: &Line, dy: i32| {
        let (fits, energy) = (Fits::new(line, &font, dy), line.energy());
        let (gain, hits) = read_as(line, &font, &fits, &all, None, 1, 0.2 * energy).pop()?;
        // An "I" is no "1." without the period. Dashes can be pale and have any length.
        let is_there = |h: &Hit| {
            let letter = &font.letters[h.letter];
            "–-".contains(letter.char) || h.gain > PART * letter.energy()
        };
        if !hits.iter().all(is_there) {
            return None;
        }
        let text = hits.iter().map(|h| font.letters[h.letter].char).collect();
        Some((gain / energy, text))
    };
    let best = |line: &Line| {
        let all = (-1..=1).filter_map(|dy| one(line, dy));
        all.max_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or_default()
    };
    lines.iter().map(best).collect()
}

/// Which font explains the most ink in the numbers, if there are any
fn find_print(strips: &[Strip], rows: &[Row], places: &[&Place], x: f32) -> Option<Print> {
    const SAMPLES: usize = 8;
    /// Smallest width of a number
    const NARROW: f32 = 0.7;
    /// Share of the ink that counts
    const LITTLE: f32 = 0.3;
    /// So many fonts are compared in all widths and sizes.
    const GOOD: usize = 3;
    const WIDTHS: [f32; 4] = [0.72, 0.82, 0.92, 1.03];
    const EDGES: [(f32, f32); 3] = [(0.4, 1.0), (1.4, 1.6), (0.8, 2.2)];
    /// The digits can be smaller or larger than those of the font, compared with the small letters.
    const SIZES: [f32; 5] = [0.76, 0.84, 0.92, 1.0, 1.1];
    let mut sample = places.to_vec();
    sample.retain(|p| p.high && p.ends.1 - p.ends.0 > NARROW * x);
    // Most lines begin with them.
    sample.sort_by_key(|p| p.chunk);
    sample.truncate(SAMPLES);
    let lines = SIZES.map(|size| -> Vec<Line> { sample.iter().map(|p| p.line(strips, rows, (x, size))).collect() });
    let one = |(font, width, edge, size): (usize, usize, usize, usize)| {
        let print = (font, WIDTHS[width], EDGES[edge].0, EDGES[edge].1, SIZES[size]);
        let read = read(&lines[size], print, &SOME);
        (read.iter().map(|r| (r.0 - LITTLE).max(0.0)).sum::<f32>(), print)
    };
    let better = |a: &(f32, Print), b: &(f32, Print)| a.0.total_cmp(&b.0);
    // First a few looks of all fonts
    let few = |font: usize| {
        let all = [(1, 0, 1), (1, 1, 1), (2, 0, 2), (1, 0, 3), (2, 2, 4), (3, 2, 4)]
            .map(|(width, edge, size)| one((font, width, edge, size)));
        all.into_iter().max_by(better)
    };
    let mut fonts: Vec<(f32, Print)> = (0..FONTS.len()).filter_map(few).filter(|f| f.0 > 0.0).collect();
    fonts.sort_by(|a, b| better(b, a));
    fonts.truncate(GOOD);
    let all = fonts
        .iter()
        .flat_map(|f| (0..60).map(|i| (f.1.0, i % 4, i / 4 % 3, i / 12)));
    all.map(one).max_by(better).map(|best| best.1)
}

/// Numbers of two verses right below each other that follow each other prove each other, even if both are blurred.
/// `found`: the share of the ink that they explain, and the numbers
fn in_sequence(places: &[Place], found: &[(f32, String)], rows: &[Row], x: f32) -> Vec<usize> {
    const LEAST: f32 = 0.2;
    const BOTH: f32 = 0.6;
    let fits = |&i: &usize| places[i].shaped && found[i].0 >= LEAST;
    let all: Vec<usize> = (0..places.len()).filter(fits).collect();
    let follows = |i: usize, j: usize| {
        let next = next_number(&places[i], &places[j], &found[j].1, rows, x);
        found[i].0 + found[j].0 >= BOTH && next.as_ref() == Some(&found[i].1)
    };
    let proved = |i: &usize| all.iter().any(|&j| *i != j && follows(*i, j));
    all.iter().copied().filter(proved).collect()
}

/// The number at `own` if there is the certain one `text` at `other`, right above or below it. All verses have one then.
fn next_number(own: &Place, other: &Place, text: &str, rows: &[Row], x: f32) -> Option<String> {
    const ALIGNED: f32 = 0.35;
    const LINES: Range<f32> = 0.9..2.6;
    let level = |p: &Place| rows[p.row].baseline + rows[p.row].chunks[p.chunk].dy;
    let below = (level(own) - level(other)) / x;
    let wide = |p: &Place| p.ends.1 - p.ends.0;
    let alike = (own.ends.0 - other.ends.0).abs() < ALIGNED * x && wide(own) < wide(other) + ALIGNED * x;
    if rows[own.row].strip != rows[other.row].strip || !alike || !own.high || !LINES.contains(&below.abs()) {
        return None;
    }
    let digit = text.find(|c: char| c.is_ascii_digit())?;
    let rest = &text[digit + 1..];
    let n: usize = text[digit..=digit].parse().ok()?;
    let n = if below > 0.0 { n + 1 } else { n - 1 };
    let single = !rest.contains(|c: char| c.is_ascii_digit());
    (single && (1..=LAST).contains(&n)).then(|| format!("{}{n}{rest}", &text[..digit]))
}

/// Finds the numbers in front of all words and removes them from the words. `x`: height of the small letters, `print`: from
/// other lines of the page
pub(crate) fn find(strips: &[Strip], views: &[CleanStaff], rows: &mut [Row], x: f32, print: &mut Option<Print>) {
    /// Width of a digit with its period, at most
    const SHORT: f32 = 2.2;
    let place = |row: usize, r: &Row, chunk: usize| {
        let c = &r.chunks[chunk];
        let (strip, baseline) = (&strips[r.strip], r.baseline + c.dy);
        let own = || within(strip, c, baseline, x);
        let mut ends = own().or_else(|| before(strip, (baseline, x), &r.chunks, chunk))?;
        ends.1 = pale_period(strip, ends.1, c.x0, baseline, x).unwrap_or(ends.1);
        let ink = Ink::new(strip, ends, baseline, x);
        let mut place = Place {
            row,
            chunk,
            ends,
            shaped: false,
            high: ink.is_high(ends.0, ends.0 + 0.6 * x),
        };
        place.shaped = place.can_be_number(&ink);
        (ends.1 - ends.0 > 0.35 * x).then_some(place)
    };
    let all = rows.iter().enumerate();
    let places: Vec<Place> = all
        .flat_map(|(i, r)| (0..r.chunks.len()).filter_map(move |k| place(i, r, k)))
        .collect();
    if places.is_empty() {
        return;
    }
    *print = print.or_else(|| find_print(strips, rows, &places.iter().collect::<Vec<_>>(), x));
    let numbers = |places: &[&Place], print: Print| {
        let lines: Vec<Line> = places.iter().map(|p| p.line(strips, rows, (x, print.4))).collect();
        read(&lines, print, &TEXTS)
    };
    let clear = |p: &Place, (share, text): &(f32, String)| {
        let first = rows[p.row].chunks.iter().all(|c| c.x0 >= p.ends.0 - 1.0);
        (p.shaped || text.starts_with('(')) && *share >= if first { CLEAR } else { WITHIN_LINE }
    };
    let mut found = match *print {
        Some(print) => numbers(&places.iter().collect::<Vec<_>>(), print),
        None => vec![Default::default(); places.len()],
    };
    // Those in front of the first verse can have another font than those in the text below.
    let others = |i: &usize| {
        let p = &places[*i];
        p.shaped && p.ends.1 - p.ends.0 < SHORT * x && !clear(p, &found[*i])
    };
    let others: Vec<usize> = (0..places.len()).filter(others).collect();
    let left: Vec<&Place> = others.iter().map(|&i| &places[i]).collect();
    if let Some(print) = find_print(strips, rows, &left, x) {
        others
            .into_iter()
            .zip(numbers(&left, print))
            .for_each(|(i, f)| found[i] = f);
    }
    let mut clear: Vec<bool> = places.iter().zip(&found).map(|(p, f)| clear(p, f)).collect();
    for i in in_sequence(&places, &found, rows, x) {
        clear[i] = true;
    }
    while let Some((i, text)) = (0..places.len()).filter(|&i| !clear[i]).find_map(|i| {
        let beside = |j: usize| next_number(&places[i], &places[j], &found[j].1, rows, x);
        Some((i, (0..places.len()).filter(|&j| clear[j]).find_map(beside)?))
    }) {
        found[i].1 = text;
        clear[i] = true;
    }
    let mut taken: Vec<(usize, f32, f32)> = Vec::new();
    for ((p, (_, text)), clear) in places.iter().zip(found).zip(clear) {
        if !clear {
            continue;
        }
        let r = &mut rows[p.row];
        let (strip, c) = (&strips[r.strip], &mut r.chunks[p.chunk]);
        let view = &views[strip.staff];
        let (x0, x1) = p.ends;
        let middle = strip.top + r.baseline + c.dy - 0.6 * x;
        let (x, y) = view.geometry.to_page((x0 + x1) / 2.0, middle);
        let half_width = (x1 - x0) / 2.0 * view.staff.spacing_at(x) / view.spacing;
        c.number = Some(VerseNumber { text, x, y, half_width });
        // The number was a part of the word.
        if c.x0 < x1 {
            let own = |p: &&Piece| p.x1 as f32 <= x1 && c.pieces.contains(&p.id);
            let own: Vec<u32> = strip.pieces.iter().filter(own).map(|p| p.id).collect();
            c.pieces.retain(|id| !own.contains(id));
            let rest = strip.pieces.iter().filter(|p| c.pieces.contains(&p.id));
            c.x0 = rest.map(|p| p.x0 as f32).fold(c.x1, f32::min);
        }
        taken.push((p.row, x0, x1));
    }
    for (row, x0, x1) in taken {
        let inside = |c: &Chunk| c.x0 > x0 - 1.0 && c.x1 < x1 + 1.0;
        rows[row].chunks.retain(|c| !inside(c));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::tests::{chunk, typeset};

    /// Reads the numbers in front of the last word of a line, and tells which words are left.
    fn numbers(text: &str) -> (Option<String>, usize) {
        const X: f32 = 18.0;
        // One that has dashes
        const FONT: usize = 8;
        let strip = typeset(&[(text, 100, 100, FONT)]);
        // Where the text ends after each word
        let end = |t: &str| {
            typeset(&[(t, 100, 100, FONT)])
                .pieces
                .iter()
                .map(|p| p.x1)
                .max()
                .unwrap_or(0)
        };
        let mut from = 0;
        let mut chunks = Vec::new();
        for (i, _) in format!("{text} ")
            .match_indices(' ')
            .filter(|m| !text[..m.0].ends_with(' '))
        {
            let to = end(&text[..i]);
            let own: Vec<&Piece> = strip.pieces.iter().filter(|p| p.x0 >= from && p.x1 <= to).collect();
            let word = text[..i].split(' ').next_back().unwrap();
            chunks.push(Chunk {
                pieces: own.iter().map(|p| p.id).collect(),
                ..chunk(word, own.iter().map(|p| p.x0).min().unwrap() as f32, to as f32)
            });
            from = to;
        }
        let row = Row {
            strip: 0,
            baseline: 100.0,
            own: None,
            chunks,
        };
        let (mut rows, views) = ([row], crate::drawing::Drawing::staff().views());
        find(&[strip], &views, &mut rows, X, &mut None);
        let left = &rows[0].chunks;
        (
            left.last().and_then(|c| Some(c.number.as_ref()?.text.clone())),
            left.len(),
        )
    }

    #[test]
    fn numbers_stand_in_front_of_words() {
        for number in ["1.", "2.", "3.", "4.", "5.", "8.", "(2.)", "(3.)", "1.–3."] {
            assert_eq!(
                numbers(&format!("{number} God")),
                (Some(number.to_string()), 1),
                "{number}"
            );
        }
        // Within a line, behind the end of another verse
        assert_eq!(numbers("Lord.     3. God"), (Some("3.".to_string()), 2));
    }

    #[test]
    fn words_and_bare_numbers_are_no_numbers_of_verses() {
        // The number of a measure has no period.
        for text in [
            "so God", "lo. God", "I God", "ah, God", "12 God", "a God", "A God", "la! God",
        ] {
            assert_eq!(numbers(text), (None, 2), "{text}");
        }
    }

    #[test]
    fn numbers_above_and_below_each_other() {
        // Left end, baseline, height of the left end, and what is certain above it
        let next = |x0: f32, baseline: f32, high: bool, text: &str| {
            let row = |baseline: f32| Row {
                strip: 0,
                baseline,
                own: None,
                chunks: vec![chunk("God", 200.0, 240.0)],
            };
            let place = |row: usize, x0: f32, high: bool| Place {
                row,
                chunk: 0,
                ends: (x0, x0 + 25.0),
                shaped: true,
                high,
            };
            let rows = [row(100.0), row(baseline)];
            next_number(&place(1, x0, high), &place(0, 150.0, true), text, &rows, 20.0)
        };
        let number = |t: &str| Some(t.to_string());
        assert_eq!(next(152.0, 135.0, true, "1."), number("2."));
        assert_eq!(next(152.0, 65.0, true, "(3.)"), number("(2.)"));
        // Nothing comes before the first verse, and nothing next to a range.
        assert_eq!(next(152.0, 65.0, true, "1."), None);
        assert_eq!(next(152.0, 135.0, true, "1.–3."), None);
        // Farther to the right, two lines below, no digit
        assert_eq!(next(165.0, 135.0, true, "1."), None);
        assert_eq!(next(152.0, 170.0, true, "1."), None);
        assert_eq!(next(152.0, 135.0, false, "1."), None);
    }

    #[test]
    fn pale_periods_and_numbers_that_touch_words() {
        let mut strip = typeset(&[("1. God", 100, 100, 8)]);
        let mut all = strip.pieces.clone();
        all.sort_by_key(|p| p.x0);
        let ends = (all[0].x0 as f32, all[1].x1 as f32);
        let word = |pieces: &[Piece]| Chunk {
            pieces: pieces.iter().map(|p| p.id).collect(),
            ..chunk("God", pieces[0].x0 as f32, all[all.len() - 1].x1 as f32)
        };
        assert_eq!(within(&strip, &word(&all), 100.0, 18.0), Some(ends));
        assert_eq!(within(&strip, &word(&all[2..]), 100.0, 18.0), None);
        // The period alone, as pale ink
        let next = all[2].x0 as f32;
        let digit = all[0].x1 as f32;
        let end = pale_period(&strip, digit, next, 100.0, 18.0).unwrap();
        assert!((end - ends.1).abs() <= 1.0, "{end} {ends:?}");
        for y in 0..strip.height {
            strip.ink[y * strip.width + all[1].x0 - 2..][..all[1].x1 - all[1].x0 + 4].fill(0.1);
        }
        assert_eq!(pale_period(&strip, digit, next, 100.0, 18.0), None);
    }

    #[test]
    fn blurred_numbers_that_follow_each_other() {
        // Both numbers with the share of the ink that they explain, and the left end of the second one
        let proved = |first: (f32, &str), second: (f32, &str), x0: f32, shaped: bool| {
            let row = |baseline: f32| Row {
                strip: 0,
                baseline,
                own: None,
                chunks: vec![chunk("God", 200.0, 240.0)],
            };
            let place = |row: usize, x0: f32, shaped: bool| Place {
                row,
                chunk: 0,
                ends: (x0, x0 + 25.0),
                shaped,
                high: true,
            };
            let places = [place(0, 150.0, true), place(1, x0, shaped)];
            let found = [first, second].map(|(share, text)| (share, text.to_string()));
            in_sequence(&places, &found, &[row(100.0), row(135.0)], 20.0)
        };
        assert_eq!(proved((0.44, "1."), (0.25, "2."), 152.0, true), [0, 1]);
        // Another number, too blurred, farther to the right, and no digit
        assert_eq!(proved((0.44, "1."), (0.25, "7."), 152.0, true), []);
        assert_eq!(proved((0.3, "1."), (0.25, "2."), 152.0, true), []);
        assert_eq!(proved((0.48, "1."), (0.15, "2."), 152.0, true), []);
        assert_eq!(proved((0.44, "1."), (0.25, "2."), 165.0, true), []);
        assert_eq!(proved((0.44, "1."), (0.25, "2."), 152.0, false), []);
    }

    #[test]
    fn known_words_are_no_numbers() {
        let strip = typeset(&[("2. God", 100, 100, 8)]);
        let mut pieces = strip.pieces.clone();
        pieces.sort_by_key(|p| p.x0);
        let (x0, x1, next) = (pieces[0].x0 as f32, pieces[1].x1 as f32, pieces[2].x0 as f32);
        let ends = |text: &str, score: f32| {
            let first = Chunk {
                score,
                ..chunk(text, x0, x1)
            };
            before(&strip, (100.0, 18.0), &[first, chunk("God", next, next + 40.0)], 1)
        };
        assert_eq!(ends("la,", 0.6), None);
        assert_eq!(ends("la,", 0.1), Some((x0, x1)));
        assert_eq!(ends("lz,", 0.6), Some((x0, x1)));
    }

    #[test]
    fn shape_of_numbers() {
        let shaped = |text: &str| {
            let strip = typeset(&[(text, 100, 100, 8)]);
            let x1 = strip.pieces.iter().map(|p| p.x1).max().unwrap();
            let place = Place {
                row: 0,
                chunk: 0,
                ends: (100.0, x1 as f32),
                shaped: false,
                high: true,
            };
            place.can_be_number(&Ink::new(&strip, place.ends, 100.0, 18.0))
        };
        assert_eq!(["1.", "2.", "4.", "1.–3."].map(shaped), [true; 4]);
        // No period, or a small letter in front of it
        assert_eq!(["I", "la", "a.", "lo."].map(shaped), [false; 4]);
    }
}

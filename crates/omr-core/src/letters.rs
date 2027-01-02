//! Reads printed text without ML: a line is explained as a row of letter shapes from free book fonts, so that as little
//! ink as possible remains unexplained. The shapes adapt to the letters of the page.

use crate::strokes::odd_strokes;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::LazyLock;

/// Shape of a letter: gray image of its ink, 0..1.
#[derive(Clone, Debug)]
pub struct Letter {
    pub char: char,
    /// Height of the top row above the baseline, in pixels.
    pub top: i32,
    pub width: usize,
    pub height: usize,
    pub ink: Vec<f32>,
    pub font: u8,
    /// Only for the beginning of a line, see [`Shapes`].
    pub initial: bool,
    /// Which place of the dots of an umlaut it has, 0 for that in the font.
    pub(crate) dots: u8,
}

impl Letter {
    /// `top`: height of the first row above the baseline.
    pub(crate) fn new(char: char, top: i32, width: usize, ink: Vec<f32>) -> Letter {
        Letter {
            char,
            top,
            width,
            height: ink.len() / width.max(1),
            ink,
            font: 0,
            initial: false,
            dots: 0,
        }
    }

    pub(crate) fn energy(&self) -> f32 {
        self.ink.iter().map(|v| v * v).sum()
    }

    /// Smaller or larger, `raised` above the baseline (in pixels).
    pub(crate) fn resized(&self, factor: f32, raised: f32) -> Letter {
        let from = self.top as f32 * factor + raised;
        let top = from.ceil() as i32;
        let bottom = ((self.top - self.height as i32) as f32 * factor + raised).floor() as i32;
        let height = (top - bottom).max(1) as usize;
        let narrow = self.stretched(factor);
        let column = |x: usize| {
            (0..self.height)
                .map(|y| narrow.ink[y * narrow.width + x])
                .collect::<Vec<_>>()
        };
        let columns: Vec<Vec<f32>> = (0..narrow.width).map(column).collect();
        let mut ink = Vec::with_capacity(narrow.width * height);
        for y in 0..height {
            // The rows of the original that this row covers
            let start = (y as f32 - (top as f32 - from)) / factor;
            let end = start + 1.0 / factor;
            let (a, b) = (start.max(0.0), end.min(self.height as f32));
            ink.extend(
                columns
                    .iter()
                    .map(|c| if b > a { mean(c, a, b) * (b - a) * factor } else { 0.0 }),
            );
        }
        Letter {
            char: self.char,
            top,
            width: narrow.width,
            height,
            ink,
            ..self.clone()
        }
    }

    /// How much ink of the line it explains at the column `x` if it can be a bit lighter or darker, `raised` above its
    /// place. `energy`: its own, see [`Letter::energy`]
    pub(crate) fn explains(&self, energy: f32, line: &Line, x: usize, raised: i32) -> f32 {
        let first = line.baseline + line.dy - self.top - raised;
        let n = self.width.min(line.width - x);
        let rows = self.ink.chunks(self.width).zip(first..);
        let inside = rows.filter(|r| (0..line.height as i32).contains(&r.1));
        let one = |(own, y): (&[f32], i32)| dot(&own[..n], &line.ink[y as usize * line.width + x..][..n]);
        let shared: f32 = inside.map(one).sum();
        let dark = (shared / energy.max(0.01)).clamp(DARK.0, DARK.1);
        dark * (2.0 * shared - dark * energy)
    }

    /// Share of the ink above the small letters.
    fn upper(&self) -> f32 {
        let above = (self.top - X_HEIGHT as i32 - 2).max(0) as usize * self.width;
        let sum = |ink: &[f32]| ink.iter().map(|v| v.max(0.0)).sum::<f32>();
        sum(&self.ink[..above.min(self.ink.len())]) / sum(&self.ink).max(0.01)
    }

    /// Wider or narrower, with the same height.
    pub(crate) fn stretched(&self, factor: f32) -> Letter {
        let width = ((self.width as f32 * factor).round() as usize).max(1);
        let step = self.width as f32 / width as f32;
        let mut ink = Vec::with_capacity(width * self.height);
        for row in self.ink.chunks(self.width) {
            ink.extend((0..width).map(|x| mean(row, x as f32 * step, (x + 1) as f32 * step)));
        }
        Letter {
            width,
            ink,
            ..self.clone()
        }
    }
}

/// Sum of the products, in lanes that a processor computes together
pub(crate) fn dot(a: &[f32], b: &[f32]) -> f32 {
    const LANES: usize = 8;
    let mut sums = [0.0f32; LANES];
    let ((p, p_rest), (q, q_rest)) = (a.as_chunks::<LANES>(), b.as_chunks::<LANES>());
    let rest: f32 = p_rest.iter().zip(q_rest).map(|r| r.0 * r.1).sum();
    for (p, q) in p.iter().zip(q) {
        for (sum, (p, q)) in sums.iter_mut().zip(p.iter().zip(q)) {
            *sum += p * q;
        }
    }
    sums.iter().sum::<f32>() + rest
}

/// Mean of the values between two positions.
fn mean(values: &[f32], from: f32, to: f32) -> f32 {
    let inside = |(k, v): (usize, &f32)| v * (to.min(k as f32 + 1.0) - from.max(k as f32));
    let covered = values.iter().enumerate().take(to.ceil() as usize).skip(from as usize);
    let sum: f32 = covered.map(inside).sum();
    sum / (to - from)
}

/// x-height of all shapes in pixels.
pub const X_HEIGHT: f32 = 12.0;

/// The built-in shapes, one list per font.
pub fn fonts() -> Vec<Vec<Letter>> {
    // Written by tools/testdata/letters.mjs, which describes the format.
    decode(include_bytes!("letters.bin"))
}

/// So many of [`prose_fonts`] are not bold: those of [`fonts`], one without serifs that looks more written, and wide italics
pub(crate) const BOOK_FONTS: usize = 10;

/// The same with characters that only occur in texts that are not sung.
pub(crate) fn prose_fonts() -> Vec<Vec<Letter>> {
    let mut out = fonts();
    let marks = decode(include_bytes!("mark_letters.bin"));
    out.iter_mut().zip(marks).for_each(|(own, marks)| own.extend(marks));
    let count = out.len();
    // Without the last one, see [`old_italic`]
    let mut more = more_fonts();
    more.pop();
    out.extend(more.into_iter().skip(count));
    out
}

/// Small letters of other languages in the same fonts. They are only tried in words that were read already: among all letters, they
/// would often win against a similar one with a speck above it.
pub(crate) fn accents() -> Vec<Vec<Letter>> {
    decode(include_bytes!("accent_letters.bin"))
}

fn more_fonts() -> Vec<Vec<Letter>> {
    decode(include_bytes!("prose_letters.bin"))
}

/// A font that is only tried for titles, because few are printed like that. It comes behind those of [`prose_fonts`].
pub(crate) fn title_font() -> Vec<Letter> {
    decode(include_bytes!("title_letters.bin")).pop().unwrap_or_default()
}

/// Italics as in old engravings, whose "w" has a closed bowl. They are only for directions: compared with whole texts, their
/// thin strokes look like the marks of other fonts.
pub(crate) fn old_italic() -> Vec<Letter> {
    more_fonts().pop().unwrap_or_default()
}

/// The same for chord symbols, with other fonts and characters.
pub(crate) fn chord_fonts() -> Vec<Vec<Letter>> {
    decode(include_bytes!("chord_letters.bin"))
}

fn decode(data: &[u8]) -> Vec<Vec<Letter>> {
    assert_eq!(data[0] as f32, X_HEIGHT);
    let mut out = vec![Vec::new(); data[1] as usize];
    let mut i = 2;
    while i < data.len() {
        let head = &data[i..i + 6];
        let (width, height) = (head[2] as usize, head[3] as usize);
        let code = u16::from_le_bytes([head[4], head[5]]);
        i += 6;
        let pixel = |k: usize| (data[i + k / 2] >> (4 * (k % 2)) & 15) as f32 / 15.0;
        out[head[0] as usize].push(Letter {
            char: char::from_u32(code as u32).expect("valid letter"),
            top: head[1] as i8 as i32,
            width,
            height,
            ink: (0..width * height).map(pixel).collect(),
            font: head[0],
            initial: false,
            dots: 0,
        });
        i += (width * height).div_ceil(2);
    }
    out
}

/// Piece of a text line, scaled to [`X_HEIGHT`].
#[derive(Clone, Debug)]
pub struct Line {
    pub width: usize,
    pub height: usize,
    /// Row of the baseline.
    pub baseline: i32,
    /// Correction of the baseline, see [`read_level`].
    pub dy: i32,
    pub ink: Vec<f32>,
    /// Also the gray around the strokes, which is too faint for them, like the tails of commas
    pub faint: Vec<f32>,
}

/// Compares ink with its surroundings, so that white gaps count as much as strokes and bold print does not matter.
pub(crate) fn sharpened(ink: &[f32], width: usize) -> Vec<f32> {
    const SIZE: usize = 2 * HALO + 1;
    const SHARE: f32 = 0.8;
    // Whole rows are added, which a processor does for several pixels together.
    let add = |sums: &mut [f32], row: &[f32]| sums.iter_mut().zip(row).for_each(|(sum, v)| *sum += v);
    let mut across = vec![0.0f32; ink.len()];
    for (sums, row) in across.chunks_mut(width).zip(ink.chunks(width)) {
        for k in 0..SIZE {
            let (to, from) = (HALO.saturating_sub(k), k.saturating_sub(HALO));
            add(&mut sums[to.min(width)..], &row[from.min(width)..]);
        }
    }
    let height = ink.len() / width;
    let mut out = Vec::with_capacity(ink.len());
    let mut sums = vec![0.0f32; width];
    for (y, row) in ink.chunks(width).enumerate() {
        sums.fill(0.0);
        for near in y.saturating_sub(HALO)..(y + HALO + 1).min(height) {
            add(&mut sums, &across[near * width..][..width]);
        }
        let mean = sums.iter().map(|sum| sum / (SIZE * SIZE) as f32);
        out.extend(row.iter().zip(mean).map(|(v, mean)| v - SHARE * mean));
    }
    out
}

/// Ink influences its surroundings so far, see [`sharpened`].
pub(crate) const HALO: usize = 2;

impl Line {
    /// Removes the ink of these columns.
    pub(crate) fn clear(&mut self, columns: std::ops::Range<usize>) {
        for row in self.ink.chunks_mut(self.width).chain(self.faint.chunks_mut(self.width)) {
            row[columns.start.min(self.width)..columns.end.min(self.width)].fill(0.0);
        }
    }

    pub fn sharpen(&mut self) {
        self.ink = sharpened(&self.ink, self.width);
    }

    pub fn energy(&self) -> f32 {
        self.ink.iter().map(|v| v * v).sum()
    }
}

/// Letter with its left edge and its gain, see [`read`].
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub letter: usize,
    pub x: usize,
    pub gain: f32,
}

/// Which letters follow each other in syllables, counted in verses of old hymns and folk songs in German, English and
/// Latin.
struct Language {
    /// By class of the letter before and of the letter.
    costs: Vec<f32>,
}

/// Letters regardless of case; punctuation is like the end of a syllable.
const CLASSES: &str = " abcdefghijklmnopqrstuvwxyzäöüß";

fn class(c: char) -> usize {
    let c = plain(c);
    CLASSES.chars().position(|k| k == c).unwrap_or(0)
}

/// The small letter without its accent, except for those with a class of their own
pub(crate) fn plain(c: char) -> char {
    let c = c.to_lowercase().next().unwrap_or(c);
    match c {
        'é' | 'è' | 'ë' | 'ê' | 'ě' | 'æ' | 'œ' => 'e',
        'à' | 'â' | 'á' | 'å' => 'a',
        'ç' | 'č' | 'ć' => 'c',
        'ñ' | 'ń' => 'n',
        'î' | 'ï' | 'í' => 'i',
        'ô' | 'ó' | 'ò' | 'ø' | 'ő' => 'o',
        'û' | 'ú' | 'ù' => 'u',
        'š' => 's',
        'ž' => 'z',
        'ř' => 'r',
        'ł' => 'l',
        'ý' => 'y',
        c => c,
    }
}

impl Language {
    /// Counting takes longer than reading a line, and many fonts are tried.
    fn known() -> &'static Language {
        static KNOWN: LazyLock<Language> = LazyLock::new(Language::new);
        &KNOWN
    }

    fn new() -> Language {
        /// Share of the pairs of letters that do not occur in the verses.
        const UNKNOWN: f32 = 4.0;
        let n = CLASSES.chars().count();
        let mut pairs = vec![0.0f32; n * n];
        let mut single = vec![1.0f32; n];
        let mut before = 0;
        for c in SYLLABLES
            .iter()
            .flat_map(|t| lines(t))
            .flat_map(|(_, line)| line.chars().chain(['\n']))
        {
            let k = class(c);
            if before != 0 || k != 0 {
                pairs[before * n + k] += 1.0;
                single[k] += 1.0;
            }
            before = k;
        }
        let total: f32 = single.iter().sum();
        let mut costs = Vec::with_capacity(n * n);
        for row in pairs.chunks(n) {
            let sum: f32 = row.iter().sum();
            costs.extend(
                row.iter()
                    .zip(&single)
                    .map(|(p, s)| -((p + UNKNOWN * s / total) / (sum + UNKNOWN)).ln()),
            );
        }
        Language { costs }
    }

    /// How unusual a letter is after another one; it has to explain so much more ink.
    fn price(&self, before: Option<(char, usize)>, c: Option<(char, usize)>, prose: bool) -> f32 {
        const PRICE: f32 = 0.2;
        const WEIGHT: f32 = 1.3;
        let n = CLASSES.chars().count();
        let pair = (before.map_or(0, |b| b.1), c.map_or(0, |c| c.1));
        let (before, c) = (before.map(|b| b.0), c.map(|c| c.0));
        if prose && let Some(price) = c.and_then(|c| price_in_prose(before, c)) {
            return PRICE * price;
        }
        let first = before.is_none_or(|b| !b.is_alphanumeric());
        let inside = before.is_some_and(|b| !b.is_alphabetic() && !"’'(„“".contains(b));
        let extra = match c {
            None => 0.0,
            // Punctuation and numbers end a word.
            Some(c) if c.is_alphabetic() && inside => 25.0,
            // Looks like a small l in many fonts.
            Some('I') if first => 12.0,
            Some('A'..='Z' | 'Ä' | 'Ö' | 'Ü') if first => 0.5,
            Some('A'..='Z' | 'Ä' | 'Ö' | 'Ü') => 20.0,
            Some('a'..='z' | 'ä' | 'ö' | 'ü' | 'ß') => 0.0,
            Some('.' | ',') => 1.0,
            Some('!' | ':' | ';' | '?' | '’') => 5.0,
            Some('0'..='9') if first => 7.0,
            Some(_) => 15.0,
        };
        // Several punctuation marks, or one alone
        let cost = if pair == (0, 0) {
            1.0
        } else {
            self.costs[pair.0 * n + pair.1]
        };
        PRICE * (extra + WEIGHT * cost)
    }
}

/// Price of a letter after another one in texts that are not sung, for pairs that are unusual in lyrics: years, names in
/// capitals and abbreviations
fn price_in_prose(before: Option<char>, c: char) -> Option<f32> {
    let joins = |c: char| "–-/&+".contains(c);
    let Some(before) = before else {
        return c.is_ascii_digit().then_some(4.0);
    };
    match (before, c) {
        ('0'..='9', '0'..='9') => Some(3.0),
        // A slash is rare, and looks like half of a digit or letter.
        ('/', _) | (_, '/') => Some(10.0),
        ('(' | '©' | '+', '0'..='9') => Some(4.0),
        (b, '0'..='9') if joins(b) => Some(4.0),
        (b, c) if b.is_uppercase() && c.is_uppercase() => Some(6.0),
        (b, c) if (joins(b) || b == '(') && c.is_alphabetic() => Some(5.0),
        ('.', c) if c.is_uppercase() => Some(9.0),
        (':', c) if c.is_alphabetic() => Some(8.0),
        (b, c) if b.is_alphanumeric() && (joins(c) || c == ')') => Some(6.0),
        ('.' | '!' | '?', ')') => Some(6.0),
        _ => None,
    }
}

/// The price of a letter after another one in texts that are not sung, see [`Language::price`]
pub(crate) fn pair_price(before: Option<char>, c: Option<char>) -> f32 {
    let known = |c: char| (c, class(c));
    Language::known().price(before.map(known), c.map(known), true)
}

/// The pixels of a letter that count, prepared for [`gains`].
struct Pixels {
    /// Row and column in the letter, and twice the ink
    all: Vec<(i32, usize, f32)>,
    energy: f32,
}

impl Pixels {
    fn new(letter: &Letter) -> Pixels {
        let place = |(i, t): (usize, &f32)| ((i / letter.width) as i32, i % letter.width, 2.0 * t);
        let dark = letter.ink.iter().enumerate().filter(|t| t.1.abs() > 0.02);
        Pixels {
            all: dark.map(place).collect(),
            energy: letter.energy(),
        }
    }
}

/// How much ink the letter explains at each column where it can begin.
fn gains(line: &Line, letter: &Letter, pixels: &Pixels, dy: i32) -> Vec<f32> {
    /// Columns where the first letter can begin.
    const BEGIN: usize = 8;
    /// So many columns are computed together. Their sums stay in registers.
    const BLOCK: usize = 16;
    let n = (line.width + 1).saturating_sub(letter.width);
    let n = if letter.initial { n.min(BEGIN) } else { n };
    let mut out = vec![-pixels.energy; n];
    if n == 0 {
        return out;
    }
    // Where the ink under each pixel is if the letter begins at the first column
    let mut places: Vec<(usize, f32)> = Vec::with_capacity(pixels.all.len());
    let top = line.baseline + dy - letter.top;
    for &(row, column, twice) in &pixels.all {
        if (0..line.height as i32).contains(&(top + row)) {
            places.push(((top + row) as usize * line.width + column, twice));
        }
    }
    if n < BLOCK {
        for &(place, twice) in &places {
            out.iter_mut()
                .zip(&line.ink[place..])
                .for_each(|(sum, ink)| *sum += twice * ink);
        }
        return out;
    }
    // The last block begins earlier, so that it is a whole one as well.
    for from in (0..n).step_by(BLOCK).map(|from| from.min(n - BLOCK)) {
        let mut sums = [-pixels.energy; BLOCK];
        for &(place, twice) in &places {
            let ink = &line.ink[place + from..][..BLOCK];
            sums.iter_mut().zip(ink).for_each(|(sum, ink)| *sum += twice * ink);
        }
        out[from..from + BLOCK].copy_from_slice(&sums);
    }
    out
}

/// Letters can overlap by so many columns.
pub(crate) const OVERLAP: usize = 7;

/// Letters of one font, prepared for reading.
pub struct Font {
    pub letters: Vec<Letter>,
    pixels: Vec<Pixels>,
    /// Ink that two letters share if the second one (column) begins 1, 2, ... columns before the end of the first (row).
    shared: [Vec<f32>; OVERLAP],
    /// Price of a letter (column) after another one (row), and at the beginning and the end.
    follows: Vec<f32>,
    first: Vec<f32>,
    last: Vec<f32>,
    /// For texts that are not sung
    pub(crate) prose: bool,
}

impl Font {
    /// For given texts, where it does not matter which letters often follow each other.
    pub fn without_prices(letters: Vec<Letter>) -> Font {
        let n = letters.len();
        Font {
            shared: Font::shared(&letters),
            follows: vec![0.0; n * n],
            first: vec![0.0; n],
            last: vec![0.0; n],
            pixels: letters.iter().map(Pixels::new).collect(),
            prose: is_prose(&letters),
            letters,
        }
    }

    /// See [`shared`]. All second letters are compared with the first one together.
    fn shared(letters: &[Letter]) -> [Vec<f32>; OVERLAP] {
        let n = letters.len();
        let mut out = std::array::from_fn(|_| vec![0.0; n * n]);
        let top = letters.iter().map(|l| l.top).max().unwrap_or(0);
        let bottom = letters.iter().map(|l| l.top - l.height as i32).min().unwrap_or(0);
        // The first columns of all letters: for each row and column one value of each letter
        let place = |y: i32, k: usize| ((top - 1 - y) as usize * OVERLAP + k) * n;
        let mut edges = vec![0.0f32; (top - bottom) as usize * OVERLAP * n];
        for (i, b) in letters.iter().enumerate().filter(|b| !b.1.initial) {
            for (r, row) in b.ink.chunks(b.width).enumerate() {
                for (k, v) in row.iter().take(OVERLAP).enumerate() {
                    edges[place(b.top - 1 - r as i32, k) + i] = *v;
                }
            }
        }
        for (i, a) in letters.iter().enumerate() {
            for overlap in 1..=OVERLAP {
                let sums = &mut out[overlap - 1][i * n..][..n];
                if !too_far(a, a, overlap) {
                    for (r, row) in a.ink.chunks(a.width).enumerate().rev() {
                        for (k, v) in row[a.width - overlap..].iter().enumerate() {
                            let edge = &edges[place(a.top - 1 - r as i32, k)..][..n];
                            sums.iter_mut().zip(edge).for_each(|(sum, b)| *sum += 2.0 * v * b);
                        }
                    }
                }
                for (sum, b) in sums.iter_mut().zip(letters) {
                    if !b.initial && too_far(a, b, overlap) {
                        *sum = f32::INFINITY;
                    }
                }
            }
        }
        out
    }

    pub fn new(letters: Vec<Letter>) -> Font {
        let prose = is_prose(&letters);
        Font::with_prices(letters, prose)
    }

    /// `prose`: for texts that are not sung
    pub(crate) fn with_prices(letters: Vec<Letter>, prose: bool) -> Font {
        let shared = Font::shared(&letters);
        let language = Language::known();
        let known: Vec<(char, usize)> = letters.iter().map(|l| (l.char, class(l.char))).collect();
        let price =
            |a: Option<usize>, b: Option<usize>| language.price(a.map(|a| known[a]), b.map(|b| known[b]), prose);
        let all = 0..letters.len();
        Font {
            shared,
            follows: all
                .clone()
                .flat_map(|a| all.clone().map(move |b| (a, b)))
                .map(|(a, b)| price(Some(a), Some(b)))
                .collect(),
            first: all.clone().map(|l| price(None, Some(l))).collect(),
            last: all.map(|l| price(Some(l), None)).collect(),
            pixels: letters.iter().map(Pixels::new).collect(),
            prose,
            letters,
        }
    }

    /// The same letters with the shapes that they have on the page, as far as they were read often enough.
    /// The first `sure` lines of `read` are known words.
    /// `others`: small letters of other fonts, see [`taken_for`]. A letter that was found with them also gets its printed
    /// shape in `shapes`, the built-in ones, because the one of its font would be preferred to it again in the next round.
    pub fn adapted(
        &self,
        shapes: &mut [Letter],
        others: &[Letter],
        read: &[(&Line, &[Hit])],
        sure: usize,
    ) -> Vec<Letter> {
        /// Weight of the built-in shape compared to one letter of the page.
        const BUILT_IN: f32 = 5.0;
        const MIN_COUNT: f32 = 3.0;
        /// So many letters from known words are enough without the others.
        const MIN_SURE: usize = 4;
        /// More say nothing new.
        const MAX_COUNT: f32 = 25.0;
        /// Ink of other letters that hides a stroke. Less is only their blurred edge.
        const BESIDE: f32 = 0.3;
        // In texts that are not sung, most lines are short and the names in them never known. Every letter counts there, but
        // less if it is not certain: with limits, one letter more or less would change the shape and other lines with it.
        const MIN_WEIGHT: f32 = 1.0;
        const UNKNOWN: f32 = 0.3;
        /// Misread ones would be read again and again with the shapes learned from them.
        const DOUBTFUL: f32 = 0.1;
        let mut samples: Vec<Vec<Sample>> = vec![Vec::new(); self.letters.len()];
        // How often each one was read in known words
        let mut known = vec![0; self.letters.len()];
        let mut enough = vec![false; self.letters.len()];
        let prose = is_prose(&self.letters);
        for (i, (line, hits)) in read.iter().enumerate() {
            if i == sure && !prose {
                enough = samples.iter().map(|s| s.len() >= MIN_SURE).collect();
            }
            let mut all = vec![0.0f32; line.ink.len()];
            for h in hits.iter() {
                add(&mut all, line, &self.letters[h.letter], h.x);
            }
            for h in hits.iter().filter(|h| h.gain > 0.0 && !enough[h.letter]) {
                if i < sure {
                    known[h.letter] += 1;
                }
                let l = &self.letters[h.letter];
                if weight(&samples[h.letter]) < MAX_COUNT {
                    let at = |i: usize| {
                        let y = line.baseline + line.dy - l.top + (i / l.width) as i32;
                        let row = usize::try_from(y).ok().filter(|&y| y < line.height);
                        row.map(|y| y * line.width + h.x + i % l.width)
                    };
                    let ink = |i: usize| at(i).map_or(0.0, |k| line.ink[k]);
                    // Where both have ink, nobody can see how much belongs to this one: at most all of it, and at least what
                    // the others do not explain. In between, it keeps its shape.
                    let own = |i: usize| {
                        let beside = at(i).map_or(0.0, |k| all[k] - l.ink[i]);
                        let beside = if beside > BESIDE { beside } else { 0.0 };
                        l.ink[i].clamp(ink(i) - beside, ink(i))
                    };
                    let weight = match i < sure || !prose {
                        true => 1.0,
                        false if is_doubtful(line, &self.letters, h, &all) => DOUBTFUL,
                        false => UNKNOWN,
                    };
                    samples[h.letter].push(Sample {
                        ink: (0..l.ink.len()).map(ink).collect(),
                        own: (0..l.ink.len()).map(own).collect(),
                        weight,
                    });
                }
            }
        }
        let least = if prose { MIN_WEIGHT } else { MIN_COUNT };
        let typical = |part: fn(&Sample) -> &[f32]| -> Vec<Option<Letter>> {
            let one = |(l, samples): (&Letter, &Vec<Sample>)| {
                let ink = || (0..l.ink.len()).map(|i| middle(samples.iter().map(|s| (part(s)[i], s.weight)), prose));
                (weight(samples) >= least).then(|| Letter {
                    ink: ink().collect(),
                    ..l.clone()
                })
            };
            self.letters.iter().zip(&samples).map(one).collect()
        };
        let whole = typical(|s| &s.ink);
        let medians = typical(|s| &s.own);
        let counts: Vec<usize> = samples.iter().map(|s| weight(s).round() as usize).collect();
        let built_in: &[Letter] = shapes;
        let taken = taken_for(&medians, built_in, others, &counts);
        let checked = |built_in: &[Letter]| -> Vec<Option<Letter>> {
            let mut wrong = misread(&whole, built_in, &known);
            taken.iter().for_each(|&(a, _)| wrong[a] = true);
            let keep = |(m, wrong): (&Option<Letter>, bool)| m.clone().filter(|_| !wrong);
            medians.iter().zip(wrong).map(keep).collect()
        };
        // All letters are printed in the same way, also those that are not known yet.
        let first = checked(built_in);
        let style = Style::new(built_in.iter().zip(&first).filter_map(|(l, m)| Some((l, m.as_ref()?))));
        let built_in: Vec<Letter> = built_in.iter().map(|l| style.print(l)).collect();
        let built_in = built_in.as_slice();
        let learned = checked(built_in);
        let adapt = |((l, samples), m): ((&Letter, &Vec<Sample>), &Option<Letter>)| {
            let Some(m) = m else {
                return with_marks(l, &learned, built_in);
            };
            let n = weight(samples);
            let mix = |(m, l): (&f32, &f32)| (n * m + BUILT_IN * l) / (n + BUILT_IN);
            Letter {
                ink: m.ink.iter().zip(&l.ink).map(mix).collect(),
                ..l.clone()
            }
        };
        let mut out: Vec<Letter> = built_in.iter().zip(&samples).zip(&learned).map(adapt).collect();
        for (a, b) in taken {
            // The page has only one of the shapes of a letter, and [`Shapes::choose`] may prefer another one.
            let char = out[b].char;
            let Some(m) = &medians[a] else { continue };
            for i in 0..out.len() {
                if out[i].char == char {
                    out[i] = Letter {
                        char,
                        font: out[i].font,
                        ..m.clone()
                    };
                    shapes[i] = out[i].clone();
                }
            }
        }
        out
    }
}

/// A letter as it is printed at one place
#[derive(Clone)]
struct Sample {
    ink: Vec<f32>,
    /// Without the ink of the letters beside it, because some letters mostly stand beside the same others
    own: Vec<f32>,
    /// How certain it is, 1 = in a known word
    weight: f32,
}

fn weight(samples: &[Sample]) -> f32 {
    samples.iter().map(|s| s.weight).sum()
}

/// The median of some values with their weights. `mean`: the mean of the middle half, which changes less if one of them does
fn middle(values: impl Iterator<Item = (f32, f32)>, mean: bool) -> f32 {
    let mut all: Vec<(f32, f32)> = values.collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    if !mean {
        return all[all.len() / 2].0;
    }
    let total: f32 = all.iter().map(|v| v.1).sum();
    let (mut before, mut sum) = (0.0, 0.0);
    for (value, weight) in all {
        let inside = (before + weight).min(0.75 * total) - before.max(0.25 * total);
        sum += inside.max(0.0) * value;
        before += weight;
    }
    sum / (0.5 * total)
}

/// Only the letters for texts that are not sung have this one.
pub(crate) fn is_prose(letters: &[Letter]) -> bool {
    letters.iter().any(|l| l.char == '©')
}

/// Can the print of a letter almost as well be another one of the same case and size? `all`: the ink of all letters of the line
fn is_doubtful(line: &Line, letters: &[Letter], hit: &Hit, all: &[f32]) -> bool {
    /// The print of a certain letter is nearer to its shape by this share of the difference from the other one.
    const CLEAR: f32 = 0.3;
    /// Difference of the widths in columns
    const WIDTH: usize = 3;
    let own = &letters[hit.letter];
    let mut shape = vec![0.0f32; line.ink.len()];
    add(&mut shape, line, own, hit.x);
    let rest = line.ink.iter().zip(all).zip(&shape).map(|((i, a), s)| i - (a - s));
    let rest: Vec<f32> = rest.collect();
    let mine = own.energy() - 2.0 * common(&rest, line, own, hit.x);
    let other = |l: &Letter| {
        let (from, width) = (hit.x + own.width / 2, l.width / 2);
        let places = (from.max(width + 1) - width - 1)..=(from.max(width) - width + 1).min(line.width - 1);
        places.into_iter().any(|x| {
            let apart = own.energy() + l.energy() - 2.0 * common(&shape, line, l, x);
            l.energy() - 2.0 * common(&rest, line, l, x) - mine < CLEAR * apart
        })
    };
    let same_kind = |l: &&Letter| {
        l.char != own.char
            && l.char.is_alphabetic()
            && l.char.is_uppercase() == own.char.is_uppercase()
            && l.width.abs_diff(own.width) <= WIDTH
    };
    own.char.is_alphabetic() && letters.iter().filter(same_kind).any(other)
}

/// Letters that were always read as another one of the same case, because their shape in the font of the page is too
/// different from the print, as pairs of the wrong one and the right one: the print of the wrong one looks like the right one in `others`, the
/// other fonts. `counts`: how often each one was read.
fn taken_for(
    medians: &[Option<Letter>],
    built_in: &[Letter],
    others: &[Letter],
    counts: &[usize],
) -> Vec<(usize, usize)> {
    /// The right one is so much more similar. Letters that were read only a few times can look a bit like any other one.
    const BETTER: f32 = 0.65;
    /// The right one was hardly ever read.
    const RARE: usize = 3;
    const WIDTHS: [f32; 7] = [0.8, 0.86, 0.93, 1.0, 1.07, 1.14, 1.2];
    let letters = medians
        .iter()
        .enumerate()
        .filter(|m| built_in[m.0].char.is_ascii_alphabetic());
    let mut shapes: HashMap<char, Vec<Letter>> = HashMap::new();
    for l in built_in.iter().chain(others) {
        // The widths of the capitals compared with those of the small letters are different in each font.
        let widths = if l.char.is_uppercase() { &WIDTHS[..] } else { &[1.0] };
        let all = widths.iter().map(|w| l.stretched(*w));
        shapes.entry(l.char).or_default().extend(all);
    }
    let mut out = Vec::new();
    for (a, m) in letters {
        let Some(m) = m else { continue };
        let apart = |c: char| shapes[&c].iter().map(|l| difference(m, l)).fold(1.0, f32::min);
        let own = apart(built_in[a].char);
        let count = |c: char| {
            let same = built_in.iter().zip(counts).filter(|l| l.0.char == c);
            same.map(|l| l.1).sum::<usize>()
        };
        let rare = (0..built_in.len()).filter(|&b| {
            let l = &built_in[b];
            // Of the capitals of several fonts, the page has those of one.
            let alike = l.char.is_uppercase() == built_in[a].char.is_uppercase() && l.font == built_in[a].font;
            alike && l.char.is_ascii_alphabetic() && count(l.char) < RARE
        });
        let best = rare
            .map(|b| (apart(built_in[b].char), b))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        out.extend(best.filter(|b| b.0 < BETTER * own).map(|b| (a, b.1)));
    }
    out
}

/// Which letters were learned from other letters. `medians`: what they look like on the page; `known`: how often each one was
/// read in known words.
fn misread(medians: &[Option<Letter>], built_in: &[Letter], known: &[usize]) -> Vec<bool> {
    /// A letter that was read so much more often in known words than another one was not learned from it, but the other way
    /// round.
    const CERTAIN: usize = 3;
    let certain = |a: usize, b: usize| known[a] >= CERTAIN * known[b].max(1);
    // The same print read as two different letters: only the more similar one is right.
    let fit: Vec<f32> = built_in
        .iter()
        .zip(medians)
        .map(|(l, m)| m.as_ref().map_or(0.0, |m| 1.0 - difference(l, m)))
        .collect();
    // A letter that was misread everywhere looks like another one now.
    let changed = |a: usize| {
        let Some(m) = &medians[a] else { return false };
        // Capitals that were small letters, or a vowel with dots
        // The dot of an i can be much lower or paler, but it is there.
        let share = if built_in[a].char == 'i' { 0.75 } else { 0.4 };
        if (m.upper() - built_in[a].upper()).abs() > (share * built_in[a].upper()).max(0.06) {
            return true;
        }
        let own = difference(m, &built_in[a]);
        let other = |(b, l): (usize, &Letter)| {
            // The print of the other letter, if the page has it
            let print = medians[b].as_ref().unwrap_or(l);
            l.char != built_in[a].char
                && !certain(a, b)
                && difference(m, l) < own - 0.02
                // The beginning of a W is a V with more ink.
                && (difference(m, print) < own.min(0.5 * difference(&built_in[a], l))
                    || "Vv".contains(built_in[a].char) && "Ww".contains(l.char))
        };
        built_in.iter().enumerate().any(other)
    };
    let mut wrong: Vec<bool> = (0..medians.len()).map(changed).collect();
    for a in 0..medians.len() {
        for b in a + 1..medians.len() {
            if let (Some(p), Some(q)) = (&medians[a], &medians[b])
                && difference(p, q) < 0.4 * difference(&built_in[a], &built_in[b])
            {
                let a_wins = certain(a, b) || !certain(b, a) && fit[a] >= fit[b];
                wrong[if a_wins { b } else { a }] = true;
            }
        }
    }
    wrong
}

/// How the shapes of a font differ from the print on the page: a small filter for thickness, blur and darkness.
struct Style([f32; Style::SIZE]);

impl Style {
    const RADIUS: i32 = 2;
    const WIDTH: usize = 2 * Style::RADIUS as usize + 1;
    const SIZE: usize = Style::WIDTH * Style::WIDTH;

    /// The surroundings of a pixel.
    fn around(l: &Letter, i: usize) -> [f32; Style::SIZE] {
        let (x, y) = ((i % l.width) as i32, (i / l.width) as i32);
        std::array::from_fn(|k| {
            let u = x + (k % Style::WIDTH) as i32 - Style::RADIUS;
            let v = y + (k / Style::WIDTH) as i32 - Style::RADIUS;
            let inside = (0..l.width as i32).contains(&u) && (0..l.height as i32).contains(&v);
            if inside {
                l.ink[v as usize * l.width + u as usize]
            } else {
                0.0
            }
        })
    }

    /// The filter that turns the first letters into the second ones with the smallest squared error.
    fn new<'a>(pairs: impl Iterator<Item = (&'a Letter, &'a Letter)>) -> Style {
        /// Weight of the unchanged shapes, in pixels.
        const STRENGTH: f32 = 20.0;
        const N: usize = Style::SIZE;
        let mut a = [[0.0f32; N + 1]; N];
        for (i, row) in a.iter_mut().enumerate() {
            row[i] = STRENGTH;
            row[N] = if i == N / 2 { STRENGTH } else { 0.0 };
        }
        for (from, to) in pairs {
            // The neighbors reach into the outer columns.
            let inner = (0..from.ink.len()).filter(|i| (HALO..from.width - HALO).contains(&(i % from.width)));
            for i in inner {
                let v = Style::around(from, i);
                for (row, p) in a.iter_mut().zip(v) {
                    row[..N].iter_mut().zip(v).for_each(|(r, q)| *r += p * q);
                    row[N] += p * to.ink[i];
                }
            }
        }
        for i in 0..N {
            let pivot = a[i];
            for (_, row) in a.iter_mut().enumerate().filter(|r| r.0 != i) {
                let factor = row[i] / pivot[i];
                row.iter_mut().zip(pivot).for_each(|(r, p)| *r -= factor * p);
            }
        }
        Style(std::array::from_fn(|i| a[i][N] / a[i][i]))
    }

    fn print(&self, l: &Letter) -> Letter {
        let pixel = |i: usize| Style::around(l, i).iter().zip(self.0).map(|(v, w)| v * w).sum();
        Letter {
            ink: (0..l.ink.len()).map(pixel).collect(),
            ..l.clone()
        }
    }
}

const VOWELS: [(char, char); 3] = [('ä', 'a'), ('ö', 'o'), ('ü', 'u')];

/// Umlauts are rare, but below their dots they look like the vowel, whose shape on the page may be known.
fn with_marks(letter: &Letter, known: &[Option<Letter>], built_in: &[Letter]) -> Letter {
    let vowel = VOWELS.iter().find(|v| v.0 == letter.char).map(|v| v.1);
    let own = built_in.iter().position(|l| Some(l.char) == vowel);
    let Some(base) = own.and_then(|i| known[i].as_ref()) else {
        return letter.clone();
    };
    let shift = (base.width as i32 - letter.width as i32) / 2;
    let mut out = letter.clone();
    for (i, ink) in out.ink.iter_mut().enumerate() {
        let x = (i % letter.width) as i32 + shift;
        let y = base.top - letter.top + (i / letter.width) as i32;
        // The rows around the vowel are only its light surroundings.
        if y >= HALO as i32 && y < base.height as i32 && (0..base.width as i32).contains(&x) {
            *ink = base.ink[y as usize * base.width + x as usize];
        }
    }
    out
}

/// The built-in letters as the page shows them. The height of capitals and of the dots of umlauts differs from font to
/// font, and they are too rare to be learned. So there are several shapes of them, until it is known which ones fit.
pub struct Shapes {
    pub letters: Vec<Letter>,
    /// The small letters of the other fonts
    pub others: Vec<Letter>,
}

/// The dots of an umlaut may be up to so many pixels lower and further apart than in the font.
const LOWER: usize = 4;
const WIDER: usize = 3;

fn crossed(v: &Letter) -> Letter {
    let shift = v.width.div_ceil(2);
    let width = v.width + shift;
    let mut ink = vec![0.0f32; width * v.height];
    for (i, &value) in v.ink.iter().enumerate() {
        for x in [i % v.width, i % v.width + shift] {
            let pixel = &mut ink[i / v.width * width + x];
            *pixel = pixel.max(value);
        }
    }
    Letter {
        char: 'W',
        width,
        ink,
        initial: true,
        ..v.clone()
    }
}

impl Shapes {
    /// `print` turns the letters of a font into those of the page.
    pub fn new(fonts: &[Vec<Letter>], font: usize, print: impl Fn(&[Letter]) -> Vec<Letter>) -> Shapes {
        let mut letters = print(&fonts[font]);
        for (umlaut, vowel) in VOWELS {
            let find = |c: char| letters.iter().find(|l| l.char == c);
            let (Some(l), Some(v)) = (find(umlaut), find(vowel)) else {
                continue;
            };
            // The first row of the vowel itself
            let end = (l.top - v.top) as usize + HALO;
            let other = |lower: usize, wider: usize| {
                let mut dots = l.ink[..(end - lower) * l.width].to_vec();
                for row in dots.chunks_mut(l.width) {
                    let middle = l.width / 2;
                    row[..middle].rotate_left(wider);
                    row[middle..].rotate_right(wider);
                }
                dots.extend(&l.ink[end * l.width..]);
                Letter {
                    top: l.top - lower as i32,
                    height: l.height - lower,
                    ink: dots,
                    dots: (lower + LOWER * wider) as u8,
                    ..l.clone()
                }
            };
            let all = (0..LOWER).flat_map(|lower| (0..WIDER).map(move |wider| (lower, wider)));
            let fits = |p: &(usize, usize)| *p != (0, 0) && p.0 + 2 * HALO < end && 2 * p.1 + 2 * HALO < l.width;
            let more: Vec<Letter> = all.filter(fits).map(|(a, b)| other(a, b)).collect();
            letters.extend(more);
        }
        for (_, other) in fonts.iter().enumerate().filter(|f| f.0 != font) {
            let rare = |l: &&Letter| l.char.is_uppercase() || l.char == 'j';
            let rare: Vec<Letter> = other.iter().filter(rare).cloned().collect();
            letters.extend(print(&rare).into_iter().map(|l| Letter { initial: true, ..l }));
        }
        // Some fonts have a W of two crossed V.
        let crossed: Vec<Letter> = fonts.iter().flatten().filter(|l| l.char == 'V').map(crossed).collect();
        letters.extend(print(&crossed));
        let small = |l: &&Letter| l.char.is_ascii_lowercase();
        let others = fonts.iter().enumerate().filter(|f| f.0 != font);
        let others = others.flat_map(|(_, f)| print(&f.iter().filter(small).cloned().collect::<Vec<Letter>>()));
        let others = others.collect();
        Shapes { letters, others }
    }

    /// Keeps only the shapes that explain most; `font` holds the learned letters. The shapes of umlauts can only be
    /// told apart once the vowels are known.
    pub fn choose(&mut self, learned: &mut Vec<Letter>, hits: &[&[Hit]], umlauts: bool) {
        let mut gain = vec![0.0; self.letters.len()];
        hits.iter()
            .flat_map(|h| h.iter())
            .for_each(|h| gain[h.letter] += h.gain);
        let sum = |of: &dyn Fn(&Letter) -> bool| -> f32 {
            let own = self.letters.iter().zip(&gain).filter(|l| of(l.0));
            own.map(|l| l.1).sum()
        };
        let is_umlaut = |l: &Letter| VOWELS.iter().any(|v| v.0 == l.char);
        let fonts: Vec<f32> = (0..=u8::MAX)
            .map(|f| sum(&|l| l.font == f && l.char.is_uppercase()))
            .collect();
        let dots: Vec<f32> = (0..LOWER * WIDER)
            .map(|d| sum(&|l| is_umlaut(l) && l.dots as usize == d))
            .collect();
        let keep = |i: usize| {
            let l = &self.letters[i];
            let mut same = (0..gain.len()).filter(|&k| self.letters[k].char == l.char);
            if is_umlaut(l) {
                let (own, most) = (dots[l.dots as usize], dots.iter().copied().fold(0.0, f32::max));
                !umlauts || own >= most && (own > 0.0 || l.dots == 0)
            } else {
                // Of capitals that were never read, those of the font that fits the others best.
                let value = |k: usize| (gain[k], fonts[self.letters[k].font as usize]);
                same.all(|k| k == i || value(k) < value(i) || value(k) == value(i) && k > i)
            }
        };
        let kept: Vec<bool> = (0..gain.len()).map(keep).collect();
        let filter = |letters: &mut Vec<Letter>| {
            let mut i = 0..;
            letters.retain(|_| i.next().is_some_and(|i: usize| kept[i]));
        };
        filter(learned);
        filter(&mut self.letters);
    }
}

/// How different two shapes are, 0 = equal, 1 = nothing in common.
fn difference(a: &Letter, b: &Letter) -> f32 {
    let down = b.top - a.top;
    let rows = 0.max(-down)..(a.height as i32).min(b.height as i32 - down);
    let energy = (a.energy() + b.energy()).max(0.01);
    let one = |shift: i32| {
        let (from, to) = (0.max(-shift), (a.width as i32).min(b.width as i32 - shift));
        if from >= to {
            return 0.0;
        }
        let row = |l: &Letter, y: i32, x: i32| {
            let start = y as usize * l.width + x as usize;
            start..start + (to - from) as usize
        };
        let common = rows
            .clone()
            .map(|y| dot(&a.ink[row(a, y, from)], &b.ink[row(b, y + down, from + shift)]));
        2.0 * common.sum::<f32>() / energy
    };
    1.0 - (-3..=3).map(one).fold(0.0, f32::max)
}

/// Only the edges of letters can overlap.
fn too_far(a: &Letter, b: &Letter, overlap: usize) -> bool {
    2 * overlap > a.width.min(b.width) + 2 * HALO
}

/// How much would be gained twice on black paper if `b` began `overlap` columns before the end of `a`.
pub(crate) fn shared(a: &Letter, b: &Letter, overlap: usize) -> f32 {
    if too_far(a, b, overlap) {
        return f32::INFINITY;
    }
    let top = a.top.min(b.top);
    let bottom = (a.top - a.height as i32).max(b.top - b.height as i32);
    let mut sum = 0.0;
    for y in bottom..top {
        let (ra, rb) = ((a.top - 1 - y) as usize * a.width, (b.top - 1 - y) as usize * b.width);
        for k in 0..overlap {
            sum += 2.0 * a.ink[ra + a.width - overlap + k] * b.ink[rb + k];
        }
    }
    sum
}

/// The row of letters that explains the ink best. The gain of a letter is the squared error that it saves.
pub fn read(line: &Line, font: &Font, fits: &Fits) -> (f32, Vec<Hit>) {
    /// So many different last letters are kept for each column.
    const KEPT: usize = 8;
    /// Best row that ends with a certain letter.
    struct Node {
        letter: usize,
        x: usize,
        gain: f32,
        total: f32,
        before: Option<usize>,
    }
    let letters = &font.letters;
    let n = letters.len();
    let gains = &fits.gains;
    let mut nodes: Vec<Node> = Vec::new();
    // The nodes that end exactly at a column, and the best ones that end there or before.
    let mut ending: Vec<Vec<usize>> = vec![Vec::new(); line.width + 1];
    let mut open: Vec<Vec<usize>> = vec![Vec::new(); line.width + 1];
    for end in 1..=line.width {
        for (i, l) in letters.iter().enumerate() {
            let Some(x) = end.checked_sub(l.width) else { continue };
            let gain = gains[i].get(x).copied().unwrap_or(0.0);
            if gain <= 0.0 {
                continue;
            }
            let mut best = (gain - font.first[i], None);
            let mut try_after = |k: usize, twice: f32| {
                let before: &Node = &nodes[k];
                let total = before.total + gain - twice - font.follows[before.letter * n + i];
                if total > best.0 {
                    best = (total, Some(k));
                }
            };
            if !l.initial {
                open[x].iter().for_each(|&k| try_after(k, 0.0));
            }
            for o in 1..=if l.initial { 0 } else { OVERLAP.min(l.width - 1) } {
                for &k in &ending[x + o] {
                    try_after(k, font.shared[o - 1][nodes[k].letter * n + i]);
                }
            }
            if best.0 > 0.0 {
                ending[end].push(nodes.len());
                nodes.push(Node {
                    letter: i,
                    x,
                    gain,
                    total: best.0,
                    before: best.1,
                });
            }
        }
        let by_total = |a: &usize, b: &usize| nodes[*b].total.total_cmp(&nodes[*a].total);
        ending[end].sort_by(by_total);
        ending[end].truncate(KEPT);
        let mut all = open[end - 1].clone();
        all.extend(&ending[end]);
        all.sort_by(by_total);
        let mut kept: Vec<usize> = Vec::with_capacity(KEPT);
        for k in all {
            if kept.len() < KEPT
                && kept
                    .iter()
                    .all(|&o| letters[nodes[o].letter].char != letters[nodes[k].letter].char)
            {
                kept.push(k);
            }
        }
        open[end] = kept;
    }
    let total = |k: usize| nodes[k].total - font.last[nodes[k].letter];
    let last = open[line.width]
        .iter()
        .copied()
        .max_by(|&a, &b| total(a).total_cmp(&total(b)));
    let Some(last) = last else { return (0.0, Vec::new()) };
    let mut hits = Vec::new();
    let mut next = Some(last);
    while let Some(k) = next {
        let Node { letter, x, gain, .. } = nodes[k];
        hits.push(Hit { letter, x, gain });
        next = nodes[k].before;
    }
    hits.reverse();
    (total(last).max(0.0), hits)
}

/// Like [`read`], at the best height.
pub fn read_level(line: &Line, font: &Font) -> (f32, i32, Vec<Hit>) {
    let all = (-1..=1).map(|dy| {
        let (gain, hits) = read(line, font, &Fits::new(line, font, dy));
        (gain, dy, hits)
    });
    all.max_by(|a, b| a.0.total_cmp(&b.0)).expect("three heights")
}

/// The same for a word that hardly explains any ink at its height: it can stand lower or higher than the others in its line.
/// Nothing unless that explains much more. `font`: all letters.
pub fn read_far(line: &Line, font: &Font) -> Option<(f32, i32, Vec<Hit>)> {
    const FAR: i32 = 5;
    const GOOD: f32 = 0.4;
    let at = |dy: i32| {
        let (gain, hits) = read(line, font, &Fits::new(line, font, dy));
        (gain, dy, hits)
    };
    let all = (-FAR..=FAR).filter(|d| d.abs() > 1).map(at);
    let best = all.max_by(|a, b| a.0.total_cmp(&b.0))?;
    (best.0 > GOOD * line.energy()).then_some(best)
}

/// Letters as a soft image shows them, printed with more or less ink; `edge` is the weight of the neighbors of a pixel, or from
/// [`BLURRED`] on the width of the blur: in a small image that was made larger, the ink reaches farther than to the neighbors.
pub fn printed(letters: &[Letter], edge: f32, bold: f32) -> Vec<Letter> {
    letters.iter().map(|l| print_one(l, edge, bold)).collect()
}

/// See [`printed`]
pub(crate) fn print_one(l: &Letter, edge: f32, bold: f32) -> Letter {
    if edge >= BLURRED {
        return blurred(l, edge, bold);
    }
    let (width, height) = (l.width + 2 * HALO, l.height + 2 * HALO);
    let mix = |v: f32, a: f32, b: f32| (v + edge * (a + b)) / (1.0 + 2.0 * edge);
    // Each row with its neighbors on both sides, and white ones above and below
    let mut across = vec![0.0f32; l.width * (l.height + 2)];
    for (out, row) in across[l.width..].chunks_mut(l.width).zip(l.ink.chunks(l.width)) {
        let at = |x: Option<usize>| x.and_then(|x| row.get(x)).copied().unwrap_or(0.0);
        for (x, v) in out.iter_mut().enumerate() {
            *v = mix(row[x], at(x.checked_sub(1)), at(Some(x + 1)));
        }
    }
    let mut ink = vec![0.0; width * height];
    for y in 0..l.height {
        let row = |y: usize| &across[y * l.width..][..l.width];
        let near = row(y + 1).iter().zip(row(y).iter().zip(row(y + 2)));
        let out = &mut ink[(y + HALO) * width + HALO..][..l.width];
        for (out, (v, (above, below))) in out.iter_mut().zip(near) {
            *out = (bold * mix(*v, *above, *below)).min(1.0);
        }
    }
    Letter {
        ink: sharpened(&ink, width),
        width,
        height,
        top: l.top + HALO as i32,
        ..l.clone()
    }
}

/// See [`printed`]. The neighbors weigh as much as the pixel itself at most.
pub(crate) const BLURRED: f32 = 1.1;

/// A letter whose ink spreads like a bell curve, also beyond its box. `sigma`: standard deviation in pixels
fn blurred(l: &Letter, sigma: f32, bold: f32) -> Letter {
    let reach = (2.5 * sigma).ceil() as usize;
    let weights: Vec<f32> = (0..=2 * reach)
        .map(|k| (-0.5 * ((k as f32 - reach as f32) / sigma).powi(2)).exp())
        .collect();
    let all: f32 = weights.iter().sum();
    let (width, height) = (l.width + 2 * HALO, l.height + 2 * HALO);
    // The places in a row of `n` that the value `i` of the box reaches, and the first weight there
    let near = |i: usize, n: usize| {
        let from = (i + HALO).saturating_sub(reach);
        (from..(i + HALO + reach + 1).min(n), from + reach - i - HALO)
    };
    let mut across = vec![0.0f32; width * l.height];
    for (sums, row) in across.chunks_mut(width).zip(l.ink.chunks(l.width)) {
        for (i, v) in row.iter().enumerate() {
            let (places, first) = near(i, width);
            let sums = sums[places].iter_mut().zip(&weights[first..]);
            sums.for_each(|(sum, weight)| *sum += weight * v);
        }
        sums.iter_mut().for_each(|sum| *sum /= all);
    }
    let mut ink = vec![0.0f32; width * height];
    for (i, row) in across.chunks(width).enumerate() {
        let (places, first) = near(i, height);
        for (y, weight) in places.zip(&weights[first..]) {
            let sums = ink[y * width..][..width].iter_mut().zip(row);
            sums.for_each(|(sum, v)| *sum += weight * v);
        }
    }
    ink.iter_mut().for_each(|v| *v = (bold * (*v / all)).min(1.0));
    Letter {
        ink: sharpened(&ink, width),
        width,
        height,
        top: l.top + HALO as i32,
        ..l.clone()
    }
}

/// How well each letter fits at each column of a text line.
pub struct Fits {
    gains: Vec<Vec<f32>>,
    /// The most that any letters can gain from each column to the right end.
    right: Vec<f32>,
    /// For each letter, the shape of the same letter that a text begins with, see [`choose_capitals`].
    first: Vec<usize>,
}

impl Fits {
    /// `dy`: how much lower the letters are than the baseline.
    pub fn new(line: &Line, font: &Font, dy: i32) -> Fits {
        let letters = font.letters.iter().zip(&font.pixels);
        let gains: Vec<Vec<f32>> = letters.map(|(l, p)| gains(line, l, p, dy)).collect();
        let mut right = vec![0.0f32; line.width + 1];
        for x in (0..line.width).rev() {
            let best = font.letters.iter().zip(&gains).filter_map(|(l, g)| {
                let next = (x + l.width.saturating_sub(OVERLAP).max(1)).min(line.width);
                Some(g.get(x)? + right[next])
            });
            right[x] = best.fold(right[x + 1], f32::max);
        }
        let first = (0..gains.len()).collect();
        Fits { gains, right, first }
    }

    /// How much a letter of the font gains at each column
    pub(crate) fn of(&self, letter: usize) -> &[f32] {
        &self.gains[letter]
    }

    /// No row of letters gains more.
    pub fn most(&self) -> f32 {
        self.right[0]
    }
}

/// Lets the lines be compared with the capitals of another font if those fit clearly better than the own ones on the whole
/// page. All of them come from one font: with the best "B" and the best "H" of many fonts, it would be a matter of luck
/// which one looks more like a pale letter.
pub fn choose_capitals(fits: &mut [Fits], letters: &[Letter]) {
    /// So much more the capitals of the other font have to gain.
    const BETTER: f32 = 1.07;
    let start = |gains: &[f32]| gains.iter().take(X_HEIGHT as usize).copied().fold(0.0, f32::max);
    let count = letters.iter().map(|l| l.font as usize + 1).max().unwrap_or(0);
    let mut sums = vec![0.0f32; count];
    for f in fits.iter() {
        let mut capitals = vec![0.0f32; count];
        let mut small = 0.0f32;
        for (letter, gains) in letters.iter().zip(&f.gains) {
            let best = if letter.char.is_uppercase() {
                &mut capitals[letter.font as usize]
            } else {
                &mut small
            };
            *best = best.max(start(gains));
        }
        if capitals.iter().any(|&c| c > small) {
            sums.iter_mut().zip(capitals).for_each(|(sum, c)| *sum += c);
        }
    }
    let Some(own) = letters.iter().find(|l| l.char.is_uppercase()) else {
        return;
    };
    let all = sums.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1));
    let Some((best, _)) = all.filter(|b| *b.1 > BETTER * sums[own.font as usize]) else {
        return;
    };
    for (i, letter) in letters.iter().enumerate().filter(|l| l.1.char.is_uppercase()) {
        let same = |l: &Letter| l.char == letter.char && l.font as usize == best;
        if let Some(other) = letters.iter().position(same) {
            fits.iter_mut().for_each(|f| f.first[i] = other);
        }
    }
}

/// Texts that a line is compared with, as a tree, so that those with the same beginning share it.
pub struct Texts(Vec<TextNode>);

struct TextNode {
    letter: usize,
    /// Number of letters before.
    depth: usize,
    /// The next node that does not begin with this one.
    next: usize,
    /// Is this the end of a text?
    ends: bool,
}

impl Texts {
    pub fn new(mut texts: Vec<Vec<usize>>) -> Texts {
        texts.sort();
        let mut nodes: Vec<TextNode> = Vec::new();
        // The nodes of the last text
        let mut path: Vec<usize> = Vec::new();
        for text in texts.iter().filter(|t| !t.is_empty()) {
            let same = path
                .iter()
                .zip(text)
                .take_while(|(n, l)| nodes[**n].letter == **l)
                .count();
            for n in path.drain(same..) {
                nodes[n].next = nodes.len();
            }
            for (depth, &letter) in text.iter().enumerate().skip(same) {
                path.push(nodes.len());
                nodes.push(TextNode {
                    letter,
                    depth,
                    next: 0,
                    ends: false,
                });
            }
            nodes[path[path.len() - 1]].ends = true;
        }
        for n in path {
            nodes[n].next = nodes.len();
        }
        Texts(nodes)
    }

    pub fn one(text: Vec<usize>) -> Texts {
        Texts::new(vec![text])
    }
}

/// Reads the line as one of the given texts, also with the letter `end` after it: the `count` best ones that explain
/// more than `least`.
pub fn read_as(
    line: &Line,
    font: &Font,
    fits: &Fits,
    texts: &Texts,
    end: Option<usize>,
    count: usize,
    least: f32,
) -> Vec<(f32, Vec<Hit>)> {
    let gains = &fits.gains;
    // One for each letter of the text, and some that are not in use
    let mut tables: Vec<Table> = Vec::new();
    let mut letters: Vec<usize> = Vec::new();
    let mut out: Vec<(f32, Vec<Hit>)> = Vec::new();
    let mut i = 0;
    while let Some(node) = texts.0.get(i) {
        letters.truncate(node.depth);
        let letter = if node.depth == 0 {
            fits.first[node.letter]
        } else {
            node.letter
        };
        extend(font, gains, &letters, &mut tables, letter);
        letters.push(letter);
        let needed = if out.len() == count {
            out[count - 1].0
        } else {
            least.max(0.0)
        };
        let after = font.letters[letter].width.saturating_sub(OVERLAP);
        if !tables[node.depth].can_reach(needed, &fits.right[after.min(line.width)..]) {
            i = node.next;
            continue;
        }
        tables[node.depth].finish();
        i += 1;
        if !node.ends {
            continue;
        }
        let mut finish = |tables: &[Table], letters: &[usize]| {
            let last = letters.len() - 1;
            let all: usize = letters.iter().map(|&l| font.letters[l].width).sum();
            let totals = (2 * all >= line.width).then_some(&tables[last].totals);
            let best = totals.and_then(|t| t.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)));
            let Some((mut x, &total)) = best else {
                return;
            };
            let total = total - font.last[letters[last]];
            if total <= least.max(0.0) || out.len() == count && total <= out[count - 1].0 {
                return;
            }
            let mut hits = Vec::with_capacity(letters.len());
            for (k, &letter) in letters.iter().enumerate().rev() {
                let gain = gains[letter][x];
                hits.push(Hit { letter, x, gain });
                if k > 0 {
                    x = place_before(font, &tables[k - 1], (letters[k - 1], letter), x);
                }
            }
            hits.reverse();
            let place = out.partition_point(|o| o.0 >= total);
            out.insert(place, (total, hits));
            out.truncate(count);
        };
        finish(&tables, &letters);
        if let Some(end) = end {
            extend(font, gains, &letters, &mut tables, end);
            letters.push(end);
            finish(&tables, &letters);
        }
    }
    out
}

/// The best rows that end with a letter of a text in `read_as`.
#[derive(Default)]
struct Table {
    /// The best total for each column where the letter can begin
    totals: Vec<f32>,
    /// The best one up to each column. Only for texts that go on.
    most: Vec<f32>,
}

impl Table {
    /// Can one of the rows get more than `needed`? `right`: the most that can be gained behind each of them
    fn can_reach(&self, needed: f32, right: &[f32]) -> bool {
        // Whole blocks are faster than stopping at the first one.
        const BLOCK: usize = 16;
        let (inside, beyond) = self.totals.split_at(self.totals.len().min(right.len()));
        let any = |(totals, right): (&[f32], &[f32])| {
            let all = totals.iter().zip(right);
            all.fold(false, |found, (total, right)| found | (total + right > needed))
        };
        inside.chunks(BLOCK).zip(right.chunks(BLOCK)).any(any) || beyond.iter().any(|t| *t > needed)
    }

    fn finish(&mut self) {
        self.most.clear();
        let mut most = f32::NEG_INFINITY;
        self.most.extend(self.totals.iter().map(|&t| {
            most = if t > most { t } else { most };
            most
        }));
    }
}

/// Fills the table of the next letter in `read_as`. `before`: the letters that have one already
fn extend(font: &Font, gains: &[Vec<f32>], before: &[usize], tables: &mut Vec<Table>, letter: usize) {
    if tables.len() == before.len() {
        tables.push(Table::default());
    }
    let (done, new) = tables.split_at_mut(before.len());
    let (own, out) = (&gains[letter], &mut new[0].totals);
    out.clear();
    let (Some(table), Some(&last)) = (done.last(), before.last()) else {
        out.extend(own.iter().map(|g| g - font.first[letter]));
        return;
    };
    out.resize(own.len(), f32::NEG_INFINITY);
    let wide = font.letters[last].width;
    let pair = last * font.letters.len() + letter;
    let raise = |best: &mut f32, total: f32| *best = if total > *best { total } else { *best };
    // They touch or overlap.
    for (price, skip, first) in overlaps(font, wide, pair) {
        if skip < out.len() && first < table.totals.len() {
            let totals = out[skip..].iter_mut().zip(&table.totals[first..]);
            totals.for_each(|(best, t)| raise(best, t - price));
        }
    }
    // Anywhere before
    if let Some(&all) = table.most.last()
        && wide < out.len()
    {
        let (near, far) = out[wide..].split_at_mut(table.most.len().min(own.len() - wide));
        near.iter_mut().zip(&table.most).for_each(|(best, t)| raise(best, *t));
        far.iter_mut().for_each(|best| raise(best, all));
    }
    let price = font.follows[pair];
    out.iter_mut().zip(own).for_each(|(total, gain)| *total += gain - price);
}

/// The ways in which a letter can touch the one before, `wide` columns wide, or overlap with it: the price, and which columns
/// of both belong together, from the first ones on.
fn overlaps(font: &Font, wide: usize, pair: usize) -> impl Iterator<Item = (f32, usize, usize)> {
    let one = move |o: usize| {
        let skip = wide.saturating_sub(o);
        (font.shared[o - 1][pair], skip, (skip + o).saturating_sub(wide))
    };
    (1..=OVERLAP).map(one).filter(|o| o.0.is_finite())
}

/// Where the first letter of a pair begins if the second one begins at the column `x`, see [`extend`]. Only the rows that
/// are chosen in the end need it.
fn place_before(font: &Font, table: &Table, (last, letter): (usize, usize), x: usize) -> usize {
    let wide = font.letters[last].width;
    let mut best = (f32::NEG_INFINITY, 0);
    for (price, skip, first) in overlaps(font, wide, last * font.letters.len() + letter) {
        if let Some(place) = x.checked_sub(skip).map(|p| p + first)
            && let Some(t) = table.totals.get(place)
            && t - price > best.0
        {
            best = (t - price, place);
        }
    }
    let end = (x + 1).saturating_sub(wide).min(table.totals.len());
    let Some(most) = end.checked_sub(1).map(|k| table.most[k]).filter(|m| *m >= best.0) else {
        return best.1;
    };
    table.totals.iter().position(|t| *t == most).unwrap_or(0)
}

/// Other letters that explain the ink of a letter almost as well: for each hit the `count` best ones, with their places.
pub fn similar(font: &Font, fits: &Fits, hits: &[Hit], count: usize) -> Vec<Vec<Hit>> {
    let one = |h: &Hit| {
        let own = &font.letters[h.letter];
        let mut found: Vec<Hit> = Vec::new();
        for (letter, l) in font.letters.iter().enumerate() {
            if l.char == own.char || l.width.abs_diff(own.width) > 4 || l.initial && h.x > hits[0].x {
                continue;
            }
            let middle = h.x as i32 + (own.width as i32 - l.width as i32) / 2;
            let places = (middle - 2..=middle + 2).filter_map(|x| usize::try_from(x).ok());
            let gain = |x: usize| fits.gains[letter].get(x).map(|g| (*g, x));
            let best = places.filter_map(gain).max_by(|a, b| a.0.total_cmp(&b.0));
            found.extend(best.map(|(gain, x)| Hit { letter, x, gain }));
        }
        found.sort_by(|a, b| b.gain.total_cmp(&a.gain));
        found.truncate(count);
        found
    };
    hits.iter().map(one).collect()
}

/// Calls `f` with the pixels of the line and of a letter at the column `x`.
fn overlay(line: &Line, letter: &Letter, x: usize, mut f: impl FnMut(usize, usize)) {
    let first = line.baseline + line.dy - letter.top;
    for r in (0..letter.height).filter(|&r| (0..line.height as i32).contains(&(first + r as i32))) {
        f((first + r as i32) as usize * line.width + x, r * letter.width);
    }
}

/// Adds the ink of a letter at the column `x` to `ink`, which has the size of the line.
fn add(ink: &mut [f32], line: &Line, letter: &Letter, x: usize) {
    let n = letter.width.min(line.width.saturating_sub(x));
    overlay(line, letter, x, |i, j| {
        ink[i..i + n]
            .iter_mut()
            .zip(&letter.ink[j..j + n])
            .for_each(|(o, v)| *o += v);
    });
}

fn common(ink: &[f32], line: &Line, letter: &Letter, x: usize) -> f32 {
    let mut sum = 0.0;
    let n = letter.width.min(line.width - x);
    overlay(line, letter, x, |i, j| {
        sum += ink[i..i + n]
            .iter()
            .zip(&letter.ink[j..j + n])
            .map(|p| p.0 * p.1)
            .sum::<f32>();
    });
    sum
}

/// Share of the ink of a letter that is above the small letters. `right`: only that in the right half counts, because the
/// letter before reaches over the left one.
pub fn rise(line: &Line, font: &Font, hit: &Hit, right: bool) -> f32 {
    let l = &font.letters[hit.letter];
    let columns = hit.x + HALO..(hit.x + l.width - HALO).min(line.width);
    // The first row above them, with some room for blur
    let end = line.baseline + line.dy - X_HEIGHT as i32 - 2;
    // Dots end there, but letters of the line above come from farther up.
    let top = end - (0.7 * X_HEIGHT) as i32;
    let (mut above, mut higher, mut all) = (0.0, 0.0, 0.0);
    let half = if right { columns.len() / 2 } else { 0 };
    let sum = |row: &[f32]| row.iter().map(|v| v.max(0.0)).sum::<f32>();
    for y in 0..line.height {
        let row = &line.ink[y * line.width..][..line.width][columns.clone()];
        all += sum(row);
        above += if (y as i32) < end { sum(&row[half..]) } else { 0.0 };
        higher += if (y as i32) < top { sum(&row[half..]) } else { 0.0 };
    }
    if right && higher > 0.2 * above {
        return 0.0;
    }
    above / all.max(0.01)
}

/// The faintest row between the stroke of a letter like "!" or "i" and its dot, compared with the stroke, or 1 if nothing is
/// above it. `stroke` and `between` are rows above the baseline.
fn gap(line: &Line, font: &Font, hit: &Hit, stroke: std::ops::Range<i32>, between: std::ops::Range<i32>) -> f32 {
    let shares = shares(line, font, hit, stroke, between);
    // Letters differ in height, and white above them is no gap.
    let top = shares.iter().rposition(|s| *s > 0.5).unwrap_or(0);
    shares[..top].iter().copied().fold(1.0, f32::min)
}

/// Ink in each of the rows `between`, compared with that of the rows `stroke`; both count from the baseline up.
fn shares(
    line: &Line,
    font: &Font,
    hit: &Hit,
    stroke: std::ops::Range<i32>,
    between: std::ops::Range<i32>,
) -> Vec<f32> {
    let columns = hit.x + HALO..(hit.x + font.letters[hit.letter].width - HALO).min(line.width);
    let base = line.baseline + line.dy;
    let row = |up: i32| {
        let y = usize::try_from(base - up).ok().filter(|y| *y < line.height);
        y.map_or(0.0, |y| {
            line.ink[y * line.width..][columns.clone()]
                .iter()
                .map(|v| v.max(0.0))
                .sum::<f32>()
        })
    };
    let mean = (stroke.clone().map(row).sum::<f32>() / stroke.len() as f32).max(0.01);
    between.map(|up| row(up) / mean).collect()
}

/// Does a stroke end in a hook to the left like a "J"? The serifs of an "l" or "I" stand out on both sides.
fn has_hook(line: &Line, font: &Font, hit: &Hit) -> bool {
    /// Ink on the left side of its foot at least, and share of it on the right at most, in pixels and widths of a stroke
    const MIN_LEFT: f32 = 6.0;
    const MAX_RIGHT: f32 = 0.2;
    /// Ink in a column of a gap at most, in pixels of a stroke
    const GAP: f32 = 0.5;
    const REACH: usize = 5;
    let base = line.baseline + line.dy;
    let ink = |up: Range<i32>, x: usize| -> f32 {
        let rows = up.filter_map(|up| usize::try_from(base - up).ok().filter(|y| *y < line.height));
        rows.map(|y| line.ink[y * line.width + x].max(0.0)).sum()
    };
    let columns = hit.x + HALO..(hit.x + font.letters[hit.letter].width - HALO).min(line.width);
    let stroke = |x: usize| ink(6..14, x) / 8.0;
    let Some(center) = columns.max_by(|a, b| stroke(*a).total_cmp(&stroke(*b))) else {
        return false;
    };
    let wide = |x: &usize| stroke(*x) > 0.35 * stroke(center);
    let left = (0..=center).rev().take_while(wide).last().unwrap_or(center);
    let right = (center..line.width).take_while(wide).last().unwrap_or(center);
    let foot = |columns: Range<usize>| columns.map(|x| ink(-1..4, x)).sum::<f32>();
    // Behind a gap, the next letter begins.
    let end = (right + 1..(right + 1 + REACH).min(line.width)).take_while(|x| ink(-1..4, *x) > GAP * stroke(center));
    let sides = (
        foot(left.saturating_sub(REACH)..left),
        foot(right + 1..right + 1 + end.count()),
    );
    sides.0 > MIN_LEFT * stroke(center) && sides.1 < MAX_RIGHT * sides.0
}

/// Does a letter that ends at the baseline go on below it like a "g"? A mark or the line below stands apart from it.
pub fn has_tail(line: &Line, font: &Font, hit: &Hit) -> bool {
    /// Rows below the baseline, with some room for blur, and ink in each of them compared with those of the letter
    const ROWS: Range<i32> = -3..-1;
    const MIN_INK: f32 = 0.9;
    let below = shares(line, font, hit, 1..11, ROWS);
    below.iter().all(|s| *s > MIN_INK)
}

/// Does the foot of a "v" go on to the lower left, as in the "y" of italics?
pub fn has_slanted_tail(line: &Line, font: &Font, hit: &Hit) -> bool {
    /// Rows from the foot down, and the least ink there compared with the darkest place of the letter. Tails are thin.
    const ROWS: i32 = 4;
    const MIN_INK: f32 = 0.35;
    let base = line.baseline + line.dy;
    let ink = |up: i32, x: usize| {
        let y = usize::try_from(base - up).ok().filter(|y| *y < line.height);
        y.map_or(0.0, |y| line.ink[y * line.width + x])
    };
    let columns = hit.x + HALO..(hit.x + font.letters[hit.letter].width - HALO).min(line.width);
    let all = (2..X_HEIGHT as i32 - 1).flat_map(|up| columns.clone().map(move |x| (up, x)));
    let dark = MIN_INK * all.map(|(up, x)| ink(up, x)).fold(0.0, f32::max);
    // The dark columns of each row that belong to those above
    let mut foot: Vec<usize> = columns.filter(|&x| ink(2, x) > dark).collect();
    for up in (2 - ROWS..2).rev() {
        let near = |x: &usize| foot.iter().any(|f| (f.saturating_sub(2)..f + 2).contains(x));
        foot = (0..line.width).filter(near).filter(|&x| ink(up, x) > dark).collect();
    }
    !foot.is_empty()
}

/// Does the middle of an "o" have a bar, as in an "e"? However blurred an "o" is, its middle is the palest part of it.
pub fn has_bar(line: &Line, font: &Font, hit: &Hit) -> bool {
    /// Least ink of the bar compared with that of the arches above and below it. White paper is not quite even.
    const DARK: f32 = 0.5;
    /// Ink above the bar and below it at most, compared with that of the bar
    const ABOVE: f32 = 0.8;
    const BELOW: f32 = 0.9;
    let (from, width) = (hit.x + HALO, font.letters[hit.letter].width - 2 * HALO);
    let columns = from + width * 3 / 8..from + (width * 5).div_ceil(8);
    let rows: Vec<f32> = (0..=X_HEIGHT as i32)
        .map(|up| {
            let y = usize::try_from(line.baseline + line.dy - 1 - up)
                .ok()
                .filter(|y| *y < line.height);
            let ink = |x: usize| {
                y.filter(|_| x < line.width)
                    .map_or(0.0, |y| line.ink[y * line.width + x])
            };
            columns.clone().map(ink).sum()
        })
        .collect();
    let palest = |rows: &[f32]| rows.iter().copied().fold(f32::MAX, f32::min);
    let darkest = |rows: &[f32]| rows.iter().copied().fold(0.0, f32::max);
    let least = DARK * darkest(&rows[..3]).min(darkest(&rows[9..]));
    let is_bar = |bar: usize| {
        let ink = rows[bar];
        ink > least && palest(&rows[bar + 1..=10]) < ABOVE * ink && palest(&rows[1..bar]) < BELOW * ink
    };
    (4..=8).any(is_bar)
}

/// Unexplained ink where the dots of a letter are, compared with the mean of its columns, or nothing if it goes on farther
/// up, as in the line above. `left`: the ink that the letters do not explain.
fn dots(line: &Line, left: &[f32], font: &Font, hit: &Hit) -> f32 {
    let l = &font.letters[hit.letter];
    let columns = hit.x + HALO..(hit.x + l.width - HALO).min(line.width);
    let end = line.baseline + line.dy - X_HEIGHT as i32 - 2;
    let top = end - (0.7 * X_HEIGHT) as i32;
    let sum = |ink: &[f32], rows: std::ops::Range<i32>| {
        let rows = rows.start.max(0) as usize..rows.end.clamp(0, line.height as i32) as usize;
        let rows = rows.map(|y| &ink[y * line.width..][..line.width][columns.clone()]);
        rows.flatten().map(|v| v.max(0.0)).sum::<f32>()
    };
    let (above, higher, all) = (
        sum(left, top..end),
        sum(left, 0..top),
        sum(&line.ink, 0..line.height as i32),
    );
    if higher > 0.2 * above {
        0.0
    } else {
        above * columns.len() as f32 / all.max(0.01)
    }
}

/// The period, comma, colon or semicolon behind a word, judging by the ink there. `word`: its letters without the mark;
/// `mark`: the mark that was read. Nothing if the ink is something else or cannot tell.
pub fn mark_behind(line: &Line, font: &Font, word: &[Hit], mark: Option<&Hit>) -> Option<Option<char>> {
    /// Ink of a mark, and that of no mark at all, in pixels. Specks can be nearly as large as marks.
    const MARK: f32 = 4.0;
    const UNREAD: f32 = 5.0;
    const NONE: f32 = 1.2;
    const PALE: f32 = 2.5;
    /// Share of the ink that is below the baseline, measured on scans and photos: up to 0.07 for periods and at least
    /// 0.1 for commas, except for photos of curved paper.
    const COMMA: f32 = 0.13;
    const PERIOD: f32 = 0.08;
    /// Paper is not quite white.
    const PAPER: f32 = 0.04;
    /// Ink in the gap between a letter and a colon compared with them
    const GAPS: f32 = 0.5;
    /// Largest gap within a mark, in columns, and how much darker its columns are than those of a line
    const GAP: usize = 2;
    const LINE: f32 = 1.25;
    /// How close to its end a letter has ink below the baseline, like a "g" but unlike a "y"
    const HOOK: usize = 3;
    /// The arm of a letter reaches over at least so many columns.
    const ARM: usize = 2;
    /// Columns that the foot of a letter can have behind it
    const FOOT: usize = 2;
    let last = word.last()?;
    let shape = &font.letters[last.letter];
    let end = last.x + shape.width - HALO;
    // It can stand below the arm of the last letter, for example of a "y".
    let empty = |x: &usize| {
        let mut rows = shape.ink.chunks(shape.width).zip((0..shape.top).rev());
        rows.all(|(row, up)| up >= 4 || row[*x] < 0.15)
    };
    let below_arm = last.x + shape.width - (shape.width / 2..shape.width).rev().take_while(empty).count();
    let begin = mark.map_or(end.min(below_arm), |m| end.min(m.x + HALO));
    if begin >= line.width {
        return None;
    }
    let base = line.baseline + line.dy;
    let row = |y: i32| {
        let y = usize::try_from(y).ok().filter(|y| *y < line.height)?;
        line.faint.get(y * line.width + begin..(y + 1) * line.width)
    };
    let dark = |x: &usize| (base - 4..base + 6).filter_map(row).any(|r| r[*x] > 0.3);
    let mut columns: Vec<usize> = (0..line.width - begin).filter(dark).collect();
    // Below the arm of a capital, its foot can be wider than usual.
    // A period stands behind a gap.
    let foot = || columns.first() == Some(&0) && columns.windows(2).all(|p| p[1] == p[0] + 1);
    if begin + ARM < end && mark.is_none() && shape.char.is_uppercase() && foot() {
        return None;
    }
    // The line behind long syllables follows after a gap and goes on.
    let mut stop = line.width - begin;
    if columns.last() == Some(&(stop - 1))
        && let Some(i) = columns.windows(2).rposition(|p| p[1] - p[0] > GAP)
    {
        columns.truncate(i + 1);
        stop = stop.min(columns[i] + GAP);
    }
    // Tails reach a little farther to the left than dots.
    let hook = shape.ink.iter().enumerate().any(|(i, v)| {
        let (up, x) = (shape.top - (i / shape.width) as i32, i % shape.width);
        up < -1 && x + HALO + HOOK >= shape.width && *v > 0.3
    });
    // There, the end of a "g" has ink of its own.
    let left = if hook { 0 } else { 3 };
    let tail = columns.first().map_or(0, |x| x.saturating_sub(left))..columns.last().map_or(0, |x| x + 2);
    let ink_in = |rows: std::ops::Range<i32>, columns: std::ops::Range<usize>| {
        let columns = columns.start.min(stop)..columns.end.min(stop);
        let rows = rows.filter_map(row).flat_map(|r| &r[columns.clone()]);
        rows.map(|v| (v - PAPER).max(0.0)).sum::<f32>()
    };
    let ink = |rows: std::ops::Range<i32>| ink_in(rows, 0..line.width - begin);
    // The arms of letters like "r" reach over it, and the pale ends of others stand in front of it.
    let weight = |x: usize| (x as f32, ink_in(base - 4..base + 1, x..x + 1));
    let (sum, all) = columns
        .iter()
        .map(|&x| weight(x))
        .fold((0.0, 0.0), |a, w| (a.0 + w.0 * w.1, a.1 + w.1));
    let above = end
        .saturating_sub(begin)
        .max((sum / all.max(0.01) - 0.5).max(0.0) as usize);
    let ink_high = |rows: std::ops::Range<i32>| ink_in(rows, above..line.width - begin);
    let (high, low, below) = (
        ink_high(base - 12..base - 5),
        ink(base - 4..base + 1),
        ink_in(base + 1..base + 6, tail),
    );
    // Colons and semicolons have a gap between their dots, unlike exclamation marks.
    let two =
        high > 0.35 * low && ink_high(base - 7..base - 5) < 0.15 * high && ink_high(base - 17..base - 13) < 0.15 * high;
    if high > (0.25 * low).max(1.0) && !two || columns.len() as f32 > 0.8 * X_HEIGHT {
        return None;
    }
    // The line behind long syllables goes on, and it belongs to no word.
    let height = |x: usize| ink_in(base - 4..base + 1, x..x + 1);
    let edge = columns.first().copied().unwrap_or(0);
    let touches = columns.last().is_none_or(|x| x + GAP >= stop);
    if touches && stop == line.width - begin && height(stop - 1) > 0.3 {
        let line = columns.iter().all(|&x| height(x) < LINE * height(stop - 1));
        // Other marks than periods reach above or below it.
        let flat = high < 0.25 * low && below < PERIOD * (low + below);
        let period = mark.is_some_and(|m| font.letters[m.letter].char == '.');
        return (period && line && flat).then_some(None);
    }
    let own = |y: i32| {
        line.ink
            .get(y as usize * line.width + begin..(y as usize + 1) * line.width)
    };
    let own = (base - 4..base + 1).filter_map(own).flatten().any(|v| *v > 0.3);
    let share = below / (low + below).max(0.01);
    // Is there a gap between the letter and the mark?
    let column = |x: usize| {
        let all = (base - 12..base + 1).filter_map(|y| line.faint.get(y as usize * line.width + x));
        all.map(|v| (v - PAPER).max(0.0)).sum::<f32>()
    };
    let most = |all: std::ops::Range<usize>| all.map(column).fold(0.0, f32::max);
    let apart = (begin.saturating_sub(HALO)..(begin + 2).min(line.width)).any(|x| {
        let (letter, mark) = (
            most(x.saturating_sub(HALO)..x),
            most(x + 1..line.width.min(x + 1 + HALO)),
        );
        column(x) < GAPS * letter.min(mark)
    });
    let is_foot = columns.last().is_some_and(|x| *x < FOOT);
    match low {
        ..NONE if below < NONE => Some(None),
        // Small ones are darkest in their middle, while the end of a letter gets paler from the beginning. However dark the foot
        // of a letter is, it is narrower than a mark.
        MARK.. if mark.is_none() && (low < UNREAD || is_foot) && height(edge) >= height(edge + 1) => None,
        // Dots can be too pale to belong to the word.
        MARK.. if !own && columns.len() as f32 > 0.5 * X_HEIGHT => None,
        MARK.. if share > COMMA => Some(Some(if two { ';' } else { ',' })),
        // Of the two dots, one can be pale.
        PALE.. if two && apart && high > MARK => Some(Some(if share > COMMA { ';' } else { ':' })),
        // The end of a letter that is wider than usual has ink at all heights.
        MARK.. if two && mark.is_none() && columns.first() == Some(&0) => None,
        // Periods are more frequent.
        MARK.. if share < PERIOD || mark.is_none() => Some(Some(if two { ':' } else { '.' })),
        _ => None,
    }
}

/// How dark a letter may be.
const DARK: (f32, f32) = (0.7, 1.15);

/// How much ink a row of letters explains together, minus the prices. In contrast to [`read`], letters can stand between
/// two columns and be printed a bit lighter or darker, so that thin ones are not at a disadvantage.
pub fn explained(line: &Line, font: &Font, hits: &[Hit]) -> f32 {
    /// Price of each letter, so that few letters are better than many.
    const LETTER: f32 = 0.8;
    const STEPS: usize = 4;
    /// Price of a letter that is wider or narrower than usual.
    const WIDTH: f32 = 0.5;
    /// Price of a dot above a letter that has none, and how much ink it has compared with the mean of a column.
    const DOT: f32 = 3.0;
    const MIN_DOT: f32 = 0.5;
    let mut left = line.ink.clone();
    // Each letter is a mixture of its shapes at two columns.
    let put = |left: &mut Vec<f32>, l: &Letter, at: [(usize, f32); 2], sign: f32| {
        for (x, weight) in at.into_iter().filter(|a| a.1 != 0.0) {
            let n = l.width.min(line.width.saturating_sub(x));
            overlay(line, l, x, |i, j| {
                let own = l.ink[j..j + n].iter();
                left[i..i + n]
                    .iter_mut()
                    .zip(own)
                    .for_each(|(o, v)| *o += sign * weight * v);
            });
        }
    };
    // Wide letters differ most in their width from one font to the other.
    let wide = |h: &Hit| {
        let l = &font.letters[h.letter];
        let others = if "mwMW".contains(l.char) {
            &[0.92, 1.08][..]
        } else {
            &[]
        };
        let mut all = vec![l.clone()];
        all.extend(others.iter().map(|f| l.stretched(*f)));
        all
    };
    let shapes: Vec<Vec<Letter>> = hits.iter().map(wide).collect();
    let mut places: Vec<(usize, [(usize, f32); 2])> = hits.iter().map(|h| (0, [(h.x, 1.0), (h.x, 0.0)])).collect();
    for (l, at) in shapes.iter().zip(&places) {
        put(&mut left, &l[0], at.1, -1.0);
    }
    for _ in 0..2 {
        for ((h, shapes), place) in hits.iter().zip(&shapes).zip(&mut places) {
            put(&mut left, &shapes[place.0], place.1, 1.0);
            let mut best = (f32::MIN, *place);
            for (n, l) in shapes.iter().enumerate() {
                let energy = l.energy();
                let beside: f32 = l
                    .ink
                    .chunks(l.width)
                    .map(|r| r.windows(2).map(|p| p[0] * p[1]).sum::<f32>())
                    .sum();
                let from = h.x.saturating_sub(1);
                let columns: Vec<f32> = (from..=(h.x + 1).min(line.width - 1))
                    .map(|x| common(&left, line, l, x))
                    .collect();
                for k in 0..=(columns.len() - 1) * STEPS {
                    let (i, part) = (k / STEPS, (k % STEPS) as f32 / STEPS as f32);
                    let next = if part > 0.0 { columns[i + 1] } else { 0.0 };
                    let shared = (1.0 - part) * columns[i] + part * next;
                    let energy = energy - 2.0 * part * (1.0 - part) * (energy - beside);
                    let dark = (shared / energy.max(0.01)).clamp(DARK.0, DARK.1);
                    let gain = dark * (2.0 * shared - dark * energy);
                    let gain = gain - if n > 0 { WIDTH } else { 0.0 };
                    if gain > best.0 {
                        let x = from + i;
                        best = (gain, (n, [(x, dark * (1.0 - part)), (x + 1, dark * part)]));
                    }
                }
            }
            *place = best.1;
            put(&mut left, &shapes[place.0], place.1, -1.0);
        }
    }
    let n = font.letters.len();
    let mut price = WIDTH * places.iter().filter(|p| p.0 > 0).count() as f32;
    price += hits.first().map_or(0.0, |h| font.first[h.letter]) + hits.last().map_or(0.0, |h| font.last[h.letter]);
    price += LETTER * hits.len() as f32;
    price += hits
        .windows(2)
        .map(|p| font.follows[p[0].letter * n + p[1].letter])
        .sum::<f32>();
    let char = |h: &Hit| font.letters[h.letter].char;
    // A dot above a letter that has none. The arms of some capitals and of "f" can reach over the next letter.
    let dotted = |p: &&[Hit]| {
        let arm = "FKPTVWYfrt".contains(char(&p[0]));
        "acemnorsuvwxz".contains(char(&p[1])) && !arm && dots(line, &left, font, &p[1]) > MIN_DOT
    };
    price += DOT * hits.windows(2).filter(dotted).count() as f32;
    // An exclamation mark without a gap above its dot is an "l" or a "t", and an "l" with one is it at the end of a word. An
    // "l" with a gap further up is an "i".
    // A "j" without a gap below its dot is a "J", and such an "i" an "I".
    let solid = |h: &&Hit| match char(h) {
        '!' => gap(line, font, h, 9..15, 3..9) > 0.6,
        'l' if hits.len() > 1 && h.x == hits[0].x && has_hook(line, font, h) => true,
        'l' if h.x > hits[0].x && h.x == hits[hits.len() - 1].x && gap(line, font, h, 9..15, 3..9) < 0.3 => true,
        'l' => gap(line, font, h, 3..10, 11..17) < 0.3,
        // Within words of heavy print, the dot of an i can touch it.
        'i' if h.x > hits[0].x => false,
        'i' | 'j' => shares(line, font, h, 3..10, 11..17).iter().all(|s| *s > 0.6),
        _ => false,
    };
    price += DOT * hits.iter().filter(solid).count() as f32;
    price += DOT * odd_strokes(line, font, hits) as f32;
    line.energy() - left.iter().map(|v| v * v).sum::<f32>() - price
}

/// Verses of old songs and the most frequent words in German, English and Latin, split into syllables.
const SYLLABLES: [&str; 2] = [include_str!("syllables.txt"), include_str!("words.txt")];

/// Less common words. The frequencies of letters do not count them, because each one occurs only once.
const VOCABULARY: &str = include_str!("vocabulary.txt");

/// Words of credits and of notes for the performance
const CREDITS: &str = include_str!("credits.txt");

/// A syllable that is known, and where from
pub struct KnownSyllable {
    pub text: &'static str,
    /// In songs and other common words
    pub common: bool,
    /// It is a word of its own.
    pub word: bool,
    /// Words end with it.
    pub last: bool,
    /// The languages of these words, one bit for each of [`LANGUAGES`]
    pub languages: u8,
    /// It begins a German noun, which always has a capital.
    pub noun: bool,
    /// Words begin with it.
    pub first: bool,
    /// The syllable that follows in the same word
    pub next: Option<&'static str>,
}

pub const LANGUAGES: [&str; 3] = ["de", "en", "la"];

/// Lines of a list with their languages. Each one begins with these and a colon.
fn lines(list: &'static str) -> impl Iterator<Item = (u8, &'static str)> {
    let bit = |name: &str| LANGUAGES.iter().position(|l| *l == name).map_or(0, |i| 1 << i);
    list.lines().filter_map(move |line| {
        let (names, words) = line.split_once(": ")?;
        Some((names.split(' ').map(bit).sum(), words))
    })
}

/// Whole words for texts that are not sung, with their languages. The second value tells whether they are common.
pub fn known_words() -> impl Iterator<Item = (String, bool, u8)> {
    let lists = SYLLABLES.iter().map(|t| (*t, true)).chain([(VOCABULARY, false)]);
    let split = lists.flat_map(|(t, common)| lines(t).map(move |(languages, line)| (languages, line, common)));
    let whole = lines(CREDITS).map(|(languages, line)| (languages, line, true));
    split.chain(whole).flat_map(|(languages, line, common)| {
        let words = line.split(|c: char| !(c.is_alphabetic() || c == '\'' || c == '-'));
        let words = words.map(|w| w.replace('-', ""));
        words.filter(|w| !w.is_empty()).map(move |w| (w, common, languages))
    })
}

/// Is it a word or a year of a text that is not sung? With or without a capital.
pub fn is_prose_word(text: &str) -> bool {
    static WORDS: LazyLock<HashSet<String>> = LazyLock::new(|| {
        let terms = crate::directions::terms().map(str::to_string);
        known_words().map(|w| w.0.to_lowercase()).chain(terms).collect()
    });
    let year = text.len() == 4 && text.parse().is_ok_and(|n: u32| (1400..2100).contains(&n));
    year || WORDS.contains(&text.replace('’', "'").to_lowercase())
}

/// The syllables of songs and common words, and then those of less common ones.
pub fn known_syllables() -> impl Iterator<Item = KnownSyllable> {
    let lists = SYLLABLES.iter().map(|t| (*t, true)).chain([(VOCABULARY, false)]);
    let lines = lists.flat_map(|(t, common)| lines(t).map(move |(languages, line)| (languages, line, common)));
    let words = lines.flat_map(|(languages, line, common)| {
        let words = line.split(|c: char| !(c.is_alphabetic() || c == '\'' || c == '-'));
        words.filter(|w| !w.is_empty()).map(move |w| {
            let before = line[..w.as_ptr() as usize - line.as_ptr() as usize].trim_end();
            // The first word of a sentence has a capital as well.
            let first = before.is_empty() || before.ends_with(['.', '!', '?', ':']);
            let noun = languages == 1 && !first && w.starts_with(char::is_uppercase);
            (w, common, languages, noun)
        })
    });
    words.flat_map(|(w, common, languages, noun)| {
        let word = !w.contains('-');
        let syllables = w.split('-').filter(|t| !t.is_empty());
        let end = w.rsplit('-').next();
        let next = syllables.clone().skip(1).map(Some).chain([None]);
        syllables
            .zip(next)
            .enumerate()
            .map(move |(i, (text, next))| KnownSyllable {
                text,
                common,
                word,
                last: end == Some(text),
                languages,
                noun: noun && i == 0,
                first: i == 0,
                next,
            })
    })
}

/// The letters of narrow type, which has capitals that are narrower still.
pub(crate) fn with_narrow_capitals(letters: &[Letter]) -> Vec<Letter> {
    const NARROW: f32 = 0.75;
    let narrow = |l: &Letter| match l.char.is_uppercase() && !"IJ".contains(l.char) {
        true => l.stretched(NARROW),
        false => l.clone(),
    };
    letters.iter().map(narrow).collect()
}

/// Wider or narrower letters.
pub fn stretched(letters: &[Letter], factor: f32) -> Vec<Letter> {
    letters.iter().map(|l| l.stretched(factor)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ops::Range;

    const BASE: i32 = 24;
    const WIDTH: usize = 24;

    /// Ink in columns and in rows above the baseline, on white paper
    fn line(blocks: &[(Range<usize>, Range<i32>)]) -> Line {
        let mut ink = vec![0.0; WIDTH * 32];
        for (columns, rows) in blocks {
            for up in rows.clone() {
                let row = (BASE - up) as usize * WIDTH;
                ink[row + columns.start..row + columns.end].fill(1.0);
            }
        }
        Line {
            width: WIDTH,
            height: 32,
            baseline: BASE,
            dy: 0,
            faint: ink.clone(),
            ink,
        }
    }

    #[test]
    fn ink_spreads_to_its_neighbors() {
        let l = Letter::new('x', 4, 3, (0..12).map(|i| (i * 7 % 12) as f32 / 12.0).collect());
        let (width, height) = (3 + 2 * HALO as i32, 4 + 2 * HALO as i32);
        // The sum of the ink around a pixel, with a weight for each distance in columns and rows
        let around = |ink: &[f32], (w, h): (i32, i32), (x, y): (i32, i32), weight: &dyn Fn(i32) -> f32| -> f32 {
            let all = (0..w * h).map(|i| ink[i as usize] * weight(i % w - x) * weight(i / w - y));
            all.sum()
        };
        for edge in [0.4f32, 1.4] {
            let reach = if edge < BLURRED { 1 } else { (2.5 * edge).ceil() as i32 };
            let weight = |d: i32| match d.abs() {
                d if d > reach => 0.0,
                d if edge >= BLURRED => (-0.5 * (d as f32 / edge).powi(2)).exp(),
                0 => 1.0,
                _ => edge,
            };
            let all: f32 = (-reach..=reach).map(weight).sum();
            let ink: Vec<f32> = (0..width * height)
                .map(|i| (i % width - HALO as i32, i / width - HALO as i32))
                .map(|(x, y)| {
                    let inside = edge >= BLURRED || (0..3).contains(&x) && (0..4).contains(&y);
                    let sum = around(&l.ink, (3, 4), (x, y), &weight) / (all * all);
                    if inside { (1.2 * sum).min(1.0) } else { 0.0 }
                })
                .collect();
            let near = |d: i32| f32::from(d.abs() <= HALO as i32);
            let printed = print_one(&l, edge, 1.2);
            assert_eq!((printed.width, printed.height, printed.top), (7, 8, 6));
            for (i, v) in printed.ink.iter().enumerate() {
                let place = (i as i32 % width, i as i32 / width);
                let right = ink[i] - 0.8 * around(&ink, (width, height), place, &near) / 25.0;
                assert!((v - right).abs() < 1e-5, "{edge} {place:?}: {v} {right}");
            }
        }
    }

    /// Shapes and a line without any meaning
    fn noise() -> (Line, Font) {
        let mut seed = 7u32;
        let mut next = move || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 16) as f32 / 65536.0 - 0.4
        };
        let mut line = line(&[]);
        line.ink.iter_mut().for_each(|v| *v = next());
        let mut letter = |char: char, width: usize| {
            let ink = (0..width * 12).map(|_| next()).collect();
            Letter::new(char, 9, width, ink)
        };
        let letters = vec![letter('a', 6), letter('b', 8), letter('m', 15)];
        (line, Font::without_prices(letters))
    }

    #[test]
    fn letters_explain_the_ink_below_them() {
        let (line, font) = noise();
        let fits = Fits::new(&line, &font, 1);
        for (l, gains) in font.letters.iter().zip(&fits.gains) {
            assert_eq!(gains.len(), WIDTH + 1 - l.width);
            for (x, gain) in gains.iter().enumerate() {
                let mut error = 0.0;
                for (i, v) in l.ink.iter().enumerate().filter(|v| v.1.abs() > 0.02) {
                    let row = (BASE + 1 - l.top) as usize + i / l.width;
                    let ink = line.ink.get(row * WIDTH + x + i % l.width);
                    error += 2.0 * v * ink.copied().unwrap_or(0.0);
                }
                assert!((error - l.energy() - gain).abs() < 1e-3, "{} at {x}", l.char);
            }
        }
    }

    #[test]
    fn letters_share_the_ink_where_they_overlap() {
        let (_, font) = noise();
        for (i, a) in font.letters.iter().enumerate() {
            for (k, b) in font.letters.iter().enumerate() {
                for o in 1..=OVERLAP {
                    assert_eq!(font.shared[o - 1][i * font.letters.len() + k], shared(a, b, o));
                }
            }
        }
    }

    #[test]
    fn a_text_is_read_at_the_best_places() {
        let (line, font) = noise();
        let fits = Fits::new(&line, &font, 0);
        let (first, second) = (&fits.gains[0], &fits.gains[1]);
        let wide = font.letters[0].width;
        let mut best = (f32::MIN, 0, 0);
        for (x, a) in first.iter().enumerate() {
            for (y, b) in second.iter().enumerate().skip((x + wide).saturating_sub(OVERLAP)) {
                let overlap = (x + wide).saturating_sub(y);
                let twice = overlap.checked_sub(1).map_or(0.0, |o| font.shared[o][1]);
                if a + b - twice > best.0 {
                    best = (a + b - twice, x, y);
                }
            }
        }
        // Even if the ink says something else
        let fits = Fits {
            right: vec![1e6; WIDTH + 1],
            gains: fits.gains.iter().map(|g| g.iter().map(|v| v + 1e3).collect()).collect(),
            first: (0..font.letters.len()).collect(),
        };
        let found = read_as(&line, &font, &fits, &Texts::one(vec![0, 1]), None, 1, 0.0);
        let places: Vec<usize> = found[0].1.iter().map(|h| h.x).collect();
        assert_eq!(places, [best.1, best.2]);
        assert!((found[0].0 - 2e3 - best.0).abs() < 0.01);
    }

    /// An "l" that is two columns wide, in columns 6 to 7
    fn stroke() -> (Font, Hit) {
        let (width, height) = (2 + 2 * HALO, 17);
        let letter = Letter {
            char: 'l',
            top: 16,
            width,
            height,
            ink: vec![1.0; width * height],
            font: 0,
            initial: false,
            dots: 0,
        };
        let hit = Hit {
            letter: 0,
            x: 6 - HALO,
            gain: 0.0,
        };
        (Font::without_prices(vec![letter]), hit)
    }

    #[test]
    fn a_j_without_a_dot_is_a_capital() {
        let (font, hit) = stroke();
        let solid = |blocks: &[(Range<usize>, Range<i32>)]| {
            let shares = shares(&line(blocks), &font, &hit, 3..10, 11..17);
            shares.iter().all(|s| *s > 0.6)
        };
        assert!(solid(&[(6..8, 0..17)]), "J");
        assert!(!solid(&[(6..8, 0..12), (6..8, 15..17)]), "j");
        assert!(!solid(&[(6..8, 0..13)]), "j with a dot that is too pale");
    }

    #[test]
    fn an_i_without_a_dot_is_a_capital() {
        let (font, hit) = stroke();
        let small = Letter {
            char: 'i',
            ..font.letters[0].clone()
        };
        let price = |blocks: &[(Range<usize>, Range<i32>)], x: usize| {
            let small = Font::without_prices(vec![small.clone()]);
            let hits = [0, x].map(|x| Hit {
                letter: 0,
                x: hit.x + x,
                gain: 0.0,
            });
            let hits = if x == 0 { &hits[..1] } else { &hits[..] };
            explained(&line(blocks), &font, hits) - explained(&line(blocks), &small, hits)
        };
        // The stroke of an I has no gap.
        assert!(price(&[(6..8, 0..17)], 0) > 1.0);
        assert!(price(&[(6..8, 0..12), (6..8, 15..17)], 0) < 0.1);
        // Behind another letter, it can be the dot of heavy print.
        let two = [(6..8, 0..12), (6..8, 15..17), (14..16, 0..17)];
        assert!(price(&two, 8) < 0.1);
    }

    #[test]
    fn letters_of_known_words_are_not_the_misread_ones() {
        // Two letters that differ in a bar, and the page prints the first one a bit like the second one.
        let letter = |c: char, bar: f32| {
            let ink = (0..60).map(|i| {
                if i % 6 < 2 {
                    1.0
                } else if i / 6 == 5 {
                    bar
                } else {
                    0.0
                }
            });
            Letter::new(c, 10, 6, ink.collect())
        };
        let built_in = [letter('e', 1.0), letter('o', 0.0)];
        let page = [Some(letter('e', 0.3)), Some(letter('o', 0.3))];
        // Without any known words, the more similar one is right.
        assert_eq!(misread(&page, &built_in, &[0, 0]), [true, false]);
        assert_eq!(misread(&page, &built_in, &[20, 1]), [false, true]);
    }

    #[test]
    fn only_wide_capitals_get_narrower() {
        let letters: Vec<Letter> = "AIa".chars().map(|c| Letter::new(c, 1, 20, vec![1.0; 20])).collect();
        let widths: Vec<usize> = with_narrow_capitals(&letters).iter().map(|l| l.width).collect();
        assert_eq!(widths, [15, 20, 20]);
    }

    #[test]
    fn capitals_come_from_one_font() {
        let shape = |(char, font)| Letter {
            font,
            ..Letter::new(char, 1, 2, vec![1.0; 2])
        };
        let letters = [('B', 1), ('H', 1), ('b', 1), ('B', 0), ('H', 0), ('B', 2), ('H', 2)].map(shape);
        let chosen = |lines: &[[f32; 7]]| {
            let fits = |gains: &[f32; 7]| Fits {
                gains: gains.iter().map(|g| vec![0.0, *g]).collect(),
                right: Vec::new(),
                first: (0..7).collect(),
            };
            let mut fits: Vec<Fits> = lines.iter().map(fits).collect();
            choose_capitals(&mut fits, &letters);
            assert!(fits.iter().all(|f| f.first == fits[0].first));
            fits.swap_remove(0).first
        };
        // The "B" of the second font fits one line best, but the other one fits both.
        let other = [[2.0, 5.0, 1.0, 9.0, 1.0, 6.0, 8.0], [2.0, 5.0, 1.0, 1.0, 1.0, 6.0, 8.0]];
        assert_eq!(chosen(&other), [5, 6, 2, 5, 6, 5, 6]);
        // A little better can be luck.
        let near = [[2.0, 5.0, 1.0, 1.0, 1.0, 1.0, 5.2]];
        assert_eq!(chosen(&near), [0, 1, 2, 3, 4, 5, 6]);
        // The other fonts have only capitals, which tell nothing about lines with small letters.
        let small = [[2.0, 5.0, 9.0, 1.0, 1.0, 1.0, 8.0], [2.0, 5.0, 1.0, 1.0, 1.0, 1.0, 5.1]];
        assert_eq!(chosen(&small), [0, 1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn a_capital_j_has_a_hook_and_a_g_a_tail() {
        let (font, _) = stroke();
        // The stroke of the letter, and what else belongs to it
        let with = |more: &[(Range<usize>, Range<i32>)]| line(&[&[(10..12, 0..18)], more].concat());
        let hit = Hit {
            letter: 0,
            x: 10 - HALO,
            gain: 1.0,
        };
        let hook = |more: &[(Range<usize>, Range<i32>)]| has_hook(&with(more), &font, &hit);
        assert!(hook(&[(5..10, 0..3)]));
        assert!(!hook(&[(5..10, 0..3), (12..17, 0..3)]) && !hook(&[(12..17, 0..3)]) && !hook(&[]));
        // The next letter is near.
        assert!(hook(&[(5..10, 0..3), (14..17, 0..12)]));
        let tail = |more: &[(Range<usize>, Range<i32>)]| has_tail(&with(more), &font, &hit);
        assert!(tail(&[(10..12, -5..0)]) && !tail(&[]));
        // The letters of the line below
        assert!(!tail(&[(10..12, -5..-2)]));
        // Such a stroke is no "l", but the first letter of "Ja".
        let gain = |char: char, more: &[(Range<usize>, Range<i32>)]| {
            let mut letters = font.letters.clone();
            letters[0].char = char;
            let next = Hit { x: 20, ..hit };
            explained(&with(more), &Font::without_prices(letters), &[hit, next])
        };
        let foot = [(5..10, 0..3)];
        assert!(gain('J', &foot) > gain('l', &foot) + 2.0 && gain('J', &[]) < gain('l', &[]) + 2.0);
    }

    #[test]
    fn words_can_stand_lower_than_their_line() {
        let (font, _) = stroke();
        let far = |rows: Range<i32>| read_far(&line(&[(6 - HALO..8 + HALO, rows)]), &font).map(|f| f.1);
        // The rows count from the baseline up.
        assert_eq!(far(-3..14), Some(3));
        assert_eq!(far(0..2), None);
    }

    #[test]
    fn dots_have_a_gap() {
        let (font, hit) = stroke();
        let gap = |blocks: &[(Range<usize>, Range<i32>)]| gap(&line(blocks), &font, &hit, 3..10, 11..17);
        assert!(gap(&[(6..8, 0..17)]) > 0.9, "l");
        assert!(gap(&[(6..8, 0..12), (6..8, 15..17)]) < 0.1, "i");
        assert!(gap(&[(6..8, 0..13)]) > 0.9, "a short l");
    }

    #[test]
    fn marks_are_measured() {
        let (font, hit) = stroke();
        let mark = |blocks: &[(Range<usize>, Range<i32>)]| {
            let word = [&[(6..8, 0..17)][..], blocks].concat();
            mark_behind(&line(&word), &font, &[hit], None)
        };
        let dot = |y: i32| (12..15, y..y + 3);
        assert_eq!(mark(&[]), Some(None));
        assert_eq!(mark(&[dot(0)]), Some(Some('.')));
        assert_eq!(mark(&[dot(0), (13..15, -3..0)]), Some(Some(',')));
        assert_eq!(mark(&[dot(0), dot(8)]), Some(Some(':')));
        // Lines behind long syllables go on.
        assert_eq!(mark(&[(12..WIDTH, 0..2)]), None);
        assert_eq!(mark(&[dot(0), (19..WIDTH, 0..2)]), Some(Some('.')));
        // The end of the letter has a gap behind it as well.
        assert_eq!(mark(&[(8..9, 0..3), dot(0)]), Some(Some('.')));
        // The line behind it can be too pale to be seen as one.
        assert_eq!(mark(&[dot(0), (WIDTH - 1..WIDTH, 0..2)]), Some(Some('.')));
        // The pale end of the letter in front of a period, and a letter that is wider than usual
        assert_eq!(mark(&[(8..9, 5..12), (11..14, 0..3)]), Some(Some('.')));
        assert_eq!(mark(&[(8..10, 0..3), (8..10, 8..11)]), None);
        // The lower dot of a colon can be pale.
        assert_eq!(mark(&[(11..13, 0..2), (11..14, 8..11)]), Some(Some(':')));
        assert_eq!(mark(&[(8..9, 0..3), (9..10, 0..2)]), None);
        assert_eq!(mark(&[(8..9, 0..4), (9..10, 0..2)]), None);
        assert_eq!(mark(&[(8..9, 0..4), (9..11, 0..2)]), Some(Some('.')));
        assert_eq!(mark(&[(10..11, 0..1), (11..12, 0..3), (12..13, 0..1)]), Some(Some('.')));
    }

    #[test]
    fn marks_can_stand_below_an_arm() {
        let width = 14;
        // An arm above the right half
        let ink = |i: usize| (i % width < 7 || i / width < 10) as u8 as f32;
        let y = Letter {
            char: 'y',
            top: 14,
            width,
            height: 14,
            ink: (0..width * 14).map(ink).collect(),
            ..stroke().0.letters[0].clone()
        };
        let font = Font::without_prices(vec![y]);
        let hit = Hit {
            letter: 0,
            x: 0,
            gain: 0.0,
        };
        let word = [(2..6, 0..12), (6..12, 6..12)];
        let mark = |blocks: &[(Range<usize>, Range<i32>)]| {
            mark_behind(&line(&[&word[..], blocks].concat()), &font, &[hit], None)
        };
        assert_eq!(mark(&[]), Some(None));
        assert_eq!(mark(&[(9..12, 0..3)]), Some(Some('.')));
        assert_eq!(
            mark(&[(9..12, 0..3), (10..12, -3..0), (17..WIDTH, 0..2)]),
            Some(Some(','))
        );
        // A capital can have a wide foot instead.
        assert_eq!(mark(&[(6..10, 0..3)]), Some(Some('.')));
        let y = Letter {
            char: 'Y',
            ..font.letters[0].clone()
        };
        let font = Font::without_prices(vec![y]);
        let word = line(&[&word[..], &[(6..10, 0..3)]].concat());
        assert_eq!(mark_behind(&word, &font, &[hit], None), None);
        let word = [&[(0..8, 0..12), (0..2, 12..20)][..], &[(6..7, 0..3), (9..12, 0..3)]].concat();
        assert_eq!(mark_behind(&line(&word), &font, &[hit], None), Some(Some('.')));
    }

    #[test]
    fn the_end_of_a_g_is_no_tail() {
        let width = 14;
        // It reaches below the baseline at its end, or only at its beginning like a "y".
        let letter = |char: char, hook: Range<usize>| {
            let ink = |i: usize| (i / width < 14 && i % width < 10 || hook.contains(&(i % width))) as u8 as f32;
            Letter {
                char,
                top: 14,
                width,
                height: 20,
                ink: (0..width * 20).map(ink).collect(),
                ..stroke().0.letters[0].clone()
            }
        };
        let hit = Hit {
            letter: 0,
            x: 0,
            gain: 0.0,
        };
        let mut line = line(&[(2..12, 0..14), (14..17, 0..3)]);
        for row in line.faint.chunks_mut(WIDTH).skip(BASE as usize + 1).take(5) {
            row[11..14].fill(0.25);
        }
        let mark = |letter: Letter| mark_behind(&line, &Font::without_prices(vec![letter]), &[hit], None);
        assert_eq!(mark(letter('g', 0..13)), Some(Some('.')));
        assert_eq!(mark(letter('y', 0..5)), Some(Some(',')));
    }

    #[test]
    fn covered_strokes_keep_their_shape() {
        // The bar of an "f" that reaches into the next letter
        let shape = |char: char, width: usize, black: &dyn Fn(usize, usize) -> bool| Letter {
            char,
            top: 16,
            width,
            height: 16,
            ink: (0..width * 16)
                .map(|i| black(i % width, 15 - i / width) as u8 as f32)
                .collect(),
            ..stroke().0.letters[0].clone()
        };
        let f = shape('f', 10, &|x, up| (2..4).contains(&x) || (2..8).contains(&x) && up == 9);
        let r = shape('r', 8, &|x, up| (2..6).contains(&x) && up < 10);
        let font = Font::without_prices(vec![f, r]);
        let line = line(&[(4..6, 0..16), (4..12, 9..10), (8..12, 0..10)]);
        let hits = [(0, 2), (1, 6)].map(|(letter, x)| Hit { letter, x, gain: 1.0 });
        let learned = font.adapted(&mut font.letters.clone(), &[], &vec![(&line, &hits[..]); 25], 25);
        let ink = |up: usize, x: usize| learned[0].ink[(15 - up) * 10 + x];
        assert!(ink(9, 6) > 0.7, "{}", ink(9, 6));
        assert!(ink(5, 6).abs() < 0.2, "{}", ink(5, 6));
    }

    #[test]
    fn letters_are_learned_without_the_ones_beside_them() {
        let letter = |char: char, width: usize, height: i32| {
            let ink = |i: usize| (2..width - 2).contains(&(i % width)) as u8 as f32;
            Letter {
                char,
                top: height,
                width,
                height: height as usize,
                ink: (0..width * height as usize).map(ink).collect(),
                ..stroke().0.letters[0].clone()
            }
        };
        let font = Font::without_prices(vec![letter('l', 8, 16), letter('a', 10, 10)]);
        // The "a" always reaches into the box of the "l".
        let line = line(&[(4..8, 0..16), (8..14, 0..10)]);
        let hits = [(0, 2), (1, 6)].map(|(letter, x)| Hit { letter, x, gain: 1.0 });
        let read = vec![(&line, &hits[..]); 6];
        let learned = font.adapted(&mut font.letters.clone(), &[], &read, 6);
        let ink = |l: &Letter, up: usize, x: usize| l.ink[(l.height - 1 - up) * l.width + x];
        assert!(ink(&learned[0], 5, 3) > 0.5, "the stroke itself");
        assert!(ink(&learned[0], 5, 6).abs() < 0.2, "{}", ink(&learned[0], 5, 6));
    }

    /// A letter of a few strokes, with their columns and their rows above the baseline
    fn small_letter(char: char, width: usize, strokes: &[(Range<usize>, Range<usize>)]) -> Letter {
        let black = |i: usize| {
            let (x, up) = (i % width, 9 - i / width);
            strokes.iter().any(|s| s.0.contains(&x) && s.1.contains(&up)) as u8 as f32
        };
        Letter::new(char, 10, width, (0..10 * width).map(black).collect())
    }

    #[test]
    fn doubtful_letters_count_little() {
        let ring = [(2..4, 0..10), (2..10, 0..2), (2..10, 8..10), (8..10, 5..10)];
        let o = small_letter('o', 12, &[&ring[..], &[(8..10, 2..5)]].concat());
        let e = small_letter('e', 12, &[&ring[..], &[(4..8, 4..6)]].concat());
        // The lowest row of a letter is right above the baseline.
        let ring = [(4..6, 1..11), (4..12, 1..3), (4..12, 9..11), (10..12, 6..11)];
        let clear = line(&[&ring[..], &[(10..12, 3..6)]].concat());
        let doubtful = line(&[&ring[..], &[(10..12, 4..6), (6..8, 5..7)]].concat());
        let sign = small_letter('©', 12, &[(2..10, 0..10)]);
        let font = Font::without_prices(vec![o.clone(), e, sign]);
        let hits = [Hit {
            letter: 0,
            x: 2,
            gain: 1.0,
        }];
        let learned = |count: usize, sure: usize| {
            let mut read = vec![(&doubtful, &hits[..]); 6];
            read.extend(vec![(&clear, &hits[..]); count]);
            let learned = font.adapted(&mut font.letters.clone(), &[], &read, sure);
            difference(&learned[0], &o)
        };
        // Known words count fully.
        let (unknown, known) = (learned(6, 0), learned(6, 12));
        assert!(unknown < 0.6 * known, "{unknown} {known}");
    }

    #[test]
    fn one_letter_more_changes_a_shape_only_a_little() {
        let bar = [(2..4, 0..10)];
        let l = small_letter('l', 12, &bar);
        let sign = small_letter('©', 12, &[(2..10, 0..10)]);
        let font = Font::without_prices(vec![l, sign]);
        // Printed with a foot
        let line = line(&[(4..6, 1..11), (4..12, 1..3)]);
        let hits = [Hit {
            letter: 0,
            x: 2,
            gain: 1.0,
        }];
        // Ink of the foot
        let learned = |count: usize, sure: usize| {
            let read = vec![(&line, &hits[..]); count];
            font.adapted(&mut font.letters.clone(), &[], &read, sure)[0].ink[9 * 12 + 6]
        };
        let all: Vec<f32> = (0..=20).map(|count| learned(count, 0)).collect();
        assert!(all.is_sorted() && all[20] > 0.5, "{all:?}");
        assert!(all.windows(2).all(|w| w[1] - w[0] < 0.2), "{all:?}");
        assert!(learned(6, 6) > learned(6, 0) + 0.1, "known words count more");
    }

    #[test]
    fn letters_that_were_taken_for_others_are_found_in_other_fonts() {
        let c = small_letter('c', 12, &[(2..4, 0..10), (2..10, 0..2), (2..10, 8..10)]);
        let bars = |to: usize| [0..2, 4..6, 8..10].map(|rows| (2..to, rows));
        let s = |width: usize| {
            let sides = [(width - 4..width - 2, 0..6), (2..4, 4..10)];
            small_letter('s', width, &[&bars(width - 2)[..], &sides].concat())
        };
        // The "s" of this font is much narrower than the printed one.
        let (narrow, wide) = (s(8), s(12));
        // The lowest row of a letter is right above the baseline.
        let strokes = [
            (4..12, 1..3),
            (4..12, 5..7),
            (4..12, 9..11),
            (10..12, 1..7),
            (4..6, 5..11),
        ];
        let line = line(&strokes);
        let mut built_in = vec![c.clone(), narrow];
        let others = [wide.clone()];
        let hit = |letter: usize| {
            [Hit {
                letter,
                x: 2,
                gain: 1.0,
            }]
        };
        let read = |letter: usize, font: &Font, built_in: &mut [Letter]| {
            font.adapted(built_in, &others, &[(&line, &hit(letter)[..]); 6], 6)
        };
        let first = read(0, &Font::without_prices(built_in.clone()), &mut built_in);
        assert!(difference(&first[1], &wide) < 0.1, "the printed one");
        assert!(difference(&first[0], &c) < difference(&first[0], &wide), "still a c");
        // Capitals of the page can be wider as well.
        let round = small_letter('O', 12, &[(2..4, 2..8), (8..10, 2..8), (4..8, 0..2), (4..8, 8..10)]);
        let d = |right: usize| {
            let bars = [0..2, 8..10].map(|rows| (2..right - 1, rows));
            small_letter(
                'D',
                right + 4,
                &[&[(2..4, 0..10), (right..right + 2, 1..9)][..], &bars].concat(),
            )
        };
        let printed = d(8);
        let medians = [
            Some(Letter {
                char: 'O',
                ..printed.clone()
            }),
            None,
        ];
        let taken = |narrow: Letter, counts: [usize; 2]| taken_for(&medians, &[round.clone(), narrow], &[], &counts);
        assert_eq!(taken(printed.stretched(0.86), [9, 0]), [(0, 1)]);
        // A letter that the page has besides
        assert!(taken(printed.stretched(0.86), [9, 5]).is_empty());
        // It takes the place of every shape of this letter, as only one of them is kept.
        {
            let rows = [(4..6, 1..11), (10..12, 2..10), (4..9, 1..3), (4..9, 9..11)];
            let other = Letter {
                font: 1,
                ..printed.stretched(1.2)
            };
            let mut built_in = vec![round.clone(), printed.stretched(0.86), other];
            let line = self::line(&rows);
            let font = Font::without_prices(built_in.clone());
            let learned = font.adapted(&mut built_in, &[], &[(&line, &hit(0)[..]); 6], 6);
            assert!(
                learned[1..]
                    .iter()
                    .all(|l| l.char == 'D' && difference(l, &printed) < 0.05)
            );
        }
        // Now it is read as an "s", and stays one.
        let second = read(1, &Font::without_prices(first), &mut built_in);
        assert!(difference(&second[1], &wide) < 0.1, "{}", difference(&second[1], &wide));
    }
}

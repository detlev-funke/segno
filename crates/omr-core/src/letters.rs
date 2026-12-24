//! Reads printed text without ML: a line is explained as a row of letter shapes from free book fonts, so that as little
//! ink as possible remains unexplained. The shapes adapt to the letters of the page.

/// Shape of a letter: gray image of its ink, 0..1.
#[derive(Clone, Debug)]
pub struct Letter {
    pub char: char,
    /// Height of the top row above the baseline, in pixels.
    pub top: i32,
    pub width: usize,
    pub height: usize,
    pub ink: Vec<f32>,
}

impl Letter {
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
        }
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
}

/// Compares ink with its surroundings, so that white gaps count as much as strokes and bold print does not matter.
fn sharpened(ink: &[f32], width: usize) -> Vec<f32> {
    const RADIUS: i32 = HALO as i32;
    const SHARE: f32 = 0.8;
    let (w, h) = (width as i32, (ink.len() / width) as i32);
    let across: Vec<f32> = (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let row = &ink[(y * w) as usize..((y + 1) * w) as usize];
            row[(x - RADIUS).max(0) as usize..(x + RADIUS + 1).min(w) as usize]
                .iter()
                .sum()
        })
        .collect();
    let mean = |i: i32| {
        let (x, y) = (i % w, i / w);
        let rows = (y - RADIUS).max(0)..(y + RADIUS + 1).min(h);
        rows.map(|y| across[(y * w + x) as usize]).sum::<f32>() / ((2 * RADIUS + 1) * (2 * RADIUS + 1)) as f32
    };
    (0..w * h).map(|i| ink[i as usize] - SHARE * mean(i)).collect()
}

/// Ink influences its surroundings so far, see [`sharpened`].
pub(crate) const HALO: usize = 2;

impl Line {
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
    let c = c.to_lowercase().next().unwrap_or(c);
    let c = match c {
        'é' | 'è' => 'e',
        'à' => 'a',
        'ç' => 'c',
        'ñ' => 'n',
        c => c,
    };
    CLASSES.chars().position(|k| k == c).unwrap_or(0)
}

impl Language {
    fn new() -> Language {
        /// Share of the pairs of letters that do not occur in the verses.
        const UNKNOWN: f32 = 4.0;
        let n = CLASSES.chars().count();
        let mut pairs = vec![0.0f32; n * n];
        let mut single = vec![1.0f32; n];
        let mut before = 0;
        for c in include_str!("syllables.txt").chars() {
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
    fn price(&self, before: Option<char>, c: Option<char>) -> f32 {
        const PRICE: f32 = 0.2;
        const WEIGHT: f32 = 1.3;
        let n = CLASSES.chars().count();
        let of = |c: Option<char>| c.map_or(0, class);
        let first = before.is_none_or(|b| !b.is_alphanumeric());
        let inside = before.is_some_and(|b| !b.is_alphabetic() && !"’'(„“".contains(b));
        let extra = match c {
            None => 0.0,
            // Punctuation and numbers end a word.
            Some(c) if c.is_alphabetic() && inside => 25.0,
            // Looks like a small l in many fonts.
            Some('I') => 12.0,
            Some('A'..='Z' | 'Ä' | 'Ö' | 'Ü') if first => 0.5,
            Some('A'..='Z' | 'Ä' | 'Ö' | 'Ü') => 9.0,
            Some('a'..='z' | 'ä' | 'ö' | 'ü' | 'ß') => 0.0,
            Some('.' | ',') => 1.0,
            Some('!' | ':' | ';' | '?' | '’') => 5.0,
            Some('0'..='9') if first => 7.0,
            Some(_) => 15.0,
        };
        let pair = (of(before), of(c));
        // Several punctuation marks, or one alone
        let cost = if pair == (0, 0) {
            1.0
        } else {
            self.costs[pair.0 * n + pair.1]
        };
        PRICE * (extra + WEIGHT * cost)
    }
}

/// How much ink the letter explains at each column where it can begin.
fn gains(line: &Line, letter: &Letter, dy: i32) -> Vec<f32> {
    let n = (line.width + 1).saturating_sub(letter.width);
    let mut out = vec![-letter.energy(); n];
    for (r, row) in letter.ink.chunks(letter.width).enumerate().filter(|_| n > 0) {
        let y = line.baseline + dy - letter.top + r as i32;
        if y < 0 || y >= line.height as i32 {
            continue;
        }
        let ink = &line.ink[y as usize * line.width..][..line.width];
        for (dx, &t) in row.iter().enumerate().filter(|t| t.1.abs() > 0.02) {
            for (o, i) in out.iter_mut().zip(&ink[dx..]) {
                *o += 2.0 * t * i;
            }
        }
    }
    out
}

/// Letters can overlap by so many columns.
const OVERLAP: usize = 7;

/// Letters of one font, prepared for reading.
pub struct Font {
    pub letters: Vec<Letter>,
    /// Ink that two letters share if the second one (column) begins 1, 2, ... columns before the end of the first (row).
    shared: [Vec<f32>; OVERLAP],
    /// Price of a letter (column) after another one (row), and at the beginning and the end.
    follows: Vec<f32>,
    first: Vec<f32>,
    last: Vec<f32>,
}

impl Font {
    pub fn new(letters: Vec<Letter>) -> Font {
        let shared = std::array::from_fn(|o| {
            letters
                .iter()
                .flat_map(|a| letters.iter().map(move |b| shared(a, b, o + 1)))
                .collect()
        });
        let language = Language::new();
        let price = |a: Option<&Letter>, b: Option<&Letter>| language.price(a.map(|l| l.char), b.map(|l| l.char));
        Font {
            shared,
            follows: letters
                .iter()
                .flat_map(|a| letters.iter().map(move |b| (a, b)))
                .map(|(a, b)| price(Some(a), Some(b)))
                .collect(),
            first: letters.iter().map(|l| price(None, Some(l))).collect(),
            last: letters.iter().map(|l| price(Some(l), None)).collect(),
            letters,
        }
    }

    /// The same letters with the shapes that they have on the page, as far as they were read often enough.
    pub fn adapted(&self, built_in: &[Letter], read: &[(&Line, &[Hit])]) -> Font {
        /// Weight of the built-in shape compared to one letter of the page.
        const BUILT_IN: f32 = 5.0;
        const MIN_COUNT: usize = 3;
        /// More say nothing new.
        const MAX_COUNT: usize = 25;
        let mut samples: Vec<Vec<Vec<f32>>> = vec![Vec::new(); self.letters.len()];
        for (line, hits) in read {
            for h in hits.iter().filter(|h| h.gain > 0.0) {
                let (l, own) = (&self.letters[h.letter], &mut samples[h.letter]);
                if own.len() < MAX_COUNT {
                    let at = |i: usize| {
                        let y = line.baseline + line.dy - l.top + (i / l.width) as i32;
                        let row = usize::try_from(y).ok().filter(|&y| y < line.height);
                        row.map_or(0.0, |y| line.ink[y * line.width + h.x + i % l.width])
                    };
                    own.push((0..l.ink.len()).map(at).collect());
                }
            }
        }
        let median = |(l, own): (&Letter, &Vec<Vec<f32>>)| {
            let pixel = |i: usize| {
                let mut all: Vec<f32> = own.iter().map(|o| o[i]).collect();
                all.sort_by(f32::total_cmp);
                all[all.len() / 2]
            };
            (own.len() >= MIN_COUNT).then(|| Letter {
                ink: (0..l.ink.len()).map(pixel).collect(),
                ..l.clone()
            })
        };
        let mut medians: Vec<Option<Letter>> = self.letters.iter().zip(&samples).map(median).collect();
        // The same print read as two different letters: only the more similar one is right.
        let fit: Vec<f32> = built_in
            .iter()
            .zip(&medians)
            .map(|(l, m)| m.as_ref().map_or(0.0, |m| 1.0 - difference(l, m)))
            .collect();
        let mut wrong: Vec<usize> = Vec::new();
        for a in 0..medians.len() {
            for b in a + 1..medians.len() {
                if let (Some(p), Some(q)) = (&medians[a], &medians[b])
                    && difference(p, q) < 0.4 * difference(&built_in[a], &built_in[b])
                {
                    let loser = if fit[a] < fit[b] { a } else { b };
                    wrong.push(loser);
                }
            }
        }
        wrong.into_iter().for_each(|i| medians[i] = None);
        let adapt = |((l, own), m): ((&Letter, &Vec<Vec<f32>>), &Option<Letter>)| {
            let Some(m) = m else { return l.clone() };
            let n = own.len() as f32;
            let mix = |(m, l): (&f32, &f32)| (n * m + BUILT_IN * l) / (n + BUILT_IN);
            Letter {
                ink: m.ink.iter().zip(&l.ink).map(mix).collect(),
                ..l.clone()
            }
        };
        Font::new(built_in.iter().zip(&samples).zip(&medians).map(adapt).collect())
    }
}

/// How different two shapes are, 0 = equal, 1 = nothing in common.
fn difference(a: &Letter, b: &Letter) -> f32 {
    let one = |shift: i32| {
        let mut sum = 0.0;
        for (i, p) in a.ink.iter().enumerate() {
            let x = (i % a.width) as i32 + shift;
            let y = b.top - a.top + (i / a.width) as i32;
            if (0..b.width as i32).contains(&x) && (0..b.height as i32).contains(&y) {
                sum += p * b.ink[y as usize * b.width + x as usize];
            }
        }
        2.0 * sum / (a.energy() + b.energy()).max(0.01)
    };
    1.0 - (-3..=3).map(one).fold(0.0, f32::max)
}

/// How much would be gained twice on black paper if `b` began `overlap` columns before the end of `a`.
pub(crate) fn shared(a: &Letter, b: &Letter, overlap: usize) -> f32 {
    // Only the edges of letters can overlap.
    if 2 * overlap > a.width.min(b.width) + 2 * HALO {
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
pub fn read(line: &Line, font: &Font, dy: i32) -> (f32, Vec<Hit>) {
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
    let gains: Vec<Vec<f32>> = letters.iter().map(|l| gains(line, l, dy)).collect();
    let mut nodes: Vec<Node> = Vec::new();
    // The nodes that end exactly at a column, and the best ones that end there or before.
    let mut ending: Vec<Vec<usize>> = vec![Vec::new(); line.width + 1];
    let mut open: Vec<Vec<usize>> = vec![Vec::new(); line.width + 1];
    for end in 1..=line.width {
        for (i, l) in letters.iter().enumerate() {
            let Some(x) = end.checked_sub(l.width) else { continue };
            let gain = gains[i][x];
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
            open[x].iter().for_each(|&k| try_after(k, 0.0));
            for o in 1..=OVERLAP.min(l.width - 1) {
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
            if kept.len() < KEPT && kept.iter().all(|&o| nodes[o].letter != nodes[k].letter) {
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
        let (gain, hits) = read(line, font, dy);
        (gain, dy, hits)
    });
    all.max_by(|a, b| a.0.total_cmp(&b.0)).expect("three heights")
}

/// Letters as a soft image shows them, printed with more or less ink; `edge` is the weight of the neighbors of a pixel.
pub fn printed(letters: &[Letter], edge: f32, bold: f32) -> Vec<Letter> {
    let blur = |l: &Letter| {
        let (w, h) = (l.width as i32, l.height as i32);
        let at = |x: i32, y: i32| {
            if (0..w).contains(&x) && (0..h).contains(&y) {
                l.ink[(y * w + x) as usize]
            } else {
                0.0
            }
        };
        let row = |x: i32, y: i32| (at(x, y) + edge * (at(x - 1, y) + at(x + 1, y))) / (1.0 + 2.0 * edge);
        let pixel = |i: i32| {
            let (x, y) = (i % w, i / w);
            (row(x, y) + edge * (row(x, y - 1) + row(x, y + 1))) / (1.0 + 2.0 * edge)
        };
        let (width, height) = (l.width + 2 * HALO, l.height + 2 * HALO);
        let mut ink = vec![0.0; width * height];
        for i in 0..w * h {
            let (x, y) = ((i % w) as usize + HALO, (i / w) as usize + HALO);
            ink[y * width + x] = (bold * pixel(i)).min(1.0);
        }
        Letter {
            ink: sharpened(&ink, width),
            width,
            height,
            top: l.top + HALO as i32,
            ..l.clone()
        }
    };
    letters.iter().map(blur).collect()
}

/// Reads the line as one of the given texts, each with a bonus: the best of them, if any of them explains it. The gain
/// includes the bonus.
pub fn read_as<'a>(
    line: &Line,
    font: &Font,
    texts: impl Iterator<Item = (&'a [usize], f32)>,
) -> Option<(f32, Vec<Hit>)> {
    let gains: Vec<Vec<f32>> = font.letters.iter().map(|l| gains(line, l, line.dy)).collect();
    let n = font.letters.len();
    // For each letter of the last text and each column: the best total if the letter begins there, and where the one
    // before begins. Texts with the same beginning share it.
    let mut tables: Vec<Vec<(f32, usize)>> = Vec::new();
    let mut last_text: &[usize] = &[];
    let place = |(text, bonus): (&'a [usize], f32)| -> Option<(f32, Vec<Hit>)> {
        let width = |k: usize| font.letters[text[k]].width;
        let all: usize = (0..text.len()).map(width).sum();
        if all > line.width + OVERLAP * text.len() || 2 * all < line.width {
            return None;
        }
        let common = text.iter().zip(last_text).take_while(|(a, b)| a == b).count();
        tables.truncate(common);
        last_text = text;
        for (k, &letter) in text.iter().enumerate().skip(common) {
            let own = &gains[letter];
            let table = if k == 0 {
                own.iter().map(|g| (g - font.first[letter], 0)).collect()
            } else {
                let (before, wide) = (&tables[k - 1], width(k - 1));
                let pair = text[k - 1] * n + letter;
                let mut best = (f32::NEG_INFINITY, 0);
                let after = |(x, gain): (usize, &f32)| {
                    if let Some(&(total, _)) = x.checked_sub(wide).and_then(|p| before.get(p))
                        && total > best.0
                    {
                        best = (total, x - wide);
                    }
                    let mut chosen = best;
                    for o in 1..=OVERLAP {
                        let p = (x + o).checked_sub(wide);
                        if let Some((p, &(total, _))) = p.and_then(|p| Some((p, before.get(p)?)))
                            && total - font.shared[o - 1][pair] > chosen.0
                        {
                            chosen = (total - font.shared[o - 1][pair], p);
                        }
                    }
                    (chosen.0 + gain - font.follows[pair], chosen.1)
                };
                own.iter().enumerate().map(after).collect()
            };
            tables.push(table);
        }
        let last = tables.last()?.iter().enumerate();
        let (mut x, &(total, _)) = last.max_by(|a, b| a.1.0.total_cmp(&b.1.0))?;
        let total = total - font.last[*text.last()?] + bonus;
        if total <= 0.0 {
            return None;
        }
        let mut hits = Vec::with_capacity(text.len());
        for (table, &letter) in tables.iter().zip(text).rev() {
            let gain = gains[letter][x];
            hits.push(Hit { letter, x, gain });
            x = table[x].1;
        }
        hits.reverse();
        Some((total, hits))
    };
    texts.filter_map(place).max_by(|a, b| a.0.total_cmp(&b.0))
}

/// The syllables of the verses in `syllables.txt`, without punctuation.
pub fn known_syllables() -> impl Iterator<Item = &'static str> {
    let all = include_str!("syllables.txt").split(|c: char| !(c.is_alphabetic() || c == '\''));
    all.filter(|t| !t.is_empty())
}

/// Wider or narrower letters.
pub fn stretched(letters: &[Letter], factor: f32) -> Vec<Letter> {
    letters.iter().map(|l| l.stretched(factor)).collect()
}

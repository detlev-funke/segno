//! Reads short texts beside the staves that can only be one of a few.

use crate::letters::{Fits, Font, HALO, Letter, Line, Texts, X_HEIGHT, printed, read_as};
use crate::margin::{Blob, Margin};

/// Letters beside each other.
#[derive(Clone)]
pub(crate) struct Words {
    pub all: Blob,
    pub letters: Vec<Blob>,
    /// Baseline, if it is known
    base: Option<[f32; 3]>,
}

impl Words {
    /// Height of the highest letter
    pub fn height(&self) -> f32 {
        self.letters.iter().map(Blob::height).fold(0.0, f32::max)
    }

    pub fn new(letters: &[Blob]) -> Option<Self> {
        Some(Self {
            all: letters.iter().copied().reduce(Blob::with)?,
            letters: letters.to_vec(),
            base: None,
        })
    }

    /// The same for a single word. It has few letters, so one like p or g would bend the line. It is straight.
    pub fn straight(mut self) -> Self {
        const MAX_SLOPE: f32 = 0.05;
        let points = self.feet();
        let near = |line: &[f32; 3]| {
            let distance = |p: &(f32, f32)| (p.1 - height_at(line, p.0)).abs() / (0.06 * self.height());
            points.iter().map(|p| (1.0 - distance(p)).max(0.0)).sum::<f32>()
        };
        let mut best = (f32::MIN, None);
        for (i, a) in points.iter().enumerate() {
            let level = [a.1, 0.0, 0.0];
            let through = points[i + 1..].iter().map(|b| {
                let slope = ((b.1 - a.1) / (b.0 - a.0).max(1.0)).clamp(-MAX_SLOPE, MAX_SLOPE);
                [a.1 - slope * a.0, slope, 0.0]
            });
            for line in through.chain([level]) {
                // If in doubt, the level one
                let value = near(&line) - 5.0 * line[1].abs();
                if value > best.0 {
                    best = (value, Some(line));
                }
            }
        }
        self.base = best.1;
        self
    }

    /// Texts within the line that begin with two abbreviated words like "D.S.": these alone and with up to two more
    /// words, the longest first.
    pub fn abbreviations(&self) -> Vec<Words> {
        const SPACE: f32 = 0.3;
        let l = &self.letters;
        let dot = |a: &Blob, d: &Blob| {
            let below = d.y0 as f32 > a.y0 as f32 + 0.6 * a.height();
            d.height() < 0.35 * a.height() && below && d.x0 as f32 - (a.x1 as f32) < 0.3 * a.height()
        };
        let abbreviated = |k: usize| k + 4 <= l.len() && dot(&l[k], &l[k + 1]) && dot(&l[k + 2], &l[k + 3]);
        let Some(first) = (0..l.len()).find(|&k| abbreviated(k)) else {
            return Vec::new();
        };
        let height = l[first].height();
        let is_end = |k: &usize| {
            l.get(k + 1)
                .is_none_or(|n| n.x0 as f32 - l[*k].x1 as f32 > SPACE * height)
        };
        let mut ends: Vec<usize> = (first + 3..l.len()).filter(is_end).take(3).collect();
        ends.reverse();
        ends.into_iter().filter_map(|end| Words::new(&l[first..=end])).collect()
    }

    /// Lower ends of the large letters
    fn feet(&self) -> Vec<(f32, f32)> {
        /// Lower edge of the letters that is only partly ink
        const SOFT: f32 = 0.04;
        let least = 0.5 * self.height();
        let middle = |l: &Blob| (l.x0 + l.x1) as f32 / 2.0;
        let large = self.letters.iter().filter(|l| l.height() > least);
        large.map(|l| (middle(l), l.y1 as f32 - SOFT * self.height())).collect()
    }

    /// Height of the baseline at each place, as a polynomial through the lower ends of the large letters. Lines are often
    /// slightly bent.
    fn baseline(&self) -> [f32; 3] {
        if let Some(base) = self.base {
            return base;
        }
        let points = self.feet();
        let count = match points.len() {
            0..=2 => 1,
            3..=5 => 2,
            _ => 3,
        };
        let line = fit(&points, count);
        // Letters like g and p reach below it.
        let near = |p: &&(f32, f32)| (p.1 - height_at(&line, p.0)).abs() < 0.15 * self.height();
        let near: Vec<(f32, f32)> = points.iter().filter(near).copied().collect();
        if near.len() < count { line } else { fit(&near, count) }
    }
}

fn height_at(line: &[f32; 3], x: f32) -> f32 {
    line[0] + x * (line[1] + x * line[2])
}

/// Least squares with a polynomial of `count` coefficients.
fn fit(points: &[(f32, f32)], count: usize) -> [f32; 3] {
    const UNIT: f64 = 100.0;
    let mut m = [[0.0f64; 4]; 3];
    for &(x, y) in points {
        let powers = [1.0, x as f64 / UNIT, (x as f64 / UNIT).powi(2)];
        for (row, a) in m.iter_mut().zip(powers).take(count) {
            for (v, b) in row.iter_mut().zip(powers).take(count) {
                *v += a * b;
            }
            row[3] += a * y as f64;
        }
    }
    // Without columns that are not used, and nearly unchanged if all points are at the same place.
    for (k, row) in m.iter_mut().enumerate() {
        row[k] += if k < count { 1e-6 } else { 1.0 };
    }
    for k in 0..3 {
        let pivot = m[k];
        for row in m.iter_mut().skip(k + 1) {
            let f = row[k] / pivot[k];
            row.iter_mut().zip(pivot).for_each(|(v, p)| *v -= f * p);
        }
    }
    let c = m[2][3] / m[2][2];
    let b = (m[1][3] - m[1][2] * c) / m[1][1];
    let a = (m[0][3] - m[0][1] * b - m[0][2] * c) / m[0][0];
    [a as f32, (b / UNIT) as f32, (c / UNIT / UNIT) as f32]
}

/// Letter of the slanted version of a font.
pub(crate) fn slanted(letter: &Letter, slant: f32) -> Letter {
    let (w, h) = (letter.width, letter.height);
    let extra = (h as f32 * slant).ceil() as usize + 1;
    let width = w + extra;
    let mut ink = vec![0.0; width * h];
    for (y, row) in letter.ink.chunks(w).enumerate() {
        let shift = (h - 1 - y) as f32 * slant;
        let (whole, part) = (shift as usize, shift.fract());
        for (x, v) in row.iter().enumerate() {
            ink[y * width + x + whole] += (1.0 - part) * v;
            ink[y * width + x + whole + 1] += part * v;
        }
    }
    // Without the empty columns at its sides, which would keep the next letter away
    const EMPTY: f32 = 0.05;
    let used = |x: &usize| (0..h).any(|y| ink[y * width + x] > EMPTY);
    let from = (0..width).find(used).unwrap_or(0);
    let to = (from..width).rfind(used).map_or(width, |x| x + 1);
    Letter {
        width: to - from,
        ink: ink.chunks(width).flat_map(|row| &row[from..to]).copied().collect(),
        ..letter.clone()
    }
}

/// Number of a text and its letters in the font
type Text = (usize, Texts);

/// A few texts in several fonts.
pub(crate) struct Vocabulary<T> {
    fonts: Vec<(Font, Vec<Text>)>,
    meanings: Vec<T>,
}

impl<T: Clone> Vocabulary<T> {
    /// Texts without spaces and what they mean. Those with letters that a font does not have are left out.
    pub fn new(fonts: impl Iterator<Item = Vec<Letter>>, texts: &[(String, T)]) -> Self {
        let of = |letters: Vec<Letter>| {
            let used = |l: &Letter| texts.iter().any(|t| t.0.contains(l.char));
            let letters: Vec<Letter> = letters.into_iter().filter(used).collect();
            let place = |c: char| letters.iter().position(|l| l.char == c);
            let known =
                |(k, t): (usize, &(String, T))| Some((k, Texts::one(t.0.chars().map(place).collect::<Option<_>>()?)));
            let texts = texts.iter().enumerate().filter_map(known).collect();
            (Font::without_prices(printed(&letters, 0.35, 1.0)), texts)
        };
        Self {
            fonts: fonts.map(of).collect(),
            meanings: texts.iter().map(|t| t.1.clone()).collect(),
        }
    }

    /// The text and the share of its ink that the letters explain, for texts that are rarely one of these.
    pub fn read(&self, m: &Margin, words: &Words) -> Option<(T, f32)> {
        /// These are tried first. If they explain nearly nothing, neither do the others.
        const COMMON_FONTS: [usize; 3] = [0, 3, 4];
        const HOPELESS: f32 = 0.2;
        let sizes = |all: [f32; 2]| all.map(|capital| Size { capital, ..Size::USUAL });
        let first = self.best(m, words, &sizes([1.5, 1.65]), |f| COMMON_FONTS.contains(&f));
        if first.score < HOPELESS {
            return None;
        }
        let others = self.best(m, words, &sizes([1.5, 1.65]), |f| !COMMON_FONTS.contains(&f));
        let last = self.best(m, words, &sizes([1.4, 1.75]), |_| true);
        self.meaning(m, words, first.or(others).or(last), 0.52)
    }

    /// The same for texts that probably are one of these, also if they are printed narrow or wide.
    pub fn read_thoroughly(&self, m: &Margin, words: &Words) -> Option<(T, f32)> {
        let sizes = |capital| {
            [0.84, 0.92, 1.0, 1.08].map(|wide| Size {
                capital,
                wide,
                ..Size::USUAL
            })
        };
        let sizes = [1.4, 1.5, 1.6, 1.7, 1.8].map(sizes);
        self.meaning(m, words, self.best(m, words, sizes.as_flattened(), |_| true), 0.42)
    }

    /// Improves the size of the best text, which can still change which one it is.
    fn meaning(&self, m: &Margin, words: &Words, found: Found, min_score: f32) -> Option<(T, f32)> {
        const WORTH_IT: f32 = 0.3;
        if found.score < WORTH_IT {
            return None;
        }
        let near = |(c, raised): (f32, f32)| Size {
            capital: found.size.capital + c,
            raised,
            ..found.size
        };
        let sizes = [-0.1, -0.05, 0.0, 0.05, 0.1].map(|c| [-1.0, -0.5, 0.0, 0.5, 1.0].map(|raised| near((c, raised))));
        let best = self.best(m, words, sizes.as_flattened(), |f| f == found.font);
        (best.score > min_score).then(|| (self.meanings[best.text].clone(), best.score))
    }

    fn best(&self, m: &Margin, words: &Words, sizes: &[Size], fonts: impl Fn(usize) -> bool) -> Found {
        let mut best = Found {
            text: 0,
            score: 0.0,
            size: Size::USUAL,
            font: 0,
        };
        for &size in sizes {
            let mut line = cut(m, words, size);
            line.sharpen();
            let energy = line.energy();
            for (f, (font, texts)) in self.fonts.iter().enumerate().filter(|f| fonts(f.0)) {
                let fits = Fits::new(&line, font, line.dy);
                // No text explains more than all letters together. The rest is for rounding.
                if 1.001 * fits.most() <= best.score * energy {
                    continue;
                }
                for (k, text) in texts {
                    let found = read_as(&line, font, &fits, text, None, 1, 0.0);
                    let Some((_, hits)) = found.first() else {
                        continue;
                    };
                    let score = hits.iter().map(|h| h.gain).sum::<f32>() / energy;
                    if score > best.score {
                        best = Found {
                            text: *k,
                            score,
                            size,
                            font: f,
                        };
                    }
                }
            }
        }
        best
    }
}

/// How a text is printed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Size {
    /// Height of capital letters compared with small ones
    pub capital: f32,
    /// Width compared with the usual one
    pub wide: f32,
    /// Baseline above the measured one, in pixels of the letter shapes
    pub raised: f32,
}

impl Size {
    const USUAL: Size = Size {
        capital: 1.5,
        wide: 1.0,
        raised: 0.0,
    };
}

#[derive(Clone, Copy)]
struct Found {
    text: usize,
    score: f32,
    size: Size,
    font: usize,
}

impl Found {
    fn or(self, other: Found) -> Found {
        if other.score > self.score { other } else { self }
    }
}

/// The words as a line of text.
pub(crate) fn cut(m: &Margin, words: &Words, size: Size) -> Line {
    const ABOVE: i32 = 24;
    const BELOW: i32 = 8;
    let zoom = words.height() / size.capital / X_HEIGHT;
    let step = zoom * size.wide;
    let margin = HALO as f32 + 1.0;
    let b = &words.all;
    let line = words.baseline();
    let width = (b.width() / step + 2.0 * margin).ceil() as usize;
    let height = (ABOVE + BELOW) as usize;
    let mut ink = vec![0.0; width * height];
    for (i, value) in ink.iter_mut().enumerate() {
        let x0 = b.x0 as f32 + ((i % width) as f32 - margin) * step;
        let y0 = height_at(&line, x0) + ((i / width) as f32 - ABOVE as f32 - size.raised) * zoom;
        let (x1, y1) = (x0 + step, y0 + zoom);
        let mut sum = 0.0;
        for y in y0.floor() as i32..y1.ceil() as i32 {
            if y < b.y0 as i32 - 1 || y > b.y1 as i32 {
                continue;
            }
            let share = y1.min(y as f32 + 1.0) - y0.max(y as f32);
            for x in x0.floor() as i32..x1.ceil() as i32 {
                sum += share * (x1.min(x as f32 + 1.0) - x0.max(x as f32)) * m.at(x, y);
            }
        }
        *value = sum / (zoom * step);
    }
    Line {
        faint: Vec::new(),
        width,
        height,
        baseline: ABOVE,
        dy: 0,
        ink,
    }
}

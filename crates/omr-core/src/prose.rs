//! Text that is not sung: titles, names, further verses and the imprint. The lines are found on the whole page beside the
//! staves, straightened, and read like the lyrics, see [`crate::reading`].

use crate::dewarp::sample;
use crate::directions::Direction;
use crate::jumps::Jump;
use crate::letters::is_prose_word;
use crate::lyrics::{Chunk, Piece, Row, Strip, darken, distance, read_lines, read_part, with_signs};
use crate::reading::{Print, Typeset, fit_row, gains, gains_of_all, is_ordinal};
use crate::recognize::Page;
use crate::staff::Staff;
use image::{GrayImage, Luma};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ops::Range;
use std::rc::Rc;

/// What a line of text is about
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextKind {
    Title,
    Subtitle,
    Composer,
    Lyricist,
    Arranger,
    Rights,
    /// Line of a verse that is printed as a text
    Verse,
    /// Name of a voice or an instrument in front of its staff, see [`crate::part_names`]
    Name,
    #[default]
    Other,
}

/// Line of text, with the center and half the size of its box on the page
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TextLine {
    pub text: String,
    pub kind: TextKind,
    /// Number of the verse, if it is known
    pub verse: Option<u32>,
    pub x: f32,
    pub y: f32,
    pub half_width: f32,
    /// Half the height of a capital
    pub half_height: f32,
    /// Confidence, 0..1, from the share of the ink that the letters explain and the known words
    pub score: f32,
    /// Changed or added by hand
    pub manual: bool,
    /// See [`TextLine::places`]
    pub words: Vec<[f32; 3]>,
}

impl TextLine {
    /// Where the words between the spaces of the text are on the page: center, x and y, and half the width of each. Nothing if
    /// that is not known, because the text was changed.
    pub fn places(&self) -> Option<&[[f32; 3]]> {
        (self.words.len() == self.text.split(' ').count()).then_some(&self.words)
    }

    /// Changes the text, whose words keep their places
    fn write(&mut self, text: String) {
        self.words = followed(&self.text, &self.words, &text);
        self.text = text;
    }

    /// From left to right. A part also shows what stands beside it, and the marks behind it belong to it.
    fn of_parts(parts: &[TextLine]) -> TextLine {
        let ends = |l: &TextLine| (l.x - l.half_width, l.x + l.half_width);
        let mut words: Vec<(&str, [f32; 3])> = Vec::new();
        for (k, l) in parts.iter().enumerate() {
            let from = if k == 0 { f32::MIN } else { ends(l).0 };
            let to = parts.get(k + 1).map_or(f32::MAX, |next| ends(next).0);
            let places = l.places().unwrap_or_default();
            let own = l.text.split(' ').zip(places.iter().copied());
            words.extend(own.filter(|w| (from..to).contains(&w.1[0])));
        }
        let (left, right) = (ends(&parts[0]).0, parts.iter().map(|l| ends(l).1).fold(0.0, f32::max));
        let all: f32 = parts.iter().map(|l| l.half_width).sum();
        // The longer ones count more.
        let mean = |of: fn(&TextLine) -> f32| parts.iter().map(|l| l.half_width * of(l)).sum::<f32>() / all;
        TextLine {
            text: words.iter().map(|w| w.0).collect::<Vec<_>>().join(" "),
            x: (left + right) / 2.0,
            y: mean(|l| l.y),
            half_width: (right - left) / 2.0,
            half_height: mean(|l| l.half_height),
            score: mean(|l| l.score),
            words: words.iter().map(|w| w.1).collect(),
            ..TextLine::default()
        }
    }

    /// Removes words beside its ends that belong to something that is known already.
    fn leave_out(&mut self, known: &[[f32; 4]]) {
        let Some(places) = self.places() else {
            return;
        };
        let (left, right) = (self.x - self.half_width, self.x + self.half_width);
        let covers = |b: &[f32; 4], x: f32, y: f32| (b[0]..b[2]).contains(&x) && (b[1]..b[3]).contains(&y);
        let other = |&[x, y, _]: &[f32; 3]| (x < left || x > right) && known.iter().any(|b| covers(b, x, y));
        let kept = places.iter().map(|p| !other(p)).collect::<Vec<_>>();
        if kept.contains(&false) {
            let words = self.text.split(' ').zip(&kept).filter(|w| *w.1).map(|w| w.0);
            self.text = words.collect::<Vec<_>>().join(" ");
            let mut kept = kept.iter();
            self.words.retain(|_| kept.next() == Some(&true));
        }
    }

    /// Joins the parts of words behind gaps that are a bit too wide, as in photos and old prints. They are seldom words themselves.
    /// This comes last: it says nothing about how well the line was read.
    fn join_torn(&mut self) {
        /// In x-heights
        const WIDEST: f32 = 0.65;
        let Some(places) = self.places() else {
            return;
        };
        let x = self.half_height / 0.72;
        let mut out: Vec<(String, [f32; 3])> = Vec::new();
        for (word, &place) in self.text.split(' ').zip(places) {
            if let Some((before, [center, _, half])) = out.last_mut() {
                let (left, right) = (*center - *half, place[0] + place[2]);
                let gap = place[0] - place[2] - (*center + *half);
                if gap < WIDEST * x && are_parts(before, word) {
                    before.push_str(word);
                    (*center, *half) = ((left + right) / 2.0, (right - left) / 2.0);
                    continue;
                }
            }
            out.push((word.to_string(), place));
        }
        self.text = out.iter().map(|w| w.0.as_str()).collect::<Vec<_>>().join(" ");
        self.words = out.into_iter().map(|w| w.1).collect();
    }

    fn known(&self) -> f32 {
        known_share(&self.text, true, SHORT)
    }

    /// Is the point within the line?
    pub(crate) fn has(&self, x: f32, y: f32) -> bool {
        (x - self.x).abs() < self.half_width && (y - self.y).abs() < self.half_height
    }

    /// Is this a plain word that was read as a direction as well?
    pub(crate) fn is_same_as(&self, d: &Direction) -> bool {
        d.is_plain() && self.has(d.x, d.y) && d.contains(self.x, self.y)
    }

    /// Are there more words than those of a jump in the line, as in "2nd time to Coda (p. 7)"?
    pub(crate) fn says_more(&self, jump: &Jump) -> bool {
        const WIDER: f32 = 1.7;
        const MORE: usize = 3;
        let own = jump.kind.text().chars().filter(|c| c.is_alphabetic()).count();
        self.half_width > WIDER * jump.half_width && self.letters() >= own + MORE
    }

    fn letters(&self) -> usize {
        self.text.chars().filter(|c| c.is_alphanumeric()).count()
    }

    /// Is it certain that this is text, and no part of a picture or a sign?
    fn is_text(&self) -> bool {
        match self.letters() {
            0..2 => false,
            // A number alone can be one of a page or measure.
            2..6 => {
                let least = if self.score > 0.8 { SHORT } else { CERTAIN };
                self.score > 0.6 && known_share(&self.text, false, least) > 0.5
            }
            6..12 => self.score > 0.45 && self.score + 0.25 * known_share(&self.text, true, CERTAIN) > 0.58,
            // Pictures and signs seldom look like so many letters side by side.
            _ => self.score > 0.42 && self.worth() > 0.53,
        }
    }

    /// Which of two readings is better? Known words are hardly read by mistake.
    fn worth(&self) -> f32 {
        self.score + 0.25 * self.known()
    }
}

/// Letters of the shortest known words
const SHORT: usize = 2;
/// Fewer are easily a word by chance.
const CERTAIN: usize = 4;

/// Share of the letters in known words of at least so many letters. `numbers`: do numbers count as known?
fn known_share(text: &str, numbers: bool, least: usize) -> f32 {
    let is_known = |w: &str| w.chars().count() >= least && is_prose_word(w);
    let is_name = |w: &str| w.starts_with(char::is_uppercase) && w.contains(char::is_lowercase);
    let (mut known, mut all) = (0, 0);
    for word in text.split_whitespace() {
        let number = numbers && is_number(word);
        for group in word.split(|c: char| !(c.is_alphanumeric() || c == '’' || c == '-')) {
            let parts: Vec<&str> = group.split('-').filter(|w| !w.is_empty()).collect();
            // A name like "Ann-Mary" is known as a whole or not at all: part of it can look like another word.
            let name = parts.len() > 1 && parts.iter().all(|w| is_name(w)) && !parts.iter().all(|w| is_known(w));
            for w in parts {
                let count = w.chars().count();
                all += count;
                known += if number || !name && is_known(w) { count } else { 0 };
            }
        }
    }
    known as f32 / all.max(1) as f32
}

/// Are they together a word, and not both of them alone?
fn are_parts(start: &str, rest: &str) -> bool {
    let start = start.trim_start_matches(['(', '„', '“', '"']);
    let rest = rest.trim_end_matches(|c| ".,;:!?)”“\"".contains(c));
    let is_whole = |w: &str| !w.is_empty() && w.chars().all(char::is_alphanumeric);
    let both = is_prose_word(start) && is_prose_word(rest);
    is_whole(start) && is_whole(rest) && !both && is_prose_word(&format!("{start}{rest}"))
}

/// One or two numbers of at most four figures, as in "(74)" or "1975–93"
fn is_number(word: &str) -> bool {
    let word = word.trim_matches(|c: char| "().,;:!?".contains(c));
    if is_ordinal(word) {
        return true;
    }
    let numbers: Vec<&str> = word.split(['-', '–']).collect();
    // Several strokes look like as many 1, and one figure like many other signs.
    let is_one = |n: &&str| n.len() <= 4 && n.chars().all(|c| c.is_ascii_digit()) && !n.starts_with('0');
    numbers.len() <= 2
        && numbers.iter().all(is_one)
        && numbers.concat().len() > 1
        && word.contains(|c| ('2'..='9').contains(&c))
}

/// Connected ink that can be a letter: left, top, right and bottom edge
#[derive(Clone, Copy, Debug, PartialEq)]
struct Blob {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

impl Blob {
    fn height(&self) -> f32 {
        self.y1 - self.y0
    }

    fn middle(&self) -> f32 {
        (self.x0 + self.x1) / 2.0
    }
}

/// Letters side by side, with the height of the small ones and the baseline as a parabola
struct Found {
    blobs: Vec<Blob>,
    x: f32,
    line: [f32; 3],
}

impl Found {
    fn new(blobs: Vec<Blob>, level: &GrayImage) -> Found {
        let x = x_height(&blobs);
        let line = baseline(&blobs, x);
        let mut found = Found { blobs, x, line };
        // The first one makes the other rows of the capitals visible.
        for _ in 0..2 {
            found.x *= measured(&straight(level, &found)).clamp(0.5, 1.5);
        }
        found
    }

    fn y_at(&self, x: f32) -> f32 {
        let d = x - self.blobs[0].x0;
        self.line[0] + d * (self.line[1] + d * self.line[2])
    }

    fn ends(&self) -> (f32, f32) {
        let right = self.blobs.iter().map(|b| b.x1).fold(0.0, f32::max);
        (self.blobs[0].x0, right)
    }
}

const DARK: u8 = 140;

/// Connected ink outside the staves and the known symbols, and anything of the size of a period
fn blobs(level: &GrayImage, staves: &[Staff], known: &[[f32; 4]], s: f32) -> (Vec<Blob>, Vec<Blob>) {
    let (w, h) = (level.width() as usize, level.height() as usize);
    let raw = level.as_raw();
    let mut seen = vec![false; w * h];
    let (mut out, mut small) = (Vec::new(), Vec::new());
    for start in 0..w * h {
        if seen[start] || raw[start] >= DARK {
            continue;
        }
        seen[start] = true;
        let mut area = vec![start];
        let (mut next, mut hidden) = (0, 0);
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        while next < area.len() {
            let (x, y) = (area[next] % w, area[next] / w);
            next += 1;
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            for v in y.saturating_sub(1)..(y + 2).min(h) {
                for u in x.saturating_sub(1)..(x + 2).min(w) {
                    let j = v * w + u;
                    if !seen[j] && raw[j] < DARK {
                        seen[j] = true;
                        area.push(j);
                    }
                }
            }
        }
        let b = Blob {
            x0: x0 as f32,
            y0: y0 as f32,
            x1: x1 as f32,
            y1: y1 as f32,
        };
        let height = b.height();
        if (0.12 * s..0.4 * s).contains(&height) && b.x1 - b.x0 < 0.4 * s {
            small.push(b);
        }
        if !(0.4 * s..7.0 * s).contains(&height) || b.x1 - b.x0 > 8.0 * height {
            continue;
        }
        for &i in &area {
            let (x, y) = ((i % w) as f32, (i / w) as f32);
            hidden += usize::from(
                known
                    .iter()
                    .any(|k| (k[0]..k[2]).contains(&x) && (k[1]..k[3]).contains(&y)),
            );
        }
        let (x, y) = (b.middle(), (b.y0 + b.y1) / 2.0);
        let in_staff = staves.iter().any(|staff| {
            let margin = 0.4 * staff.spacing_at(x);
            // The symbols on a single line reach hardly farther than a space.
            let half = if staff.single { 1.0 } else { 2.0 };
            (staff.x0 - margin..staff.x1 + margin).contains(&x)
                && (staff.y_at(-half, x) - margin..staff.y_at(half, x) + margin).contains(&y)
        });
        if 2 * hidden < area.len() && !in_staff {
            out.push(b);
        }
    }
    (out, small)
}

/// The page without the symbols on staves with a single line. Words stand so close to it that their letters can touch them.
fn without_symbols(level: &GrayImage, staves: &[Staff], known: &[[f32; 4]]) -> GrayImage {
    let mut level = level.clone();
    for k in known {
        let x = (k[0] + k[2]) / 2.0;
        let mut single = staves.iter().filter(|t| t.single && (t.x0..t.x1).contains(&x));
        if single.any(|t| (k[1]..k[3]).contains(&t.y_at(0.0, x))) {
            let range = |a: f32, b: f32, end: u32| (a.max(0.0) as u32).min(end)..(b.max(0.0) as u32).min(end);
            for y in range(k[1], k[3], level.height()) {
                range(k[0], k[2], level.width()).for_each(|x| level.put_pixel(x, y, Luma([255])));
            }
        }
    }
    level
}

/// Boxes of the symbols that were recognized
pub(crate) fn places(page: &Page) -> Vec<[f32; 4]> {
    let around = |x: f32, y: f32, w: f32, h: f32| [x - w, y - h, x + w, y + h];
    let s = |i: usize, x: f32| page.staves[i].spacing_at(x);
    let mut out: Vec<[f32; 4]> = Vec::new();
    for h in &page.heads {
        let s = s(h.staff, h.x);
        out.push(around(h.x, h.y, 0.8 * s, 0.6 * s));
        if let Some((x, y)) = h.stem_end {
            out.push([x.min(h.x) - 0.3 * s, y.min(h.y), x.max(h.x) + 0.3 * s, y.max(h.y)]);
        }
    }
    out.extend(
        page.dynamics
            .iter()
            .map(|d| around(d.x, d.y, d.half_width, d.half_height)),
    );
    out.extend(
        // The plain words show how the letters of the other texts look.
        page.directions
            .iter()
            .filter(|d| !d.is_plain())
            .map(|d| around(d.x, d.y, d.half_width, d.half_height)),
    );
    out.extend(
        page.chords
            .iter()
            .map(|c| around(c.x, c.y, c.half_width, c.half_height)),
    );
    out.extend(page.rests.iter().map(|c| around(c.x, c.y, c.half_width, c.half_height)));
    out.extend(
        page.articulations
            .iter()
            .map(|c| around(c.x, c.y, c.half_width, c.half_height)),
    );
    let accidentals = page.accidentals.iter();
    out.extend(accidentals.map(|a| [a.x - a.half_width, a.y - a.above, a.x + a.half_width, a.y + a.below]));
    let sung = page.lyrics.iter().filter(|l| !l.added);
    let numbers = sung.clone().filter_map(|l| Some((l.number.as_ref()?, l.half_height)));
    out.extend(numbers.map(|(n, half_height)| around(n.x, n.y, n.half_width + 0.3 * half_height, 1.5 * half_height)));
    out.extend(sung.map(|l| around(l.x, l.y, l.half_width + 0.3 * l.half_height, 1.5 * l.half_height)));
    out
}

/// The end of each letter with the punctuation behind it, for the gap to the next one
fn ends(blobs: &[Blob], small: &[Blob]) -> Vec<f32> {
    /// Largest gap in front of it, compared with the height of the letter
    const GAP: f32 = 0.4;
    let end = |b: &Blob| {
        let behind = |d: &&Blob| {
            let y = (d.y0 + d.y1) / 2.0;
            (0.0..GAP * b.height()).contains(&(d.x0 - b.x1)) && (b.y0..b.y1).contains(&y)
        };
        small.iter().filter(behind).map(|d| d.x1).fold(b.x1, f32::max)
    };
    blobs.iter().map(end).collect()
}

/// Joins letters that stand side by side. `small`: the marks between them
fn rows_of(mut blobs: Vec<Blob>, small: &[Blob]) -> Vec<Vec<Blob>> {
    const GAP: f32 = 1.3;
    const MAX_RATIO: f32 = 2.7;
    blobs.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    let ends = ends(&blobs, small);
    let highest = blobs.iter().map(Blob::height).fold(0.0, f32::max);
    let mut group: Vec<usize> = (0..blobs.len()).collect();
    fn root(group: &mut [usize], mut i: usize) -> usize {
        while group[i] != i {
            group[i] = group[group[i]];
            i = group[i];
        }
        i
    }
    for i in 0..blobs.len() {
        let a = blobs[i];
        for (k, &b) in blobs.iter().enumerate().skip(i + 1) {
            if b.x0 - ends[i] > GAP * highest {
                break;
            }
            let (low, high) = (a.height().min(b.height()), a.height().max(b.height()));
            let overlap = a.y1.min(b.y1) - a.y0.max(b.y0);
            if b.x0 - ends[i] < GAP * high
                && overlap > 0.5 * low
                && high < MAX_RATIO * low
                && (a.y1 - b.y1).abs() < 0.6 * high
            {
                let (p, q) = (root(&mut group, i), root(&mut group, k));
                group[p.max(q)] = p.min(q);
            }
        }
    }
    let mut out: Vec<Vec<Blob>> = vec![Vec::new(); blobs.len()];
    for i in 0..blobs.len() {
        out[root(&mut group, i)].push(blobs[i]);
    }
    out.retain(|r| r.len() > 1);
    out
}

/// Most frequent height: that of the small letters, or of the capitals if there are only such
fn x_height(blobs: &[Blob]) -> f32 {
    let near = |h: f32| {
        let one = |b: &Blob| (1.0 - ((b.height() - h) / (0.09 * h)).powi(2)).max(0.0);
        blobs.iter().map(one).sum::<f32>()
    };
    let all = blobs.iter().map(Blob::height);
    let most = all.max_by(|a, b| near(*a).total_cmp(&near(*b))).unwrap_or(1.0);
    let ratios = (0..14).map(|i| 1.3 + 0.03 * i as f32);
    let ratio = ratios.max_by(|&a, &b| near(most / a).total_cmp(&near(most / b)));
    let small = ratio.filter(|r| near(most / r) >= 0.35 * near(most));
    small.map_or(most, |r| most / r)
}

/// The height of the small letters, if there are also others that are as much higher as usual
fn small_height(blobs: &[Blob]) -> Option<f32> {
    const MIN_COUNT: usize = 3;
    /// Share of the small ones
    const SHARE: f32 = 0.15;
    let x = x_height(blobs);
    let count = |from: f32, to: f32| {
        blobs
            .iter()
            .filter(|b| (from * x..to * x).contains(&b.height()))
            .count()
    };
    let (small, high) = (count(0.85, 1.15), count(1.3, 1.65));
    (small.min(high) >= MIN_COUNT && high as f32 > SHARE * small as f32).then_some(x)
}

/// Few high letters are hardly seen in the ink of the rows, but they are blobs of their own. These are a bit higher than the
/// measured height of the other lines, because their edges are soft.
fn correct_heights(found: &mut [Found]) {
    const WRONG: f32 = 0.8;
    const USUAL: f32 = 0.9;
    let small: Vec<Option<f32>> = found.iter().map(|f| small_height(&f.blobs)).collect();
    let ratios = found.iter().zip(&small).filter_map(|(f, x)| Some(f.x / (*x)?));
    let mut ratios: Vec<f32> = ratios.filter(|r| (WRONG..1.1).contains(r)).collect();
    ratios.sort_by(f32::total_cmp);
    let usual = ratios.get(ratios.len() / 2).copied().unwrap_or(USUAL);
    for (f, x) in found.iter_mut().zip(small) {
        if let Some(x) = x.filter(|x| f.x < WRONG * x) {
            f.x = usual * x;
        }
    }
}

/// Figures and capitals do not show how high the small letters are. Beside a long line on the same height whose capitals are
/// as high, they are in the same print.
fn share_heights(found: &mut [Found]) {
    /// So many letters show their size.
    const LONG: f32 = 30.0;
    /// Distance of the baselines, in x-heights
    const LEVEL: f32 = 0.5;
    const CAPITALS: Range<f32> = 1.35..1.8;
    let length = |f: &Found| (f.ends().1 - f.ends().0) / f.x;
    let shared = |f: &Found| {
        let mut heights: Vec<f32> = f.blobs.iter().map(Blob::height).collect();
        heights.sort_by(f32::total_cmp);
        let height = heights[heights.len() / 2];
        let (from, _) = f.ends();
        let is_beside = |o: &&Found| {
            let to = o.ends().1;
            to < from
                && (o.y_at(to) - f.y_at(from)).abs() < LEVEL * o.x
                && length(o) > LONG
                && CAPITALS.contains(&(height / o.x))
        };
        let beside = found.iter().filter(is_beside);
        beside.max_by(|a, b| a.ends().1.total_cmp(&b.ends().1)).map(|o| o.x)
    };
    let short = |f: &Found| length(f) < LONG / 2.0;
    let all: Vec<Option<f32>> = found.iter().map(|f| shared(f).filter(|_| short(f))).collect();
    for (f, x) in found.iter_mut().zip(all) {
        f.x = x.unwrap_or(f.x);
    }
}

/// Baseline through the letters that stand on it, with a slight curve if there are many of them
fn baseline(blobs: &[Blob], x: f32) -> [f32; 3] {
    /// Largest distance of the letters that count, in x-heights
    const NEAR: f32 = 0.22;
    const ROUNDS: usize = 4;
    /// So many more letters stand on a better curve.
    const MORE: f32 = 1.05;
    let from = blobs[0].x0;
    let mut points: Vec<(f32, f32)> = blobs
        .iter()
        .filter(|b| b.height() > 0.75 * x)
        .map(|b| (b.middle() - from, b.y1))
        .collect();
    let median = |mut v: Vec<f32>| {
        v.sort_by(f32::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(0.0)
    };
    let mut slopes = Vec::new();
    for (i, a) in points.iter().enumerate() {
        let far = points[i + 1..].iter().filter(|b| b.0 - a.0 > 3.0 * x);
        slopes.extend(far.map(|b| (b.1 - a.1) / (b.0 - a.0)));
    }
    let slope = median(slopes).clamp(-0.2, 0.2);
    let at = median(points.iter().map(|p| p.1 - slope * p.0).collect());
    points.iter_mut().for_each(|p| p.1 -= slope * p.0 + at);
    let near = |curve: [f32; 3]| -> Vec<(f32, f32)> {
        let y = |t: f32| curve[0] + curve[1] * t + curve[2] * t * t;
        let all = points.iter().filter(|p| (p.1 - y(p.0)).abs() < NEAR * x);
        all.copied().collect()
    };
    let mut curve = [0.0; 3];
    let mut own = near(curve);
    for round in 0..ROUNDS {
        let Some(other) = fitted(&own, x) else { break };
        let new = near(other);
        // At first, the ends of a bent line are not near. Any other curve is by chance.
        if round > 0 && new.len() as f32 <= MORE * own.len() as f32 {
            break;
        }
        (curve, own) = (other, new);
    }
    [at + curve[0], slope + curve[1], curve[2]]
}

/// The curve of the second degree through the bottoms of the letters, if these are enough. Least squares
fn fitted(points: &[(f32, f32)], x: f32) -> Option<[f32; 3]> {
    let length = points.last().map_or(0.0, |p| p.0);
    if points.len() < 12 || length < 15.0 * x {
        return None;
    }
    let n = points.len() as f32;
    let (mut m, mut v) = ([[0.0f32; 3]; 3], [0.0f32; 3]);
    for p in points {
        let t = p.0 / length;
        let powers = [1.0, t, t * t];
        for i in 0..3 {
            v[i] += powers[i] * p.1 / n;
            (0..3).for_each(|k| m[i][k] += powers[i] * powers[k] / n);
        }
    }
    let c = solve(m, v)?;
    Some([c[0], c[1] / length, c[2] / (length * length)])
}

fn solve(mut m: [[f32; 3]; 3], mut v: [f32; 3]) -> Option<[f32; 3]> {
    for i in 0..3 {
        let p = (i..3).max_by(|&a, &b| m[a][i].abs().total_cmp(&m[b][i].abs()))?;
        if m[p][i].abs() < 1e-5 {
            return None;
        }
        m.swap(i, p);
        v.swap(i, p);
        for k in i + 1..3 {
            let f = m[k][i] / m[i][i];
            (i..3).for_each(|c| m[k][c] -= f * m[i][c]);
            v[k] -= f * v[i];
        }
    }
    let mut out = [0.0; 3];
    for i in (0..3).rev() {
        let sum: f32 = (i + 1..3).map(|c| m[i][c] * out[c]).sum();
        out[i] = (v[i] - sum) / m[i][i];
    }
    Some(out)
}

/// Height of the small letters in the straightened lines, and the row of their baseline
const X: f32 = 16.0;
const ABOVE: f32 = 2.7;
const BELOW: f32 = 1.3;
const BESIDE: f32 = 2.0;
/// Size of the small letters in titles whose height was taken for larger, or which have smaller ones
const SMALLER: f32 = 0.78;

/// The paper of a line, straight and with letters of the usual size
fn straight(level: &GrayImage, f: &Found) -> GrayImage {
    let k = f.x / X;
    let (x0, x1) = f.ends();
    let width = ((x1 - x0) / k + 2.0 * BESIDE * X) as u32;
    let parts = (k.ceil() as i32).max(1);
    GrayImage::from_fn(width, ((ABOVE + BELOW) * X) as u32, |u, v| {
        let mut sum = 0.0;
        for a in 0..parts {
            let px = x0 + (u as f32 + (a as f32 + 0.5) / parts as f32 - BESIDE * X) * k;
            let base = f.y_at(px);
            for b in 0..parts {
                let py = base + (v as f32 + (b as f32 + 0.5) / parts as f32 - ABOVE * X) * k;
                sum += sample(level, px - 0.5, py - 0.5);
            }
        }
        Luma([(sum / (parts * parts) as f32) as u8])
    })
}

/// Height of the small letters of a straightened line compared with [`X`], from the ink in its rows: it becomes much less
/// above them. Letters that touch each other do not tell it.
fn measured(image: &GrayImage) -> f32 {
    /// Share of the ink of a usual row that still belongs to the capitals
    const FAINT: f32 = 0.12;
    /// So much less ink of a usual row is there above the small letters.
    const EDGE: f32 = 0.22;
    const CAPITALS: f32 = 1.45;
    let mut values = image.as_raw().clone();
    let middle = values.len() / 2;
    let paper = f32::from(*values.select_nth_unstable(middle).1);
    let (width, beside) = (image.width() as usize, (BESIDE * X) as usize);
    let row = |k: usize| -> f32 {
        let y = (ABOVE * X) as usize - 1 - k;
        let all = &image.as_raw()[y * width + beside..(y + 1) * width - beside];
        all.iter().map(|&v| (paper - f32::from(v) - 25.0).max(0.0)).sum()
    };
    let rows: Vec<f32> = (0..(ABOVE * X) as usize).map(row).collect();
    let mean = |a: f32, b: f32| {
        let (a, b) = (a.round() as usize, (b.round() as usize).min(rows.len()));
        rows[a.min(b)..b].iter().sum::<f32>() / (b.max(a + 1) - a) as f32
    };
    let usual = mean(1.0, 0.6 * X);
    let top = (2..rows.len()).find(|&k| rows[k] < FAINT * usual).unwrap_or(rows.len()) as f32;
    let edges = (0..40).map(|i| (0.55 + 0.007 * i as f32) * top).map(|x| {
        let less = mean(x - 0.14 * X, x) - mean(x, x + 0.2 * X);
        (x, less / usual.max(1.0))
    });
    let edge = edges.max_by(|a, b| a.1.total_cmp(&b.1)).filter(|e| e.1 > EDGE);
    edge.map_or(top / CAPITALS, |e| e.0) / X
}

/// Heights of the small letters that are tried, compared with the measured one
const SIZES: [f32; 2] = [1.07, 0.98];
/// Lines whose letters differ less in size are read together.
const SAME_SIZE: f32 = 1.3;
/// Less of the ink of pictures is explained by letters.
const NOISE: f32 = 0.25;
/// Share of the letters in known words of a line that need not be read again
const GOOD: f32 = 0.93;

/// `known`: boxes of the symbols, see [`known`]
pub fn read_prose(level: &GrayImage, staves: &[Staff], known: &[[f32; 4]]) -> Vec<TextLine> {
    if staves.is_empty() {
        return Vec::new();
    }
    let s = {
        let mut all: Vec<f32> = staves.iter().map(|s| s.spacing_at((s.x0 + s.x1) / 2.0)).collect();
        all.sort_by(f32::total_cmp);
        all[all.len() / 2]
    };
    let level = &without_symbols(level, staves, known);
    let (letters, small) = blobs(level, staves, known, s);
    // The gap behind a colon or a comma looks wider than it is. The parts are read on their own, because what stands
    // together also decides how all other lines of this size are read.
    let whole = rows_of(letters.clone(), &small);
    let rows = rows_of(letters, &[]).into_iter();
    let mut found: Vec<Found> = rows.map(|blobs| Found::new(blobs, level)).collect();
    correct_heights(&mut found);
    share_heights(&mut found);
    found.sort_by(|a, b| a.x.total_cmp(&b.x));
    let strip = |f: &Found| Strip::of_image(&straight(level, f), 0, (0.0, X), &[], 3.0);
    let mut strips: Vec<Strip> = found.iter().map(strip).collect();
    darken(&mut strips);
    // Lines of about the same size are read together.
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for i in 0..found.len() {
        match groups.last_mut() {
            Some(g) if found[i].x < SAME_SIZE * found[g[0]].x => g.push(i),
            _ => groups.push(vec![i]),
        }
    }
    let reader = || Reader {
        best: found.iter().map(|_| None).collect(),
        others: vec![Vec::new(); found.len()],
        typesets: vec![Vec::new(); found.len()],
        found: &found,
        strips: &strips,
    };
    let (mut reader, mut blurred) = (reader(), reader());
    let mut prints = Vec::new();
    for g in &groups {
        let mut print = None;
        reader.read(g, SIZES[0], None, &mut print);
        for k in &SIZES[1..] {
            reader.read(&reader.poor(g), *k, None, &mut print);
        }
        // Some of them can be printed in another type.
        let rest = reader.hard(g);
        if !rest.is_empty() && rest.len() < g.len() {
            reader.read(&rest, 1.0, None, &mut None);
        }
        prints.push(print);
    }
    // Lines of other sizes are often printed in the same type. The letters of a long text are known best.
    let clear = |g: &Vec<usize>| g.iter().filter(|&&i| reader.is_good(i)).count();
    let most = (0..groups.len()).max_by_key(|&g| clear(&groups[g]));
    if let Some(most) = most.filter(|&g| clear(&groups[g]) >= MIN_CLEAR) {
        let others = groups.iter().enumerate().filter(|g| g.0 != most).flat_map(|g| g.1);
        let mut which = reader.poor(&others.copied().collect::<Vec<usize>>());
        if !which.is_empty() {
            which.extend(
                groups[most]
                    .iter()
                    .copied()
                    .filter(|&i| reader.is_good(i))
                    .take(TEACHERS),
            );
            reader.read(&which, 1.0, None, &mut prints[most]);
        }
    }
    let first = staves.iter().map(|s| s.y_at(-2.0, (s.x0 + s.x1) / 2.0));
    let first = first.fold(f32::MAX, f32::min);
    for (g, print) in groups.iter().zip(&mut prints) {
        let head = g.iter().copied().filter(|&i| found[i].line[0] < first);
        reader.read_smaller(&head.collect::<Vec<usize>>(), print);
    }
    // Small letters can be blurred.
    for (g, sharp) in groups.iter().zip(&prints) {
        let poor = reader.poor(g);
        if sharp.is_none() || !are_small(poor.iter().map(|&i| found[i].x)) {
            continue;
        }
        let mut print = None;
        blurred.read(&poor, SIZES[0], *sharp, &mut print);
        if print.is_some() {
            for k in &SIZES[1..] {
                blurred.read(&blurred.poor(&poor), *k, *sharp, &mut print);
            }
        }
    }
    (0..found.len()).for_each(|i| reader.read_other_type(i));
    let head = (0..found.len()).filter(|&i| found[i].line[0] < first);
    head.for_each(|i| reader.read_title(i));
    let read = reader.with_blurred(blurred);
    let mut out = joined(read, &|i| whole.iter().position(|w| w.contains(&found[i].blobs[0])));
    out.iter_mut().for_each(|l| l.leave_out(known));
    keep_texts(&mut out);
    drop_shared(&mut out);
    out.iter_mut().for_each(|l| l.score = l.worth().min(1.0));
    out.iter_mut().for_each(TextLine::join_torn);
    out.sort_by(|a, b| a.y.total_cmp(&b.y));
    classify(&mut out, staves);
    out
}

/// Keeps the lines that are certainly text. On a handwritten page, a few of many look like print by chance.
fn keep_texts(lines: &mut Vec<TextLine>) {
    /// Lines of so many letters count, if there are enough of them. In print, most of them can be read.
    const LONG: usize = 6;
    const MANY: usize = 8;
    const FEW: f32 = 0.25;
    /// Printed texts beside the handwriting are read better.
    const CLEAR: f32 = 0.6;
    let long = lines.iter().filter(|l| l.letters() >= LONG);
    let (texts, others): (Vec<&TextLine>, Vec<&TextLine>) = long.partition(|l| l.is_text());
    let all = texts.len() + others.len();
    let written = all >= MANY && (texts.len() as f32) < FEW * all as f32;
    lines.retain(|l| l.is_text() && (!written || l.score > CLEAR));
}

/// The strip of a line also shows what stands beside it. Words there that belong to another line are left out.
fn drop_shared(lines: &mut [TextLine]) {
    let places: Vec<TextLine> = lines.to_vec();
    for (i, l) in lines.iter_mut().enumerate() {
        let Some(words) = l.places() else {
            continue;
        };
        let others = || places.iter().enumerate().filter(|o| o.0 != i).map(|o| o.1);
        let shared = |w: &[f32; 3]| (w[0] - l.x).abs() > l.half_width && others().any(|o| o.has(w[0], w[1]));
        let kept: Vec<(&str, [f32; 3])> = l.text.split(' ').zip(words.iter().copied()).collect();
        let kept: Vec<(&str, [f32; 3])> = kept.into_iter().filter(|w| !shared(&w.1)).collect();
        if !kept.is_empty() && kept.len() < words.len() {
            let text = kept.iter().map(|w| w.0).collect::<Vec<_>>().join(" ");
            let words = kept.iter().map(|w| w.1).collect();
            (l.text, l.words) = (text, words);
        }
    }
}

/// Joins the parts of the same line if that is certainly text. `whole`: the number of the line that a part belongs to
fn joined(read: Vec<(usize, TextLine)>, whole: &dyn Fn(usize) -> Option<usize>) -> Vec<TextLine> {
    let mut lines: BTreeMap<Option<usize>, Vec<TextLine>> = BTreeMap::new();
    for (i, line) in read {
        lines.entry(whole(i)).or_default().push(line);
    }
    let one = |(number, mut parts): (Option<usize>, Vec<TextLine>)| {
        parts.sort_by(|a, b| a.x.total_cmp(&b.x));
        let line = number.filter(|_| parts.len() > 1).map(|_| TextLine::of_parts(&parts));
        line.filter(TextLine::is_text).map_or(parts, |l| vec![l])
    };
    lines.into_iter().flat_map(one).collect()
}

/// The texts of the lines of each page. A line at the foot of each page is the same everywhere, so that one that differs in a few
/// letters was misread there. Numbers can really differ.
pub(crate) fn repeated(pages: &[&[TextLine]]) -> Vec<Vec<String>> {
    const LONG: usize = 20;
    /// Share of the letters that differ at most
    const DIFFERENT: f32 = 0.1;
    let digits = |t: &str| t.chars().filter(char::is_ascii_digit).collect::<String>();
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for l in pages.iter().flat_map(|p| *p).filter(|l| l.letters() >= LONG) {
        *counts.entry(&l.text).or_default() += 1;
    }
    let text = |l: &TextLine| {
        let own = counts.get(l.text.as_str()).copied().unwrap_or(usize::MAX);
        if l.manual || own == usize::MAX {
            return l.text.clone();
        }
        let most = DIFFERENT * l.text.chars().count() as f32;
        let same = |t: &str| digits(t) == digits(&l.text) && distance(t, &l.text) as f32 <= most;
        let others = counts.iter().filter(|(t, n)| **n > own.max(1) && same(t));
        others
            .max_by_key(|(_, n)| **n)
            .map_or_else(|| l.text.clone(), |(t, _)| t.to_string())
    };
    pages.iter().map(|p| p.iter().map(text).collect()).collect()
}

/// The title, or who wrote the music or the words, without the word that says so. A name can stand in the next line.
pub(crate) fn creators(lines: &[TextLine], kind: TextKind) -> String {
    let mut out: Vec<String> = Vec::new();
    for l in lines {
        if kind == TextKind::Title {
            if l.kind == kind {
                out.push(l.text.clone());
            }
            continue;
        }
        let both = || kind == TextKind::Lyricist && credits_both(&l.text);
        if l.kind != kind && !(l.kind == TextKind::Composer && both()) {
            continue;
        }
        // "by" can begin the next line.
        let name = |text: &str| {
            let behind = |t: &str| {
                [" by ", " von "]
                    .iter()
                    .find_map(|w| t.split_once(w).map(|t| t.1.to_string()))
            };
            behind(&format!(" {text}")).unwrap_or_else(|| text.to_string())
        };
        let mut text = name(l.text.split_once(": ").map_or(l.text.as_str(), |t| t.1));
        let next = name_of(lines, l).map(|n| &lines[n].text);
        if is_open(&text) || next.is_some_and(|n| n.starts_with("by ")) {
            text = next.map_or(String::new(), |n| name(n));
        }
        text.truncate(text.trim_end_matches(',').len());
        if !out.contains(&text) {
            out.push(text);
        }
    }
    out.retain(|t| !t.is_empty());
    out.join(if kind == TextKind::Title { " " } else { ", " })
}

/// Does the name have to follow, as after "Music by"?
fn is_open(text: &str) -> bool {
    let small = text.to_lowercase();
    [" by", " von", ":"].iter().any(|w| small.ends_with(w)) || ["arr.", "arr"].contains(&small.as_str())
}

/// The name that belongs to such a line: on the right of it, or else below it
fn name_of(lines: &[TextLine], l: &TextLine) -> Option<usize> {
    let all = || lines.iter().enumerate();
    let gap = |n: &TextLine| (n.x - n.half_width) - (l.x + l.half_width);
    let beside =
        all().filter(|(_, n)| (n.y - l.y).abs() < l.half_height && (0.0..6.0 * l.half_height).contains(&gap(n)));
    let below = all().filter(|(_, n)| n.y - l.y > l.half_height && n.y - l.y < 6.0 * l.half_height);
    let below = below.filter(|(_, n)| (n.x - l.x).abs() < l.half_width.max(n.half_width));
    beside
        .min_by(|a, b| gap(a.1).total_cmp(&gap(b.1)))
        .or_else(|| below.min_by(|a, b| a.1.y.total_cmp(&b.1.y)))
        .map(|(i, _)| i)
}

/// As in "Text und Musik: ..."
fn credits_both(text: &str) -> bool {
    let start = text.split(": ").next().unwrap_or(text).to_lowercase();
    ["text", "worte", "words", "lyrics"].iter().any(|w| start.contains(w))
}

/// Where the words of a corrected text are, whose signs can be other ones and words of their own or parts of others. `words`:
/// the places of those in the `old` one, see [`TextLine::places`]
fn followed(old: &str, words: &[[f32; 3]], new: &str) -> Vec<[f32; 3]> {
    if old.split(' ').count() != words.len() {
        return Vec::new();
    }
    // Each letter has the same share of its word.
    let share = |(n, (word, &[x, y, half])): (usize, (&str, &[f32; 3]))| {
        let width = 2.0 * half / word.chars().count().max(1) as f32;
        let own = |(k, c)| Letter {
            char: c,
            word: n,
            x0: x - half + k as f32 * width,
            x1: x - half + (k + 1) as f32 * width,
            y,
        };
        word.chars().enumerate().map(own).collect::<Vec<_>>()
    };
    struct Letter {
        char: char,
        word: usize,
        x0: f32,
        x1: f32,
        y: f32,
    }
    let from: Vec<Letter> = old.split(' ').zip(words).enumerate().flat_map(share).collect();
    let to: Vec<char> = new.chars().filter(|c| *c != ' ').collect();
    // Number of changes from the letters behind each pair to one another
    let mut changes = vec![vec![0usize; to.len() + 1]; from.len() + 1];
    for i in (0..=from.len()).rev() {
        for k in (0..=to.len()).rev() {
            changes[i][k] = if i == from.len() || k == to.len() {
                from.len() - i + to.len() - k
            } else {
                let same = changes[i + 1][k + 1] + usize::from(from[i].char != to[k]);
                same.min(changes[i + 1][k] + 1).min(changes[i][k + 1] + 1)
            };
        }
    }
    let (mut i, mut k) = (0, 0);
    let mut out = Vec::new();
    for word in new.split(' ') {
        let end = k + word.chars().count();
        let first = i;
        // The first and the last letter, with those beside them that were left out
        let mut place: Option<(usize, usize)> = None;
        loop {
            let left = i < from.len() && changes[i][k] == changes[i + 1][k] + 1;
            if left && (k < end || place.is_some_and(|p| from[p.1].word == from[i].word)) {
                place = place.map(|p| (p.0, i));
                i += 1;
            } else if k == end {
                break;
            } else if i < from.len() && changes[i][k] == changes[i + 1][k + 1] + usize::from(from[i].char != to[k]) {
                let same = || (first..=i).find(|&j| from[j].word == from[i].word);
                place = Some((place.map_or_else(|| same().unwrap_or(i), |p| p.0), i));
                (i, k) = (i + 1, k + 1);
            } else {
                k += 1;
            }
        }
        // A sign that was added alone has no ink.
        let (x0, x1, y) = match place {
            Some((a, b)) => (from[a].x0, from[b].x1, from[a].y),
            None => from[..i].last().map_or((0.0, 0.0, 0.0), |l| (l.x1, l.x1, l.y)),
        };
        out.push([(x0 + x1) / 2.0, y, (x1 - x0) / 2.0]);
    }
    out
}

/// Finds out what the lines are about, from their place, size and words.
fn classify(lines: &mut [TextLine], staves: &[Staff]) {
    let top = |s: &Staff| s.y_at(-2.0, (s.x0 + s.x1) / 2.0);
    let bottom = |s: &Staff| s.y_at(2.0, (s.x0 + s.x1) / 2.0);
    let first = staves.iter().map(top).fold(f32::MAX, f32::min);
    let last = staves.iter().map(bottom).fold(0.0, f32::max);
    let (left, right) = (
        staves.iter().map(|s| s.x0).fold(f32::MAX, f32::min),
        staves.iter().map(|s| s.x1).fold(0.0, f32::max),
    );
    for l in lines.iter_mut() {
        l.kind = credit(&l.text);
    }
    let is_credit = |k: TextKind| matches!(k, TextKind::Composer | TextKind::Lyricist | TextKind::Arranger);
    for i in 0..lines.len() {
        if !is_credit(lines[i].kind) {
            continue;
        }
        let name = name_of(lines, &lines[i]).filter(|&n| {
            // More names can stand below the first ones.
            let below = lines[n].y - lines[i].y > lines[i].half_height;
            let beside = |o: &TextLine| (o.y - lines[n].y).abs() < o.half_height && is_open(&o.text);
            let more = below
                && lines[i].text.ends_with(',')
                && lines[n].half_height < 1.3 * lines[i].half_height
                && !lines.iter().any(beside);
            let open = is_open(&lines[i].text) || lines[n].text.starts_with("by ");
            lines[n].kind == TextKind::Other && (open || more)
        });
        if let Some(name) = name {
            lines[name].kind = lines[i].kind;
        }
    }
    // The sign has the size of the letters.
    for l in lines.iter_mut().filter(|l| l.kind == TextKind::Rights) {
        if let Some(rest) = ["O ", "0 ", "Q "].iter().find_map(|s| l.text.strip_prefix(s)) {
            l.write(format!("© {rest}"));
        }
    }
    // No title stands in brackets, even if the first one was not found.
    let bracket = |l: &TextLine| l.text.starts_with('(') || l.text.ends_with(')') && !l.text.contains('(');
    let head = |l: &TextLine| l.y < first && l.kind == TextKind::Other;
    let largest = lines.iter().filter(|l| head(l) && l.letters() > 2);
    let largest = largest.map(|l| l.half_height).fold(0.0, f32::max);
    // More lines are a text, for instance the rest of the song before.
    const MAX_LINES: usize = 3;
    let count = lines
        .iter()
        .filter(|l| head(l) && l.half_height > 0.85 * largest && l.letters() > 2);
    let has_title = count.count() <= MAX_LINES;
    // One of the lines of this size, and the lines of the same size below it
    let central = |l: &TextLine| (l.x - (left + right) / 2.0).abs() < 0.2 * (right - left);
    let mut title: Option<(f32, f32)> = None;
    for l in lines.iter_mut().filter(|l| has_title && head(l)) {
        // Words of the song that belong to a staff above can stand anywhere.
        let begins = title.is_some() || l.x - l.half_width < (left + right) / 2.0;
        let large = begins && l.half_height > 0.85 * largest && l.letters() > 2;
        match title {
            None if large && !bracket(l) => {
                l.kind = TextKind::Title;
                title = Some((l.y, l.half_height));
            }
            Some((y, h)) if large && l.y - y < 6.0 * h => {
                l.kind = TextKind::Title;
                title = Some((l.y, h));
            }
            Some((y, h)) if central(l) && l.y - y < 9.0 * h => l.kind = TextKind::Subtitle,
            _ => (),
        }
    }
    // The rights go over several lines.
    for i in 1..lines.len() {
        let l = &lines[i];
        let above = lines[..i]
            .iter()
            .rev()
            .find(|a| a.kind == TextKind::Rights && (a.x - l.x).abs() < a.half_width);
        let near = above.is_some_and(|a| l.y - a.y < 5.0 * a.half_height && l.half_height < 1.2 * a.half_height);
        if near && l.kind == TextKind::Other {
            lines[i].kind = TextKind::Rights;
        }
    }
    verses(lines, last);
}

/// Who wrote what, or whose rights it are
fn credit(text: &str) -> TextKind {
    const RIGHTS: [&str; 8] = [
        "© ",
        "(c)",
        "copyright",
        "rights",
        "rechte",
        "permission",
        "verlag",
        "publi",
    ];
    const COMPOSER: [&str; 9] = [
        "musik",
        "music",
        "melodie",
        "melody",
        "weise:",
        "komponist",
        "composed",
        "komponiert",
        "composer",
    ];
    const LYRICIST: [&str; 8] = [
        "text",
        "worte",
        "words",
        "lyrics",
        "dichtung",
        "lyric",
        "gedicht",
        "übersetzung",
    ];
    const ARRANGER: [&str; 7] = [
        "satz",
        "arr",
        "bearb",
        "adapted",
        "chorsatz",
        "notensatz",
        "arrangement",
    ];
    let small = text.to_lowercase();
    if small.starts_with('©') || RIGHTS.iter().any(|w| small.contains(w)) {
        return TextKind::Rights;
    }
    let start = small.trim_start_matches(|c: char| !c.is_alphabetic());
    let begins = |all: &[&str]| all.iter().any(|w| start.starts_with(w));
    // "Text und Musik: ..."
    let music = begins(&COMPOSER) || begins(&LYRICIST) && COMPOSER.iter().any(|w| start.contains(w));
    if music {
        TextKind::Composer
    } else if begins(&LYRICIST) {
        TextKind::Lyricist
    } else if begins(&ARRANGER) {
        TextKind::Arranger
    } else {
        TextKind::Other
    }
}

/// Number at the start of a line, and the text behind it. Digits can look like letters there.
fn numbered(text: &str) -> Option<(&str, &str)> {
    let (first, rest) = text.split_once(' ')?;
    let sign = first.trim_end_matches(['.', ')', ',']);
    let digits = !sign.is_empty() && sign.chars().all(|c| c.is_ascii_digit());
    let unclear = || sign.chars().count() == 1 && ALIKE.iter().any(|a| a.0.contains(sign));
    let capital = rest.starts_with(|c: char| c.is_uppercase() || "\"„“".contains(c));
    let number = digits && sign.len() < 3 || sign.len() < first.len() && unclear();
    (capital && number).then_some((sign, rest))
}

/// Signs that a digit is taken for
const ALIKE: [(&str, &str); 7] = [
    ("Sszgq9", "3589"),
    ("bGho", "65"),
    ("IlitfTr1", "1747"),
    ("BEaß", "836"),
    ("OoDUC0", "6890"),
    ("Zz2", "27"),
    ("A", "4"),
];

/// How well a sign at the start of a verse agrees with its number
fn agreement(sign: &str, number: u32) -> f32 {
    if sign.parse() == Ok(number) {
        return 1.0;
    }
    let number = number.to_string();
    let alike = |a: &(&str, &str)| a.0.contains(sign) && a.1.contains(&number);
    if ALIKE.iter().any(alike) { 0.5 } else { 0.0 }
}

/// Finds the blocks of further verses: each begins with a number, and its lines stand below one another.
fn verses(lines: &mut [TextLine], last_staff: f32) {
    /// Between the lines of a verse, in heights of a capital
    const MAX_DISTANCE: f32 = 2.6;
    let below = |l: &TextLine| l.y > last_staff && l.kind == TextKind::Other;
    let starts = (0..lines.len()).filter(|&i| below(&lines[i]) && numbered(&lines[i].text).is_some());
    let mut blocks: Vec<Vec<usize>> = starts.map(|i| vec![i]).collect();
    if blocks.is_empty() {
        return;
    }
    for i in 0..lines.len() {
        let l = &lines[i];
        if !below(l) || blocks.iter().any(|b| b[0] == i) {
            continue;
        }
        let follows = |b: &Vec<usize>| {
            let before = &lines[b[b.len() - 1]];
            let distance = (l.y - before.y) / (2.0 * before.half_height);
            let beside = (l.x - before.x).abs() < l.half_width.min(before.half_width);
            let alike = (0.7..1.4).contains(&(l.half_height / before.half_height));
            // One of its lines may be missing, but the others begin in the same place.
            let left = |l: &TextLine| l.x - l.half_width;
            let same = (left(l) - left(before)).abs() < 2.0 * l.half_height;
            let twice = b.len() > 1 && {
                let above = &lines[b[b.len() - 2]];
                let pitch = (before.y - above.y) / (2.0 * before.half_height);
                (1.7..2.3).contains(&(distance / pitch.max(0.1)))
            };
            ((0.5..MAX_DISTANCE).contains(&distance) || twice && same) && beside && alike
        };
        // Another verse can begin between it and an earlier one.
        let last = |b: &Vec<usize>| lines[b[b.len() - 1]].y;
        let near = blocks.iter_mut().filter(|b| follows(b));
        if let Some(b) = near.max_by(|a, b| last(a).total_cmp(&last(b))) {
            b.push(i);
        }
    }
    // Columns from left to right, and each from top to bottom
    let place = |b: &Vec<usize>| {
        let l = &lines[b[0]];
        (l.x - l.half_width, l.y)
    };
    let width = lines[blocks[0][0]].half_width;
    blocks.sort_by(|a, b| {
        let (a, b) = (place(a), place(b));
        if (a.0 - b.0).abs() < width {
            a.1.total_cmp(&b.1)
        } else {
            a.0.total_cmp(&b.0)
        }
    });
    // A single line is rather an imprint like "L. Smith".
    if blocks.iter().all(|b| b.len() == 1) {
        return;
    }
    // They are counted on. The first number that agrees best with all signs is right.
    let agree = |first: u32| -> f32 {
        let signs = blocks.iter().map(|b| numbered(&lines[b[0]].text).map_or("", |n| n.0));
        signs.zip(first..).map(|(sign, n)| agreement(sign, n)).sum()
    };
    let best = (1..=9).rev().max_by(|a, b| agree(*a).total_cmp(&agree(*b)));
    // Behind clear numbers, an "O" that cannot be the next one begins a line of the verse above it, as in "O night".
    let sign_of = |b: &Vec<usize>| numbered(&lines[b[0]].text).map_or("", |n| n.0);
    let other = best.and_then(|first| {
        let agrees = |i: usize| agreement(sign_of(&blocks[i]), first + i as u32);
        let clear = (0..blocks.len()).filter(|&i| agrees(i) == 1.0).count();
        let word = |i: &usize| ["O", "0"].contains(&sign_of(&blocks[*i])) && agrees(*i) == 0.0;
        let above = |i: &usize| {
            let (own, before) = (&lines[blocks[*i][0]], &lines[blocks[*i - 1][blocks[*i - 1].len() - 1]]);
            let distance = (own.y - before.y) / (2.0 * before.half_height);
            (0.5..MAX_DISTANCE).contains(&distance) && (own.x - before.x).abs() < own.half_width
        };
        (1..blocks.len()).find(|i| clear > 1 && word(i) && above(i))
    });
    if let Some(i) = other {
        let line = &mut lines[blocks[i][0]];
        if let Some((_, rest)) = numbered(&line.text) {
            line.write(format!("O {rest}"));
        }
        return verses(lines, last_staff);
    }
    let first = best.filter(|b| agree(*b) >= 0.5 * blocks.len() as f32);
    for (i, b) in blocks.iter().enumerate() {
        let number = first.map(|n| n + i as u32);
        for &k in b {
            lines[k].kind = TextKind::Verse;
            lines[k].verse = number;
        }
        let line = &mut lines[b[0]];
        if let (Some(n), Some((_, rest))) = (number, numbered(&line.text)) {
            line.write(format!("{n}. {rest}"));
        }
    }
}

/// So many clear lines show the letters of the others.
const MIN_CLEAR: usize = 3;
/// So many of them are read again with the others.
const TEACHERS: usize = 6;

/// How much of the ink of a word is explained
fn share(c: &Chunk) -> f32 {
    c.gain / c.line.energy().max(1.0)
}

/// Letters that are smaller than they seemed are never fewer. Then some of the print was left out.
fn loses_letters(before: &[Chunk], after: &[Chunk]) -> bool {
    let count = |all: &[Chunk]| {
        let letters = all.iter().flat_map(|c| c.text.chars());
        letters.filter(|c| c.is_alphanumeric()).count()
    };
    count(after) < count(before)
}

fn mean_share(all: &[Chunk]) -> f32 {
    all.iter().map(share).sum::<f32>() / all.len().max(1) as f32
}

/// Do they consist of the same ink? `x`: height of the small letters
fn is_same_place(a: &[Chunk], b: &[Chunk], x: f32) -> bool {
    const NEAR: f32 = 0.2;
    let ends = |g: &[Chunk]| (g[0].x0, g[g.len() - 1].x1);
    let (a, b) = (ends(a), ends(b));
    (a.0 - b.0).abs() < NEAR * x && (a.1 - b.1).abs() < NEAR * x
}

/// Some words with the same ones as they are shown, with all signs
struct Words<'a> {
    chunks: &'a [Chunk],
    text: String,
    /// Share of the letters in known words
    known: f32,
}

impl<'a> Words<'a> {
    fn new(chunks: &'a [Chunk], shown: &[Chunk]) -> Self {
        const FITS: f32 = 0.25;
        let text: Vec<&str> = shown.iter().map(|c| c.text.as_str()).collect();
        let text = corrected(&tidy(&text.join("-")));
        // One or two letters are easily known by chance, as in "Go." for "Co."
        let long = text.chars().filter(|c| c.is_alphanumeric()).count() > 2 || is_number(&text);
        // A known word that hardly explains the ink is one by chance.
        let sum = |of: fn(&Chunk) -> f32| chunks.iter().map(of).sum::<f32>();
        let fits = sum(|c| c.gain) > FITS * sum(|c| c.line.energy());
        let known = if long && fits {
            known_share(&text, true, SHORT)
        } else {
            0.0
        };
        Words { chunks, text, known }
    }

    /// Words with the ones that are connected with them by hyphens
    fn groups(chunks: &'a [Chunk], shown: &[Chunk]) -> Vec<Self> {
        let mut start = 0;
        let group = |g: &'a [Chunk]| {
            start += g.len();
            Words::new(g, &shown[start - g.len()..start])
        };
        chunks.split_inclusive(|c| !c.hyphen).map(group).collect()
    }

    fn count(&self, is: impl Fn(char) -> bool) -> usize {
        self.text.chars().filter(|c| is(*c)).count()
    }

    /// The same as [`TextLine::worth`]. A single word can be known by chance, as part of a name or by its beginning. `known`:
    /// does that count at all?
    fn worth(&self, known: bool) -> f32 {
        let ink: f32 = self.chunks.iter().map(|c| c.line.energy()).sum();
        let gain: f32 = self.chunks.iter().map(|c| c.gain).sum();
        gain / ink.max(1.0) + if known { 0.1 * self.known } else { 0.0 }
    }

    /// Can it stand for the other one? That is less certain than any difference in the ink. `capitals`: does the line consist
    /// of them?
    fn is_plausible_for(&self, own: &Words, capitals: bool) -> bool {
        self.has_signs_of(own, capitals) && self.known >= own.known.min(0.99)
    }

    /// See [`Words::is_plausible_for`]. Those that the other one lacks or has in addition say more than its letters.
    fn has_signs_of(&self, own: &Words, capitals: bool) -> bool {
        // Without the signs that were seen, there is less to explain, but they are hardly there by chance. Periods are.
        let signs = |w: &Words| w.text.chars().filter(|c| "():".contains(*c)).collect::<String>();
        let period = |c: char| c == '.';
        // Several figures look like many words, one of them like few others.
        let digit = |c: char| c.is_ascii_digit();
        let is_single = |w: &Words| w.count(char::is_alphanumeric) == 1;
        // These are also the shapes of capitals.
        let small = |c: char| c.is_lowercase() && !"cosvwxzl".contains(c);
        signs(self) == signs(own)
            && self.count(period) <= own.count(period)
            && (own.count(digit) > 0 || self.count(digit) == 0 || is_single(self) && is_single(own))
            && !(capitals && self.count(small) > own.count(small))
    }
}

/// Does a line consist of capitals? Titles do so as a whole.
fn consists_of_capitals(words: &[Words]) -> bool {
    let count = |is: fn(char) -> bool| words.iter().map(|w| w.count(is)).sum::<usize>();
    count(char::is_uppercase) > 2 * count(char::is_lowercase)
}

/// A lone stroke is an exclamation mark or a figure, see `corrected`.
fn is_stroke(text: &str) -> bool {
    matches!(text, "l" | "f" | "i" | "I" | "1")
}

/// Do two words only differ in a period of the first one between a capital and a figure, as in "C.7250"? No sentence and hardly any
/// abbreviation ends there.
fn is_false_period([one, two]: [&str; 2]) -> bool {
    let chars: Vec<char> = one.chars().collect();
    let false_one = chars
        .windows(3)
        .any(|c| c[0].is_uppercase() && c[1] == '.' && c[2].is_ascii_digit());
    false_one && one.replacen('.', "", 1) == two
}

/// The words of a line with those of another reading that are better, if there are any. `shown`: each of them with its signs;
/// `same_font`: otherwise, that they are known says nothing.
fn better_words(words: &[Chunk], other: &[Chunk], shown: [&[Chunk]; 2], x: f32, same_font: bool) -> Option<Vec<Chunk>> {
    let (words, others) = (Words::groups(words, shown[0]), Words::groups(other, shown[1]));
    let capitals = consists_of_capitals(&words);
    let count = |bracket: char| words.iter().map(|w| w.count(|c| c == bracket)).sum::<usize>();
    let is_open = count('(') != count(')');
    let mut changed = false;
    let mut all: Vec<Chunk> = Vec::new();
    for own in &words {
        let same = others.iter().find(|o| is_same_place(own.chunks, o.chunks, x));
        let stroke = is_stroke(&own.text);
        let digits = |w: &Words| w.count(|c| c.is_ascii_digit());
        let same = same.filter(|o| !(stroke && (capitals || !same_font)) && (same_font || digits(o) >= digits(own)));
        // Smaller differences are by chance, and larger ones between fonts and in short words.
        let short = own.count(char::is_alphanumeric) < 3;
        let margin = match (same_font, short) {
            (true, _) => 0.02,
            (false, false) => 0.05,
            (false, true) => 0.1,
        };
        let better = same.filter(|o| {
            // The word that is known without its bracket can be another one.
            let is_letter = is_open && has_letter_for_bracket(&own.text, &o.text);
            let known = same_font && !is_letter;
            (is_letter || o.is_plausible_for(own, capitals)) && o.worth(known) > own.worth(known) + margin
        });
        changed |= better.is_some();
        all.extend_from_slice(better.unwrap_or(own).chunks);
    }
    changed.then_some(all)
}

/// Do two words only differ in a bracket of the first one that is a letter in the other one, like ")" and "t"?
fn has_letter_for_bracket(own: &str, other: &str) -> bool {
    let is_letter = |(a, b): (char, char)| "()".contains(a) && b.is_alphabetic();
    own != other
        && own.chars().count() == other.chars().count()
        && own.chars().zip(other.chars()).all(|p| p.0 == p.1 || is_letter(p))
}

/// Are most letters of these heights so small that the blur of the image is as wide as their strokes? Blurred specks look like
/// letters that are still smaller.
fn are_small(heights: impl Iterator<Item = f32>) -> bool {
    const SMALL: Range<f32> = 5.5..17.0;
    let (small, others): (Vec<f32>, Vec<f32>) = heights.partition(|x| SMALL.contains(x));
    small.len() > others.len()
}

/// The words of a line that was read with sharp letters and with blurred ones, `shown` as in [`better_words`]. How much ink they
/// explain says nothing, because more of it fits blurred letters, also wrong ones. `differ`: how much more ink the blurred word
/// explains than the sharp one if both are printed the same way, first with sharp and then with blurred letters
fn sharp_or_blurred(
    [sharp, blurred]: [&[Chunk]; 2],
    shown: [&[Chunk]; 2],
    x: f32,
    differ: impl Fn(&Words, &Words) -> Option<f32>,
) -> Vec<Chunk> {
    /// Smaller differences are by chance. That a word is known says less than the ink, because many wrong ones are as well.
    const CLEAR: f32 = 0.5;
    /// How well a blurred word that is better known, or one that is not, has to fit compared with the sharp one if they cannot be
    /// printed the same way
    const KNOWN: f32 = 0.92;
    const UNKNOWN: f32 = 0.97;
    let (sharp, blurred) = (Words::groups(sharp, shown[0]), Words::groups(blurred, shown[1]));
    // Signs within a word show that some of its letters were misread, however well its parts are known. So does a single bracket.
    let is_torn = |w: &Words| {
        let core = w.text.trim_matches(|c: char| !c.is_alphanumeric());
        core.contains(|c: char| !c.is_alphanumeric() && !"’-.".contains(c)) || core.contains("..")
    };
    let known = |w: &Words| if is_torn(w) { 0.0 } else { w.known };
    let brackets = |b: char| sharp.iter().map(|w| w.count(|c| c == b)).sum::<usize>();
    let has_brackets = brackets('(') == brackets(')');
    let share = |all: &[Words]| {
        let letters = |w: &Words| w.count(char::is_alphanumeric) as f32;
        all.iter().map(|w| known(w) * letters(w)).sum::<f32>() / all.iter().map(letters).sum::<f32>().max(1.0)
    };
    // How well a word fits compared with the whole line that was read with the same letters
    let line = |all: &[Words]| {
        let sum = |of: fn(&Chunk) -> f32| all.iter().flat_map(|w| w.chunks).map(of).sum::<f32>();
        sum(|c| c.gain) / sum(|c| c.line.energy()).max(1.0)
    };
    let usual = [line(&sharp), line(&blurred)];
    let capitals = consists_of_capitals(&sharp);
    let begins_large = |w: &Words| w.text.starts_with(char::is_uppercase);
    let is_better = |blurred: &Words, sharp: &Words| {
        let lost = is_torn(sharp) || !has_brackets && sharp.count(|c| "()".contains(c)) > 0;
        let fit = blurred.worth(false) * usual[0] / (sharp.worth(false) * usual[1]).max(0.01);
        let same = lost || known(blurred) == known(sharp) && known(sharp) < 0.99;
        let is_name = begins_large(blurred) || !begins_large(sharp);
        if blurred.text == sharp.text || is_torn(blurred) || !lost && !blurred.has_signs_of(sharp, capitals) {
            return false;
        }
        // An m looks almost like that, so that the ink does not decide.
        if known(blurred) > known(sharp) && sharp.text.replace("rn", "m") == blurred.text {
            return true;
        }
        if let Some(ink) = differ(sharp, blurred) {
            // Hardly any word begins with both strokes of an "H".
            let strokes = ["ll", "Il", "lI"].iter().any(|s| sharp.text.starts_with(s));
            let is_h = strokes && blurred.text.starts_with('H');
            return ink > if is_h { -CLEAR } else { CLEAR };
        }
        (lost || known(blurred) >= known(sharp).min(0.99))
            && (known(blurred) > known(sharp) && fit > KNOWN || same && is_name && fit > UNKNOWN)
    };
    // Other words have no counterpart, because they were divided in another way.
    let (own, others, is_blurred) = match share(&blurred) >= share(&sharp) {
        true => (&blurred, &sharp, true),
        false => (&sharp, &blurred, false),
    };
    let word = |own: &Words| {
        let same = others.iter().find(|o| is_same_place(own.chunks, o.chunks, x));
        let (first, second) = (own, same.unwrap_or(own));
        let better = if is_blurred {
            !is_better(first, second)
        } else {
            is_better(second, first)
        };
        (if same.is_some() && better { second } else { first }).chunks.to_vec()
    };
    own.iter().flat_map(word).collect()
}

/// The words of a line, or those of other readings that explain more of the same ink if all are printed with the same letters. How
/// well a reading fits as a whole depends on chance, but this comparison hardly does. `shares`: the share of the ink of a word
/// that two texts explain, for all the letters that the line was read with
fn fitting_words(
    row: &Row,
    others: &[Row],
    x: f32,
    shares: impl Fn(&Chunk, &[[&str; 2]]) -> Vec<Vec<[f32; 2]>>,
) -> Vec<Chunk> {
    /// Letters that explain less than the best ones by this factor say nothing.
    const POOR: f32 = 0.9;
    /// Nobody can tell what such a word is.
    const UNREADABLE: f32 = 0.48;
    /// Of worse words, the difference has to be obvious.
    const READABLE: f32 = 0.58;
    const OBVIOUS: f32 = 0.1;
    /// How much more ink of the word has to be explained, and still more to give up a known word
    const CLEAR: f32 = 0.015;
    const KNOWN: f32 = 0.01;
    // Another sign explains more ink by chance.
    let is_possible = |texts: [&str; 2]| {
        let signs = |t: &str| {
            t.chars()
                .filter(|c| !c.is_alphanumeric() && !"-–&©/".contains(*c))
                .count()
        };
        signs(texts[1]) <= signs(texts[0])
    };
    // How much better is the second text, if clearly? `usual`: if most readings have it, it only must not be worse. `own`: what
    // the word explained when it was read. If both explain much less, their letters are in the wrong places.
    let better = |mut all: Vec<[f32; 2]>, texts: [&str; 2], known: f32, usual: bool, own: f32| {
        let best = all.iter().map(|s| s[0].max(s[1])).fold(0.0, f32::max);
        all.retain(|s| s[0].max(s[1]) > POOR * best.max(own));
        if all.is_empty() {
            return None;
        }
        // Where the letters disagree, it is by chance.
        let mut more: Vec<f32> = all.iter().map(|s| s[1] - s[0]).collect();
        more.sort_by(f32::total_cmp);
        let more = more.get(more.len().saturating_sub(1) / 2).copied().unwrap_or(0.0);
        let more = more + KNOWN * known.min(0.0);
        let least = match best {
            _ if best < READABLE => OBVIOUS,
            _ if is_false_period(texts) => -CLEAR,
            _ if usual => 0.0,
            _ => CLEAR,
        };
        (best > UNREADABLE && more >= least).then_some(more)
    };
    let known = |c: &[Chunk]| Words::new(c, c).known;
    // The words of another reading in the place of these ones
    let candidates = |own: &[Chunk]| -> Vec<&Chunk> {
        let all = others.iter().flat_map(|r| &r.chunks);
        all.filter(|o| is_same_place(own, std::slice::from_ref(o), x)).collect()
    };
    let mut out: Vec<Chunk> = Vec::new();
    let mut rest = &row.chunks[..];
    while let Some(own) = rest.first() {
        // Two words that are one with a hyphen between them
        if let [a, b, ..] = rest {
            let joined = format!("{}-{}", a.text, b.text);
            let one = candidates(&rest[..2]).into_iter().find(|o| {
                let texts = [joined.as_str(), &o.text];
                let shares = || shares(o, &[texts]).pop().unwrap_or_default();
                let two = o.text.split(['-', '–']).count() == 2;
                two && is_possible(texts) && better(shares(), texts, 0.0, false, 0.0).is_some()
            });
            if let Some(o) = one {
                out.push(Chunk {
                    hyphen: b.hyphen,
                    ..o.clone()
                });
                rest = &rest[2..];
                continue;
            }
        }
        let mut best = (0.0, own);
        let all = candidates(&rest[..1]);
        let readings = |text: &str| all.iter().filter(|o| o.text == text).count();
        let mut different: Vec<&Chunk> = Vec::new();
        for o in all.iter().filter(|_| !is_stroke(&own.text)) {
            let is_new = o.text != own.text && different.iter().all(|d| d.text != o.text);
            if is_new && is_possible([&own.text, &o.text]) {
                different.push(o);
            }
        }
        let pairs: Vec<[&str; 2]> = different.iter().map(|o| [own.text.as_str(), &o.text]).collect();
        for (o, shares) in different.iter().zip(shares(own, &pairs)) {
            let more = known(std::slice::from_ref(o)) - known(std::slice::from_ref(own));
            let usual = 2 * readings(&o.text) > all.len();
            if let Some(more) = better(shares, [&own.text, &o.text], more, usual, share(own))
                && (best.1.text == own.text || more > best.0)
            {
                best = (more, o);
            }
        }
        out.push(Chunk {
            hyphen: own.hyphen,
            ..best.1.clone()
        });
        rest = &rest[1..];
    }
    out
}

/// Reads the lines several times and keeps the best text of each.
struct Reader<'a> {
    found: &'a [Found],
    strips: &'a [Strip],
    best: Vec<Option<Reading>>,
    /// The other readings of each line. Are they printed with the same font?
    others: Vec<Vec<(Row, bool)>>,
    /// How each line can be printed. The better words can come from another reading.
    typesets: Vec<Vec<Rc<Typeset>>>,
}

struct Reading {
    line: TextLine,
    /// Without the signs that belong to no letter
    row: Row,
    /// Height of the small letters in the strip
    x: f32,
}

impl Reader<'_> {
    fn is_good(&self, i: usize) -> bool {
        self.best[i].as_ref().is_some_and(|l| l.line.known() > GOOD)
    }

    fn line(&self, row: &Row, x: f32) -> TextLine {
        let i = row.strip;
        let mut row = with_signs(&self.strips[i], row, x);
        add_ellipses(&self.strips[i], &mut row, x);
        line(&self.found[i], &row, &bullets(&self.strips[i], &row, x), x)
    }

    /// `k`: height of the small letters compared with the measured one; `sharp`, `print`: see [`read_lines`]
    fn read(&mut self, which: &[usize], k: f32, sharp: Option<Print>, print: &mut Option<Print>) {
        let x = k * X;
        let Some((rows, typeset)) = read_lines(self.strips, which, (ABOVE * X, x, sharp), print) else {
            return;
        };
        for other in &typeset.others {
            self.others[other.strip].push((other.clone(), false));
        }
        let typeset = Rc::new(typeset);
        for mut row in rows {
            let strip = row.strip;
            if !self.is_good(row.strip) {
                self.fit(&mut row, &typeset);
            }
            if let [.., before, last] = &mut row.chunks[..]
                && !typeset.is_sans()
                && is_thin_sign(&before.text, &last.text, (last.x1 - last.x0) / x)
            {
                // See `corrected`.
                last.text = "l".to_string();
            }
            let line = self.line(&row, x);
            let mut other = Some(Reading { line, row, x });
            let best = &mut self.best[strip];
            let worth = |r: &Option<Reading>| r.as_ref().map(|r| r.line.worth());
            if worth(&other) > worth(best) {
                std::mem::swap(best, &mut other);
            }
            self.typesets[strip].push(typeset.clone());
            self.others[strip].extend(other.map(|o| (o.row, true)));
        }
    }

    /// The readings with those words of the others that are better
    fn with_better_words(mut self) -> Vec<Reading> {
        let mut out: Vec<Reading> = Vec::new();
        for (best, others) in std::mem::take(&mut self.best).into_iter().zip(&self.others) {
            let Some(mut best) = best else { continue };
            for (other, same) in others {
                let shown = |row: &Row| with_signs(&self.strips[row.strip], row, best.x).chunks;
                let shown = [shown(&best.row), shown(other)];
                let better = better_words(&best.row.chunks, &other.chunks, [&shown[0], &shown[1]], best.x, *same);
                if let Some(chunks) = better {
                    best.row.chunks = chunks;
                    best.line = self.line(&best.row, best.x);
                }
            }
            out.push(best);
        }
        out
    }

    /// The best lines, each with its number, with those of the same reader for blurred letters
    fn with_blurred(self, blurred: Reader) -> Vec<(usize, TextLine)> {
        /// Specks that are taken for blurred letters are seldom so many.
        const MIN_LETTERS: usize = 6;
        let again = Reader {
            best: Vec::new(),
            others: Vec::new(),
            typesets: Vec::new(),
            ..self
        };
        let typesets = [self.typesets.clone(), blurred.typesets.clone()];
        let rows_of = |r: &Reader, i: usize| -> Vec<Row> {
            let best = r.best[i].iter().map(|b| b.row.clone());
            best.chain(r.others[i].iter().map(|o| o.0.clone())).collect()
        };
        let readings: Vec<Vec<Row>> = (0..self.found.len())
            .map(|i| [rows_of(&self, i), rows_of(&blurred, i)].concat())
            .collect();
        // The words of the line that fit best of all that were read there
        let decided = |i: usize, mut reading: Reading| -> TextLine {
            let typesets: Vec<Rc<Typeset>> = typesets.iter().flat_map(|t| t[i].iter().cloned()).collect();
            let row = &reading.row;
            reading.row.chunks = fitting_words(row, &readings[i], reading.x, |c, pairs| {
                let mut out = vec![Vec::new(); pairs.len()];
                for t in typesets.iter().filter(|_| !pairs.is_empty()) {
                    for (out, gains) in out.iter_mut().zip(gains_of_all(&again.strips[i], row, c, t, pairs)) {
                        out.extend(gains.map(|[a, b, ink]| [a, b].map(|g| g / ink.max(1.0))));
                    }
                }
                out
            });
            // It is as much of a text as before.
            let line = again.line(&reading.row, reading.x);
            TextLine {
                score: line.score.max(reading.line.score),
                ..line
            }
        };
        let mut blurred: Vec<Reading> = blurred.with_better_words();
        let mut out = Vec::new();
        for sharp in self.with_better_words() {
            let i = sharp.row.strip;
            let same = blurred.iter().position(|b| b.row.strip == i);
            let Some(mut other) = same.map(|i| blurred.swap_remove(i)) else {
                out.push((i, decided(i, sharp)));
                continue;
            };
            let shown = |r: &Reading| with_signs(&again.strips[r.row.strip], &r.row, r.x).chunks;
            let shown = [shown(&sharp), shown(&other)];
            // A line that could not be read at all with sharp letters has nothing to keep.
            if !sharp.line.is_text() {
                let is_text = other.line.is_text() && other.line.letters() >= MIN_LETTERS;
                out.push((i, if is_text { decided(i, other) } else { sharp.line }));
                continue;
            }
            // Compares both words at the places of `row`, with the letters that fit best.
            let print = |row: &Row, own: &Words, texts: [&Words; 2], typesets: &[Rc<Typeset>]| -> Option<f32> {
                let pairs = || texts[0].chunks.iter().zip(texts[1].chunks);
                let all = typesets.iter().filter_map(|t| {
                    let one = |(c, (a, b)): (&Chunk, (&Chunk, &Chunk))| {
                        gains(&again.strips[i], row, c, t, [&a.text, &b.text])
                    };
                    let all: Vec<[f32; 3]> = own.chunks.iter().zip(pairs()).map(one).collect::<Option<_>>()?;
                    let sum = |k: usize| all.iter().map(|g| g[k]).sum::<f32>();
                    Some((sum(0).max(sum(1)) / sum(2).max(1.0), sum(1) - sum(0)))
                });
                all.max_by(|a, b| a.0.total_cmp(&b.0)).map(|b| b.1)
            };
            let differ = |a: &Words, b: &Words| {
                let same = a.chunks.len() == b.chunks.len();
                let sharp = print(&sharp.row, a, [a, b], &typesets[0][i]).filter(|_| same);
                let blurred = print(&other.row, b, [a, b], &typesets[1][i]).filter(|_| same);
                (sharp.is_some() || blurred.is_some()).then(|| sharp.unwrap_or(0.0) + blurred.unwrap_or(0.0))
            };
            let chunks = [&sharp.row.chunks[..], &other.row.chunks];
            other.row.chunks = sharp_or_blurred(chunks, [&shown[0], &shown[1]], sharp.x, differ);
            other.line = again.line(&other.row, sharp.x);
            other.x = sharp.x;
            out.push((i, decided(i, if other.line.is_text() { other } else { sharp })));
        }
        out
    }

    /// Part of a title can be printed in smaller letters. Words that are hardly explained are read again as such.
    fn read_smaller(&mut self, which: &[usize], print: &mut Option<Print>) {
        const POOR: f32 = 0.55;
        const BETTER: f32 = 0.08;
        let mixed = |i: &usize| {
            self.best[*i].as_ref().is_some_and(|b| {
                let poor = b.row.chunks.iter().filter(|c| share(c) < POOR).count();
                poor > 0 && poor < b.row.chunks.len()
            })
        };
        let which: Vec<usize> = which.iter().copied().filter(mixed).collect();
        let x = SMALLER * X;
        let Some((rows, typeset)) = read_lines(self.strips, &which, (ABOVE * X, x, None), print) else {
            return;
        };
        for mut small in rows {
            self.fit(&mut small, &typeset);
            let Some(best) = &mut self.best[small.strip] else {
                continue;
            };
            // Runs of poor words are replaced as a whole, because the gaps differ.
            let mut chunks: Vec<Chunk> = Vec::new();
            let mut rest = std::mem::take(&mut best.row.chunks).into_iter().peekable();
            while let Some(c) = rest.next() {
                let mut run = vec![c];
                while share(&run[0]) < POOR && rest.peek().is_some_and(|c| share(c) < POOR) {
                    run.extend(rest.next());
                }
                let (x0, x1) = (run[0].x0, run[run.len() - 1].x1);
                let inside = |c: &&Chunk| (x0 - 2.0..x1 + 2.0).contains(&((c.x0 + c.x1) / 2.0));
                let other: Vec<Chunk> = small.chunks.iter().filter(inside).cloned().collect();
                let better = mean_share(&run) < POOR && mean_share(&other) > mean_share(&run) + BETTER;
                chunks.extend(if better { other } else { run });
            }
            best.row.chunks = chunks;
            let (row, x) = (best.row.clone(), best.x);
            let line = self.line(&row, x);
            if let Some(best) = &mut self.best[small.strip] {
                best.line = line;
            }
        }
    }

    /// Some words of a line can be printed in another type, like a title in italics behind what was made of it. They are hardly
    /// explained, and are read again on their own.
    fn read_other_type(&mut self, i: usize) {
        const POOR: f32 = 0.55;
        /// Fewer letters do not show their type.
        const LETTERS: usize = 4;
        /// So many letters with so many known words among them are hardly a picture.
        const LONG: usize = 12;
        const KNOWN: f32 = 0.25;
        const FAINT: f32 = 0.4;
        let can_be_text = |l: &TextLine| l.is_text() || l.letters() >= LONG && l.score > FAINT && l.known() > KNOWN;
        let letters = |c: &Chunk| c.text.chars().filter(|c| c.is_alphanumeric()).count();
        let Some(best) = self.best[i].as_ref().filter(|b| can_be_text(&b.line)) else {
            return;
        };
        let all = &best.row.chunks;
        let is_poor = |c: &Chunk| share(c) < POOR;
        let (Some(from), Some(to)) = (all.iter().position(is_poor), all.iter().rposition(is_poor)) else {
            return;
        };
        let part = &all[from..=to];
        let poor: usize = part.iter().filter(|c| is_poor(c)).map(letters).sum();
        if poor >= LETTERS && 2 * poor >= part.iter().map(letters).sum() {
            self.read_anew(i, from..to + 1, (1.0, false));
        }
    }

    /// Titles can have a font that is too rare to be tried for all lines. And with a bracket or many capitals in the line, its
    /// small letters are often taken for larger ones than they are.
    fn read_title(&mut self, i: usize) {
        const POOR: f32 = 0.65;
        const LETTERS: usize = 4;
        for print in [(1.0, true), (SMALLER, false)] {
            let best = self.best[i].as_ref();
            let best = best.filter(|b| b.line.is_text() && b.line.letters() >= LETTERS);
            if let Some(all) = best.map(|b| &b.row.chunks).filter(|all| mean_share(all) < POOR) {
                self.read_anew(i, 0..all.len(), print);
            }
        }
    }

    /// Reads some words of a line with a print of their own, and keeps them if that explains clearly more. `size`:
    /// compared with that of the line; `title`: see [`read_part`]
    fn read_anew(&mut self, i: usize, which: Range<usize>, (size, title): (f32, bool)) {
        /// How much more ink has to be explained, and still more in a rare font
        const BETTER: f32 = 0.05;
        const RARE: f32 = 0.03;
        /// The same for each known word that is lost, as a share of the letters
        const KNOWN: f32 = 0.1;
        let Some(best) = &self.best[i] else {
            return;
        };
        let all = &best.row.chunks;
        let part = &all[which.clone()];
        // With the signs that belong to no letter
        let (first, last) = (&part[0], &part[part.len() - 1]);
        let left = first.around.0.map_or(first.x0, |a| a.1.min(first.x0));
        let signs = [last.mark, last.around.1].into_iter().flatten().map(|m| m.1);
        let ends = (left - 1.0, signs.fold(last.x1, f32::max) + 1.0);
        let x = size * best.x;
        let Some((mut row, typeset)) = read_part(self.strips, (i, ends), (ABOVE * X, x), title) else {
            return;
        };
        self.fit(&mut row, &typeset);
        if let Some(end) = row.chunks.last_mut() {
            end.hyphen = last.hyphen;
        }
        let known = |c: &[Chunk]| Words::new(c, c).known;
        let lost = (known(part) - known(&row.chunks)).max(0.0);
        if mean_share(&row.chunks) < mean_share(part) + BETTER + KNOWN * lost + if title { RARE } else { 0.0 } {
            return;
        }
        if size < 1.0 && loses_letters(part, &row.chunks) {
            return;
        }
        let chunks = [&all[..which.start], &row.chunks, &all[which.end..]].concat();
        let new = Row { chunks, ..row };
        let line = self.line(&new, x);
        let old = self.best[i].replace(Reading { line, row: new, x });
        self.others[i].extend(old.map(|o| (o.row, true)));
        self.typesets[i].push(Rc::new(typeset));
    }

    /// Reads the words again whose letters have other proportions than those of the font.
    fn fit(&self, row: &mut Row, typeset: &Typeset) {
        fit_row(&self.strips[row.strip], row, typeset);
    }

    /// The lines that are not clear yet. Pictures stay unreadable.
    fn hard(&self, which: &[usize]) -> Vec<usize> {
        let hard = |i: &usize| {
            let line = self.best[*i].as_ref().map(|l| &l.line);
            line.is_some_and(|l| l.score > NOISE && l.worth() < 0.9)
        };
        which.iter().copied().filter(hard).collect()
    }

    /// The lines that are not clear yet, with a few others that show the shapes of the letters. Pictures stay unreadable.
    fn poor(&self, which: &[usize]) -> Vec<usize> {
        let text = |i: &usize| self.best[*i].as_ref().is_some_and(|l| l.line.score > NOISE);
        let (good, mut poor): (Vec<usize>, Vec<usize>) =
            which.iter().copied().filter(text).partition(|&i| self.is_good(i));
        if !poor.is_empty() {
            poor.extend(good.into_iter().take(TEACHERS));
        }
        poor
    }
}

/// Letters in numbers and the sign in "Copyright O 1998" that look like others. A word with two figures and nothing but such
/// letters is a number.
fn corrected(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for word in text.split(' ') {
        let digits = word.chars().filter(char::is_ascii_digit).count();
        let number = |c: char| !c.is_alphabetic() || "IliO".contains(c);
        let year = |w: &str| w.chars().take_while(char::is_ascii_digit).count() == 4;
        let word = if digits >= 2 && word.chars().all(number) {
            let one = |c: char| match c {
                'I' | 'l' | 'i' => '1',
                'O' => '0',
                c => c,
            };
            word.chars().map(one).collect()
        } else {
            capitals(word)
        };
        if let [.., before, sign] = &mut out[..]
            && before.eq_ignore_ascii_case("copyright")
            && matches!(sign.as_str(), "O" | "0" | "o" | "Q")
            && (year(&word) || is_roman(&word))
        {
            *sign = "©".to_string();
        }
        out.push(word);
    }
    // As a word of its own behind capitals, a thin stroke is an exclamation mark, as in "GLORIA l".
    if let [.., before, last] = &mut out[..]
        && matches!(last.as_str(), "l" | "l-" | "f" | "i" | "I-")
        && is_in_capitals(before)
    {
        *last = std::mem::take(before).trim_end_matches('.').to_string() + "!";
        out.retain(|w| !w.is_empty());
    }
    // An initial behind another one has a period, too, as in "J. B Hill".
    for i in 1..out.len().saturating_sub(1) {
        let initial = |w: &str| w.len() == 1 && w.chars().all(|c| c.is_ascii_uppercase());
        let name = out[i + 1].starts_with(|c: char| c.is_uppercase() || c.is_ascii_digit());
        if out[i - 1].strip_suffix('.').is_some_and(initial) && initial(&out[i]) && name {
            out[i].push('.');
        }
    }
    if let [first, second, ..] = &mut out[..]
        && matches!(first.as_str(), "0" | "o")
        && is_in_capitals(second)
    {
        *first = "O".to_string();
    }
    with_opened(&out.join(" "))
}

/// Is it an exclamation mark behind capitals that was read as the number I or 1? With serifs, these are wider. `width`: in
/// heights of a small letter
fn is_thin_sign(before: &str, text: &str, width: f32) -> bool {
    const THIN: f32 = 0.55;
    matches!(text, "I" | "1") && is_in_capitals(before) && width < THIN
}

/// The bracket in front of years, as in "(1835–1921)", or of a whole line, if another sign was read for it
fn with_opened(text: &str) -> String {
    let quoted = text.strip_prefix(['’', '‘', '\'']).and_then(|t| t.strip_suffix(')'));
    if let Some(inner) = quoted.filter(|t| !t.contains(['(', ')', '’', '‘', '\''])) {
        return format!("({inner})");
    }
    let text = text.to_string();
    let digits = |t: &str| t.chars().rev().take_while(char::is_ascii_digit).count();
    let Some(end) = text
        .find(')')
        .filter(|&k| !text[..k].contains('(') && digits(&text[..k]) == 4)
    else {
        return text;
    };
    let years = |c: char| c.is_ascii_digit() || "–- ".contains(c);
    let before = text[..end].trim_end_matches(years);
    let after = text[before.len()..].trim_start();
    // As a word of its own, or a sign that is no letter
    let sign = |c: char| "+†".contains(c);
    let name = match before.strip_suffix(|c| sign(c) || "tilf".contains(c)) {
        Some(name) if name.ends_with(' ') || before.ends_with(sign) => name.trim_end(),
        _ => return text,
    };
    let year = after.chars().take_while(char::is_ascii_digit).count() == 4;
    if year && !name.is_empty() {
        format!("{name} ({after}")
    } else {
        text
    }
}

/// Several capital letters and no small ones
pub(crate) fn is_in_capitals(word: &str) -> bool {
    word.chars().filter(|c| c.is_uppercase()).count() > 2 && !word.contains(char::is_lowercase)
}

/// Combinations that no word has: an M with its middle down to the line looks like "AA", the foot of an L like a period, and an
/// H with a thin or broken middle like "I-l".
fn capitals(word: &str) -> String {
    let mut all: Vec<char> = word.chars().collect();
    let first = all.iter().position(|c| c.is_alphabetic()).unwrap_or(0);
    if matches!(all[first..], ['A', 'A', c, ..] if c.is_alphabetic()) {
        all.splice(first..first + 2, ['M']);
    }
    if matches!(all[first..], ['I' | 'l', '-', 'I' | 'l', c, ..] if c.is_lowercase()) {
        all.splice(first..first + 3, ['H']);
    }
    // No word begins with a "ß".
    for k in first..all.len().saturating_sub(1) {
        if all[k] == 'ß' && (k == 0 || !all[k - 1].is_alphabetic()) && all[k + 1].is_alphabetic() {
            all[k] = 'B';
        }
    }
    // The halves of a W
    if let Some(k) = all
        .windows(3)
        .position(|w| w[0] == 'V' && w[1] == 'V' && w[2].is_alphabetic() && w[2] != 'V')
    {
        all.splice(k..k + 2, ['W']);
    }
    // An I is no letter in the middle of a word, unless its beginning is one, as in "McIntosh".
    let vowel = |c: char| "aeiouyäöüAEIOUYÄÖÜ".contains(c);
    for k in 1..all.len().saturating_sub(1) {
        let (before, next) = (all[k - 1], all[k + 1]);
        if all[k] == 'I' && before.is_alphabetic() && before != 'c' && next.is_lowercase() {
            all[k] = if vowel(before) || vowel(next) { 'l' } else { 'i' };
        }
    }
    // The letters of an order number, as in "AI-B1234", are capitals.
    let end = all.iter().rposition(|c| !c.is_ascii_digit()).map_or(0, |k| k + 1);
    if all.len() - end > 2
        && let Some((last, before)) = all[..end].split_last_mut()
        && last.is_uppercase()
        && before.contains(&'-')
        && before.first().is_some_and(|c| c.is_uppercase())
    {
        let small = before.iter_mut().filter(|c| "il".contains(**c));
        small.for_each(|c| *c = 'I');
    }
    // Nor has a word three of the same letter, but the strokes of an "l" are easily doubled.
    if !is_prose_word(word) {
        while let Some(k) = all.windows(3).position(|w| w == ['l', 'l', 'l']) {
            all.remove(k);
        }
    }
    // Such letters have the same shape as capitals.
    let large = all.iter().filter(|c| c.is_uppercase()).count();
    let shape = |c: &char| !c.is_lowercase() || "cosvwxzlf".contains(*c);
    if large > 2 && all.iter().all(shape) {
        let mut k = 1;
        while k + 2 < all.len() {
            if all[k - 1].is_uppercase() && "Il".contains(all[k]) && all[k + 1] == '.' && all[k + 2].is_uppercase() {
                all.splice(k..k + 2, ['L']);
            }
            k += 1;
        }
        let last = all.len() - 1;
        for (i, c) in all.iter_mut().enumerate() {
            if "cosvwxz".contains(*c) {
                c.make_ascii_uppercase();
            } else if i == last && "lf".contains(*c) {
                *c = '!';
            } else if *c == 'l' {
                *c = 'I';
            }
        }
    }
    all.into_iter().collect()
}

/// A year in Roman numerals
fn is_roman(word: &str) -> bool {
    word.len() >= 4 && word.starts_with('M') && word.chars().all(|c| "MDCLXVI".contains(c))
}

/// Removes gaps where text has none, as in "( 1 822–93)" and "süß , eia".
fn tidy(text: &str) -> String {
    let mut out = String::new();
    let all: Vec<char> = text.chars().collect();
    let digits = |from: usize| all[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let mut open = false;
    for (i, &c) in all.iter().enumerate() {
        open = c == '(' || open && c != ')';
        let next = all.get(i + 1).copied().unwrap_or(' ');
        if c == ' ' {
            let before = out.chars().last().unwrap_or(' ');
            // Years stand in brackets.
            let count = out.chars().rev().take_while(char::is_ascii_digit).count();
            let year = open && count > 0 && count + digits(i + 1) == 4;
            if before == ' ' || before == '(' || ",.;:)!?".contains(next) || year {
                continue;
            }
        }
        // From one year to another
        let is_year = out.chars().rev().take_while(char::is_ascii_digit).count() == 4;
        if c == '-' && is_year && digits(i + 1) >= 2 {
            out.push('–');
            continue;
        }
        // A word follows a colon with a gap.
        if c.is_alphabetic() && out.ends_with(':') {
            out.push(' ');
        }
        out.push(c);
    }
    out.trim_end().to_string()
}

/// Does the gap between two words belong to a "1"? It is as wide as other figures in many fonts, with much paper beside it.
/// `gap`: in x-heights
fn is_within_number(before: &str, after: &str, gap: f32) -> bool {
    const WIDEST: f32 = 0.5;
    // Letters that look like a "1" stand for one beside other figures.
    let digits = |word: &str| word.chars().take_while(char::is_ascii_digit).count();
    let last = before.rsplit(' ').next().unwrap_or_default();
    // The first figure of a year
    if matches!(last, "I" | "l" | "i" | "1") && digits(after) == 3 && after.starts_with(|c| c > '3') {
        return gap < WIDEST;
    }
    let digit = |word: &str, c: Option<char>| match c {
        Some('I' | 'l') if word.contains(|c: char| c.is_ascii_digit()) => Some('1'),
        c => c.filter(char::is_ascii_digit),
    };
    let ends = (digit(last, last.chars().last()), digit(after, after.chars().next()));
    matches!(ends, (Some(a), Some(b)) if a == '1' || b == '1') && gap < WIDEST
}

/// Places of the round dots at half the height of the letters that stand between the words, as in "Garden • Harbor".
/// `x`: height of the small letters
fn bullets(strip: &Strip, r: &Row, x: f32) -> Vec<f32> {
    /// Width and height, and height of the middle above the baseline, in x-heights
    const SIZE: Range<f32> = 0.18..0.62;
    const MIDDLE: Range<f32> = 0.4..1.0;
    const ROUND: f32 = 1.5;
    /// Least gap to the words. Blurred hyphens stand closer to them.
    const GAP: f32 = 0.36;
    /// A little less is enough for a large one in the middle between them, with gaps that differ less.
    const LEAST: f32 = 0.3;
    const EVEN: f32 = 1.5;
    const LARGE: f32 = 0.4;
    let dot = |p: &&Piece| {
        let (w, h) = (p.width() / x, p.height() / x);
        let middle = (r.baseline - (p.y0 + p.y1) as f32 / 2.0) / x;
        SIZE.contains(&w) && SIZE.contains(&h) && MIDDLE.contains(&middle) && w.max(h) < ROUND * w.min(h)
    };
    let apart = |p: &&Piece| {
        let on_line = |o: &&Piece| (r.baseline - 1.6 * x..r.baseline).contains(&((o.y0 + o.y1) as f32 / 2.0));
        let others = strip.pieces.iter().filter(|o| o.id != p.id).filter(on_line);
        let gaps = others.map(|o| (p.x0 as f32 - o.x1 as f32, o.x0 as f32 - p.x1 as f32));
        // Behind the word before it, and in front of the next one
        let least = |old: f32, gap: f32, other: f32| if gap > other { old.min(gap / x) } else { old };
        let (a, b) = gaps.fold((f32::MAX, f32::MAX), |g, o| {
            (least(g.0, o.0, o.1), least(g.1, o.1, o.0))
        });
        let (small, large) = (a.min(b), a.max(b));
        small >= GAP || small >= LEAST && large < EVEN * small && p.height() > LARGE * x
    };
    let words = || r.chunks.iter().filter(|c| c.text.contains(char::is_alphabetic));
    let between = |at: &f32| words().any(|c| c.x1 < *at) && words().any(|c| c.x0 > *at);
    let dots = strip.pieces.iter().filter(dot).filter(apart);
    let mut out: Vec<f32> = dots.map(|p| (p.x0 + p.x1) as f32 / 2.0).filter(between).collect();
    out.sort_by(f32::total_cmp);
    out
}

/// Three equal dots on the line behind a word show that it goes on, even if only one of them was read.
fn add_ellipses(strip: &Strip, r: &mut Row, x: f32) {
    /// Width and height, and distance of the lower edge from the baseline, in x-heights
    const SIZE: Range<f32> = 0.12..0.5;
    const LOW: f32 = 0.16;
    /// From one dot to the next one, and how much the two distances may differ
    const PITCH: Range<f32> = 0.25..1.0;
    const EVEN: f32 = 0.16;
    /// Gap between the word and the first dot
    const NEAR: f32 = 0.7;
    const TOP: f32 = 1.6;
    // Everything on the line, from left to right
    let on_line = |p: &&Piece| (p.y1 as f32) > r.baseline - TOP * x && (p.y0 as f32) < r.baseline;
    let mut pieces: Vec<&Piece> = strip.pieces.iter().filter(on_line).collect();
    pieces.sort_by_key(|p| p.x0);
    let dot = |p: &Piece| {
        let low = (p.y1 as f32 - r.baseline).abs() < LOW * x;
        low && SIZE.contains(&(p.width() / x)) && SIZE.contains(&(p.height() / x))
    };
    let middle = |p: &Piece| (p.x0 + p.x1) as f32 / 2.0;
    for run in pieces.chunk_by(|a, b| dot(a) && dot(b) && PITCH.contains(&((middle(b) - middle(a)) / x))) {
        let [a, b, c] = run else {
            continue;
        };
        if ((middle(b) - middle(a)) - (middle(c) - middle(b))).abs() > EVEN * x {
            continue;
        }
        let (x0, x1) = (a.x0 as f32, c.x1 as f32);
        let letters = |c: &Chunk| c.text.contains(char::is_alphabetic);
        // Without what was read there
        r.chunks
            .retain(|c| letters(c) || c.x0 < x0 - 0.1 * x || c.x1 > x1 + 0.1 * x);
        let end = pieces.iter().filter(|p| p.x0 < a.x0).map(|p| p.x1).max();
        let near = end.is_some_and(|end| x0 - (end as f32) < NEAR * x);
        let word = r.chunks.iter_mut().rev().find(|c| c.x0 < x0);
        if let Some(word) = word.filter(|w| near && letters(w)) {
            word.text = word.text.trim_end_matches(['.', ',', ':', ';']).to_string() + "...";
            word.x1 = word.x1.max(x1);
        }
    }
}

/// `bullets`: see [`bullets`], `x`: height of the small letters in the row
fn line(f: &Found, r: &Row, bullets: &[f32], x: f32) -> TextLine {
    let mut text = String::new();
    let mut end = 0.0;
    // Left and right end of each word of the text
    let mut words: Vec<(f32, f32)> = Vec::new();
    for (i, c) in r.chunks.iter().enumerate() {
        // Something else can have been read there.
        if bullets.iter().any(|&b| (c.x0..c.x1).contains(&b)) && !c.text.chars().any(char::is_alphanumeric) {
            continue;
        }
        if let Some(&b) = bullets.iter().find(|&&b| i > 0 && (end..c.x0).contains(&b)) {
            words.push((b - 0.3 * x, b + 0.3 * x));
            text.truncate(text.trim_end_matches('-').len());
            text.push_str(" •");
        }
        let within = is_within_number(&text, &c.text, (c.x0 - end) / x);
        end = c.x1;
        if !text.is_empty() && !text.ends_with('-') && !within {
            text.push(' ');
        }
        match words.last_mut() {
            Some(word) if !text.is_empty() && !text.ends_with(' ') => word.1 = c.x1,
            _ => words.push((c.x0, c.x1)),
        }
        text.push_str(&c.text);
        if c.hyphen {
            text.push('-');
        }
    }
    let ink: f32 = r.chunks.iter().map(|c| c.line.energy()).sum();
    let gain: f32 = r.chunks.iter().map(|c| c.gain).sum();
    let (x0, x1) = f.ends();
    let middle = (x0 + x1) / 2.0;
    let k = f.x / X;
    let place = |(u0, u1): (f32, f32)| {
        let center = x0 + ((u0 + u1) / 2.0 - BESIDE * X) * k;
        [center, f.y_at(center) - 0.72 * f.x, (u1 - u0) / 2.0 * k]
    };
    let result = corrected(&tidy(&text));
    let mut line = TextLine {
        words: words.into_iter().map(place).collect(),
        text,
        kind: TextKind::Other,
        verse: None,
        x: middle,
        y: f.y_at(middle) - 0.72 * f.x,
        half_width: (x1 - x0) / 2.0,
        half_height: 0.72 * f.x,
        score: gain / ink.max(1.0),
        manual: false,
    };
    line.write(result);
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jumps::JumpKind;
    use crate::letters::Line;

    /// A line with its left edge at 100
    fn line(text: &str, y: f32) -> TextLine {
        let half_width = 5.0 * text.chars().count() as f32;
        TextLine {
            text: text.to_string(),
            kind: TextKind::Other,
            verse: None,
            x: 100.0 + half_width,
            y,
            half_width,
            half_height: 10.0,
            score: 1.0,
            manual: false,
            words: Vec::new(),
        }
    }

    #[test]
    fn plain_words_are_read_with_the_texts() {
        let word = |text: &str| Direction {
            staff: 0,
            text: text.to_string(),
            x: 120.0,
            y: 50.0,
            half_width: 20.0,
            half_height: 10.0,
            score: 1.0,
            framed: false,
            manual: false,
        };
        let known = |text: &str| {
            places(&Page {
                directions: vec![word(text)],
                ..Page::default()
            })
        };
        assert!(known("Echo").is_empty());
        assert_eq!(known("dolce"), [[100.0, 40.0, 140.0, 60.0]]);
        // Then the word is no other text, unless it belongs to a longer one.
        assert!(line("Echo", 50.0).is_same_as(&word("Echo")));
        assert!(!line("Echo", 90.0).is_same_as(&word("Echo")));
        assert!(!line("Echo Song for Two", 50.0).is_same_as(&word("Echo")));
    }

    #[test]
    fn words_keep_their_places_in_corrected_texts() {
        // Each letter is 10 wide, and so are the gaps.
        let places = |old: &str, new: &str| {
            let mut x = 0.0;
            let words = old.split(' ').map(|w| {
                let half = 5.0 * w.chars().count() as f32;
                x += 2.0 * half + 10.0;
                [x - 10.0 - half, 7.0, half]
            });
            let mut line = TextLine {
                text: old.to_string(),
                words: words.collect(),
                ..TextLine::default()
            };
            line.write(new.to_string());
            let ends = |w: &[f32; 3]| (w[0] - w[2], w[0] + w[2]);
            line.places().unwrap().iter().map(ends).collect::<Vec<_>>()
        };
        assert_eq!(places("GOLDEN CHAIN I-", "GOLDEN CHAIN!"), [(0.0, 60.0), (70.0, 150.0)]);
        assert_eq!(places("Hill t 1835 )", "Hill (1835)"), [(0.0, 40.0), (50.0, 130.0)]);
        assert_eq!(
            places("by VVill:Anna 0", "by Will: Anna O"),
            [(0.0, 20.0), (30.0, 90.0), (90.0, 130.0), (140.0, 150.0)]
        );
    }

    #[test]
    fn numbers_have_serifs() {
        assert!(is_thin_sign("GLORIA", "I", 0.38) && is_thin_sign("GLORIA", "1", 0.38));
        assert!(
            !is_thin_sign("PART", "I", 0.65) && !is_thin_sign("PART", "1", 0.6) && !is_thin_sign("Part", "1", 0.38)
        );
    }

    #[test]
    fn neither_titles_nor_specks_are_small_print() {
        let small = |heights: [f32; 3]| are_small(heights.into_iter());
        assert!(small([7.0, 11.0, 30.0]) && !small([18.0, 30.0, 11.0]) && !small([1.2, 5.3, 11.0]));
    }

    #[test]
    fn a_line_can_say_more_than_a_jump() {
        let jump = |kind: JumpKind, half_width: f32| Jump {
            staff: 0,
            kind,
            measure: 0,
            x: 150.0,
            y: 10.0,
            half_width,
            half_height: 10.0,
            below: false,
            score: 1.0,
            manual: false,
        };
        let more = |text: &str, kind: JumpKind, half: f32| line(text, 10.0).says_more(&jump(kind, half));
        assert!(more("2nd time to Coda (p. 7)", JumpKind::ToCoda, 35.0));
        // The same words, badly read, and the word beside its sign
        assert!(!more("t0 C0dai", JumpKind::ToCoda, 35.0));
        assert!(!more("CODA", JumpKind::Coda, 10.0));
        // Stray letters within the sign
        assert!(!more("O D B i n", JumpKind::Coda, 40.0));
    }

    #[test]
    fn a_colon_fills_the_gap_between_two_words() {
        // Letters of 10 pixels height, and a gap of 15 between the words
        let blob = |x0: f32, x1: f32, y0: f32, y1: f32| Blob { x0, y0, x1, y1 };
        let letters: Vec<Blob> = [0.0, 10.0, 34.0, 44.0].map(|x| blob(x, x + 9.0, 20.0, 30.0)).to_vec();
        let rows = |small: &[Blob]| rows_of(letters.clone(), small).len();
        assert_eq!(rows(&[]), 2);
        assert_eq!(rows(&[blob(21.0, 24.0, 21.0, 24.0), blob(21.0, 24.0, 27.0, 30.0)]), 1);
        // Specks above the line and in the middle of the gap
        assert_eq!(rows(&[blob(21.0, 24.0, 13.0, 16.0), blob(27.0, 30.0, 27.0, 30.0)]), 2);
    }

    #[test]
    fn a_word_belongs_to_one_line() {
        // `x`: middle of the second line; the last word of the first one is at 130.
        let read = |x: f32, y: f32| {
            let first = TextLine {
                x: 60.0,
                half_width: 60.0,
                words: vec![[30.0, 50.0, 20.0], [90.0, 50.0, 25.0], [130.0, 50.0, 8.0]],
                ..line("bells ring if", 50.0)
            };
            let second = TextLine {
                x,
                half_width: 60.0,
                words: vec![[x - 50.0, 50.0, 8.0], [x + 10.0, 50.0, 30.0]],
                ..line("it snows", y)
            };
            let mut lines = [first, second];
            drop_shared(&mut lines);
            (lines[0].text.clone(), lines[0].words.len(), lines[1].text.clone())
        };
        assert_eq!(read(182.0, 50.0), ("bells ring".into(), 2, "it snows".into()));
        // Elsewhere, and in the next line
        for (x, y) in [(202.0, 50.0), (182.0, 70.0)] {
            assert_eq!(read(x, y), ("bells ring if".into(), 3, "it snows".into()));
        }
    }

    #[test]
    fn parts_of_a_line_are_joined() {
        // Each part from one place to another, with the centers of its words
        let part = |text: &str, x0: f32, x1: f32, words: &[f32]| TextLine {
            text: text.to_string(),
            x: (x0 + x1) / 2.0,
            half_width: (x1 - x0) / 2.0,
            score: 0.8,
            words: words.iter().map(|&x| [x, 0.0, 10.0]).collect(),
            ..TextLine::default()
        };
        let parts = || {
            // The colon stands between them.
            let name = part(": John Miller", 100.0, 200.0, &[95.0, 120.0, 170.0]);
            vec![(0, name), (1, part("Music by :", 0.0, 90.0, &[20.0, 70.0, 95.0]))]
        };
        let texts = |whole: &dyn Fn(usize) -> Option<usize>| -> Vec<String> {
            joined(parts(), whole).into_iter().map(|l| l.text).collect()
        };
        assert_eq!(texts(&|_| Some(3)), ["Music by : John Miller"]);
        assert_eq!(texts(&|i| Some(i)), [": John Miller", "Music by :"]);
        assert_eq!(joined(parts(), &|_| Some(3))[0].half_width, 100.0);
        // What is no text spoils the rest.
        let mut noise = parts();
        noise[1].1.text = "/7-'. l’".to_string();
        noise[1].1.score = 0.1;
        noise[1].1.half_width = 60.0;
        assert_eq!(joined(noise, &|_| Some(3)).len(), 2);
    }

    #[test]
    fn known_words_beside_a_line_are_left_out() {
        // The line is from 100 to 200, and the end of the word in front of it was read as well.
        let read = |known: &[[f32; 4]]| {
            let mut line = line("ly (all wait)", 7.0);
            (line.x, line.half_width) = (150.0, 50.0);
            line.words = vec![[85.0, 7.0, 10.0], [120.0, 7.0, 20.0], [180.0, 7.0, 20.0]];
            line.leave_out(known);
            (line.text, line.words.len())
        };
        assert_eq!(read(&[]), ("ly (all wait)".to_string(), 3));
        assert_eq!(read(&[[20.0, 0.0, 92.0, 14.0]]), ("(all wait)".to_string(), 2));
        // Something above it, and a sign at a word of its own
        assert_eq!(read(&[[20.0, -30.0, 92.0, 0.0], [110.0, 0.0, 130.0, 14.0]]).1, 3);
    }

    #[test]
    fn letters_can_touch_a_symbol_on_a_single_line() {
        // The staff has spaces of 20 pixels. Two letters stand close to its middle line, the second one on a rest.
        let mut staff = crate::drawing::Drawing::staff().views()[0].staff.clone();
        let (x, y) = (staff.x0 as u32 + 100, staff.center_y(staff.x0 + 100.0) as u32);
        let mut level = GrayImage::from_pixel(x + 100, y + 100, Luma([255]));
        let mut fill = |x0: u32, y0: u32, x1: u32, y1: u32| {
            (y0..y1).for_each(|v| (x0..x1).for_each(|u| level.put_pixel(u, v, Luma([0]))));
        };
        fill(x, y - 50, x + 15, y - 30);
        fill(x + 20, y - 50, x + 35, y - 30);
        fill(x + 25, y - 30, x + 32, y + 30);
        fill(x - 90, y - 1, x + 90, y + 1);
        let k = |v: u32| v as f32;
        let rest = [k(x) + 20.0, k(y) - 29.0, k(x) + 36.0, k(y) + 31.0];
        let mut read = |single: bool| {
            staff.single = single;
            let staves = std::slice::from_ref(&staff);
            let (found, _) = blobs(&without_symbols(&level, staves, &[rest]), staves, &[rest], 20.0);
            found.iter().map(|b| (b.x0 - k(x), b.y1 - k(y))).collect::<Vec<_>>()
        };
        assert_eq!(read(true), [(0.0, -30.0), (20.0, -29.0)]);
        assert_eq!(read(false), []);
    }

    #[test]
    fn lines_can_be_bent() {
        // Letters of 10 pixels height that stand lower and lower, some of them with a short tail
        let y = |x: f32| 100.0 + 0.0001 * x * x;
        let blob = |i: usize| {
            let x0 = 12.0 * i as f32;
            Blob {
                x0,
                y0: y(x0 + 5.0) - 10.0,
                x1: x0 + 10.0,
                y1: y(x0 + 5.0) + if i.is_multiple_of(4) { 2.0 } else { 0.0 },
            }
        };
        let line = baseline(&(0..60).map(blob).collect::<Vec<_>>(), 10.0);
        for x in [0.0, 300.0, 600.0, 700.0] {
            let found = line[0] + line[1] * x + line[2] * x * x;
            assert!((found - y(x)).abs() < 1.0, "{found} at {x}");
        }
    }

    #[test]
    fn numbers_have_no_letters_and_few_gaps() {
        assert_eq!(corrected("(19I0–l989) by OtIo Hill"), "(1910–1989) by Otlo Hill");
        assert_eq!(corrected("Copyright O 2004 by A. Hill"), "Copyright © 2004 by A. Hill");
        assert_eq!(corrected("Copyright 0 MCMXC by"), "Copyright © MCMXC by");
        assert_eq!(corrected("Copyright O Garden"), "Copyright O Garden");
        assert!(is_within_number("(1", "993)", 0.4));
        assert!(is_within_number("53", "173", 0.4));
        assert!(is_within_number("Copyright O i", "936", 0.4));
        assert!(!is_within_number("Copyright O i", "236", 0.4));
        assert_eq!(corrected("Copyright O i936 by"), "Copyright © 1936 by");
        assert!(is_within_number("by A. Hill (1910–I", "989)", 0.4));
        assert!(!is_within_number("May I", "2", 0.4));
        assert!(!is_within_number("53", "273", 0.4));
        assert!(!is_within_number("No. 1", "1993", 0.8));
        assert!(!is_within_number("Suite 1", "in", 0.4));
    }

    #[test]
    fn numbers_are_known() {
        // Read as well as the letters of a line in bad print
        let is_text = |text: &str| {
            TextLine {
                score: 0.5,
                ..line(text, 0.0)
            }
            .is_text()
        };
        assert!(is_text("AB 5237–64"));
        assert!(is_text("+ENDS (from p. 74)"));
        assert!(!is_text("zq iiii–ii"));
        assert!(!is_text("zq 1111–11"));
        assert!(!is_text("AB 5237i64"));
        // Short words beside a number are known by chance.
        assert!(!is_text("zqx. to 66") && !is_text("zqx. two 66"));
        assert!(is_text("zqx. four 66"));
        // The number of a page
        assert!(!line("l 26", 0.0).is_text());
        assert!(line("Oh, 2", 0.0).is_text());
    }

    #[test]
    fn short_words_have_to_be_clear() {
        let is_text = |text: &str, score: f32| {
            TextLine {
                score,
                ..line(text, 0.0)
            }
            .is_text()
        };
        assert!(is_text("Bass", 0.7) && is_text("two", 0.9));
        assert!(!is_text("two", 0.7) && !is_text("is", 0.7));
    }

    #[test]
    fn handwriting_is_no_print() {
        let kept = |others: usize| {
            let line = |text: &str, score: f32| TextLine {
                score,
                ..line(text, 0.0)
            };
            let mut lines = vec![line("the hill, then", 0.5), line("Evening Song", 0.7)];
            lines.extend((0..others).map(|_| line("zqx iiv wq tzr", 0.4)));
            keep_texts(&mut lines);
            lines.len()
        };
        assert_eq!((kept(2), kept(12)), (2, 1));
    }

    #[test]
    fn names_are_known_as_a_whole() {
        assert_eq!(known_share("Haus-Gritner", true, SHORT), 0.0);
        assert_eq!(known_share("Haus-Garten", true, SHORT), 1.0);
        assert_eq!(known_share("Haus Gritner", true, SHORT), 4.0 / 11.0);
        // The words that tell how to play are known as well.
        assert_eq!(known_share("espr. cresc.", true, SHORT), 1.0);
    }

    fn chunk(text: &str, x0: f32, x1: f32) -> Chunk {
        Chunk {
            text: text.to_string(),
            x0,
            x1,
            line: Line {
                width: 100,
                height: 1,
                baseline: 0,
                dy: 0,
                ink: vec![1.0; 100],
                faint: Vec::new(),
            },
            gain: 70.0,
            hyphen: false,
            pieces: Vec::new(),
            hits: Vec::new(),
            score: 0.7,
            sure: 0.0,
            part: false,
            shortened: false,
            others: Vec::new(),
            expected: false,
            follows: None,
            mark: None,
            around: (None, None),
            dy: 0.0,
            number: None,
        }
    }

    /// Boxes with their left, upper, right and lower edge
    fn drawn(boxes: &[[u32; 4]]) -> Strip {
        let image = GrayImage::from_fn(200, 100, |x, y| {
            let ink = boxes
                .iter()
                .any(|b| (b[0]..b[2]).contains(&x) && (b[1]..b[3]).contains(&y));
            Luma([if ink { 0 } else { 255 }])
        });
        Strip::of_image(&image, 0, (0.0, 20.0), &[], 3.0)
    }

    #[test]
    fn three_dots_behind_a_word_belong_together() {
        // Letters 20 pixels high on a line at 60, and dots with these left edges
        let text = |word: &str, dots: &[u32]| {
            let dots = dots.iter().map(|&x| [x, 55, x + 5, 60]);
            let boxes: Vec<[u32; 4]> = [[20, 40, 34, 60], [38, 40, 52, 60]].into_iter().chain(dots).collect();
            let mut row = Row {
                strip: 0,
                baseline: 60.0,
                own: None,
                chunks: vec![chunk(word, 20.0, 60.0)],
            };
            add_ellipses(&drawn(&boxes), &mut row, 20.0);
            row.chunks[0].text.clone()
        };
        assert_eq!(text("Garten.", &[56, 66, 76]), "Garten...");
        assert_eq!(text("Garten", &[56, 66, 76]), "Garten...");
        assert_eq!(text("Garten.", &[56]), "Garten.");
        // Specks, and the dots that lead to a page number
        assert_eq!(text("Garten.", &[56, 63, 82]), "Garten.");
        assert_eq!(text("Garten.", &[56, 66, 76, 86]), "Garten.");
        assert_eq!(text("Garten.", &[72, 82, 92]), "Garten.");
        assert_eq!(text("12", &[56, 66, 76]), "12");
    }

    #[test]
    fn round_dots_can_stand_between_words() {
        // Letters 20 pixels high on a line at 60
        let text = |sign: [u32; 4], hyphen: bool| {
            let strip = drawn(&[
                [20, 40, 34, 60],
                [38, 40, 52, 60],
                [90, 40, 104, 60],
                [108, 40, 122, 60],
                sign,
            ]);
            let words = [chunk("Haus", 20.0, 52.0), chunk("Garten", 90.0, 122.0)];
            let mut row = Row {
                strip: 0,
                baseline: 60.0,
                own: None,
                chunks: words.to_vec(),
            };
            row.chunks[0].hyphen = hyphen;
            let blobs = vec![Blob {
                x0: 20.0,
                y0: 40.0,
                x1: 122.0,
                y1: 60.0,
            }];
            let found = Found {
                line: [60.0, 0.0, 0.0],
                x: 20.0,
                blobs,
            };
            super::line(&found, &row, &bullets(&strip, &row, 20.0), 20.0).text
        };
        assert_eq!(text([67, 43, 75, 51], false), "Haus • Garten");
        assert_eq!(text([67, 43, 75, 51], true), "Haus • Garten");
        // Capitals are higher.
        assert_eq!(text([67, 37, 75, 45], false), "Haus • Garten");
        // A hyphen, a period, a letter, and a dot that touches the word nearly
        assert_eq!(text([65, 47, 77, 51], true), "Haus-Garten");
        assert_eq!(text([67, 52, 75, 60], false), "Haus Garten");
        assert_eq!(text([64, 40, 78, 60], false), "Haus Garten");
        assert_eq!(text([55, 43, 63, 51], false), "Haus Garten");
        assert_eq!(text([59, 43, 67, 51], true), "Haus-Garten");
        // Not in front of the first word
        assert_eq!(text([4, 43, 12, 51], false), "Haus Garten");
        // Closer to both words, and to one of them
        let is_bullet = |gap: u32, next: u32, bottom: u32| {
            let dot = [40 + gap, 43, 50 + gap, bottom];
            let row = Row {
                strip: 0,
                baseline: 60.0,
                own: None,
                chunks: vec![chunk("Haus", 20.0, 40.0), chunk("Garten", 90.0, 122.0)],
            };
            let strip = drawn(&[[20, 40, 40, 60], dot, [50 + gap + next, 40, 122, 60]]);
            !bullets(&strip, &row, 20.0).is_empty()
        };
        assert!(is_bullet(7, 7, 53) && is_bullet(8, 20, 53));
        assert!(!is_bullet(7, 12, 53) && !is_bullet(5, 5, 53));
        // What is left of a pale hyphen
        assert!(!is_bullet(7, 7, 50) && is_bullet(8, 20, 50));
    }

    #[test]
    fn parts_of_a_torn_word_belong_together() {
        // The small letters are 14 pixels high. `gap`: between the first two words
        let joined = |text: &str, gap: f32| {
            let mut line = line(text, 7.0);
            line.words = (0..text.split(' ').count())
                .map(|k| [50.0 * k as f32 + if k == 0 { 0.0 } else { gap }, 0.0, 25.0])
                .collect();
            line.join_torn();
            assert!(line.places().is_some());
            line.text
        };
        assert_eq!(joined("(Win ter, snow", 7.0), "(Winter, snow");
        // A wide gap, two words, and two parts that are no word together
        for (text, gap) in [("Win ter", 12.0), ("in to", 7.0), ("Win tex", 7.0), ("Win. ter", 7.0)] {
            assert_eq!(joined(text, gap), text);
        }
    }

    #[test]
    fn blurred_words_have_to_fit_as_well_as_the_line() {
        // All blurred ones explain more ink.
        let read = |sharp: &str, blurred: &str, score: f32| {
            let line = |word: &str, share: f32, usual: f32| -> Vec<Chunk> {
                let all = [(word, share), ("garden", usual), ("garden", usual), ("garden", usual)];
                let chunk = |(k, &(text, share)): (usize, &(&str, f32))| Chunk {
                    gain: 100.0 * share,
                    ..chunk(text, 100.0 * k as f32, 100.0 * k as f32 + 90.0)
                };
                all.iter().enumerate().map(chunk).collect()
            };
            let (a, b) = (line(sharp, 0.5, 0.5), line(blurred, score, 0.7));
            sharp_or_blurred([&a, &b], [&a, &b], 20.0, |_, _| None)[0].text.clone()
        };
        // A known word, and names that nobody knows
        assert_eq!(read("Gardon", "Garden", 0.69), "Garden");
        assert_eq!(read("Garden", "Gardon", 0.75), "Garden");
        assert_eq!(read("Gardon", "Garden", 0.6), "Gardon");
        assert_eq!(read("Haozel", "Haczel", 0.7), "Haczel");
        assert_eq!(read("Haozel", "Haczel", 0.65), "Haozel");
        assert_eq!(read("Haozel", "haczel", 0.7), "Haozel");
        // A torn one, though its parts are known
        assert_eq!(read("HE/SUN", "HOLBUN", 0.7), "HOLBUN");
        assert_eq!(read("Haczel", "HE/SUN", 0.8), "Haczel");
    }

    #[test]
    fn blurred_words_have_to_explain_more_with_the_same_letters() {
        let read = |sharp: &str, blurred: &str, ink: f32| {
            let words = |word: &str| vec![chunk(word, 0.0, 90.0), chunk("garden", 100.0, 190.0)];
            let (a, b) = (words(sharp), words(blurred));
            sharp_or_blurred([&a, &b], [&a, &b], 20.0, |_, _| Some(ink))[0]
                .text
                .clone()
        };
        assert_eq!(read("Haozel", "Haczel", 1.0), "Haczel");
        assert_eq!(read("Haozel", "Haczel", 0.1), "Haozel");
        // However well the words are known
        assert_eq!(read("Gardon", "Garden", 0.1), "Gardon");
        assert_eq!(read("Garden", "Gardon", 1.0), "Gardon");
        // Both strokes of an H look like two letters.
        assert_eq!(read("llaczel", "Haczel", 0.1), "Haczel");
        assert_eq!(read("llaczel", "Haczel", -1.0), "llaczel");
        assert_eq!(read("Laczel", "Haczel", 0.1), "Laczel");
        // An m looks like r and n.
        assert_eq!(read("warrn", "warm", -1.0), "warm");
        assert_eq!(read("worn", "wom", -1.0), "worn");
    }

    #[test]
    fn names_of_other_languages_have_their_accents() {
        let read = |name: &str| {
            let strips = [crate::lyrics::tests::typeset(&[
                ("Winter light on the hill by", 20, 60, 6),
                (name, 620, 60, 6),
            ])];
            let (mut rows, typeset) = read_lines(&strips, &[0], (60.0, 18.0, None), &mut None).unwrap();
            fit_row(&strips[0], &mut rows[0], &typeset);
            rows[0].chunks.last().unwrap().text.clone()
        };
        for name in [
            "Saëns",
            "Janáček",
            "Krček",
            "Kočka",
            "Smetana",
            "Hiller",
            "Köhler",
            "Lišková",
        ] {
            assert_eq!(read(name), name);
        }
    }

    /// A line of texts `(text, left end, font)`, read with the letters of the first font
    fn with_reader<T>(texts: &[(&str, usize, usize)], then: impl Fn(Reader) -> T) -> T {
        const X: f32 = 18.0;
        let baseline = (ABOVE * super::X) as usize;
        let all: Vec<_> = texts.iter().map(|t| (t.0, t.1, baseline, t.2)).collect();
        let strips = [crate::lyrics::tests::typeset(&all)];
        let found = [Found {
            blobs: vec![Blob {
                x0: 20.0,
                y0: 20.0,
                x1: 900.0,
                y1: 50.0,
            }],
            x: X,
            line: [baseline as f32, 0.0, 0.0],
        }];
        let mut reader = Reader {
            best: vec![None],
            others: vec![Vec::new()],
            typesets: vec![Vec::new()],
            found: &found,
            strips: &strips,
        };
        reader.read(&[0], X / super::X, None, &mut Some((4, 1.0, 0.4, 1.25, X)));
        then(reader)
    }

    #[test]
    fn words_in_another_type_are_read_on_their_own() {
        // What was read instead of the last two words, and how much of their ink it explains
        let read_as = |misread: [&str; 2], share: f32, line: Option<(&str, f32)>| -> String {
            let all = [("Winter light on the hill", 20, 4), ("Garden river", 560, 9)];
            with_reader(&all, |mut reader| {
                let best = reader.best[0].as_mut().unwrap();
                if let Some((text, score)) = line {
                    (best.line.text, best.line.score) = (text.to_string(), score);
                }
                for (c, text) in best.row.chunks[5..].iter_mut().zip(misread) {
                    (c.text, c.gain) = (text.to_string(), share * c.line.energy());
                }
                reader.read_other_type(0);
                let words = &reader.best[0].as_ref().unwrap().row.chunks[4..];
                words.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join(" ")
            })
        };
        let read = |misread, share| read_as(misread, share, None);
        assert_eq!(read(["Oardon", "nvor"], 0.4), "hill Garden river");
        assert_eq!(read(["Oardon", "nvor"], 0.6), "hill Oardon nvor");
        // Too few letters
        assert_eq!(read(["O", "n"], 0.4), "hill O n");
        // A poor line with some known words, and one that can be a part of a picture
        let poor = |line: &str, score: f32| read_as(["Oardon", "nvor"], 0.4, Some((line, score)));
        assert_eq!(poor("Winter light on lhe hlll Oardon nvor", 0.41), "hill Garden river");
        assert_eq!(poor("Winter light on lhe hlll Oardon nvor", 0.38), "hill Oardon nvor");
        assert_eq!(poor("Wimter lughl om lhe hlll Oardon nvor", 0.41), "hill Oardon nvor");
    }

    #[test]
    fn lines_that_are_on_several_pages_are_compared() {
        let texts = |texts: &[&str]| {
            let pages: Vec<Vec<TextLine>> = texts.iter().map(|t| vec![line(t, 7.0)]).collect();
            let pages: Vec<&[TextLine]> = pages.iter().map(Vec::as_slice).collect();
            repeated(&pages).concat()
        };
        let foot = "A. Hill, songs for the winter • GARDEN, Harbor";
        let read = texts(&[foot, "A-Hill, songs for the winter • GARDEN. Harbor", foot]);
        assert_eq!(read, [foot; 3]);
        // Another number, another text, a short one, and none that is more frequent
        for other in [
            "A. Hill, songs for the winter • GARDEN, Harbor 2",
            "B. River, songs for summer • GARDEN, Harbor",
        ] {
            assert_eq!(texts(&[foot, other, foot])[1], other);
        }
        let short = ["Words by A. Hill", "Words by A. Hull", "Words by A. Hill"];
        assert_eq!(texts(&short), short);
        let other = "A-Hill, songs for the winter • GARDEN, Harbor";
        assert_eq!(texts(&[foot, other])[1], other);
    }

    #[test]
    fn titles_can_have_a_rare_font() {
        let read = |font: usize| {
            with_reader(&[("#1 wanderlied", 20, font)], |mut reader| {
                let text = |r: &Reader| r.best[0].as_ref().unwrap().line.text.clone();
                let before = text(&reader);
                reader.read_title(0);
                [before, text(&reader)]
            })
        };
        let title = crate::letters::prose_fonts().len();
        let [before, after] = read(title);
        assert!(before != after && after == "#1 wanderlied", "{before} {after}");
        let [before, after] = read(6);
        assert_eq!(before, after);
    }

    #[test]
    fn smaller_letters_are_not_fewer() {
        let words = |text: &str| -> Vec<Chunk> { text.split(' ').map(|w| chunk(w, 0.0, 10.0)).collect() };
        let loses = |before: &str, after: &str| loses_letters(&words(before), &words(after));
        assert!(loses("Slow Walizer ( )", "Slow Wa er"));
        assert!(!loses("in O by J.S. Buck", "in D by J.S, Back"));
        assert!(!loses("o Night Music", "te Night Music"));
    }

    #[test]
    fn titles_can_be_smaller_than_they_seem() {
        let read = |x: f32| {
            with_reader(&[("(Garden river and hill)", 20, 4)], |mut reader| {
                reader.best[0] = None;
                reader.read(&[0], x / super::X, None, &mut Some((4, 1.0, 0.4, 1.25, x)));
                let text = |r: &Reader| r.best[0].as_ref().unwrap().line.text.clone();
                let before = text(&reader);
                reader.read_title(0);
                [before, text(&reader)]
            })
        };
        let [before, after] = read(22.0);
        assert!(
            before != after && after == "(Garden river and hill)",
            "{before} {after}"
        );
        assert_eq!(read(18.0), ["(Garden river and hill)"; 2]);
    }

    #[test]
    fn words_that_explain_more_with_the_same_letters_are_kept() {
        let row = |words: &[&str]| Row {
            strip: 0,
            baseline: 0.0,
            own: None,
            chunks: {
                let at = |k: usize| 200.0 * k as f32 / words.len() as f32;
                let words = words.iter().enumerate();
                words
                    .map(|(k, w)| Chunk {
                        gain: 0.0,
                        ..chunk(w, at(k), at(k + 1) - 10.0)
                    })
                    .collect()
            },
        };
        let read = |own: &[&str], others: &[&[&str]], shares: &[[f32; 2]]| {
            let others: Vec<Row> = others.iter().map(|o| row(o)).collect();
            let words = fitting_words(&row(own), &others, 20.0, |_, pairs| vec![shares.to_vec(); pairs.len()]);
            words.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join(" ")
        };
        let one = |own: &str, other: &str, shares: &[[f32; 2]]| read(&[own], &[&[own], &[other]], shares);
        let clear = [[0.6, 0.63], [0.6, 0.62]];
        assert_eq!(one("Haozel", "Haczel", &clear), "Haczel");
        assert_eq!(one("Haozel", "Haczel", &[[0.6, 0.61]]), "Haozel");
        // Different letters disagree, and one of them does not fit.
        assert_eq!(one("Haozel", "Haczel", &[[0.6, 0.7], [0.65, 0.6]]), "Haozel");
        assert_eq!(one("Haozel", "Haczel", &[[0.6, 0.63], [0.5, 0.4]]), "Haczel");
        // Hardly readable
        assert_eq!(one("Haozel", "Haczel", &[[0.5, 0.55]]), "Haozel");
        assert_eq!(one("Haozel", "Haczel", &[[0.4, 0.55]]), "Haczel");
        assert_eq!(one("Haozel", "Haczel", &[[0.2, 0.4]]), "Haozel");
        // Another sign, and a period that is none
        assert_eq!(one("Haozel", "Ha:zel", &clear), "Haozel");
        assert_eq!(one("C.123", "C123", &[[0.6, 0.59]]), "C123");
        assert_eq!(one("No.123", "No123", &[[0.6, 0.59]]), "No.123");
        // It explained much more when it was read.
        let strong = |gain: f32| {
            let mut own = row(&["Haozel"]);
            own.chunks[0].gain = gain * own.chunks[0].line.energy();
            fitting_words(&own, &[row(&["Haczel"])], 20.0, |_, _| vec![clear.to_vec()])[0]
                .text
                .clone()
        };
        assert_eq!((strong(0.65).as_str(), strong(0.75).as_str()), ("Haczel", "Haozel"));
        // Most readings agree.
        let most: [&[&str]; 3] = [&["Haozel"], &["Haczel"], &["Haczel"]];
        assert_eq!(read(&["Haozel"], &most, &[[0.6, 0.6]]), "Haczel");
        assert_eq!(read(&["Haozel"], &most, &[[0.6, 0.59]]), "Haozel");
        assert_eq!(read(&["Haozel"], &most[..2], &[[0.6, 0.6]]), "Haozel");
        // Two words that are one with a hyphen
        assert_eq!(read(&["Nem", "Hill"], &[&["New-Hill"]], &clear), "New-Hill");
        assert_eq!(read(&["Nem", "Hill"], &[&["NewsHill"]], &clear), "Nem Hill");
    }

    #[test]
    fn the_better_words_of_two_readings_are_kept() {
        let chunk = |(k, (text, share, hyphen)): (usize, &(&str, f32, bool))| Chunk {
            gain: 100.0 * share,
            score: *share,
            hyphen: *hyphen,
            ..chunk(text, 100.0 * k as f32, 100.0 * k as f32 + 90.0)
        };
        let words = |all: &[(&str, f32, bool)]| all.iter().enumerate().map(chunk).collect::<Vec<_>>();
        let first = words(&[
            ("Haus", 0.7, true),
            ("Gritner", 0.6, false),
            ("Gardon", 0.6, false),
            ("sang", 0.7, false),
        ]);
        let second = words(&[
            ("Hans", 0.7, true),
            ("Grinner", 0.65, false),
            ("Garden", 0.6, false),
            ("sung", 0.71, false),
        ]);
        let better_words = |a: &[Chunk], b: &[Chunk], x: f32| better_words(a, b, [a, b], x, true);
        let text = |all: &[Chunk]| all.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join(" ");
        assert_eq!(
            better_words(&first, &second, 20.0).map(|c| text(&c)).as_deref(),
            Some("Hans Grinner Garden sang")
        );
        assert!(better_words(&second, &first, 20.0).is_none());
        // Letters of another font have to explain more ink.
        let from_other_font = |own: &str, other: &str, score: f32| {
            let (own, other) = (words(&[(own, 0.6, false)]), words(&[(other, score, false)]));
            super::better_words(&own, &other, [&own, &other], 20.0, false).is_some()
        };
        assert!(!from_other_font("Haut", "Haus", 0.64) && from_other_font("Haut", "Haus", 0.66));
        assert!(!from_other_font("in", "im", 0.66) && from_other_font("in", "im", 0.72));
        assert!(!from_other_font("19Z2", "l9Z2", 0.8) && !from_other_font("1", "t", 0.8));
        // A bracket is not lost.
        let (own, other) = (words(&[("(ein", 0.6, false)]), words(&[("ein", 0.7, false)]));
        assert!(better_words(&own, &other, 20.0).is_none());
        // But one that closes nothing can be a letter, although the rest is a word.
        let is_letter = |line: &str, score: f32| {
            let line = (line, 0.6, false);
            let (own, other) = (
                words(&[line, ("bes)", 0.6, true)]),
                words(&[line, ("best", score, false)]),
            );
            better_words(&own, &other, 20.0).is_some()
        };
        assert!(is_letter("the", 0.7) && !is_letter("the", 0.6) && !is_letter("(the", 0.7));
        // Less plausible: small letters among capitals, another period, an unknown word, and figures
        let replaced = |own: &str, other: &str, line: &str| {
            let line = (line, 0.6, false);
            let (own, other) = (words(&[(own, 0.6, false), line]), words(&[(other, 0.8, false), line]));
            better_words(&own, &other, 20.0).is_some()
        };
        assert!(replaced("GAROEN", "GARDEN", "HILL"));
        assert!(!replaced("GAROEN", "uardeN", "HILL"));
        assert!(replaced("GAROEN", "uardeN", "hill"));
        assert!(!replaced("GARDEN", "GARDEN.", "HILL"));
        assert!(!replaced("garden", "gardeu", "hill"));
        assert!(!replaced("SOO", "500", "HILL"));
        // A known word that explains hardly any ink
        let by_chance = |share: f32| {
            let (own, other) = (words(&[("tibi", share, false)]), words(&[("Haczel", 0.6, false)]));
            better_words(&own, &other, 20.0).is_some()
        };
        assert!(by_chance(0.1) && !by_chance(0.4));
        // An exclamation mark
        assert!(!replaced("i", "1", "HILL") && replaced("i", "1", "hill"));
        assert!(replaced("S", "5", "HILL"));
        assert!(replaced("19I", "191", "HILL"));
        let (own, other) = (words(&[("Bn", 0.6, false)]), words(&[("An", 0.62, false)]));
        assert!(better_words(&own, &other, 20.0).is_none());
        // Other ink
        let moved: Vec<Chunk> = second.into_iter().map(|c| Chunk { x1: c.x1 + 9.0, ..c }).collect();
        assert!(better_words(&first, &moved, 20.0).is_none());
    }

    #[test]
    fn capitals_do_not_stand_beside_small_letters() {
        assert_eq!(corrected("0 GOI.DEN CHAIN. f"), "O GOLDEN CHAIN!");
        assert_eq!(corrected("GOLDEN CHAINl"), "GOLDEN CHAIN!");
        assert_eq!(corrected("GoLDEN CDs"), "GOLDEN CDs");
        assert_eq!(corrected("ELlZABETH I"), "ELIZABETH I");
        assert_eq!(corrected("VVonder (VVV)"), "Wonder (VVV)");
        assert_eq!(corrected("Go there l"), "Go there l");
        assert_eq!(corrected("GOLDEN CHAIN I-"), "GOLDEN CHAIN!");
        assert_eq!(corrected("Anna Hill t 1835–1921)"), "Anna Hill (1835–1921)");
        assert_eq!(corrected("Anna Hill+1835 1921)"), "Anna Hill (1835 1921)");
        assert_eq!(corrected("(Anna Hill t 1835)"), "(Anna Hill t 1835)");
        assert_eq!(corrected("Annat 1835–1921)"), "Annat 1835–1921)");
        assert_eq!(corrected("Anna I-lill, (l-Iill) I-II"), "Anna Hill, (Hill) I-II");
        assert_eq!(corrected("BIue FIsh by AIma McInn"), "Blue Fish by Alma McInn");
        assert_eq!(
            corrected("(AAusik: Aaron, J.I.K. AAARIA"),
            "(Musik: Aaron, J.I.K. MARIA"
        );
        assert_eq!(corrected("Yelllow Hill"), "Yellow Hill");
        assert_eq!(corrected("J. B Hill"), "J. B. Hill");
        assert_eq!(corrected("’Evening Song)"), "(Evening Song)");
        assert_eq!(corrected("’Tis evening’ (Song)"), "’Tis evening’ (Song)");
        assert_eq!(corrected("B. A hill"), "B. A hill");
        assert_eq!(corrected("Bi-C1234 Hi-Fi Ali-1234"), "BI-C1234 Hi-Fi Ali-1234");
        assert_eq!(corrected("ßay-ßells im Fluß ß"), "Bay-Bells im Fluß ß");
    }

    #[test]
    fn names_stand_below_or_beside_what_they_did() {
        // The staff begins at the left edge and has its middle at about 800.
        let staff = crate::drawing::Drawing::staff().views()[0].staff.clone();
        let mut lines = vec![
            line("Words and melody by", 10.0),
            line("ANN HILL (1822–93)", 40.0),
            line("Otto Garden", 70.0),
            line("Arr.", 71.0),
        ];
        lines[2].x += 60.0;
        classify(&mut lines, std::slice::from_ref(&staff));
        assert_eq!(creators(&lines, TextKind::Title), "");
        assert_eq!(creators(&lines, TextKind::Composer), "ANN HILL (1822–93)");
        assert_eq!(creators(&lines, TextKind::Lyricist), "ANN HILL (1822–93)");
        assert_eq!(creators(&lines, TextKind::Arranger), "Otto Garden");

        // What is left of a verse above
        let title = |x: f32| {
            let mut lines = vec![line("and all", 10.0)];
            lines[0].x += x;
            classify(&mut lines, std::slice::from_ref(&staff));
            creators(&lines, TextKind::Title)
        };
        let right = staff.x1 - 200.0;
        assert_eq!((title(0.0), title(right)), ("and all".to_string(), String::new()));
    }

    #[test]
    fn more_names_can_follow_in_the_next_line() {
        let staff = crate::drawing::Drawing::staff().views()[0].staff.clone();
        // More names, and the word in front of them in the next line
        let mut lines = vec![
            line("Music: Ann Hill,", 10.0),
            line("Otto Garden", 40.0),
            line("Adapted and arranged", 70.0),
            line("by Eve Stone", 100.0),
            line("Slowly", 130.0),
        ];
        classify(&mut lines, std::slice::from_ref(&staff));
        assert_eq!(creators(&lines, TextKind::Composer), "Ann Hill, Otto Garden");
        assert_eq!(creators(&lines, TextKind::Arranger), "Eve Stone");
        // The next one did something else.
        let mut lines = vec![
            line("Music: Ann Hill,", 10.0),
            line("Arr.", 40.0),
            line("Otto Garden", 41.0),
        ];
        lines[2].x += 60.0;
        classify(&mut lines, std::slice::from_ref(&staff));
        assert_eq!(creators(&lines, TextKind::Composer), "Ann Hill");
    }

    #[test]
    fn no_title_stands_in_brackets() {
        let staff = crate::drawing::Drawing::staff().views()[0].staff.clone();
        // The end of words in brackets, whose sign has the size of the letters
        let mut lines = vec![line("clap hands)", 10.0), line("O Garden Music Publishing", 2000.0)];
        classify(&mut lines, std::slice::from_ref(&staff));
        assert_eq!(creators(&lines, TextKind::Title), "");
        assert_eq!(lines[1].text, "© Garden Music Publishing");
    }

    #[test]
    fn a_line_with_an_o_is_no_verse_of_its_own() {
        let read = |sign: &str| {
            let lines = [
                "2. The river",
                "is still",
                "3. The hill",
                &format!("{sign} Night is here"),
            ];
            let place = |i: usize| 500.0 + 40.0 * i as f32;
            let mut lines: Vec<TextLine> = lines.iter().enumerate().map(|(i, t)| line(t, place(i))).collect();
            verses(&mut lines, 400.0);
            let last = lines.pop().unwrap();
            (last.text, last.verse)
        };
        assert_eq!(read("O."), ("O Night is here".to_string(), Some(3)));
        assert_eq!(read("0"), ("O Night is here".to_string(), Some(3)));
        assert_eq!(read("A."), ("4. Night is here".to_string(), Some(4)));
    }

    #[test]
    fn a_verse_continues_below_a_line_that_was_not_found() {
        let kinds = |last: f32| {
            let first = line("2. The river and the hill", 500.0);
            let mut lines = vec![
                first,
                line("are sleeping in the light", 540.0),
                line("and all is still.", last),
            ];
            verses(&mut lines, 400.0);
            lines.iter().map(|l| l.verse).collect::<Vec<_>>()
        };
        assert_eq!(kinds(580.0), [Some(2); 3]);
        assert_eq!(kinds(620.0), [Some(2); 3]);
        assert_eq!(kinds(680.0), [Some(2), Some(2), None]);
    }

    #[test]
    fn figures_beside_a_line_are_as_large_as_its_capitals() {
        // Letters of these heights from `from` on
        let found = |heights: &[f32], count: usize, from: f32, y: f32, x: f32| {
            let blob = |i: usize| Blob {
                x0: from + 20.0 * i as f32,
                x1: from + 20.0 * i as f32 + 14.0,
                y0: y - heights[i % heights.len()],
                y1: y,
            };
            Found {
                blobs: (0..count).map(blob).collect(),
                x,
                line: [y, 0.0, 0.0],
            }
        };
        let text = || found(&[24.0, 17.0, 17.0], 30, 20.0, 100.0, 15.5);
        let sizes = |other: Found| {
            let mut all = [text(), other];
            share_heights(&mut all);
            all.map(|f| f.x)
        };
        assert_eq!(sizes(found(&[24.0], 6, 700.0, 101.0, 13.0)), [15.5, 15.5]);
        // Small letters, another line, larger figures, and a line that is long itself
        assert_eq!(sizes(found(&[17.0], 6, 700.0, 101.0, 13.0)), [15.5, 13.0]);
        assert_eq!(sizes(found(&[24.0], 6, 700.0, 130.0, 13.0)), [15.5, 13.0]);
        assert_eq!(sizes(found(&[34.0], 6, 700.0, 101.0, 19.0)), [15.5, 19.0]);
        assert_eq!(sizes(found(&[24.0], 30, 700.0, 101.0, 13.0)), [15.5, 13.0]);
    }

    #[test]
    fn few_tall_letters_do_not_hide_the_size_of_the_small_ones() {
        let found = |tall: usize, x: f32| {
            let height = |i: usize| if i < tall { 24.0 } else { 17.0 };
            let blob = |i: usize| Blob {
                x0: 20.0 * i as f32,
                x1: 20.0 * i as f32 + 14.0,
                y0: 100.0 - height(i),
                y1: 100.0,
            };
            Found {
                blobs: (0..24).map(blob).collect(),
                x,
                line: [100.0, 0.0, 0.0],
            }
        };
        // Judging by the ink, the capitals of the last two seem to have two thirds of their height in the small letters.
        let mut lines = vec![found(10, 16.0), found(9, 16.0), found(6, 11.6), found(0, 11.6)];
        correct_heights(&mut lines);
        assert_eq!(
            lines.iter().map(|f| f.x.round()).collect::<Vec<_>>(),
            [16.0, 16.0, 16.0, 12.0]
        );
    }
}

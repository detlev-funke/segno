//! Strokes that show another letter than the one that was read, although most of the ink is the same: the dot of an "i", the
//! tail of a "p", the gap of a "C". How much ink a letter explains hardly tells them apart, above all in small print.

use crate::letters::{Font, HALO, Hit, Line};
use std::ops::Range;

/// How many letters and pairs of letters have strokes that they cannot have, or lack some. Lyrics are too small and too close to
/// their neighbors for that, and syllables are known better than names.
pub(crate) fn odd_strokes(line: &Line, font: &Font, hits: &[Hit]) -> usize {
    if !font.prose {
        return 0;
    }
    let letters = hits.iter().filter(|h| is_odd(line, font, h, h.x > hits[0].x));
    // An "l" between capitals was read for an "I".
    let mut chars = hits.iter().map(|h| font.letters[h.letter].char);
    let capitals = chars.all(|c| c == 'l' || !c.is_lowercase());
    letters.count()
        + hits
            .windows(2)
            .filter(|p| are_odd(line, font, [&p[0], &p[1]], capitals))
            .count()
}

/// `inside`: is it not the first letter of a word?
fn is_odd(line: &Line, font: &Font, hit: &Hit, inside: bool) -> bool {
    let view = View::new(line, font, hit);
    match font.letters[hit.letter].char {
        'i' | 'n' | 'o' if view.has_tail() => true,
        'i' if inside => has_clear_dots(font) && !view.has_dot(0.8),
        'l' if inside => has_clear_dots(font) && view.has_dot(0.5),
        'm' => arches(line, view.columns()).is_some_and(is_broken),
        'o' => view.is_open(2..6) && view.has_bar(),
        'e' => !view.has_foot(),
        'O' | '0' => view.is_open(7..14) || view.has_corners(),
        '6' => view.is_open(4..8),
        '8' => view.has_corners(),
        'C' => !view.is_open(6..11),
        'G' => view.is_open(5..7),
        '1' | 'I' => view.has_right_foot(),
        '/' => view.has_bar_on_top(),
        'ä' | 'ö' if !view.has_ink_above(14..18) => true,
        'ü' => !view.has_ink_above(14..18) || view.has_high_stem(),
        'Ä' | 'Ö' | 'Ü' => !view.has_ink_above(19..23),
        'h' if inside && view.has_dot_on_the_right() => true,
        'b' | 'h' | 'k' => view.has_broken_stem(0.0..0.4),
        'd' => view.has_broken_stem(0.6..0.95),
        'U' => view.has_open_foot(),
        _ => false,
    }
}

/// The same for two letters. `capitals`: are there no small ones in the word?
fn are_odd(line: &Line, font: &Font, [first, second]: [&Hit; 2], capitals: bool) -> bool {
    /// Nearly as dark as the other arch
    const CLOSED: f32 = 0.85;
    let (a, b) = (View::new(line, font, first), View::new(line, font, second));
    match (font.letters[first.letter].char, font.letters[second.letter].char) {
        // A dot behind a stroke does not touch it, but the foot of an "L" does. An "l" has a foot of its own in many fonts.
        ('I' | '1', '.' | ',') => a.has_foot_up_to(&b),
        ('l', '.' | ',') if capitals => a.has_foot_up_to(&b),
        // An "F" is joined with the "I" behind it at the top only, but the bowl of an "R" is closed.
        ('F' | 'P', 'I') => a.is_joined_with(&b),
        // An arch from the "r" to the "n" makes them an "m".
        ('r', 'n') => {
            arches(line, (a.columns().0, b.columns().1)).is_some_and(|[first, second]| first > CLOSED * second)
        }
        _ => false,
    }
}

/// Have the letters of a font clear dots? In heavy print, dots touch their letters.
fn has_clear_dots(font: &Font) -> bool {
    const OPEN: f32 = 0.5;
    let mut all = font.letters.iter().filter(|l| l.char == 'i');
    all.any(|l| {
        let row = |up: i32| {
            let y = usize::try_from(l.top - up).ok().filter(|y| *y < l.ink.len() / l.width);
            y.map_or(0.0, |y| {
                l.ink[y * l.width..][..l.width].iter().copied().fold(0.0, f32::max)
            })
        };
        (11..16).map(row).fold(f32::MAX, f32::min) < OPEN * row(6)
    })
}

/// Is the first arch of an "m" much paler than the second one? See [`arches`].
pub(crate) fn is_broken([first, second]: [f32; 2]) -> bool {
    first < 0.6 * second
}

/// The palest column of each of the two arches of an "m" in these columns. Between an "r" and an "n", the first one is broken.
/// Nothing if the second one is too fine to be seen as well.
pub(crate) fn arches(line: &Line, (from, to): (usize, usize)) -> Option<[f32; 2]> {
    const STEM: f32 = 0.25;
    /// How different the distances of the stems can be. The stroke before a letter in italics is no stem.
    const EVEN: Range<f32> = 0.7..1.4;
    const FINE: f32 = 0.2;
    let column = |x: usize| (2..7).map(|up| ink(line, x, up)).sum::<f32>() / 5.0;
    let is_stem = |x: &usize| {
        let before = if *x > from { column(x - 1) } else { 0.0 };
        let after = if x + 1 < to { column(x + 1) } else { 0.0 };
        column(*x) > STEM && column(*x) >= before && column(*x) > after
    };
    let stems: Vec<usize> = (from..to).filter(is_stem).collect();
    let [a, b, c] = stems[..] else {
        return None;
    };
    let arch = |from: usize, to: usize| {
        (from..=to)
            .map(|x| darkest(line, x..x + 1, 6..14))
            .fold(f32::MAX, f32::min)
    };
    let even = (b - a) as f32 / (c - b) as f32;
    let both = [arch(a, b), arch(b, c)];
    (EVEN.contains(&even) && both[1] > FINE * column(b)).then_some(both)
}

/// `up`: height above the baseline
fn ink(line: &Line, x: usize, up: i32) -> f32 {
    let y = usize::try_from(line.baseline + line.dy - up).ok();
    let y = y.filter(|y| *y < line.height && x < line.width);
    y.map_or(0.0, |y| line.ink[y * line.width + x].max(0.0))
}

/// The darkest ink in some columns and rows above the baseline
fn darkest(line: &Line, columns: Range<usize>, rows: Range<i32>) -> f32 {
    let row = |up: i32| columns.clone().map(move |x| ink(line, x, up));
    rows.flat_map(row).fold(0.0, f32::max)
}

/// The ink where a letter was read
struct View<'a> {
    line: &'a Line,
    font: &'a Font,
    hit: &'a Hit,
}

impl<'a> View<'a> {
    fn new(line: &'a Line, font: &'a Font, hit: &'a Hit) -> Self {
        View { line, font, hit }
    }

    /// Without the soft edge on the left
    fn columns(&self) -> (usize, usize) {
        let to = self.hit.x + self.font.letters[self.hit.letter].width;
        (self.hit.x + HALO, to.min(self.line.width))
    }

    /// The darkest ink in a part of the letter: `columns` as shares of its width, and rows above the baseline
    fn darkest(&self, columns: Range<f32>, rows: Range<i32>) -> f32 {
        let width = (self.font.letters[self.hit.letter].width - 2 * HALO) as f32;
        let at = |share: f32| (self.hit.x + HALO + (share * width).round() as usize).min(self.line.width);
        darkest(self.line, at(columns.start)..at(columns.end), rows)
    }

    /// The same in the palest of these rows
    fn palest_row(&self, columns: Range<f32>, rows: Range<i32>) -> f32 {
        let row = |up: i32| self.darkest(columns.clone(), up..up + 1);
        rows.map(row).fold(f32::MAX, f32::min)
    }

    /// Darkest ink row by row, compared with that of the stem. `part`: columns in which this stem is; `beside`: more columns
    /// to the right that count
    fn stem(&self, part: usize, beside: usize, rows: Range<i32>) -> Vec<f32> {
        const NEAR: usize = 2;
        let (line, x) = (self.line, self.hit.x);
        let letter = &self.font.letters[self.hit.letter];
        // Where the letter has its stem, so that it is not that of the next one
        let own = |x: &usize| {
            let rows = (3..8).filter_map(|up| usize::try_from(letter.top - up).ok());
            let rows = rows.filter(|y| *y < letter.height);
            rows.map(|y| letter.ink[y * letter.width + x]).sum::<f32>()
        };
        let end = letter.width.saturating_sub(HALO);
        let Some(own) = (HALO..end.min(HALO + part)).max_by(|a, b| own(a).total_cmp(&own(b))) else {
            return Vec::new();
        };
        let column = |x: usize| (3..8).map(|up| ink(line, x, up)).sum::<f32>() / 5.0;
        let near = (x + HALO).max((x + own).saturating_sub(NEAR))..(x + end).min(line.width).min(x + own + NEAR + 1);
        let Some(stem) = near.max_by(|a, b| column(*a).total_cmp(&column(*b))) else {
            return Vec::new();
        };
        let mean = column(stem).max(0.01);
        let columns = stem.max(1) - 1..stem + 2 + beside;
        rows.map(|up| darkest(line, columns.clone(), up..up + 1) / mean)
            .collect()
    }

    /// Is there a dot above the stem of an "i", and white between them? `closed`: ink of the palest row, compared with the
    /// stem, that is no gap any more
    fn has_dot(&self, closed: f32) -> bool {
        const DOT: f32 = 0.25;
        /// In italics, the dot is further right.
        const SLANT: usize = 3;
        let width = self.font.letters[self.hit.letter].width;
        self.stem(width, 0, 11..16).iter().any(|v| *v < closed)
            && self.stem(width, SLANT, 14..18).iter().any(|v| *v > DOT)
    }

    /// Does the first stem go on below the line, as in "p"?
    fn has_tail(&self) -> bool {
        /// Columns that belong to the first stem
        const STEM: usize = 5;
        const FILLED: f32 = 0.4;
        let tail = self.stem(STEM, 0, -3..-1);
        !tail.is_empty() && tail.iter().all(|v| *v > FILLED)
    }

    /// Is there ink at the bottom of a round letter, in contrast to an "r"?
    fn has_foot(&self) -> bool {
        const FILLED: f32 = 0.35;
        self.darkest(0.4..0.75, 0..4) > FILLED * self.darkest(0.0..1.0, 3..10)
    }

    /// Is there white between the two stems of a "U" on the baseline, as in "LI"?
    fn has_open_foot(&self) -> bool {
        const WHITE: f32 = 0.5;
        const STEPS: usize = 10;
        let part = |i: usize| 0.25 + 0.47 * i as f32 / STEPS as f32;
        let width = 1.5 / self.font.letters[self.hit.letter].width as f32;
        let foot = (0..=STEPS).map(|i| self.darkest(part(i)..part(i) + width, 0..4));
        foot.fold(f32::MAX, f32::min) < WHITE * self.darkest(0.0..1.0, 5..12)
    }

    /// Is there white in the high stem of a letter like "d", so that it is rather an "i" with a dot? `columns`: where the
    /// stem is
    fn has_broken_stem(&self, columns: Range<f32>) -> bool {
        const WHITE: f32 = 0.4;
        self.palest_row(columns.clone(), 11..15) < WHITE * self.darkest(columns, 3..10)
    }

    /// Is a round letter open on the right, as "e" and "C" but not as "o" and "0"? `rows`: where the gap is
    fn is_open(&self, rows: Range<i32>) -> bool {
        const WHITE: f32 = 0.4;
        self.palest_row(0.6..1.0, rows.clone()) < WHITE * self.darkest(0.0..0.4, rows)
    }

    /// Is there ink in the middle of a round letter, as in an "e"? The gap of a broken "o" has none beside it.
    fn has_bar(&self) -> bool {
        const FILLED: f32 = 0.5;
        self.darkest(0.35..0.65, 5..8) > FILLED * self.darkest(0.0..0.4, 2..6)
    }

    /// Is there a dot above the second stem of an "h", as in "li"?
    fn has_dot_on_the_right(&self) -> bool {
        const DOT: f32 = 0.4;
        const WHITE: f32 = 0.5;
        let right = |rows| self.darkest(0.6..0.95, rows);
        let dot = right(14..17);
        dot > DOT * right(3..8) && self.palest_row(0.6..0.95, 11..15) < WHITE * dot
    }

    /// Does one stem of an "ü" go up into its dot, as in "li"? In heavy print, both dots can touch their stems.
    fn has_high_stem(&self) -> bool {
        const FILLED: f32 = 0.7;
        const WHITE: f32 = 0.6;
        let stem = |columns: Range<f32>| (self.palest_row(columns.clone(), 10..15), self.darkest(columns, 3..10));
        let (left, right) = (stem(0.0..0.45), stem(0.55..1.0));
        let (high, other) = if left.0 > right.0 { (left, right) } else { (right, left) };
        high.0 > FILLED * high.1 && other.0 < WHITE * high.0
    }

    /// Is there ink where the dots of an umlaut are?
    fn has_ink_above(&self, rows: Range<i32>) -> bool {
        const PALE: f32 = 0.25;
        self.darkest(0.0..1.0, rows) > PALE * self.darkest(0.0..1.0, 2..10)
    }

    /// Has a round letter two corners on the left, as "D" and "B" do?
    fn has_corners(&self) -> bool {
        const FILLED: f32 = 0.45;
        let top = self.font.letters[self.hit.letter].top;
        let corner = |rows| self.darkest(0.0..0.2, rows);
        corner(0..2).min(corner(top - 2..top)) > FILLED * self.darkest(0.0..0.4, 2..top)
    }

    /// Does a "/" begin with a bar at the top left, as "7" does?
    fn has_bar_on_top(&self) -> bool {
        const FILLED: f32 = 0.5;
        let top = self.font.letters[self.hit.letter].top;
        self.darkest(0.0..0.3, top - 6..top) > FILLED * self.darkest(0.0..1.0, 3..top)
    }

    /// Does a stroke have a foot only on the right, as in "L"? In contrast to a dot behind it, there is no gap.
    fn has_right_foot(&self) -> bool {
        const FILLED: f32 = 0.5;
        const WHITE: f32 = 0.25;
        let (from, to) = self.columns();
        let stem = |x: &usize| (6..12).map(|up| ink(self.line, *x, up)).sum::<f32>() / 6.0;
        let Some(x) = (from..to).max_by(|a, b| stem(a).total_cmp(&stem(b))) else {
            return false;
        };
        let dark = stem(&x);
        let column = |x: usize, rows: Range<i32>| darkest(self.line, x..x + 1, rows) / dark.max(0.01);
        x >= 4
            && (x + 2..x + 7).all(|x| column(x, 0..4) > FILLED)
            && (x + 4..x + 7).all(|x| column(x, 6..12) < WHITE)
            && (x - 4..x - 2).all(|x| column(x, 0..4) < WHITE)
    }

    /// Is there ink at the baseline all the way from a stroke to the mark behind it?
    fn has_foot_up_to(&self, mark: &View) -> bool {
        const FILLED: f32 = 0.5;
        let (from, to) = self.columns();
        let column = |x: usize, rows: Range<i32>| darkest(self.line, x..x + 1, rows);
        let stem = (from..to).max_by(|a, b| column(*a, 5..10).total_cmp(&column(*b, 5..10)));
        let end = (mark.columns().0 + 1).min(self.line.width);
        stem.is_some_and(|x| x < end && (x..end).all(|i| column(i, 0..4) > FILLED * column(x, 5..10)))
    }

    /// Is there ink between two capitals below their top?
    fn is_joined_with(&self, next: &View) -> bool {
        const FILLED: f32 = 0.5;
        let column = |x: usize| darkest(self.line, x..x + 1, 5..12);
        let (from, middle) = self.columns();
        let to = next.columns().1;
        let middle = middle.min(to);
        let dark = (middle..to).map(column).fold(0.0, f32::max);
        ((from + middle) / 2..middle).all(|x| column(x) > FILLED * dark)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::letters::Letter;

    /// Columns, and rows above the baseline
    type Strokes<'a> = &'a [(Range<usize>, Range<i32>)];

    /// Where the first letter begins
    const FIRST: usize = 6;

    const I: Strokes = &[(4..6, 0..11), (4..6, 14..17)];
    const L: Strokes = &[(4..6, 0..17)];
    const O: Strokes = &[(0..2, 2..10), (2..8, 0..2), (2..8, 10..12), (8..10, 2..10)];
    const CAPITAL_O: Strokes = &[(0..2, 3..14), (2..8, 0..2), (2..8, 15..17), (8..10, 3..14)];
    const DOTS: Strokes = &[(1..3, 14..17), (7..9, 14..17)];
    const U: Strokes = &[(0..2, 0..11), (8..10, 0..11), (2..8, 0..2)];

    fn letter(char: char, width: usize, strokes: Strokes) -> Letter {
        let (width, top) = (width + 2 * HALO, strokes.iter().map(|s| s.1.end).max().unwrap());
        let mut ink = vec![0.0; width * (top + 5) as usize];
        for (columns, up) in strokes.iter().flat_map(|(c, rows)| rows.clone().map(move |up| (c, up))) {
            let row = (top - up) as usize * width + HALO;
            ink[row + columns.start..row + columns.end].fill(1.0);
        }
        Letter::new(char, top, width, ink)
    }

    fn line(printed: Strokes) -> Line {
        const WIDTH: usize = 60;
        const BASE: i32 = 24;
        let mut ink = vec![0.0; WIDTH * 32];
        for (columns, rows) in printed {
            for up in rows.clone() {
                let row = (BASE - up) as usize * WIDTH + FIRST + HALO;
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

    /// Letters whose shapes are `own`, and a word that is printed with other strokes. Each letter begins where the one before
    /// it ends.
    fn count(letters: &[(char, usize, Strokes)], printed: Strokes) -> usize {
        let line = line(printed);
        let mut font: Vec<Letter> = letters.iter().map(|l| letter(l.0, l.1, l.2)).collect();
        // Dots are clear in this print.
        font.push(letter('i', 10, I));
        let font = Font::without_prices(font);
        let mut x = FIRST;
        let hits: Vec<Hit> = letters
            .iter()
            .enumerate()
            .map(|(i, l)| {
                x += l.1;
                Hit {
                    letter: i,
                    x: x - l.1,
                    gain: 0.0,
                }
            })
            .collect();
        match &hits[..] {
            [one] => is_odd(&line, &font, one, true) as usize,
            [a, b] => are_odd(&line, &font, [a, b], false) as usize,
            _ => unreachable!(),
        }
    }

    /// Is a letter odd if it is printed like that, and is it not if it has its own shape?
    fn differs(char: char, own: Strokes, printed: Strokes) -> bool {
        assert_eq!(count(&[(char, 10, own)], own), 0, "{char}");
        count(&[(char, 10, own)], printed) == 1
    }

    fn with(strokes: Strokes, more: Strokes) -> Vec<(Range<usize>, Range<i32>)> {
        [strokes, more].concat()
    }

    #[test]
    fn an_i_has_a_dot_and_no_tail() {
        assert!(differs('i', I, L));
        assert!(differs('i', I, &with(I, &[(4..6, -4..0)])), "j");
        assert!(differs('l', L, I));
        let has_clear_dots = |strokes: Strokes| has_clear_dots(&Font::without_prices(vec![letter('i', 10, strokes)]));
        assert!(has_clear_dots(I));
        assert!(!has_clear_dots(L), "heavy print");
    }

    #[test]
    fn only_p_has_a_tail() {
        const N: Strokes = &[(0..2, 0..12), (2..8, 10..12), (8..10, 0..12)];
        assert!(differs('n', N, &with(N, &[(0..2, -4..0)])));
        assert!(differs('o', O, &with(O, &[(0..2, -4..2)])));
    }

    #[test]
    fn round_letters_are_open_or_closed() {
        const E: Strokes = &[
            (0..2, 2..10),
            (2..8, 0..2),
            (2..8, 10..12),
            (8..10, 6..10),
            (2..8, 6..7),
        ];
        const C: Strokes = &[
            (0..2, 3..14),
            (2..8, 0..2),
            (2..8, 15..17),
            (8..10, 2..4),
            (8..10, 13..15),
        ];
        const G: Strokes = &[
            (0..2, 3..14),
            (2..8, 0..2),
            (2..8, 15..17),
            (8..10, 2..8),
            (8..10, 13..15),
        ];
        assert!(differs('o', O, E));
        let broken: Strokes = &[(0..2, 2..10), (2..8, 0..2), (2..8, 10..12), (8..10, 6..10)];
        assert!(!differs('o', O, broken));
        assert!(differs('e', E, &[(0..2, 0..12), (2..8, 10..12)]), "r");
        assert!(differs('0', CAPITAL_O, C));
        assert!(differs('G', G, C));
        assert!(differs('C', C, CAPITAL_O));
        const SIX: Strokes = &[
            (0..2, 2..14),
            (2..8, 0..2),
            (2..8, 9..11),
            (8..10, 2..9),
            (2..8, 15..17),
        ];
        assert!(differs('6', SIX, C));
    }

    #[test]
    fn straight_letters_have_corners() {
        const EIGHT: Strokes = &[
            (0..2, 2..7),
            (0..2, 10..15),
            (2..8, 0..2),
            (2..8, 7..10),
            (2..8, 15..17),
            (8..10, 2..15),
        ];
        const STEM: Strokes = &[(0..2, 0..17)];
        assert!(differs('O', CAPITAL_O, &with(CAPITAL_O, STEM)), "D");
        assert!(differs('8', EIGHT, &with(EIGHT, STEM)), "B");
    }

    #[test]
    fn an_m_has_two_arches() {
        const M: Strokes = &[(0..2, 0..12), (6..8, 0..12), (12..14, 0..12), (0..14, 10..12)];
        const RN: Strokes = &[
            (0..2, 0..12),
            (6..8, 0..12),
            (12..14, 0..12),
            (0..4, 10..12),
            (6..14, 10..12),
        ];
        const R: Strokes = &[(0..2, 0..12), (0..4, 10..12)];
        const N: Strokes = &[(1..3, 0..12), (7..9, 0..12), (1..9, 10..12)];
        assert_eq!(count(&[('m', 14, M)], M), 0);
        assert_eq!(count(&[('m', 14, M)], RN), 1);
        assert_eq!(count(&[('r', 5, R), ('n', 9, N)], RN), 0);
        assert_eq!(count(&[('r', 5, R), ('n', 9, N)], M), 1);
        // The stroke before the first stem in italics
        let line = &[(0..1, 0..12), (3..5, 0..12), (12..14, 0..12), (3..14, 10..12)];
        assert_eq!(count(&[('m', 14, M)], line), 0);
    }

    #[test]
    fn umlauts_have_dots_above_their_stems() {
        let dotted: Strokes = &[U, DOTS].concat();
        assert!(differs('ü', dotted, U));
        assert!(
            differs('ü', dotted, &[(1..3, 0..17), (7..9, 0..11), (7..9, 14..17)]),
            "li"
        );
        assert!(
            !differs('ü', dotted, &[(1..3, 0..17), (7..9, 0..17), (2..8, 0..2)]),
            "heavy print"
        );
        let round: Strokes = &[O, DOTS].concat();
        assert!(differs('ö', round, O));
        let high: Strokes = &[CAPITAL_O, &[(1..3, 19..22), (7..9, 19..22)]].concat();
        assert!(differs('Ö', high, CAPITAL_O));
    }

    #[test]
    fn high_stems_are_whole() {
        const D: Strokes = &[(8..10, 0..17), (0..2, 2..10), (2..8, 0..2), (2..8, 10..12)];
        const B: Strokes = &[(0..2, 0..17), (8..10, 2..10), (2..8, 0..2), (2..8, 10..12)];
        let broken = |x: usize| [(x..x + 2, 0..11), (x..x + 2, 14..17), (2..8, 0..2), (2..8, 9..11)];
        assert!(differs('d', D, &broken(8)));
        assert!(differs('b', B, &broken(0)));
        const H: Strokes = &[(0..2, 0..17), (2..8, 10..12), (8..10, 0..12)];
        const LI: Strokes = &[(0..2, 0..17), (8..10, 0..11), (8..10, 14..17)];
        assert!(differs('h', H, LI));
    }

    #[test]
    fn syllables_are_not_judged_by_their_strokes() {
        let odd = |prose: bool| {
            let font = Font::with_prices(vec![letter('h', 10, L), letter('i', 10, I)], prose);
            let hits = [0, 1].map(|n| Hit {
                letter: n,
                x: FIRST + 10 * n,
                gain: 0.0,
            });
            odd_strokes(&line(&with(L, &[(14..16, 0..17)])), &font, &hits)
        };
        assert_eq!((odd(true), odd(false)), (1, 0));
    }

    #[test]
    fn an_l_between_capitals_has_no_foot() {
        const DOT: Strokes = &[(2..4, 0..2)];
        let odd = |first: char| {
            let letters = vec![letter(first, 6, L), letter('l', 7, L), letter('.', 5, DOT)];
            let font = Font::with_prices(letters, true);
            let hits = [0, 1, 2].map(|n| Hit {
                letter: n,
                x: FIRST + [0, 6, 13][n],
                gain: 0.0,
            });
            // The foot goes on to the place of the period.
            odd_strokes(&line(&[(4..6, 0..17), (10..12, 0..17), (12..17, 0..2)]), &font, &hits)
        };
        assert_eq!((odd('E'), odd('x')), (1, 0));
    }

    #[test]
    fn capitals_have_their_feet() {
        const HIGH_U: Strokes = &[(0..2, 0..17), (8..10, 0..17), (2..8, 0..2)];
        const SLASH: Strokes = &[(0..3, 0..6), (3..6, 6..12), (6..9, 12..17)];
        const F: Strokes = &[(0..2, 0..17), (2..8, 15..17), (2..6, 8..10)];
        const DOT: Strokes = &[(2..4, 0..2)];
        const STROKE: Strokes = &[(1..3, 0..17)];
        assert!(
            differs('U', HIGH_U, &[(0..2, 0..17), (2..5, 0..2), (8..10, 0..17)]),
            "LI"
        );
        assert!(differs('1', L, &with(L, &[(6..13, 0..2)])), "L");
        assert!(differs('/', SLASH, &with(SLASH, &[(0..6, 15..17)])), "7");
        // "I." and "L"
        assert_eq!(
            count(&[('I', 4, STROKE), ('.', 5, DOT)], &[(1..3, 0..17), (6..8, 0..2)]),
            0
        );
        assert_eq!(
            count(&[('I', 4, STROKE), ('.', 5, DOT)], &[(1..3, 0..17), (3..8, 0..2)]),
            1
        );
        // "FI" and "R"
        let two = &[(0..2, 0..17), (2..8, 15..17), (2..6, 8..10), (9..11, 0..17)];
        let bowl = &[(0..2, 0..17), (2..11, 15..17), (2..11, 8..10), (9..11, 0..17)];
        assert_eq!(count(&[('F', 8, F), ('I', 4, STROKE)], two), 0);
        assert_eq!(count(&[('F', 8, F), ('I', 4, STROKE)], bowl), 1);
    }
}

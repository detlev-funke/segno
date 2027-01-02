//! Rehearsal marks: a number or a single letter above the beginning of a measure, in a frame or a circle or as a large
//! letter alone.

use crate::letters::{chord_fonts, fonts};
use crate::margin::{Blob, INK, Margin};
use crate::speed::Signs;

/// A mark with the box of its frame
#[derive(Debug)]
pub(crate) struct Rehearsal {
    pub text: String,
    pub all: Blob,
    pub score: f32,
    pub trust: Trust,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Trust {
    Certain,
    /// Only the most similar number
    Likely,
    /// The same with signs that are hardly to be read
    Guessed,
}

/// A line of the frame is somewhere within this distance from the edge, in staff spacings.
const LINE: f32 = 0.35;

const DIGITS: &str = "0123456789";
const LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";

/// The digits and letters that can stand in a frame
pub(crate) fn signs() -> Signs {
    Signs::of(fonts().into_iter().chain(chord_fonts()).flatten(), |c| {
        DIGITS.contains(c) || LETTERS.contains(c)
    })
}

/// All marks on this paper. `signs` are made when they are needed first.
pub(crate) fn rehearsals<'a>(m: &Margin, blobs: &[Blob], signs: impl Fn() -> &'a Signs) -> Vec<Rehearsal> {
    let frames = blobs.iter().filter(|b| is_frame(m, b) || is_circle(m, b));
    frames.filter_map(|f| rehearsal(m, blobs, f, signs())).collect()
}

/// A large capital letter without a frame. Nothing else stands beside it, and it is right above a barline.
/// `is_barline`: does one stand below these columns?
pub(crate) fn bare_letters<'a>(
    m: &Margin,
    blobs: &[Blob],
    signs: impl Fn() -> &'a Signs,
    is_barline: impl Fn(&Blob) -> bool,
) -> Vec<Rehearsal> {
    /// Larger than those of the lyrics, in staff spacings
    const HEIGHT: std::ops::Range<f32> = 1.75..3.5;
    const MAX_WIDTH: f32 = 3.5;
    const MIN_RATIO: f32 = 0.55;
    /// Its largest distance from the staff, and the free paper around it
    const ABOVE: f32 = 3.0;
    const FREE: f32 = 1.5;
    const SIMILAR: f32 = 0.75;
    let s = m.spacing;
    let is_large = |b: &&Blob| {
        let (w, h) = (b.width(), b.height());
        HEIGHT.contains(&(h / s))
            && w < MAX_WIDTH * s
            && w > MIN_RATIO * h
            && m.height as f32 - b.y1 as f32 <= ABOVE * s
    };
    let is_alone = |b: &&Blob| {
        let beside = |o: &&Blob| {
            let gap = (o.x0 as f32 - b.x1 as f32).max(b.x0 as f32 - o.x1 as f32);
            let both = o.y1.min(b.y1) as f32 - o.y0.max(b.y0) as f32;
            *o != *b && gap < FREE * s && both > 0.5 * o.height().min(b.height())
        };
        !blobs.iter().any(|o| beside(&o))
    };
    let found = blobs.iter().filter(is_large).filter(|b| is_barline(b)).filter(is_alone);
    let read = |b: &Blob| {
        // A single stroke is not one of them.
        let (sign, score) = signs().read(m, b, &LETTERS.replace('I', ""), SIMILAR)?;
        Some(Rehearsal {
            text: sign.to_string(),
            all: *b,
            score,
            trust: Trust::Certain,
        })
    };
    found.filter_map(read).collect()
}

/// Removes the numbers that are not certain, except for those that continue the others or are printed above two staves of a
/// system. `marks`: in the order of the page, each one with its place; `system`: in which one such a place is
pub(crate) fn keep_ordered(marks: &mut Vec<(usize, Rehearsal)>, system: impl Fn(usize) -> usize) {
    /// The views have a staff spacing of 20 pixels.
    const BELOW: usize = 40;
    let number = |r: &Rehearsal| r.text.parse::<u32>().ok();
    let twice = |a: &(usize, Rehearsal), b: &(usize, Rehearsal)| {
        let below = a.0 != b.0 && a.1.all.x0.abs_diff(b.1.all.x0) < BELOW;
        below && a.1.text == b.1.text && system(a.0) == system(b.0)
    };
    let twice: Vec<bool> = marks.iter().map(|a| marks.iter().any(|b| twice(a, b))).collect();
    let all = || marks.iter().zip(&twice).enumerate();
    let certain = all().filter(|(_, (m, twice))| m.1.trust == Trust::Certain || **twice);
    let certain: Vec<(usize, u32)> = certain.filter_map(|(k, (m, _))| Some((k, number(&m.1)?))).collect();
    let fits = |k: usize, own: u32| {
        let ordered = |&(o, other): &(usize, u32)| if o < k { other < own } else { own < other };
        !certain.is_empty() && certain.iter().all(ordered)
    };
    let mut places = 0..;
    marks.retain(|(_, r)| {
        let k = places.next().expect("endless");
        let likely = r.trust == Trust::Likely && number(r).is_some_and(|own| fits(k, own));
        r.trust == Trust::Certain || twice[k] || likely
    });
}

/// Four straight lines around white paper
fn is_frame(m: &Margin, b: &Blob) -> bool {
    /// In staff spacings
    const HEIGHT: std::ops::Range<f32> = 1.6..4.5;
    const WIDTH: std::ops::Range<f32> = 1.6..7.0;
    const MIN_LINE: f32 = 0.95;
    /// Its thin lines can be paler than other strokes.
    const PALE: f32 = 0.6 * INK;
    let s = m.spacing;
    if !HEIGHT.contains(&(b.height() / s)) || !WIDTH.contains(&(b.width() / s)) || b.width() < 0.7 * b.height() {
        return false;
    }
    let (w, h) = ((b.x1 - b.x0) as i32, (b.y1 - b.y0) as i32);
    let dark = |x: i32, y: i32| m.at(b.x0 as i32 + x, b.y0 as i32 + y) >= PALE;
    // The lines can lean a little.
    let reach = (LINE * s) as i32;
    let whole = |length: i32, at: &dyn Fn(i32, i32) -> bool| {
        let found = (0..length).filter(|&k| (0..reach).any(|d| at(k, d))).count();
        found as f32 >= MIN_LINE * length as f32
    };
    // Letters with a bow are dark all around as well, but not in their corners.
    let corner = |x: i32, y: i32| {
        let inwards = |k: i32, size: i32, d: i32| if k == 0 { d } else { size - 1 - d };
        (0..reach).any(|dy| (0..reach).any(|dx| dark(inwards(x, w, dx), inwards(y, h, dy))))
    };
    whole(w, &|k, d| dark(k, d))
        && whole(w, &|k, d| dark(k, h - 1 - d))
        && whole(h, &|k, d| dark(d, k))
        && whole(h, &|k, d| dark(w - 1 - d, k))
        && [(0, 0), (1, 0), (0, 1), (1, 1)].iter().all(|&(x, y)| corner(x, y))
}

/// One round line around white paper
fn is_circle(m: &Margin, b: &Blob) -> bool {
    /// Diameter in staff spacings: larger than whole notes and letters
    const SIZE: std::ops::Range<f32> = 2.4..5.0;
    const RAYS: usize = 72;
    const MIN_LINE: f32 = 0.95;
    /// Where the line is, and the white ring between it and the letter, compared with the radius
    const RIM: std::ops::Range<usize> = 84..101;
    const WHITE: std::ops::Range<usize> = 76..82;
    let s = m.spacing;
    let round = (0.85..1.18).contains(&(b.width() / b.height()));
    if !round || !SIZE.contains(&(b.width() / s)) || !SIZE.contains(&(b.height() / s)) {
        return false;
    }
    let (x, y) = ((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0);
    let on = |k: usize, r: usize| {
        let (sin, cos) = (k as f32 / RAYS as f32 * std::f32::consts::TAU).sin_cos();
        let r = r as f32 / 200.0;
        m.at((x + r * b.width() * cos) as i32, (y + r * b.height() * sin) as i32) >= INK
    };
    let dark = (0..RAYS).filter(|&k| RIM.clone().any(|r| on(k, r))).count();
    let white = (0..RAYS).filter(|&k| !WHITE.clone().any(|r| on(k, r))).count();
    dark.min(white) as f32 >= MIN_LINE * RAYS as f32
}

fn rehearsal(m: &Margin, blobs: &[Blob], frame: &Blob, signs: &Signs) -> Option<Rehearsal> {
    /// So similar are the signs to those of a font.
    const SIMILAR: f32 = 0.7;
    /// The same for the digits of a number, which are no letters
    const SIMILAR_DIGIT: f32 = 0.6;
    /// The same for a number that has to continue others, and for one that is printed twice
    const SIMILAR_NEXT: f32 = 0.55;
    const SIMILAR_TWICE: f32 = 0.45;
    /// A digit that is a single stroke looks different in every font.
    const ONE: f32 = 0.8;
    const MAX_DIGITS: usize = 3;
    /// Smaller specks are dirt.
    const DIRT: f32 = 0.15;
    /// The same compared with the height of the signs
    const SPECK: f32 = 0.4;
    /// The serifs of a smaller letter form a frame as well, in staff spacings.
    const MIN_HEIGHT: f32 = 2.4;
    let s = m.spacing;
    let is_inside = |b: &&Blob| {
        let size = b.width().max(b.height());
        // A pale line can fall apart.
        let of_line = |from: usize, to: usize, a: usize, z: usize| ((z - from).min(to - a) as f32) < LINE * s;
        let within = b.x0 > frame.x0 && b.x1 < frame.x1 && b.y0 > frame.y0 && b.y1 < frame.y1 && size > DIRT * s;
        within && !of_line(frame.x0, frame.x1, b.x0, b.x1) && !of_line(frame.y0, frame.y1, b.y0, b.y1)
    };
    let of_all = format!("{DIGITS}{LETTERS}");
    // A wide letter is one sign.
    let whole = |b: &Blob| signs.read(m, b, &of_all, SIMILAR).is_some();
    let parts = |b: &Blob| if whole(b) { vec![*b] } else { digits(m, b) };
    // In a grainy copy, its lines and the paper are full of specks that are smaller than any sign.
    let signs_of = |blobs: &[Blob]| -> Vec<Blob> {
        let all: Vec<Blob> = blobs.iter().filter(is_inside).copied().collect();
        let tallest = all.iter().map(Blob::height).fold(0.0, f32::max);
        let large = all.into_iter().filter(|b| b.height() >= SPECK * tallest);
        large.flat_map(|b| parts(&b)).collect()
    };
    let mut inside = signs_of(blobs);
    let level = |a: &Blob, b: &Blob| {
        let (top, bottom) = (b.y0 as f32 - a.y0 as f32, b.y1 as f32 - a.y1 as f32);
        top.abs().max(bottom.abs()) < 0.2 * a.height()
    };
    if inside.len() < 2 && frame.height() > MIN_HEIGHT * s {
        // In a blurred print, the signs touch the lines around them.
        let own = without_lines(m, frame).map_or(Vec::new(), |w| m.blobs_in(w));
        let own = signs_of(&own);
        // Not pieces of its lines
        if own.len() > inside.len() && own.iter().all(|b| level(&own[0], b)) {
            inside = own;
        }
    }
    inside.sort_by_key(|b| b.x0);
    let first = inside.first()?;
    if inside.len() > MAX_DIGITS || !inside.iter().all(|b| level(first, b)) || first.height() < 0.35 * frame.height() {
        return None;
    }
    let (of, similar) = if inside.len() == 1 {
        (of_all.as_str(), SIMILAR)
    } else {
        (DIGITS, SIMILAR_DIGIT)
    };
    let all = |of: &str, similar: f32| -> Option<Vec<(char, f32)>> {
        let one = |b: &Blob| stroke(m, b).filter(|c| of.contains(*c)).map(|c| (c, ONE));
        inside
            .iter()
            .map(|b| signs.read(m, b, of, similar).or_else(|| one(b)))
            .collect()
    };
    let ways = [
        (of, similar, Trust::Certain),
        (DIGITS, SIMILAR_NEXT, Trust::Likely),
        (DIGITS, SIMILAR_TWICE, Trust::Guessed),
    ];
    let (mut read, mut trust) = ways
        .into_iter()
        .find_map(|(of, similar, trust)| Some((all(of, similar)?, trust)))?;
    // No other digit is a ring.
    if let [(sign @ ('0' | 'O'), _)] = &mut read[..] {
        (*sign, trust) = (ring(m, first), Trust::Certain);
    }
    // A bold B without serifs differs from an 8 mainly in its straight left edge.
    if let [(sign @ '8', _)] = &mut read[..] {
        *sign = if has_stem(m, first) { 'B' } else { '8' };
    }
    let text: String = read.iter().map(|r| r.0).collect();
    (!text.starts_with('0')).then_some(Rehearsal {
        text,
        all: *frame,
        score: read.iter().map(|r| r.1).fold(1.0, f32::min),
        trust,
    })
}

/// A bold D without serifs differs from an O mainly in its straight left edge.
fn ring(m: &Margin, b: &Blob) -> char {
    if has_stem(m, b) { 'D' } else { 'O' }
}

/// The paper between the lines of a frame, which a letter with serifs does not have on all sides
fn without_lines(m: &Margin, frame: &Blob) -> Option<Blob> {
    const MIN_LINE: f32 = 0.6;
    let reach = (LINE * m.spacing) as usize;
    let of_line = |dark: &dyn Fn(usize) -> bool, length: usize| {
        (0..length).filter(|&k| dark(k)).count() as f32 > MIN_LINE * length as f32
    };
    let dark = |x: usize, y: usize| m.at(x as i32, y as i32) >= INK;
    let (w, h) = (frame.x1 - frame.x0, frame.y1 - frame.y0);
    // The first row or column behind each line
    let behind = |is_line: &dyn Fn(usize) -> bool| (0..reach).rev().find(|&d| is_line(d)).map(|d| d + 1);
    Some(Blob {
        x0: frame.x0 + behind(&|d| of_line(&|k| dark(frame.x0 + d, frame.y0 + k), h))?,
        x1: frame.x1 - behind(&|d| of_line(&|k| dark(frame.x1 - 1 - d, frame.y0 + k), h))?,
        y0: frame.y0 + behind(&|d| of_line(&|k| dark(frame.x0 + k, frame.y0 + d), w))?,
        y1: frame.y1 - behind(&|d| of_line(&|k| dark(frame.x0 + k, frame.y1 - 1 - d), w))?,
    })
}

/// A sign that is a single upright stroke: 1 if it begins with a flag to the left, otherwise I
pub(crate) fn stroke(m: &Margin, b: &Blob) -> Option<char> {
    /// Compared with the height: the sign, its stroke, and how far the flag goes
    const MAX_WIDTH: f32 = 0.62;
    const MAX_STROKE: f32 = 0.3;
    const FLAG: f32 = 0.1;
    /// The rows without the flag and the serifs
    const ROWS: (f32, f32) = (0.5, 0.8);
    const MIN_ROWS: f32 = 0.95;
    let h = b.height();
    if b.width() > MAX_WIDTH * h {
        return None;
    }
    let edges = |from: f32, to: f32| -> Vec<(usize, usize)> {
        let rows = b.y0 + (from * h) as usize..b.y0 + (to * h) as usize;
        let dark = |y: usize| move |x: &usize| m.at(*x as i32, y as i32) >= INK;
        rows.filter_map(|y| Some(((b.x0..b.x1).find(dark(y))?, (b.x0..b.x1).rev().find(dark(y))? + 1)))
            .collect()
    };
    let middle = edges(ROWS.0, ROWS.1);
    if (middle.len() as f32) < MIN_ROWS * (ROWS.1 - ROWS.0) * h - 1.0 {
        return None;
    }
    let (left, right) = (middle.iter().map(|e| e.0).min()?, middle.iter().map(|e| e.1).max()?);
    if (right - left) as f32 > MAX_STROKE * h {
        return None;
    }
    let most = |all: Vec<(usize, usize)>| {
        let before = all.iter().map(|e| left.saturating_sub(e.0)).max().unwrap_or(0);
        let behind = all.iter().map(|e| e.1.saturating_sub(right)).max().unwrap_or(0);
        (before as f32 / h, behind as f32 / h)
    };
    let (top, foot) = (most(edges(0.0, ROWS.0)), most(edges(ROWS.1, 1.0)));
    // The feet of a J and an L go to one side only.
    let even = (foot.0 - foot.1).abs() < FLAG;
    match even {
        false => None,
        _ if top.1 >= FLAG && (top.0 - top.1).abs() >= FLAG => None,
        _ if top.0 - top.1 >= FLAG => Some('1'),
        _ => Some('I'),
    }
}

/// Bold digits can touch each other. Two of them are wider than any single one and part where there is the least ink.
fn digits(m: &Margin, b: &Blob) -> Vec<Blob> {
    /// Width of two digits compared with their height
    const WIDE: std::ops::Range<f32> = 1.05..1.9;
    if !WIDE.contains(&(b.width() / b.height())) {
        return vec![*b];
    }
    let ink = |x: usize| (b.y0..b.y1).map(|y| m.at(x as i32, y as i32)).sum::<f32>();
    let third = (b.x1 - b.x0) / 3;
    let gap = (b.x0 + third..b.x1 - third).min_by(|&a, &c| ink(a).total_cmp(&ink(c)));
    let Some(gap) = gap else { return vec![*b] };
    let part = |x0: usize, x1: usize| {
        let dark = |y: &usize| (x0..x1).any(|x| m.at(x as i32, *y as i32) >= INK);
        let (y0, y1) = ((b.y0..b.y1).find(dark)?, (b.y0..b.y1).rev().find(dark)? + 1);
        Some(Blob { x0, x1, y0, y1 })
    };
    [part(b.x0, gap), part(gap, b.x1)].into_iter().flatten().collect()
}

/// Is the left edge of a sign straight from top to bottom?
fn has_stem(m: &Margin, b: &Blob) -> bool {
    /// Compared with the width of the sign
    const DEEP: f32 = 0.12;
    const MIN_ROWS: f32 = 0.88;
    let reach = b.x0..b.x0 + (DEEP * b.width()).ceil() as usize;
    let dark = |y: &usize| reach.clone().any(|x| m.at(x as i32, *y as i32) >= INK);
    (b.y0..b.y1).filter(dark).count() as f32 >= MIN_ROWS * b.height()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::letters::Letter;

    /// Paper with a text of one of the fonts and lines around it: left, top, right, bottom
    fn print(font: usize, text: &str, lines: [bool; 4]) -> Margin {
        print_with(&fonts()[font], text, lines)
    }

    fn print_with(letters: &[Letter], text: &str, lines: [bool; 4]) -> Margin {
        let (width, height) = (200, 60);
        let mut ink = vec![0.0f32; width * height];
        let mut x = 60;
        for c in text.chars() {
            let l = letters.iter().find(|l| l.char == c).unwrap();
            for (i, v) in l.ink.iter().enumerate() {
                let y = 38 - l.top + (i / l.width) as i32;
                ink[y as usize * width + x + i % l.width] = *v;
            }
            x += l.width + 2;
        }
        let (x0, x1, y0, y1) = (50, x + 8, 10, 46);
        for (k, line) in [
            (x0, x0 + 2, y0, y1),
            (x0, x1, y0, y0 + 2),
            (x1 - 2, x1, y0, y1),
            (x0, x1, y1 - 2, y1),
        ]
        .into_iter()
        .enumerate()
        {
            for y in line.2..line.3 {
                (line.0..line.1)
                    .filter(|_| lines[k])
                    .for_each(|x| ink[y * width + x] = 1.0);
            }
        }
        Margin {
            staff: 0,
            top: 0.0,
            width,
            height,
            ink,
            spacing: 12.0,
            is_cut: false,
        }
    }

    fn read(m: &Margin) -> Vec<String> {
        let signs = signs();
        let all = rehearsals(m, &m.blobs(), || &signs);
        all.into_iter().map(|r| r.text).collect()
    }

    #[test]
    fn reads_numbers_and_letters_in_a_frame() {
        for text in ["3", "16", "42", "129", "A", "K"] {
            assert_eq!(read(&print(0, text, [true; 4])), [text]);
        }
    }

    #[test]
    fn tells_a_letter_from_a_digit_by_its_edge() {
        let all = [fonts(), chord_fonts()].concat();
        for sign in ["8", "B"] {
            let found = all.iter().flat_map(|f| read(&print_with(f, sign, [true; 4])));
            let found: Vec<String> = found.collect();
            assert!(found.len() > 4 && found.iter().all(|t| t == sign), "{sign}: {found:?}");
        }
    }

    #[test]
    fn reads_letters_in_a_circle() {
        let circle = |letter: &str, part: f32| {
            let mut m = print(0, letter, [false; 4]);
            let b = m.blobs()[0];
            let (x, y) = ((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0);
            for k in 0..(720.0 * part) as usize {
                let (sin, cos) = (k as f32 / 720.0 * std::f32::consts::TAU).sin_cos();
                for r in [19.0, 20.0] {
                    m.ink[(y + r * sin) as usize * m.width + (x + r * cos) as usize] = 1.0;
                }
            }
            read(&m)
        };
        assert_eq!(circle("A", 1.0), ["A"]);
        assert_eq!(circle("K", 1.0), ["K"]);
        assert!(circle("A", 0.8).is_empty());
    }

    #[test]
    fn a_large_letter_can_stand_without_a_frame() {
        let signs = signs();
        let read = |text: &str, spacing: f32, barline: bool| {
            let m = Margin {
                spacing,
                ..print(0, text, [false; 4])
            };
            let found = bare_letters(&m, &m.blobs(), || &signs, |_| barline);
            found.into_iter().map(|r| r.text).collect::<Vec<_>>()
        };
        for text in ["M", "N", "O"] {
            assert_eq!(read(text, 9.0, true), [text]);
            assert!(read(text, 9.0, false).is_empty());
            // A letter of the lyrics is smaller.
            assert!(read(text, 14.0, true).is_empty());
        }
        // A word, and a single stroke
        assert!(read("NO", 9.0, true).is_empty());
        assert!(read("I", 9.0, true).is_empty());
    }

    #[test]
    fn a_number_that_is_not_certain_continues_the_others() {
        let marks = |texts: &[(&str, bool)]| {
            let mark = |&(text, certain): &(&str, bool)| Rehearsal {
                text: text.to_string(),
                all: Blob {
                    x0: 0,
                    x1: 1,
                    y0: 0,
                    y1: 1,
                },
                score: 0.6,
                trust: if certain { Trust::Certain } else { Trust::Likely },
            };
            let mut all: Vec<(usize, Rehearsal)> = texts.iter().map(|t| (0, mark(t))).collect();
            keep_ordered(&mut all, |_| 0);
            all.into_iter().map(|m| m.1.text).collect::<Vec<_>>()
        };
        assert_eq!(marks(&[("5", false), ("13", true)]), ["5", "13"]);
        assert_eq!(marks(&[("40", true), ("52", false), ("56", true)]), ["40", "52", "56"]);
        assert_eq!(marks(&[("40", true), ("32", false), ("56", true)]), ["40", "56"]);
        assert_eq!(marks(&[("5", false), ("A", true)]), ["A"]);
        assert!(marks(&[("5", false)]).is_empty());
    }

    #[test]
    fn a_number_that_is_printed_above_two_staves() {
        let kept = |marks: &[(usize, &str, usize)]| {
            let mark = |&(place, text, x0): &(usize, &str, usize)| {
                let (x1, y0, y1) = (x0 + 1, 0, 1);
                let all = Blob { x0, x1, y0, y1 };
                let (text, trust) = (text.to_string(), Trust::Guessed);
                let score = 0.5;
                (
                    place,
                    Rehearsal {
                        text,
                        all,
                        score,
                        trust,
                    },
                )
            };
            let mut all: Vec<(usize, Rehearsal)> = marks.iter().map(mark).collect();
            // Two staves in each system
            keep_ordered(&mut all, |place| place / 2);
            all.len()
        };
        assert_eq!(kept(&[(0, "27", 80), (1, "27", 85)]), 2);
        assert_eq!(kept(&[(0, "27", 80), (1, "22", 85)]), 0);
        assert_eq!(kept(&[(0, "27", 80), (1, "27", 185)]), 0);
        assert_eq!(kept(&[(1, "27", 80), (2, "27", 85)]), 0);
    }

    /// Strokes in a frame, each one from a point to another
    fn strokes(lines: &[[i32; 4]], thick: i32) -> Margin {
        let mut m = print(0, "W", [true; 4]);
        let frame = *m.blobs().iter().max_by_key(|b| b.x1 - b.x0).unwrap();
        for y in frame.y0 + 2..frame.y1 - 2 {
            (frame.x0 + 2..frame.x1 - 2).for_each(|x| m.ink[y * m.width + x] = 0.0);
        }
        let (left, top) = (frame.x0 as i32 + 8, frame.y0 as i32 + 7);
        for &[x0, y0, x1, y1] in lines {
            let n = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
            for (k, d) in (0..=n).flat_map(|k| (0..thick).map(move |d| (k, d))) {
                let (x, y) = (left + x0 + (x1 - x0) * k / n + d, top + y0 + (y1 - y0) * k / n);
                m.ink[y as usize * m.width + x as usize] = 1.0;
            }
        }
        m
    }

    #[test]
    fn signs_of_a_single_stroke() {
        // Without serifs, with a foot, and with serifs at both ends
        let one = |x: i32| [[x + 5, 0, x + 5, 21], [x, 5, x + 5, 0]];
        assert_eq!(read(&strokes(&[one(0), one(12)].concat(), 3)), ["11"]);
        let with_foot = |x: i32| {
            [
                [x + 5, 0, x + 5, 21],
                [x, 5, x + 5, 0],
                [x, 21, x + 10, 21],
                [x, 20, x + 10, 20],
            ]
        };
        assert_eq!(read(&strokes(&[with_foot(0), with_foot(14)].concat(), 3)), ["11"]);
        let serifs = [
            [5, 0, 5, 21],
            [1, 0, 9, 0],
            [1, 1, 9, 1],
            [1, 20, 9, 20],
            [1, 21, 9, 21],
        ];
        assert_eq!(read(&strokes(&serifs, 3)), ["I"]);
        assert_eq!(read(&print(0, "J", [true; 4])), ["J"]);
    }

    /// Without serifs and with soft edges: an upright and a bow
    #[test]
    fn a_bold_d_is_no_ring() {
        const HEIGHT: f32 = 20.0;
        let letter = |width: f32, thick: f32| {
            let (mut m, straight) = (strokes(&[], 1), 0.4 * width);
            let inside = |x: f32, y: f32, edge: f32| {
                let (a, b) = (width - straight - edge, HEIGHT / 2.0 - edge);
                let bow = ((x - straight) / a).powi(2) + ((y - HEIGHT / 2.0) / b).powi(2) <= 1.0;
                x >= edge && (edge..=HEIGHT - edge).contains(&y) && (bow || x < straight)
            };
            for (x, y) in (0..24).flat_map(|y| (0..24).map(move |x| (x, y))) {
                let near = (0..64).map(|k| {
                    let (u, v) = (x as f32 - 3.5, y as f32 - 3.5);
                    let (u, v) = (u + 3.0 * (k % 8) as f32 / 7.0, v + 3.0 * (k / 8) as f32 / 7.0);
                    f32::from(inside(u, v, 0.0) && !inside(u, v, thick))
                });
                m.ink[(y + 16) * m.width + x + 57] = near.sum::<f32>() / 64.0;
            }
            read(&m)
        };
        for (width, thick) in [(15.0, 4.0), (16.0, 4.0), (16.0, 5.0)] {
            assert_eq!(letter(width, thick), ["D"]);
        }
        assert_eq!(read(&print(0, "O", [true; 4])), ["O"]);
    }

    #[test]
    fn a_letter_with_serifs_is_no_frame() {
        let mut m = print(0, "W", [true; 4]);
        m.ink.fill(0.0);
        for (x, y) in (0..26).flat_map(|y| (0..24).map(move |x| (x, y))) {
            let (upright, serif) = ((2..7).contains(&x) || (17..22).contains(&x), !(3..23).contains(&y));
            if upright || serif && x != 12 || (12..14).contains(&y) && (2..22).contains(&x) {
                m.ink[(y + 10) * m.width + x + 50] = 1.0;
            }
        }
        let all = m.blobs();
        assert!(all.len() == 1 && is_frame(&m, &all[0]));
        assert_eq!(read(&m), Vec::<String>::new());
    }

    #[test]
    fn signs_that_touch_their_frame() {
        // Both of the digits, and only the first one
        for (gap, count) in [(0, 1), (6, 2)] {
            let mut m = print(0, "42", [true; 4]);
            let all = m.blobs();
            let frame = *all.iter().max_by_key(|b| b.x1 - b.x0).unwrap();
            let digits = all.iter().filter(|b| **b != frame).copied().reduce(Blob::with).unwrap();
            let (left, right) = (digits.x0 - 2, digits.x1 + gap);
            for y in frame.y0..frame.y1 {
                let outside = (frame.x0..left).chain(right + 2..frame.x1);
                outside.for_each(|x| m.ink[y * m.width + x] = 0.0);
                let lines = [left, left + 1, right, right + 1];
                lines.iter().for_each(|x| m.ink[y * m.width + x] = 1.0);
            }
            assert_eq!((m.blobs().len(), read(&m)), (count, vec!["42".to_string()]));
        }
    }

    #[test]
    fn a_number_can_look_like_a_letter() {
        // The corners of a 5 are round where the print is soft.
        let signs = signs();
        let read = |font: usize, part: f32| {
            let sign = |c: char| fonts()[font].iter().find(|l| l.char == c).unwrap().clone();
            let (five, s) = (sign('5'), sign('S'));
            let s = s.stretched(five.width as f32 / s.width as f32);
            let mut mixed = five.clone();
            for y in 0..mixed.height.min(s.height) {
                for x in 0..mixed.width.min(s.width) {
                    let (a, b) = (five.ink[y * five.width + x], s.ink[y * s.width + x]);
                    mixed.ink[y * five.width + x] = a + part * (b - a);
                }
            }
            let m = print_with(&[mixed], "5", [true; 4]);
            let found = rehearsals(&m, &m.blobs(), || &signs);
            found.into_iter().map(|r| (r.text, r.trust)).next()
        };
        for font in 0..fonts().len() {
            assert_eq!(read(font, 0.0), Some(("5".to_string(), Trust::Certain)), "{font}");
        }
        let soft: Vec<_> = (0..fonts().len()).flat_map(|f| (40..55).map(move |k| (f, k))).collect();
        let found: Vec<_> = soft.iter().map(|&(f, k)| read(f, 0.01 * k as f32)).collect();
        assert!(found.contains(&Some(("5".to_string(), Trust::Likely))), "{found:?}");
    }

    #[test]
    fn digits_in_a_frame_can_touch_each_other() {
        for text in ["28", "42"] {
            let mut m = print(0, text, [true; 4]);
            let mut inside = m.blobs();
            inside.sort_by_key(|b| b.x0);
            let (a, b) = (inside[1], inside[2]);
            // A bridge in the middle of their height
            for y in (a.y0 + a.y1) / 2..(a.y0 + a.y1) / 2 + 2 {
                let row = |x: &usize| m.ink[y * m.width + x] >= INK;
                let (x0, x1) = ((a.x0..a.x1).rev().find(row).unwrap(), (b.x0..b.x1).find(row).unwrap());
                (x0..x1).for_each(|x| m.ink[y * m.width + x] = 1.0);
            }
            assert_eq!(m.blobs().len(), 2);
            assert_eq!(read(&m), [text]);
        }
        // A wide letter is still one.
        for letter in ["W", "M"] {
            assert_eq!(read(&print(0, letter, [true; 4])), [letter]);
        }
    }

    #[test]
    fn specks_around_a_mark() {
        for text in ["6", "A", "42"] {
            let mut m = print(0, text, [true; 4]);
            let frame = *m.blobs().iter().max_by_key(|b| b.x1 - b.x0).unwrap();
            for (x, y) in [(frame.x0 + 4, 20), (frame.x1 - 6, 15), (frame.x1 - 6, 34)] {
                for (dx, dy) in (0..5).flat_map(|dy| (0..2).map(move |dx| (dx, dy))) {
                    m.ink[(y + dy) * m.width + x + dx] = 1.0;
                }
            }
            assert!(m.blobs().len() > text.len() + 1);
            assert_eq!(read(&m), [text]);
        }
    }

    #[test]
    fn needs_a_whole_frame() {
        assert!(read(&print(0, "16", [false; 4])).is_empty());
        assert!(read(&print(0, "16", [true, true, false, true])).is_empty());
        // An empty one, and more than a number
        assert!(read(&print(0, "", [true; 4])).is_empty());
        assert!(read(&print(0, "1629", [true; 4])).is_empty());
    }

    #[test]
    fn reads_a_mark_in_a_frame_with_a_pale_line() {
        let mut m = print(0, "B", [true; 4]);
        let frame = *m.blobs().iter().max_by_key(|b| b.x1 - b.x0).unwrap();
        let mut paint = |ink: f32| {
            for y in frame.y0 + 3..frame.y1 - 3 {
                (frame.x1 - 2..frame.x1).for_each(|x| m.ink[y * m.width + x] = ink);
            }
            read(&m)
        };
        assert!(paint(0.3 * INK).is_empty());
        assert_eq!(paint(0.7 * INK), ["B"]);
        // A piece of it is darker.
        for y in frame.y0 + 12..frame.y0 + 18 {
            m.ink[y * m.width + frame.x1 - 2] = 1.0;
        }
        assert_eq!(m.blobs().len(), 3);
        assert_eq!(read(&m), ["B"]);
    }
}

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
    /// Or is it only the most similar number?
    pub certain: bool,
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
            certain: true,
        })
    };
    found.filter_map(read).collect()
}

/// Removes the numbers that are not certain, except for those that continue the others. `marks`: in the order of the page,
/// each one with its place
pub(crate) fn keep_ordered(marks: &mut Vec<(usize, Rehearsal)>) {
    let number = |r: &Rehearsal| r.text.parse::<u32>().ok();
    let certain = marks.iter().enumerate().filter(|(_, m)| m.1.certain);
    let certain: Vec<(usize, u32)> = certain.filter_map(|(k, m)| Some((k, number(&m.1)?))).collect();
    let fits = |k: usize, own: u32| {
        let ordered = |&(o, other): &(usize, u32)| if o < k { other < own } else { own < other };
        !certain.is_empty() && certain.iter().all(ordered)
    };
    let mut places = 0..;
    marks.retain(|(_, r)| {
        let k = places.next().expect("endless");
        r.certain || number(r).is_some_and(|own| fits(k, own))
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
    /// The same for a number that has to continue others
    const SIMILAR_NEXT: f32 = 0.55;
    const MAX_DIGITS: usize = 3;
    /// Smaller specks are dirt.
    const DIRT: f32 = 0.15;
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
    let mut inside: Vec<Blob> = blobs.iter().filter(is_inside).flat_map(parts).collect();
    inside.sort_by_key(|b| b.x0);
    let first = inside.first()?;
    let level = |b: &Blob| {
        let (top, bottom) = (b.y0 as f32 - first.y0 as f32, b.y1 as f32 - first.y1 as f32);
        top.abs().max(bottom.abs()) < 0.2 * first.height()
    };
    if inside.len() > MAX_DIGITS || !inside.iter().all(level) || first.height() < 0.35 * frame.height() {
        return None;
    }
    let (of, similar) = if inside.len() == 1 {
        (of_all.as_str(), SIMILAR)
    } else {
        (DIGITS, SIMILAR_DIGIT)
    };
    let all = |of: &str, similar: f32| -> Option<Vec<(char, f32)>> {
        inside.iter().map(|b| signs.read(m, b, of, similar)).collect()
    };
    let own = all(of, similar);
    let certain = own.is_some();
    let mut read = own.or_else(|| all(DIGITS, SIMILAR_NEXT))?;
    // A bold B without serifs differs from an 8 mainly in its straight left edge.
    if let [(sign @ '8', _)] = &mut read[..] {
        *sign = if has_stem(m, first) { 'B' } else { '8' };
    }
    let text: String = read.iter().map(|r| r.0).collect();
    (!text.starts_with('0')).then_some(Rehearsal {
        text,
        all: *frame,
        score: read.iter().map(|r| r.1).fold(1.0, f32::min),
        certain,
    })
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
                certain,
            };
            let mut all: Vec<(usize, Rehearsal)> = texts.iter().map(|t| (0, mark(t))).collect();
            keep_ordered(&mut all);
            all.into_iter().map(|m| m.1.text).collect::<Vec<_>>()
        };
        assert_eq!(marks(&[("5", false), ("13", true)]), ["5", "13"]);
        assert_eq!(marks(&[("40", true), ("52", false), ("56", true)]), ["40", "52", "56"]);
        assert_eq!(marks(&[("40", true), ("32", false), ("56", true)]), ["40", "56"]);
        assert_eq!(marks(&[("5", false), ("A", true)]), ["A"]);
        assert!(marks(&[("5", false)]).is_empty());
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
            found.into_iter().map(|r| (r.text, r.certain)).next()
        };
        for font in 0..fonts().len() {
            assert_eq!(read(font, 0.0), Some(("5".to_string(), true)), "{font}");
        }
        let soft: Vec<_> = (0..fonts().len()).flat_map(|f| (40..55).map(move |k| (f, k))).collect();
        let found: Vec<_> = soft.iter().map(|&(f, k)| read(f, 0.01 * k as f32)).collect();
        assert!(found.contains(&Some(("5".to_string(), false))), "{found:?}");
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

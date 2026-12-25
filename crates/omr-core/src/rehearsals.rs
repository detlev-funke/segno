//! Rehearsal marks: a number or a single letter in a frame, above the beginning of a measure.

use crate::letters::{chord_fonts, fonts};
use crate::margin::{Blob, INK, Margin};
use crate::speed::Signs;

/// A mark with the box of its frame
#[derive(Debug)]
pub(crate) struct Rehearsal {
    pub text: String,
    pub all: Blob,
    pub score: f32,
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
    let frames = blobs.iter().filter(|b| is_frame(m, b));
    frames.filter_map(|f| rehearsal(m, blobs, f, signs())).collect()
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

fn rehearsal(m: &Margin, blobs: &[Blob], frame: &Blob, signs: &Signs) -> Option<Rehearsal> {
    /// So similar are the signs to those of a font.
    const SIMILAR: f32 = 0.7;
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
    let mut inside: Vec<&Blob> = blobs.iter().filter(is_inside).collect();
    inside.sort_by_key(|b| b.x0);
    let first = inside.first()?;
    let level = |b: &&Blob| {
        let (top, bottom) = (b.y0 as f32 - first.y0 as f32, b.y1 as f32 - first.y1 as f32);
        top.abs().max(bottom.abs()) < 0.2 * first.height()
    };
    if inside.len() > MAX_DIGITS || !inside.iter().all(level) || first.height() < 0.35 * frame.height() {
        return None;
    }
    let of = if inside.len() == 1 {
        format!("{DIGITS}{LETTERS}")
    } else {
        DIGITS.into()
    };
    let read: Option<Vec<(char, f32)>> = inside.iter().map(|b| signs.read(m, b, &of, SIMILAR)).collect();
    let mut read = read?;
    // A bold B without serifs differs from an 8 mainly in its straight left edge.
    if let [(sign @ '8', _)] = &mut read[..] {
        *sign = if has_stem(m, first) { 'B' } else { '8' };
    }
    let text: String = read.iter().map(|r| r.0).collect();
    (!text.starts_with('0')).then_some(Rehearsal {
        text,
        all: *frame,
        score: read.iter().map(|r| r.1).fold(1.0, f32::min),
    })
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

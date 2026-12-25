//! Marks for the speed such as "♩ = 60": a small note, an equals sign and a number, also in brackets or with "ca.". They are
//! only read as a whole, because a wrong number is worse than none.

use crate::letters::{Letter, chord_fonts, fonts};
use crate::margin::{Blob, INK, Margin, Picture};

/// A mark for the speed. `text` is what is printed, with a note from Unicode.
pub(crate) struct Speed {
    pub text: String,
    pub all: Blob,
    pub score: f32,
}

pub(crate) struct Signs(Vec<(char, Picture)>);

impl Signs {
    pub fn new() -> Signs {
        let known = |c: char| c.is_ascii_digit() || c == 'c' || c == 'a';
        Signs::of(fonts().into_iter().chain(chord_fonts()).flatten(), known)
    }

    pub fn of(all: impl Iterator<Item = Letter>, known: impl Fn(char) -> bool) -> Signs {
        Signs(
            all.filter(|l| known(l.char))
                .map(|l| (l.char, Picture::of_letter(&l)))
                .collect(),
        )
    }

    /// The most similar of these signs, if it is certain. `least`: how similar it has to be. It can be a little less if
    /// all others are far less similar, as in an old print with its own shapes.
    pub fn read(&self, m: &Margin, b: &Blob, of: &str, least: f32) -> Option<(char, f32)> {
        const BETTER: f32 = 0.05;
        const LESS: f32 = 0.12;
        const MUCH_BETTER: f32 = 0.15;
        const RATIO: std::ops::Range<f32> = 0.65..1.5;
        let own = m.picture(b);
        let like = |c: char| {
            let same = self
                .0
                .iter()
                .filter(|s| s.0 == c && RATIO.contains(&(own.ratio / s.1.ratio)));
            same.map(|s| own.likeness(&s.1)).fold(0.0, f32::max)
        };
        let mut all: Vec<(char, f32)> = of.chars().map(|c| (c, like(c))).collect();
        all.sort_by(|a, b| b.1.total_cmp(&a.1));
        let next = all.get(1).map_or(0.0, |a| a.1);
        let clear = |least: f32, better: f32| all[0].1 >= least && all[0].1 >= next + better;
        (clear(least, BETTER) || clear(least - LESS, MUCH_BETTER)).then_some(all[0])
    }
}

/// All marks for the speed on this paper. `signs` are made when they are needed first.
pub(crate) fn speeds<'a>(m: &Margin, blobs: &[Blob], signs: impl Fn() -> &'a Signs) -> Vec<Speed> {
    let equals = blobs.iter().enumerate().filter_map(|(i, a)| {
        let near = blobs[i.saturating_sub(4)..].iter().take(12);
        near.filter_map(|b| equals_sign(a, b, m.spacing)).next()
    });
    equals.filter_map(|e| speed(m, blobs, &e, &signs)).collect()
}

/// Two short lines above each other
fn equals_sign(a: &Blob, b: &Blob, s: f32) -> Option<Blob> {
    let all = a.with(*b);
    let line = |l: &Blob| {
        (0.45 * s..1.6 * s).contains(&l.width()) && l.height() < 0.35 * l.width() && l.width() > 0.85 * all.width()
    };
    let gap = b.y0 as f32 - a.y1 as f32;
    (line(a) && line(b) && gap > 0.0 && gap < 0.6 * all.width() && all.height() > 0.25 * all.width()).then_some(all)
}

fn speed<'a>(m: &Margin, blobs: &[Blob], equals: &Blob, signs: &impl Fn() -> &'a Signs) -> Option<Speed> {
    /// Largest gap between the note, the sign and the number, and between two digits
    const GAP: f32 = 1.7;
    const DIGITS: f32 = 0.45;
    /// So similar are digits, and the letters of "ca.", for which there is hardly another meaning.
    const DIGIT: f32 = 0.72;
    const ABOUT: f32 = 0.6;
    let s = m.spacing;
    let middle = (equals.y0 + equals.y1) as f32 / 2.0;
    let gap = |a: &Blob, b: &Blob| b.x0 as f32 - a.x1 as f32;
    let tall = |b: &&Blob| (0.6 * s..3.8 * s).contains(&b.height()) && b.width() < 1.8 * s;
    // The note, with its dot
    let around = |b: &&Blob| (b.y0 as f32) < middle && b.y1 as f32 > middle;
    let before = |b: &&Blob| b.x1 <= equals.x0 && gap(b, equals) < GAP * s;
    let whole = blobs.iter().copied().chain(broken(blobs, s));
    let note = whole
        .filter(|b| tall(&b) && around(&b) && before(&b))
        .max_by_key(|b| (b.x1, b.y1 - b.y0))?;
    let note = &note;
    let (sign, foot) = beat(m, note)?;
    let is_dot = |b: &&Blob| {
        let (size, y) = (b.width().max(b.height()), (b.y0 + b.y1) as f32 / 2.0);
        let within = b.x0 >= note.x1 && b.x1 <= equals.x0 && y > foot.y0 as f32 && y < foot.y1 as f32 + 0.1 * s;
        within && (0.12 * s..0.6 * s).contains(&size)
    };
    let dots = blobs.iter().filter(is_dot).count();
    if dots > 1 {
        return None;
    }
    // The number, from left to right
    let mut line: Vec<&Blob> = blobs
        .iter()
        .filter(|b| b.x0 >= equals.x1 && gap(equals, b) < 12.0 * s)
        .filter(|b| b.y1 as f32 > equals.y0 as f32 - 0.3 * s && (b.y0 as f32) < equals.y1 as f32 + 0.8 * s)
        .filter(|b| b.width().max(b.height()) > 0.12 * s)
        .collect();
    line.sort_by_key(|b| b.x0);
    let mut end = *equals;
    line.retain(|b| {
        let near = gap(&end, b) < GAP * s;
        end = if near { end.with(**b) } else { end };
        near
    });
    let line: Vec<Blob> = line.into_iter().flat_map(|b| digits(m, b)).collect();
    let line: Vec<&Blob> = line.iter().collect();
    let height = line.iter().copied().filter(tall).filter(around).map(|b| b.height());
    let height = height.fold(0.0, f32::max);
    let mut k = 0;
    let mut about = "";
    // "ca." or "c."
    let small = |b: &Blob| b.height() < 0.8 * height && b.height() > 0.4 * height;
    let is_period =
        |b: &Blob| b.height() < 0.35 * height && b.width() < 0.35 * height && b.y1 as f32 > equals.y1 as f32;
    if line.first().is_some_and(|b| small(b)) {
        let letters = line.iter().take_while(|b| small(b)).count();
        let read: Option<String> = line[..letters]
            .iter()
            .map(|b| signs().read(m, b, "ac", ABOUT).map(|r| r.0))
            .collect();
        about = match read?.as_str() {
            "ca" => "ca. ",
            "c" => "c. ",
            _ => return None,
        };
        if !line.get(letters).is_some_and(|b| is_period(b)) {
            return None;
        }
        k = letters + 1;
    }
    let mut number = String::new();
    let mut score = 1.0f32;
    let mut all = note.with(*equals);
    let mut values: Vec<u32> = Vec::new();
    loop {
        let digits = line[k..].iter().enumerate().take_while(|(i, b)| {
            let near = *i == 0 || gap(line[k + i - 1], b) < DIGITS * s;
            let first = line[k];
            let level = (b.y1 as f32 - first.y1 as f32).abs() < 0.2 * first.height();
            near && level && tall(b) && (b.height() - first.height()).abs() < 0.2 * first.height()
        });
        let mut value = String::new();
        for (_, b) in digits {
            match signs().read(m, b, "0123456789", DIGIT) {
                Some((c, like)) => (value.push(c), score = score.min(like)),
                None => break,
            };
            all = all.with(**b);
        }
        k += value.len();
        values.push(value.parse().ok().filter(|v| (20..=320).contains(v))?);
        number.push_str(&value);
        // "72-76"
        let is_dash = |b: &Blob| b.height() < 0.3 * height && (0.2 * s..1.2 * s).contains(&b.width());
        let centered = |b: &Blob| b.y1 as f32 <= all.y1 as f32 - 0.2 * height;
        if values.len() == 1 && line.get(k).is_some_and(|b| is_dash(b) && centered(b)) && line.len() > k + 1 {
            number.push('-');
            k += 1;
        } else {
            break;
        }
    }
    if values.windows(2).any(|v| v[0] >= v[1]) {
        return None;
    }
    // Only a bracket or a period can follow, not another digit.
    let is_bracket = |b: &Blob| b.height() > 0.9 * height && b.width() < 0.45 * b.height() && around(&b);
    let opens = |b: &&Blob| is_bracket(b) && b.x1 <= note.x0 + 1 && gap(b, note) < GAP * s;
    let open = blobs.iter().filter(opens).max_by_key(|b| b.x1);
    let last = Blob { x0: all.x0, ..all };
    let mut brackets = false;
    match (line.get(k), open) {
        (Some(b), Some(open)) if is_bracket(b) && gap(&last, b) < s => {
            brackets = true;
            all = all.with(**b).with(*open);
        }
        (Some(b), _) if gap(&last, b) < 0.7 * s && !is_period(b) => return None,
        _ => {}
    }
    let dot = if dots > 0 { "." } else { "" };
    let text = format!("{sign}{dot} = {about}{number}");
    Some(Speed {
        text: if brackets { format!("({text})") } else { text },
        all,
        score,
    })
}

/// Two digits that touch each other in a small or coarse print
fn digits(m: &Margin, b: &Blob) -> Vec<Blob> {
    /// Width of two digits compared with their height
    const TWO: std::ops::Range<f32> = 1.1..1.8;
    if !TWO.contains(&(b.width() / b.height())) || b.height() < 0.6 * m.spacing {
        return vec![*b];
    }
    // Between them is the least ink.
    let ink = |x: usize| (b.y0..b.y1).map(|y| m.at(x as i32, y as i32)).sum::<f32>();
    let within = b.x0 + (0.35 * b.width()) as usize..b.x0 + (0.65 * b.width()) as usize + 1;
    let Some(x) = within.min_by(|&a, &c| ink(a).total_cmp(&ink(c))) else {
        return vec![*b];
    };
    let half = |x0: usize, x1: usize| m.blobs_in(Blob { x0, x1, ..*b }).into_iter().reduce(Blob::with);
    match (half(b.x0, x), half(x + 1, b.x1)) {
        (Some(first), Some(second)) => vec![first, second],
        _ => vec![*b],
    }
}

/// Notes whose stem is not connected with the head in a bad print
fn broken(blobs: &[Blob], s: f32) -> Vec<Blob> {
    const GAP: f32 = 0.35;
    const STEM: f32 = 0.35;
    let mut out = Vec::new();
    for stem in blobs.iter().filter(|b| b.width() < STEM * s && b.height() > 0.5 * s) {
        let is_head = |b: &&Blob| {
            let round = b.width() / b.height();
            let gap = b.y0 as f32 - stem.y1 as f32;
            let right = (stem.x0 + stem.x1) as f32 / 2.0 - b.x0 as f32;
            (0.5 * s..1.6 * s).contains(&b.width())
                && (0.7..2.0).contains(&round)
                && (0.0..GAP * s).contains(&gap)
                && (0.7..1.15).contains(&(right / b.width()))
        };
        out.extend(blobs.iter().filter(is_head).map(|b| b.with(*stem)));
    }
    out
}

/// The value of a small note whose stem goes up, and the box of its head.
fn beat(m: &Margin, note: &Blob) -> Option<(char, Blob)> {
    let (w, h) = (note.width(), note.height());
    if !(1.6..4.5).contains(&(h / w)) {
        return None;
    }
    // Ink of a row: its first and last column
    let row = |y: usize| {
        let ink = |x: &usize| m.at(*x as i32, y as i32) >= INK;
        Some(((note.x0..note.x1).find(ink)?, (note.x0..note.x1).rfind(ink)? + 1))
    };
    // The stem alone, at the right side. A flag would be wider. In a bad print, some rows are empty.
    let is_stem = |y: usize| {
        row(y).is_none_or(|(a, b)| (b - a) as f32 <= (0.4 * w).max(3.0) && a as f32 > note.x0 as f32 + 0.45 * w)
    };
    let from = note.y0 + 1;
    let to = note.y0 + (0.5 * h) as usize;
    if !(from..to).all(is_stem) {
        return None;
    }
    let y0 = (to..note.y1).find(|&y| !is_stem(y))?;
    let head = Blob { y0, ..*note };
    let round = head.height() / w;
    let wide = (y0..note.y1).filter_map(row).map(|(a, b)| b - a).max()? as f32;
    if !(0.5..1.2).contains(&round) || wide < 0.8 * w {
        return None;
    }
    // Ink in the middle of the head
    let (x, y) = (note.x0 as f32 + 0.45 * w, (head.y0 + head.y1) as f32 / 2.0);
    let reach = (0.15 * w).max(1.0) as i32;
    let spots = (-reach..=reach).flat_map(|v| (-reach..=reach).map(move |u| (u, v)));
    let ink: Vec<f32> = spots.map(|(u, v)| m.at(x as i32 + u, y as i32 + v)).collect();
    let mean = ink.iter().sum::<f32>() / ink.len() as f32;
    match mean {
        0.7.. => Some(('♩', head)),
        _ if mean < 0.4 => Some(('\u{1D15E}', head)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPACING: i32 = 12;
    const BASELINE: i32 = 40;

    /// Paper with a note, an equals sign and text. `head`: ink in its middle, `flag`: at its stem
    fn print(font: usize, head: f32, flag: bool, dot: bool, text: &str) -> Margin {
        let (width, height) = (400, 60);
        let mut ink = vec![0.0f32; width * height];
        let mut fill = |x: std::ops::Range<i32>, y: std::ops::Range<i32>, v: f32| {
            for y in y {
                x.clone().for_each(|x| ink[y as usize * width + x as usize] = v);
            }
        };
        fill(20..32, BASELINE - 9..BASELINE, 1.0);
        fill(22..29, BASELINE - 7..BASELINE - 2, head);
        fill(30..32, BASELINE - 32..BASELINE, 1.0);
        if flag {
            fill(32..38, BASELINE - 32..BASELINE - 26, 1.0);
        }
        if dot {
            fill(36..39, BASELINE - 6..BASELINE - 3, 1.0);
        }
        for y in [10, 5] {
            fill(46..56, BASELINE - y..BASELINE - y + 2, 1.0);
        }
        let letters: &Vec<Letter> = &fonts()[font];
        let mut x = 64;
        for c in text.chars() {
            let Some(l) = letters.iter().find(|l| l.char == c) else {
                x += SPACING / 2;
                continue;
            };
            for (i, v) in l.ink.iter().enumerate() {
                let y = BASELINE - l.top + (i / l.width) as i32;
                ink[y as usize * width + x as usize + i % l.width] = *v;
            }
            x += l.width as i32 + 1;
        }
        Margin {
            staff: 0,
            top: 0.0,
            width,
            height,
            ink,
            spacing: SPACING as f32,
            is_cut: false,
        }
    }

    fn read(m: &Margin) -> Vec<String> {
        let signs = Signs::new();
        let all = speeds(m, &m.blobs(), || &signs);
        all.into_iter().map(|s| s.text).collect()
    }

    #[test]
    fn reads_the_speed() {
        assert_eq!(read(&print(0, 1.0, false, false, "112")), ["♩ = 112"]);
        assert_eq!(read(&print(0, 1.0, false, true, "48")), ["♩. = 48"]);
        assert_eq!(read(&print(0, 0.0, false, false, "60")), ["\u{1D15E} = 60"]);
    }

    #[test]
    fn reads_a_broken_note() {
        let mut m = print(0, 1.0, false, false, "72");
        for y in BASELINE - 12..BASELINE - 9 {
            (20..32).for_each(|x| m.ink[(y * 400 + x) as usize] = 0.0);
        }
        assert_eq!(m.blobs().iter().filter(|b| b.x1 <= 32).count(), 2);
        assert_eq!(read(&m), ["♩ = 72"]);
    }

    #[test]
    fn reads_digits_that_touch() {
        let mut m = print(0, 1.0, false, false, "96");
        let number: Vec<Blob> = m.blobs().into_iter().filter(|b| b.x0 >= 60).collect();
        assert_eq!(number.len(), 2);
        let row = (BASELINE - 3) as usize * m.width;
        (number[0].x1 - 2..number[1].x0 + 2).for_each(|x| m.ink[row + x] = 1.0);
        assert_eq!(m.blobs().iter().filter(|b| b.x0 >= 60).count(), 1);
        assert_eq!(read(&m), ["♩ = 96"]);
    }

    #[test]
    fn reads_an_approximate_speed() {
        // Some fonts have letters that fall apart in this size. Then nothing is read, but nothing wrong either.
        let all = (0..fonts().len()).map(|font| read(&print(font, 1.0, false, false, "ca. 72")));
        let all: Vec<String> = all.flatten().collect();
        assert!(!all.is_empty() && all.iter().all(|t| t == "♩ = ca. 72"), "{all:?}");
    }

    #[test]
    fn leaves_out_what_is_not_certain() {
        // A flag, and texts that are no usual speed
        assert!(read(&print(0, 1.0, true, false, "60")).is_empty());
        for text in ["", "7", "960", "60b", "cm 60", "so"] {
            assert!(read(&print(0, 1.0, false, false, text)).is_empty(), "{text}");
        }
    }
}

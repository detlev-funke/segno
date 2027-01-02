//! Chord symbols above the systems and the staves of a piano, such as `Am7`, `F♯m`, `C/E` or `G(sus4)`.
//!
//! Connected ink with small gaps is a candidate. It is read with the shapes of some free fonts, but only as something
//! that a chord symbol can be: a root, an accidental, one of the usual endings and a bass note. What contains any other
//! ink is not a chord symbol.

use crate::glyphs::{FLAT, SHARP};
use crate::letters::{HALO, Letter, Line, X_HEIGHT, chord_fonts, old_italic, printed, prose_fonts, shared, stretched};
use crate::lyrics::{Piece, Strip, darken};
use crate::staff::LINES;
use crate::symbols::CleanStaff;
use crate::systems::System;
use image::GrayImage;
use serde::{Deserialize, Serialize};

/// Chord symbol with the center and half the size of its box on the page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChordSymbol {
    /// The staff below it.
    pub staff: usize,
    /// As printed, but with `♯` and `♭`.
    pub text: String,
    /// Left edge
    pub left: f32,
    pub x: f32,
    pub y: f32,
    pub half_width: f32,
    pub half_height: f32,
    /// Confidence, 0..1
    pub score: f32,
    /// Set by hand: where it belongs, as a place on the middle line of the staff
    pub on: Option<f32>,
    /// Not in the image
    pub added: bool,
}

/// Note that is added to a chord, changed or missing in it: `add`, `alter` or `subtract`, degree and semitones.
pub type Degree = (&'static str, u32, i32);

/// Meaning of a chord symbol.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Harmony {
    /// Letter `A` to `G` and semitones, in the English and international notation.
    pub root: (char, i32),
    /// Name in MusicXML
    pub kind: &'static str,
    /// The printed ending, with an `m` for a small root.
    pub ending: String,
    /// What is different from the kind
    pub degrees: Vec<Degree>,
    pub bass: Option<(char, i32)>,
}

/// The endings with their meaning in MusicXML and their price, the usual ones first.
#[rustfmt::skip]
const ENDINGS: [(&str, &str, &[Degree], f32); 76] = [
    ("", "major", &[], 0.0),
    ("m", "minor", &[], 0.0),
    ("7", "dominant", &[], 0.0),
    ("m7", "minor-seventh", &[], 0.0),
    ("maj7", "major-seventh", &[], 0.0),
    ("6", "major-sixth", &[], 0.5),
    ("m6", "minor-sixth", &[], 0.5),
    ("9", "dominant-ninth", &[], 0.5),
    ("m9", "minor-ninth", &[], 0.5),
    ("sus4", "suspended-fourth", &[], 0.0),
    ("sus2", "suspended-second", &[], 0.0),
    ("(sus4)", "suspended-fourth", &[], 0.0),
    ("(sus2)", "suspended-second", &[], 0.0),
    ("7sus4", "suspended-fourth", &[("add", 7, -1)], 0.5),
    ("7(sus4)", "suspended-fourth", &[("add", 7, -1)], 0.5),
    ("msus4", "suspended-fourth", &[], 1.0),
    ("msus2", "suspended-second", &[], 1.0),
    ("m(sus4)", "suspended-fourth", &[], 0.0),
    ("m(sus2)", "suspended-second", &[], 0.0),
    ("m7(sus4)", "suspended-fourth", &[("add", 7, -1)], 1.0),
    ("add9", "major", &[("add", 9, 0)], 0.0),
    ("add2", "major", &[("add", 2, 0)], 0.5),
    ("(add9)", "major", &[("add", 9, 0)], 0.0),
    ("(add2)", "major", &[("add", 2, 0)], 0.5),
    ("madd9", "minor", &[("add", 9, 0)], 0.5),
    ("m(add9)", "minor", &[("add", 9, 0)], 0.5),
    ("°", "diminished", &[], 0.5),
    ("°7", "diminished-seventh", &[], 0.5),
    ("dim", "diminished", &[], 1.0),
    ("dim7", "diminished-seventh", &[], 1.0),
    ("ø", "half-diminished", &[], 2.0),
    ("ø7", "half-diminished", &[], 2.0),
    ("m7♭5", "half-diminished", &[], 0.5),
    ("m7(♭5)", "half-diminished", &[], 0.5),
    ("+", "augmented", &[], 1.0),
    ("+7", "augmented-seventh", &[], 1.0),
    ("7+", "augmented-seventh", &[], 1.0),
    ("aug", "augmented", &[], 2.0),
    ("aug7", "augmented-seventh", &[], 2.0),
    ("maj", "major", &[], 1.0),
    ("maj9", "major-ninth", &[], 0.5),
    ("j7", "major-seventh", &[], 1.0),
    ("M7", "major-seventh", &[], 1.0),
    ("(maj7)", "major-seventh", &[], 0.0),
    ("mmaj7", "major-minor", &[], 0.5),
    ("m(maj7)", "major-minor", &[], 0.0),
    ("5", "power", &[], 1.0),
    ("4", "suspended-fourth", &[], 1.0),
    ("2", "suspended-second", &[], 1.0),
    ("4–3", "suspended-fourth", &[], 0.5),
    ("9–8", "major", &[("add", 9, 0)], 0.5),
    ("sus", "suspended-fourth", &[], 2.0),
    ("11", "dominant-11th", &[], 1.0),
    ("m11", "minor-11th", &[], 1.0),
    ("13", "dominant-13th", &[], 1.0),
    ("m13", "minor-13th", &[], 1.0),
    ("6/9", "major-sixth", &[("add", 9, 0)], 1.0),
    ("69", "major-sixth", &[("add", 9, 0)], 1.0),
    ("7♭9", "dominant", &[("add", 9, -1)], 0.5),
    ("7(♭9)", "dominant", &[("add", 9, -1)], 0.5),
    ("7♯9", "dominant", &[("add", 9, 1)], 0.5),
    ("7♭5", "dominant", &[("alter", 5, -1)], 0.5),
    ("7♯5", "augmented-seventh", &[], 0.5),
    ("7(♯9)", "dominant", &[("add", 9, 1)], 0.5),
    ("7(♭5)", "dominant", &[("alter", 5, -1)], 0.5),
    ("7(♯5)", "augmented-seventh", &[], 0.5),
    ("sus9", "suspended-fourth", &[("add", 7, -1), ("add", 9, 0)], 0.5),
    ("7sus", "suspended-fourth", &[("add", 7, -1)], 1.0),
    ("9sus", "suspended-fourth", &[("add", 7, -1), ("add", 9, 0)], 1.0),
    ("9sus4", "suspended-fourth", &[("add", 7, -1), ("add", 9, 0)], 0.5),
    ("(add4)", "major", &[("add", 4, 0)], 0.5),
    ("m7(add4)", "minor-seventh", &[("add", 4, 0)], 0.5),
    ("(no3)", "major", &[("subtract", 3, 0)], 0.5),
    ("(no3rd)", "major", &[("subtract", 3, 0)], 0.5),
    ("maj7(no3)", "major-seventh", &[("subtract", 3, 0)], 0.5),
    ("maj7(no3rd)", "major-seventh", &[("subtract", 3, 0)], 0.5),
];

impl ChordSymbol {
    pub(crate) fn contains(&self, x: f32, y: f32) -> bool {
        (x - self.x).abs() <= self.half_width && (y - self.y).abs() <= self.half_height
    }
}

/// Is the first letter of this symbol a capital one?
fn is_large(text: &str) -> bool {
    text.trim_start_matches('(').starts_with(char::is_uppercase)
}

/// Text of a chord symbol as it is printed, from one that was typed, such as `Bb7` or `F#m7b5`. A text that is no chord
/// symbol stays as it is.
pub fn typed_chord(typed: &str) -> String {
    let text = typed.trim();
    let mut out = String::new();
    for c in text.chars() {
        // Is it the letter of a note and not a sign?
        let is_note = out.is_empty() || out == "(" || out.ends_with('/');
        match c {
            '#' => out.push('♯'),
            'b' if !is_note => out.push('♭'),
            ' ' => {}
            '-' if out.ends_with(|c: char| c.is_ascii_digit()) => out.push('–'),
            c => out.push(c),
        }
    }
    if parts(&out).is_some() { out } else { text.to_string() }
}

/// Divides the text of a chord symbol into root, ending and bass.
fn parts(text: &str) -> Option<(&str, &str, Option<&str>)> {
    let whole = text.strip_prefix('(').and_then(|t| t.strip_suffix(')'));
    let text = whole.unwrap_or(text);
    // The first letter and the accidental
    let note = |t: &str| -> Option<usize> {
        let first = t.chars().next().filter(|c| "ABCDEFGHabcdefgh".contains(*c))?;
        let sign = t[1..].chars().next().filter(|c| "♯♭".contains(*c));
        Some(first.len_utf8() + sign.map_or(0, char::len_utf8))
    };
    let (root, rest) = text.split_at(note(text)?);
    let known = |e: &str| ENDINGS.iter().any(|(own, ..)| *own == e);
    if known(rest) {
        return Some((root, rest, None));
    }
    let (ending, bass) = rest.rsplit_once('/')?;
    (known(ending) && note(bass) == Some(bass.len())).then_some((root, ending, Some(bass)))
}

/// Do the symbols of a page use the German names of the notes? There, H is a semitone below C, and B is B flat.
/// Small letters for minor chords are only usual with them.
pub fn is_german(symbols: &[ChordSymbol]) -> bool {
    let all = symbols.iter().filter_map(|c| parts(&c.text));
    let mut notes = all.flat_map(|(root, _, bass)| [root, bass.unwrap_or(root)]);
    notes.any(|n| n.starts_with(['H', 'h', 'a', 'b', 'c', 'd', 'e', 'f', 'g']))
}

/// What a chord symbol means.
pub fn harmony(text: &str, german: bool) -> Option<Harmony> {
    let (root, ending, bass) = parts(text)?;
    let note = |t: &str| {
        let letter = t.chars().next()?.to_ascii_uppercase();
        let alter = i32::from(t.ends_with('♯')) - i32::from(t.ends_with('♭'));
        Some(match letter {
            'H' => ('B', alter),
            'B' if german && alter == 0 => ('B', -1),
            c => (c, alter),
        })
    };
    let (_, kind, degrees, _) = ENDINGS.iter().find(|(own, ..)| *own == ending)?;
    let small = root.starts_with(|c: char| c.is_lowercase());
    let kind = match *kind {
        "major" if small => "minor",
        "dominant" if small => "minor-seventh",
        "major-sixth" if small => "minor-sixth",
        "dominant-ninth" if small => "minor-ninth",
        "major-seventh" if small => "major-minor",
        kind => kind,
    };
    let ending = if small && !ending.starts_with('m') {
        format!("m{ending}")
    } else {
        ending.into()
    };
    Some(Harmony {
        root: note(root)?,
        kind,
        ending,
        degrees: degrees.to_vec(),
        bass: bass.and_then(note),
    })
}

/// Size compared with the root and height of the baseline, as a share of the height of the root.
const STYLES: [(f32, f32); 10] = [
    (1.0, 0.0),
    (0.85, 0.0),
    (0.9, 0.2),
    (0.74, 0.4),
    (0.62, 0.5),
    (0.62, 0.65),
    (0.52, 0.6),
    (0.52, 0.75),
    (0.72, 0.03),
    (0.82, 0.6),
];
/// The first ones are on the baseline.
const ON_BASELINE: usize = 2;
/// The same for sharps and flats, which are often from another font.
const SIGNS: [(f32, f32); 15] = [
    (1.0, 0.0),
    (1.35, -0.15),
    (1.3, 0.2),
    (1.1, 0.4),
    (0.8, 0.3),
    (0.75, 0.5),
    (0.65, 0.5),
    (0.6, 0.65),
    (0.85, 0.65),
    (0.95, 0.85),
    (1.3, 0.0),
    (1.4, -0.4),
    (1.9, -0.5),
    (2.0, -0.6),
    (1.7, -0.15),
];

/// The same for the ring of diminished chords.
const RINGS: [(f32, f32); 4] = [(0.36, 0.64), (0.45, 0.58), (0.58, 0.42), (0.52, 0.3)];

/// Height of the dash between raised digits
const DASHES: [(f32, f32); 3] = [(1.0, 0.65), (1.0, 0.8), (1.0, 0.95)];

/// So many columns can belong to two letters, for example to a D and an m.
const OVERLAP: usize = 10;
/// The same beside a raised sharp, which can stand above a small letter
const ABOVE: usize = 18;

/// The same for slashes, which do not reach below the baseline in every font
const SLASHES: [(f32, f32); 2] = [(1.0, 0.0), (0.78, 0.15)];
/// They are also so much wider.
const SLOPES: [f32; 2] = [1.35, 1.7];

/// Every letter has to explain so much ink. The sign of typewriters is rare.
const PRICE: f32 = 1.5;
const TYPEWRITER: f32 = 6.0;
const SIGN: f32 = 3.0;
/// Price of a c as a root. Without a comparison, a C looks the same.
const SMALL: f32 = 4.0;

/// Letter in one of the [`STYLES`], prepared for reading.
struct Shape {
    char: char,
    /// It has to explain so much ink.
    price: f32,
    style: usize,
    letter: Letter,
    energy: f32,
}

/// How the symbols of a page are printed.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Print {
    font: usize,
    width: f32,
    /// See [`printed`].
    edge: f32,
    bold: f32,
    /// Height of the roots in the strips.
    height: f32,
}

struct Alphabet {
    shapes: Vec<Shape>,
    /// The same as they are in the font
    font: Vec<Letter>,
    /// See [`shared`]; `NAN` if not known yet.
    shared: Vec<f32>,
    /// Height of the capital letters in pixels.
    capital: f32,
    grammar: Vec<State>,
}

/// Letter within a chord symbol.
struct State {
    /// The same letter in different styles.
    shapes: Vec<usize>,
    /// The letters that can be before it.
    after: Vec<usize>,
    first: bool,
    /// Price for ending there.
    last: Option<f32>,
    /// Belongs to the ending, where small letters are not followed by large ones.
    ending: bool,
}

fn price(char: char) -> f32 {
    match char {
        '#' => TYPEWRITER,
        '♯' | '♭' | '–' => SIGN,
        _ => PRICE,
    }
}

/// Price of a note that nearly always has another name, such as E sharp
const RARE: f32 = 2.0;

fn is_rare(letter: char, sign: char) -> bool {
    match sign {
        '♯' => "EBH".contains(letter.to_ascii_uppercase()),
        '♭' => "CFH".contains(letter.to_ascii_uppercase()),
        _ => false,
    }
}

/// Ring as high as a capital letter.
fn ring(capital: f32) -> Letter {
    const SIZE: usize = 60;
    const STROKE: f32 = 9.0;
    let radius = SIZE as f32 / 2.0;
    let pixel = |i: usize| {
        let (x, y) = ((i % SIZE) as f32 + 0.5 - radius, (i / SIZE) as f32 + 0.5 - radius);
        let distance = x.hypot(y);
        if (radius - STROKE..radius).contains(&distance) {
            1.0
        } else {
            0.0
        }
    };
    let big = Letter::new('°', SIZE as i32, SIZE, (0..SIZE * SIZE).map(pixel).collect());
    big.resized(capital / SIZE as f32, 0.0)
}

/// Dash as in "4–3", on the baseline
fn dash(capital: f32) -> Letter {
    const SIZE: (usize, usize) = (60, 9);
    const WIDTH: f32 = 0.6;
    let big = Letter::new('–', SIZE.1 as i32, SIZE.0, vec![1.0; SIZE.0 * SIZE.1]);
    big.resized(WIDTH * capital / SIZE.0 as f32, 0.0)
}

/// Font with thin lines, see [`chord_fonts`].
const THIN_FONT: usize = 2;

/// The fonts of chord symbols with the letters that only "no3rd" needs, and italics
fn symbol_fonts() -> Vec<Vec<Letter>> {
    /// Fonts of [`prose_fonts`] that look like those of [`chord_fonts`]
    const LIKE: [usize; 7] = [2, 1, 4, 10, 10, 5, 6];
    const MORE: &str = "nor";
    const ITALICS: [usize; 2] = [3, 9];
    /// No letter for a chord symbol
    const OTHERS: &str = "ijklpqtvwxyzäöüßÄÖÜéèàçñ.,;:!?’„“”–-&©*";
    let prose = prose_fonts();
    let mut out = chord_fonts();
    for (own, like) in out.iter_mut().zip(LIKE) {
        own.extend(prose[like].iter().filter(|l| MORE.contains(l.char)).cloned());
    }
    let used = |l: &&Letter| l.char == 'j' || !OTHERS.contains(l.char) && !('I'..='Z').contains(&l.char);
    out.extend(ITALICS.map(|i| prose[i].iter().filter(used).cloned().collect()));
    out.push(old_italic().iter().filter(used).cloned().collect());
    out
}

/// Bitmap of an accidental from the music font as a letter as high as a capital one.
fn sign(char: char, rows: &[&str], capital: f32) -> Letter {
    let pixel = |c: u8| if c == b'#' { 1.0 } else { 0.0 };
    let big = Letter::new(
        char,
        rows.len() as i32,
        rows[0].len(),
        rows.iter().flat_map(|r| r.bytes().map(pixel)).collect(),
    );
    big.resized(capital / rows.len() as f32, 0.0)
}

/// Height of the capital letters of a font
fn capital_height(font: &[Letter]) -> f32 {
    let like = font.iter().find(|l| l.char == 'E');
    like.map_or(X_HEIGHT * 1.4, |l| l.top as f32)
}

impl Alphabet {
    fn new(fonts: &[Vec<Letter>], print: &Print) -> Alphabet {
        let letters = &fonts[print.font];
        let capital = capital_height(letters);
        let mut plain = stretched(letters, print.width);
        let sharp = sign('♯', &SHARP.1, capital);
        plain.extend([1.0, 0.8, 1.4, 1.9].map(|width| sharp.stretched(width)));
        let flat = sign('♭', &FLAT.1, capital);
        // It is wider in text fonts than in music fonts.
        plain.extend([1.0, 1.3].map(|width| flat.stretched(width)));
        plain.retain(|l| !"°–".contains(l.char));
        // Its slope is different in each font.
        let slashes = plain.iter().filter(|l| l.char == '/');
        let slashes: Vec<Letter> = slashes.flat_map(|l| SLOPES.map(|k| l.stretched(k))).collect();
        plain.extend(slashes);
        // Bold letters can have thin parentheses.
        let thin = fonts[THIN_FONT]
            .iter()
            .filter(|l| print.font != THIN_FONT && "()".contains(l.char));
        plain.extend(thin.cloned());
        plain.push(ring(capital));
        plain.push(dash(capital));
        let mut shapes = Vec::new();
        for l in &plain {
            let styles = match l.char {
                '♯' | '♭' | '#' => &SIGNS[..],
                '°' => &RINGS[..],
                '–' => &DASHES[..],
                '/' => &SLASHES[..],
                'A'..='H' => &STYLES[..ON_BASELINE],
                _ => &STYLES[..],
            };
            for (style, (size, raised)) in styles.iter().enumerate() {
                let small = l.resized(*size, raised * capital);
                let letter = printed(&[small], print.edge, print.bold).remove(0);
                let energy = letter.energy();
                shapes.push(Shape {
                    char: if l.char == '#' { '♯' } else { l.char },
                    price: price(l.char),
                    style,
                    letter,
                    energy,
                });
            }
        }
        let n = shapes.len();
        Alphabet {
            grammar: grammar(&shapes),
            font: shapes.iter().map(|s| s.letter.clone()).collect(),
            shapes,
            shared: vec![f32::NAN; n * n * ABOVE],
            capital,
        }
    }

    /// The same letters with the shapes that they have on the page, as far as they were read often enough.
    fn adapted(self, read: &[Reading]) -> Alphabet {
        /// Weight of the shape from the font compared to one letter of the page.
        const FONT: f32 = 1.5;
        const MIN_COUNT: usize = 2;
        const MIN_COMMON: f32 = 0.5;
        /// Only letters that are about as wide are compared.
        const NEAR: usize = 5;
        /// Two letters are as different as in the font, at least so much of it.
        const SAME: f32 = 0.5;
        let mut samples: Vec<Vec<Vec<f32>>> = vec![Vec::new(); self.shapes.len()];
        for r in read {
            // The darkest ink that the other letters have at a pixel
            let others = |shape: usize, x: usize, y: usize| {
                let others = r.hits.iter().filter(|o| o.shape != shape);
                let one = |o: &Hit| {
                    let l = &self.shapes[o.shape].letter;
                    let row = y as i32 - (r.line.baseline + o.dy - l.top);
                    let column = x.checked_sub(o.x).filter(|c| *c < l.width);
                    let row = usize::try_from(row).ok().filter(|row| *row < l.height);
                    row.zip(column).map_or(0.0, |(y, x)| l.ink[y * l.width + x])
                };
                others.map(one).fold(0.0, f32::max)
            };
            for &Hit { shape, x, dy } in &r.hits {
                let l = &self.shapes[shape].letter;
                let at = |i: usize| {
                    let y = r.line.baseline + dy - l.top + (i / l.width) as i32;
                    let row = usize::try_from(y).ok().filter(|&y| y < r.line.height);
                    row.map_or(0.0, |y| {
                        let x = x + i % l.width;
                        let own = l.ink[i];
                        if others(shape, x, y) > own.max(0.0) {
                            // That says nothing about this letter.
                            own
                        } else {
                            r.line.ink[y * r.line.width + x]
                        }
                    })
                };
                let own: Vec<f32> = (0..l.ink.len()).map(at).collect();
                // Wrong letters say nothing about the shape.
                let sample = Letter { ink: own, ..l.clone() };
                // The rivals fit best at another place.
                let similar = |i: usize| {
                    let shifted = |dx: i32| similarity(&moved(&self.font[i], dx), &sample);
                    [-1, 0, 1].map(shifted).into_iter().fold(0.0, f32::max)
                };
                let mine = similar(shape);
                let char = self.shapes[shape].char;
                let rival = |o: &Shape| o.char != char && o.letter.width.abs_diff(l.width) <= NEAR;
                let mut rivals = (0..self.shapes.len()).filter(|&i| rival(&self.shapes[i]));
                if mine > MIN_COMMON && rivals.all(|i| similar(i) < mine) {
                    samples[shape].push(sample.ink);
                }
            }
        }
        let median = |(l, own): (&Letter, &Vec<Vec<f32>>)| {
            let pixel = |i: usize| {
                let mut all: Vec<f32> = own.iter().map(|o| o[i]).collect();
                all.sort_by(f32::total_cmp);
                (all[all.len() / 2] + all[(all.len() - 1) / 2]) / 2.0
            };
            (own.len() >= MIN_COUNT).then(|| Letter {
                ink: (0..l.ink.len()).map(pixel).collect(),
                ..l.clone()
            })
        };
        let mut medians: Vec<Option<Letter>> = self.font.iter().zip(&samples).map(median).collect();
        // The same print read as two different letters: only the more similar one is right.
        let mut wrong = Vec::new();
        for (a, p) in medians.iter().enumerate() {
            for (b, q) in medians.iter().enumerate().skip(a + 1) {
                let (s, t) = (&self.shapes[a], &self.shapes[b]);
                let (Some(p), Some(q)) = (p, q) else { continue };
                if s.style == t.style && s.char != t.char && alike(s.char, t.char) {
                    let printed = 1.0 - similarity(p, q);
                    if printed < SAME * (1.0 - similarity(&self.font[a], &self.font[b])) {
                        let fit = |i: usize, m: &Letter| similarity(m, &self.font[i]) * samples[i].len() as f32;
                        wrong.push(if fit(a, p) < fit(b, q) { a } else { b });
                    }
                }
            }
        }
        wrong.into_iter().for_each(|i| medians[i] = None);
        let adapt = |((shape, own), m): ((Shape, &Vec<Vec<f32>>), &Option<Letter>)| {
            let Some(m) = m else { return shape };
            let n = own.len() as f32;
            let mix = |(m, l): (&f32, &f32)| (n * m + FONT * l) / (n + FONT);
            let letter = Letter {
                ink: m.ink.iter().zip(&shape.letter.ink).map(mix).collect(),
                ..shape.letter
            };
            Shape {
                energy: letter.energy(),
                letter,
                ..shape
            }
        };
        Alphabet {
            shapes: self.shapes.into_iter().zip(&samples).zip(&medians).map(adapt).collect(),
            shared: vec![f32::NAN; self.shared.len()],
            ..self
        }
    }

    fn shared(&mut self, a: usize, b: usize, overlap: usize) -> f32 {
        let n = self.shapes.len();
        let known = &mut self.shared[(a * n + b) * ABOVE + overlap - 1];
        if known.is_nan() {
            let (one, other) = (&self.shapes[a].letter, &self.shapes[b].letter);
            *known = shared(one, other, overlap);
            let below = matches!(self.shapes[a].char, '♯' | '♭') && self.shapes[b].char.is_ascii_lowercase();
            if known.is_infinite() && below && stacked(one, other, overlap) {
                *known = 0.0;
            }
        }
        *known
    }
}

/// Is one of the letters above the other, if the second one begins `overlap` columns before the end of the first one?
fn stacked(a: &Letter, b: &Letter, overlap: usize) -> bool {
    /// Share of the ink that they can have in common
    const SHARED: f32 = 0.04;
    let mut sum = 0.0;
    for y in (a.top - a.height as i32).max(b.top - b.height as i32)..a.top.min(b.top) {
        let row = |l: &Letter| (l.top - 1 - y) as usize * l.width;
        let first = a.ink[row(a)..][..a.width].iter().skip(a.width.saturating_sub(overlap));
        sum += first.zip(&b.ink[row(b)..][..b.width]).map(|(p, q)| p * q).sum::<f32>();
    }
    sum < SHARED * a.energy().min(b.energy())
}

/// Can one of them stand instead of the other?
fn alike(a: char, b: char) -> bool {
    let class = |c: char| match c {
        'A'..='H' => 0,
        '0'..='9' | '°' | '+' | 'ø' => 1,
        '♯' | '♭' => 2,
        _ => 3,
    };
    class(a) == class(b)
}

/// The letter some pixels further to the right.
fn moved(l: &Letter, dx: i32) -> Letter {
    let from = |x: usize| usize::try_from(x as i32 - dx).ok().filter(|&x| x < l.width);
    let pixel = |i: usize| from(i % l.width).map_or(0.0, |x| l.ink[i / l.width * l.width + x]);
    Letter {
        ink: (0..l.ink.len()).map(pixel).collect(),
        ..l.clone()
    }
}

/// How much two letters with the same left edge have in common, 1 = the same shape.
fn similarity(a: &Letter, b: &Letter) -> f32 {
    let mut common = 0.0;
    for (r, row) in a.ink.chunks(a.width).enumerate() {
        let y = b.top - a.top + r as i32;
        if (0..b.height as i32).contains(&y) {
            let other = &b.ink[y as usize * b.width..][..b.width];
            common += row.iter().zip(other).map(|(a, b)| a * b).sum::<f32>();
        }
    }
    common / (a.energy() * b.energy()).sqrt().max(0.01)
}

fn grammar(shapes: &[Shape]) -> Vec<State> {
    let of = |c: char, styles: std::ops::Range<usize>| -> Vec<usize> {
        let own = |i: &usize| shapes[*i].char == c && styles.contains(&shapes[*i].style);
        (0..shapes.len()).filter(own).collect()
    };
    let all = 0..STYLES.len().max(SIGNS.len());
    let state = |shapes: Vec<usize>, after: Vec<usize>| State {
        shapes,
        after,
        first: false,
        last: None,
        ending: false,
    };
    let mut out: Vec<State> = Vec::new();
    // Parentheses around the whole symbol
    out.push(State {
        first: true,
        ..state(of('(', 0..1), Vec::new())
    });
    for c in "ABCDEFGHabcdefgh".chars() {
        out.push(State {
            first: true,
            last: Some(if c == 'c' { SMALL } else { 0.0 }),
            ..state(of(c, 0..1), vec![0])
        });
    }
    let roots: Vec<usize> = (1..out.len()).collect();
    for c in "♯♭".chars() {
        out.push(State {
            last: Some(0.0),
            ..state(of(c, all.clone()), roots.clone())
        });
    }
    let notes: Vec<usize> = (1..out.len()).collect();
    // The endings share their beginnings.
    let mut known: Vec<(String, usize)> = Vec::new();
    for (text, _, _, price) in ENDINGS {
        let mut before: Option<usize> = None;
        let mut start = String::new();
        for c in text.chars() {
            start.push(c);
            let found = known.iter().find(|k| k.0 == start).map(|k| k.1);
            before = Some(found.unwrap_or_else(|| {
                let after = before.map_or_else(|| notes.clone(), |b| vec![b]);
                out.push(State {
                    ending: true,
                    ..state(of(c, all.clone()), after)
                });
                known.push((start.clone(), out.len() - 1));
                out.len() - 1
            }));
        }
        if let Some(k) = before {
            out[k].last = Some(price);
        }
    }
    let ends: Vec<usize> = (0..out.len()).filter(|&k| out[k].last.is_some()).collect();
    out.push(state(of('/', 0..SLASHES.len()), ends));
    let slash = out.len() - 1;
    for c in "ABCDEFGH".chars() {
        out.push(State {
            last: Some(0.0),
            ..state(of(c, 0..2), vec![slash])
        });
    }
    let bass: Vec<usize> = (slash + 1..out.len()).collect();
    for c in "♯♭".chars() {
        out.push(State {
            last: Some(0.0),
            ..state(of(c, all.clone()), bass.clone())
        });
    }
    let ends: Vec<usize> = (0..out.len()).filter(|&k| out[k].last.is_some()).collect();
    out.push(State {
        last: Some(0.0),
        ..state(of(')', 0..1), ends)
    });
    out
}

/// Ink that is read as one symbol.
#[derive(Clone, Debug)]
struct Group {
    strip: usize,
    pieces: Vec<Piece>,
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
}

impl Group {
    /// A symbol begins with a letter. Smaller pieces before it are dirt.
    fn drop_dirt(&mut self, height: f32) {
        const MIN_HEIGHT: f32 = 0.6;
        /// Largest gap between the parts of a pale letter
        const BROKEN: f32 = 0.1;
        let whole = |k: usize| {
            let (mut x1, mut y0, mut y1) = (self.pieces[k].x1, self.pieces[k].y0, self.pieces[k].y1);
            for p in &self.pieces[k + 1..] {
                if p.x0 as f32 > x1 as f32 + BROKEN * height || (x1.max(p.x1) - self.pieces[k].x0) as f32 > height {
                    break;
                }
                (x1, y0, y1) = (x1.max(p.x1), y0.min(p.y0), y1.max(p.y1));
            }
            (y1 - y0) as f32 >= MIN_HEIGHT * height
        };
        let first = (0..self.pieces.len()).find(|k| whole(*k));
        if let Some(first) = first.filter(|f| *f > 0) {
            *self = self.part(first..self.pieces.len());
        }
    }

    /// Some of its pieces
    fn part(&self, pieces: std::ops::Range<usize>) -> Group {
        self.only(self.pieces[pieces].to_vec())
    }

    /// Only these pieces
    fn only(&self, pieces: Vec<Piece>) -> Group {
        let rows = |f: fn(&Piece) -> usize| pieces.iter().map(f);
        Group {
            strip: self.strip,
            x0: rows(|p| p.x0).min().unwrap_or(self.x0),
            x1: rows(|p| p.x1).max().unwrap_or(self.x1),
            y0: rows(|p| p.y0).min().unwrap_or(self.y0),
            y1: rows(|p| p.y1).max().unwrap_or(self.y1),
            pieces,
        }
    }

    /// The first piece that is high enough for a letter; parentheses are higher.
    fn root(&self) -> &Piece {
        let high = self.pieces.iter().map(Piece::height).fold(0.0, f32::max);
        let first = self.pieces.iter().find(|p| p.height() > 0.5 * high);
        first.unwrap_or(&self.pieces[0])
    }
}

/// The piece has upright lines at both sides, as the frame of a rehearsal mark.
fn has_sides(strip: &Strip, p: &Piece) -> bool {
    /// Ink of the lines, compared with black
    const MIN_INK: f32 = 0.3;
    /// Share of its height
    const LONG: usize = 80;
    let side = |columns: std::ops::Range<usize>| {
        let dark = |y: &usize| columns.clone().any(|x| strip.ink[y * strip.width + x] > MIN_INK);
        100 * (p.y0..p.y1).filter(dark).count() > LONG * (p.y1 - p.y0)
    };
    let wide = ((p.x1 - p.x0) / 8).min(5);
    side(p.x0..p.x0 + wide) && side(p.x1 - wide..p.x1)
}

/// Joins the parts of pale letters whose thin strokes are missing. `height`: of the letters
fn mend(pieces: &mut Vec<Piece>, height: f32) {
    /// A part is lower than a letter and larger than dirt. All sizes are compared with the height of the letters.
    const LOW: f32 = 0.7;
    const DIRT: f32 = 0.2;
    /// Largest size of the whole letter
    const LETTER: f32 = 1.1;
    /// Largest gaps between the parts
    const BESIDE: f32 = 0.05;
    const BELOW: f32 = 0.35;
    /// Common share of the heights of two letters
    const SAME: f32 = 0.6;
    let is_part = |p: &Piece| p.height() < LOW * height && p.height().max(p.width()) > DIRT * height;
    let both = |p: &Piece, q: &Piece| Piece {
        x0: p.x0.min(q.x0),
        x1: p.x1.max(q.x1),
        y0: p.y0.min(q.y0),
        y1: p.y1.max(q.y1),
        id: p.id,
    };
    let fits = |p: &Piece, q: &Piece| {
        let gap = |a: usize, b: usize| (a as f32 - b as f32) / height;
        let whole = both(p, q);
        let (beside, below) = (gap(p.x0.max(q.x0), p.x1.min(q.x1)), gap(p.y0.max(q.y0), p.y1.min(q.y1)));
        // Two small letters stand side by side.
        let letters = -below > SAME * p.height().min(q.height()) / height && beside > -BESIDE;
        beside <= BESIDE && below <= BELOW && !letters && whole.height().max(whole.width()) < LETTER * height
    };
    let mut i = 0;
    while i < pieces.len() {
        let other = (i + 1..pieces.len()).find(|&k| {
            // The first one can be joined already.
            let (p, q) = (&pieces[i], &pieces[k]);
            (is_part(p) || is_part(q)) && fits(p, q)
        });
        match other {
            Some(k) => {
                pieces[i] = both(&pieces[i], &pieces[k]);
                pieces.remove(k);
            }
            None => i += 1,
        }
    }
    pieces.sort_by_key(|p| p.x0);
}

/// Collects pieces next to each other. `height`: usual height of the roots, if known.
fn groups(strips: &[Strip], height: Option<f32>) -> Vec<Group> {
    /// Largest gap within a symbol, compared with the height of its letters.
    const GAP: f32 = 0.42;
    /// The same beside a dash
    const DASH_GAP: f32 = 0.6;
    /// The same between a letter and a raised sharp, in each direction
    const BESIDE: f32 = 0.15;
    /// Width of a letter with a small one that touches it
    const JOINED: f32 = 2.5;
    /// Largest dot of a raster, compared with the height of the letters
    const SPECK: f32 = 0.2;
    /// Smallest gap between a frame and what is in it
    const INNER: f32 = 0.1;
    /// The sharp can begin so far above the letter.
    const OVER: f32 = 0.45;
    let mut out = Vec::new();
    for (strip, own) in strips.iter().enumerate() {
        let mut pieces = own.pieces.clone();
        pieces.sort_by_key(|p| p.x0);
        if let Some(height) = height {
            // Dots of a raster would join everything; a clean print has few of them besides those of letters.
            let speck = |p: &Piece| p.height().max(p.width()) < SPECK * height;
            let specks = pieces.iter().filter(|p| speck(p)).count();
            let clean = 8 * specks <= pieces.len() + 8;
            if 4 * specks > 3 * pieces.len() {
                pieces.retain(|p| !speck(p));
            }
            // The frame around a number would join the lines beside it.
            // The part of a broken letter is closer to the others than a number to its frame.
            let far = (INNER * height) as usize;
            let around =
                |p: &Piece, q: &Piece| p.x0 + far < q.x0 && p.x1 > q.x1 + far && p.y0 + far < q.y0 && p.y1 > q.y1 + far;
            let large: Vec<Piece> = pieces.iter().filter(|q| q.height() > 0.5 * height).copied().collect();
            let (outer, rest) = pieces.into_iter().partition(|p| large.iter().any(|q| around(p, q)));
            let frames: Vec<Piece> = Vec::into_iter(outer).filter(|p| has_sides(own, p)).collect();
            pieces = rest;
            pieces.retain(|q| !frames.iter().any(|p| around(p, q)));
            if clean {
                mend(&mut pieces, height);
            }
        }
        let mut open: Vec<Group> = Vec::new();
        for p in pieces {
            let near = |g: &Group| {
                let high = height.unwrap_or(g.pieces.iter().map(Piece::height).fold(0.0, f32::max));
                let both = g.y1.min(p.y1) as f32 - g.y0.max(p.y0) as f32;
                let dash = |p: &Piece| p.height() < 0.25 * high && p.width() > (2.5 * p.height()).max(0.3 * high);
                let dashed = dash(&p) || g.pieces.last().is_some_and(dash);
                let gap = if dashed { DASH_GAP } else { GAP };
                let away = p.x0 as f32 - g.x1 as f32;
                // A sharp can begin at the upper end of its letter.
                let raised = p.y0 < g.y0 && (0.5..1.3).contains(&(p.height() / high)) && p.width() < high;
                // or stand above the next one, if they are joined
                let over =
                    p.x0 as f32 > g.x0 as f32 + 0.3 * high && p.x1 < g.x1 && ((g.x1 - g.x0) as f32) < JOINED * high;
                let level = both > 0.35 * p.height().min((g.y1 - g.y0) as f32);
                away < gap * high
                    && (level
                        || raised && (over || (-OVER * high..BESIDE * high).contains(&away)) && both > -BESIDE * high)
            };
            // Dirt above or below a letter joins nothing else.
            let size = |g: &Group| (g.y1 - g.y0).max(g.x1 - g.x0) as f32;
            let small = |g: &Group| height.is_some_and(|h| size(g) < SPECK * h);
            let found = open.iter().rposition(|g| near(g) && !small(g));
            match found.or_else(|| open.iter().rposition(near)) {
                Some(k) => {
                    let g = &mut open[k];
                    g.pieces.push(p);
                    (g.x1, g.y0, g.y1) = (g.x1.max(p.x1), g.y0.min(p.y0), g.y1.max(p.y1));
                }
                None => open.push(Group {
                    strip,
                    pieces: vec![p],
                    x0: p.x0,
                    x1: p.x1,
                    y0: p.y0,
                    y1: p.y1,
                }),
            }
        }
        out.extend(open);
    }
    if let Some(height) = height {
        out.iter_mut().for_each(|g| g.drop_dirt(height));
    }
    out
}

/// Empty columns at both sides of a line
const MARGIN: usize = 4;

/// Ink of the darker parts of a group: small letters are gray in a pale print, but the shapes of the alphabet are black.
fn black(strip: &Strip, g: &Group) -> f32 {
    const INK: f32 = 0.3;
    const LEAST: f32 = 0.5;
    let rows = |p: &Piece| {
        let columns = p.x0..p.x1;
        (p.y0..p.y1).flat_map(move |y| columns.clone().map(move |x| y * strip.width + x))
    };
    let mut ink: Vec<f32> = g
        .pieces
        .iter()
        .flat_map(rows)
        .map(|i| strip.ink[i])
        .filter(|v| *v > INK)
        .collect();
    if ink.is_empty() {
        return 1.0;
    }
    let k = ink.len() * 3 / 4;
    ink.select_nth_unstable_by(k, f32::total_cmp).1.max(LEAST)
}

/// The ink of a group, scaled for the alphabet.
fn cut(strip: &Strip, g: &Group, baseline: f32, zoom: f32) -> Line {
    const ABOVE: usize = 36;
    const BELOW: usize = 9;
    const FAINT: f32 = 0.6;
    let (w, h) = (g.x1 - g.x0 + 2, g.y1 - g.y0 + 2);
    let black = black(strip, g);
    let mut own = vec![0.0f32; w * h];
    let mut add = |rows: std::ops::Range<usize>, columns: std::ops::Range<usize>, most: f32| {
        for y in rows.start.saturating_sub(1).max(g.y0.saturating_sub(1))..(rows.end + 1).min(strip.height) {
            for x in columns.start.saturating_sub(1)..(columns.end + 1).min(strip.width) {
                let ink = strip.ink[y * strip.width + x];
                if ink < most {
                    own[(y + 1 - g.y0).min(h - 1) * w + (x + 1 - g.x0).min(w - 1)] = (ink / black).min(1.0);
                }
            }
        }
    };
    // Thin strokes of pale letters belong to no piece.
    add(g.y0..g.y1, g.x0..g.x1, FAINT);
    g.pieces.iter().for_each(|p| add(p.y0..p.y1, p.x0..p.x1, f32::MAX));
    let (width, height) = ((w as f32 / zoom).ceil() as usize + 2 * MARGIN, ABOVE + BELOW);
    let mut ink = vec![0.0; width * height];
    let span = |from: f32, size: usize| {
        let (a, b) = (from.max(0.0), (from + zoom).min(size as f32));
        (a, b, a as usize..(b.max(a).ceil() as usize).min(size))
    };
    for y in 0..height {
        let from = baseline - (g.y0 as f32 - 1.0) + (y as f32 - ABOVE as f32) * zoom;
        let (v0, v1, rows) = span(from, h);
        for x in 0..width {
            let (u0, u1, columns) = span((x as f32 - MARGIN as f32) * zoom, w);
            let mut sum = 0.0;
            for v in rows.clone() {
                let share = v1.min(v as f32 + 1.0) - v0.max(v as f32);
                for u in columns.clone() {
                    sum += share * (u1.min(u as f32 + 1.0) - u0.max(u as f32)) * own[v * w + u];
                }
            }
            ink[y * width + x] = sum / (zoom * zoom);
        }
    }
    let mut line = Line {
        faint: Vec::new(),
        width,
        height,
        baseline: ABOVE as i32,
        dy: 0,
        ink,
    };
    line.sharpen();
    line
}

impl Line {
    /// With more empty columns at the right side
    fn widened(self, by: usize) -> Line {
        let rows = self.ink.chunks(self.width);
        let ink = rows
            .flat_map(|r| r.iter().copied().chain(std::iter::repeat_n(0.0, by)))
            .collect();
        Line {
            width: self.width + by,
            ink,
            ..self
        }
    }
}

/// Ink that a letter explains if it begins at a column.
fn gain(line: &Line, shape: &Shape, x: usize, dy: i32) -> f32 {
    2.0 * common(line, &shape.letter, x, dy) - shape.energy
}

/// Ink that a line and a letter have in common.
fn common(line: &Line, l: &Letter, x: usize, dy: i32) -> f32 {
    let mut sum = 0.0;
    for (r, row) in l.ink.chunks(l.width).enumerate() {
        let y = line.baseline + dy - l.top + r as i32;
        if y < 0 || y >= line.height as i32 {
            continue;
        }
        let ink = &line.ink[y as usize * line.width + x..][..l.width];
        sum += row.iter().zip(ink).map(|(a, b)| a * b).sum::<f32>();
    }
    sum
}

/// A number that was read as a letter with digits: measure numbers and fingerings are often as large as small chord
/// symbols. `doubt`: share of the ink that the digits may explain worse.
fn is_number(r: &Reading, alphabet: &Alphabet, doubt: f32) -> bool {
    /// Price for a second digit, compared with the ink of the letter
    const SECOND: f32 = 0.1;
    let char = |h: &Hit| alphabet.shapes[h.shape].char;
    let Some((first, rest)) = r.hits.split_first() else {
        return false;
    };
    if !rest.iter().all(|h| char(h).is_ascii_digit()) {
        return false;
    }
    let letter = alphabet.shapes[first.shape].letter.width;
    // Explained ink with the columns behind the digit or letter
    let fits = |own: &dyn Fn(char) -> bool, from: usize, to: usize| -> Vec<(f32, usize)> {
        let fonts = alphabet.shapes.iter().zip(&alphabet.font);
        let of_own = fonts.filter(|(s, _)| s.style == 0 && own(s.char)).map(|(_, l)| l);
        let places = of_own.flat_map(|l| {
            let columns = from..(r.line.width + 1).saturating_sub(l.width).min(to);
            columns.flat_map(move |x| (-2..=2).map(move |dy| (l, x, dy)))
        });
        places
            .map(|(l, x, dy)| (2.0 * common(&r.line, l, x, dy) - l.energy(), x + l.width))
            .collect()
    };
    let most = |all: Vec<(f32, usize)>| all.into_iter().map(|f| f.0).fold(f32::NEG_INFINITY, f32::max);
    let start = first.x.saturating_sub(2);
    let energy = alphabet.font[first.shape].energy();
    let own = most(fits(&|c| c == char(first), start, start + 5)) - doubt * energy;
    let digits = fits(&|c| c.is_ascii_digit(), start, start + 5);
    if digits.iter().any(|d| d.0 > own) {
        return true;
    }
    // Two narrow digits
    let end = first.x + letter;
    digits.into_iter().filter(|d| d.0 > 0.0 && d.1 < end).any(|(one, x)| {
        let second = fits(&|c| c.is_ascii_digit(), x.saturating_sub(2 * HALO), x + 3);
        let second = second.into_iter().filter(|d| d.1 < end + 4).collect();
        one + most(second) > own + SECOND * energy
    })
}

/// The chord symbol that explains a line best, with the explained ink.
fn read(line: &Line, alphabet: &mut Alphabet) -> Option<(f32, Vec<Hit>)> {
    /// Letters have to explain at least this share of their own ink. Thin ones can be broken or pale.
    const SHARE: f32 = 0.2;
    const THIN: f32 = -0.1;
    /// Price for being a pixel above or below the others.
    const DRIFT: f32 = 0.4;
    /// That is only tried if the letter explains at least this share.
    const ROUGHLY: f32 = -0.45;
    /// Price for ink between or behind the letters.
    const UNREAD: f32 = 0.5;
    /// So many places are tried for each letter.
    const PLACES: usize = 3;
    /// For a sharp or flat, so many are kept together.
    const SIGNED: usize = 16;
    /// The first letter begins at one of these columns.
    const START: usize = 7;
    /// Largest gap between two letters.
    const GAP: usize = 10;
    #[derive(Clone, Copy)]
    struct Cell {
        total: f32,
        state: usize,
        shape: usize,
        x: usize,
        before: Option<usize>,
    }
    let grammar = std::mem::take(&mut alphabet.grammar);
    let signs: Vec<bool> = alphabet.shapes.iter().map(|s| "♯♭–".contains(s.char)).collect();
    let is_sign = |i: usize| signs[i];
    let thin: Vec<bool> = alphabet.shapes.iter().map(|s| "/()♯♭".contains(s.char)).collect();
    // Ink to the left of each column
    let mut inked = vec![0.0; line.width + 1];
    for x in 0..line.width {
        let column = line.ink.iter().skip(x).step_by(line.width);
        inked[x + 1] = inked[x] + UNREAD * column.map(|v| v.max(0.0).powi(2)).sum::<f32>();
    }
    let mut cells: Vec<Cell> = Vec::new();
    let mut places: Vec<Cell> = Vec::new();
    let mut kept: Vec<Cell> = Vec::new();
    // The cells of each state
    let mut own: Vec<std::ops::Range<usize>> = Vec::with_capacity(grammar.len());
    let mut gains = vec![(f32::NAN, 0); alphabet.shapes.len() * line.width];
    let mut best: Option<(f32, usize)> = None;
    for (k, state) in grammar.iter().enumerate() {
        let from = cells.len();
        let before: Vec<usize> = state.after.iter().flat_map(|&a| own[a].clone()).collect();
        for &i in &state.shapes {
            let width = alphabet.shapes[i].letter.width;
            if width > line.width {
                continue;
            }
            let mut reached: Vec<(f32, Option<usize>)> = vec![(f32::NEG_INFINITY, None); line.width + 1 - width];
            if state.first {
                reached.iter_mut().take(START).for_each(|r| *r = (0.0, None));
            }
            for &b in &before {
                let cell = cells[b];
                let style = alphabet.shapes[cell.shape].style;
                if state.ending
                    && grammar[cell.state].ending
                    && style >= ON_BASELINE
                    && style != alphabet.shapes[i].style
                    && !is_sign(cell.shape)
                    && !is_sign(i)
                {
                    continue;
                }
                let end = cell.x + alphabet.shapes[cell.shape].letter.width;
                let char = |c: &Cell| alphabet.shapes[c.shape].char;
                let root = cell.before.filter(|_| is_sign(cell.shape)).map_or(cell, |b| cells[b]);
                // A small root is a minor chord by itself.
                let minor = state.ending && alphabet.shapes[i].char == 'm' && ('a'..='h').contains(&char(&root));
                let root_end = root.x + alphabet.shapes[root.shape].letter.width;
                let rare = minor || is_rare(char(&cell), alphabet.shapes[i].char);
                let rare = if rare { RARE } else { 0.0 };
                let small = alphabet.shapes[i].char.is_ascii_lowercase();
                let reach = if small && is_sign(cell.shape) { ABOVE } else { OVERLAP };
                for x in end.saturating_sub(reach).max(cell.x + 1)..(end + GAP).min(reached.len()) {
                    let twice = if x < end {
                        alphabet.shared(cell.shape, i, end - x)
                    } else {
                        inked[x] - inked[end]
                    };
                    // Below a raised sharp, the letter before it is the next one.
                    let twice = if is_sign(cell.shape) && x < root_end {
                        twice + alphabet.shared(root.shape, i, (root_end - x).min(ABOVE))
                    } else {
                        twice
                    };
                    let total = cell.total - twice - rare;
                    if total > reached[x].0 {
                        reached[x] = (total, Some(b));
                    }
                }
            }
            for (x, (total, before)) in reached.into_iter().enumerate() {
                if total == f32::NEG_INFINITY {
                    continue;
                }
                let known = &mut gains[i * line.width + x];
                if known.0.is_nan() {
                    let shape = &alphabet.shapes[i];
                    *known = (gain(line, shape, x, 0), 0);
                    // The line can be a bit tilted.
                    if known.0 > ROUGHLY * shape.energy {
                        for dy in [-1, 1] {
                            let other = gain(line, shape, x, dy) - DRIFT;
                            if other > known.0 {
                                *known = (other, dy);
                            }
                        }
                    }
                }
                let Shape { price, energy, .. } = alphabet.shapes[i];
                let least = if thin[i] { THIN } else { SHARE };
                if known.0 > least * energy {
                    let total = total + known.0 - price;
                    places.push(Cell {
                        total,
                        state: k,
                        shape: i,
                        x,
                        before,
                    });
                }
            }
            places.sort_by(|a, b| b.total.total_cmp(&a.total));
            kept.extend(places.drain(..).take(PLACES));
        }
        // There are many sizes of the signs, and everything can follow them.
        if state.shapes.first().is_some_and(|i| is_sign(*i)) {
            kept.sort_by(|a, b| b.total.total_cmp(&a.total));
            kept.truncate(SIGNED);
        }
        for c in kept.drain(..) {
            if let Some(price) = state.last {
                let end = c.x + alphabet.shapes[c.shape].letter.width;
                let total = c.total - price - (inked[line.width] - inked[end]);
                // Parentheses around the symbol come in pairs.
                let mut first = c;
                while let Some(b) = first.before {
                    first = cells[b];
                }
                let pair = (first.state == 0) == (k + 1 == grammar.len());
                if pair && best.is_none_or(|b| total > b.0) {
                    best = Some((total, cells.len()));
                }
            }
            cells.push(c);
        }
        own.push(from..cells.len());
    }
    alphabet.grammar = grammar;
    let (total, last) = best?;
    let mut hits = Vec::new();
    let mut next = Some(last);
    while let Some(c) = next {
        let Cell { shape, x, before, .. } = cells[c];
        let dy = gains[shape * line.width + x].1;
        hits.push(Hit { shape, x, dy });
        next = before;
    }
    hits.reverse();
    Some((total, hits))
}

/// Letter with its left edge and its distance from the baseline.
#[derive(Clone, Copy, Debug)]
struct Hit {
    shape: usize,
    x: usize,
    dy: i32,
}

/// What a group was read as.
#[derive(Clone, Debug)]
struct Reading {
    /// Share of the explained ink
    score: f32,
    text: String,
    baseline: f32,
    line: Line,
    hits: Vec<Hit>,
}

/// Best reading of a group. `height`: of the root.
fn read_group(strips: &[Strip], g: &Group, alphabet: &mut Alphabet, height: f32) -> Option<Reading> {
    /// More than each letter, compared with the capitals
    const TALL: f32 = 1.3;
    let zoom = height / alphabet.capital;
    // The first letter can be a parenthesis or a small letter that reaches below the baseline.
    let mut baselines: Vec<f32> = Vec::new();
    let high = g.pieces.iter().filter(|p| p.height() > 0.55 * height).take(2);
    for p in high {
        let mut add = |y: f32| {
            if baselines.iter().all(|b| (b - y).abs() > 1.5 * zoom) {
                baselines.push(y);
            }
        };
        add(p.y1 as f32 - 0.03 * height);
        if (0.85..1.15).contains(&(p.height() / height)) {
            add(p.y1 as f32 - 0.33 * height);
        }
        if p.height() > TALL * height {
            // A letter that touches a tall sharp, which begins as high or higher
            add(p.y0 as f32 + 0.97 * height);
            add(p.y1 as f32 - 0.5 * height);
            if p.width() > 0.6 * height {
                add(p.y1 as f32 - 0.6 * height);
                // or a flat that reaches a bit below it
                add(p.y1 as f32 - 0.15 * height);
            }
        }
    }
    let mut best: Option<Reading> = None;
    for baseline in baselines {
        let line = cut(&strips[g.strip], g, baseline, zoom);
        if let Some((total, hits)) = read(&line, alphabet) {
            let score = total / line.energy().max(1.0);
            if best.as_ref().is_none_or(|b| score > b.score) {
                best = Some(Reading {
                    score,
                    text: hits.iter().map(|h| alphabet.shapes[h.shape].char).collect(),
                    baseline,
                    line,
                    hits,
                });
            }
        }
    }
    best
}

/// Finds the chord symbols above the systems, and between the voices and the instrument that accompanies them, or
/// between the staves of this instrument.
pub fn detect_chords(level: &GrayImage, views: &[CleanStaff], systems: &[System]) -> Vec<ChordSymbol> {
    // Handwriting has no fixed shapes.
    if views.is_empty() || views.iter().any(|v| v.written) {
        return Vec::new();
    }
    // Between single voices there are only their lyrics.
    let outer = |p: &std::ops::Range<usize>, s: &System| p.start == s.staves.start || p.len() > 1;
    let above = systems.iter().flat_map(|s| {
        let own = s.parts.iter().filter(move |p| outer(p, s));
        own.map(|p| (p.start, p.start > s.staves.start))
    });
    let inner = systems
        .iter()
        .flat_map(|s| s.parts.iter().flat_map(|p| p.start + 1..p.end));
    let find = |staves: Vec<(usize, bool)>| {
        let strips = staves
            .into_iter()
            .filter_map(|(staff, within)| strip(level, views, staff, within));
        find_symbols(strips.collect(), views[0].spacing)
    };
    let mut found = find(above.collect());
    if found.len() < systems.len() {
        // Some scores have them between the staves of the piano.
        let others = find(inner.map(|staff| (staff, true)).collect());
        if others.len() > found.len() {
            found = others;
        }
    }
    let symbols = found.into_iter().map(|f| {
        let place = |x: usize, y: f32| views[f.staff].geometry.to_page(x as f32, y);
        let ((x0, y0), (x1, y1)) = (place(f.columns.start, f.rows.start), place(f.columns.end, f.rows.end));
        ChordSymbol {
            staff: f.staff,
            text: f.text,
            left: x0,
            x: (x0 + x1) / 2.0,
            y: (y0 + y1) / 2.0,
            half_width: (x1 - x0) / 2.0,
            half_height: (y1 - y0) / 2.0,
            score: f.score,
            on: None,
            added: false,
        }
    });
    symbols.collect()
}

/// Chord symbol in the view of its staff
struct Found {
    staff: usize,
    text: String,
    score: f32,
    columns: std::ops::Range<usize>,
    rows: std::ops::Range<f32>,
}

/// Finds the chord symbols of a page in these strips. `s`: staff spacing
fn find_symbols(mut strips: Vec<Strip>, s: f32) -> Vec<Found> {
    /// The shapes of the letters are learned from the page so many times, from symbols that are explained so well.
    const ROUNDS: usize = 2;
    const MIN_LEARNED: f32 = 0.38;
    /// So many as there have to be on a page are explained so well by the letters of the font.
    const MIN_SURE: f32 = 0.46;
    /// The same for those with a sharp or flat, which no other words have
    const MIN_SIGNED: f32 = 0.42;
    /// Size of a letter that is joined with a tall sharp, compared with the height of the letters
    const SIGNED_HEIGHT: std::ops::Range<f32> = 1.7..2.2;
    const SIGNED_WIDTH: std::ops::Range<f32> = 1.0..2.2;
    /// For each of them, there can be so many digits that look a bit like a letter: some measure numbers, but no fingerings.
    const MAX_DIGITS: usize = 3;
    /// See [`is_number`]; pages without symbols have many numbers.
    const DOUBT: f32 = 0.4;
    // Clefs, stems and beams of the staff below
    let mut ends = Vec::new();
    for strip in &mut strips {
        let end = strip.height;
        let (whole, cut) = std::mem::take(&mut strip.pieces).into_iter().partition(|p| p.y1 < end);
        strip.pieces = whole;
        ends.push(cut);
    }
    darken(&mut strips);
    let fonts = symbol_fonts();
    let Some(print) = find_print(&strips, &fonts, s) else {
        return Vec::new();
    };
    // A tall sharp reaches down to the staff.
    let signed = |p: &Piece| {
        SIGNED_HEIGHT.contains(&(p.height() / print.height)) && SIGNED_WIDTH.contains(&(p.width() / print.height))
    };
    for (strip, cut) in strips.iter_mut().zip(&mut ends) {
        strip.pieces.extend(cut.extract_if(.., |p| signed(p)));
    }
    let mut alphabet = Alphabet::new(&fonts, &print);
    let mut all = groups(&strips, Some(print.height));
    let read = |alphabet: &mut Alphabet, min_score: f32| {
        let learned = min_score > MIN_LEARNED;
        let one = |g: &Group| {
            let fits = fits(g, print.height) && !ends[g.strip].iter().any(|p| continues(g, p));
            fits.then(|| read_group(&strips, g, alphabet, print.height)).flatten()
        };
        let mut read: Vec<Option<Reading>> = all.iter().map(one).collect();
        let mut digits = 0;
        for (g, r) in all.iter().zip(&mut read) {
            let number = r.as_ref().is_some_and(|r| is_number(r, alphabet, 0.0));
            digits += usize::from(number && r.as_ref().is_some_and(|r| r.hits.len() == 1));
            let near = || strips[g.strip].pieces.iter().chain(&ends[g.strip]);
            let accent = |r: &Reading| r.text == "A" && (!has_bar(&strips[g.strip], g) || is_accent(g, near()));
            *r = r.take().filter(|r| !number && !accent(r));
        }
        same_print(&mut read, min_score);
        without_text(&all, &mut read, min_score, learned);
        settle_pairs(&strips, &all, &mut read, alphabet, print.height, learned);
        (read, digits)
    };
    for round in 0..ROUNDS {
        let (good, digits) = read(&mut alphabet, MIN_LEARNED);
        let good: Vec<Reading> = good.into_iter().flatten().collect();
        let sure = |r: &&Reading| {
            let least = if r.text.contains(['♯', '♭']) {
                MIN_SIGNED
            } else {
                MIN_SURE
            };
            r.score >= least && is_large(&r.text) && !is_number(r, &alphabet, DOUBT)
        };
        let count = good.iter().filter(sure).count();
        // Other words would only confirm the letters that are learned from them, and so would the digits of fingerings: some
        // of them always look like letters.
        if round == 0 && (count < MIN_SYMBOLS || digits > MAX_DIGITS * count) {
            return Vec::new();
        }
        alphabet = alphabet.adapted(&good);
    }
    let (mut last, _) = read(&mut alphabet, MIN_SCORE);
    look_again(&strips, &mut all, &mut last, &mut alphabet, print.height);
    divide(&strips, &mut all, &mut last, &mut alphabet, print.height);
    without_second_row(&all, &mut last, print.height);
    let mut out = Vec::new();
    for (g, r) in all.iter().zip(last) {
        let Some(r) = r else { continue };
        let strip = &strips[g.strip];
        if in_frame(strip, g) {
            continue;
        }
        out.push(Found {
            staff: strip.staff,
            text: r.text,
            score: r.score,
            columns: g.x0..g.x1,
            rows: strip.top + g.y0 as f32..strip.top + g.y1 as f32,
        });
    }
    // Single letters can be marks or belong to a title, and small ones are only used together with large ones. The same letter
    // again and again is another sign that looks like it.
    let same = out.iter().all(|f| f.text == out[0].text);
    if same || out.iter().filter(|f| is_large(&f.text)).count() < MIN_SYMBOLS {
        out.clear();
    }
    out
}

/// Blurred or pale symbols, and those that touch dirt at the edge of the paper, are only read where others are in the same
/// row. Their letters can seem a bit larger or smaller.
fn look_again(
    strips: &[Strip],
    groups: &mut Vec<Group>,
    read: &mut Vec<Option<Reading>>,
    alphabet: &mut Alphabet,
    height: f32,
) {
    const SIZES: [f32; 6] = [0.92, 0.96, 1.0, 1.04, 1.08, 1.12];
    const MIN_LOOK: f32 = 0.4;
    /// So many others have to be in the row.
    const MIN_ROW: usize = 2;
    const FIRST: std::ops::Range<f32> = 0.75..1.5;
    /// Smallest gap to what stands before it
    const MIN_GAP: f32 = 0.3;
    let rows: Vec<(usize, f32)> = groups
        .iter()
        .zip(read.iter())
        .filter_map(|(g, r)| Some((g.strip, r.as_ref().filter(|r| r.score >= MIN_SCORE)?.baseline)))
        .collect();
    let mut i = 0;
    while i < groups.len() {
        let g = &groups[i];
        i += 1;
        if read[i - 1].is_some() {
            continue;
        }
        let in_row = |part: &Group| {
            let y = part.pieces[0].y1 as f32;
            let near = |row: &&(usize, f32)| row.0 == part.strip && (row.1 - y).abs() < 0.4 * height;
            rows.iter().filter(near).count() >= MIN_ROW
        };
        // Another sign can stand close before it.
        let fitting = fits(g, height);
        let apart = |k: usize| {
            let before = g.pieces[..k].iter().map(|p| p.x1).max().unwrap_or(0);
            !fitting || k == 0 || g.pieces[k].x0 as f32 - before as f32 > MIN_GAP * height
        };
        let starts = (0..g.pieces.len()).filter(|k| apart(*k));
        let parts = starts.filter(|&k| FIRST.contains(&(g.pieces[k].height() / height)));
        let mut best: Option<(usize, Group, Reading)> = None;
        for k in parts {
            let part = g.part(k..g.pieces.len());
            if !fits(&part, height) || !in_row(&part) {
                continue;
            }
            for size in SIZES {
                let found = read_group(strips, &part, alphabet, size * height);
                // Stems and flags look a bit like small letters.
                let enough = |f: &Reading| f.score >= if is_large(&f.text) { MIN_LOOK } else { MIN_SCORE };
                let Some(found) = found.filter(enough) else {
                    continue;
                };
                if best.as_ref().is_none_or(|b| found.score > b.2.score) {
                    best = Some((k, part.clone(), found));
                }
            }
        }
        if let Some((k, part, found)) = best {
            // Another symbol can be before it.
            let before = (k > 0).then(|| g.part(0..k));
            (groups[i - 1], read[i - 1]) = (part, Some(found));
            read.extend(before.iter().map(|_| None));
            groups.extend(before);
        }
    }
}

/// Two symbols can be as close to each other as the letters of one.
fn divide(
    strips: &[Strip],
    groups: &mut Vec<Group>,
    read: &mut Vec<Option<Reading>>,
    alphabet: &mut Alphabet,
    height: f32,
) {
    /// Smallest gap between them
    const GAP: f32 = 0.2;
    const ROOT: std::ops::Range<f32> = 0.85..1.3;
    /// The parts have to explain so much more of the ink.
    const BETTER: f32 = 0.1;
    for i in (0..groups.len()).rev() {
        let g = &groups[i];
        let Some(whole) = read[i].as_ref().map(|r| r.score) else {
            continue;
        };
        let mut best: Option<(f32, [(Group, Reading); 2])> = None;
        for k in 1..g.pieces.len() {
            let before = g.pieces[..k].iter().map(|p| p.x1).max().unwrap_or(0);
            let gap = g.pieces[k].x0 as f32 - before as f32;
            if gap < GAP * height || !ROOT.contains(&(g.pieces[k].height() / height)) {
                continue;
            }
            let parts = [g.part(0..k), g.part(k..g.pieces.len())];
            let own = parts.map(|p| read_group(strips, &p, alphabet, height).map(|r| (p, r)));
            let [Some(a), Some(b)] = own else { continue };
            if !is_large(&a.1.text) || !is_large(&b.1.text) {
                continue;
            }
            let score = a.1.score.min(b.1.score);
            if score > MIN_SCORE.max(whole + BETTER) && best.as_ref().is_none_or(|b| score > b.0) {
                best = Some((score, [a, b]));
            }
        }
        if let Some((_, [a, b])) = best {
            (groups[i], read[i]) = (a.0, Some(a.1));
            groups.insert(i + 1, b.0);
            read.insert(i + 1, Some(b.1));
        }
    }
}

/// The symbols stand in one row. Words above or below it are lyrics or belong to the title.
fn without_second_row(groups: &[Group], read: &mut [Option<Reading>], height: f32) {
    /// Distance of two rows and of two words in the same row, compared with the height of the letters
    const ROW: f32 = 0.8;
    const SAME: f32 = 0.3;
    /// Another row with so many other words has no symbols.
    const MIN_WORDS: usize = 2;
    const WORD: std::ops::Range<f32> = 0.45..1.6;
    let rows: Vec<Option<(usize, f32)>> = groups
        .iter()
        .zip(read.iter())
        .map(|(g, r)| Some((g.strip, r.as_ref()?.baseline)))
        .collect();
    let in_row = |row: (usize, f32)| {
        let same = rows.iter().flatten();
        same.filter(|o| o.0 == row.0 && (o.1 - row.1).abs() < SAME * height)
            .count()
    };
    let wrong = |i: usize| {
        let Some(row) = rows[i] else { return false };
        let larger = |o: usize| {
            let other = rows[o].filter(|o| o.0 == row.0 && (o.1 - row.1).abs() > ROW * height);
            other.is_some_and(|o| in_row(o) > in_row(row))
        };
        let (g, mut others) = (&groups[i], (0..groups.len()).filter(|o| larger(*o)).peekable());
        let word = |k: &usize| {
            let o = &groups[*k];
            let size = o.root().height() / height;
            let same = o.strip == g.strip && (o.root().y1 as f32 - row.1).abs() < SAME * height;
            rows[*k].is_none() && same && WORD.contains(&size) && !is_line(o, height)
        };
        others.peek().is_some()
            && (others.any(|o| groups[o].x0 < g.x1 && g.x0 < groups[o].x1)
                || (0..groups.len()).filter(word).count() >= MIN_WORDS)
    };
    let wrong: Vec<bool> = (0..groups.len()).map(wrong).collect();
    read.iter_mut().zip(wrong).filter(|r| r.1).for_each(|r| *r.0 = None);
}

/// A word goes on with a letter that reaches out of the strip.
fn continues(g: &Group, p: &Piece) -> bool {
    /// Largest gap, compared with the height of the group
    const GAP: f32 = 0.3;
    let high = (g.y1 - g.y0) as f32;
    let gap = g.x0.max(p.x0) as f32 - g.x1.min(p.x1) as f32;
    gap < GAP * high && (p.y0 as f32) < g.y0 as f32 + 0.5 * high
}

/// An upright accent looks like an A, but it is close to its note.
fn is_accent<'a>(g: &Group, mut pieces: impl Iterator<Item = &'a Piece>) -> bool {
    /// Largest distance to the note, compared with the height of the accent
    const NEAR: f32 = 0.35;
    let (wide, high) = ((g.x1 - g.x0) as f32, (g.y1 - g.y0) as f32);
    let middle = (g.x0 + g.x1) / 2;
    pieces.any(|p| {
        let below = (p.y0 as f32 - g.y1 as f32) / high;
        let over = (p.x0..p.x1).contains(&middle) && p.width() < 2.5 * wide;
        over && p.height() > 0.5 * high && (-0.1..NEAR).contains(&below)
    })
}

/// An A has a bar between its legs, an upright accent is open below.
fn has_bar(strip: &Strip, g: &Group) -> bool {
    /// Rows that can have the bar, as a share of the height
    const BAND: std::ops::Range<f32> = 0.55..0.9;
    /// Ink of the faintest place of the bar and of the legs, compared with black
    const MIN_INK: f32 = 0.3;
    /// The legs are at least so far apart, compared with the whole width.
    const APART: f32 = 0.4;
    let high = (g.y1 - g.y0) as f32;
    let least = MIN_INK * black(strip, g);
    let row = |share: f32| g.y0 + (share * high) as usize;
    (row(BAND.start)..row(BAND.end)).any(|y| {
        let ink = &strip.ink[y * strip.width..][g.x0..g.x1];
        let dark = |v: &f32| *v > least;
        let (first, last) = (ink.iter().position(dark), ink.iter().rposition(dark));
        first.zip(last).is_some_and(|(first, last)| {
            (last - first) as f32 > APART * ink.len() as f32 && ink[first..last].iter().all(dark)
        })
    })
}

/// A page with chord symbols has more than one that begins with a large letter.
const MIN_SYMBOLS: usize = 2;

/// Rehearsal marks have a frame.
fn in_frame(strip: &Strip, g: &Group) -> bool {
    /// Ink of the frame, compared with black.
    const MIN_INK: f32 = 0.3;
    let (w, h) = (g.x1 - g.x0, g.y1 - g.y0);
    let (y0, y1) = (g.y0.saturating_sub(h / 8), (g.y1 + h / 8).min(strip.height));
    let is_line = |x: usize| {
        // It can be a bit tilted.
        let dark = |y: usize| (x..(x + 3).min(strip.width)).any(|x| strip.ink[y * strip.width + x] > MIN_INK);
        (y0..y1).all(dark)
    };
    let reach = h + w / 2;
    let left = g.x0.saturating_sub(reach)..g.x0.saturating_sub(3);
    let right = (g.x1 + 1).min(strip.width)..(g.x1 + reach).min(strip.width);
    left.into_iter().any(is_line) && right.into_iter().any(is_line)
}

/// How much two lines have in common, 1 = the same picture, and how far the second one has to be moved for that.
fn likeness(a: &Line, b: &Line) -> (f32, i32, i32) {
    const REACH: i32 = 4;
    if a.width.abs_diff(b.width) > 2 + a.width / 20 {
        return (0.0, 0, 0);
    }
    let (w, u, h) = (a.width as i32, b.width as i32, a.height.min(b.height) as i32);
    let common = |dx: i32, dy: i32| {
        let row = |y: i32| {
            let (p, q) = (&a.ink[(y * w) as usize..], &b.ink[((y - dy) * u) as usize..]);
            let columns = dx.max(0)..(u + dx).min(w);
            columns.map(|x| p[x as usize] * q[(x - dx) as usize]).sum::<f32>()
        };
        (dy.max(0)..(h + dy).min(h)).map(row).sum::<f32>()
    };
    let places = (-1..=1).flat_map(|dy| (-REACH..=REACH).map(move |dx| (common(dx, dy), dx, dy)));
    let best = places.max_by(|p, q| p.0.total_cmp(&q.0)).unwrap_or_default();
    (best.0 / (a.energy() * b.energy()).sqrt().max(0.01), best.1, best.2)
}

/// The same symbols come again and again: one that can hardly be read says the same as a well read one that looks alike.
fn same_print(read: &mut [Option<Reading>], min_score: f32) {
    const MIN_LIKENESS: f32 = 0.65;
    let good: Vec<Reading> = read
        .iter()
        .flatten()
        .filter(|r| r.score >= min_score && r.hits.len() > 1)
        .cloned()
        .collect();
    for r in read.iter_mut().flatten().filter(|r| r.score < min_score) {
        let like = good.iter().map(|g| (likeness(&r.line, &g.line), g));
        let rank = |l: &((f32, i32, i32), &Reading)| l.0.0 * l.1.score;
        let Some(((like, dx, dy), g)) = like.max_by(|p, q| rank(p).total_cmp(&rank(q))) else {
            return;
        };
        if like < MIN_LIKENESS {
            continue;
        }
        r.score = (g.score * like).max(min_score);
        r.text = g.text.clone();
        let moved = |h: &Hit| Hit {
            x: (h.x as i32 + dx).max(0) as usize,
            dy: h.dy + dy,
            ..*h
        };
        r.hits = g.hits.iter().map(moved).collect();
    }
}

/// Letters that differ in a detail are told apart on the whole page: the same letters look the same everywhere.
fn settle_pairs(
    strips: &[Strip],
    groups: &[Group],
    read: &mut [Option<Reading>],
    alphabet: &Alphabet,
    height: f32,
    learned: bool,
) {
    const PAIRS: [[char; 2]; 4] = [['C', 'G'], ['E', 'B'], ['E', 'F'], ['2', '4']];
    /// Two letters are in the print if those of one kind have so much more in common than those of both.
    const MIN_CONTRAST: f32 = 0.07;
    const CLEAR: f32 = 0.13;
    const CLEAR_GROUP: f32 = 0.18;
    /// The font is surer than any single part of the shape.
    const OBVIOUS: f32 = 0.35;
    const DIGIT_DRIFT: i32 = 6;
    /// Share of the width of a broken part that is at the place of the letter
    const INSIDE: f32 = 0.6;
    struct Item {
        reading: usize,
        hit: usize,
        glyph: Letter,
        shapes: [usize; 2],
        /// What each letter of the pair explains, as a share of the first one
        gains: [f32; 2],
    }
    let zoom = height / alphabet.capital;
    for pair in PAIRS {
        let shape = |c: char, style: usize| {
            let same = |s: &Shape| s.char == c && s.style == style;
            alphabet.shapes.iter().position(same)
        };
        let mut items = Vec::new();
        for (i, (g, r)) in groups.iter().zip(&*read).enumerate() {
            let Some(r) = r else { continue };
            for (k, h) in r.hits.iter().enumerate() {
                let Shape { char, style, .. } = alphabet.shapes[h.shape];
                let shapes = pair.map(|c| shape(c, style));
                let ([Some(a), Some(b)], true) = (shapes, pair.contains(&char)) else {
                    continue;
                };
                let height = height * STYLES[style].0;
                // The piece of ink that contains the letter, or the parts of a broken one
                let left = g.x0 as f32 - 1.0 + (h.x as f32 + HALO as f32 - MARGIN as f32) * zoom;
                let width = alphabet.shapes[h.shape].letter.width - 2 * HALO;
                let right = left + (width as f32 * zoom).max(0.6 * height);
                let common = |p: &Piece| right.min(p.x1 as f32) - left.max(p.x0 as f32);
                let Some(largest) = g.pieces.iter().max_by(|p, q| common(p).total_cmp(&common(q))) else {
                    continue;
                };
                let inside = |p: &Piece| p.id == largest.id || common(p) > INSIDE * p.width();
                let alone = g.only(g.pieces.iter().filter(|p| inside(p)).copied().collect());
                let (wide, high) = ((alone.x1 - alone.x0) as f32, (alone.y1 - alone.y0) as f32);
                if wide > 1.2 * height || high < 0.7 * height {
                    continue;
                }
                // With room for a letter that is wider than what is left of it
                let line = cut(&strips[g.strip], &alone, r.baseline, zoom).widened(MARGIN);
                let best = |i: usize| {
                    // Digits are raised by different amounts, also within a print.
                    let drift = if pair[0].is_ascii_digit() { DIGIT_DRIFT } else { 1 };
                    let places = (0..=2 * MARGIN).flat_map(|x| (-drift..=drift).map(move |dy| (x, dy)));
                    let shape = &alphabet.shapes[i];
                    let places = places.filter(|p| p.0 + shape.letter.width <= line.width);
                    places
                        .map(|(x, dy)| gain(&line, shape, x, dy))
                        .fold(-shape.energy, f32::max)
                };
                items.push(Item {
                    reading: i,
                    hit: k,
                    shapes: [a, b],
                    gains: [a, b].map(|i| best(i) / alphabet.shapes[a].energy),
                    glyph: Letter::new(' ', line.baseline, line.width, line.ink),
                });
            }
        }
        let n = items.len();
        let alike = |i: usize, j: usize| {
            let (p, q) = (&items[i].glyph, &items[j].glyph);
            let shifted = |dy: i32| {
                similarity(
                    &Letter {
                        top: p.top + dy,
                        ..p.clone()
                    },
                    q,
                )
            };
            [-1, 0, 1].map(shifted).into_iter().fold(0.0, f32::max)
        };
        let common: Vec<Vec<f32>> = (0..n).map(|i| (0..n).map(|j| alike(i, j)).collect()).collect();
        let mean = |own: &[usize], others: &[usize]| {
            let all = own
                .iter()
                .flat_map(|&i| others.iter().filter(move |&&j| j != i).map(move |&j| (i, j)));
            let (sum, count) = all.fold((0.0, 0), |(s, n), (i, j)| (s + common[i][j], n + 1));
            (count > 0).then(|| sum / count as f32)
        };
        // Two groups, starting with what the font says or with the most different ones
        let by_font = (0..n).partition(|&i| items[i].gains[0] >= items[i].gains[1]);
        let pairs = (0..n).flat_map(|i| (0..i).map(move |j| (i, j)));
        let far = pairs.min_by(|p, q| common[p.0][p.1].total_cmp(&common[q.0][q.1]));
        let starts = [Some(by_font), far.map(|(i, j)| (vec![i], vec![j]))];
        let mut kinds: (f32, [Vec<usize>; 2]) = (MIN_CONTRAST, [(0..n).collect(), Vec::new()]);
        for (p, q) in starts
            .into_iter()
            .flatten()
            .filter(|s| !s.0.is_empty() && !s.1.is_empty())
        {
            let mut now = [p, q];
            for _ in 0..5 {
                let side = |k: &usize| mean(&[*k], &now[0]).unwrap_or(1.0) >= mean(&[*k], &now[1]).unwrap_or(1.0);
                let (p, q) = (0..n).partition(side);
                now = [p, q];
            }
            let own: Vec<f32> = now.iter().filter_map(|k| mean(k, k)).collect();
            let within = own.iter().sum::<f32>() / own.len().max(1) as f32;
            if let Some(contrast) = mean(&now[0], &now[1]).map(|m| within - m).filter(|c| *c > kinds.0) {
                kinds = (contrast, now);
            }
        }
        let kinds = kinds.1;
        // Which letter is which?
        let sum = |k: &[usize], letter: usize| k.iter().map(|&i| items[i].gains[letter]).sum::<f32>();
        let letters = if kinds[1].is_empty() {
            let first = sum(&kinds[0], 0) >= sum(&kinds[0], 1);
            [usize::from(!first), 0]
        } else if sum(&kinds[0], 0) + sum(&kinds[1], 1) >= sum(&kinds[0], 1) + sum(&kinds[1], 0) {
            [0, 1]
        } else {
            [1, 0]
        };
        for (k, letter) in letters.into_iter().enumerate() {
            // Two groups can also be the same letter with different ink beside it.
            let own = (sum(&kinds[k], letter) - sum(&kinds[k], 1 - letter)) / kinds[k].len().max(1) as f32;
            let letter = if own < -CLEAR_GROUP { 1 - letter } else { letter };
            for &i in &kinds[k] {
                let item = &items[i];
                // The font can decide by itself if the shapes are clear enough.
                let own = item.gains[letter] - item.gains[1 - letter];
                // The most similar one can be clearly the other letter. While the shapes are learned, that is no help.
                let others = (0..n).filter(|&j| j != i);
                let twin = others.max_by(|&p, &q| common[i][p].total_cmp(&common[i][q]));
                let twin_differs = twin.is_some_and(|j| {
                    let [mine, other] = [letter, 1 - letter].map(|l| items[j].gains[l]);
                    other - mine > CLEAR_GROUP
                });
                let sure = match (mean(&[i], &kinds[k]), mean(&[i], &kinds[1 - k])) {
                    (Some(a), Some(b)) => a - b > MIN_CONTRAST && !(learned && twin_differs),
                    _ => false,
                };
                let letter = if own < -CLEAR && !sure { 1 - letter } else { letter };
                let Some(r) = &mut read[item.reading] else { continue };
                let letter = match pair {
                    ['C', 'G'] => closed_on_the_right(&item.glyph).map_or(letter, usize::from),
                    // Here only this counts.
                    ['E', 'B'] => {
                        let own = usize::from(r.hits[item.hit].shape == item.shapes[1]);
                        // A slash can close the letter before it.
                        let clear = item.gains[own] - item.gains[1 - own] > OBVIOUS;
                        has_bowls(&item.glyph).filter(|_| !clear).map_or(own, usize::from)
                    }
                    ['E', 'F'] => has_foot(&item.glyph).map_or(letter, |foot| usize::from(!foot)),
                    _ => letter,
                };
                // E and F with a sharp or flat: one of them is usual.
                let sign = r.hits.get(item.hit + 1).map_or(' ', |h| alphabet.shapes[h.shape].char);
                let [rare, other] = [letter, 1 - letter].map(|l| is_rare(pair[l], sign));
                let clear = item.gains[letter] - item.gains[1 - letter] > OBVIOUS;
                let letter = if rare && !other && !clear { 1 - letter } else { letter };
                r.hits[item.hit].shape = item.shapes[letter];
                r.text = r.hits.iter().map(|h| alphabet.shapes[h.shape].char).collect();
            }
        }
    }
}

/// A G has a stroke on its right side below the middle, where a C is open. None if that is not clear.
fn closed_on_the_right(glyph: &Letter) -> Option<bool> {
    /// This part of the height, from the top
    const BAND: std::ops::Range<f32> = 0.5..0.7;
    /// The stroke compared to the one on the left side
    const MAX_OPEN: f32 = 0.35;
    const MIN_CLOSED: f32 = 0.6;
    let sides = sides(glyph, BAND)?;
    let sum = |side: usize| sides.iter().map(|s| s[side]).sum::<f32>();
    let right = sum(1) / sum(0).max(0.01);
    if right <= MAX_OPEN {
        Some(false)
    } else {
        (right >= MIN_CLOSED).then_some(true)
    }
}

/// The right side of a B has ink everywhere. That of an E is interrupted above or below its middle, even if it has large
/// serifs. None if that is not clear.
fn has_bowls(glyph: &Letter) -> Option<bool> {
    /// Parts of the height, from the top
    const BANDS: [std::ops::Range<f32>; 2] = [0.2..0.4, 0.6..0.8];
    /// The faintest row compared to the stroke on the left side
    const MAX_OPEN: f32 = 0.55;
    const MIN_CLOSED: f32 = 0.6;
    let mut faintest = f32::MAX;
    for band in BANDS {
        let sides = sides(glyph, band)?;
        let left = sides.iter().map(|s| s[0]).sum::<f32>() / sides.len().max(1) as f32;
        let right = sides.iter().map(|s| s[3]).fold(f32::MAX, f32::min);
        faintest = faintest.min(right / left.max(0.01));
    }
    if faintest <= MAX_OPEN {
        Some(false)
    } else {
        (faintest >= MIN_CLOSED).then_some(true)
    }
}

/// The lowest bar of an E reaches to its right side, unlike the serif of an F. None if that is not clear.
fn has_foot(glyph: &Letter) -> Option<bool> {
    /// The darkest row there compared to that of the uppermost bar
    const MAX_OPEN: f32 = 0.3;
    const MIN_CLOSED: f32 = 0.6;
    let darkest = |band| Some(sides(glyph, band)?.iter().map(|s| s[2]).fold(0.0, f32::max));
    let share = darkest(0.85..1.0)? / darkest(0.0..0.15)?.max(0.01);
    if share <= MAX_OPEN {
        Some(false)
    } else {
        (share >= MIN_CLOSED).then_some(true)
    }
}

/// The darkest places on the left, on the right side, in the middle of the right side, and far on the right of a letter in each row of this part of its height
fn sides(glyph: &Letter, band: std::ops::Range<f32>) -> Option<Vec<[f32; 4]>> {
    const INK: f32 = 0.25;
    /// Anything wider has a slash or a sign at its side. In heights of the letter
    const MAX_WIDTH: f32 = 1.08;
    let at = |x: usize, y: usize| glyph.ink[y * glyph.width + x];
    let mut rows = (0..glyph.height).filter(|&y| (0..glyph.width).any(|x| at(x, y) >= INK));
    let mut columns = (0..glyph.width).filter(|&x| (0..glyph.height).any(|y| at(x, y) >= INK));
    let (y0, x0) = (rows.next()?, columns.next()?);
    let (y1, x1) = (rows.next_back()? + 1, columns.next_back()? + 1);
    let (w, h) = ((x1 - x0) as f32, (y1 - y0) as f32);
    if w > MAX_WIDTH * h {
        return None;
    }
    let darkest = |y: usize, from: f32, to: f32| {
        let columns = x0 + (from * w) as usize..x0 + (to * w) as usize;
        columns.map(|x| at(x, y)).fold(0.0, f32::max)
    };
    let rows = y0 + (band.start * h).round() as usize..y0 + (band.end * h).round() as usize;
    Some(
        rows.map(|y| {
            [
                darkest(y, 0.0, 0.5),
                darkest(y, 0.55, 1.0),
                darkest(y, 0.7, 0.85),
                darkest(y, 0.7, 1.0),
            ]
        })
        .collect(),
    )
}

/// Leaves only readings with a good score that do not stand in a line of other text.
fn without_text(groups: &[Group], read: &mut [Option<Reading>], min_score: f32, learned: bool) {
    /// A few words can stand beside them.
    const MIN_WORDS: usize = 4;
    /// While the shapes are learned, only the better ones of them help.
    const NEAR_LEARNED: f32 = 0.8;
    const NEAR_GOOD: f32 = 0.7;
    /// Words like "hin" look a bit like "hm", so that small letters count only if they fit well.
    const CLEAR: f32 = 0.65;
    let small = |r: &Reading| r.text.trim_start_matches('(').starts_with(char::is_lowercase);
    let good: Vec<bool> = read
        .iter()
        .map(|r| {
            r.as_ref()
                .is_some_and(|r| r.score >= min_score && (r.score >= CLEAR || !small(r)))
        })
        .collect();
    let keep = |i: usize| {
        let (g, mut own, mut other) = (&groups[i], 0, 0);
        let height = g.root().height();
        for (o, good) in groups.iter().zip(&good) {
            let beside = o.strip == g.strip && (o.root().y1 as f32 - g.root().y1 as f32).abs() < 0.5 * height;
            // Words begin with lower letters, too, and are wider than the figures of fingerings.
            let size = o.root().height() / height;
            let wide = (o.x1 - o.x0) as f32 > height;
            if beside && !is_line(o, height) && size < 1.6 && (size >= 0.7 || size >= 0.45 && wide) {
                *(if *good { &mut own } else { &mut other }) += 1;
            }
        }
        good[i] && (own >= 2 * other || other < MIN_WORDS)
    };
    let kept: Vec<bool> = (0..groups.len()).map(keep).collect();
    // Beside a good one, less is enough.
    let share = if learned { NEAR_GOOD } else { NEAR_LEARNED };
    let beside = |i: usize, o: usize| {
        let (g, o) = (&groups[i], &groups[o]);
        g.strip == o.strip && (o.root().y1 as f32 - g.root().y1 as f32).abs() < 0.3 * g.root().height()
    };
    let near = |i: usize| {
        // The figures of a measure number look a bit like small letters.
        let least = |r: &Reading| if small(r) { min_score } else { share * min_score };
        let enough = read[i].as_ref().is_some_and(|r| r.score >= least(r));
        enough && (0..groups.len()).any(|o| kept[o] && beside(i, o))
    };
    let kept: Vec<bool> = (0..groups.len()).map(|i| kept[i] || near(i)).collect();
    read.iter_mut().zip(kept).filter(|r| !r.1).for_each(|r| *r.0 = None);
}

/// The explained share of the ink of a chord symbol is at least that.
const MIN_SCORE: f32 = 0.5;

/// The paper above a system.
/// `within`: between the staves of a system
fn strip(level: &GrayImage, views: &[CleanStaff], staff: usize, within: bool) -> Option<Strip> {
    /// The symbols are at most so far above the staff, and their letters so high, in staff spacings.
    const REACH: f32 = 10.0;
    const HIGHEST: f32 = 3.4;
    let view = &views[staff];
    let (g, s) = (&view.geometry, view.spacing);
    let end = g.line_y(0) - 0.3 * s;
    let above = staff.checked_sub(1).map(|i| {
        let o = &views[i].staff;
        let bottom = |x: f32| g.from_page(x, o.y_at((LINES - 1) as f32, x)).1;
        [o.x0, (o.x0 + o.x1) / 2.0, o.x1]
            .map(bottom)
            .into_iter()
            .fold(f32::MIN, f32::max)
            + 0.3 * s
    });
    let top = above.unwrap_or(f32::MIN).max(end - REACH * s);
    let mut out = Strip::between(level, view, staff, (top, end), &[], HIGHEST)?;
    if within {
        // The line and the brackets that join the staves look like an H.
        let start = g.from_page(view.staff.x0, view.staff.center_y(view.staff.x0)).0 + 0.5 * s;
        out.pieces.retain(|p| p.x0 as f32 > start);
    }
    Some(out)
}

/// The end of a barline or stem at the upper edge of the strip
fn is_line(g: &Group, height: f32) -> bool {
    /// Width compared with the height of the letters
    const NARROW: f32 = 0.2;
    g.y0 == 0 && ((g.x1 - g.x0) as f32) < NARROW * height
}

/// Can it be a chord symbol, judging by its size?
fn fits(g: &Group, height: f32) -> bool {
    if is_line(g, height) {
        return false;
    }
    /// Symbols are not longer than that, compared with the height of their letters.
    const LONGEST: f32 = 11.0;
    /// Small letters are lower than capital ones, and parentheses and those that touch a raised sharp higher.
    const HEIGHTS: std::ops::Range<f32> = 0.6..2.2;
    ((g.x1 - g.x0) as f32) < LONGEST * height && HEIGHTS.contains(&(g.root().height() / height))
}

/// The capital letters of a print, which are enough to compare prints
struct Capitals {
    letters: Vec<Shape>,
    /// Their height in pixels
    height: f32,
}

impl Capitals {
    fn new(fonts: &[Vec<Letter>], print: &Print) -> Capitals {
        let own = fonts[print.font].iter().filter(|l| ('A'..='H').contains(&l.char));
        let shape = |l: &Letter| {
            let letter = printed(&[l.stretched(print.width)], print.edge, print.bold).remove(0);
            Shape {
                char: l.char,
                price: PRICE,
                style: 0,
                energy: letter.energy(),
                letter,
            }
        };
        Capitals {
            letters: own.map(shape).collect(),
            height: capital_height(&fonts[print.font]),
        }
    }

    /// The share of the ink of a line that the best letter at its beginning explains
    fn explain(&self, line: &Line) -> f32 {
        const START: usize = 2 * MARGIN;
        let places = |s: &Shape| START.min((line.width + 1).saturating_sub(s.letter.width));
        let one = |s: &Shape| {
            let all = (0..places(s)).flat_map(|x| [-1, 0, 1].map(|dy| gain(line, s, x, dy)));
            all.fold(0.0, f32::max)
        };
        self.letters.iter().map(one).fold(0.0, f32::max) / line.energy().max(1.0)
    }
}

/// Finds the font and the size that explain the most promising groups best.
fn find_print(strips: &[Strip], fonts: &[Vec<Letter>], s: f32) -> Option<Print> {
    /// So many groups decide.
    const SAMPLES: usize = 14;
    /// Those that are explained worse at first say nothing.
    const MIN_FIRST: f32 = 0.25;
    /// Each group is read with the fonts whose capital letters fit best.
    const TRIES: usize = 2;
    /// Heights of the roots in staff spacings
    const HEIGHTS: std::ops::Range<f32> = 1.0..3.3;
    const WIDTHS: [f32; 5] = [0.85, 0.95, 1.05, 1.15, 1.25];
    /// See [`printed`]: crisp strokes, pale and dark ones, and those of soft prints
    const STROKES: [(f32, f32); 10] = [
        (0.2, 1.0),
        (0.2, 1.3),
        (0.4, 1.2),
        (0.4, 1.5),
        (0.7, 0.7),
        (0.7, 1.3),
        (0.7, 1.7),
        (1.2, 1.0),
        (1.2, 1.6),
        (1.2, 2.2),
    ];
    let all = groups(strips, None);
    let plain = Print {
        font: 0,
        width: 1.0,
        edge: 0.4,
        bold: 1.2,
        height: 0.0,
    };
    // Every font, crisp and soft
    let soft = Print {
        edge: 1.2,
        bold: 1.3,
        ..plain
    };
    let prints: Vec<Print> = (0..fonts.len())
        .flat_map(|font| [plain, soft].map(|p| Print { font, ..p }))
        .collect();
    let capitals: Vec<Capitals> = prints.iter().map(|p| Capitals::new(fonts, p)).collect();
    let mut alphabets: Vec<Option<Alphabet>> = prints.iter().map(|_| None).collect();
    // Each group with its own size
    let mut readings: Vec<Option<Reading>> = Vec::new();
    for g in &all {
        let height = g.root().height();
        if !HEIGHTS.contains(&(height / s)) || !fits(g, height) {
            readings.push(None);
            continue;
        }
        let line = |c: &Capitals| {
            cut(
                &strips[g.strip],
                g,
                g.root().y1 as f32 - 0.03 * height,
                height / c.height,
            )
        };
        let mut order: Vec<(f32, usize)> = capitals
            .iter()
            .enumerate()
            .map(|(k, c)| (c.explain(&line(c)), k))
            .collect();
        order.sort_by(|a, b| b.0.total_cmp(&a.0));
        let own = order.into_iter().take(TRIES).filter_map(|(_, k)| {
            let alphabet = alphabets[k].get_or_insert_with(|| Alphabet::new(fonts, &prints[k]));
            read_group(strips, g, alphabet, height)
        });
        readings.push(own.max_by(|a, b| a.score.total_cmp(&b.score)));
    }
    without_text(&all, &mut readings, MIN_FIRST, false);
    let first: Vec<(&Reading, &Group)> = readings
        .iter()
        .zip(&all)
        .filter_map(|(r, g)| Some((r.as_ref()?, g)))
        .collect();
    // The most usual height
    let height = |f: &(&Reading, &Group)| f.1.root().height();
    let near = |h: f32| {
        let own = first.iter().filter(move |f| (0.94..1.06).contains(&(height(f) / h)));
        own.map(|f| f.0.score).sum::<f32>()
    };
    let height = first.iter().map(height).max_by(|&a, &b| near(a).total_cmp(&near(b)))?;
    let mut sample = first.clone();
    sample.retain(|f| fits(f.1, height) && is_large(&f.0.text));
    sample.sort_by(|a, b| b.0.score.total_cmp(&a.0.score));
    sample.truncate(SAMPLES);
    let choose = |options: Vec<Print>| {
        // Most fonts have capital letters of the same height.
        let mut lines: Vec<(f32, Vec<Line>)> = Vec::new();
        let mut explained = |print: &Print| {
            let own = Capitals::new(fonts, print);
            let zoom = print.height / own.height;
            let known = lines.iter().position(|l| l.0 == zoom).unwrap_or_else(|| {
                let line = |(r, g): &(&Reading, &Group)| cut(&strips[g.strip], g, r.baseline, zoom);
                lines.push((zoom, sample.iter().map(line).collect()));
                lines.len() - 1
            });
            lines[known].1.iter().map(|l| own.explain(l)).sum::<f32>()
        };
        let all = options.into_iter().map(|p| (explained(&p), p));
        all.reduce(|a, b| if b.0 > a.0 { b } else { a }).map(|b| b.1)
    };
    let strokes = |p: Print| STROKES.map(move |(edge, bold)| Print { edge, bold, ..p });
    let widths = |p: Print, all: &[f32]| {
        all.iter()
            .map(|k| Print {
                width: k * p.width,
                ..p
            })
            .collect::<Vec<_>>()
    };
    let heights = |p: Print, k: f32| {
        [1.0, 1.0 - k, 1.0 + k].map(|k| Print {
            height: k * p.height,
            ..p
        })
    };
    let coarse = (0..fonts.len()).flat_map(|font| strokes(Print { font, height, ..plain }));
    let now = choose(coarse.flat_map(|p| widths(p, &WIDTHS)).collect())?;
    let near = heights(now, 0.06).into_iter().flat_map(strokes);
    let now = choose(near.flat_map(|p| widths(p, &[1.0, 0.95, 1.05])).collect())?;
    choose(heights(now, 0.03).to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corrections::Joint;
    use crate::drawing::Drawing;
    use crate::letters::fonts;
    use crate::symbols::clean_staves;
    use crate::{BinaryImage, detect_staves};

    fn meaning(text: &str, german: bool) -> ((char, i32), &'static str, Option<(char, i32)>) {
        let h = harmony(text, german).expect("known chord symbol");
        (h.root, h.kind, h.bass)
    }

    #[test]
    fn a_g_is_closed_on_the_right() {
        let all: Vec<Letter> = fonts().into_iter().chain(chord_fonts()).flatten().collect();
        let of = |c: char| all.iter().filter(move |l| l.char == c && l.height > 14);
        assert!(of('C').count() > 5 && of('G').count() > 5);
        for (c, closed) in [('C', false), ('G', true)] {
            let wrong = of(c).filter(|l| closed_on_the_right(l) == Some(!closed)).count();
            let sure = of(c).filter(|l| closed_on_the_right(l) == Some(closed)).count();
            assert_eq!(wrong, 0, "{c}");
            assert!(sure * 4 >= of(c).count() * 3, "{c}: {sure} of {}", of(c).count());
        }
        assert_eq!(closed_on_the_right(&Letter::new(' ', 9, 9, vec![0.0; 81])), None);
        // A slash that touches a C
        let c = of('C').find(|l| closed_on_the_right(l) == Some(false)).unwrap();
        let (w, h) = (c.width.max(c.height) + 5, c.height);
        let slash = |x: usize, y: usize| x + 5 >= w && (x + 5 - w) * h / 5 <= h - y;
        let at = |i: usize| match (i % w, i / w) {
            (x, y) if x < c.width => c.ink[y * c.width + x],
            (x, y) => f32::from(slash(x, y)),
        };
        let both = Letter::new(' ', c.top, w, (0..w * h).map(at).collect());
        assert_eq!(closed_on_the_right(&both), None);
    }

    #[test]
    fn an_e_has_a_foot_and_a_b_has_bowls() {
        type Check = fn(&Letter) -> Option<bool>;
        let all: Vec<Letter> = fonts().into_iter().chain(chord_fonts()).flatten().collect();
        let cases: [(char, Check, bool); 4] = [
            ('E', has_bowls, false),
            ('B', has_bowls, true),
            ('E', has_foot, true),
            ('F', has_foot, false),
        ];
        for (c, check, right) in cases {
            let of = || all.iter().filter(|l| l.char == c && l.height > 14);
            let sure = of().filter(|l| check(l) == Some(right)).count();
            assert_eq!(of().filter(|l| check(l) == Some(!right)).count(), 0, "{c}");
            assert!(
                of().count() > 5 && sure * 4 >= of().count() * 3,
                "{c}: {sure} of {}",
                of().count()
            );
        }
        let none = Letter::new(' ', 9, 9, vec![0.0; 81]);
        assert_eq!((has_bowls(&none), has_foot(&none)), (None, None));
    }

    #[test]
    fn typed_names() {
        let typed = [
            "Bb7", "F#m7b5", " bb ", "G/b", "(Eb)", "C7(b9)", "D / F#", "N.C.", "2. Solo", "",
        ];
        let text = [
            "B♭7",
            "F♯m7♭5",
            "b♭",
            "G/b",
            "(E♭)",
            "C7(♭9)",
            "D/F♯",
            "N.C.",
            "2. Solo",
            "",
        ];
        assert_eq!(typed.map(typed_chord), text);
    }

    /// A fourth that is resolved is written with a dash.
    #[test]
    fn suspensions() {
        assert_eq!(typed_chord("E4-3"), "E4–3");
        assert_eq!(meaning("E4–3", false), (('E', 0), "suspended-fourth", None));
        assert_eq!(harmony("D9–8", false).unwrap().degrees, [("add", 9, 0)]);
        assert_eq!(typed_chord("F-7"), "F-7", "no digit before it");
    }

    #[test]
    fn english_names() {
        assert_eq!(meaning("F♯m7", false), (('F', 1), "minor-seventh", None));
        assert_eq!(meaning("B♭", false), (('B', -1), "major", None));
        assert_eq!(meaning("B7", false), (('B', 0), "dominant", None));
        assert_eq!(meaning("C/B♭", false), (('C', 0), "major", Some(('B', -1))));
        assert_eq!(meaning("(A)", false), (('A', 0), "major", None));
        assert_eq!(meaning("G6/9", false), (('G', 0), "major-sixth", None));
        assert_eq!(harmony("Cadd9", false).unwrap().degrees, [("add", 9, 0)]);
    }

    #[test]
    fn german_names() {
        assert_eq!(meaning("Hm", true), (('B', 0), "minor", None));
        assert_eq!(meaning("B", true), (('B', -1), "major", None));
        assert_eq!(meaning("a", true), (('A', 0), "minor", None));
        assert_eq!(meaning("e7", true), (('E', 0), "minor-seventh", None));
        assert_eq!(meaning("D/H", true), (('D', 0), "major", Some(('B', 0))));
        assert_eq!(harmony("a", true).unwrap().ending, "m");
    }

    #[test]
    fn other_text_means_nothing() {
        for text in ["", "J7", "Cx", "C/", "C/m", "♯", "Am7/"] {
            assert_eq!(harmony(text, false), None, "{text}");
        }
    }

    #[test]
    fn symbols_between_a_voice_and_the_piano() {
        let letters = &chord_fonts()[0];
        let letter = |c: char| letters.iter().find(|l| l.char == c).unwrap();
        // Three staves with symbols above the second one and the lines at their left end
        let mut page = Drawing::staff();
        for step in [14, 16, 18, 20, 22, -28, -26, -24, -22, -20] {
            page.line((40.0, page.y(step)), (1360.0, page.y(step)), 2.0);
        }
        page.print(letter('H'), (38.0, page.y(9)), 30.0);
        page.print(letter('H'), (38.0, page.y(-12)), 30.0);
        for (k, c) in "CFGA".chars().enumerate() {
            page.print(letter(c), (400.0 + 200.0 * k as f32, page.y(8)), 30.0);
        }
        let level = page.level();
        let views = clean_staves(&level, &detect_staves(&BinaryImage::from_level(&level)));
        let found = |joints: [Joint; 2]| {
            let all = detect_chords(&level, &views, &System::from_joints(&joints));
            all.into_iter().map(|c| (c.staff, c.text)).collect::<Vec<_>>()
        };
        let expected = ["C", "F", "G", "A"].map(|t| (1, t.to_string()));
        assert_eq!(found([Joint::System, Joint::Part]), expected);
        // Single voices
        assert!(found([Joint::System; 2]).is_empty());
        // They can also be between the staves of one instrument.
        assert_eq!(found([Joint::Part; 2]), expected);
    }

    /// Prints words with these capitals in this font, each beginning at its column on the same line.
    fn print_words(page: &mut Drawing, font: usize, words: &[(f32, &str)], high: f32) {
        print_row(page, font, words, high, 10);
    }

    /// The same on any line
    fn print_row(page: &mut Drawing, font: usize, words: &[(f32, &str)], high: f32, step: i32) {
        let letters = &chord_fonts()[font];
        let capital = capital_height(letters);
        let k = high / capital;
        for &(mut x, word) in words {
            for c in word.chars() {
                let l = match c {
                    '♯' => sign('♯', &SHARP.1, capital),
                    '♭' => sign('♭', &FLAT.1, capital),
                    _ => letters.iter().find(|l| l.char == c).unwrap().clone(),
                };
                // A sharp is higher than the letters and reaches below them.
                let (size, below) = if c == '♯' { (1.4, 0.4 * high) } else { (1.0, 0.0) };
                let (w, h) = (l.width as f32 * k * size, l.height as f32 * k * size);
                let top = page.y(step) + below - l.top as f32 * k * size;
                page.print(&l, (x + w / 2.0, top + h / 2.0), h);
                x += w - 1.5 * HALO as f32 * k;
            }
        }
    }

    /// Prints letters of this size, raised by a share of the height of the capitals, and returns their right end.
    fn print_part(page: &mut Drawing, font: usize, x: f32, text: &str, (high, size, raised): (f32, f32, f32)) -> f32 {
        let letters = &chord_fonts()[font];
        let capital = capital_height(letters);
        let k = high * size / capital;
        text.chars().fold(x, |x, c| {
            let l = match c {
                '♯' => sign('♯', &SHARP.1, capital),
                '♭' => sign('♭', &FLAT.1, capital),
                _ => letters.iter().find(|l| l.char == c).unwrap().clone(),
            };
            let (w, h) = (l.width as f32 * k, l.height as f32 * k);
            let top = page.y(11) - raised * high - l.top as f32 * k;
            page.print(&l, (x + w / 2.0, top + h / 2.0), h);
            x + w - 1.5 * HALO as f32 * k
        })
    }

    fn texts_above_the_staff(level: &GrayImage) -> Vec<String> {
        let views = clean_staves(level, &detect_staves(&BinaryImage::from_level(level)));
        let found = detect_chords(level, &views, &System::from_joints(&[]));
        found.into_iter().map(|c| c.text).collect()
    }

    #[test]
    fn sharps_suffixes_and_basses() {
        let mut page = Drawing::staff();
        let words = ["F♯m", "B", "Gsus4", "E/A", "A", "C♯m"];
        let places: Vec<(f32, &str)> = (0..).map(|i| 150.0 + 180.0 * i as f32).zip(words).collect();
        print_words(&mut page, 0, &places, 26.0);
        assert_eq!(texts_above_the_staff(&page.level()), words);
    }

    #[test]
    fn signs_much_higher_than_their_letters() {
        let high = 26.0;
        let mut page = Drawing::staff();
        for (k, (letter, sign, (size, raised), suffix)) in [
            ("F", "♯", (2.0, -0.6), "m"),
            ("E", "♭", (1.7, -0.15), ""),
            ("B", "♭", (1.7, -0.15), "m"),
            ("A", "", (1.0, 0.0), "m"),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 150.0 + 250.0 * k as f32;
            let x = print_part(&mut page, 0, x, letter, (high, 1.0, 0.0));
            let x = print_part(&mut page, 0, x, sign, (high, size, raised));
            print_part(&mut page, 0, x, suffix, (high, 1.0, 0.0));
        }
        assert_eq!(texts_above_the_staff(&page.level()), ["F♯m", "E♭", "B♭m", "Am"]);
    }

    #[test]
    fn a_raised_sharp_above_the_next_letter() {
        let texts = |suffix: &str| {
            let high = 30.0;
            let mut page = Drawing::staff();
            for (k, letter) in ["G", "D", "F"].into_iter().enumerate() {
                let x = print_part(&mut page, 0, 150.0 + 250.0 * k as f32, letter, (high, 1.0, 0.0));
                print_part(&mut page, 0, x + 2.0, "♯", (high, 0.95, 0.85));
                print_part(&mut page, 0, x + 2.0, suffix, (high, 0.74, 0.0));
            }
            print_part(&mut page, 0, 950.0, "A", (high, 1.0, 0.0));
            texts_above_the_staff(&page.level())
        };
        assert_eq!(texts("m"), ["G♯m", "D♯m", "F♯m", "A"]);
        assert_eq!(texts(""), ["G♯", "D♯", "F♯", "A"]);
    }

    #[test]
    fn some_notes_are_rare() {
        assert!(is_rare('F', '♭') && is_rare('e', '♯'));
        assert!(!is_rare('E', '♭') && !is_rare('F', '♯') && !is_rare('E', 'm'));
    }

    #[test]
    fn a_soft_print() {
        let mut page = Drawing::staff();
        let words = ["B", "Gsus4", "E/A", "D", "Dm7", "Em"];
        let places: Vec<(f32, &str)> = (0..).map(|i| 150.0 + 180.0 * i as f32).zip(words).collect();
        print_words(&mut page, 3, &places, 26.0);
        let mut level = page.level();
        // The staff stays sharp.
        let above = image::imageops::crop_imm(&level, 0, 0, level.width(), 235).to_image();
        image::imageops::replace(&mut level, &image::imageops::blur(&above, 2.1), 0, 0);
        assert_eq!(texts_above_the_staff(&level), words);
    }

    #[test]
    fn two_symbols_close_together() {
        let mut page = Drawing::staff();
        let words = [
            (150.0, "E/B"),
            (208.0, "A"),
            (400.0, "D"),
            (600.0, "G"),
            (800.0, "A"),
            (1000.0, "E"),
        ];
        print_words(&mut page, 0, &words, 26.0);
        assert_eq!(texts_above_the_staff(&page.level()), words.map(|w| w.1));
    }

    #[test]
    fn measure_numbers_are_no_symbols() {
        for font in 1..4 {
            let mut page = Drawing::staff();
            let words = ["84", "85", "86", "87", "8", "3"];
            let places: Vec<(f32, &str)> = (0..).map(|i| 150.0 + 180.0 * i as f32).zip(words).collect();
            print_words(&mut page, font, &places, 24.0);
            assert!(texts_above_the_staff(&page.level()).is_empty(), "{font}");
        }
    }

    #[test]
    fn letters_among_fingerings_are_digits_too() {
        let texts = |digits: &[&str]| {
            let mut page = Drawing::staff();
            print_words(&mut page, 2, &[(150.0, "B"), (450.0, "E")], 24.0);
            let places = (0..).map(|i| 120.0 + 70.0 * i as f32).zip(digits.iter().copied());
            let places: Vec<(f32, &str)> = places.collect();
            for step in [15, 19] {
                print_row(&mut page, 2, &places, 24.0, step);
            }
            texts_above_the_staff(&page.level())
        };
        assert_eq!(texts(&["3", "2"]).len(), 2);
        assert!(texts(&["3", "2", "5"].repeat(5)).is_empty());
    }

    #[test]
    fn the_same_letter_everywhere_is_another_sign() {
        let mut page = Drawing::staff();
        print_words(&mut page, 2, &[150.0, 400.0, 700.0].map(|x| (x, "B")), 24.0);
        assert!(texts_above_the_staff(&page.level()).is_empty());
        // Words, too
        let texts = |last: &str| {
            let mut page = Drawing::staff();
            print_words(&mut page, 2, &[(150.0, "Dm"), (400.0, "Dm"), (700.0, last)], 24.0);
            texts_above_the_staff(&page.level())
        };
        assert!(texts("Dm").is_empty());
        assert_eq!(texts("A"), ["Dm", "Dm", "A"]);
    }

    #[test]
    fn another_sign_close_before_a_symbol() {
        let mut page = Drawing::staff();
        let words = [(150.0, "D"), (400.0, "G"), (700.0, "E"), (1000.0, "Dm")];
        print_words(&mut page, 0, &words, 26.0);
        let end = print_part(&mut page, 0, 540.0, "gu", (26.0, 1.0, 0.1));
        print_words(&mut page, 0, &[(end + 12.0, "A")], 26.0);
        assert_eq!(texts_above_the_staff(&page.level()).len(), 5);
    }

    fn piece((x0, x1): (usize, usize), (y0, y1): (usize, usize)) -> Piece {
        let id = 1 + (x0 + 500 * y0) as u32;
        Piece { x0, x1, y0, y1, id }
    }

    /// Empty strip with these pieces
    fn strip_with(pieces: Vec<Piece>) -> Strip {
        let paper = GrayImage::from_pixel(500, 200, image::Luma([255]));
        let mut strip = Strip::of_image(&paper, 0, (0.0, 20.0), &[], 3.4);
        strip.pieces = pieces;
        strip
    }

    fn columns(strip: Strip) -> Vec<(usize, usize)> {
        let groups = groups(&[strip], Some(30.0));
        groups.iter().map(|g| (g.x0, g.x1)).collect()
    }

    #[test]
    fn frames_join_nothing() {
        let digit = piece((50, 70), (45, 75));
        // A word above and a symbol below, both beside the frame
        let beside = [piece((95, 120), (20, 50)), piece((95, 120), (70, 100))];
        let mut strip = strip_with([vec![piece((40, 90), (35, 85)), digit], beside.to_vec()].concat());
        for y in 35..85 {
            (40..90).for_each(|x| strip.ink[y * 500 + x] = f32::from(!(43..87).contains(&x) || !(38..82).contains(&y)));
        }
        assert_eq!(columns(strip), [(95, 120); 2]);
        // An arc around a symbol hides nothing.
        let arc = strip_with(vec![piece((40, 90), (35, 85)), digit]);
        assert_eq!(columns(arc), [(50, 70)]);
    }

    #[test]
    fn the_dots_of_a_raster_join_nothing() {
        let letters = [piece((100, 120), (50, 80)), piece((200, 220), (50, 80))];
        let dots = (80..260)
            .step_by(8)
            .flat_map(|x| [55, 65, 75].map(|y| piece((x, x + 2), (y, y + 2))));
        let strip = strip_with(letters.into_iter().chain(dots).collect());
        assert_eq!(columns(strip), [(100, 120), (200, 220)]);
    }

    #[test]
    fn the_parts_of_a_pale_letter_belong_together() {
        let after = |mut pieces: Vec<Piece>| {
            mend(&mut pieces, 30.0);
            pieces.iter().map(|p| (p.x0, p.x1, p.y0, p.y1)).collect::<Vec<_>>()
        };
        // An F without the thin parts of its stem
        let f = [((100, 122), (50, 54)), ((102, 110), (57, 67)), ((100, 108), (71, 80))];
        assert_eq!(after(f.map(|(x, y)| piece(x, y)).to_vec()), [(100, 122, 50, 80)]);
        // Two small letters
        let letters = vec![piece((100, 115), (62, 80)), piece((115, 130), (56, 80))];
        assert_eq!(after(letters).len(), 2);
        // A letter and dirt below it
        let dirt = vec![piece((100, 120), (50, 80)), piece((105, 109), (82, 85))];
        assert_eq!(after(dirt).len(), 2);
    }

    #[test]
    fn dirt_above_a_letter_joins_nothing_else() {
        let parts = [
            piece((100, 112), (50, 80)),
            piece((108, 113), (44, 47)),
            piece((118, 130), (44, 80)),
        ];
        assert_eq!(columns(strip_with(parts.to_vec())), [(100, 130), (108, 113)]);
    }

    #[test]
    fn a_letter_above_a_diagram_is_not_part_of_it() {
        let over = |width: usize| {
            let below = piece((100, 100 + width), (81, 100));
            columns(strip_with(vec![below, piece((125, 145), (52, 80))])).len()
        };
        assert_eq!(over(140), 2);
        assert_eq!(over(55), 1, "a joined letter below a raised sharp");
    }

    #[test]
    fn a_sharp_can_begin_above_its_letter() {
        let letter = piece((100, 120), (50, 80));
        let of = |x, y| columns(strip_with(vec![letter, piece((x, x + 15), (y, y + 27))])).len();
        assert_eq!(of(115, 24), 1);
        assert_eq!(of(115, 10), 2, "too high");
        assert_eq!(of(130, 24), 2, "too far");
    }

    #[test]
    fn an_upright_accent_is_close_to_its_note() {
        let strip = strip_with(vec![piece((100, 120), (50, 72))]);
        let all = groups(&[strip], None);
        let over = |y| is_accent(&all[0], [piece((98, 124), (y, y + 30))].iter());
        assert!(over(76));
        assert!(!over(90));
        let beam = piece((40, 300), (76, 90));
        assert!(!is_accent(&all[0], [beam].iter()));
    }

    #[test]
    fn an_upright_accent_has_no_bar() {
        let (w, h) = (20, 24);
        let has_bar = |bar: bool| {
            let mut strip = strip_with(vec![piece((100, 100 + w), (50, 50 + h))]);
            for y in 0..h {
                // The right leg is thicker.
                let (left, right) = (10 - 10 * y / h, 9 + 7 * y / h);
                let between = |x: &usize| bar && (15..17).contains(&y) && (left..right).contains(x);
                let dark = |x: &usize| (left..left + 2).contains(x) || (right..right + 4).contains(x) || between(x);
                (0..w)
                    .filter(dark)
                    .for_each(|x| strip.ink[(50 + y) * strip.width + 100 + x] = 1.0);
            }
            let all = groups(std::slice::from_ref(&strip), None);
            has_bar(&strip, &all[0])
        };
        assert!(has_bar(true));
        assert!(!has_bar(false));
    }

    #[test]
    fn words_go_on_with_letters_that_reach_out() {
        let strip = strip_with(vec![piece((100, 120), (150, 170))]);
        let all = groups(&[strip], None);
        assert!(continues(&all[0], &piece((123, 140), (150, 200))));
        assert!(!continues(&all[0], &piece((140, 160), (150, 200))), "another word");
        assert!(!continues(&all[0], &piece((105, 110), (172, 200))), "a stem below");
    }

    #[test]
    fn chords_without_a_third() {
        for text in ["G(no3)", "G(no3rd)"] {
            assert_eq!(harmony(text, false).unwrap().degrees, [("subtract", 3, 0)], "{text}");
        }
        assert_eq!(harmony("Am7(add4)", false).unwrap().degrees, [("add", 4, 0)]);
        assert_eq!(harmony("C9sus4", false).unwrap().root, ('C', 0));
    }

    /// A line with a stroke at each of the columns, read as a text with one letter per stroke.
    fn reading(columns: &[usize], text: &str, score: f32) -> Reading {
        let (width, height) = (40, 12);
        let mut ink = vec![0.0; width * height];
        for y in 2..10 {
            columns.iter().for_each(|x| ink[y * width + x] = 1.0);
        }
        let hits = columns.iter().enumerate().map(|(shape, &x)| Hit { shape, x, dy: 0 });
        Reading {
            score,
            text: text.into(),
            baseline: 0.0,
            hits: hits.collect(),
            line: Line {
                faint: Vec::new(),
                width,
                height,
                baseline: 10,
                dy: 0,
                ink,
            },
        }
    }

    /// Groups of one piece and their readings. None: another word
    fn row(places: &[(usize, usize, Option<&str>)]) -> (Vec<Group>, Vec<Option<Reading>>) {
        let pieces = places.iter().map(|&(x, y, _)| piece((x, x + 22), (y - 28, y)));
        let groups = pieces.map(|p| Group {
            strip: 0,
            x0: p.x0,
            x1: p.x1,
            y0: p.y0,
            y1: p.y1,
            pieces: vec![p],
        });
        let of = |&(_, y, text): &(usize, usize, Option<&str>)| {
            let baseline = y as f32;
            text.map(|text| Reading {
                baseline,
                ..reading(&[5], text, 0.7)
            })
        };
        (groups.collect(), places.iter().map(of).collect())
    }

    #[test]
    fn symbols_stand_in_one_row() {
        let left = |above: &[(usize, usize, Option<&str>)]| {
            let below = [(100, 100, Some("Fm")), (200, 100, Some("B♭")), (300, 100, Some("C"))];
            let (groups, mut read) = row(&[&below, above].concat());
            without_second_row(&groups, &mut read, 28.0);
            read.iter().flatten().map(|r| r.text.clone()).collect::<Vec<_>>()
        };
        assert_eq!(left(&[(190, 60, Some("Am"))]).len(), 3, "a word above a symbol");
        assert_eq!(
            left(&[(240, 60, Some("Am"))]).len(),
            4,
            "a symbol higher than the others"
        );
        let words = [(400, 60, None), (440, 60, None)];
        assert_eq!(
            left(&[&[(240, 60, Some("Am"))], &words[..]].concat()).len(),
            3,
            "lyrics"
        );
    }

    #[test]
    fn barlines_are_no_words() {
        let kept = |width: usize| {
            let (mut groups, mut read) = row(&[(100, 28, Some("F")), (200, 28, Some("B"))]);
            for x in [300, 400, 500, 600] {
                let p = piece((x, x + width), (0, 26));
                let (x0, x1, y0, y1) = (p.x0, p.x1, p.y0, p.y1);
                groups.push(Group {
                    pieces: vec![p],
                    strip: 0,
                    x0,
                    x1,
                    y0,
                    y1,
                });
                read.push(None);
            }
            without_text(&groups, &mut read, 0.5, true);
            read.iter().flatten().count()
        };
        assert_eq!(kept(4), 2);
        assert_eq!(kept(20), 0, "words");
    }

    #[test]
    fn measure_numbers_beside_symbols_are_no_small_letters() {
        let kept = |text| {
            let (groups, mut read) = row(&[(100, 60, Some("F")), (200, 60, Some("B♭")), (300, 60, Some(text))]);
            read[2].as_mut().unwrap().score = 0.45;
            without_text(&groups, &mut read, 0.5, true);
            read[2].is_some()
        };
        assert!(!kept("a11"));
        assert!(kept("A"), "a pale symbol");
    }

    #[test]
    fn unreadable_symbols_say_the_same_as_equal_ones() {
        let mut read = [
            Some(reading(&[5, 12, 20], "Dm7", 0.8)),
            Some(reading(&[7, 14, 22], "Em", 0.2)),
            Some(reading(&[7, 9, 30], "G7", 0.2)),
            Some(reading(&[6, 13, 21], "Bm7", 0.9)),
        ];
        same_print(&mut read, 0.5);
        let read = read.map(|r| r.unwrap());
        assert_eq!(read[1].text, "Bm7", "the best of those that look the same");
        assert_eq!(read[1].hits.iter().map(|h| h.x).collect::<Vec<_>>(), [7, 14, 22]);
        assert_eq!((read[2].text.as_str(), read[2].score), ("G7", 0.2), "looks different");
        assert_eq!(read[0].text, "Dm7", "well read ones stay");
    }
}

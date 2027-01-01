//! Names of the voices and instruments in front of the first system, such as "Soprano", "S" above "A" or "Piano". The paper
//! there is compared with the usual names. A name that cannot be read as a whole is left out.

use crate::accidentals::{AccidentalKind, drawing};
use crate::dewarp::sample;
use crate::directions::{Reader, Reading, Terms, lines};
use crate::letters::{Fits, Font, HALO, Letter, X_HEIGHT, printed, prose_fonts};
use crate::margin::{Blob, INK, Margin, Picture};
use crate::prose::{TextKind, TextLine};
use crate::staff::Staff;
use crate::symbols::coverage;
use crate::systems::System;
use crate::words::{Size, Words, cut, slanted};
use image::{GrayImage, Luma};
use std::cell::OnceCell;
use std::ops::Range;

/// Voices and instruments. Several of the same kind have a word of their own.
const NAMES: &str = "soprano sopranos alto altos tenor tenors bass basses baritone mezzo mezzosoprano treble descant solo soli \
    voice voices choir chorus women men girls boys children unison congregation cantor leader \
    piano keyboard organ harpsichord guitar harp accordion violin viola cello violoncello contrabass flute recorder oboe \
    clarinet bassoon saxophone trumpet horn trombone tuba timpani percussion drums strings handbells melody accompaniment \
    sopran sopranstimme alt tenöre bariton mezzosopran frauen männer kinder kinderchor frauenchor männerchor chor gemeinde \
    singstimme gesang vorsänger kantor oberstimme melodie klavier orgel gitarre harfe cembalo akkordeon violine geige \
    bratsche kontrabass flöte querflöte blockflöte klarinette fagott saxophon trompete posaune pauken schlagzeug streicher \
    begleitung canto basso tenore baritono coro voce pianoforte organo chitarra arpa violino flauto fagotto tromba corno \
    violins violas cellos flutes recorders oboes clarinets bassoons saxophones trumpets horns trombones guitars \
    violinen geigen bratschen celli flöten oboen klarinetten fagotte hörner trompeten bässe \
    violini viole violoncelli contrabbassi flauti oboi clarinetti fagotti corni trombe tromboni";
/// What else stands beside them, as in "Keyboard (for rehearsal only)"
const BESIDE: &str = "for rehearsal practice only optional ad lib. ossia zur probe nur in";
/// What stands before the key of an instrument, as in "Horn in F"
const IN: &str = "in";
const KEYS: &str = "ABCDEFGH";
const BETWEEN: &str = "and or und oder";
/// The voices from the highest to the lowest one. They are often numbered.
const INITIALS: &str = "SATB";
const NUMBERS: &str = "123";
/// Those of an instrument, and as strokes
const PARTS: &str = "1234";
const STROKE: &str = "I";

/// Paper in front of the first system
struct Paper {
    margin: Margin,
    /// Column in front of the staff that begins first, its place on the page, height of the first row there,
    /// slope of the rows and size of a pixel
    origin: f32,
    right: f32,
    top: f32,
    slope: f32,
    zoom: f32,
    /// Row of the middle of each staff and the column of its left end. They can lean on a photo.
    ends: Vec<(f32, f32)>,
}

impl Paper {
    /// Spacing of the staves on it, as in their views
    const SPACING: f32 = 20.0;
    /// Paper above and below the staves
    const BESIDE: f32 = 1.5;

    fn new(level: &GrayImage, staves: &[Staff]) -> Option<Paper> {
        /// Longest names in staff spacings, with the gap behind them
        const WIDTH: f32 = 30.0;
        let (first, last) = (staves.first()?, staves.last()?);
        let right = staves.iter().map(|s| s.x0).fold(f32::MAX, f32::min);
        let furthest = staves.iter().map(|s| s.x0).fold(right, f32::max);
        let spacing = first.spacing_at(right);
        let zoom = spacing / Self::SPACING;
        let top = first.y_at(-2.0, right) - Self::BESIDE * spacing;
        let end = last.y_at(2.0, right) + Self::BESIDE * spacing;
        let origin = (right.min(WIDTH * spacing) / zoom) as usize;
        let width = origin + ((furthest - right) / zoom) as usize;
        let height = ((end - top) / zoom).max(0.0) as usize;
        if (origin as f32) < Self::SPACING || height == 0 {
            return None;
        }
        let mut paper = Paper {
            margin: Margin {
                staff: 0,
                top: 0.0,
                width,
                height,
                ink: Vec::new(),
                spacing: Self::SPACING,
                is_cut: false,
            },
            origin: origin as f32,
            right,
            top,
            slope: first.slope_at(right),
            zoom,
            ends: Vec::new(),
        };
        let end = |s: &Staff| {
            let column = origin as f32 + (s.x0 - right) / zoom;
            (paper.row((s.x0, s.y_at(0.0, s.x0))), column)
        };
        paper.ends = staves.iter().map(end).collect();
        // Much larger pictures lose thin strokes if only one of their pixels counts.
        let n = zoom.round().clamp(1.0, 8.0) as u32;
        let image = GrayImage::from_fn(width as u32, height as u32, |u, v| {
            let place = |k: u32, a: u32| k as f32 + (a as f32 + 0.5) / n as f32;
            let all = (0..n * n).map(|k| paper.to_page(place(u, k % n), place(v, k / n)));
            let sum: f32 = all.map(|(x, y)| sample(level, x - 0.5, y - 0.5)).sum();
            Luma([(sum / (n * n) as f32).round() as u8])
        });
        paper.margin.ink = coverage(&image, Self::SPACING);
        Some(paper)
    }

    fn to_page(&self, u: f32, v: f32) -> (f32, f32) {
        let x = (u - self.origin) * self.zoom;
        (self.right + x, self.top + v * self.zoom + self.slope * x)
    }

    /// Row of a place on the page
    fn row(&self, (x, y): (f32, f32)) -> f32 {
        (y - self.top - self.slope * (x - self.right)) / self.zoom
    }

    /// Column where the staff beside a row begins
    fn end(&self, row: f32) -> f32 {
        let far = |e: &&(f32, f32)| (e.0 - row).abs();
        let nearest = self.ends.iter().min_by(|a, b| far(a).total_cmp(&far(b)));
        nearest.map_or(self.margin.width as f32, |e| e.1)
    }

    /// Makes the ink of the letters as dark as that of the shapes they are compared with.
    fn darken(&mut self, words: &Words) {
        const DARK: f32 = 0.75;
        const MOST: f32 = 2.5;
        let (width, b) = (self.margin.width, words.all);
        let rows = (b.y0.saturating_sub(2)..(b.y1 + 2).min(self.margin.height)).map(|y| y * width);
        let places: Vec<usize> = rows
            .flat_map(|y| y + b.x0.saturating_sub(2)..y + (b.x1 + 2).min(width))
            .collect();
        let ink = &mut self.margin.ink;
        let mut values: Vec<f32> = places.iter().map(|&i| ink[i]).filter(|v| *v >= INK).collect();
        values.sort_by(f32::total_cmp);
        let Some(dark) = values.get((DARK * values.len() as f32) as usize) else {
            return;
        };
        let factor = (1.0 / dark).clamp(1.0, MOST);
        places.iter().for_each(|&i| ink[i] = (factor * ink[i]).min(1.0));
    }

    /// Lines of letters, without the brackets and braces
    fn lines(&self) -> Vec<Vec<Words>> {
        const HIGHEST: f32 = 3.0;
        const NEAR: f32 = 0.3;
        /// Lower ones are specks, such as the end of a y.
        const LOWEST: f32 = 0.5;
        let (m, s) = (&self.margin, Self::SPACING);
        let is_letter = |b: &Blob| {
            let size = b.height().max(b.width());
            b.height() < HIGHEST * s
                && size > 0.12 * s
                && (b.x1 as f32) < self.end((b.y0 + b.y1) as f32 / 2.0) - NEAR * s
        };
        let blobs: Vec<Blob> = m.blobs().into_iter().filter(is_letter).collect();
        let mut out = lines(&blobs, s);
        out.retain(|l: &Vec<Words>| l.iter().any(|w| w.height() > LOWEST * s));
        out
    }
}

/// Line of a name
struct Line {
    text: String,
    /// Number of the voice if it is only an initial
    voice: Option<usize>,
    words: Vec<Blob>,
    /// Upper and lower end of the capitals
    rows: (f32, f32),
    score: f32,
}

fn reader() -> Reader {
    let words = |text: &'static str| text.split_whitespace();
    // A parenthesis is part of a word in italics: its lower end is no other than that of an f.
    let beside = || [BESIDE, BETWEEN].into_iter().flat_map(words);
    let signs = beside().flat_map(|w| [format!("({w}"), format!("{w})"), format!("({w})")]);
    let plain = words(NAMES).chain(beside()).map(str::to_string);
    Reader::with(Terms {
        words: plain.chain(signs).collect(),
        capitals: words(NAMES).collect(),
        between: words(BETWEEN).collect(),
        initials: Vec::new(),
    })
}

/// Is the word of a usual size beside the staves?
fn is_usual(w: &Words, r: &Reading) -> bool {
    (0.5..1.4).contains(&(w.height() / Paper::SPACING / r.size.capital))
}

/// Is the last letter a parenthesis? As in "only)", another one can reach just as far down.
fn closes(w: &Words) -> bool {
    const WIDTH: f32 = 0.55;
    const HIGH: f32 = 0.2;
    const BELOW: f32 = 0.12;
    let Some((last, others)) = w.letters.split_last().filter(|l| !l.1.is_empty()) else {
        return false;
    };
    let top = others.iter().map(|b| b.y0).min().unwrap_or(0) as f32;
    let height = last.height();
    let is_high = last.y0 as f32 - top < HIGH * height;
    is_high && last.y1 as f32 - foot(others) > BELOW * height && last.width() < WIDTH * height
}

/// Where most letters end
fn foot(letters: &[Blob]) -> f32 {
    let mut feet: Vec<usize> = letters.iter().map(|b| b.y1).collect();
    feet.sort();
    feet[(feet.len() - 1) / 2] as f32
}

/// Text and score of a word
fn read_word(reader: &Reader, m: &Margin, w: &Words) -> Option<(String, f32)> {
    /// Capital letters are all rather similar.
    const CAPITALS_LEAST: f32 = 0.3;
    let one = |w: &Words| {
        let clear = |r: &Reading| r.is_clear_name() && is_usual(w, r);
        let plain = reader.read_any(m, w).filter(clear);
        let capitals = Some(w)
            .filter(|w| w.is_even())
            .and_then(|w| reader.read_all_capitals(m, w));
        let capitals = capitals.filter(|r| clear(r) && (r.is_between() || r.score > CAPITALS_LEAST));
        let all = [plain, capitals].into_iter().flatten();
        all.max_by(|a, b| a.quality().total_cmp(&b.quality()))
    };
    let score = |r: &Reading| r.share().min(1.0);
    let within = w.without_parentheses().and_then(|(open, inner, close)| {
        let found = one(&inner)?;
        let sign = |on: bool, sign: &'static str| if on { sign } else { "" };
        // The lower end of a parenthesis is no period.
        let text = if close {
            found.text.trim_end_matches(['.', ','])
        } else {
            &found.text
        };
        let text = format!("{}{text}{}", sign(open, "("), sign(close, ")"));
        Some((found.quality(), text, score(&found)))
    });
    let own = one(w).map(|r| (r.quality(), r.text.trim_end_matches(',').to_string(), score(&r)));
    let best = [own, within].into_iter().flatten().max_by(|a, b| a.0.total_cmp(&b.0));
    best.map(|(_, mut text, score)| {
        if closes(w) && !text.ends_with(')') {
            text.push(')');
        }
        (text, score)
    })
}

/// Shapes of the letters of all fonts, sharp and soft
struct Shapes([Vec<Letter>; 2]);

impl Shapes {
    /// How far the letters are raised when they are compared
    const RAISED: [f32; 3] = [-0.7, 0.0, 0.7];

    fn new() -> Shapes {
        const EDGES: [f32; 2] = [0.35, 1.0];
        const BOLD: f32 = 1.2;
        /// They can be printed in italics, or lean a little on a photo.
        const SLANTS: [f32; 3] = [0.0, 0.1, 0.2];
        let used = |l: &Letter| l.char.is_ascii_uppercase() || l.char.is_ascii_digit();
        let letters: Vec<Letter> = prose_fonts().into_iter().flatten().filter(used).collect();
        let all: Vec<Letter> = SLANTS
            .iter()
            .flat_map(|&k| letters.iter().map(move |l| slanted(l, k)))
            .collect();
        Shapes(EDGES.map(|edge| printed(&all, edge, BOLD)))
    }

    /// Which of some letters has the shape of a blob? No other capital, or no other digit, may look more like it.
    fn read(&self, m: &Margin, b: &Blob, letters: &str) -> Option<Shape> {
        /// Least share, and how much of it the second best one can explain. If this is hardly anything, less is enough.
        const CLEAR: [(f32, f32); 2] = [(0.4, 0.85), (0.3, 0.5)];
        const OTHERS: f32 = 0.95;
        let mut best = vec![Shape::default(); letters.len()];
        for (edge, all) in self.0.iter().enumerate() {
            for l in all {
                let Some(place) = letters.find(l.char) else { continue };
                for raised in Self::RAISED {
                    let share = explained(m, b, l, raised);
                    if share > best[place].share {
                        best[place] = Shape { place, share, edge };
                    }
                }
            }
        }
        let own = *best.iter().max_by(|a, b| a.share.total_cmp(&b.share))?;
        let second = best.iter().filter(|s| s.place != own.place).map(|s| s.share);
        let second = second.fold(0.0, f32::max);
        let is_clear = CLEAR
            .iter()
            .any(|&(least, most)| own.share > least && second < most * own.share);
        (is_clear && self.others(m, b, letters, own.edge) < OTHERS * own.share).then_some(own)
    }

    /// Largest share that another capital or digit explains, printed with the same edge
    fn others(&self, m: &Margin, b: &Blob, letters: &str, edge: usize) -> f32 {
        let is_number = letters.contains('1');
        let others = self.0[edge]
            .iter()
            .filter(|l| !letters.contains(l.char) && l.char.is_ascii_digit() == is_number);
        let shares = others.flat_map(|l| Self::RAISED.map(|raised| explained(m, b, l, raised)));
        shares.fold(0.0, f32::max)
    }
}

/// One of some letters: its place among them, the share of the ink that it explains, and its edge
#[derive(Clone, Copy, Default)]
struct Shape {
    place: usize,
    share: f32,
    edge: usize,
}

/// Share of the ink of a blob that a letter explains if it is made as large
fn explained(m: &Margin, b: &Blob, l: &Letter, raised: f32) -> f32 {
    /// How narrow and how wide they can be printed. A 1 can have a foot or not.
    const WIDE: Range<f32> = 0.72..1.4;
    const WIDE_ONE: Range<f32> = 0.5..2.0;
    let (width, height) = (l.width - 2 * HALO, l.height - 2 * HALO);
    let zoom = b.height() / height as f32;
    let wide = b.width() / zoom / width as f32;
    let range = if l.char == '1' { WIDE_ONE } else { WIDE };
    let Some(words) = Words::new(&[*b]).filter(|_| range.contains(&wide)) else {
        return 0.0;
    };
    let capital = height as f32 / X_HEIGHT;
    let mut line = cut(m, &words, Size { capital, wide, raised });
    line.sharpen();
    let font = Font::without_prices(vec![l.clone()]);
    Fits::new(&line, &font, 0).most() / line.energy().max(1.0)
}

/// The initial of a voice, perhaps with its number and a period
fn read_initial(shapes: &Shapes, m: &Margin, w: &Words) -> Option<(String, usize)> {
    const DOT: f32 = 0.4;
    const OTHERS: f32 = 0.9;
    /// Largest gap between both, compared with their height
    const GAP: f32 = 0.7;
    const SIZE: Range<f32> = 0.8..2.2;
    let height = w.height();
    let (mut letters, dots): (Vec<Blob>, Vec<Blob>) = w.letters.iter().partition(|b| b.height() > DOT * height);
    if letters.len() > 2
        || !SIZE.contains(&(height / Paper::SPACING))
        || letters
            .windows(2)
            .any(|p| p[1].x0 as f32 - p[0].x1 as f32 > GAP * height)
    {
        return None;
    }
    let mut period = false;
    for d in dots {
        let is_period = |l: &Blob| d.x0 >= l.x1 && 2 * d.y0 > l.y0 + l.y1;
        match letters.iter().position(|l| d.x0 < l.x1 && l.x0 < d.x1) {
            // Part of a letter that is broken
            Some(k) => letters[k] = letters[k].with(d),
            None if letters.last().is_some_and(is_period) => period = true,
            None => return None,
        }
    }
    let (first, second) = (letters.first()?, letters.get(1));
    let voice = shapes.read(m, first, INITIALS);
    // The period can touch the letter. An R is no B with a period.
    let without = |share: f32| Blob {
        x1: first.x1 - (share * first.width()) as usize,
        ..*first
    };
    let shares = [0.15, 0.2, 0.25, 0.3]
        .into_iter()
        .filter(|_| second.is_none() && !period);
    let with_period = shares.filter_map(|k| shapes.read(m, &without(k), INITIALS));
    let with_period = with_period.max_by(|a, b| a.share.total_cmp(&b.share));
    let with_period = with_period.filter(|s| shapes.others(m, first, INITIALS, s.edge) < OTHERS * s.share);
    let voice = match (voice, with_period) {
        (Some(a), Some(b)) if b.share > 1.1 * a.share => {
            period = true;
            b
        }
        (Some(a), _) => a,
        (None, b) => {
            period = true;
            b?
        }
    };
    let number = second.map(|b| shapes.read(m, b, NUMBERS)).map(|n| n.map(|n| n.place));
    let voice = voice.place;
    let mut text = INITIALS[voice..=voice].to_string();
    if let Some(number) = number {
        let number = number?;
        text += &NUMBERS[number..=number];
    }
    if period {
        text.push('.');
    }
    Some((text, voice))
}

/// Is a sign as high as the capitals of its line?
fn is_capital(b: &Blob, high: f32) -> bool {
    (0.75..1.3).contains(&(b.height() / high))
}

/// The number of an instrument, as in "Violin 1", "Violin II" or "1. Violine". `high`: height of the capitals
fn read_number(shapes: &Shapes, m: &Margin, w: &Words, high: f32) -> Option<String> {
    const DOT: f32 = 0.4;
    /// More strokes are another sign.
    const STROKES: usize = 3;
    let (mut signs, mut dots) = (w.letters.clone(), Vec::new());
    signs.retain(|b| {
        let is_sign = b.height() > DOT * high;
        dots.extend((!is_sign).then_some(*b));
        is_sign
    });
    let last = signs.last()?;
    let is_period = |d: &Blob| d.x0 >= last.x1 && 2 * d.y0 > last.y0 + last.y1;
    if signs.len() > STROKES
        || dots.len() > 1
        || !dots.iter().all(is_period)
        || !signs.iter().all(|b| is_capital(b, high))
    {
        return None;
    }
    let share = |signs: &[Blob], letters: &str| -> Option<(f32, String)> {
        let read = signs.iter().map(|b| {
            shapes
                .read(m, b, letters)
                .map(|s| (s.share, &letters[s.place..=s.place]))
        });
        let read = read.collect::<Option<Vec<_>>>()?;
        let least = read.iter().map(|r| r.0).fold(f32::MAX, f32::min);
        Some((least, read.iter().map(|r| r.1).collect()))
    };
    let mut all = vec![share(&signs, STROKE)];
    if let [sign] = signs[..] {
        all.push(share(&signs, PARTS));
        // The feet of several strokes touch each other.
        all.extend((2..=STROKES).map(|n| {
            let column = |k: usize| sign.x0 + (sign.x1 - sign.x0) * k / n;
            let part = |k: usize| Blob {
                x0: column(k),
                x1: column(k + 1),
                ..sign
            };
            share(&(0..n).map(part).collect::<Vec<_>>(), STROKE)
        }));
    }
    let best = all.into_iter().flatten().max_by(|a, b| a.0.total_cmp(&b.0))?;
    Some(best.1 + if dots.is_empty() { "" } else { "." })
}

/// The key of an instrument, as in "Horn in F" or "Clarinet in B♭"
fn read_key(shapes: &Shapes, m: &Margin, w: &Words, high: f32) -> Option<String> {
    const LIKE: f32 = 0.4;
    let (first, rest) = w.letters.split_first()?;
    if !is_capital(first, high) || rest.len() > 1 {
        return None;
    }
    let key = shapes.read(m, first, KEYS)?;
    let signs = [(AccidentalKind::Flat, "♭"), (AccidentalKind::Sharp, "♯")];
    let sign = rest.first().map(|b| {
        let own = m.picture(b);
        let like = |k: AccidentalKind| Picture::of_rows(drawing(k).1).likeness(&own);
        let all = signs.iter().map(|&(k, text)| (like(k), text));
        all.filter(|a| a.0 >= LIKE).max_by(|a, b| a.0.total_cmp(&b.0))
    });
    let sign = match sign {
        Some(read) => read?.1,
        None => "",
    };
    Some(format!("{}{sign}", &KEYS[key.place..=key.place]))
}

fn read_line((reader, shapes): &(Reader, Shapes), m: &Margin, words: &[Words]) -> Option<Line> {
    let letters: Vec<Blob> = words.iter().flat_map(|w| &w.letters).copied().collect();
    let all = Words::new(&letters)?;
    let rows = (all.all.y0 as f32, foot(&letters));
    if let Some((text, voice)) = read_initial(shapes, m, &all) {
        return Some(Line {
            text,
            voice: Some(voice),
            words: vec![all.all],
            rows,
            score: 1.0,
        });
    }
    let high = rows.1 - rows.0;
    let mut read: Vec<(String, f32)> = Vec::new();
    let mut is_name = false;
    let is_in = |text: &str| text.eq_ignore_ascii_case(IN);
    for (k, w) in words.iter().enumerate() {
        let after_in = k > 1 && is_in(&read[k - 1].0);
        let special = if after_in {
            read_key(shapes, m, w, high)
        } else {
            // In front of the name, it has a period.
            read_number(shapes, m, w, high).filter(|n| words.len() > 1 && (k > 0 || n.ends_with('.')))
        };
        let own = match special {
            Some(text) => (text, 1.0),
            None => {
                let word = read_word(reader, m, w)?;
                is_name |= !is_in(&word.0);
                word
            }
        };
        read.push(own);
    }
    if !is_name || read.last().is_some_and(|r| is_in(&r.0)) {
        return None;
    }
    Some(Line {
        text: read.iter().map(|r| r.0.as_str()).collect::<Vec<_>>().join(" "),
        voice: None,
        words: words.iter().map(|w| w.all).collect(),
        rows,
        score: read.iter().map(|r| r.1).fold(1.0, f32::min),
    })
}

/// The lines of the names from top to bottom
pub(crate) fn detect_part_names(level: &GrayImage, staves: &[Staff], systems: &[System]) -> Vec<TextLine> {
    /// Largest gap between a name and the staff that begins first
    const GAP: f32 = 8.0;
    /// How far the middle of a name can be from the middle of its staves
    const ASIDE: f32 = 1.2;
    let Some(system) = systems.first() else {
        return Vec::new();
    };
    let Some(mut paper) = Paper::new(level, &staves[system.staves.clone()]) else {
        return Vec::new();
    };
    let s = Paper::SPACING;
    // Upper and lower line of each instrument
    let parts = system.parts.iter().map(|p| {
        let y = |i: usize, t: f32| paper.row((staves[i].x0, staves[i].y_at(t, staves[i].x0)));
        (y(p.start, -2.0), y(p.end - 1, 2.0))
    });
    let parts: Vec<(f32, f32)> = parts.collect();
    let mut names: Vec<Vec<Vec<Words>>> = vec![Vec::new(); parts.len()];
    let all = paper.lines();
    all.iter().flatten().for_each(|w| paper.darken(w));
    let m = &paper.margin;
    for line in all {
        let Some(all) = line.iter().map(|w| w.all).reduce(Blob::with) else {
            continue;
        };
        let y = (all.y0 + all.y1) as f32 / 2.0;
        let outside = |p: &(f32, f32)| (p.0 - y).max(y - p.1).max(0.0);
        let nearest = (0..parts.len()).min_by(|&a, &b| outside(&parts[a]).total_cmp(&outside(&parts[b])));
        if let Some(k) = nearest.filter(|&k| outside(&parts[k]) < Paper::BESIDE * s) {
            names[k].push(line);
        }
    }
    let known = OnceCell::new();
    let mut read: Vec<Line> = Vec::new();
    for (lines, part) in names.iter().zip(&parts) {
        let Some(all) = lines.iter().flatten().map(|w| w.all).reduce(Blob::with) else {
            continue;
        };
        let aside = (all.y0 + all.y1) as f32 / 2.0 - (part.0 + part.1) / 2.0;
        if paper.origin - all.x1 as f32 > GAP * s || aside.abs() > ASIDE * s {
            continue;
        }
        let known = known.get_or_init(|| (reader(), Shapes::new()));
        let own: Option<Vec<Line>> = lines.iter().map(|l| read_line(known, m, l)).collect();
        read.extend(own.unwrap_or_default());
    }
    read.sort_by(|a, b| a.rows.0.total_cmp(&b.rows.0));
    // Any stroke looks a little like one of few letters. Those of a choir confirm each other.
    let voices: Vec<usize> = read.iter().filter_map(|l| l.voice).collect();
    if voices.len() < 2 || !voices.is_sorted() {
        read.retain(|l| l.voice.is_none());
    }
    let text = |l: Line| {
        let y = (l.rows.0 + l.rows.1) / 2.0;
        let place = |b: &Blob| {
            let (x, y) = paper.to_page((b.x0 + b.x1) as f32 / 2.0, y);
            [x, y, b.width() / 2.0 * paper.zoom]
        };
        let all = l.words.iter().copied().reduce(Blob::with)?;
        let [x, y, half_width] = place(&all);
        Some(TextLine {
            words: l.words.iter().map(place).collect(),
            text: l.text,
            kind: TextKind::Name,
            verse: None,
            x,
            y,
            half_width,
            half_height: (l.rows.1 - l.rows.0) / 2.0 * paper.zoom,
            score: l.score,
            manual: false,
        })
    };
    read.into_iter().filter_map(text).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::letters::fonts;
    use crate::staff::{LINES, Polyline};

    const SPACING: f32 = 20.0;
    /// Left end of the staves
    const LEFT: f32 = 400.0;

    /// Height of the middle line of a staff
    fn middle(staff: usize) -> f32 {
        100.0 + 180.0 * staff as f32
    }

    /// Reads texts whose right ends are given as well as the middle of their capitals. `parts`: staves of each instrument
    fn read(parts: &[usize], texts: &[(&str, f32, f32)]) -> Vec<TextLine> {
        find(parts, &print(parts, texts, 1, 1.0))
    }

    /// `gap`: between the letters, `dark`: how dark their ink is
    fn print(parts: &[usize], texts: &[(&str, f32, f32)], gap: i32, dark: f32) -> GrayImage {
        print_in(0, parts, texts, gap, dark)
    }

    /// `font`: its number
    fn print_in(font: usize, parts: &[usize], texts: &[(&str, f32, f32)], gap: i32, dark: f32) -> GrayImage {
        let count: usize = parts.iter().sum();
        let mut level = GrayImage::from_pixel(1000, middle(count) as u32, Luma([255]));
        // Bracket in front of the staves
        for (x, y) in (384..390).flat_map(|x| (60..middle(count - 1) as u32 + 40).map(move |y| (x, y))) {
            level.put_pixel(x, y, Luma([0]));
        }
        let letters = &fonts()[font];
        for &(text, right, y) in texts {
            let widths = text.chars().map(|c| match letters.iter().find(|l| l.char == c) {
                Some(l) => (Some(l), (l.width as i32 + gap) as usize),
                None => (None, 8),
            });
            let all: Vec<_> = widths.collect();
            let mut x = right as usize - all.iter().map(|a| a.1).sum::<usize>();
            for (letter, width) in all {
                for (i, v) in letter.iter().flat_map(|l| l.ink.iter().enumerate()) {
                    let l = letter.expect("it has ink");
                    let row = y as i32 + 9 - l.top + (i / l.width) as i32;
                    let pixel = &mut level.get_pixel_mut((x + i % l.width) as u32, row as u32).0[0];
                    *pixel = (*pixel).min((255.0 * (1.0 - dark * v)) as u8);
                }
                x += width;
            }
        }
        level
    }

    fn find(parts: &[usize], level: &GrayImage) -> Vec<TextLine> {
        find_with(parts, level, 0.0)
    }

    /// `lean`: how much further to the right each staff begins than the one above it
    fn find_with(parts: &[usize], level: &GrayImage, lean: f32) -> Vec<TextLine> {
        let count: usize = parts.iter().sum();
        let line = |y: f32| Polyline {
            points: vec![(LEFT, y), (980.0, y)],
        };
        let staff = |i: usize| Staff {
            lines: std::array::from_fn(|k| line(middle(i) + (k as f32 - (LINES / 2) as f32) * SPACING)),
            spacing: vec![(LEFT, SPACING), (980.0, SPACING)],
            x0: LEFT + lean * i as f32,
            x1: 980.0,
            thickness: 2.0,
            confidence: 1.0,
            single: false,
        };
        let staves: Vec<Staff> = (0..count).map(staff).collect();
        let mut from = 0;
        let part = |n: &usize| {
            from += n;
            from - n..from
        };
        let system = System {
            staves: 0..count,
            parts: parts.iter().map(part).collect(),
        };
        detect_part_names(level, &staves, &[system])
    }

    fn texts(found: &[TextLine]) -> Vec<&str> {
        found.iter().map(|l| l.text.as_str()).collect()
    }

    #[test]
    fn names_in_front_of_the_staves() {
        let brace = (middle(2) + middle(3)) / 2.0;
        let print = [
            ("S1", 340.0, middle(0) - 13.0),
            ("S2", 340.0, middle(0) + 13.0),
            ("Tenor", 340.0, middle(1)),
            ("Keyboard", 340.0, brace - 13.0),
            ("(for rehearsal only)", 340.0, brace + 13.0),
        ];
        let found = read(&[1, 1, 2], &print);
        assert_eq!(texts(&found), print.map(|p| p.0));
        for (l, (text, right, y)) in found.iter().zip(print) {
            assert_eq!(l.kind, TextKind::Name);
            let end = l.x + l.half_width;
            assert!(
                (l.y - y).abs() < 2.0 && (end - right).abs() < 3.0,
                "{text}: {} {end}",
                l.y
            );
            assert!((8.0..11.0).contains(&l.half_height), "{text}: {}", l.half_height);
            assert_eq!(l.places().map(<[_]>::len), Some(text.split(' ').count()));
        }
    }

    #[test]
    fn parentheses_in_italics() {
        const ITALIC: usize = 3;
        let text = [
            ("Piano", 340.0, middle(0) - 13.0),
            ("(ad lib.)", 340.0, middle(0) + 13.0),
        ];
        let found = find(&[1], &print_in(ITALIC, &[1], &text, 2, 1.0));
        assert_eq!(texts(&found), text.map(|t| t.0));
    }

    #[test]
    fn parenthesis_at_the_end() {
        let ends = |last: (usize, usize, usize)| {
            let blob = |(x, y0, y1): (usize, usize, usize), width| Blob {
                x0: x,
                x1: x + width,
                y0,
                y1,
            };
            // The l and the y of a word in front of it
            let letters = [(0, 30), (24, 30), (48, 20), (56, 30)].map(|(x, y)| blob((x, y, 60), 18));
            let mut letters = letters.to_vec();
            letters[3].y1 = 70;
            letters.push(blob((last.0, last.1, last.2), 14));
            closes(&Words::new(&letters).expect("letters"))
        };
        assert!(ends((78, 22, 70)));
        // A y, and an l
        assert!(!ends((78, 32, 70)));
        assert!(!ends((78, 20, 60)));
    }

    #[test]
    fn narrow_parenthesis_behind_a_y() {
        /// A font in italics
        const SLANTED: usize = 6;
        // The y ends as far down as the parenthesis.
        let (y, right) = (middle(0) + 13.0, 330.0);
        let words = [("Piano", right, middle(0) - 13.0), ("(for rehearsal only", right, y)];
        for bow in [8.0, 12.0, 16.0] {
            let mut level = print_in(SLANTED, &[1], &words, 1, 1.0);
            for i in 0..=100 {
                let t = i as f32 / 100.0;
                let x = right + 7.0 * (1.0 - t) + bow * t * (1.0 - t);
                for dx in [1.0, 2.0] {
                    level.put_pixel((x + dx) as u32, (y - 10.0 + 24.0 * t) as u32, Luma([0]));
                }
            }
            assert_eq!(
                texts(&find(&[1], &level)).join("|"),
                "Piano|(for rehearsal only)",
                "{bow}"
            );
        }
    }

    #[test]
    fn other_words_are_no_names() {
        // Not known, also if only one of the lines is not
        assert!(read(&[1], &[("Garden", 340.0, middle(0))]).is_empty());
        let print = [
            ("Violin", 340.0, middle(0) - 13.0),
            ("Garden", 340.0, middle(0) + 13.0),
            ("Viola", 340.0, middle(1)),
        ];
        assert_eq!(texts(&read(&[1, 1], &print)), ["Viola"]);
        // Too far from the staves, or not in the middle of them
        assert!(read(&[1], &[("Viola", 200.0, middle(0))]).is_empty());
        assert!(read(&[2], &[("Viola", 340.0, middle(0))]).is_empty());
    }

    #[test]
    fn initials_confirm_each_other() {
        let (first, second) = (middle(0), middle(1));
        let both = |a, b| read(&[1, 1], &[(a, 340.0, first), (b, 340.0, second)]);
        assert_eq!(texts(&both("S", "A")), ["S", "A"]);
        // The other way round, they are something else.
        assert!(both("B", "A").is_empty());
        assert!(read(&[1], &[("A", 340.0, first)]).is_empty());
        // Other letters look a little like them.
        for other in ["D", "E", "H", "L", "P", "R", "3"] {
            assert_eq!(texts(&both("S", other)), [""; 0], "{other}");
        }
    }

    #[test]
    fn initials_with_numbers_and_periods() {
        // Two in front of each of two staves
        let voices = |texts: &[&'static str], gap: i32| {
            let place = |(i, t): (usize, &&'static str)| (*t, 340.0, middle(i / 2) + 26.0 * (i % 2) as f32 - 13.0);
            let all: Vec<_> = texts.iter().enumerate().map(place).collect();
            let found = find(&[1, 1], &print(&[1, 1], &all, gap, 1.0));
            found.into_iter().map(|l| l.text).collect::<Vec<_>>()
        };
        for texts in [["S1", "S2", "A", "T"], ["S", "A", "T3", "B2"]] {
            assert_eq!(voices(&texts, 2), texts);
        }
        // The periods stand alone, or touch the letters.
        for gap in [2, 0] {
            let texts = ["S.", "A.", "T.", "B."];
            assert_eq!(voices(&texts, gap), texts, "{gap}");
        }
    }

    #[test]
    fn letters_in_two_pieces() {
        let parts = [1, 1];
        let mut level = print(&parts, &[("S", 340.0, middle(0)), ("A", 340.0, middle(1))], 1, 1.0);
        for x in 300..345 {
            level.put_pixel(x, middle(0) as u32 - 8, Luma([255]));
            level.put_pixel(x, middle(0) as u32 - 7, Luma([255]));
        }
        assert_eq!(texts(&find(&parts, &level)), ["S", "A"]);
    }

    #[test]
    fn staves_that_lean() {
        const LEAN: f32 = -60.0;
        let parts = [1, 1];
        // A meter stands in the second staff.
        let print_out = [
            ("Soprano", 365.0, middle(0)),
            ("Alto", 365.0 + LEAN, middle(1)),
            ("C", 370.0, middle(1)),
        ];
        let level = print(&parts, &print_out, 1, 1.0);
        assert_eq!(texts(&find_with(&parts, &level, LEAN)), ["Soprano", "Alto"]);
    }

    #[test]
    fn key_with_a_flat() {
        for (kind, name) in [
            (AccidentalKind::Flat, "Clarinet in B♭"),
            (AccidentalKind::Sharp, "Clarinet in F♯"),
        ] {
            let (_, rows) = drawing(kind);
            let text = &name[..name.len() - "♭".len()];
            let mut level = print(&[1], &[(text, 330.0, middle(0))], 1, 1.0);
            // As high as the capital
            let zoom = rows.len() as f32 / 20.0;
            for (x, y) in (0..(rows[0].len() as f32 / zoom) as u32).flat_map(|x| (0..20).map(move |y| (x, y))) {
                if rows[(y as f32 * zoom) as usize].as_bytes()[(x as f32 * zoom) as usize] == b'#' {
                    level.put_pixel(332 + x, middle(0) as u32 - 11 + y, Luma([0]));
                }
            }
            assert_eq!(texts(&find(&[1], &level)), [name]);
        }
    }

    #[test]
    fn numbers_and_keys_of_instruments() {
        let all = [
            "Violin 1",
            "Violin 2",
            "Violine II",
            "Violin I",
            "1. Violine",
            "Horn in F",
            "Horn 3 in F",
            "Trumpet in C",
            "Violins",
            "Oboen",
        ];
        for font in [0, 1] {
            for name in all {
                let level = print_in(font, &[1], &[(name, 340.0, middle(0))], 1, 1.0);
                assert_eq!(texts(&find(&[1], &level)), [name], "{font}");
            }
        }
        // Neither belongs to a name.
        for other in ["1", "in", "In", "in F", "Violin in", "Violin 7", "Garden 1"] {
            assert_eq!(texts(&read(&[1], &[(other, 340.0, middle(0))])), [""; 0], "{other}");
        }
    }

    #[test]
    fn pale_names() {
        let parts = [1, 1];
        for dark in [0.75, 1.0] {
            let names = [("Soprano", 340.0, middle(0)), ("KEYBOARD", 340.0, middle(1))];
            let found = find(&parts, &print(&parts, &names, 1, dark));
            assert_eq!(texts(&found), ["Soprano", "KEYBOARD"], "{dark}");
        }
    }

    #[test]
    fn names_that_are_nearly_the_same() {
        for name in ["Violine", "Sopran", "Soprano", "Trompete"] {
            assert_eq!(texts(&read(&[1], &[(name, 340.0, middle(0))])), [name]);
        }
    }
}

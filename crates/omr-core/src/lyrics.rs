//! Lyrics below the staves: finds the lines of text, reads them and assigns the syllables to the notes.
//!
//! Reading takes much longer than everything else, so it uses the symbols as they were recognized. Only the assignment
//! depends on notes that were corrected by hand.

use crate::chords::ChordSymbol;
use crate::corrections::{self, Change, SyllableAt};
use crate::curves::{Curve, CurveKind};
use crate::heads::{Known, NoteHead};
use crate::letters::{
    Font, Hit, Line, X_HEIGHT, fonts, known_syllables, printed, read, read_as, read_level, stretched,
};
use crate::staff::LINES;
use crate::symbols::{CleanStaff, coverage};
use crate::systems::System;
use image::GrayImage;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Straightened strip of paper below a staff, in the coordinates of its view but starting at the row `top`.
pub(crate) struct Strip {
    pub(crate) staff: usize,
    pub(crate) top: f32,
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) ink: Vec<f32>,
    pub(crate) pieces: Vec<Piece>,
}

/// Connected ink, as columns and rows of the strip; the ends are exclusive.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Piece {
    pub(crate) x0: usize,
    pub(crate) x1: usize,
    pub(crate) y0: usize,
    pub(crate) y1: usize,
}

impl Piece {
    pub(crate) fn width(&self) -> f32 {
        (self.x1 - self.x0) as f32
    }

    pub(crate) fn height(&self) -> f32 {
        (self.y1 - self.y0) as f32
    }
}

const INK: f32 = 0.45;

impl Strip {
    fn new(level: &GrayImage, views: &[CleanStaff], staff: usize, taken: &[[f32; 4]]) -> Option<Strip> {
        // Three or four verses fit in between, even if no other staff follows.
        const MAX_HEIGHT: f32 = 13.0;
        let view = &views[staff];
        let (g, s) = (&view.geometry, view.spacing);
        let bottom = g.line_y(LINES - 1);
        let top = bottom + 0.3 * s;
        let next = views.get(staff + 1).map(|n| {
            let ends = [n.staff.x0, (n.staff.x0 + n.staff.x1) / 2.0, n.staff.x1];
            let above = ends.map(|x| g.from_page(x, n.staff.y_at(-2.0, x)).1);
            above.into_iter().fold(f32::MAX, f32::min) - 0.3 * s
        });
        let end = next.unwrap_or(f32::MAX).min(bottom + MAX_HEIGHT * s);
        // Letters are at most so high, in staff spacings.
        const MAX_LETTER: f32 = 2.3;
        Strip::between(level, view, staff, (top, end), taken, MAX_LETTER)
    }

    /// Strip between two heights in the view of a staff. `highest`: letters are at most so high, in staff spacings.
    pub(crate) fn between(
        level: &GrayImage,
        view: &CleanStaff,
        staff: usize,
        (top, end): (f32, f32),
        taken: &[[f32; 4]],
        highest: f32,
    ) -> Option<Strip> {
        let (g, s) = (&view.geometry, view.spacing);
        if end <= top + s {
            return None;
        }
        let (width, height) = (g.image.width() as usize, (end - top) as usize);
        // Between a few knots, the page is (almost) even.
        let knots = (height as f32 / s).ceil() as usize + 1;
        let mut pixels = vec![0u8; width * height];
        for x in 0..width {
            let column: Vec<_> = (0..=knots)
                .map(|k| g.to_page(x as f32 + 0.5, top + k as f32 * s))
                .collect();
            for y in 0..height {
                let t = (y as f32 + 0.5) / s;
                let (a, b, f) = (column[t as usize], column[t as usize + 1], t.fract());
                let value = crate::dewarp::sample(level, a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f);
                pixels[y * width + x] = value.round() as u8;
            }
        }
        let image = GrayImage::from_raw(width as u32, height as u32, pixels).expect("same size");
        let mut out = Strip {
            staff,
            top,
            width,
            height,
            ink: coverage(&image, s),
            pieces: Vec::new(),
        };
        out.find_pieces(s, taken, highest);
        Some(out)
    }

    /// Collects connected ink that can be letters, and erases everything else.
    fn find_pieces(&mut self, s: f32, taken: &[[f32; 4]], highest: f32) {
        let (w, h) = (self.width, self.height);
        let mut hidden = vec![false; w * h];
        for &[x0, y0, x1, y1] in taken {
            let row = |y: f32| (y - self.top).clamp(0.0, h as f32) as usize;
            for y in row(y0)..row(y1) {
                hidden[y * w + x0.clamp(0.0, w as f32) as usize..y * w + x1.clamp(0.0, w as f32) as usize].fill(true);
            }
        }
        let mut seen = vec![false; w * h];
        let mut kept = vec![false; w * h];
        for start in 0..w * h {
            if seen[start] || self.ink[start] < INK {
                continue;
            }
            seen[start] = true;
            let mut area = vec![start];
            let mut next = 0;
            let mut p = Piece {
                x0: w,
                x1: 0,
                y0: h,
                y1: 0,
            };
            while next < area.len() {
                let (x, y) = (area[next] % w, area[next] / w);
                next += 1;
                p = Piece {
                    x0: p.x0.min(x),
                    x1: p.x1.max(x + 1),
                    y0: p.y0.min(y),
                    y1: p.y1.max(y + 1),
                };
                for v in y.saturating_sub(1)..(y + 2).min(h) {
                    for u in x.saturating_sub(1)..(x + 2).min(w) {
                        let j = v * w + u;
                        if !seen[j] && self.ink[j] >= INK {
                            seen[j] = true;
                            area.push(j);
                        }
                    }
                }
            }
            let covered = area.iter().filter(|&&i| hidden[i]).count() as f32 / area.len() as f32;
            let (width, height) = (p.width() / s, p.height() / s);
            // Letters can touch each other, but long thin strokes are something else.
            let letter = covered < 0.3
                && height < highest
                && width < 6.0
                && (width < 1.2 || height > 0.35)
                && area.len() as f32 > 0.01 * s * s;
            if letter {
                area.iter().for_each(|&i| kept[i] = true);
                self.pieces.push(p);
            }
        }
        // The soft edges belong to the letters as well.
        let near = |i: usize| {
            let (x, y) = (i % w, i / w);
            (y.saturating_sub(1)..(y + 2).min(h))
                .any(|v| (x.saturating_sub(1)..(x + 2).min(w)).any(|u| kept[v * w + u]))
        };
        let hide: Vec<bool> = (0..w * h).map(|i| self.ink[i] > 0.0 && !near(i)).collect();
        self.ink.iter_mut().zip(hide).filter(|p| p.1).for_each(|p| *p.0 = 0.0);
    }

    /// Part of a text line, scaled so that the letters have the usual size.
    fn line(&self, x0: f32, x1: f32, baseline: f32, x_height: f32) -> Line {
        let zoom = x_height / X_HEIGHT;
        let (above, below) = (24i32, 8i32);
        let (width, height) = (((x1 - x0) / zoom).ceil() as usize, (above + below) as usize);
        let mut ink = vec![0.0; width * height];
        for y in 0..height {
            for x in 0..width {
                let (u0, v0) = (x0 + x as f32 * zoom, baseline + (y as i32 - above) as f32 * zoom);
                ink[y * width + x] = self.mean(u0, u0 + zoom, v0, v0 + zoom);
            }
        }
        Line {
            width,
            height,
            baseline: above,
            dy: 0,
            ink,
        }
    }

    fn mean(&self, x0: f32, x1: f32, y0: f32, y1: f32) -> f32 {
        let mut sum = 0.0;
        for y in y0.max(0.0) as usize..(y1.max(0.0).ceil() as usize).min(self.height) {
            let share = y1.min(y as f32 + 1.0) - y0.max(y as f32);
            for x in x0.max(0.0) as usize..(x1.max(0.0).ceil() as usize).min(self.width) {
                sum += share * (x1.min(x as f32 + 1.0) - x0.max(x as f32)) * self.ink[y * self.width + x];
            }
        }
        sum / ((x1 - x0) * (y1 - y0))
    }
}

/// Boxes of all known symbols that can reach into the strip below a staff, in the coordinates of its view.
fn taken(
    views: &[CleanStaff],
    staff: usize,
    heads: &[NoteHead],
    known: &Known,
    curves: &[Curve],
    chords: &[ChordSymbol],
) -> Vec<[f32; 4]> {
    let view = &views[staff];
    let near = |i: usize| i == staff || i == staff + 1;
    let around = |i: usize, x: f32, y: f32, w: f32, above: f32, below: f32| {
        let ((u, v), k) = (
            view.geometry.from_page(x, y),
            view.spacing / views[i].staff.spacing_at(x),
        );
        [u - w * k, v - above * k, u + w * k, v + below * k]
    };
    let s = |i: usize, x: f32| views[i].staff.spacing_at(x);
    let mut out = Vec::new();
    for h in heads.iter().filter(|h| near(h.staff)) {
        let s = s(h.staff, h.x);
        out.push(around(h.staff, h.x, h.y, 0.8 * s, 0.6 * s, 0.6 * s));
        if let Some(tip) = h.tip {
            let (x, y) = views[h.staff].geometry.to_page(tip.0, tip.1);
            let (a, b) = (y.min(h.y), y.max(h.y));
            out.push(around(h.staff, x, y, 0.35 * s, y - a + 0.2 * s, b - y + 0.2 * s));
        }
    }
    for d in known.dynamics.iter().filter(|d| near(d.staff)) {
        out.push(around(d.staff, d.x, d.y, d.half_width, d.half_height, d.half_height));
    }
    for c in chords.iter().filter(|c| near(c.staff)) {
        out.push(around(c.staff, c.x, c.y, c.half_width, c.half_height, c.half_height));
    }
    for a in known.accidentals.iter().filter(|a| near(a.staff)) {
        out.push(around(a.staff, a.x, a.y, a.half_width, a.above, a.below));
    }
    for r in known.rests.iter().filter(|r| near(r.staff)) {
        out.push(around(r.staff, r.x, r.y, r.half_width, r.half_height, r.half_height));
    }
    for c in curves.iter().filter(|c| near(c.staff)) {
        for p in c.parts.iter().flatten() {
            let s = 0.3 * s(c.staff, p.0);
            out.push(around(c.staff, p.0, p.1, s, s, s));
        }
    }
    out
}

/// Is the syllable a whole word, or which part of a longer one?
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Syllabic {
    Single,
    Begin,
    Middle,
    End,
}

/// Syllable of the lyrics, with the center and half the size of its box on the page.
#[derive(Clone, Debug)]
pub struct Syllable {
    /// The staff above it.
    pub staff: usize,
    /// From 0
    pub verse: usize,
    pub text: String,
    pub syllabic: Syllabic,
    /// Is there a hyphen before the next one?
    pub hyphen: bool,
    pub x: f32,
    pub y: f32,
    pub half_width: f32,
    pub half_height: f32,
    /// One of the notes that it is sung to.
    pub head: Option<usize>,
    /// Confidence, 0..1, from the share of the ink that the letters explain.
    pub score: f32,
    /// Set by hand. It stays at its note.
    pub manual: bool,
    /// Not taken from the image, so it is drawn below its note.
    pub added: bool,
}

impl Syllable {
    /// Those that can hardly be read are left out of the score, and so are those without a note.
    pub fn is_certain(&self) -> bool {
        const MIN_SCORE: f32 = 0.3;
        self.head.is_some() && self.score >= MIN_SCORE
    }
}

/// Text line below a staff; positions are in pixels of the strip.
struct Row {
    strip: usize,
    baseline: f32,
    chunks: Vec<Chunk>,
}

/// Ink without larger gaps, usually a syllable or a word.
struct Chunk {
    x0: f32,
    x1: f32,
    line: Line,
    hits: Vec<Hit>,
    text: String,
    /// Ink that the letters explain, minus their prices.
    gain: f32,
    score: f32,
    /// Is there a hyphen before the next one?
    hyphen: bool,
}

impl Chunk {
    fn set(&mut self, gain: f32, hits: Vec<Hit>, font: &Font) {
        self.gain = gain;
        self.score = gain / self.line.energy().max(1.0);
        self.text = hits.iter().map(|h| font.letters[h.letter].char).collect();
        self.hits = hits;
    }
}

/// Text below the staves, not assigned to any notes yet.
#[derive(Clone, Default)]
pub(crate) struct Text {
    /// Height of the small letters in the views.
    x_height: f32,
    lines: Vec<TextLine>,
}

/// One verse below one staff.
#[derive(Clone)]
struct TextLine {
    staff: usize,
    verse: usize,
    /// Middle of the letters in the view.
    y: f32,
    words: Vec<Word>,
}

/// Syllable or word between two gaps.
#[derive(Clone)]
struct Word {
    x0: f32,
    x1: f32,
    text: String,
    score: f32,
    hyphen: bool,
}

/// Reads the text below all staves. The symbols are needed to tell letters from them.
pub(crate) fn read_text(
    level: &GrayImage,
    views: &[CleanStaff],
    heads: &[NoteHead],
    known: &Known,
    curves: &[Curve],
    chords: &[ChordSymbol],
) -> Text {
    // Handwriting has no fixed shapes.
    if views.is_empty() || views.iter().any(|v| v.written) {
        return Text::default();
    }
    let mut strips: Vec<Strip> = (0..views.len())
        .filter_map(|i| Strip::new(level, views, i, &taken(views, i, heads, known, curves, chords)))
        .collect();
    let s = views[0].spacing;
    darken(&mut strips);
    let x = x_height(&strips, s);
    let sung: Vec<Vec<Sung>> = (0..views.len()).map(|i| events(i, views, heads, curves)).collect();
    let mut rows: Vec<Row> = (0..strips.len())
        .flat_map(|i| rows(&strips, i, x, &sung[strips[i].staff], s))
        .collect();
    if rows.is_empty() {
        return Text::default();
    }
    read_rows(&strips, &mut rows, x);
    let typical = typical(&rows);
    let mut verses = vec![0; views.len()];
    let mut lines = Vec::new();
    for r in &rows {
        let staff = strips[r.strip].staff;
        let words: Vec<&Chunk> = r.words().collect();
        let ends: Vec<(f32, f32)> = words.iter().map(|c| (c.x0, c.x1)).collect();
        let places = assign(&ends, &sung[staff].iter().collect::<Vec<_>>(), s);
        if !r.is_sung(&places, &sung[staff], typical) {
            continue;
        }
        // The number of the verse
        let number = usize::from(places[0].is_none() && words[0].text.chars().count() <= 3);
        let word = |c: &&Chunk| Word {
            x0: c.x0,
            x1: c.x1,
            // No syllable begins like that, but a W can look like it.
            text: c.text.replace("Vv", "W").replace("vv", "w"),
            score: ((c.score - UNSURE) / (SURE - UNSURE)).clamp(0.0, 1.0),
            hyphen: c.hyphen,
        };
        let words: Vec<Word> = words[number..].iter().map(word).collect();
        if !words.is_empty() {
            lines.push(TextLine {
                staff,
                verse: verses[staff],
                y: strips[r.strip].top + r.baseline - 0.6 * x,
                words,
            });
            verses[staff] += 1;
        }
    }
    Text { x_height: x, lines }
}

impl Text {
    fn syllables(&self, views: &[CleanStaff]) -> Vec<Syllable> {
        let one = |l: &TextLine, w: &Word| {
            let (x, y) = views[l.staff].geometry.to_page((w.x0 + w.x1) / 2.0, l.y);
            let zoom = views[l.staff].staff.spacing_at(x) / views[l.staff].spacing;
            Syllable {
                staff: l.staff,
                verse: l.verse,
                text: w.text.clone(),
                syllabic: Syllabic::Single,
                hyphen: w.hyphen,
                x,
                y,
                half_width: (w.x1 - w.x0) / 2.0 * zoom,
                half_height: self.x_height * zoom,
                head: None,
                score: w.score,
                manual: false,
                added: false,
            }
        };
        let all = self.lines.iter().flat_map(|l| l.words.iter().map(move |w| one(l, w)));
        all.collect()
    }

    /// Where a syllable without a place in the image is drawn, with half its width and height.
    fn below(&self, views: &[CleanStaff], staff: usize, verse: usize, x: f32, text: &str) -> [f32; 4] {
        let view = &views[staff];
        let (s, middle) = (view.spacing, view.staff.center_y(x));
        let height = if self.x_height > 0.0 { self.x_height } else { 0.9 * s };
        let own = self.lines.iter().filter(|l| l.staff == staff && l.verse <= verse);
        let y = match own.max_by_key(|l| l.verse) {
            Some(l) => l.y + (verse - l.verse) as f32 * 2.6 * height,
            None => view.geometry.line_y(LINES - 1) + 3.0 * s + verse as f32 * 2.6 * height,
        };
        let u = view.geometry.from_page(x, middle).0;
        let ((x, y), zoom) = (view.geometry.to_page(u, y), view.staff.spacing_at(x) / s);
        let half_width = 0.5 * height * text.chars().count().max(1) as f32;
        [x, y, half_width * zoom, height * zoom]
    }
}

/// The syllables with their notes, after the corrections by hand.
pub(crate) fn assign_lyrics(
    text: &Text,
    views: &[CleanStaff],
    systems: &[System],
    heads: &[NoteHead],
    curves: &[Curve],
    changes: &[Change<SyllableAt>],
) -> Vec<Syllable> {
    if text.lines.is_empty() && changes.is_empty() {
        return Vec::new();
    }
    let sung: Vec<Vec<Sung>> = (0..views.len()).map(|i| events(i, views, heads, curves)).collect();
    let mut out = text.syllables(views);
    find_notes(&mut out, views, &sung);
    if !changes.is_empty() {
        let note_at = |staff: usize, x: f32| {
            let u = views[staff].geometry.from_page(x, views[staff].staff.center_y(x)).0;
            let all = sung[staff].iter().map(|e| ((e.x - u).abs(), e.head));
            let near = all.filter(|e| e.0 < SAME_TIME * views[staff].spacing);
            near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|e| e.1)
        };
        let below = |staff: usize, verse: usize, x: f32, new: &str| text.below(views, staff, verse, x, new);
        corrections::lyrics(&mut out, changes, views, note_at, below);
        // The others make room for them.
        find_notes(&mut out, views, &sung);
    }
    out.sort_by(|a, b| (a.staff, a.verse).cmp(&(b.staff, b.verse)).then(a.x.total_cmp(&b.x)));
    set_syllabics(&mut out, systems);
    out
}

/// Assigns the syllables of each verse to the notes that are not taken by those set by hand.
fn find_notes(syllables: &mut [Syllable], views: &[CleanStaff], sung: &[Vec<Sung>]) {
    let mut verses: BTreeMap<_, Vec<_>> = BTreeMap::new();
    let mut fixed: HashSet<(usize, usize)> = HashSet::new();
    for (i, s) in syllables.iter().enumerate() {
        if let Some(head) = s.head.filter(|_| s.manual) {
            fixed.insert((s.verse, head));
            continue;
        }
        let view = &views[s.staff];
        let u = view.geometry.from_page(s.x, s.y).0;
        let half = s.half_width * view.spacing / view.staff.spacing_at(s.x);
        let own = verses.entry((s.staff, s.verse)).or_default();
        own.push((u - half, u + half, i));
    }
    for ((staff, verse), mut own) in verses {
        own.sort_by(|a, b| (a.0 + a.1).total_cmp(&(b.0 + b.1)));
        let free = |e: &&Sung| !fixed.contains(&(verse, e.head));
        let events: Vec<&Sung> = sung[staff].iter().filter(free).collect();
        let ends: Vec<(f32, f32)> = own.iter().map(|w| (w.0, w.1)).collect();
        let places = assign(&ends, &events, views[staff].spacing);
        for (w, place) in own.iter().zip(places) {
            syllables[w.2].head = place.map(|e| events[e].head);
        }
    }
}

/// The explained share of the ink at which a reading is certainly wrong and right.
const UNSURE: f32 = 0.2;
const SURE: f32 = 0.75;

/// Notes of a staff that are closer together begin at the same time, in staff spacings.
const SAME_TIME: f32 = 0.9;

/// Notes that begin at the same time in a staff.
struct Sung {
    /// Place in the straightened staff.
    x: f32,
    head: usize,
    /// Within a slur or at the end of a tie, where rarely a new syllable begins.
    held: bool,
}

impl Sung {
    /// Of a syllable, in staff spacings: it is centered below the note or begins at its left edge.
    fn distance(&self, x0: f32, x1: f32, s: f32) -> f32 {
        let centered = ((x0 + x1) / 2.0 - self.x).abs();
        centered.min((x0 - (self.x - 0.6 * s)).abs()) / s
    }
}

fn events(staff: usize, views: &[CleanStaff], heads: &[NoteHead], curves: &[Curve]) -> Vec<Sung> {
    let view = &views[staff];
    let mut own: Vec<(f32, usize)> = (0..heads.len())
        .filter(|&h| heads[h].staff == staff && heads[h].grace.is_none())
        .map(|h| (view.geometry.from_page(heads[h].x, heads[h].y).0, h))
        .collect();
    own.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<Sung> = Vec::new();
    for (x, head) in own {
        let h = &heads[head];
        let held = curves.iter().any(|c| {
            let (from, to) = (&heads[c.from], &heads[c.to]);
            let after = from.staff != staff || h.x > from.x + 0.1;
            let before = to.staff != staff || h.x < to.x + 0.1;
            match c.kind {
                CurveKind::Tie => c.to == head,
                // The curve belongs to one of two voices only.
                CurveKind::Slur => c.staff == staff && c.from != head && after && before && h.stem == from.stem,
            }
        });
        match out.last_mut() {
            Some(last) if x - last.x < SAME_TIME * view.spacing => last.held &= held,
            _ => out.push(Sung { x, head, held }),
        }
    }
    out
}

/// The note of each syllable, both from left to right. `words`: left and right end.
fn assign(words: &[(f32, f32)], events: &[&Sung], s: f32) -> Vec<Option<usize>> {
    /// Price of a syllable without a note, in staff spacings.
    const ALONE: f32 = 3.0;
    const HELD: f32 = 1.0;
    let cost =
        |w: usize, e: usize| events[e].distance(words[w].0, words[w].1, s) + if events[e].held { HELD } else { 0.0 };
    // Lowest price of the first words with the first notes.
    let n = events.len() + 1;
    let mut best = vec![0.0f32; (words.len() + 1) * n];
    for w in 1..=words.len() {
        for e in 0..n {
            let mut b = best[(w - 1) * n + e] + ALONE;
            if e > 0 {
                b = b
                    .min(best[w * n + e - 1])
                    .min(best[(w - 1) * n + e - 1] + cost(w - 1, e - 1));
            }
            best[w * n + e] = b;
        }
    }
    let mut out = vec![None; words.len()];
    let (mut w, mut e) = (words.len(), events.len());
    while w > 0 {
        if e > 0 && best[w * n + e] == best[w * n + e - 1] {
            e -= 1;
        } else if e > 0 && best[w * n + e] == best[(w - 1) * n + e - 1] + cost(w - 1, e - 1) {
            out[w - 1] = Some(e - 1);
            (w, e) = (w - 1, e - 1);
        } else {
            w -= 1;
        }
    }
    out
}

impl Row {
    /// The chunks without the number of the verse and stray signs.
    fn words(&self) -> impl Iterator<Item = &Chunk> {
        self.chunks.iter().filter(|c| c.text.chars().any(char::is_alphabetic))
    }

    /// Lyrics stand below the notes and can be read; other text and symbols do not.
    fn is_sung(&self, places: &[Option<usize>], events: &[Sung], typical: f32) -> bool {
        const MIN_SCORE: f32 = 0.3;
        let mut scores: Vec<f32> = self.words().map(|c| c.score).collect();
        scores.sort_by(f32::total_cmp);
        let Some(&middle) = scores.get(scores.len() / 2) else {
            return false;
        };
        let near = places.iter().filter(|p| p.is_some()).count();
        middle > MIN_SCORE.max(0.7 * typical) && 4 * near >= 3 * places.len() && places.len() <= events.len() + 2
    }
}

/// Finds out from the hyphens which syllables form a word, also from one line to the next.
fn set_syllabics(syllables: &mut [Syllable], systems: &[System]) {
    // Line, staff within the system and verse
    let place = |s: &Syllable| {
        let line = systems.iter().position(|y| y.staves.contains(&s.staff)).unwrap_or(0);
        (line, s.staff - systems.get(line).map_or(0, |y| y.staves.start), s.verse)
    };
    let mut open: HashMap<(usize, usize), (usize, bool)> = HashMap::new();
    for s in syllables {
        let (line, part, verse) = place(s);
        let last = open.insert((part, verse), (line, s.hyphen));
        let continued = last.is_some_and(|(l, hyphen)| hyphen && line <= l + 1);
        s.syllabic = match (continued, s.hyphen) {
            (false, false) => Syllabic::Single,
            (false, true) => Syllabic::Begin,
            (true, true) => Syllabic::Middle,
            (true, false) => Syllabic::End,
        };
    }
}

/// Thin letters are gray in small images, but the shapes that they are compared with are black.
pub(crate) fn darken(strips: &mut [Strip]) {
    let mut dark: Vec<f32> = strips
        .iter()
        .flat_map(|s| &s.ink)
        .copied()
        .filter(|i| *i >= INK)
        .collect();
    if dark.is_empty() {
        return;
    }
    let k = dark.len() * 3 / 4;
    let black = *dark.select_nth_unstable_by(k, f32::total_cmp).1;
    let ink = strips.iter_mut().flat_map(|s| &mut s.ink);
    ink.for_each(|i| *i = (*i / black).min(1.0));
}

/// Most frequent height of a piece: that of small letters without ascender.
fn x_height(strips: &[Strip], s: f32) -> f32 {
    let heights: Vec<f32> = strips
        .iter()
        .flat_map(|t| &t.pieces)
        .map(|p| p.height())
        .filter(|h| *h > 0.45 * s)
        .collect();
    let near = |h: f32| {
        heights
            .iter()
            .map(|o| (1.0 - ((o - h) / (0.07 * s)).powi(2)).max(0.0))
            .sum::<f32>()
    };
    let candidates = (9..36).map(|i| 0.05 * s * i as f32);
    candidates.max_by(|&a, &b| near(a).total_cmp(&near(b))).unwrap_or(s)
}

/// The text lines of a strip from top to bottom.
fn rows(strips: &[Strip], index: usize, x: f32, events: &[Sung], s: f32) -> Vec<Row> {
    /// Letters that stand on the baseline.
    const MIN_LETTERS: usize = 3;
    let strip = &strips[index];
    let small = |p: &&Piece| (0.8 * x..1.2 * x).contains(&p.height()) && p.width() < 6.0 * x;
    let tall = |p: &&Piece| (1.2 * x..2.0 * x).contains(&p.height()) && p.width() < 6.0 * x;
    // How many letters stand on each row of pixels.
    let on = |b: f32| {
        let near = |p: &&Piece| (p.y1 as f32 - b).abs() <= 0.12 * x;
        let count = |weight: f32, n: usize| weight * n as f32;
        count(1.0, strip.pieces.iter().filter(small).filter(near).count())
            + count(0.6, strip.pieces.iter().filter(tall).filter(near).count())
    };
    let mut lines: Vec<(f32, f32)> = (0..strip.height).map(|b| (on(b as f32), b as f32)).collect();
    lines.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut kept: Vec<f32> = Vec::new();
    for (n, b) in lines {
        if n >= MIN_LETTERS as f32 && kept.iter().all(|k| (k - b).abs() > 1.7 * x) {
            // The middle of the rows that are equally good.
            let same: Vec<f32> = (0..=(0.3 * x) as usize)
                .map(|d| b + d as f32)
                .take_while(|&b| on(b) >= n)
                .collect();
            kept.push((b + same[same.len() - 1]) / 2.0);
        }
    }
    kept.sort_by(f32::total_cmp);
    kept.into_iter()
        .map(|baseline| Row {
            strip: index,
            baseline,
            chunks: chunks(strip, baseline, x, events, s),
        })
        .collect()
}

/// Splits a text line at its gaps and hyphens.
fn chunks(strip: &Strip, baseline: f32, x: f32, events: &[Sung], s: f32) -> Vec<Chunk> {
    /// Gap between words in x-heights. That between letters is up to 0.2.
    const GAP: f32 = 0.36;
    /// The same if the words belong to different notes, and how close they have to be to these, in staff spacings.
    const SMALL_GAP: f32 = 0.22;
    const NEAR: f32 = 0.6;
    let own = |p: &&Piece| {
        let (top, bottom) = (p.y0 as f32 - baseline, p.y1 as f32 - baseline);
        let middle = (top + bottom) / 2.0;
        top > -2.2 * x && bottom < 0.9 * x && (-1.7 * x..0.35 * x).contains(&middle)
    };
    let mut pieces: Vec<Piece> = strip.pieces.iter().filter(own).copied().collect();
    pieces.sort_by_key(|p| p.x0);
    let flat = |p: &Piece| {
        let middle = baseline - (p.y0 + p.y1) as f32 / 2.0;
        p.height() < 0.4 * x && p.width() > 1.4 * p.height() && (0.2 * x..0.8 * x).contains(&middle)
    };
    // Lines at the baseline show how long the last syllable is held.
    let extender = |p: &Piece| p.height() < 0.35 * x && p.width() > 1.2 * x;
    let mut groups: Vec<(Vec<Piece>, bool)> = Vec::new();
    let mut end = f32::MIN;
    for p in pieces {
        let above = |o: &Piece| o.x0 < p.x1 && p.x0 < o.x1;
        if flat(&p) || extender(&p) {
            let covered = groups.last().is_some_and(|g| g.0.iter().any(above));
            if !covered {
                if let Some(last) = groups.last_mut().filter(|_| flat(&p) && p.width() < 1.6 * x) {
                    last.1 = true;
                }
                end = f32::MIN;
                continue;
            }
        }
        if p.x0 as f32 - end > GAP * x {
            groups.push((Vec::new(), false));
        }
        end = end.max(p.x1 as f32);
        groups.last_mut().expect("just added").0.push(p);
    }
    // Words that are printed close together, but below different notes.
    let nearest = |x0: usize, x1: usize| {
        let distance = |e: usize| events[e].distance(x0 as f32, x1 as f32, s);
        let best = (0..events.len()).min_by(|&a, &b| distance(a).total_cmp(&distance(b)))?;
        (distance(best) < NEAR).then_some(best)
    };
    let mut split: Vec<(Vec<Piece>, bool)> = Vec::new();
    for (mut g, hyphen) in groups {
        let mut k = 1;
        while k < g.len() {
            let end = g[..k].iter().map(|p| p.x1).max().unwrap_or(0);
            let next = g[k..].iter().map(|p| p.x1).max().unwrap_or(0);
            let (a, b) = (nearest(g[0].x0, end), nearest(g[k].x0, next));
            // The words after the next one do not belong to the note any more.
            let b = b.or_else(|| nearest(g[k].x0, g[k].x0 + s as usize));
            if g[k].x0 as f32 - end as f32 > SMALL_GAP * x && a.is_some() && b.is_some() && a != b {
                let rest = g.split_off(k);
                split.push((std::mem::replace(&mut g, rest), false));
                k = 0;
            }
            k += 1;
        }
        split.push((g, hyphen));
    }
    let mut groups = split;
    // Specks and the dots of notes are no letters.
    groups.retain(|(g, _)| g.iter().any(|p| p.height() > 0.6 * x));
    groups
        .into_iter()
        .map(|(g, hyphen)| {
            let (x0, x1) = (g[0].x0 as f32, g.iter().map(|p| p.x1).max().unwrap_or(0) as f32);
            Chunk {
                x0,
                x1,
                line: strip.line(x0 - 0.25 * x, x1 + 0.25 * x, baseline, x),
                hits: Vec::new(),
                text: String::new(),
                gain: 0.0,
                score: 0.0,
                hyphen,
            }
        })
        .collect()
}

/// Reads all chunks: first finds the font, then learns the shapes of the letters from the page. `x` is the x-height.
fn read_rows(strips: &[Strip], rows: &mut [Row], x: f32) {
    /// Chunks that decide on the font.
    const SAMPLES: usize = 14;
    /// The shapes of the letters are learned from the page between them.
    const ROUNDS: usize = 3;
    let cut = |r: &Row, c: &Chunk, x: f32| {
        let mut line = strips[r.strip].line(c.x0 - 0.35 * x, c.x1 + 0.35 * x, r.baseline, x);
        line.sharpen();
        line
    };
    let long: Vec<(&Row, &Chunk)> = rows
        .iter()
        .flat_map(|r| r.chunks.iter().map(move |c| (r, c)))
        .filter(|(_, c)| (2.0 * x..9.0 * x).contains(&(c.x1 - c.x0)))
        .collect();
    let sample: Vec<(&Row, &Chunk)> = long
        .iter()
        .step_by(long.len().div_ceil(SAMPLES).max(1))
        .copied()
        .collect();
    let all = fonts(); // How far the samples are above or below their baselines is the same for all fonts.
    let mut heights: Vec<Option<i32>> = vec![None; sample.len()];
    let mut explained = |font: &Font, x: f32| {
        let one = |(&(r, c), dy): (&(&Row, &Chunk), &mut Option<i32>)| {
            let line = cut(r, c, x);
            let gain = match *dy {
                Some(dy) => read(&line, font, dy).0,
                None => {
                    let (gain, found, _) = read_level(&line, font);
                    *dy = Some(found);
                    gain
                }
            };
            gain / line.energy().max(1.0)
        };
        sample.iter().zip(&mut heights).map(one).sum::<f32>()
    };
    // The width matters more than the font.
    let make = |f: usize, width: f32, edge: f32, bold: f32| printed(&stretched(&all[f], width), edge, bold);
    let mut best = (f32::MIN, (0, 1.0, 0.2, 1.25, x));
    let mut attempt = |f: usize, width: f32, edge: f32, bold: f32, x: f32| {
        let score = explained(&Font::new(make(f, width, edge, bold)), x);
        if score > best.0 {
            best = (score, (f, width, edge, bold, x));
        }
        best.1
    };
    // The edges are soft, so that pieces are a bit higher than the letters.
    let x = 0.95 * x;
    let mut now = (0, 1.0, 0.4, 1.25, x);
    for f in 0..all.len() {
        for width in [0.72, 0.82, 0.92, 1.03] {
            now = attempt(f, width, 0.4, 1.25, x);
        }
    }
    // Letters that touch each other can be taken for higher ones.
    for height in [0.74, 0.83, 0.93, 1.07, 1.16] {
        now = attempt(now.0, now.1, now.2, now.3, height * x);
    }
    for f in 0..all.len() {
        now = attempt(f, now.1, now.2, now.3, now.4);
    }
    for (edge, bold) in [(0.2, 1.0), (0.2, 1.3), (0.4, 1.0), (0.4, 1.6), (0.7, 1.3), (0.7, 1.7)] {
        now = attempt(now.0, now.1, edge, bold, now.4);
    }
    for step in [0.08, 0.04] {
        for (dw, dx) in [(step, 0.0), (-step, 0.0), (0.0, step), (0.0, -step)] {
            now = attempt(now.0, now.1 * (1.0 + dw), now.2, now.3, now.4 * (1.0 + dx));
        }
    }
    let (f, width, edge, bold, x) = now;
    let letters = make(f, width, edge, bold);
    let mut font = Font::new(letters.clone());
    let lines: Vec<Vec<Line>> = rows
        .iter()
        .map(|r| r.chunks.iter().map(|c| cut(r, c, x)).collect())
        .collect();
    for (r, lines) in rows.iter_mut().zip(lines) {
        for (c, line) in r.chunks.iter_mut().zip(lines) {
            c.line = line;
        }
    }
    for round in 0..ROUNDS {
        for c in rows.iter_mut().flat_map(|r| &mut r.chunks) {
            if round == 0 {
                c.line.dy = read_level(&c.line, &font).1;
            }
            let (gain, hits) = read(&c.line, &font, c.line.dy);
            c.set(gain, hits, &font);
        }
        let typical = typical(rows);
        prefer_known(rows, &font, typical);
        if round + 1 < ROUNDS {
            let good = rows.iter().flat_map(|r| &r.chunks).filter(|c| c.score > 0.75 * typical);
            font = font.adapted(
                &letters,
                &good.map(|c| (&c.line, c.hits.as_slice())).collect::<Vec<_>>(),
            );
        }
    }
}

/// The median of the scores.
fn typical(rows: &[Row]) -> f32 {
    let mut scores: Vec<f32> = rows.iter().flat_map(|r| &r.chunks).map(|c| c.score).collect();
    scores.sort_by(f32::total_cmp);
    scores.get(scores.len() / 2).copied().unwrap_or(0.0)
}

/// Syllables that occur in many songs, or several times on the page, are more likely than others.
fn prefer_known(rows: &mut [Row], font: &Font, typical: f32) {
    /// They may explain so much less ink.
    const BONUS: f32 = 3.0;
    let mut index: HashMap<char, usize> = HashMap::new();
    for (i, l) in font.letters.iter().enumerate() {
        index.entry(l.char).or_insert(i);
    }
    let spelled = |text: &str| -> Option<Vec<usize>> { text.chars().map(|c| index.get(&c).copied()).collect() };
    let mut texts: BTreeMap<Vec<usize>, f32> = BTreeMap::new();
    let mut add = |text: &str, bonus: f32| {
        let mut chars = text.chars();
        let Some(first) = chars.next() else { return };
        for first in [first.to_lowercase().next(), first.to_uppercase().next()]
            .into_iter()
            .flatten()
        {
            if let Some(t) = spelled(&format!("{first}{}", chars.as_str())) {
                texts.entry(t).or_insert(bonus);
            }
        }
    };
    known_syllables().for_each(|t| add(&t.replace('\'', "’"), BONUS));
    let core = |t: &str| t.trim_matches(|c: char| !c.is_alphanumeric()).to_string();
    let mut counts: HashMap<String, usize> = HashMap::new();
    for c in rows.iter().flat_map(|r| &r.chunks).filter(|c| c.score > 0.9 * typical) {
        *counts.entry(core(&c.text)).or_default() += 1;
    }
    counts.iter().filter(|c| *c.1 >= 3).for_each(|c| add(c.0, BONUS / 3.0));
    let mark = |c: char| index.get(&c).copied();
    let marks: Vec<usize> = [',', '.', '!', ';', ':', '?'].into_iter().filter_map(mark).collect();
    for c in rows.iter_mut().flat_map(|r| &mut r.chunks) {
        // Keep the punctuation that was read.
        let end = c.hits.last().map(|h| h.letter).filter(|l| marks.contains(l));
        // No other text explains more ink than the one that was read, so nothing is better if that is known.
        let own = spelled(&c.text).unwrap_or_default();
        let without_end = &own[..own.len() - usize::from(end.is_some() && !own.is_empty())];
        if [&own, without_end].iter().any(|t| texts.get(*t) == Some(&BONUS)) {
            let hits = std::mem::take(&mut c.hits);
            c.set(c.gain + BONUS, hits, font);
            continue;
        }
        // The same text with and without its end comes one after the other, which saves time.
        let all: Vec<(Vec<usize>, f32)> = texts
            .iter()
            .flat_map(|(t, b)| {
                let longer = end.map(|end| t.iter().copied().chain([end]).collect());
                [Some(t.clone()), longer].into_iter().flatten().map(move |t| (t, *b))
            })
            .collect();
        let all = all.iter().map(|(t, b)| (t.as_slice(), *b));
        if let Some((gain, hits)) = read_as(&c.line, font, all).filter(|r| r.0 > c.gain) {
            c.set(gain, hits, font);
        }
    }
}

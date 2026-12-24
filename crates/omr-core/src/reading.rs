//! Reads the syllables of the lyrics: finds the font, learns the shapes of the letters from the page, and compares the
//! possible texts of each syllable. The same text usually stands below several staves and returns later, so that equal
//! prints decide together.

use crate::letters::{
    Fits, Font, HALO, Hit, Letter, Line, Shapes, Texts, X_HEIGHT, explained, fonts, known_syllables, printed, read,
    read_as, read_level, rise, similar, stretched,
};
use crate::lyrics::{Chunk, Piece, Row, Strip, Sung, is_vowel};
use std::collections::{BTreeSet, HashMap};

/// Paper beside a chunk, in x-heights.
const MARGIN: f32 = 0.35;

/// Reads all chunks: first finds the font, then learns the shapes of the letters from the page. `x` is the x-height.
pub(crate) fn read_rows(strips: &[Strip], rows: &mut [Row], x: f32, system: &[usize]) {
    /// Chunks that decide on the font.
    const SAMPLES: usize = 14;
    /// The shapes of the letters are learned from the page between them.
    const ROUNDS: usize = 3;
    let cut = |r: &Row, c: &Chunk, x: f32| {
        let mut line = strips[r.strip].line(&c.pieces, c.x0 - MARGIN * x, c.x1 + MARGIN * x, r.baseline, x);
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
    let all = fonts();
    // The lines of the last size
    let mut lines: (f32, Vec<Line>) = (0.0, Vec::new());
    // How far the samples are above or below their baselines is the same for all fonts.
    let mut heights: Vec<Option<i32>> = vec![None; sample.len()];
    let mut explained = |font: &Font, x: f32, step: usize| {
        if lines.0 != x {
            lines = (x, sample.iter().map(|(r, c)| cut(r, c, x)).collect());
        }
        let one = |(line, dy): (&Line, &mut Option<i32>)| {
            let gain = match *dy {
                Some(dy) => read(line, font, &Fits::new(line, font, dy)).0,
                None => {
                    let (gain, found, _) = read_level(line, font);
                    *dy = Some(found);
                    gain
                }
            };
            gain / line.energy().max(1.0)
        };
        lines.1.iter().zip(&mut heights).step_by(step).map(one).sum::<f32>()
    };
    // The width matters more than the font.
    let make = |f: usize, width: f32, edge: f32, bold: f32| printed(&stretched(&all[f], width), edge, bold);
    let mut best = (f32::MIN, (0, 1.0, 0.2, 1.25, x));
    // Small letters decide, which saves time.
    let small = |mut letters: Vec<Letter>| {
        letters.retain(|l| l.char.is_ascii_lowercase() || ".,!".contains(l.char));
        letters
    };
    // The edges are soft, so that pieces are a bit higher than the letters.
    let x = 0.95 * x;
    // Every second sample is enough for a first choice.
    for f in 0..all.len() {
        for width in [0.72, 0.82, 0.92, 1.03] {
            let score = explained(&Font::new(small(make(f, width, 0.4, 1.25))), x, 2);
            if score > best.0 {
                best = (score, (f, width, 0.4, 1.25, x));
            }
        }
    }
    let mut now = best.1;
    best.0 = explained(&Font::new(small(make(now.0, now.1, now.2, now.3))), x, 1);
    let mut attempt = |f: usize, width: f32, edge: f32, bold: f32, x: f32| {
        let score = explained(&Font::new(small(make(f, width, edge, bold))), x, 1);
        if score > best.0 {
            best = (score, (f, width, edge, bold, x));
        }
        best.1
    };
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
    let mut shapes = Shapes::new(&all, f, |l| printed(&stretched(l, width), edge, bold));
    let level = Font::new(small(make(f, width, edge, bold)));
    let mut font = Font::new(shapes.letters.clone());
    let lines: Vec<Vec<Line>> = rows
        .iter()
        .map(|r| r.chunks.iter().map(|c| cut(r, c, x)).collect())
        .collect();
    for (r, lines) in rows.iter_mut().zip(lines) {
        for (c, line) in r.chunks.iter_mut().zip(lines) {
            c.line = line;
        }
    }
    let known = Known::new();
    let mut equal = None;
    for round in 0..ROUNDS {
        let mut fits: Vec<Fits> = Vec::new();
        for c in rows.iter_mut().flat_map(|r| &mut r.chunks) {
            if round == 0 {
                c.line.dy = read_level(&c.line, &level).1;
            }
            let own = Fits::new(&c.line, &font, c.line.dy);
            let (gain, hits) = read(&c.line, &font, &own);
            c.set(gain, hits, &font);
            fits.push(own);
        }
        let typical = typical(rows);
        let equal = equal.get_or_insert_with(|| equal_prints(strips, rows, system, x));
        decide(rows, &font, &fits, &known, equal, round + 1 == ROUNDS);
        if round + 1 < ROUNDS {
            let good = rows.iter().flat_map(|r| &r.chunks).filter(|c| c.score > 0.75 * typical);
            let good: Vec<(&Line, &[Hit])> = good.map(|c| (&c.line, c.hits.as_slice())).collect();
            let mut letters = font.adapted(&shapes.letters, &good);
            let hits: Vec<&[Hit]> = good.iter().map(|g| g.1).collect();
            shapes.choose(&mut letters, &hits, round > 0);
            font = Font::new(letters);
        }
    }
}

/// The median of the scores.
pub(crate) fn typical(rows: &[Row]) -> f32 {
    let mut scores: Vec<f32> = rows.iter().flat_map(|r| &r.chunks).map(|c| c.score).collect();
    scores.sort_by(f32::total_cmp);
    scores.get(scores.len() / 2).copied().unwrap_or(0.0)
}

/// Syllables that occur in many songs are more likely than others.
struct Known(BTreeSet<String>);

const MARKS: &str = ",.!;:?";

impl Known {
    /// They may explain so much less ink.
    const BONUS: f32 = 2.5;
    /// Periods and commas have hardly more ink than any letter has to explain.
    const MARK: f32 = 0.3;
    /// Price of a syllable that no word has.
    const IMPOSSIBLE: f32 = 3.0;

    fn new() -> Known {
        let mut all = BTreeSet::new();
        for t in known_syllables() {
            let t = t.replace('\'', "’");
            let mut chars = t.chars();
            let Some(first) = chars.next() else { continue };
            all.insert(first.to_lowercase().chain(chars.clone()).collect());
            all.insert(first.to_uppercase().chain(chars).collect());
        }
        Known(all)
    }

    fn contains(&self, text: &str) -> bool {
        self.0.contains(text.trim_end_matches(|c| MARKS.contains(c)))
    }

    fn bonus(&self, text: &str) -> f32 {
        let mark = if text.ends_with(['.', ',']) { Known::MARK } else { 0.0 };
        mark + if self.contains(text) {
            Known::BONUS
        } else if possible(text) {
            0.0
        } else {
            -Known::IMPOSSIBLE
        }
    }
}

/// Can a syllable begin like that in German, English or Latin?
fn possible(text: &str) -> bool {
    const BEGINNINGS: &str = "bl br ch cl cr dr dw fl fr gh gl gn gr kl kn kr pf ph pl pr ps rh sc sh sk sl sm sn sp sq \
                              st sw th tr tw vr wh wr zw";
    let consonant = |c: &char| c.is_alphabetic() && !"aeiouyäöüáàâéèêíìóòúùœæ".contains(*c);
    let start: Vec<char> = text.to_lowercase().chars().take(2).collect();
    let double = start.len() == 2 && start.iter().all(consonant);
    !double || BEGINNINGS.split(' ').any(|b| b.chars().eq(start.iter().copied()))
}

/// The text with those letters corrected that differ only in the ink above the small letters: capitals of the same shape
/// and vowels with dots.
fn by_height(line: &Line, font: &Font, hits: &[Hit]) -> Option<String> {
    const SAME_SHAPE: &str = "cosvwxz";
    const DOTS: [(char, char); 3] = [('a', 'ä'), ('o', 'ö'), ('u', 'ü')];
    // Their arms and serifs reach over the next letter.
    let beside = |i: usize| {
        let before = i.checked_sub(1).map(|i| font.letters[hits[i].letter].char);
        before.is_some_and(|c| c.is_uppercase() || "fr".contains(c))
    };
    let mut changed = false;
    let mut correct = |(i, h): (usize, &Hit)| {
        let old = font.letters[h.letter].char;
        let small = old.to_ascii_lowercase();
        let share = rise(line, font, h, false);
        let new = if i == 0 && SAME_SHAPE.contains(small) && share > 0.06 {
            small.to_ascii_uppercase()
        } else if SAME_SHAPE.contains(small) && share < 0.03 {
            small
        } else if let Some(d) = DOTS.iter().find(|d| d.0 == old || d.1 == old) {
            // There, only the second dot can be seen, and that only if the print is good.
            match share {
                _ if beside(i) && 2.0 * rise(line, font, h, true) > 0.07 => d.1,
                _ if beside(i) => old,
                ..0.02 => d.0,
                0.07.. => d.1,
                _ => old,
            }
        } else {
            old
        };
        changed |= new != old;
        new
    };
    let text = hits.iter().enumerate().map(&mut correct).collect();
    changed.then_some(text)
}

/// Letters that look like others together.
const ALIKE: [(&str, &str); 16] = [
    ("Vv", "W"),
    ("vv", "w"),
    ("vy", "w"),
    ("yv", "w"),
    ("rn", "m"),
    ("m", "rn"),
    ("in", "m"),
    ("ni", "m"),
    ("li", "h"),
    ("h", "li"),
    ("ii", "u"),
    ("ii", "ü"),
    ("ii", "n"),
    ("cl", "d"),
    ("lc", "k"),
    ("le", "k"),
];

/// The own print may speak against the text that equal prints have in common by so much.
const MAX_LOSS: f32 = 4.0;

/// Splits texts like "theway" that stand below two notes, if both parts are known and their gap is the largest one.
/// `sung`: the notes of each staff.
pub(crate) fn split_words(strips: &[Strip], rows: &mut [Row], sung: &[Vec<Sung>], s: f32) {
    let known = Known::new();
    for row in rows {
        let strip = &strips[row.strip];
        let events = &sung[strip.staff];
        for mut c in std::mem::take(&mut row.chunks) {
            // Place of the first column of its line, and size of a pixel
            let zoom = (c.x1 - c.x0) / (c.line.width as f32 - 2.0 * MARGIN * X_HEIGHT).max(1.0);
            let place = (c.x0 - MARGIN * X_HEIGHT * zoom, zoom);
            // The rest can have more parts.
            while let Some(rest) = split(&mut c, strip, events, &known, place, s) {
                row.chunks.push(std::mem::replace(&mut c, rest));
            }
            row.chunks.push(c);
        }
    }
}

/// A lone stroke is the word "I" if it has a note of its own. Otherwise it is an exclamation mark, because old prints
/// have a space in front of it. `sung`: the notes of each staff.
pub(crate) fn name_strokes(strips: &[Strip], rows: &mut [Row], sung: &[Vec<Sung>], near: f32, s: f32) {
    /// From the word to its note, in staff spacings.
    const NEAR_NOTE: f32 = 1.0;
    let known = Known::new();
    let stroke = |c: &Chunk| c.is_stroke() || c.text == "!";
    for row in rows {
        let events = &sung[strips[row.strip].staff];
        let note =
            |c: &Chunk| nearest(events, c.x0, c.x1, s).filter(|&e| events[e].distance(c.x0, c.x1, s) < NEAR_NOTE);
        let notes: Vec<Option<usize>> = row.chunks.iter().map(note).collect();
        let mut chunks: Vec<Chunk> = Vec::new();
        for (i, mut c) in std::mem::take(&mut row.chunks).into_iter().enumerate() {
            // Contractions like "I'll" and "I'm"
            if ["l’m", "l’ll", "l’ve", "l’d"].contains(&c.text.trim_end_matches(|c| MARKS.contains(c))) {
                c.text.replace_range(..1, "I");
            }
            // Hardly any word ends with these letters.
            if let Some(word) = c.text.strip_suffix('l')
                && word.ends_with(|c: char| "bcdfgkmnpstz".contains(c))
                && known.contains(word)
                && !known.contains(&c.text)
            {
                c.text = format!("{word}!");
            }
            let part = chunks.last().is_some_and(|last| last.hyphen) || c.hyphen;
            if !stroke(&c) || part {
                chunks.push(c);
                continue;
            }
            let others = [i.checked_sub(1), Some(i + 1)].into_iter().flatten();
            let own = notes[i].is_some() && others.filter_map(|o| notes.get(o)).all(|&o| o != notes[i]);
            if own && c.text != "!" {
                c.text.replace_range(..1, "I");
                chunks.push(c);
                continue;
            }
            match chunks.last_mut() {
                Some(last)
                    if c.x0 - last.x1 < near
                        && last.text.ends_with(char::is_alphabetic)
                        && known.contains(&last.text)
                        && !known.contains(&format!("{}l", last.text)) =>
                {
                    last.text.push('!');
                    last.x1 = c.x1;
                    last.pieces.extend(c.pieces);
                }
                _ => chunks.push(c),
            }
        }
        row.chunks = chunks;
    }
}

/// The note that a word belongs to most likely.
fn nearest(events: &[Sung], x0: f32, x1: f32, s: f32) -> Option<usize> {
    let distance = |e: usize| events[e].distance(x0, x1, s);
    (0..events.len()).min_by(|&a, &b| distance(a).total_cmp(&distance(b)))
}

/// Removes the first word from a chunk with several ones and returns the others.
fn split(
    c: &mut Chunk,
    strip: &Strip,
    events: &[Sung],
    known: &Known,
    (start, zoom): (f32, f32),
    s: f32,
) -> Option<Chunk> {
    /// Compared with the other gaps, and in x-heights.
    const CLEAR: f32 = 1.6;
    const WIDE: f32 = 0.2;
    /// From words that touch each other to their notes, in staff spacings.
    const AT_NOTE: f32 = 1.0;
    let letters: Vec<char> = c.text.chars().collect();
    if known.contains(&c.text) || letters.len() != c.hits.len() || letters.len() < 3 {
        return None;
    }
    let place = |h: &Hit| start + (h.x + HALO) as f32 * zoom;
    let mut pieces: Vec<Piece> = c.pieces.iter().map(|&i| strip.pieces[i as usize - 1]).collect();
    pieces.sort_by_key(|p| p.x0);
    // Gaps between the pieces, with their ends
    let mut end = 0;
    let mut gaps: Vec<(f32, f32)> = Vec::new();
    for p in &pieces {
        if end > 0 && p.x0 > end {
            gaps.push((end as f32, p.x0 as f32));
        }
        end = end.max(p.x1);
    }
    let widest = gaps.iter().map(|g| g.1 - g.0).fold(0.0, f32::max);
    let word = |text: &[char]| {
        let text: String = text.iter().collect();
        known.contains(&text) && (text.chars().filter(|c| c.is_alphabetic()).count() > 1 || "aAIoO".contains(&text))
    };
    let note = |x0: f32, x1: f32| nearest(events, x0, x1, s);
    // One gap is much wider than those between the letters.
    let second = gaps
        .iter()
        .map(|g| g.1 - g.0)
        .filter(|g| *g < widest)
        .fold(0.0, f32::max);
    let clear = widest > CLEAR * second && gaps.len() > 1 && widest > WIDE * X_HEIGHT * zoom;
    let syllable = |text: &[char]| text.iter().any(|&c| is_vowel(c));
    // Otherwise, all words have to be known.
    let mut rest = vec![false; letters.len() + 1];
    rest[letters.len()] = true;
    for k in (0..letters.len()).rev() {
        rest[k] = (k + 1..=letters.len()).any(|n| rest[n] && word(&letters[k..n]));
    }
    let good = |&k: &usize, guess: bool| {
        let x = place(&c.hits[k]);
        let gap = gaps.iter().find(|g| (g.1 - x).abs() < 3.0 * zoom)?;
        let apart = note(c.x0, gap.0) != note(gap.1, c.x1.min(gap.1 + s));
        let known = rest[k] && word(&letters[..k]) && gap.1 - gap.0 >= 0.7 * widest;
        let wide = clear && gap.1 - gap.0 == widest && syllable(&letters[..k]) && syllable(&letters[k..]);
        ((!guess && known || guess && wide) && apart).then_some((k, *gap))
    };
    // Without any gap, each of them stands exactly at its note.
    let touching = |&k: &usize| {
        let x = place(&c.hits[k]);
        let at = |x0: f32, x1: f32| note(x0, x1).filter(|&e| events[e].distance(x0, x1, s) < AT_NOTE);
        let last = (k + 1..=letters.len()).rfind(|&n| word(&letters[k..n]) && rest[n])?;
        let end = c.hits.get(last).map_or(c.x1, &place);
        let (a, b) = (at(c.x0, x)?, at(x, end)?);
        (word(&letters[..k]) && a != b && k > 1 && last > k + 1).then_some((k, (x, x)))
    };
    let (k, gap) = (1..letters.len())
        .find_map(|k| good(&k, false))
        .or_else(|| (1..letters.len()).find_map(|k| touching(&k)))
        .or_else(|| (2..letters.len() - 1).find_map(|k| good(&k, true)))?;
    let first = |p: &Piece| ((p.x0 + p.x1) as f32) < gap.0 + gap.1;
    let (before, after): (Vec<Piece>, Vec<Piece>) = pieces.into_iter().partition(first);
    let ids = |pieces: Vec<Piece>| pieces.iter().map(|p| p.id).collect();
    let rest = Chunk {
        x0: gap.1,
        x1: c.x1,
        pieces: ids(after),
        line: c.line.clone(),
        hits: c.hits.split_off(k),
        text: letters[k..].iter().collect(),
        ..*c
    };
    (c.x1, c.pieces, c.text, c.hyphen) = (gap.0, ids(before), letters[..k].iter().collect(), false);
    Some(rest)
}

/// Possible text of a syllable.
struct Reading {
    text: String,
    hits: Vec<Hit>,
    /// Ink that it explains, minus its price.
    gain: f32,
    bonus: f32,
}

/// The possible texts of one chunk, the best one first.
fn readings(
    c: &Chunk,
    font: &Font,
    fits: &Fits,
    known: &Known,
    texts: &Texts,
    index: &HashMap<char, usize>,
    last_round: bool,
) -> Vec<Reading> {
    const KNOWN: usize = 6;
    const SIMILAR: usize = 3;
    const KEPT: usize = 10;
    let letter = |h: &Hit| font.letters[h.letter].char;
    let mut found: Vec<Vec<Hit>> = vec![c.hits.clone()];
    // Texts that explain much less are not worth a comparison.
    let least = c.gain - MAX_LOSS - Known::BONUS;
    // The punctuation that was read can follow all known texts.
    let end = c.hits.last().map(|h| h.letter);
    let end = end.filter(|&l| MARKS.contains(font.letters[l].char));
    if last_round || !known.contains(&c.text) {
        let all = read_as(&c.line, font, fits, texts, end, KNOWN, least);
        found.extend(all.into_iter().map(|r| r.1));
    }
    for i in 0..found.len().min(2) {
        for (k, others) in similar(font, fits, &found[i], SIMILAR).into_iter().enumerate() {
            for other in others {
                let mut hits = found[i].clone();
                hits[k] = other;
                found.push(hits);
            }
        }
    }
    let mut other: Vec<String> = Vec::new();
    for hits in found.iter().take(3) {
        let text: String = hits.iter().map(letter).collect();
        for (a, b) in ALIKE {
            other.extend(
                text.match_indices(a)
                    .map(|(i, _)| [&text[..i], b, &text[i + a.len()..]].concat()),
            );
        }
    }
    other.sort();
    other.dedup();
    let other: Vec<Vec<usize>> = other.iter().filter_map(|t| spelled(t, index)).collect();
    for t in other {
        found.extend(
            read_as(&c.line, font, fits, &Texts::one(t), None, 1, 0.0)
                .into_iter()
                .map(|r| r.1),
        );
    }
    for hits in &mut found {
        if let Some(text) = by_height(&c.line, font, hits)
            && let Some(t) = spelled(&text, index)
            && let Some((_, other)) = read_as(&c.line, font, fits, &Texts::one(t), None, 1, 0.0).pop()
        {
            *hits = other;
        }
    }
    let mut out: Vec<Reading> = Vec::new();
    for hits in found.into_iter().filter(|h| !h.is_empty()) {
        let text: String = hits.iter().map(letter).collect();
        if out.iter().all(|r| r.text != text) {
            let (gain, bonus) = (explained(&c.line, font, &hits), known.bonus(&text));
            out.push(Reading {
                text,
                hits,
                gain,
                bonus,
            });
        }
    }
    out.sort_by(|a, b| (b.gain + b.bonus).total_cmp(&(a.gain + a.bonus)));
    out.truncate(KEPT);
    out
}

fn spelled(text: &str, index: &HashMap<char, usize>) -> Option<Vec<usize>> {
    text.chars().map(|c| index.get(&c).copied()).collect()
}

/// How similar two prints are, 0..1.
fn likeness(a: &Line, b: &Line) -> f32 {
    const SHIFT: i32 = 3;
    let first = |l: &Line| l.baseline + l.dy;
    let at = |dx: i32, dy: i32| {
        let mut sum = 0.0;
        for y in 0..a.height as i32 {
            let v = y - first(a) + first(b) + dy;
            if !(0..b.height as i32).contains(&v) {
                continue;
            }
            let p = &a.ink[y as usize * a.width..][..a.width];
            let q = &b.ink[v as usize * b.width..][..b.width];
            let (p, q) = if dx < 0 {
                (&p[-dx as usize..], q)
            } else {
                (p, &q[dx as usize..])
            };
            sum += p.iter().zip(q).map(|p| p.0 * p.1).sum::<f32>();
        }
        sum
    };
    let limit = SHIFT.min(a.width.min(b.width) as i32 - 1);
    let all = (-limit..=limit).flat_map(|dx| (-1..=1).map(move |dy| (dx, dy)));
    let best = all.map(|(dx, dy)| at(dx, dy)).fold(0.0, f32::max);
    best / (a.energy() * b.energy()).sqrt().max(0.01)
}

/// What speaks for the chosen text of a syllable.
#[derive(Default)]
struct Evidence {
    /// How much better it is than all other texts, together with the equal prints and for the own print alone.
    margin: f32,
    own: f32,
    known: bool,
    /// How well the worst letter fits, 1 at best.
    worst: f32,
}

impl Evidence {
    /// How likely the text is right. The weights come from transcribed pages. `score`: explained share of the ink.
    fn probability(&self, score: f32) -> f32 {
        let known = if self.known { 0.31 } else { 0.0 };
        let sum = 1.04 * score + 0.38 * self.margin.min(6.0) + 0.73 * self.own.min(6.0) + 1.25 * self.worst.min(1.2);
        1.0 / (1.0 + (1.9 - known - sum).exp())
    }
}

/// Another chunk with (almost) the same print
#[derive(Clone, Copy)]
struct Voter {
    chunk: usize,
    /// How much it counts
    weight: f32,
    /// In the same place of another line of the same system, where the text is the same in most cases
    aligned: bool,
}

/// The chunks with (almost) the same print as each one. `system`: the one of each staff.
fn equal_prints(strips: &[Strip], rows: &[Row], system: &[usize], x: f32) -> Vec<Vec<Voter>> {
    /// So many equal prints have a say.
    const VOTERS: usize = 6;
    let mut chunks: Vec<(usize, usize, &Chunk)> = Vec::new();
    for (k, r) in rows.iter().enumerate() {
        chunks.extend(r.chunks.iter().map(|c| (system[strips[r.strip].staff], k, c)));
    }
    let mut voters: Vec<Vec<Voter>> = vec![Vec::new(); chunks.len()];
    for i in 0..chunks.len() {
        for j in 0..i {
            let ((s, r, a), (t, q, b)) = (&chunks[i], &chunks[j]);
            if a.line.width.abs_diff(b.line.width) > 4 {
                continue;
            }
            let aligned = s == t && r != q && (a.x0 + a.x1 - b.x0 - b.x1).abs() < 1.5 * x;
            let (low, high) = if aligned { (0.5, 0.75) } else { (0.7, 0.9) };
            let weight = ((likeness(&a.line, &b.line) - low) / (high - low)).clamp(0.0, 1.0);
            if weight > 0.0 {
                let voter = |chunk: usize| Voter { chunk, weight, aligned };
                voters[i].push(voter(j));
                voters[j].push(voter(i));
            }
        }
    }
    for v in &mut voters {
        v.sort_by(|a, b| b.weight.total_cmp(&a.weight));
        v.truncate(VOTERS);
    }
    voters
}

/// Chooses the text of each chunk, together with the chunks that look the same. `system`: the one of each staff.
fn decide(rows: &mut [Row], font: &Font, fits: &[Fits], known: &Known, equal: &[Vec<Voter>], last_round: bool) {
    /// No equal print has a veto.
    const MAX_AGAINST: f32 = 6.0;
    let mut index: HashMap<char, usize> = HashMap::new();
    for (i, l) in font.letters.iter().enumerate() {
        index.entry(l.char).or_insert(i);
    }
    let texts = Texts::new(known.0.iter().filter_map(|t| spelled(t, &index)).collect());
    let chunks: Vec<&mut Chunk> = rows.iter_mut().flat_map(|r| &mut r.chunks).collect();
    let own: Vec<Vec<Reading>> = chunks
        .iter()
        .zip(fits)
        .map(|(c, fits)| match c.hits.is_empty() {
            true => Vec::new(),
            false => readings(c, font, fits, known, &texts, &index, last_round),
        })
        .collect();
    let mut chosen: Vec<(Vec<Hit>, f32, Evidence)> = Vec::new();
    for i in 0..chunks.len() {
        let equal = equal[i].iter().filter(|v| !own[v.chunk].is_empty());
        // Everything that one of them can be
        let mut all: Vec<&str> = own[i].iter().map(|r| r.text.as_str()).collect();
        for v in equal.clone() {
            all.extend(own[v.chunk].iter().take(4).map(|r| r.text.as_str()));
        }
        all.sort();
        all.dedup();
        let gain = |k: usize, text: &str| -> (f32, Vec<Hit>) {
            if let Some(r) = own[k].iter().find(|r| r.text == text) {
                return (r.gain, r.hits.clone());
            }
            let Some(spelling) = spelled(text, &index) else {
                return (0.0, Vec::new());
            };
            let line = &chunks[k].line;
            let found = read_as(line, font, &fits[k], &Texts::one(spelling), None, 1, 0.0).pop();
            // A small letter where a capital is, or a vowel without its dots
            let found = found.filter(|f| by_height(line, font, &f.1).is_none());
            found.map_or((0.0, Vec::new()), |(_, hits)| (explained(line, font, &hits), hits))
        };
        let core = |t: &str| t.trim_end_matches(|c| MARKS.contains(c)).to_string();
        // The ink decides for the others, and the bonus counts only once.
        let most = |k: usize| own[k].iter().map(|r| r.gain).fold(0.0, f32::max);
        let best = most(i);
        let mut results: Vec<(f32, f32, &str, Vec<Hit>)> = Vec::new();
        for text in all {
            let (own_gain, hits) = gain(i, text);
            // Elsewhere, they only have a say in the letters: "la," is not "la" because most others have no comma.
            let vote = |v: &Voter| {
                let j = v.chunk;
                let same = own[j].iter().filter(|r| !v.aligned && core(&r.text) == core(text));
                same.map(|r| r.gain).fold(gain(j, text).0, f32::max) - most(j)
            };
            let votes = equal.clone().map(|v| v.weight * vote(v).max(-MAX_AGAINST));
            let total = own_gain + known.bonus(text) + votes.sum::<f32>();
            if own_gain > best - MAX_LOSS && !hits.is_empty() {
                results.push((total, own_gain, text, hits));
            }
        }
        results.sort_by(|a, b| b.0.total_cmp(&a.0));
        let Some(first) = results.first() else {
            chosen.push((Vec::new(), 0.0, Evidence::default()));
            continue;
        };
        let other = results
            .iter()
            .find(|r| core(r.2) != core(first.2))
            .map_or(first.0 - MAX_LOSS, |r| r.0);
        let others = results.iter().filter(|r| core(r.2) != core(first.2));
        let own = others.map(|r| first.1 - r.1).fold(f32::MAX, f32::min);
        let worst = first.3.iter().map(|h| h.gain / font.letters[h.letter].energy());
        let evidence = Evidence {
            margin: first.0 - other,
            own,
            known: known.contains(first.2),
            worst: worst.fold(f32::MAX, f32::min),
        };
        chosen.push((first.3.clone(), first.1, evidence));
    }
    for (c, (hits, gain, evidence)) in chunks.into_iter().zip(chosen) {
        c.set(gain, hits, font);
        c.sure = evidence.probability(c.score);
    }
}

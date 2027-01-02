//! Reads the syllables of the lyrics: finds the font, learns the shapes of the letters from the page, and compares the
//! possible texts of each syllable. The same text usually stands below several staves and returns later, so that equal
//! prints decide together.

use crate::fitted::{Atom, Fitted, Lexicon, Look, Printer, Templates, all_arcs, atoms, read_arcs, read_fitted};
use crate::letters::{
    BLURRED, BOOK_FONTS, Fits, Font, HALO, Hit, LANGUAGES, Letter, Line, Shapes, Texts, X_HEIGHT, accents,
    choose_capitals, explained, fonts, has_bar, has_slanted_tail, has_tail, is_prose, is_prose_word, known_syllables,
    known_words, mark_behind, plain, printed, prose_fonts, read, read_as, read_far, read_level, rise, similar,
    stretched, title_font, with_narrow_capitals,
};
use crate::lyrics::{Chunk, Piece, Row, Strip, Sung, is_vowel, take_brackets};
use crate::prose::is_in_capitals;
use crate::strokes::{arches, is_broken};
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::sync::{Arc, LazyLock};

/// Paper beside a chunk, in x-heights.
const MARGIN: f32 = 0.35;

/// How the letters are printed: number of the font, width, edge and thickness, see [`printed`], and x-height
pub(crate) type Print = (usize, f32, f32, f32, f32);

/// Reads all chunks: first finds the font, then learns the shapes of the letters from the page. `x` is the x-height,
/// `sung` the notes of each staff with the staff spacing.
pub(crate) fn read_rows(strips: &[Strip], rows: &mut Vec<Row>, x: f32, system: &[usize], sung: (&[Vec<Sung>], f32)) {
    /// Lines that show another font, and the x-heights that are tried for it
    const MIN_LINES: usize = 2;
    const SIZES: [f32; 4] = [0.8, 0.9, 1.0, 1.1];
    /// Even in the wrong font, some words of a text are read right, but none of pictures and other signs.
    const MIN_KNOWN: f32 = 0.15;
    /// But a song that is read in its own font consists of words, unlike tempo marks and pictures.
    const MIN_SONG: f32 = 0.6;
    let all = fonts();
    // Lines that go only over a part of the width can be anything. They may only take part if they are certainly text.
    let (mut now, other) = find_print(strips, rows, x, &all, (false, None));
    let mut others = vec![other];
    drop_noise(strips, rows, &all, now);
    if rows.iter().any(|r| r.own.is_some()) {
        let (print, other) = find_print(strips, rows, x, &all, (true, None));
        now = print;
        others.push(other);
    }
    let known = Known::new();
    // Shares of the ink that the letters explain, and of the letters that belong to known words
    let shares = |rows: &[Row]| {
        let words = rows.iter().flat_map(|r| &r.chunks);
        let words: Vec<&Chunk> = words.filter(|c| c.text.chars().count() > 1).collect();
        let ink = words.iter().map(|c| c.line.energy()).sum::<f32>();
        let letters = |c: &&Chunk| c.text.chars().count() as f32;
        let sure = words.iter().copied().filter(|c| known.contains(&c.text));
        (
            words.iter().map(|c| c.gain).sum::<f32>() / ink.max(1.0),
            sure.map(|c| letters(&c)).sum::<f32>() / words.iter().map(letters).sum::<f32>().max(1.0),
        )
    };
    let learned = |rows: &mut [Row], (f, width, edge, bold, x): Print| {
        let shapes = Shapes::new(&all, f, |l| printed(&stretched(l, width), edge, bold));
        let mut level = printed(&stretched(&all[f], width), edge, bold);
        level.retain(is_small);
        let level = Font::new(level);
        for r in rows.iter_mut() {
            let lines: Vec<Line> = r.chunks.iter().map(|c| cut(&strips[r.strip], r, c, x)).collect();
            r.chunks.iter_mut().zip(lines).for_each(|(c, line)| c.line = line);
        }
        learn(strips, rows, x, system, (shapes, &level, None), &known, Some(sung));
        shares(rows)
    };
    let mut others: Vec<Print> = others.into_iter().flatten().filter(|o| o.0 != now.0).collect();
    others.dedup_by_key(|o| o.0);
    let mut others: Vec<(Print, Vec<Row>)> = others.into_iter().map(|o| (o, rows.clone())).collect();
    let mut best = learned(rows, now);
    // Only the learned letters show which one is right.
    for (other, read) in &mut others {
        let found = learned(read, *other);
        if is_better(found, best) {
            std::mem::swap(rows, read);
            (now, best) = (*other, found);
        }
    }
    // The other song on the page can be printed in another font, in another size.
    let apart = lines_apart(rows, x);
    if apart.len() >= MIN_LINES {
        let song: Vec<Row> = apart.iter().map(|&i| rows[i].clone()).collect();
        let before = shares(&song);
        let prints = SIZES.map(|k| find_print(strips, &song, k * x, &all, (true, None)));
        let read = prints
            .into_iter()
            .flat_map(|p| [Some(p.0), p.1])
            .flatten()
            .map(|print| {
                let mut read = song.clone();
                (learned(&mut read, print), read)
            });
        let better = read.filter(|(found, _)| before.1 > MIN_KNOWN && found.1 >= MIN_SONG && is_better(*found, before));
        let best = better.max_by(|(a, _), (b, _)| (a.0 + a.1).total_cmp(&(b.0 + b.1)));
        for (i, r) in apart.into_iter().zip(best.into_iter().flat_map(|b| b.1)) {
            rows[i] = r;
        }
    }
    let (f, width, _, _, size) = now;
    read_italics(strips, rows, size, system, &all, (f, width), &known);
    // The translation often stands below in italics.
    if let Some(groups) = two_styles(strips, rows, &all, now) {
        for (mut own, better) in groups {
            // Lines like "a tempo" are no translation, and other letters do not help them.
            own.retain(|&i| !rows[i].is_direction(x));
            if own.is_empty() {
                continue;
            }
            let some: Vec<Row> = own.iter().map(|&i| rows[i].clone()).collect();
            let mut read = some.clone();
            let (print, _) = find_print(strips, &some, x, &all, (true, None));
            let (found, before) = (learned(&mut read, print), shares(&some));
            if has_own_style(better, found.0, before.0) {
                own.iter().zip(read).for_each(|(&i, r)| rows[i] = r);
            }
        }
    }
}

/// Reads text that is not sung, in lines that are printed alike. `print`: how, if it is known from another size `x` of the
/// small letters; `sharp`: the print that explained them so far, if they are to be read as blurred ones. Nothing is read if they
/// are not blurred.
pub(crate) fn read_prose_rows(
    strips: &[Strip],
    rows: &mut Vec<Row>,
    (x, sharp): (f32, Option<Print>),
    print: &mut Option<Print>,
) -> Option<Typeset> {
    /// Less of the ink is explained in pictures.
    const PICTURE: f32 = 0.3;
    /// More of it is explained if the font is about right.
    const GOOD: f32 = 0.65;
    /// Bold letters have to be so much better, because they are rare.
    const BOLD: f32 = 0.04;
    let all = all_fonts();
    let titles = all.len() - 1;
    let known = Known::prose();
    let system: Vec<usize> = (0..strips.len()).collect();
    let usual = &all[..BOOK_FONTS];
    let (first, other) = match *print {
        Some((f, width, edge, bold, _)) => ((f, width, edge, bold, x), None),
        None => find_print(strips, rows, x, usual, (false, sharp)),
    };
    if sharp.is_some() && first.2 < BLURRED {
        return None;
    }
    let mut prints: VecDeque<Print> = [Some(first), other].into_iter().flatten().collect();
    let mut bold_ones = print.is_none() && sharp.is_none();
    let mut best: Option<(f32, Print, Vec<Row>, Font)> = None;
    let mut poor = true;
    let mut others: Vec<Row> = Vec::new();
    while let Some(now) = prints.pop_front() {
        let (f, width, edge, bold, x) = now;
        let own = match f {
            f if f < BOOK_FONTS => usual,
            f if f < titles => &all[..titles],
            _ => all,
        };
        let mut read = rows.clone();
        let shapes = Shapes::new(own, f, |l| printed(&stretched(l, width), edge, bold));
        let mut level = printed(&stretched(&all[f], width), edge, bold);
        let mut capitals = level.clone();
        level.retain(is_small);
        let level = Font::new(level);
        capitals.retain(is_capital);
        let capitals = Font::new(capitals);
        for r in &mut read {
            let lines: Vec<Line> = r.chunks.iter().map(|c| cut(&strips[r.strip], r, c, x)).collect();
            r.chunks.iter_mut().zip(lines).for_each(|(c, line)| c.line = line);
        }
        let font = learn(
            strips,
            &mut read,
            x,
            &system,
            (shapes, &level, Some(&capitals)),
            &known,
            None,
        );
        let words = || read.iter().flat_map(|r| &r.chunks);
        let letters = |c: &Chunk| c.text.chars().count() as f32;
        let explained = words().map(|c| c.gain).sum::<f32>() / words().map(|c| c.line.energy()).sum::<f32>().max(1.0);
        let sure = words().filter(|c| known.contains(&c.text)).map(letters).sum::<f32>();
        let worth = explained + 0.25 * sure / words().map(letters).sum::<f32>().max(1.0);
        let worth = worth - if f < BOOK_FONTS { 0.0 } else { BOLD };
        poor &= explained < GOOD;
        let mut other = Some((worth, now, read, font));
        if best.as_ref().is_none_or(|b| worth > b.0) {
            std::mem::swap(&mut best, &mut other);
        }
        others.extend(other.into_iter().flat_map(|o| o.2));
        if explained < PICTURE {
            break;
        }
        // The samples only show how small letters are printed, so that the bold ones are always learned and compared.
        if prints.is_empty() && poor && std::mem::take(&mut bold_ones) {
            let (f, width, edge, bold, x) = find_print(strips, rows, x, &all[BOOK_FONTS..titles], (false, None)).0;
            prints.push_back((BOOK_FONTS + f, width, edge, bold, x));
        }
    }
    let (_, now, read, font) = best?;
    *rows = read;
    *print = Some(now);
    static USUAL: LazyLock<Templates> = LazyLock::new(|| Templates::new(&all_fonts()[..BOOK_FONTS]));
    static ALL: LazyLock<Templates> = LazyLock::new(|| Templates::new(all_fonts().split_last().unwrap().1));
    static TITLES: LazyLock<Templates> = LazyLock::new(|| Templates::new(all_fonts()));
    let (f, width, edge, bold, _) = now;
    let templates = match f {
        f if f < BOOK_FONTS => &*USUAL,
        f if f < titles => &*ALL,
        _ => &*TITLES,
    };
    Some(Typeset {
        others,
        print: now,
        font,
        more: OnceCell::new(),
        printer: Printer::new(templates, Look { edge, bold, width }),
    })
}

/// The fonts for texts that are not sung, and behind them the one for titles
fn all_fonts() -> &'static [Vec<Letter>] {
    static FONTS: LazyLock<Vec<Vec<Letter>>> = LazyLock::new(|| {
        let mut all = prose_fonts();
        all.push(title_font());
        all
    });
    &FONTS
}

/// How the lines are printed if they have the font for titles
pub(crate) fn title_print(strips: &[Strip], rows: &[Row], x: f32) -> Print {
    let (last, _) = all_fonts().split_last().expect("fonts");
    let (_, width, edge, bold, x) = find_print(strips, rows, x, std::slice::from_ref(last), (false, None)).0;
    (all_fonts().len() - 1, width, edge, bold, x)
}

/// The letters of some lines as they look on the page
pub(crate) struct Typeset {
    /// The same lines read with other fonts
    pub(crate) others: Vec<Row>,
    print: Print,
    font: Font,
    /// The same letters and those of other languages
    more: OnceCell<Font>,
    printer: Printer,
}

impl Typeset {
    /// Have the letters no serifs?
    pub(crate) fn is_sans(&self) -> bool {
        const SANS: [usize; 3] = [4, 8, BOOK_FONTS];
        SANS.contains(&self.print.0)
    }
}

/// An unknown word, if a letter of another language explains its ink better, as in "Dvořák". Only the same letter with another
/// accent is compared, and only among small letters, because capitals in old prints often have specks beside them.
fn accented(strip: &Strip, r: &Row, c: &Chunk, typeset: &Typeset) -> Option<String> {
    /// So much better, as a share of the ink of a letter
    const BETTER: f32 = 0.07;
    /// Price of a letter whose ink is not missing in the old text, and which would only fit bold or blurred print better: one
    /// that differs in more than a mark, or whose mark replaces dots
    const SIMILAR: f32 = 3.0;
    /// Share of the ink that is explained if the other letters are right
    const GOOD: f32 = 0.5;
    /// Two letters of a word can have accents.
    const MOST: usize = 2;
    static ACCENTS: LazyLock<Vec<Vec<Letter>>> = LazyLock::new(accents);
    let word = |text: &str| text.trim_matches(|c: char| !c.is_alphanumeric()).to_string();
    let count = word(&c.text).chars().filter(|c| c.is_alphabetic()).count();
    if count < 3 || word(&c.text).split('-').all(is_prose_word) {
        return None;
    }
    let (f, width, edge, bold, x) = typeset.print;
    let own = ACCENTS.get(f)?;
    // The prices are for reading. All accents are rare, and would have to explain more than their little ink.
    let font = typeset.more.get_or_init(|| {
        let more = printed(&stretched(own, width), edge, bold);
        Font::without_prices([typeset.font.letters.clone(), more].concat())
    });
    let mut line = cut(strip, r, c, x);
    line.dy = c.line.dy;
    let fits = Fits::new(&line, font, line.dy);
    let least = BETTER * line.energy() / count as f32;
    let mut text = c.text.clone();
    for _ in 0..MOST {
        let others = |(k, old): (usize, char)| {
            let alike = move |new: &char| {
                let same = plain(*new) == plain(old) || !old.is_ascii() && old != 'ß';
                old.is_lowercase() && *new != old && same
            };
            let with = |new: char| {
                text.chars()
                    .enumerate()
                    .map(|(i, c)| if i == k { new } else { c })
                    .collect::<String>()
            };
            let price = |new: char| {
                let dots = [('i', 'i'), ('ä', 'a'), ('ö', 'o'), ('ü', 'u')].contains(&(old, plain(new)));
                let similar = "łøæœ".contains(new) || dots;
                if similar { SIMILAR } else { 0.0 }
            };
            let all = own.iter().map(|l| l.char).filter(alike);
            all.map(|new| (with(new), price(new))).collect::<Vec<_>>()
        };
        let gain = |(new, price): (String, f32)| {
            let [old, gain] = compared(&line, (font, &fits), [&text, &new], |_| Vec::new())?;
            (old > GOOD * line.energy()).then_some((gain - old - price, new))
        };
        let all = text.chars().enumerate().flat_map(others).filter_map(gain);
        let Some((_, best)) = all.filter(|g| g.0 > least).max_by(|a, b| a.0.total_cmp(&b.0)) else {
            break;
        };
        text = best;
    }
    (text != c.text).then_some(text)
}

/// How much ink of the word two texts explain if both are printed with the same letters, and how much there is. All letters that
/// they share are equally right or wrong then, and only the others count.
pub(crate) fn gains(strip: &Strip, r: &Row, c: &Chunk, typeset: &Typeset, texts: [&str; 2]) -> Option<[f32; 3]> {
    gains_of_all(strip, r, c, typeset, &[texts]).pop()?
}

/// The same for several pairs of texts
pub(crate) fn gains_of_all(
    strip: &Strip,
    r: &Row,
    c: &Chunk,
    typeset: &Typeset,
    pairs: &[[&str; 2]],
) -> Vec<Option<[f32; 3]>> {
    let mut line = cut(strip, r, c, typeset.print.4);
    line.dy = c.line.dy;
    let atoms = atoms_of(strip, r.baseline, c, (typeset.print.4, line.width));
    let fits = Fits::new(&line, &typeset.font, line.dy);
    let arcs = OnceCell::new();
    let fitted = |words: &Lexicon| {
        let arcs = arcs.get_or_init(|| all_arcs(&line, &atoms, &typeset.printer, (&typeset.font, &fits)));
        read_arcs(line.width, arcs, words)
    };
    let gains = |texts: &[&str; 2]| {
        let [first, second] = compared(&line, (&typeset.font, &fits), *texts, fitted)?;
        Some([first, second, line.energy()])
    };
    pairs.iter().map(gains).collect()
}

/// See [`gains`]. `fitted`: the readings with these words and letters that have a size of their own
fn compared(
    line: &Line,
    (font, fits): (&Font, &Fits),
    texts: [&str; 2],
    fitted: impl Fn(&Lexicon) -> Vec<Fitted>,
) -> Option<[f32; 2]> {
    let index: HashMap<char, usize> = font
        .letters
        .iter()
        .enumerate()
        .rev()
        .map(|(i, l)| (l.char, i))
        .collect();
    let letters = [spelled(texts[0], &index)?, spelled(texts[1], &index)?];
    let [first, second] = letters.map(|t| {
        let (_, hits) = read_as(line, font, fits, &Texts::one(t), None, 1, 0.0).pop()?;
        Some(explained(line, font, &hits))
    });
    let (first, second) = (first?, second?);
    // One of them was often read with such letters. They explain more, so that both texts need them.
    let words = texts.iter().flat_map(|t| t.split(|c: char| !c.is_alphabetic()));
    let all = fitted(&Lexicon::new(words.filter(|w| !w.is_empty())));
    let gain = |text: &str| {
        let own = all.iter().filter(|f| f.text == text).map(|f| gain_of(line, f).0);
        own.max_by(f32::total_cmp)
    };
    let both = gain(texts[0]).zip(gain(texts[1]));
    Some(both.map_or([first, second], |b| [b.0.max(first), b.1.max(second)]))
}

/// The ink that a reading with letters of any size explains, and its font
fn gain_of(line: &Line, f: &Fitted) -> (f32, Font) {
    /// Price of each letter, because each one has its own size
    const LETTER: f32 = 0.7;
    let font = Font::with_prices(f.letters.clone(), true);
    (explained(line, &font, &f.hits) - LETTER * f.stretched as f32, font)
}

/// The ink of the pieces of a word. `width`: that of its line
fn atoms_of(strip: &Strip, baseline: f32, c: &Chunk, (x, width): (f32, usize)) -> Vec<Atom> {
    let (x0, x1) = (c.x0 - MARGIN * x, c.x1 + MARGIN * x);
    let ink = |i: &u32| strip.line(&[*i], x0, x1, baseline, x).ink;
    atoms(c.pieces.iter().map(ink).collect(), width)
}

/// Reads the words of a line again, see [`fit_letters`], and divides those that run together.
pub(crate) fn fit_row(strip: &Strip, r: &mut Row, typeset: &Typeset) {
    let words = std::mem::take(&mut r.chunks);
    let fitted = |c: &Chunk, abbreviated: bool| {
        let mut c = c.clone();
        fit_letters(strip, r.baseline, &mut c, typeset, abbreviated);
        c
    };
    let mut read: Vec<Chunk> = words.iter().map(|c| fitted(c, false)).collect();
    // In titles, all words can have capitals.
    let count = |is: fn(char) -> bool| read.iter().flat_map(|c| c.text.chars()).filter(|&c| is(c)).count();
    if count(char::is_uppercase) < count(char::is_lowercase) {
        for (c, own) in read.iter_mut().zip(&words).filter(|(c, _)| is_abbreviation(&c.text)) {
            *c = fitted(own, true);
        }
    }
    dots_as_beside(&mut read);
    for mut c in read {
        if let Some(text) = in_two_pieces(strip, r, &c, typeset) {
            c.text = text;
        }
        if let Some(text) = accented(strip, r, &c, typeset) {
            c.text = text;
        }
        match divided(strip, r, &c, typeset) {
            Some(parts) => r.chunks.extend(parts),
            None => r.chunks.push(c),
        }
    }
}

/// Between letters like "i" with a clear dot, one whose stem goes up to the dot without a gap is an "l". In heavy print, all dots
/// can touch their letters.
pub(crate) fn dots_as_beside(words: &mut [Chunk]) {
    /// Heights in x-heights of the stem and of the gap below the dot
    const STEM: Range<f32> = 0.3..0.7;
    const GAP: Range<f32> = 0.95..1.25;
    /// Ink in the palest row of the gap, compared with the stem
    const OPEN: f32 = 0.4;
    const CLOSED: f32 = 0.8;
    let mut all: Vec<(usize, usize, f32)> = Vec::new();
    for (n, c) in words.iter().enumerate() {
        if c.text.chars().count() != c.hits.len() {
            continue;
        }
        for (k, _) in c.text.chars().enumerate().filter(|l| l.1 == 'i') {
            let end = c.hits.get(k + 1).map_or(c.line.width, |h| h.x + HALO);
            let columns = c.hits[k].x + HALO..end.min(c.line.width);
            let (stem, gap) = (darkest(&c.line, &columns, &STEM), darkest(&c.line, &columns, &GAP));
            let stem = stem.iter().sum::<f32>() / stem.len().max(1) as f32;
            let least = gap.iter().copied().fold(f32::MAX, f32::min);
            if !gap.is_empty() {
                all.push((n, k, least / stem.max(0.01)));
            }
        }
    }
    if !all.iter().any(|a| a.2 < OPEN) {
        return;
    }
    let known = Known::prose();
    all.retain(|a| a.2 > CLOSED && !known.contains(&words[a.0].text));
    for (n, k, _) in all {
        let text = words[n].text.chars().enumerate();
        words[n].text = text.map(|(i, c)| if i == k { 'l' } else { c }).collect();
    }
}

/// The text with two letters for one that they look like, if the print consists of two pieces there. Even in small print, no
/// letter is torn so often that they explain as much.
pub(crate) fn in_two_pieces(strip: &Strip, r: &Row, c: &Chunk, typeset: &Typeset) -> Option<String> {
    /// The letters, where the second one begins as a share of the width, and the share of the ink that the two may explain
    /// less. A real "U" explains 5 % more.
    const ALIKE: [(char, &str, Range<f32>, f32); 3] = [
        ('U', "LI", 0.6..1.0, 0.02),
        ('m', "rn", 0.25..0.55, 0.01),
        ('m', "rh", 0.25..0.55, 0.0),
    ];
    let x = typeset.print.4;
    let mut all: Vec<char> = c.text.chars().collect();
    if all.len() != c.hits.len() {
        return None;
    }
    let mut pieces: Vec<&Piece> = c.pieces.iter().map(|&i| &strip.pieces[i as usize - 1]).collect();
    pieces.retain(|p| (p.y1 - p.y0) as f32 > 0.8 * x);
    pieces.sort_by_key(|p| p.x0);
    let place = |k: usize| c.x0 + (c.hits[k].x as f32 + HALO as f32) * x / X_HEIGHT - MARGIN * x;
    let known = Known::prose();
    let own = all.clone();
    let places = (0..all.len()).rev();
    // The last place that was changed, and by how much its letters are better
    let mut best = (all.len(), 0.0);
    for (k, (letter, two, share, less)) in places.flat_map(|k| ALIKE.iter().map(move |a| (k, a))) {
        if own[k] != *letter {
            continue;
        }
        // Beside small letters, hardly any word has two capitals.
        if own[k] == 'U' && !(k > 0 && own[k - 1].is_uppercase()) {
            continue;
        }
        let (from, to) = (place(k), own.get(k + 1).map_or(c.x1, |_| place(k + 1)));
        let inside = from + share.start * (to - from)..from + share.end * (to - from);
        let mut pairs = pieces.windows(2);
        let torn = pairs.any(|p| p[0].x1 <= p[1].x0 && inside.contains(&(p[1].x0 as f32)));
        let end = c
            .hits
            .get(k + 1)
            .map_or(c.line.width, |h| (h.x + HALO).min(c.line.width));
        let arches = || arches(&c.line, (c.hits[k].x + HALO, end));
        let broken = || *letter == 'm' && arches().is_some_and(is_broken);
        // The letters behind have been decided.
        let behind = if best.0 == k { k + 2 } else { k + 1 };
        let with = |here: &str| -> String {
            own[..k]
                .iter()
                .copied()
                .chain(here.chars())
                .chain(all[behind..].iter().copied())
                .collect()
        };
        let (text, other) = (with(&letter.to_string()), with(two));
        if !torn && (known.contains(&text) || !broken()) {
            continue;
        }
        let [one, two, energy] = gains(strip, r, c, typeset, [&text, &other])?;
        let less = if torn { *less } else { 0.0 };
        let more = two - one + less * energy;
        if more > 0.0 && (best.0 != k || more > best.1) {
            (all, best) = (other.chars().collect(), (k, more));
        }
    }
    let text: String = all.into_iter().collect();
    (text != c.text).then_some(text)
}

/// The two parts of an unknown long word if they explain clearly more as words of their own, the second one with a capital.
/// Beside a "v" and the like, the gap between two words is hardly wider than those between letters.
fn divided(strip: &Strip, r: &Row, c: &Chunk, typeset: &Typeset) -> Option<[Chunk; 2]> {
    /// Least number of letters, and least width of a part and of the gap in x-heights
    const LONG: usize = 8;
    const PART: f32 = 2.0;
    const GAP: f32 = 0.06;
    /// So many of the widest gaps are tried.
    const TRIED: usize = 3;
    /// How much more the two words have to explain
    const CLEAR: f32 = 2.0;
    let known = Known::prose();
    let x = typeset.print.4;
    if c.text.chars().filter(|c| c.is_alphabetic()).count() < LONG || known.contains(&c.text) {
        return None;
    }
    let mut pieces: Vec<&Piece> = c.pieces.iter().map(|&i| &strip.pieces[i as usize - 1]).collect();
    pieces.sort_by_key(|p| p.x0);
    // The width of each gap, and the edges beside it
    let mut end = pieces.first()?.x1;
    let mut gaps: Vec<(f32, f32, f32)> = Vec::new();
    for p in &pieces[1..] {
        let edges = (end as f32, p.x0 as f32);
        gaps.push(((edges.1 - edges.0) / x, edges.0, edges.1));
        end = end.max(p.x1);
    }
    gaps.retain(|g| g.0 > GAP && g.1 - c.x0 > PART * x && c.x1 - g.2 > PART * x);
    gaps.sort_by(|a, b| b.0.total_cmp(&a.0));
    let worth = |c: &Chunk| c.gain + known.bonus(&c.text, (false, false));
    let part = |x0: f32, x1: f32| {
        let own = c.pieces.iter().copied();
        let mut part = Chunk {
            pieces: own
                .filter(|&i| (x0..x1).contains(&(strip.pieces[i as usize - 1].x0 as f32)))
                .collect(),
            x0,
            x1,
            text: String::new(),
            hits: Vec::new(),
            gain: 0.0,
            score: 0.0,
            ..c.clone()
        };
        part.line = cut(strip, r, &part, x);
        part.line.dy = c.line.dy;
        fit_letters(strip, r.baseline, &mut part, typeset, true);
        part
    };
    let words = |g: &(f32, f32, f32)| {
        let (first, second) = (part(c.x0, g.1), part(g.2, c.x1));
        let first = Chunk {
            hyphen: false,
            mark: None,
            around: (c.around.0, None),
            ..first
        };
        [
            first,
            Chunk {
                around: (None, c.around.1),
                ..second
            },
        ]
    };
    // Within a word, there is no capital behind a small letter.
    let ends = |c: &Chunk| c.text.ends_with(char::is_lowercase);
    let begins = |c: &Chunk| c.text.starts_with(char::is_uppercase) && c.text.contains(char::is_lowercase);
    let all = gaps.iter().take(TRIED).map(words);
    // Signs like the colon and the hyphen divide words as well, but they get lost beside a gap.
    let signs = |c: &Chunk| c.text.chars().filter(|c| "-–:.,;()".contains(*c)).count();
    let all = all.filter(|w| !is_same_word(&c.text, [&w[0].text, &w[1].text]));
    let all = all.filter(|w| ends(&w[0]) && begins(&w[1]) && signs(&w[0]) + signs(&w[1]) >= signs(c));
    let best = all
        .map(|w| (worth(&w[0]) + worth(&w[1]), w))
        .max_by(|a, b| a.0.total_cmp(&b.0))?;
    (best.0 > worth(c) + CLEAR).then_some(best.1)
}

/// Is a word the same as two others apart from the capital? A few of these look like the small letter, as in "Winter Sun".
fn is_same_word(word: &str, parts: [&str; 2]) -> bool {
    word != parts.concat() && word.to_lowercase() == parts.concat().to_lowercase()
}

/// Three or four capitals
fn is_abbreviation(word: &str) -> bool {
    is_in_capitals(word) && word.chars().filter(|c| c.is_alphabetic()).count() <= 4
}

/// How likely the words of a text are, see [`Known::bonus`]. `unclear`: how much of the ink is not explained; `abbreviated`:
/// see [`fit_letters`]
fn bonus_of(text: &str, unclear: f32, abbreviated: bool) -> f32 {
    /// More for each letter of known words that are longer. The paler the print, the more they count.
    const LONGER: f32 = 2.4;
    const SHORT: usize = 3;
    let known = Known::prose();
    let word = |t: &&str| t.chars().count() > SHORT && known.kind(t).is_some_and(|k| k.word);
    // The longer a word, the less likely it is a known one by chance.
    let words = text.split(|c: char| !(c.is_alphabetic() || c == '’')).filter(word);
    let more: usize = words.map(|t| t.chars().count() - SHORT).sum();
    let all = known.bonus(text, (false, false)) + LONGER * unclear * more as f32;
    // Abbreviations have any letters, so that they are easily one by chance, too.
    if abbreviated && is_abbreviation(text) {
        all.min(Known::PART)
    } else {
        all
    }
}

/// Reads a word again with letters whose size is independent of the others, see [`crate::fitted`]. `abbreviated`: can it be an
/// abbreviation if it has capitals?
fn fit_letters(strip: &Strip, baseline: f32, c: &mut Chunk, typeset: &Typeset, abbreviated: bool) {
    /// Share of the ink that a known word explains if it is certainly right
    const GOOD: f32 = 0.7;
    static WORDS: LazyLock<Lexicon> = LazyLock::new(|| {
        let known = Known::prose();
        let words = known.all.iter().filter(|w| w.1.word && w.0.chars().count() > 1);
        Lexicon::new(words.map(|w| w.0.as_str()))
    });
    let known = Known::prose();
    let x = typeset.print.4;
    let figures = c.text.contains(|c: char| c.is_ascii_digit());
    if c.score > GOOD && !figures && known.contains(&c.text) {
        return;
    }
    let atoms = atoms_of(strip, baseline, c, (x, c.line.width));
    let unclear = (0.75 - c.score).clamp(0.0, 0.25);
    let bonus = |text: &str| bonus_of(text, unclear, abbreviated);
    let own = c.gain + bonus(&c.text);
    let one = |f: Fitted| {
        let (gain, font) = gain_of(&c.line, &f);
        (gain + bonus(&f.text), gain, f.text, f.hits, font)
    };
    let all = read_fitted(&c.line, &atoms, &typeset.printer, &typeset.font, &WORDS);
    let all: Vec<_> = all.into_iter().map(one).collect();
    let best = all.into_iter().max_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((_, gain, text, hits, font)) = best.filter(|b| b.0 > own) {
        // The mark behind it is so small that measuring is better than comparing.
        let end = text.chars().last().filter(|c| ".,;:".contains(*c));
        let word = &hits[..hits.len() - usize::from(end.is_some())];
        let mark = mark_behind(&c.line, &font, word, hits.get(word.len())).flatten();
        c.set(gain, hits, &font);
        c.set_measured(mark);
        c.text = by_shape(&c.line, &font, &c.hits, &c.text);
    } else {
        c.text = by_shape(&c.line, &typeset.font, &c.hits, &c.text);
    }
}

/// The text with a "B" for each capital that looks like one, but has no two bowls in contrast to the ink, and with a "j" for
/// each "i" whose stem goes on below the line. In fonts that are less common, they have other proportions.
fn by_shape(line: &Line, font: &Font, hits: &[Hit], text: &str) -> String {
    const LIKE: &str = "SFRPKß";
    /// White that is closed even by dark ink only
    const DARK: f32 = 0.2;
    let digits = text.chars().filter(char::is_ascii_digit).count();
    let letters = text.contains(char::is_alphabetic);
    let is_b = |c: char, hit: &Hit| {
        let found = || bowls(line, &font.letters[hit.letter], hit.x, DARK);
        (LIKE.contains(c) || c == '8' && digits == 1 && letters) && found().len() == 2
    };
    let mut hits = hits.iter();
    let one = |c: char| match hits.next() {
        Some(h) if is_b(c, h) => 'B',
        Some(h) if c == 'i' && stem_goes_below(line, &font.letters[h.letter], h.x) => 'j',
        _ => c,
    };
    text.chars().map(one).collect()
}

/// Does the stem of a letter go on below the line?
fn stem_goes_below(line: &Line, letter: &Letter, x: usize) -> bool {
    /// Rows of the stem above the line and of the tail below it, in x-heights
    const STEM: Range<f32> = 0.3..0.7;
    const TAIL: Range<f32> = -0.35..-0.1;
    /// Least ink of the tail, compared with that of the stem
    const FILLED: f32 = 0.6;
    let columns = x + HALO..(x + letter.width).saturating_sub(HALO).min(line.width);
    let (stem, tail) = (darkest(line, &columns, &STEM), darkest(line, &columns, &TAIL));
    let least = tail.iter().copied().fold(f32::MAX, f32::min);
    !tail.is_empty() && least * stem.len() as f32 > FILLED * stem.iter().sum::<f32>()
}

/// The darkest pixel of these columns in each row. `part`: heights above the line in x-heights
fn darkest(line: &Line, columns: &Range<usize>, part: &Range<f32>) -> Vec<f32> {
    let base = (line.baseline + line.dy) as f32;
    let (from, to) = (base - part.end * X_HEIGHT, base - part.start * X_HEIGHT);
    let rows = from.max(0.0) as usize..(to.max(0.0) as usize).min(line.height);
    let row = |y: usize| {
        columns
            .clone()
            .map(|x| line.ink[y * line.width + x])
            .fold(0.0, f32::max)
    };
    rows.map(row).collect()
}

/// The lines most of whose words are explained much worse than those of the others
fn lines_apart(rows: &[Row], x: f32) -> Vec<usize> {
    const POOR: f32 = 0.85;
    const MIN_WORDS: usize = 4;
    let typical = typical(rows);
    let apart = |r: &Row| {
        // Short ones are hard to read in any font.
        let words = || r.chunks.iter().filter(|c| c.x1 - c.x0 > 1.2 * x);
        let poor = words().filter(|c| c.score < POOR * typical).count();
        words().count() >= MIN_WORDS && 3 * poor >= 2 * words().count()
    };
    (0..rows.len()).filter(|&i| apart(&rows[i])).collect()
}

/// The upright lines and those in italics if there are clearly several of both. They have to learn their letters for
/// themselves. `print`: how the letters of the page are printed, about. Returned with how much better their own style explains them
/// than the other one.
pub(crate) fn two_styles(
    strips: &[Strip],
    rows: &[Row],
    all: &[Vec<Letter>],
    print: Print,
) -> Option<[(Vec<usize>, f32); 2]> {
    const MIN_LINES: usize = 2;
    const MIN_WORDS: usize = 3;
    /// Words of each line that are compared
    const SAMPLES: usize = 5;
    const WIDTHS: [f32; 3] = [0.76, 0.86, 0.97];
    let (main, _, edge, bold, x) = print;
    if rows.len() < 2 * MIN_LINES {
        return None;
    }
    let sample = |r: &Row| -> Vec<Line> {
        let words: Vec<&Chunk> = r.chunks.iter().filter(|c| c.x1 - c.x0 > 1.2 * x).collect();
        let some = words.iter().step_by(words.len().div_ceil(SAMPLES).max(1));
        some.map(|c| cut(&strips[r.strip], r, c, x)).collect()
    };
    let lines: Vec<Vec<Line>> = rows.iter().map(sample).collect();
    let mut levels: Vec<Vec<Option<i32>>> = lines.iter().map(|l| vec![None; l.len()]).collect();
    // The best share of the ink of each line that upright letters and italics explain
    let mut best = vec![[0.0f32; 2]; rows.len()];
    for f in 0..all.len() {
        for width in WIDTHS {
            let mut letters = printed(&stretched(&all[f], width), edge, bold);
            letters.retain(is_small);
            let font = Font::new(letters);
            for ((own, levels), best) in lines.iter().zip(&mut levels).zip(&mut best) {
                let one = |(line, level): (&Line, &mut Option<i32>)| {
                    let dy = *level.get_or_insert_with(|| read_level(line, &font).1);
                    read(line, &font, &Fits::new(line, &font, dy)).0 / line.energy().max(1.0)
                };
                let sum: f32 = own.iter().zip(levels).map(one).sum();
                let style = &mut best[usize::from(f == ITALIC)];
                *style = style.max(sum / own.len().max(1) as f32);
            }
        }
    }
    let clear = |style: usize| {
        let sure = |i: &usize| lines[*i].len() >= MIN_WORDS && best[*i][style] > CLEAR_SHARE * best[*i][1 - style];
        (0..rows.len()).filter(sure).count() >= MIN_LINES
    };
    if !clear(0) || !clear(1) {
        return None;
    }
    let italic = |i: &usize| match lines[*i].len() {
        0 => main == ITALIC,
        _ => best[*i][1] > best[*i][0],
    };
    let (italic, upright): (Vec<usize>, Vec<usize>) = (0..rows.len()).partition(italic);
    let better = |own: &[usize], style: usize| {
        let sum = |style: usize| own.iter().map(|&i| best[i][style]).sum::<f32>();
        sum(style) / sum(1 - style).max(0.01)
    };
    let all = [better(&upright, 0), better(&italic, 1)];
    Some([(upright, all[0]), (italic, all[1])])
}

/// Should the lines of one of the [`two_styles`] be read with letters of their own? These explain `found` of their ink, and those
/// of the page `before`, which learned to look like them, even if they are others. `better`: see there
pub(crate) fn has_own_style(better: f32, found: f32, before: f32) -> bool {
    /// It is certain without what was learned.
    const CERTAIN: f32 = 1.25;
    found > if better > CERTAIN { before } else { CLEAR * before }
}

/// Does another font explain the page certainly better? Both after its letters were learned: the shares of the ink that is
/// explained and of the letters in known words. The learned letters explain most of the ink in any font, but with a wrong one,
/// fewer words are known.
fn is_better(other: (f32, f32), best: (f32, f32)) -> bool {
    /// Worth of known words compared with that of ink, and the least difference
    const KNOWN: f32 = 0.1;
    const BETTER: f32 = 0.01;
    let value = |(ink, known): (f32, f32)| ink + KNOWN * known;
    other.1 > best.1 && (other.0 > CLEAR_SHARE * best.0 || value(other) > value(best) + BETTER)
}

/// Drops the lines that go only over a part of the width and cannot be read well with the font of the others.
fn drop_noise(strips: &[Strip], rows: &mut Vec<Row>, all: &[Vec<Letter>], (f, width, edge, bold, x): Print) {
    /// Words of the other lines that show how well text is explained
    const SAMPLES: usize = 24;
    /// Compared with them
    const GOOD: f32 = 0.75;
    /// So many letters are certainly text if all of them are good.
    const MIN_LETTERS: usize = 8;
    if rows.iter().all(|r| r.own.is_none()) {
        return;
    }
    let font = Font::new(printed(&stretched(&all[f], width), edge, bold));
    let known = Known::new();
    // How well a chunk is explained, whether it is a known word of several letters, and their number
    let one = |r: &Row, c: &Chunk| {
        let line = cut(&strips[r.strip], r, c, x);
        let dy = read_level(&line, &font).1;
        let (gain, hits) = read(&line, &font, &Fits::new(&line, &font, dy));
        let text: String = hits.iter().map(|h| font.letters[h.letter].char).collect();
        let word = text.trim_end_matches(|c| MARKS.contains(c));
        let letters = word.chars().count();
        (
            gain / line.energy().max(1.0),
            letters > 1 && known.contains(word),
            letters,
        )
    };
    let whole: Vec<(&Row, &Chunk)> = rows
        .iter()
        .filter(|r| r.own.is_none())
        .flat_map(|r| r.chunks.iter().map(move |c| (r, c)))
        .collect();
    let some = whole.iter().step_by(whole.len().div_ceil(SAMPLES).max(1));
    let mut scores: Vec<f32> = some.map(|(r, c)| one(r, c).0).collect();
    scores.sort_by(f32::total_cmp);
    let typical = scores.get(scores.len() / 2).copied().unwrap_or(0.0);
    rows.retain(|r| {
        let all: Vec<(f32, bool, usize)> = r.chunks.iter().map(|c| one(r, c)).collect();
        let good = all.iter().filter(|c| c.0 > GOOD * typical).count();
        // Words that run together are not known.
        let letters: usize = all.iter().map(|c| c.2).sum();
        let certain = all.iter().any(|c| c.1) || good == all.len() && letters >= MIN_LETTERS;
        r.own.is_none() || all.len() > 1 && 3 * good >= 2 * all.len() && certain
    });
}

/// Finds out how the letters are printed, with another possibility if it is not certain. `partial`: also with the lines
/// that go only over a part of the width. `sharp`: looks for a blurred print instead, and returns
/// this one if it is not clearly worse.
fn find_print(
    strips: &[Strip],
    rows: &[Row],
    x: f32,
    all: &[Vec<Letter>],
    how: (bool, Option<Print>),
) -> (Print, Option<Print>) {
    let (print, other, share) = find_print_of(strips, rows, x, all, how, is_small);
    if !is_prose(&all[0]) || how.1.is_some() {
        return (print, other);
    }
    // The strokes of capitals look like small letters, too, but the right capitals explain more of them.
    let (capitals, _, more) = find_print_of(strips, rows, x, all, how, is_capital);
    if more > share {
        (capitals, Some(print))
    } else {
        (print, other)
    }
}

/// The share of the ink of some words that the letters of any font explain if they have this size
pub(crate) fn size_fits(strips: &[Strip], rows: &[Row], x: f32) -> f32 {
    const SAMPLES: usize = 16;
    /// Widths of the words, in x-heights
    const WORD: Range<f32> = 1.5..9.0;
    const WIDTHS: [f32; 3] = [0.78, 0.9, 1.03];
    const SIZES_NEAR: [f32; 5] = [0.82, 0.88, 0.95, 1.03, 1.11];
    let words = rows.iter().flat_map(|r| r.chunks.iter().map(move |c| (r, c)));
    let some: Vec<_> = words.filter(|(_, c)| WORD.contains(&((c.x1 - c.x0) / x))).collect();
    let some: Vec<_> = some.iter().step_by(some.len().div_ceil(SAMPLES).max(1)).collect();
    let all = fonts();
    let small = all
        .iter()
        .map(|all| all.iter().filter(|l| is_small(l)).cloned().collect());
    let small: Vec<Vec<Letter>> = small.collect();
    let share = |lines: &[Line], levels: &mut [Option<i32>], letters: &[Letter], width: f32| {
        let font = Font::new(printed(&stretched(letters, width), 0.4, 1.25));
        let one = |(line, level): (&Line, &mut Option<i32>)| {
            let dy = *level.get_or_insert_with(|| read_level(line, &font).1);
            read(line, &font, &Fits::new(line, &font, dy)).0 / line.energy().max(1.0)
        };
        let mut all: Vec<f32> = lines.iter().zip(levels).map(one).collect();
        // Scraps of the music fit no size.
        all.sort_by(|a, b| b.total_cmp(a));
        all.truncate(all.len().div_ceil(2));
        all.iter().sum::<f32>() / all.len().max(1) as f32
    };
    // The height of the pieces is not exactly that of the letters.
    let cut_all = |k: f32| -> Vec<Line> { some.iter().map(|(r, c)| cut(&strips[r.strip], r, c, k * x)).collect() };
    let lines = cut_all(0.95);
    let mut levels = vec![None; lines.len()];
    let prints = (0..all.len()).flat_map(|f| WIDTHS.map(|width| (f, width)));
    let prints = prints.map(|(f, width)| (share(&lines, &mut levels, &small[f], width), f, width));
    let Some((_, f, width)) = prints.max_by(|a, b| a.0.total_cmp(&b.0)) else {
        return 0.0;
    };
    // At the right size, the tall letters fit as well.
    let near = SIZES_NEAR.map(|k| share(&cut_all(k), &mut vec![None; some.len()], &all[f], width));
    near.into_iter().fold(0.0, f32::max)
}

/// See [`find_print`]. `kind`: the letters that decide. Also the share of the ink of the samples that they explain
fn find_print_of(
    strips: &[Strip],
    rows: &[Row],
    x: f32,
    all: &[Vec<Letter>],
    (partial, sharp): (bool, Option<Print>),
    kind: impl Fn(&Letter) -> bool,
) -> (Print, Option<Print>, f32) {
    /// Chunks that decide on the font.
    const SAMPLES: usize = 14;
    /// Edge and widths of the letters that are tried first, see [`Print`]
    const FIRST_EDGE: f32 = 0.4;
    /// The same for small letters of a coarse image, with the thickness
    const SOFT: (f32, f32) = (1.4, 1.6);
    /// The blur also hides the edges of letters in a wrong font, so that it has to explain more, and enough of the ink.
    const SOFTER: f32 = 1.1;
    const ENOUGH: f32 = 0.4;
    /// So few words fit by chance.
    const MIN_WORDS: usize = 3;
    /// Width of a word that is quickly compared, in x-heights
    const WIDEST: f32 = 9.0;
    /// Less text does not show the font, in x-heights.
    const LEAST: f32 = 4.5;
    const WIDTHS: [f32; 4] = [0.72, 0.82, 0.92, 1.03];
    /// Chunks that decide between fonts that are about equally good, and the worth of known words compared with that of ink
    const WORDS: usize = 48;
    const KNOWN: f32 = 0.1;
    /// So much more have other fonts to be worth, because the shapes of most letters are learned from the page anyway.
    const BETTER: f32 = 0.012;
    let cut = |r: &Row, c: &Chunk, x: f32| cut(&strips[r.strip], r, c, x);
    // With a hyphen that touches the last letter
    let width = |(r, c): &(&Row, &Chunk)| {
        let ends = c.pieces.iter().map(|&i| strips[r.strip].pieces[i as usize - 1].x1);
        ends.max().map_or(c.x1, |end| c.x1.max(end as f32)) - c.x0
    };
    let words = |widest: f32| -> Vec<(&Row, &Chunk)> {
        rows.iter()
            .filter(|r| partial || r.own.is_none())
            .flat_map(|r| r.chunks.iter().map(move |c| (r, c)))
            .filter(|c| (2.0 * x..widest * x).contains(&width(c)))
            // Letters that were cut off a line are not quite whole.
            .filter(|(r, c)| !c.pieces.iter().any(|i| strips[r.strip].cut.contains(i)))
            .collect()
    };
    let mut long = words(WIDEST);
    if long.iter().map(width).sum::<f32>() < LEAST * x {
        // A title can be a single long word, and its number does not show the font.
        long = words(3.0 * WIDEST);
    }
    let sample: Vec<(&Row, &Chunk)> = long
        .iter()
        .step_by(long.len().div_ceil(SAMPLES).max(1))
        .copied()
        .collect();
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
    // Small letters decide, which saves time.
    let small = |letters: &Vec<Letter>| letters.iter().filter(|l| kind(l)).cloned().collect();
    let all: Vec<Vec<Letter>> = all.iter().map(small).collect();
    // The width matters more than the font.
    let make = |f: usize, width: f32, edge: f32, bold: f32| Font::new(printed(&stretched(&all[f], width), edge, bold));
    // The edges are soft, so that pieces are a bit higher than the letters.
    let x = 0.95 * x;
    // Every second sample is enough for a first choice.
    let mut better = |a: (f32, Print), p: Print| {
        let score = explained(&make(p.0, p.1, p.2, p.3), x, 2);
        if score > a.0 { (score, p) } else { a }
    };
    let none = (f32::MIN, (0, 1.0, FIRST_EDGE, 1.25, x));
    let mut best: (f32, Print) = if let Some(sharp) = sharp {
        let sharp = (sharp.0 % all.len(), sharp.1, sharp.2, sharp.3, x);
        let own = better(none, sharp);
        let (edge, bold) = SOFT;
        let widths = WIDTHS.map(|width| (sharp.0, width, edge, bold, x));
        let blurred = widths.into_iter().fold(none, &mut better);
        let fonts = (0..all.len()).filter(|&f| f != sharp.0);
        let blurred = fonts
            .map(|f| (f, blurred.1.1, edge, bold, x))
            .fold(blurred, &mut better);
        let enough = ENOUGH * sample.len().div_ceil(2) as f32;
        if sample.len() < MIN_WORDS || blurred.0 <= enough.max(SOFTER * own.0) {
            return (sharp, None, 1.0);
        }
        blurred
    } else {
        let prints = (0..all.len()).flat_map(|f| WIDTHS.map(|width| (f, width, FIRST_EDGE, 1.25, x)));
        prints.fold(none, &mut better)
    };
    let sharp_print = sharp.is_none();
    let mut now = best.1;
    best.0 = explained(&make(now.0, now.1, now.2, now.3), x, 1);
    let mut attempt = |best: &mut (f32, Print), new: Print| {
        let (f, width, edge, bold, x) = new;
        let score = explained(&make(f, width, edge, bold), x, 1);
        if score > best.0 {
            *best = (score, new);
        }
        best.1
    };
    // Letters that touch each other can be taken for higher ones.
    for height in [0.74, 0.83, 0.93, 1.07, 1.16] {
        now = attempt(&mut best, (now.0, now.1, now.2, now.3, height * x));
    }
    for f in 0..all.len() {
        now = attempt(&mut best, (f, now.1, now.2, now.3, now.4));
    }
    let sharp_ones = [(0.2, 1.0), (0.2, 1.3), (0.4, 1.0), (0.4, 1.6), (0.7, 1.3), (0.7, 1.7)];
    let soft_ones = [(1.1, 1.2), (1.1, 1.5), (1.4, 1.3), (1.4, 1.9), (1.8, 1.9)];
    let others: &[(f32, f32)] = if now.2 < BLURRED { &sharp_ones } else { &soft_ones };
    for &(edge, bold) in others {
        now = attempt(&mut best, (now.0, now.1, edge, bold, now.4));
    }
    // In blurred print, several fonts fit about equally well, with widths of their own. The samples are too few to decide.
    let mut close = vec![best];
    let mut sharp: Vec<(f32, Print)> = Vec::new();
    if now.2 > FIRST_EDGE {
        for f in 0..all.len() {
            let mut one = (0.0, now);
            for width in WIDTHS {
                attempt(&mut one, (f, width, now.2, now.3, now.4));
            }
            close.push(one);
        }
        close = close_ones(close);
        // The edge that fits one font best can be too soft for another one, which may then explain clearly more.
        for f in (0..all.len()).filter(|_| sharp_print) {
            let mut one = (0.0, now);
            for width in WIDTHS.into_iter().chain([1.1]) {
                attempt(&mut one, (f, width, FIRST_EDGE, 1.0, now.4));
            }
            sharp.push(one);
        }
        // One of them can be the first choice as well.
        sharp.sort_by(|a, b| b.0.total_cmp(&a.0));
        sharp.truncate(2);
    }
    for one in close.iter_mut().chain(&mut sharp) {
        for step in [0.08, 0.04] {
            for (dw, dx) in [(step, 0.0), (-step, 0.0), (0.0, step), (0.0, -step)] {
                let p = one.1;
                attempt(one, (p.0, p.1 * (1.0 + dw), p.2, p.3, p.4 * (1.0 + dx)));
            }
        }
    }
    sharp.retain(|s| close.iter().all(|c| CLEAR * s.0 > c.0));
    let known = Known::new();
    now = close[0].1;
    if close.len() > 1 {
        let some: Vec<&(&Row, &Chunk)> = long.iter().step_by(long.len().div_ceil(WORDS).max(1)).collect();
        let mut levels: Vec<Option<i32>> = vec![None; some.len()];
        let mut value = |(f, width, edge, bold, x): Print| {
            let font = make(f, width, edge, bold);
            let (mut gain, mut letters, mut sure) = (0.0, 0, 0);
            for ((r, c), level) in some.iter().zip(&mut levels) {
                let line = cut(r, c, x);
                let dy = *level.get_or_insert_with(|| read_level(&line, &font).1);
                let (own, hits) = read(&line, &font, &Fits::new(&line, &font, dy));
                gain += own / line.energy().max(1.0);
                letters += hits.len();
                let text: String = hits.iter().map(|h| font.letters[h.letter].char).collect();
                sure += if known.contains(&text) { hits.len() } else { 0 };
            }
            gain / some.len() as f32 + KNOWN * sure as f32 / letters.max(1) as f32
        };
        let usual = value(now) + BETTER;
        let others = close[1..].iter().map(|c| (value(c.1), c.1));
        let better = others.filter(|o| o.0 > usual).max_by(|a, b| a.0.total_cmp(&b.0));
        now = better.map_or(now, |o| o.1);
    }
    let others = sharp.into_iter().filter(|s| s.1.0 != now.0);
    let other = others.max_by(|a, b| a.0.total_cmp(&b.0)).map(|s| s.1);
    let share = explained(&make(now.0, now.1, now.2, now.3), now.4, 1) / sample.len().max(1) as f32;
    (now, other, share)
}

/// The same for lines of capitals
fn is_capital(l: &Letter) -> bool {
    l.char.is_ascii_uppercase() || ".,!".contains(l.char)
}

/// Small letters and marks, which decide on the font
fn is_small(l: &Letter) -> bool {
    l.char.is_ascii_lowercase() || ".,!".contains(l.char)
}

/// The first one, or another one that is clearly better, and then all others that explain nearly as much of the samples as
/// the best one, each font once. The samples are few, so that chance decides between them.
fn close_ones(mut all: Vec<(f32, Print)>) -> Vec<(f32, Print)> {
    const CLOSE: f32 = 0.94;
    const MOST: usize = 4;
    let mut first = all[0];
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    let best = all[0];
    if best.0 > CLEAR * first.0 {
        first = best;
    }
    all.retain(|a| a.0 >= CLOSE * best.0 && a.1.0 != first.1.0);
    all.insert(0, first);
    all.truncate(MOST);
    all
}

/// Reads the words again that the font of the page hardly explains if they are printed in italics, like many refrains.
/// `main`: the font of the page and its width.
fn read_italics(
    strips: &[Strip],
    rows: &mut [Row],
    x: f32,
    system: &[usize],
    all: &[Vec<Letter>],
    main: (usize, f32),
    known: &Known,
) {
    const MIN_WORDS: usize = 6;
    /// Widths that are tried for a single line, compared with the first guess
    const WIDTHS: [f32; 3] = [1.0, 0.9, 1.1];
    /// So many words show that a single line is printed in italics.
    const MIN_LINE: usize = 4;
    const SURE: f32 = 0.6;
    if main.0 == ITALIC {
        return;
    }
    let typical = typical(rows);
    let poor = |c: &Chunk| c.score < 0.85 * typical && c.x1 - c.x0 > 1.2 * x;
    let again = |r: &Row| -> Row {
        let with_text_before = |(i, c): (usize, &Chunk)| {
            let before = i.checked_sub(1).map(|k| &r.chunks[k]).filter(|b| !poor(b));
            let text = |b: &Chunk| if b.hyphen { b.text.clone() } else { String::new() };
            poor(c).then(|| Chunk {
                follows: before.map(text),
                ..c.clone()
            })
        };
        Row {
            strip: r.strip,
            baseline: r.baseline,
            own: r.own,
            chunks: r.chunks.iter().enumerate().filter_map(with_text_before).collect(),
        }
    };
    let mut words: Vec<Row> = rows.iter().map(again).collect();
    let lines: Vec<&Line> = words.iter().flat_map(|r| &r.chunks).map(|c| &c.line).collect();
    if lines.len() >= MIN_WORDS
        && let Some((width, edge, bold)) = italics(lines, all, main, &[1.3])
    {
        let shapes = Shapes::new(all, ITALIC, |l| printed(&stretched(l, width), edge, bold));
        let level = Font::new(printed(&stretched(&all[ITALIC], width), edge, bold));
        learn(strips, &mut words, x, system, (shapes, &level, None), known, None);
        for (r, words) in rows.iter_mut().zip(words) {
            for (c, new) in r.chunks.iter_mut().filter(|c| poor(c)).zip(words.chunks) {
                if new.score > c.score {
                    *c = new;
                }
            }
        }
    }
    // A single line in italics is mostly an instruction, like "2nd time: cut", and hard to read. It is no lyrics then.
    let sure = rows.iter().flat_map(|r| &r.chunks).filter(|c| c.sure > SURE);
    let echo: HashSet<String> = sure.map(Chunk::with_mark).collect();
    let texts = |r: &Row| r.chunks.iter().map(Chunk::with_mark).collect();
    let lines_before: Vec<Vec<String>> = rows.iter().map(texts).collect();
    for r in rows.iter_mut() {
        // Letters of the lines above and below it do not stand on its baseline.
        let strip = &strips[r.strip];
        let stands = |c: &&Chunk| {
            let mut own = c.pieces.iter().map(|&i| &strip.pieces[i as usize - 1]);
            own.any(|p| (p.y1 as f32 - r.baseline).abs() < 0.15 * x && p.height() > 0.8 * x)
        };
        let words: Vec<&Chunk> = r.chunks.iter().filter(stands).collect();
        let count = words.iter().filter(|c| c.score < 0.85 * typical).count();
        if words.len() < MIN_LINE || 3 * count < 2 * words.len() {
            continue;
        }
        let print = |words: &[&Chunk]| italics(words.iter().map(|c| &c.line).collect(), all, main, &[1.3, 1.7]);
        if print(&words).is_none() {
            continue;
        }
        let mut own = [Row {
            strip: r.strip,
            baseline: r.baseline,
            own: r.own,
            chunks: words.into_iter().cloned().collect(),
        }];
        r.chunks.clear();
        // What only some of the voices sing stands in brackets, and its syllables have hyphens.
        if own[0].chunks.iter().any(|c| c.hyphen)
            && let Some((width, edge, bold)) = print_in_brackets(strip, &mut own[0], x, print)
        {
            // They often repeat words of the others.
            let mut known = known.clone();
            known.echo.clone_from(&echo);
            // A few words hardly show how wide their letters are. This is clear when these were learned, and if the
            // words are those of another line.
            let read = WIDTHS.map(|k| {
                let print = |letters: &[Letter]| printed(&stretched(letters, k * width), edge, bold);
                let (mut own, level) = (own.clone(), Font::new(print(&all[ITALIC])));
                let shapes = Shapes::new(all, ITALIC, print);
                learn(strips, &mut own, x, system, (shapes, &level, None), &known, None);
                let [mut own] = own;
                confirm(&mut own, &lines_before);
                (own.chunks.iter().map(|c| c.score).sum::<f32>(), own)
            });
            let best = read.into_iter().max_by(|a, b| a.0.total_cmp(&b.0));
            let (_, own) = best.expect("some widths");
            // If most words stay uncertain, they are better left out.
            if 2 * own.chunks.iter().filter(|c| c.sure >= SURE).count() > own.chunks.len() {
                r.chunks = own.chunks;
            }
        }
    }
}

/// Takes the brackets around a line, and finds out how it is printed: they are no letters, so that the words show it better without
/// them. `print`: how these words are printed
pub(crate) fn print_in_brackets<T>(
    strip: &Strip,
    r: &mut Row,
    x: f32,
    print: impl Fn(&[&Chunk]) -> Option<T>,
) -> Option<T> {
    let with_brackets = print(&r.chunks.iter().collect::<Vec<_>>());
    if !take_brackets(strip, r, x) {
        return None;
    }
    let lines: Vec<Line> = r.chunks.iter().map(|c| cut(strip, r, c, x)).collect();
    r.chunks.iter_mut().zip(lines).for_each(|(c, line)| c.line = line);
    print(&r.chunks.iter().collect::<Vec<_>>()).or(with_brackets)
}

/// Words of a line are certain if another line has the same ones in the same order.
pub(crate) fn confirm(line: &mut Row, others: &[Vec<String>]) {
    /// So many words in a row are no chance.
    const MIN_WORDS: usize = 4;
    const SURE: f32 = 0.6;
    // No matter how well its letters explain the ink
    let certain = |c: &mut Chunk| (c.sure, c.score) = (c.sure.max(SURE), c.score.max(SURE));
    let texts: Vec<String> = line.chunks.iter().map(Chunk::with_mark).collect();
    for i in 0..(texts.len() + 1).saturating_sub(MIN_WORDS) {
        let some = &texts[i..i + MIN_WORDS];
        if others.iter().any(|o| o.windows(MIN_WORDS).any(|w| w == some)) {
            line.chunks[i..i + MIN_WORDS].iter_mut().for_each(certain);
        }
    }
    // If the whole line is repeated, a word that lost some of its letters is the same one, too.
    let bare = |t: &String| t.trim_matches(|c: char| !c.is_alphabetic()).to_string();
    let own: Vec<String> = texts.iter().map(bare).collect();
    // Two verses can differ in "my" and "myth".
    let clear = |i: usize| {
        let (c, text) = (&line.chunks[i], own[i].to_lowercase());
        c.sure >= SURE && (is_word(&text) || c.part && is_known(&text))
    };
    let torn = |i: usize, word: &str| !clear(i) && !own[i].is_empty() && word.contains(&own[i]);
    let same = others.iter().flat_map(|o| o.windows(own.len().max(1))).find_map(|w| {
        let words: Vec<String> = w.iter().map(bare).collect();
        let mut other = (0..own.len()).filter(|&i| own[i] != words[i]);
        let i = other.next()?;
        (own.len() > MIN_WORDS && other.next().is_none() && torn(i, &words[i])).then(|| (i, words[i].clone()))
    });
    if let Some((i, word)) = same {
        line.chunks[i].text = word;
        line.chunks.iter_mut().for_each(certain);
    }
}

/// A font is certainly better than others if it explains so much more.
const CLEAR: f32 = 1.035;
/// The same after the letters of the page were learned.
const CLEAR_SHARE: f32 = 1.06;

/// Place of the italic letters in the list of fonts.
const ITALIC: usize = 3;

/// Width, edge and thickness of the italic letters if they explain these words much better than the font of the page,
/// `main`, does. `bold`: how thick they may be.
fn italics(sample: Vec<&Line>, all: &[Vec<Letter>], main: (usize, f32), bold: &[f32]) -> Option<(f32, f32, f32)> {
    const SAMPLES: usize = 12;
    /// So much better than the words of the page do others have to be explained by the other font.
    const BETTER: f32 = 1.25;
    let sample: Vec<&Line> = sample.iter().step_by(sample.len().div_ceil(SAMPLES)).copied().collect();
    let make = |f: usize, width: f32, edge: f32, bold: f32| printed(&stretched(&all[f], width), edge, bold);
    let fit = |f: usize, width: f32, edge: f32, bold: f32| {
        let font = Font::new(make(f, width, edge, bold));
        let one = |l: &&Line| read(l, &font, &Fits::new(l, &font, l.dy)).0 / l.energy().max(1.0);
        sample.iter().map(one).sum::<f32>()
    };
    let best = |f: usize, widths: &[f32]| {
        let prints = widths.iter().flat_map(|&w| {
            [0.2, 0.7]
                .into_iter()
                .flat_map(move |edge| bold.iter().map(move |&b| (w, edge, b)))
        });
        let all = prints.map(|(w, edge, b)| (fit(f, w, edge, b), w, edge, b));
        all.max_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or_default()
    };
    let own = best(main.0, &[main.1]);
    let (gain, width, edge, bold) = best(ITALIC, &[0.72, 0.8, 0.88, 0.96, 1.04]);
    (gain >= BETTER * own.0.max(0.0) && gain >= 0.1 * sample.len() as f32).then_some((width, edge, bold))
}

/// Reads all chunks several times and learns the shapes of the letters from the page in between. `level`: letters that
/// find the baseline; `capitals`: others for words that consist of them. `sung` splits words that run together.
fn learn(
    strips: &[Strip],
    rows: &mut [Row],
    x: f32,
    system: &[usize],
    (mut shapes, level, capitals): (Shapes, &Font, Option<&Font>),
    known: &Known,
    sung: Option<(&[Vec<Sung>], f32)>,
) -> Font {
    // Words of other texts are read again by `fit_letters`.
    let rounds = if known.is_prose() { 2 } else { 3 };
    /// Small letters explain less of the ink of a word in capitals.
    const HARDLY: f32 = 0.4;
    /// Share of the ink that a word at a wrong height explains at most
    const POOR: f32 = 0.2;
    const POOR_LATER: f32 = 0.3;
    let mut known = known.clone();
    let mut font = Font::new(shapes.letters.clone());
    let mut equal = None;
    for round in 0..rounds {
        // Words that run together are read again, each for itself.
        // At first only if all of them are known, because the letters of the page are not learned yet.
        let again = if round == 1 { Again::Known } else { Again::All };
        if round > 0 && sung.is_some_and(|sung| split_words(strips, rows, sung, again)) {
            for r in rows.iter_mut() {
                for i in 0..r.chunks.len() {
                    if r.chunks[i].hits.is_empty() {
                        let mut line = cut(&strips[r.strip], r, &r.chunks[i], x);
                        line.dy = read_level(&line, level).1;
                        r.chunks[i].line = line;
                    }
                }
            }
            equal = None;
        }
        for r in rows.iter_mut() {
            let mut before = false;
            for c in &mut r.chunks {
                c.part = before || c.hyphen;
                before = c.hyphen;
            }
        }
        let mut fits: Vec<Fits> = Vec::new();
        for c in rows.iter_mut().flat_map(|r| &mut r.chunks) {
            if round == 0 {
                let (gain, dy, _) = read_level(&c.line, level);
                c.line.dy = dy;
                if let Some(capitals) = capitals.filter(|_| gain < HARDLY * c.line.energy()) {
                    let (other, dy, _) = read_level(&c.line, capitals);
                    if other > gain {
                        c.line.dy = dy;
                    }
                }
            }
            let mut own = Fits::new(&c.line, &font, c.line.dy);
            let (mut gain, mut hits) = read(&c.line, &font, &own);
            // With the letters of the page, more words fit that well at the right height.
            let poor = if round == 0 { POOR } else { POOR_LATER };
            if gain < poor * c.line.energy()
                && let Some(far) = read_far(&c.line, &font)
            {
                (gain, c.line.dy, hits) = far;
                own = Fits::new(&c.line, &font, c.line.dy);
                // Its print is compared at the new height.
                equal = None;
            }
            c.set(gain, hits, &font);
            fits.push(own);
        }
        // Later the shapes of the page are known.
        if round == 0 {
            choose_capitals(&mut fits, &font.letters);
        }
        let typical = typical(rows);
        let equal = equal.get_or_insert_with(|| equal_prints(strips, rows, system, x));
        decide(rows, &font, &fits, &known, equal, round + 1 == rounds);
        let words = rows
            .iter()
            .flat_map(|r| &r.chunks)
            .filter(|c| !c.part && c.score > 0.75 * typical);
        known.find_languages(words.map(|c| c.text.as_str()));
        if round + 1 < rounds {
            let good = rows.iter().flat_map(|r| &r.chunks).filter(|c| c.score > 0.75 * typical);
            // Letters of known words were hardly misread.
            let (sure, others): (Vec<&Chunk>, Vec<&Chunk>) = good.partition(|c| known.contains(&c.text));
            let count = sure.len();
            let good = sure.into_iter().chain(others);
            let good: Vec<(&Line, &[Hit])> = good.map(|c| (&c.line, c.hits.as_slice())).collect();
            let mut letters = font.adapted(&mut shapes.letters, &shapes.others, &good, count);
            let hits: Vec<&[Hit]> = good.iter().map(|g| g.1).collect();
            shapes.choose(&mut letters, &hits, round > 0);
            font = Font::new(letters);
            if round + 2 == rounds {
                font = narrow_capitals(rows, &font, 0.75 * typical).unwrap_or(font);
            }
        }
    }
    font
}

/// The paper of a chunk with the size of the letters.
fn cut(strip: &Strip, r: &Row, c: &Chunk, x: f32) -> Line {
    let mut line = strip.line(&c.pieces, c.x0 - MARGIN * x, c.x1 + MARGIN * x, r.baseline, x);
    // Of a piece that belongs to two words, only the own part
    let pieces = || c.pieces.iter().map(|&i| strip.pieces[i as usize - 1]);
    let column = |px: f32| ((px - c.x0) / x + MARGIN) * X_HEIGHT;
    if pieces().any(|p| (p.x0 as f32) < c.x0 - 1.0) {
        line.clear(0..column(c.x0) as usize);
    }
    if pieces().any(|p| p.x1 as f32 > c.x1 + 1.0) {
        line.clear(column(c.x1).ceil() as usize..line.width);
    }
    line.sharpen();
    line
}

/// The median of the scores.
pub(crate) fn typical(rows: &[Row]) -> f32 {
    let mut scores: Vec<f32> = rows.iter().flat_map(|r| &r.chunks).map(|c| c.score).collect();
    scores.sort_by(f32::total_cmp);
    scores.get(scores.len() / 2).copied().unwrap_or(0.0)
}

/// Is it a word or a syllable, in small letters?
pub(crate) fn is_known(text: &str) -> bool {
    known_syllables().any(|s| s.text == text)
}

/// Is it a whole word?
pub(crate) fn is_word(text: &str) -> bool {
    known_syllables().any(|s| s.word && s.text == text)
}

/// Pairs of syllables that follow one another in a known word, and the beginning and the rest of each word, in small letters
pub(crate) fn known_pairs() -> &'static HashSet<(String, String)> {
    static PAIRS: LazyLock<HashSet<(String, String)>> = LazyLock::new(|| {
        let mut pairs = HashSet::new();
        // The parts of the word so far
        let mut parts: Vec<String> = Vec::new();
        for s in known_syllables() {
            parts.push(s.text.to_lowercase());
            if let Some(next) = s.next {
                pairs.insert((s.text.to_lowercase(), next.to_lowercase()));
                continue;
            }
            let parts = std::mem::take(&mut parts);
            pairs.extend((1..parts.len()).map(|k| (parts[..k].concat(), parts[k..].concat())));
        }
        pairs
    });
    &PAIRS
}

/// Syllables that occur in many songs are more likely than others.
#[derive(Clone)]
struct Known {
    all: Arc<BTreeMap<String, Kind>>,
    /// Which syllables follow one another within a word, in small letters
    pairs: Arc<HashSet<(String, String)>>,
    /// Words of the page that are likely to come again, see [`read_italics`]
    echo: HashSet<String>,
    /// The languages of the page, see [`LANGUAGES`]; 0 if not known yet
    page: u8,
}

#[derive(Clone, Copy, Default)]
struct Kind {
    common: bool,
    word: bool,
    last: bool,
    /// Longer words end with it.
    ends: bool,
    /// Part of a longer word
    part: bool,
    languages: u8,
    /// Words begin with it, and not only nouns that lack their capital.
    usual: bool,
}

/// Longer than its parts, it is rarely read by mistake.
const COMPOUND: Kind = Kind {
    common: false,
    word: true,
    last: true,
    ends: false,
    part: false,
    languages: 1,
    usual: true,
};

const MARKS: &str = ",.!;:?";
/// An apostrophe can stand for them.
const VOWELS: [char; 5] = ['a', 'e', 'i', 'o', 'u'];

impl Known {
    /// Common ones may explain so much less ink.
    const BONUS: f32 = 2.5;
    /// The same for beginnings and endings of words where no hyphen can be seen
    const BEGINNING: f32 = 1.6;
    const ENDING: f32 = 2.35;
    /// The same for less common words and their syllables, so that they only decide between letters that look nearly alike.
    const VOCABULARY: f32 = 0.85;
    const PART: f32 = 0.3;
    /// The same for common syllables that are only known from another language than that of the page
    const FOREIGN: f32 = 1.5;
    /// Periods and commas have hardly more ink than any letter has to explain.
    const MARK: f32 = 0.3;
    /// The same for known words with an "I" at the beginning, which has a high price because it looks like an "l".
    const CAPITAL: f32 = 1.8;
    /// Price of r and n in a syllable that is not known
    const RN: f32 = 0.9;
    /// Price of a capital at the last syllable of a word
    const INSIDE: f32 = 1.5;
    /// Price of a syllable that no word has.
    const IMPOSSIBLE: f32 = 3.0;
    /// The price of a letter behind a figure, which is no surprise in "2nd"
    const BEHIND_FIGURE: f32 = 5.0;
    /// Price of each mark behind another one: the line that shows how long a syllable is held looks like several periods.
    const MARKS: f32 = 0.8;

    fn new() -> Known {
        static KNOWN: LazyLock<Known> = LazyLock::new(Known::of_syllables);
        KNOWN.clone()
    }

    fn of_syllables() -> Known {
        let mut all: BTreeMap<String, Kind> = BTreeMap::new();
        for s in known_syllables() {
            let t = s.text.replace('\'', "’");
            let mut chars = t.chars();
            let Some(first) = chars.next() else { continue };
            let small: String = first.to_lowercase().chain(chars.clone()).collect();
            let capital: String = first.to_uppercase().chain(chars).collect();
            for (t, usual) in [(small, s.first && !s.noun), (capital, true)] {
                let kind = all.entry(t).or_default();
                kind.languages |= s.languages;
                kind.usual |= usual;
                kind.common |= s.common;
                kind.word |= s.word;
                kind.last |= s.last;
                kind.ends |= s.last && !s.word;
                kind.part |= !s.word;
            }
        }
        let small = |t: &str| t.replace('\'', "’").to_lowercase();
        let mut pairs: HashSet<(String, String)> = known_syllables()
            .filter_map(|s| Some((small(s.text), small(s.next?))))
            .collect();
        // As in "ev-’ry"
        let short: Vec<(String, String)> = pairs
            .iter()
            .filter_map(|(first, second)| Some((first.clone(), format!("’{}", second.strip_prefix(VOWELS)?))))
            .collect();
        pairs.extend(short.into_iter().filter(|p| p.1.chars().count() > 2));
        Known {
            all: Arc::new(all),
            pairs: Arc::new(pairs),
            echo: HashSet::new(),
            page: 0,
        }
    }

    /// Whole words and the numbers of verses
    fn prose() -> Known {
        static KNOWN: LazyLock<Known> = LazyLock::new(Known::of_words);
        KNOWN.clone()
    }

    fn of_words() -> Known {
        let mut all: BTreeMap<String, Kind> = BTreeMap::new();
        let mut add = |text: String, common: bool, languages: u8, usual: bool| {
            let kind = all.entry(text).or_default();
            kind.languages |= languages;
            kind.usual |= usual;
            kind.common |= common;
            (kind.word, kind.last) = (true, true);
        };
        let terms = crate::directions::terms().map(|t| (t.to_string(), false, 0));
        for (word, common, languages) in known_words().chain(terms) {
            let word = word.replace('\'', "’");
            let mut chars = word.chars();
            let first = chars.next().filter(|c| c.is_lowercase());
            let capital = first.map(|c| c.to_uppercase().chain(chars).collect());
            add(word, common, languages, true);
            capital.into_iter().for_each(|w| add(w, common, languages, true));
        }
        for number in 1..=30 {
            add(number.to_string(), true, u8::MAX, true);
        }
        Known {
            all: Arc::new(all),
            pairs: Arc::default(),
            echo: HashSet::new(),
            page: 0,
        }
    }

    /// Finds the languages of the page from the words that were read well.
    fn find_languages<'a>(&mut self, words: impl Iterator<Item = &'a str>) {
        /// So many words are enough, and so large is the share of each language.
        const MIN_WORDS: usize = 8;
        const MIN_SHARE: f32 = 0.2;
        // Short words occur in several languages, and that by mistake.
        const MIN_LETTERS: usize = 3;
        let mut counts = [0; LANGUAGES.len()];
        for word in words {
            let word = word.trim_end_matches(|c| MARKS.contains(c));
            let kind = self.all.get(word).filter(|k| k.word && k.languages.count_ones() == 1);
            if let Some(kind) = kind.filter(|_| word.chars().count() >= MIN_LETTERS) {
                counts[kind.languages.trailing_zeros() as usize] += 1;
            }
        }
        let sum: usize = counts.iter().sum();
        let has = |i: &usize| sum >= MIN_WORDS && counts[*i] as f32 >= MIN_SHARE * sum as f32;
        self.page = (0..counts.len()).filter(has).map(|i| 1 << i).sum();
    }

    /// What is known about a word. Titles and names can be printed in capitals.
    fn kind(&self, word: &str) -> Option<&Kind> {
        const LETTERS: usize = 3;
        let capitals = || word.chars().count() >= LETTERS && word.chars().all(|c| c.is_uppercase() || c == '’');
        let known = self.all.get(word);
        let other = || self.all.get(&word.to_lowercase());
        // Less common ones look like abbreviations.
        known.or_else(|| {
            let kind = (self.is_prose() && capitals()).then(other)?;
            kind.filter(|k| k.common || word.chars().count() > LETTERS)
        })
    }

    /// Is it known in a language of the page?
    fn fits_page(&self, text: &str) -> bool {
        let kind = self.kind(text.trim_end_matches(|c| MARKS.contains(c)));
        kind.is_some_and(|k| self.page == 0 || self.page & k.languages != 0)
    }

    fn contains(&self, text: &str) -> bool {
        self.kind(text.trim_end_matches(|c| MARKS.contains(c))).is_some()
    }

    /// Is it a known word with an apostrophe?
    fn is_shortened(&self, text: &str) -> bool {
        text.contains('’') && self.all.get(&core(text)).is_some_and(|k| k.word)
    }

    /// Does it only have whole words?
    fn is_prose(&self) -> bool {
        self.pairs.is_empty()
    }

    /// The same for words with brackets, dashes or numbers
    fn bonus_with_signs(&self, text: &str) -> f32 {
        let mut parts = text
            .split(|c: char| "()–-/&+*©#„“”".contains(c))
            .map(|t| t.trim_end_matches(|c| MARKS.contains(c)))
            .filter(|t| !t.is_empty())
            .map(|t| match t.parse::<u32>() {
                // Years are more likely than other numbers.
                Ok(1400..=2099) if t.len() == 4 => Known::BONUS,
                Ok(n) if t == n.to_string() => Known::PART,
                Ok(_) => 0.0,
                Err(_) if is_ordinal(t) => Known::BONUS + Known::BEHIND_FIGURE,
                Err(_) if t.contains(|c: char| c.is_ascii_digit()) => -Known::IMPOSSIBLE,
                Err(_) => self.bonus(t, (false, false)),
            });
        let first = parts.next().unwrap_or(0.0);
        parts.fold(first, f32::min)
    }

    /// Two known words of German in one, as in "Weihnachtslied"
    fn is_compound(&self, word: &str) -> bool {
        const MIN: usize = 4;
        let count = word.chars().count();
        if !self.is_prose() || count < 2 * MIN || !word.starts_with(char::is_uppercase) {
            return false;
        }
        let known = |t: &str| self.all.get(t).is_some_and(|k| k.languages & 1 != 0);
        let ends: Vec<usize> = word.char_indices().map(|(i, _)| i).collect();
        (MIN..=count - MIN).any(|i| {
            let (first, second) = word.split_at(ends[i]);
            // These are two words that run together.
            if second.starts_with(char::is_uppercase) {
                return false;
            }
            let mut chars = second.chars();
            let capital: String = chars
                .next()
                .into_iter()
                .flat_map(char::to_uppercase)
                .chain(chars)
                .collect();
            let joint = || first.strip_suffix('s').is_some_and(known);
            known(&capital) && (known(first) || joint())
        })
    }

    /// `part`: it has a hyphen, so that it is no word of its own. `last`: it ends a longer word.
    fn bonus(&self, text: &str, (part, last): (bool, bool)) -> f32 {
        if !text.chars().all(|c| c.is_alphabetic() || MARKS.contains(c) || c == '’') && self.is_prose() {
            return self.bonus_with_signs(text);
        }
        // An apostrophe can stand for a letter, as in “list’ning” and “ev’ry”.
        let word = text.trim_end_matches(|c| MARKS.contains(c));
        let mark = match text.len() - word.len() {
            // It is an i in front of a hyphen.
            1 if text.ends_with(':') && part && !last => -Known::MARKS,
            1 if text.ends_with(['.', ',']) => Known::MARK,
            count => -Known::MARKS * count.saturating_sub(1) as f32,
        };
        let shortened = || {
            let rest = word.strip_prefix('’').filter(|r| part && r.chars().count() > 1)?;
            let whole = VOWELS.iter().map(|v| format!("{v}{rest}"));
            let mut kinds = whole.chain([rest.to_string()]).filter_map(|t| self.all.get(&t));
            kinds.find(|k| k.part)
        };
        let compound = || self.is_compound(word).then_some(&COMPOUND);
        let kind = self.kind(word).or_else(shortened).or_else(compound);
        // Such a word begins with no "l".
        let capital = word.len() > 1 && word.starts_with('I') && kind.is_some_and(|k| k.common);
        let more = mark + if capital { Known::CAPITAL } else { 0.0 };
        // The ends of words stand behind a hyphen in most cases, so that it is more likely an m.
        let ending = word.contains("rn") && !part && kind.is_some_and(|k| !k.word);
        let more = more - if ending { Known::RN } else { 0.0 };
        more + match kind {
            // As in "Weih-nacht", or a noun without its capital
            Some(kind) if !kind.usual && !part && kind.common && kind.part => Known::ENDING,
            Some(kind) if !kind.usual && !part => Known::PART,
            // Words of another language than the page has. The lists do not have all syllables of each language.
            Some(kind) if self.page & kind.languages == 0 && self.page != 0 => {
                if part && kind.common {
                    Known::FOREIGN
                } else {
                    Known::PART
                }
            }
            Some(kind) if kind.common && !kind.last && !part => Known::BEGINNING,
            Some(kind) if kind.common && !kind.word && !part => Known::ENDING,
            Some(kind) if last && !kind.ends => Known::PART,
            Some(kind) if kind.common => Known::BONUS,
            Some(kind) if kind.word && !part => Known::VOCABULARY,
            Some(_) => Known::PART,
            // No list has all of these, however long they are.
            None if !part && !self.is_prose() && is_vocalise(word) => Known::VOCABULARY,
            None if !part && text.char_indices().any(|(i, c)| is_mixed(&text[..i], c)) => -Known::IMPOSSIBLE,
            // An m looks almost like that.
            None if possible(text) && text.contains("rn") => -Known::RN,
            // Words end with small letters.
            None if possible(text) && last && has_one_capital(word) => -Known::INSIDE,
            None if possible(text) => 0.0,
            None => -Known::IMPOSSIBLE,
        }
    }
}

/// Known words that differ from an unknown one only in letters that look alike in print. `part`: it has a hyphen. Without
/// one, syllables that are no words are unknown, too.
fn look_alikes(text: &str, part: bool, known: &Known) -> Vec<String> {
    const ALIKE: [(&str, &str); 20] = [
        ("lm", "hn"),
        ("im", "hn"),
        ("a", "s"),
        ("b", "h"),
        ("o", "n"),
        ("hn", "lm"),
        ("rn", "m"),
        ("ni", "m"),
        ("in", "m"),
        ("iii", "m"),
        ("m", "rn"),
        ("ii", "n"),
        ("ii", "u"),
        ("cl", "d"),
        ("li", "h"),
        ("G", "C"),
        ("C", "G"),
        ("V", "W"),
        ("e", "c"),
        ("c", "e"),
    ];
    const MAX_CHANGES: usize = 2;
    let bare = |text: &str| text.trim_end_matches(|c| MARKS.contains(c)).to_string();
    let is_word = |text: &str| known.all.get(&bare(text)).is_some_and(|kind| kind.word);
    if known.contains(text) && (part || is_word(text)) {
        return Vec::new();
    }
    let is_part = known.contains(text);
    let mut all = vec![text.to_string()];
    let mut from = 0;
    for _ in 0..MAX_CHANGES {
        let to = all.len();
        for k in from..to {
            for (a, b) in ALIKE {
                let places: Vec<usize> = all[k].match_indices(a).map(|(i, _)| i).collect();
                for i in places {
                    let other = format!("{}{b}{}", &all[k][..i], &all[k][i + a.len()..]);
                    if !all.contains(&other) {
                        all.push(other);
                    }
                }
            }
        }
        from = to;
    }
    all.retain(|t| known.contains(t) && (!is_part || is_word(t)) || !is_part && is_hummed(&bare(t)));
    all
}

/// Is it an English number like "2nd"?
pub(crate) fn is_ordinal(text: &str) -> bool {
    let end = text.trim_start_matches(|c: char| c.is_ascii_digit());
    let number = &text[..text.len() - end.len()];
    let usual = match number.as_bytes() {
        [] | [b'0', ..] => return false,
        [.., b'1', _] => "th",
        [.., b'1'] => "st",
        [.., b'2'] => "nd",
        [.., b'3'] => "rd",
        _ => "th",
    };
    number.len() <= 3 && end == usual
}

/// Does it begin with a capital in front of small letters?
fn has_one_capital(word: &str) -> bool {
    let mut chars = word.chars();
    chars.next().is_some_and(char::is_uppercase) && chars.next().is_some_and(char::is_lowercase)
}

/// Words do not go on in small letters after two capitals, as "SAlt", and no word begins with "ß". `before`: the word in front
/// of the letter
pub(crate) fn is_mixed(before: &str, c: char) -> bool {
    let mut last = before.chars().rev();
    let capitals = last.next().is_some_and(char::is_uppercase) && last.next().is_some_and(char::is_uppercase);
    c == 'ß' && !before.ends_with(char::is_alphabetic) || c.is_lowercase() && capitals
}

/// Is it sung with closed lips? Such a syllable has no vowel.
pub(crate) fn is_hummed(text: &str) -> bool {
    let start = text.trim_end_matches('m');
    text.len() > 1 && start.len() < text.len() && ["", "h", "H", "M"].contains(&start)
}

/// Is it a vowel that is sung for its sound, as in "uh", "Aah" and "oooh"?
pub(crate) fn is_vocalise(text: &str) -> bool {
    let text = text.to_lowercase();
    let vowel = text.trim_end_matches('h');
    let first = vowel.chars().next().filter(|c| "aou".contains(*c));
    first.is_some_and(|first| text.len() > 1 && vowel.chars().all(|c| c == first))
}

/// Can a syllable begin like that in German, English or Latin?
fn possible(text: &str) -> bool {
    const BEGINNINGS: &str = "bl br ch cl cr dr dw fl fr gh gl gn gr kl kn kr pf ph pl pr ps rh sc sh sk sl sm sn sp sq \
                              st sw th tr tw vr wh wr zw";
    let consonant = |c: &char| c.is_alphabetic() && !"aeiouyäöüáàâéèêíìóòúùœæ".contains(*c);
    let start: Vec<char> = text.to_lowercase().chars().take(2).collect();
    let double = start.len() == 2 && start.iter().all(consonant);
    !double || is_hummed(text) || BEGINNINGS.split(' ').any(|b| b.chars().eq(start.iter().copied()))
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
    // Within a word, other ink reaches over the right half as well. Less of the stem is seen if the line is too low.
    let least = if line.dy < 0 { 0.03 } else { 0.06 };
    let left_only = |i: usize, h: &Hit, share: f32| {
        let arm = i == 0 || "fr".contains(font.letters[hits[i - 1].letter].char);
        !arm && share > least && rise(line, font, h, true) < 0.2 * share
    };
    let mut changed = false;
    let mut correct = |(i, h): (usize, &Hit)| {
        let old = font.letters[h.letter].char;
        let small = old.to_ascii_lowercase();
        let share = rise(line, font, h, false);
        let new = if i == 0 && SAME_SHAPE.contains(small) && share > 0.06 {
            small.to_ascii_uppercase()
        } else if old == 'n' && (i == 0 && share > 0.09 || left_only(i, h, share)) {
            // Below its stem, an h looks like an n.
            'h'
        } else if SAME_SHAPE.contains(small) && share < 0.03 {
            small
        } else if let Some(d) = DOTS.iter().find(|d| d.0 == old || d.1 == old) {
            // Beside such a letter, only the second dot can be seen for sure, and that only if the print is good.
            match share {
                // Ink on one side only belongs to something else.
                0.02.. if beside(i) => {
                    let second = rise(line, font, h, true);
                    if second > 0.035 && second < 0.8 * share {
                        d.1
                    } else {
                        old
                    }
                }
                ..0.02 => d.0,
                // Both dots, and not the end of a letter of the line above
                0.07.. if rise(line, font, h, true) > 0.2 * share => d.1,
                _ => old,
            }
        } else {
            old
        };
        changed |= new != old;
        new
    };
    let text: String = hits.iter().enumerate().map(&mut correct).collect();
    changed.then_some(text)
}

/// Letters that look like others together.
const ALIKE: [(&str, &str); 17] = [
    ("Vv", "W"),
    ("Vy", "W"),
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

/// Are the parts of words that run together read again after they were divided?
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Again {
    Never,
    /// Yes, if all of them are known.
    Known,
    /// Yes, if the first one is known.
    All,
}

/// Splits texts like "theway" that stand below two notes, if both parts are known and their gap is the largest one.
/// `sung`: the notes of each staff.
/// Splits chunks with several words, which can stand close together. `sung`: the notes of each staff and the staff
/// spacing. `again`: the parts will be read again and lose their hits, so that only the first word has to be known.
/// Returns whether there are any.
pub(crate) fn split_words(strips: &[Strip], rows: &mut [Row], (sung, s): (&[Vec<Sung>], f32), again: Again) -> bool {
    let known = Known::new();
    let mut any = false;
    for row in rows {
        let strip = &strips[row.strip];
        let events = &sung[strip.staff];
        for mut c in std::mem::take(&mut row.chunks) {
            // Place of the first column of its line, and size of a pixel
            let zoom = (c.x1 - c.x0) / (c.line.width as f32 - 2.0 * MARGIN * X_HEIGHT).max(1.0);
            let place = (c.x0 - MARGIN * X_HEIGHT * zoom, zoom);
            // The rest can have more parts.
            let first = row.chunks.len();
            while let Some(rest) = split(&mut c, strip, events, &known, place, (s, again)) {
                row.chunks.push(std::mem::replace(&mut c, rest));
            }
            row.chunks.push(c);
            if again != Again::Never && row.chunks.len() > first + 1 {
                row.chunks[first..].iter_mut().for_each(|c| c.hits.clear());
                any = true;
            }
        }
    }
    any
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
            // There, the apostrophe can touch the "I". No word begins like that.
            if ["Pm", "Pll", "Pve", "Pd"].contains(&c.text.trim_end_matches(|c| MARKS.contains(c))) {
                c.text.replace_range(..1, "I’");
            }
            // No syllable begins with "ll", but the bar of an "H" can be too pale. A very wide "W" looks like "Vy".
            for (wrong, right) in [("ll", "H"), ("Il", "H"), ("Vy", "W")] {
                let other = c.text.strip_prefix(wrong).map(|rest| format!("{right}{rest}"));
                if let Some(other) = other.filter(|t| known.contains(t)) {
                    c.text = other;
                }
            }
            if let Some(last) = chunks.last_mut().filter(|last| !last.hyphen && c.x0 - last.x1 < near) {
                move_letter(last, &mut c, &known);
            }
            // A mark that touches its dot looks like an "i" as well.
            if let Some(word) = c.text.strip_suffix('i')
                && word.chars().count() > 2
                && word.ends_with(|c: char| "bcdfgkmnpstz".contains(c))
                && known.contains(word)
                && !known.contains(&c.text)
            {
                c.text = format!("{word}!");
            }
            // Hardly any word ends with these letters.
            if let Some(word) = c.text.strip_suffix('l')
                && word.ends_with(|c: char| "bcdfgkmnpstz".contains(c))
                && known.contains(word)
                && !known.contains(&c.text)
            {
                // A pale "t" is more frequent than an exclamation mark without a gap, as in "reicht" and "reich!".
                let with_t = format!("{word}t");
                c.text = if known.contains(&with_t) {
                    with_t
                } else {
                    format!("{word}!")
                };
            }
            let part = chunks.last().is_some_and(|last| last.hyphen) || c.hyphen;
            // Not the number of a verse, and not the last letter of "me-i", where the hyphen can be missing
            let apart = chunks.last().is_some_and(|last| c.x0 - last.x1 > near);
            let one = c.text == "1" && i > 0 || c.text == "i" && apart;
            let own = |i: usize| {
                let others = [i.checked_sub(1), Some(i + 1)].into_iter().flatten();
                notes[i].is_some() && others.filter_map(|o| notes.get(o)).all(|&o| o != notes[i])
            };
            // A speck behind an exclamation mark looks like a hyphen.
            let part = part && (chunks.last().is_none_or(|last| last.hyphen) || own(i));
            if !(stroke(&c) || one) || part {
                chunks.push(c);
                continue;
            }
            if own(i) && c.text != "!" && !dotted(&c.line) {
                // Specks in front of it look like signs.
                let end = c.text.find(char::is_alphabetic).map_or(1, |k| k + 1);
                c.text.replace_range(..end, "I");
                chunks.push(c);
                continue;
            }
            match chunks.last_mut() {
                Some(last)
                    if c.x0 - last.x1 < 1.5 * near
                        && (c.text != "i" || dotted(&c.line))
                        && last.text.ends_with(char::is_alphabetic)
                        && (known.contains(&last.text) || c.x0 - last.x1 > 0.5 * near)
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

/// Is there a gap between a stroke and the dot below it, as in an exclamation mark?
fn dotted(line: &Line) -> bool {
    let dark = |up: i32| {
        let row = usize::try_from(line.baseline + line.dy - up).unwrap_or(usize::MAX);
        line.ink
            .chunks(line.width.max(1))
            .nth(row)
            .map_or(0.0, |r| r.iter().copied().fold(0.0, f32::max))
    };
    let least = dark(12).min(dark(1).max(dark(2)));
    // A dot is hardly higher. Farther up, a pale stroke can be broken, but a gap is white.
    (3..=6).any(|up| dark(up) < 0.5 * least) || (7..=9).any(|up| dark(up) < 0.15 * least)
}

/// Moves the first letter of a word to the one before if only then both can be words, as in "pe nsleigh".
fn move_letter(a: &mut Chunk, b: &mut Chunk, known: &Known) {
    let mut rest = b.text.chars();
    let Some(first) = rest.next() else { return };
    let (longer, shorter) = (format!("{}{first}", a.text), rest.as_str().to_string());
    let better = known.contains(&shorter) || !possible(&b.text) && possible(&shorter);
    if first.is_alphabetic() && !known.contains(&b.text) && known.contains(&longer) && better {
        let width = (b.x1 - b.x0) / b.text.chars().count() as f32;
        b.x0 += width;
        a.x1 = b.x0;
        (a.text, b.text) = (longer, shorter);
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
    (s, again): (f32, Again),
) -> Option<Chunk> {
    /// Compared with the other gaps, and in x-heights.
    const CLEAR: f32 = 1.6;
    const WIDE: f32 = 0.2;
    /// From words that touch each other to their notes, in staff spacings.
    const AT_NOTE: f32 = 1.0;
    /// Hardly any syllable is wider, in x-heights.
    const LONG: f32 = 8.0;
    /// So much farther from the notes may the words be if all of them are known.
    const KNOWN: f32 = 0.8;
    /// The same for each letter of the first word.
    const LETTER: f32 = 0.25;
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
    // With a hyphen behind it, any vowel can be a syllable, as in "ü-ber", but not the end of "Gei-".
    let vowel = c.hyphen && matches!(letters[..], [.., before, _] if !is_vowel(before));
    let word = |text: &[char]| {
        let text: String = text.iter().collect();
        let text = text.trim_end_matches(|c| c == '’' || MARKS.contains(c));
        let single = "aAIoO".contains(text) || vowel && text.chars().all(is_vowel);
        known.contains(text) && (text.chars().filter(|c| c.is_alphabetic()).count() > 1 || single)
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
        let long = last > k + 1 || c.hyphen && last == letters.len();
        (word(&letters[..k]) && a != b && k > 1 && long).then_some((k, (x, x)))
    };
    // Two letters "m" that touch each other look like three of "n" or "u".
    let doubled = |&k: &usize| {
        let with_m = |text: &[char], before: bool| {
            let m = if before {
                [&['m'], text].concat()
            } else {
                [text, &['m']].concat()
            };
            word(&m)
        };
        let strokes = letters.get(k..k + 3)?.iter().all(|c| "nu".contains(*c));
        if !strokes || k == 0 || !with_m(&letters[..k], false) || !with_m(letters.get(k + 3..)?, true) {
            return None;
        }
        let end = c.hits.get(k + 3).map_or(c.x1, &place);
        let middle = (place(&c.hits[k]) + end) / 2.0;
        (note(c.x0, middle) != note(middle, c.x1)).then_some((k + 1, (middle, middle)))
    };
    // The number of a verse belongs to no syllable.
    let numbered = || {
        let digits = letters.iter().take_while(|c| c.is_ascii_digit()).count();
        let k = digits + 1;
        let is_label = (1..=2).contains(&digits) && letters[digits] == '.' && letters.len() > k + 1;
        if !is_label || !letters[k].is_alphabetic() {
            return None;
        }
        let x = place(&c.hits[k]);
        let gap = gaps.iter().find(|g| (g.1 - x).abs() < 3.0 * zoom);
        Some((k, gap.copied().unwrap_or((x, x))))
    };
    // An exclamation mark looks like an "l".
    let first = |k: usize| word(&letters[..k]) || k > 2 && letters[k - 1] == 'l' && word(&letters[..k - 1]);
    // If the parts are read again, the others need not be known, but both stand at their notes.
    let begins = |k: usize| {
        let x = place(&c.hits[k]);
        let gap = gaps
            .iter()
            .find(|g| (g.1 - x).abs() < 3.0 * zoom)
            .copied()
            .unwrap_or((x, x));
        let a = note(c.x0, gap.0)?;
        let left = events[a].distance(c.x0, gap.0, s);
        // If the rest begins with a known word, its end is known, too.
        let certain = |n: usize| rest[k] && rest[n] || again == Again::All && n > k + 2;
        let words = (k + 1..letters.len()).filter(|&n| certain(n) && word(&letters[k..n]));
        let ends: Vec<f32> = words.map(|n| place(&c.hits[n])).chain([gap.1 + s, c.x1]).collect();
        let right = (0..events.len())
            .filter(|&e| e > a)
            .flat_map(|e| ends.iter().map(move |&end| events[e].distance(gap.1, end, s)))
            .fold(f32::MAX, f32::min);
        // Known words, a real gap and a long first word speak for this place.
        let known = if rest[k] { KNOWN } else { 0.0 } + LETTER * k as f32;
        let price = left + right - known - (gap.1 - gap.0) / (X_HEIGHT * zoom);
        (left < AT_NOTE && right < AT_NOTE).then_some((price, (k, gap)))
    };
    let loose = || {
        // Otherwise it is only one word at two notes, unless it is very long or has a wide gap.
        let long = c.x1 - c.x0 > LONG * X_HEIGHT * zoom;
        let wide = |gap: (f32, f32)| gap.1 - gap.0 >= widest.max(WIDE * X_HEIGHT * zoom);
        let all = (2..letters.len())
            .filter(|&k| again != Again::Never && first(k))
            .filter_map(begins);
        let all = all
            .filter(|(_, (k, gap))| rest[*k] || again == Again::All && k + 1 < letters.len() && (long || wide(*gap)));
        all.min_by(|a, b| a.0.total_cmp(&b.0)).map(|b| b.1)
    };
    let (k, gap) = (1..letters.len())
        .filter(|_| again != Again::Never)
        .find_map(|k| doubled(&k))
        .or_else(numbered)
        .or_else(loose)
        .or_else(|| (1..letters.len()).find_map(|k| good(&k, false)))
        .or_else(|| (1..letters.len()).find_map(|k| touching(&k)))
        .or_else(|| (2..letters.len() - 1).find_map(|k| good(&k, true)))?;
    // Letters of both words can touch each other.
    let side = |after: bool| -> Vec<Piece> {
        let own = |p: &&Piece| {
            let shared = p.x0 as f32 + 0.15 * s < gap.0 && p.x1 as f32 > gap.1 + 0.15 * s;
            shared || (((p.x0 + p.x1) as f32) >= gap.0 + gap.1) == after
        };
        pieces.iter().filter(own).copied().collect()
    };
    let (before, after) = (side(false), side(true));
    let ids = |pieces: Vec<Piece>| pieces.iter().map(|p| p.id).collect();
    let rest = Chunk {
        shortened: c.shortened,
        number: None,
        others: Vec::new(),
        expected: false,
        follows: None,
        mark: c.mark.take(),
        around: (None, c.around.1.take()),
        dy: c.dy,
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

/// What a letter must be that goes on below the baseline, an "e" and the like a "g", and a "v" a "y", or that has a bar: an
/// "o" an "e"
fn with_stroke(line: &Line, font: &Font, hit: &Hit) -> Option<char> {
    match font.letters[hit.letter].char {
        'o' if has_bar(line, font, hit) => Some('e'),
        'a' | 'c' | 'e' | 'o' | 's' | 'u' => has_tail(line, font, hit).then_some('g'),
        'v' => has_slanted_tail(line, font, hit).then_some('y'),
        _ => None,
    }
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
    /// Price of a letter that should not have such a stroke
    const TAIL: f32 = 4.5;
    let letter = |h: &Hit| font.letters[h.letter].char;
    let mut found: Vec<Vec<Hit>> = vec![c.hits.clone()];
    // Texts that explain much less are not worth a comparison.
    let least = c.gain - MAX_LOSS - Known::BONUS;
    // The punctuation that was read can follow all known texts.
    let end = c.hits.last().map(|h| h.letter);
    let end = end.filter(|&l| MARKS.contains(font.letters[l].char));
    if last_round && !known.is_prose() || !known.contains(&c.text) {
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
    // The "v" would be learned from each "y", and the "o" from each "e".
    let tail = |h: &Hit| with_stroke(&c.line, font, h).filter(|t| last_round || *t != 'g');
    let tailed = found.iter().filter(|hits| hits.iter().any(|h| tail(h).is_some()));
    let tailed = tailed.map(|hits| hits.iter().map(|h| tail(h).unwrap_or(letter(h))).collect::<String>());
    let tailed: BTreeSet<String> = tailed.collect();
    for t in tailed.iter().filter_map(|t| spelled(t, index)) {
        let read = read_as(&c.line, font, fits, &Texts::one(t), None, 1, 0.0);
        found.extend(read.into_iter().map(|r| r.1));
    }
    let mut out: Vec<Reading> = Vec::new();
    for hits in found.into_iter().filter(|h| !h.is_empty()) {
        let text: String = hits.iter().map(letter).collect();
        if out.iter().all(|r| r.text != text) {
            let below = hits.iter().any(|h| tail(h).is_some());
            let gain = explained(&c.line, font, &hits) - if below { TAIL } else { 0.0 };
            let bonus = known.bonus(&text, c.place());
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

/// Do these two syllables follow one another elsewhere on the page? `words`: the place of each first syllable and both texts.
fn repeated(words: &[(usize, &String, &String)], place: usize, first: &str, second: &str) -> bool {
    words.iter().any(|w| w.0 != place && w.1 == first && w.2 == second)
}

/// The text without the marks behind its first comma, where only quotation marks can follow.
fn up_to_comma(text: &str) -> &str {
    match text.find(',') {
        Some(i) if text[i + 1..].starts_with(['.', ',', ';', ':']) => &text[..i + 1],
        _ => text,
    }
}

/// The text with a W where one was read as a V and another letter: no syllable begins like that.
pub(crate) fn whole_w(text: &str) -> String {
    let parts = ["Vv’", "Vy’", "Vv", "Vy"];
    parts.iter().fold(text.to_string(), |t, p| t.replace(p, "W"))
}

/// A word without the marks behind it
fn core(text: &str) -> String {
    text.trim_end_matches(|c| MARKS.contains(c)).to_string()
}

/// Weight of prints that look the same
const SAME: f32 = 0.9;

/// Can prints that look alike be different words? If they look the same, the difference is only a speck, except for verses
/// in the same place, like "him" and "bim", and for two known words, like "now" and "how".
fn can_differ(v: &Voter, texts: [&str; 2], known: &Known) -> bool {
    v.weight < SAME || v.verse || texts.iter().all(|t| known.contains(&core(t)))
}

/// Is an unknown text the same as this word, apart from strokes that are not joined, see [`is_split`], or an apostrophe that
/// was left out, as in "dont" and "don’t"?
fn is_same(text: &str, word: &str, known: &Known) -> bool {
    let bare = |t: &str| t.trim_end_matches(|c| MARKS.contains(c)).replace('’', "");
    is_split(text, word) || word.contains('’') && known.contains(word) && bare(text) == bare(word)
}

/// Is it the same word with the two strokes of its "H" read as two letters, like "llark", or with an "m" read as "rn" or an
/// "I" as "l"? That is no doubt about the word.
fn is_split(text: &str, word: &str) -> bool {
    let rest = |t: &str, strokes: &[char], count: usize| {
        let mut chars: Vec<char> = t.trim_end_matches(|c| MARKS.contains(c)).chars().collect();
        (chars.len() > count && chars[..count].iter().all(|c| strokes.contains(c))).then(|| chars.split_off(count))
    };
    let joined = |t: &str| {
        let t = whole_w(t.trim_end_matches(|c| MARKS.contains(c))).replace("rn", "m");
        t.strip_prefix('l').map_or(t.clone(), |rest| format!("I{rest}"))
    };
    let whole = rest(word, &['H'], 1);
    joined(text) == joined(word) || whole.is_some() && whole == rest(text, &['l', 'I', 'i', 't'], 2)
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
    /// Is it one of the words that are likely to come again?
    echo: bool,
}

impl Evidence {
    /// How likely the text is right. The weights come from transcribed pages. `score`: explained share of the ink.
    fn probability(&self, score: f32) -> f32 {
        /// A letter can look more like another one even if it fits well, as a "c" that is almost closed.
        const FITS: f32 = 0.8;
        const LEAST: f32 = -1.0;
        let known = if self.known { 0.31 } else { 0.0 };
        let least = if self.known && self.worst > FITS || self.echo {
            LEAST
        } else {
            f32::MIN
        };
        let own = self.own.clamp(least, 6.0);
        let sum = 1.04 * score + 0.38 * self.margin.min(6.0) + 0.73 * own + 1.25 * self.worst.min(1.2);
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
    /// In the same place of another verse, where the text differs in most cases
    verse: bool,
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
            let verse = aligned && rows[*r].strip == rows[*q].strip;
            let (low, high) = if aligned { (0.5, 0.75) } else { (0.72, 0.91) };
            let weight = ((likeness(&a.line, &b.line) - low) / (high - low)).clamp(0.0, 1.0);
            if weight > 0.0 {
                let voter = |chunk: usize| Voter {
                    chunk,
                    weight,
                    aligned,
                    verse,
                };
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

/// The letters with narrow capitals if those explain more in the words that fit badly than the usual ones on the whole page.
fn narrow_capitals(rows: &[Row], font: &Font, good: f32) -> Option<Font> {
    let narrow = Font::new(with_narrow_capitals(&font.letters));
    let sum = |font: &Font, hits: &[Hit]| -> f32 {
        let capitals = hits.iter().filter(|h| font.letters[h.letter].char.is_uppercase());
        capitals.map(|h| h.gain).sum()
    };
    let (mut new, mut old) = (0.0, 0.0);
    for c in rows.iter().flat_map(|r| &r.chunks).filter(|c| !c.hits.is_empty()) {
        let read_with = |font: &Font| read(&c.line, font, &Fits::new(&c.line, font, c.line.dy)).1;
        if c.score > good {
            if c.text.chars().any(char::is_uppercase) {
                old += sum(font, &read_with(font));
            }
        } else {
            new += sum(&narrow, &read_with(&narrow));
            old += sum(font, &read_with(font));
        }
    }
    (new > old).then_some(narrow)
}

/// The places of the white inside the ink of a letter that is closed all around, as the mean of their rows from its top.
/// `least`: so dark is ink
fn bowls(line: &Line, letter: &Letter, x: usize, least: f32) -> Vec<f32> {
    // With a white margin
    let (width, height) = (letter.width as i32 + 2, letter.height as i32 + 2);
    let is_ink = |x0: i32, y0: i32| {
        let inside = (1..width - 1).contains(&x0) && (1..height - 1).contains(&y0);
        let (column, row) = (x as i32 + x0 - 1, line.baseline + line.dy - letter.top + y0 - 1);
        let inside = inside && (0..line.width as i32).contains(&column) && (0..line.height as i32).contains(&row);
        inside && line.ink[row as usize * line.width + column as usize] > least
    };
    let mut seen = vec![false; (width * height) as usize];
    // How much white is connected with the place, and the sum of its rows
    let mut size = |from: (i32, i32)| {
        let mut open = vec![from];
        let (mut count, mut rows) = (0, 0);
        while let Some((x, y)) = open.pop() {
            let inside = (0..width).contains(&x) && (0..height).contains(&y);
            if !inside || is_ink(x, y) || std::mem::replace(&mut seen[(y * width + x) as usize], true) {
                continue;
            }
            (count, rows) = (count + 1, rows + y - 1);
            open.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
        }
        (count, rows)
    };
    size((0, 0));
    let all = (0..width * height).map(|i| size((i % width, i / width)));
    // A single white point is by chance.
    let large = all.filter(|w| w.0 > 1);
    large.map(|(count, rows)| rows as f32 / count as f32).collect()
}

/// Has the ink of a letter such white inside?
fn is_closed(line: &Line, letter: &Letter, x: usize, least: f32) -> bool {
    !bowls(line, letter, x, least).is_empty()
}

/// The known word with an `l` where the best result has an `i` if the print has no gap below a dot there. It explains nearly as
/// much ink, so that otherwise the more common word would win, and its `l` would be learned as an `i`.
fn without_dot(line: &Line, font: &Font, known: &Known, results: &[(f32, f32, &str, Vec<Hit>)]) -> Option<usize> {
    /// Difference of the ink that the two words explain
    const NEAR: f32 = 1.0;
    /// Least ink where the gap would be, compared with that of the stem
    const FILLED: f32 = 0.7;
    /// Heights of the stem and of the gap in x-heights
    const STEM: Range<f32> = 0.4..0.8;
    const GAP: Range<f32> = 1.0..1.5;
    let (first, others) = results.split_first()?;
    let letter = |h: &Hit| &font.letters[h.letter];
    let filled = |h: &Hit| {
        let columns = h.x + HALO..(h.x + letter(h).width - HALO).min(line.width);
        let (stem, gap) = (darkest(line, &columns, &STEM), darkest(line, &columns, &GAP));
        let least = gap.iter().copied().fold(f32::MAX, f32::min);
        !gap.is_empty() && least * stem.len() as f32 > FILLED * stem.iter().sum::<f32>()
    };
    let better = |(_, gain, text, hits): &(f32, f32, &str, Vec<Hit>)| {
        let mut pairs = first
            .3
            .iter()
            .zip(hits)
            .filter(|(a, b)| letter(a).char != letter(b).char);
        hits.len() == first.3.len()
            && *gain > first.1 - NEAR
            && known.contains(text)
            && pairs
                .next()
                .is_some_and(|(a, b)| (letter(a).char, letter(b).char) == ('i', 'l') && filled(a))
            && pairs.next().is_none()
    };
    others.iter().position(better).map(|k| k + 1)
}

/// Takes another of the `results` because the print rules the first one out. That one goes, so that it raises no doubt.
fn replace_first<T>(results: &mut Vec<(f32, f32, T, Vec<Hit>)>, other: usize, by: f32) {
    let mut best = results.remove(other);
    best.0 = results[0].0 + by;
    results[0] = best;
}

/// The result that differs from the best one in one letter if only that agrees with the print about being closed or open, like
/// "O" and "G", and explains about as much ink
fn better_closed(line: &Line, font: &Font, known: &Known, results: &[(f32, f32, &str, Vec<Hit>)]) -> Option<usize> {
    /// Letters that look alike apart from that, the closed one first. An `e` is often broken, which says little.
    const PAIRS: [(char, char); 4] = [('b', 'h'), ('O', 'C'), ('O', 'G'), ('B', 'E')];
    /// Difference of the ink that the texts explain if the best one is no known word, or has a "B" without any of its two bowls
    const NEAR: f32 = 2.5;
    /// White that is closed even by dark ink only, or open even with the palest ink
    const DARK: f32 = 0.2;
    const PALE: f32 = 0.0;
    /// How far down the white in an "e" can be, as a share of its height. That in a "c" that the print has closed is in the middle.
    const EYE: f32 = 0.4;
    let (first, others) = results.split_first()?;
    let letter = |h: &Hit| &font.letters[h.letter];
    let closed = |h: &Hit, least: f32| is_closed(line, letter(h), h.x, least);
    let eye = |h: &Hit| {
        let all = bowls(line, letter(h), h.x, DARK);
        matches!(all[..], [place] if place < EYE * letter(h).height as f32)
    };
    let is_known = known.contains(first.2);
    let better = |(_, gain, text, hits): &&(f32, f32, &str, Vec<Hit>)| {
        if hits.len() != first.3.len() || *gain < first.1 - NEAR || is_known && !known.contains(text) {
            return false;
        }
        let mut pairs = first
            .3
            .iter()
            .zip(hits)
            .filter(|(a, b)| letter(a).char != letter(b).char);
        let Some((a, b)) = pairs.next().filter(|_| pairs.next().is_none()) else {
            return false;
        };
        let (own, other) = (letter(a).char, letter(b).char);
        let pale = if own == 'B' { DARK } else { PALE };
        let is_near = !is_known || own == 'B' || *gain >= first.1;
        if (own, other) == ('c', 'e') {
            return eye(b);
        }
        // An "a" can be broken as well, but in italics, it has the shape of an "n" that is closed.
        if (own, other) == ('n', 'a') {
            return is_near && closed(b, DARK);
        }
        is_near
            && (PAIRS.contains(&(other, own)) && closed(b, DARK)
                || PAIRS.contains(&(own, other)) && !closed(a, pale) && !closed(b, pale))
    };
    let found = others.iter().enumerate().filter(|(_, r)| better(r));
    found.max_by(|a, b| a.1.1.total_cmp(&b.1.1)).map(|r| r.0 + 1)
}

/// The result with an "i" at its end where the best one has a colon, if it explains much more ink: that of the stem between the
/// dots. Without its last letter, a syllable can be better known.
fn with_stem(results: &[(f32, f32, &str, Vec<Hit>)]) -> Option<usize> {
    /// Difference of the ink that the two texts explain
    const CLEAR: f32 = 2.0;
    let (first, others) = results.split_first()?;
    let word = first.2.strip_suffix(':')?;
    let better = |r: &(f32, f32, &str, Vec<Hit>)| r.2.strip_suffix('i') == Some(word) && r.1 > first.1 + CLEAR;
    others.iter().position(better).map(|k| k + 1)
}

/// Letters in words of the page that were read with certainty. One print of a letter looks more like the others than like their
/// mean, which misread words have changed as well.
struct Seen {
    /// The line of each one and its place there
    letters: Vec<(usize, Hit)>,
    lines: Vec<Line>,
}

impl Seen {
    /// The result that differs from the best one in one letter if that looks much more like those of the page. `is_same`: lines
    /// that are no evidence, because they have the same print.
    fn better(
        &self,
        line: &Line,
        font: &Font,
        known: &Known,
        results: &[(f32, f32, &str, Vec<Hit>)],
        is_same: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        const LIKE: f32 = 0.87;
        const MARGIN: f32 = 0.09;
        /// A narrow letter can look like part of a wide one.
        const NARROW: f32 = 0.8;
        /// A single letter has too little that surrounds it.
        const SHORT: usize = 2;
        let (first, others) = results.split_first().filter(|r| core(r.0.2).chars().count() > SHORT)?;
        let width = |h: &Hit| font.letters[h.letter].width;
        let is_letter = |h: &Hit| font.letters[h.letter].char.is_alphabetic();
        let better = |(_, _, text, hits): &(f32, f32, &str, Vec<Hit>)| {
            if hits.len() != first.3.len() || known.contains(first.2) && !known.contains(text) {
                return None;
            }
            let mut pairs = first.3.iter().zip(hits).filter(|(a, b)| a.letter != b.letter);
            let (a, b) = pairs
                .next()
                .filter(|p| pairs.next().is_none() && is_letter(p.0) && is_letter(p.1))?;
            let widths = (width(a).min(width(b)), width(a).max(width(b)));
            if (widths.0 as f32) < NARROW * widths.1 as f32 {
                return None;
            }
            let (own, other) = (
                self.likeness(line, font, a, &is_same)?,
                self.likeness(line, font, b, &is_same)?,
            );
            (other > LIKE && other > own + MARGIN).then_some(other)
        };
        let found = others.iter().enumerate().filter_map(|(k, r)| Some((k + 1, better(r)?)));
        found.max_by(|a, b| a.1.total_cmp(&b.1)).map(|r| r.0)
    }

    /// The result that differs from the best one in one letter if that is rather unlike all of its kind on the page, and more
    /// like the other one. The page has none of these to compare with, as in "ear" for "car".
    fn unlike(
        &self,
        line: &Line,
        font: &Font,
        known: &Known,
        results: &[(f32, f32, &str, Vec<Hit>)],
        is_same: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        /// So many are needed, and so many are enough.
        const COUNT: Range<usize> = 5..24;
        const FEW: usize = 3;
        /// So much more it differs from their mean than they do.
        const RATIO: f32 = 2.0;
        /// Largest difference of the results
        const CLOSE: f32 = 2.0;
        const SHORT: usize = 2;
        let (first, others) = results.split_first().filter(|r| core(r.0.2).chars().count() > SHORT)?;
        let char = |h: &Hit| font.letters[h.letter].char;
        let alike = |h: &Hit| -> Vec<&(usize, Hit)> {
            let all = self.letters.iter().filter(|(k, o)| char(o) == char(h) && !is_same(*k));
            all.take(COUNT.end).collect()
        };
        let other = |(total, gain, text, hits): &(f32, f32, &str, Vec<Hit>)| {
            let near = first.0 - total < CLOSE && first.1 - gain < CLOSE;
            if !near || hits.len() != first.3.len() || known.contains(first.2) && !known.contains(text) {
                return false;
            }
            let small = |h: &Hit| char(h).is_lowercase();
            let mut pairs = first.3.iter().zip(hits).filter(|(a, b)| a.letter != b.letter);
            let (Some((a, b)), None) = (pairs.next(), pairs.next()) else {
                return false;
            };
            let all = alike(a);
            if !(small(a) && small(b)) || all.len() < COUNT.start || alike(b).len() >= FEW {
                return false;
            }
            let wide = |h: &Hit| font.letters[h.letter].width;
            let columns = HALO..wide(a).max(wide(b)) - HALO;
            let of = |l: &Line, h: &Hit, shift| letter_ink((l, h.x), columns.clone(), shift);
            let all: Vec<Vec<f32>> = all.iter().map(|(k, h)| of(&self.lines[*k], h, (0, 0))).collect();
            let sum: Vec<f32> = (0..all[0].len()).map(|i| all.iter().map(|l| l[i]).sum()).collect();
            let rest = |l: &Vec<f32>| -> Vec<f32> { sum.iter().zip(l).map(|(s, v)| s - v).collect() };
            let unlike = |a: &[f32], b: &[f32]| 1.0 - cosine(a, b);
            let mut own: Vec<f32> = all.iter().map(|l| unlike(l, &rest(l))).collect();
            own.sort_by(f32::total_cmp);
            let shifts = || (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (dx, dy)));
            // Damage makes a letter unlike its kind as well, but no other letter of it.
            let shapes = [a, b].map(|h| {
                let left = h.x as i32 - a.x as i32;
                shape_ink(&font.letters[h.letter], columns.clone(), left)
            });
            let best = shifts().max_by(|d, e| {
                let like = |d: &(i32, i32)| cosine(&of(line, a, *d), &sum);
                like(d).total_cmp(&like(e))
            });
            let here = of(line, a, best.unwrap_or_default());
            unlike(&here, &sum) > RATIO * own[own.len() / 2] && is_rather(&here, &all, [&shapes[0], &shapes[1]])
        };
        others.iter().position(other).map(|k| k + 1)
    }

    /// How much a letter looks like the most similar ones of the page, if there are enough
    fn likeness(&self, line: &Line, font: &Font, hit: &Hit, is_same: impl Fn(usize) -> bool) -> Option<f32> {
        const COUNT: usize = 3;
        let char = |h: &Hit| font.letters[h.letter].char;
        let same = self
            .letters
            .iter()
            .filter(|(k, h)| char(h) == char(hit) && !is_same(*k));
        let one = |(k, h): &(usize, Hit)| {
            let width = font.letters[h.letter].width.min(font.letters[hit.letter].width);
            letter_likeness((line, hit.x), (&self.lines[*k], h.x), HALO..width - HALO)
        };
        let mut all: Vec<f32> = same.map(one).collect();
        all.sort_by(|a, b| b.total_cmp(a));
        (all.len() >= COUNT).then(|| all[..COUNT].iter().sum::<f32>() / COUNT as f32)
    }
}

/// The ink of a letter that begins at a column of the line, or a bit beside it
fn letter_ink((l, x): (&Line, usize), columns: Range<usize>, (dx, dy): (i32, i32)) -> Vec<f32> {
    let at = |above: i32, c: usize| {
        let row = usize::try_from(l.baseline + l.dy - above + dy);
        let (x, y) = (usize::try_from((x + c) as i32 + dx), row);
        let inside = x.ok().zip(y.ok()).filter(|p| p.0 < l.width && p.1 < l.height);
        inside.map_or(0.0, |(x, y)| l.ink[y * l.width + x])
    };
    let rows = -(X_HEIGHT as i32)..(1.8 * X_HEIGHT) as i32;
    let all = rows.flat_map(|y| columns.clone().map(move |c| (y, c)));
    all.map(|(y, c)| at(y, c)).collect()
}

/// The same of a letter in the font. `left`: the column of its left edge
fn shape_ink(l: &Letter, columns: Range<usize>, left: i32) -> Vec<f32> {
    let at = |above: i32, c: usize| {
        let (x, y) = (usize::try_from(c as i32 - left), usize::try_from(l.top - above));
        let inside = x.ok().zip(y.ok()).filter(|p| p.0 < l.width && p.1 < l.height);
        inside.map_or(0.0, |(x, y)| l.ink[y * l.width + x])
    };
    let rows = -(X_HEIGHT as i32)..(1.8 * X_HEIGHT) as i32;
    rows.flat_map(|y| columns.clone().map(move |c| (y, c)))
        .map(|(y, c)| at(y, c))
        .collect()
}

/// Is the ink nearer to the second one of two shapes where they differ? It lacks more than half of what only the first one
/// has, and has more than half of what only the second one has. `own`: the certain letters like the first one
fn is_rather(ink: &[f32], own: &[Vec<f32>], shapes: [&[f32]; 2]) -> bool {
    const DIFFERENT: f32 = 0.3;
    /// Ink of a smaller difference in pixels
    const SPECK: f32 = 1.0;
    // The ink where only one of them has some, compared with that of its shape
    let share = |ink: &[f32], [with, without]: [&[f32]; 2]| {
        let only = || (0..with.len()).filter(|&i| with[i] - without[i] > DIFFERENT);
        let all: f32 = only().map(|i| with[i]).sum();
        (all > SPECK).then(|| only().map(|i| ink[i]).sum::<f32>() / all)
    };
    let usual = |shapes: [&[f32]; 2]| {
        let mut all: Vec<f32> = own.iter().filter_map(|l| share(l, shapes)).collect();
        all.sort_by(f32::total_cmp);
        all.get(all.len() / 2).copied().unwrap_or(0.0).max(0.0)
    };
    let [first, second] = shapes;
    let lost = share(ink, [first, second]).map(|v| v < 0.5 * usual([first, second]));
    let new = share(ink, [second, first]).map(|v| v > 0.5 * (usual([second, first]) + 1.0));
    lost.or(new).is_some() && lost != Some(false) && new != Some(false)
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
    dot(a, b) / (dot(a, a) * dot(b, b)).sqrt().max(0.01)
}

/// How similar the ink of two lines is, 0..1, each from its column on. `columns`: those that belong to the letter
fn letter_likeness((a, x): (&Line, usize), (b, v): (&Line, usize), columns: std::ops::Range<usize>) -> f32 {
    /// From the lowest to the highest row of a letter
    const ROWS: std::ops::Range<i32> = -(X_HEIGHT as i32)..(1.8 * X_HEIGHT) as i32;
    let ink = |l: &Line, x: i32, above: i32| {
        let (x, y) = (usize::try_from(x), usize::try_from(l.baseline + l.dy - above));
        let inside = x.ok().zip(y.ok()).filter(|p| p.0 < l.width && p.1 < l.height);
        inside.map_or(0.0, |(x, y)| l.ink[y * l.width + x])
    };
    let at = |(dx, dy): (i32, i32)| {
        let (mut both, mut own, mut other) = (0.0, 0.0, 0.0);
        for y in ROWS {
            for c in columns.clone() {
                let (p, q) = (ink(a, (x + c) as i32, y), ink(b, (v + c) as i32 + dx, y + dy));
                both += p * q;
                own += p * p;
                other += q * q;
            }
        }
        both / f32::sqrt(own * other).max(0.01)
    };
    let shifts = (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (dx, dy)));
    shifts.map(at).fold(0.0, f32::max)
}

/// Chooses the text of each chunk, together with the chunks that look the same. `system`: the one of each staff.
fn decide(rows: &mut [Row], font: &Font, fits: &[Fits], known: &Known, equal: &[Vec<Voter>], last_round: bool) {
    /// No equal print has a veto.
    const MAX_AGAINST: f32 = 6.0;
    /// Known words may explain so much less ink than unknown ones that look alike, besides the bonus.
    const ALIKE: f32 = 2.0;
    /// The same for a syllable that follows after the same one in a known word, or elsewhere on the page
    const AGAIN: f32 = 1.5;
    const ECHO: f32 = 2.0;
    /// The same for a word with an apostrophe if its mark was seen, because that is no part of any letter
    const SHORTENED: f32 = 2.0;
    /// Difference of the ink that two texts explain if one of them is clearly better
    const CLEAR: f32 = 1.0;
    /// Words that are more likely show the letters of the page.
    const SURE: f32 = 0.9;
    /// Smaller than any real difference
    const TIE: f32 = 0.5;
    let mut index: HashMap<char, usize> = HashMap::new();
    for (i, l) in font.letters.iter().enumerate() {
        index.entry(l.char).or_insert(i);
    }
    let texts = Texts::new(known.all.keys().filter_map(|t| spelled(t, &index)).collect());
    let starts: Vec<bool> = rows.iter().flat_map(|r| (0..r.chunks.len()).map(|i| i == 0)).collect();
    let chunks: Vec<&mut Chunk> = rows.iter_mut().flat_map(|r| &mut r.chunks).collect();
    let own: Vec<Vec<Reading>> = chunks
        .iter()
        .zip(fits)
        .map(|(c, fits)| match c.hits.is_empty() {
            true => Vec::new(),
            false => readings(c, font, fits, known, &texts, &index, last_round),
        })
        .collect();
    let said: Vec<String> = own
        .iter()
        .map(|o| o.first().map_or(String::new(), |r| core(&r.text)))
        .collect();
    // The syllables before and behind one within a word
    let before = |i: usize| (!starts[i] && chunks[i].follows.is_none() && chunks[i - 1].hyphen).then(|| i - 1);
    let behind = |i: usize| {
        let next = chunks.get(i + 1).filter(|c| !starts[i + 1] && c.follows.is_none());
        next.filter(|_| chunks[i].hyphen).map(|_| i + 1)
    };
    let pairs: Vec<(usize, &String, &String)> = (0..chunks.len())
        .filter_map(|i| Some((i, &said[before(i)?], &said[i])))
        .filter(|(_, first, _)| known.contains(first))
        .collect();
    // The same with syllables that are not known, for the first one of them
    let words: Vec<(usize, &String, &String)> = (0..chunks.len())
        .filter_map(|i| Some((before(i)?, &said[before(i)?], &said[i])))
        .collect();
    // Everything that they can be about as well
    let maybe = |i: usize| {
        let total = |r: &Reading| r.gain + r.bonus;
        let most = own[i].first().map_or(0.0, total);
        own[i]
            .iter()
            .filter(move |r| total(r) > most - AGAIN)
            .map(|r| core(&r.text))
    };
    // The letters of the words that are certain
    let sure = |i: &usize| last_round && !known.is_prose() && chunks[*i].sure > SURE;
    let sure = (0..chunks.len())
        .filter(sure)
        .filter_map(|i| Some((i, own[i].first()?)));
    let sure = sure.filter(|(_, r)| known.contains(&r.text));
    let seen = Seen {
        letters: sure.flat_map(|(i, r)| r.hits.iter().map(move |h| (i, *h))).collect(),
        lines: chunks.iter().map(|c| c.line.clone()).collect(),
    };
    let mut chosen: Vec<(Vec<Hit>, f32, Evidence)> = Vec::new();
    let mut near: Vec<Vec<(String, f32)>> = Vec::new();
    for i in 0..chunks.len() {
        let equal = equal[i].iter().filter(|v| !own[v.chunk].is_empty());
        // Everything that one of them can be
        let clearest = |k: usize| own[k].iter().max_by(|a, b| a.gain.total_cmp(&b.gain));
        let alike: Vec<String> = [own[i].first(), clearest(i)]
            .into_iter()
            .flatten()
            .flat_map(|r| look_alikes(&r.text, chunks[i].part, known))
            .collect();
        let mut all: Vec<&str> = own[i].iter().map(|r| r.text.as_str()).collect();
        all.extend(alike.iter().map(String::as_str));
        for v in equal.clone() {
            all.extend(own[v.chunk].iter().take(4).map(|r| r.text.as_str()));
        }
        // The end of a comma can look like another mark.
        let commas: Vec<&str> = all.iter().map(|t| up_to_comma(t)).collect();
        let mut all: Vec<&str> = commas;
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
        // The ink decides for the others, and the bonus counts only once.
        let most = |k: usize| own[k].iter().map(|r| r.gain).fold(0.0, f32::max);
        let best = most(i);
        // Prints that clearly say something else are other words, however similar they look, like "or" and "er".
        let other = |v: &Voter| {
            let (Some(mine), Some(its)) = (clearest(i), clearest(v.chunk)) else {
                return false;
            };
            can_differ(v, [&mine.text, &its.text], known)
                && core(&mine.text) != core(&its.text)
                && mine.gain - gain(i, &its.text).0 > CLEAR
                && its.gain - gain(v.chunk, &mine.text).0 > CLEAR
        };
        let equal: Vec<&Voter> = equal.filter(|v| !other(v)).collect();
        let mut corrected: Option<(f32, f32, String, Vec<Hit>)> = None;
        let mut results: Vec<(f32, f32, &str, Vec<Hit>)> = Vec::new();
        for text in all {
            let (own_gain, hits) = gain(i, text);
            // Elsewhere, they only have a say in the letters: "la," is not "la" because most others have no comma.
            let vote = |v: &Voter| {
                let j = v.chunk;
                let same = own[j].iter().filter(|r| !v.aligned && core(&r.text) == core(text));
                same.map(|r| r.gain).fold(gain(j, text).0, f32::max) - most(j)
            };
            let votes = equal.iter().map(|v| v.weight * vote(v).max(-MAX_AGAINST));
            let mut total = own_gain + known.bonus(text, chunks[i].place()) + votes.sum::<f32>();
            if alike.iter().any(|t| t == text) {
                total += ALIKE;
            }
            if chunks[i].shortened && known.is_shortened(text) {
                total += SHORTENED;
            }
            let text_core = core(text);
            let known_pair = |a: &str, b: &str| known.pairs.contains(&(a.to_lowercase(), b.to_lowercase()));
            let again = |before: &String| {
                let mut others = pairs.iter().filter(|p| p.0 != i);
                others.any(|(_, first, second)| *first == before && **second == text_core)
            };
            if before(i).is_some_and(|b| again(&said[b]) || maybe(b).any(|b| known_pair(&b, &text_core)))
                || behind(i).is_some_and(|b| maybe(b).any(|b| known_pair(&text_core, &b)))
                || behind(i).is_some_and(|b| repeated(&words, i, &text_core, &said[b]))
                || chunks[i].follows.as_ref().is_some_and(|b| known_pair(b, &text_core))
            {
                total += AGAIN;
            }
            if known.echo.contains(text) {
                total += ECHO;
            }
            if own_gain > best - MAX_LOSS && !hits.is_empty() {
                results.push((total, own_gain, text, hits));
            }
        }
        results.sort_by(|a, b| b.0.total_cmp(&a.0));
        // An "l" fits as well as an "L" only if its shape was learned from one, because the "L" has a foot.
        let capital = results
            .first()
            .and_then(|r| Some((r.0, format!("L{}", r.2.strip_prefix('l')?))));
        if let Some((total, text)) = capital
            && let Some(i) = results.iter().position(|r| r.2 == text && r.0 > total - TIE)
        {
            results.swap(0, i);
        }
        if let Some(k) = without_dot(&chunks[i].line, font, known, &results) {
            results[k].0 = results[0].0 + TIE;
            results.swap(0, k);
        }
        if let Some(k) = with_stem(&results) {
            results[k].0 = results[0].0 + TIE;
            results.swap(0, k);
        }
        if last_round
            && !known.is_prose()
            && let Some(k) = better_closed(&chunks[i].line, font, known, &results)
        {
            replace_first(&mut results, k, TIE);
        }
        if last_round
            && let Some(k) = seen.better(&chunks[i].line, font, known, &results, |j| {
                equal.iter().any(|v| v.chunk == j)
            })
        {
            results[k].0 = results[0].0 + TIE;
            results.swap(0, k);
        }
        if last_round
            && !known.is_prose()
            && let Some(k) = seen.unlike(&chunks[i].line, font, known, &results, |j| {
                equal.iter().any(|v| v.chunk == j)
            })
        {
            results[k].0 = results[0].0 + TIE;
            results.swap(0, k);
        }
        // The mark behind it is so small that measuring is better than comparing.
        if last_round && let Some((total, own_gain, text, hits)) = results.first() {
            let end = text.chars().last().filter(|c| MARKS.contains(*c));
            let word = &hits[..hits.len() - usize::from(end.is_some())];
            let mark = mark_behind(&chunks[i].line, font, word, hits.get(word.len()));
            if let Some(mark) = mark.filter(|m| *m != end && !end.is_some_and(|e| !".,;:".contains(e))) {
                let better: String = core(text).chars().chain(mark).collect();
                let hits = gain(i, &better).1;
                if !hits.is_empty() {
                    corrected = Some((*total, *own_gain, better, hits));
                }
            }
        }
        if let Some((total, own_gain, text, hits)) = &corrected {
            results.insert(0, (*total, *own_gain, text, hits.clone()));
        }
        let Some(first) = results.first() else {
            chosen.push((Vec::new(), 0.0, Evidence::default()));
            near.push(Vec::new());
            continue;
        };
        let is_other =
            |text: &str| core(text) != core(first.2) && (known.contains(text) || !is_same(text, first.2, known));
        let other = results.iter().find(|r| is_other(r.2));
        let other = other.map_or(first.0 - MAX_LOSS, |r| r.0);
        let others = results.iter().filter(|r| is_other(r.2));
        let own = others.map(|r| first.1 - r.1).fold(f32::MAX, f32::min);
        let worst = first.3.iter().map(|h| h.gain / font.letters[h.letter].energy());
        let evidence = Evidence {
            margin: first.0 - other,
            own,
            known: known.contains(first.2),
            worst: worst.fold(f32::MAX, f32::min),
            echo: known.echo.contains(first.2),
        };
        chosen.push((first.3.clone(), first.1, evidence));
        near.push(results.iter().map(|r| (r.2.to_string(), first.1 - r.1)).collect());
    }
    for ((c, (hits, gain, evidence)), others) in chunks.into_iter().zip(chosen).zip(near) {
        c.set(gain, hits, font);
        c.others = others;
        c.expected = known.fits_page(&c.text);
        c.sure = evidence.probability(c.score);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capitals_are_not_followed_by_small_letters() {
        let known = Known::prose();
        let price = |text: &str| known.bonus(text, (false, false));
        for (wrong, right) in [("AXuq", "AXUQ"), ("(ßuxoq)", "(Buxoq)")] {
            assert_eq!((price(wrong), price(right)), (-Known::IMPOSSIBLE, 0.0), "{wrong}");
        }
        assert!(!is_mixed("D", 'i') && is_mixed("DI", 'e') && !is_mixed("wei", 'ß') && is_mixed("(", 'ß'));
    }

    #[test]
    fn strokes_of_an_h_are_no_other_word() {
        assert!(is_split("llark", "Hark!") && is_split("Ilark!", "Hark"));
        assert!(!is_split("Dark", "Hark") && !is_split("lark", "Hark") && !is_split("till", "still"));
        assert!(is_split("Bohrn", "Bohm!") && is_split("lts", "Its") && !is_split("Bohn", "Bohm"));
        assert!(is_split("Vv’ind", "Vyind") && is_split("Vvind", "Wind") && whole_w("Vy’ind,") == "Wind,");
    }

    #[test]
    fn exclamation_marks_have_a_dot_below_their_stroke() {
        // One column. `gap`: the rows without ink, counted from the baseline up
        let line = |gap: std::ops::Range<usize>| {
            let ink: Vec<f32> = (0..20)
                .map(|r| f32::from((1..18).contains(&(20 - r)) && !gap.contains(&(20 - r))))
                .collect();
            Line {
                width: 1,
                height: 20,
                baseline: 20,
                dy: 0,
                faint: ink.clone(),
                ink,
            }
        };
        assert!(dotted(&line(6..8)));
        // A stroke that is broken farther up, and a high dot
        let mut broken = line(9..11);
        broken.ink[20 - 9..20 - 7].fill(0.3);
        assert!(!dotted(&broken) && dotted(&line(9..11)));
        // The word "I", and ink that does not reach the baseline
        assert!(!dotted(&line(0..0)));
        assert!(!dotted(&line(0..6)));
    }

    /// Letters printed side by side, and what was read there
    fn drawn(font: &Font, print: &str, read: &str) -> (Line, Vec<Hit>) {
        let (width, height, baseline) = (120, 80, 60);
        let place = |c: char| font.letters.iter().position(|l| l.char == c).unwrap();
        let mut ink = vec![0.0; width * height];
        let mut hits = Vec::new();
        let mut x = 5;
        for (c, own) in print.chars().zip(read.chars()) {
            let l = &font.letters[place(c)];
            for (i, &v) in l.ink.iter().enumerate() {
                ink[((baseline - l.top) as usize + i / l.width) * width + x + i % l.width] += v;
            }
            let letter = place(own);
            hits.push(Hit { letter, x, gain: 0.0 });
            x += l.width;
        }
        let line = Line {
            width,
            height,
            baseline,
            dy: 0,
            faint: ink.clone(),
            ink,
        };
        (line, hits)
    }

    #[test]
    fn hummed_syllables_have_no_vowel() {
        assert!(["Hm", "hmm", "Mm", "mm"].iter().all(|t| possible(t)));
        assert!(!["Hn", "Hr", "mh", "m."].iter().any(|t| is_hummed(t)) && !possible("Hn"));
        assert!(["uh", "Ah", "Uuuh", "ooh", "aa"].iter().all(|t| is_vocalise(t)));
        assert!(!["a", "h", "ach", "uah", "hu", "ih"].iter().any(|t| is_vocalise(t)));
        let known = Known::new();
        let bonus = |text: &str| known.bonus(text, (false, false));
        assert!(bonus("Ooooh") > bonus("Ooool") + 0.5 && bonus("Uuuuh,") > bonus("Uuuub,") + 0.5);
        assert!(look_alikes("Hrn", false, &known).contains(&"Hm".to_string()));
        assert!(!look_alikes("Hen", false, &known).contains(&"Hm".to_string()));
    }

    fn compared(
        line: &Line,
        font: &Font,
        texts: [&str; 2],
        fitted: impl Fn(&Lexicon) -> Vec<Fitted>,
    ) -> Option<[f32; 2]> {
        super::compared(line, (font, &Fits::new(line, font, line.dy)), texts, fitted)
    }

    #[test]
    fn two_words_are_compared_with_the_same_letters() {
        let font = Font::without_prices(printed(&prose_fonts()[0], 1.4, 1.2));
        let differ = |shown: &str, texts: [&str; 2]| {
            let [first, second] = compared(&drawn(&font, shown, shown).0, &font, texts, |_| Vec::new()).unwrap();
            second - first
        };
        assert!(differ("Budde", ["Rudde", "Budde"]) > 1.0);
        assert!(differ("Rudde", ["Rudde", "Budde"]) < -1.0);
        assert_eq!(differ("Rudde", ["Budde", "Budde"]), 0.0);
        // Words that are too wide cannot stand there.
        let (mut line, _) = drawn(&font, "Budde", "Budde");
        line.ink = line.ink.chunks(line.width).flat_map(|r| r[..40].to_vec()).collect();
        line.width = 40;
        assert_eq!(compared(&line, &font, ["Rudde", "Budde"], |_| Vec::new()), None);
    }

    #[test]
    fn both_words_need_letters_of_any_size() {
        let font = Font::with_prices(printed(&prose_fonts()[0], 1.4, 1.2), true);
        let (line, hits) = drawn(&font, "Budde", "Budde");
        // An "R" that looks like the "B"
        let fitted = |text: &str| Fitted {
            text: text.to_string(),
            letters: font.letters.clone(),
            hits: hits.clone(),
            stretched: 0,
        };
        let differ = |found: &[&str]| {
            let found = |_: &Lexicon| found.iter().map(|t| fitted(t)).collect();
            let [first, second] = compared(&line, &font, ["Rudde", "Budde"], found).unwrap();
            second - first
        };
        assert!(differ(&["Rudde", "Budde"]).abs() < 0.5);
        assert!(differ(&["Rudde"]) > 1.0);
    }

    #[test]
    fn stem_above_an_n_makes_it_an_h() {
        const SANS: usize = 4;
        let font = Font::without_prices(printed(&crate::letters::fonts()[SANS], 0.35, 1.0));
        let read = |print: &str, read: &str, dy: i32| {
            let (line, hits) = drawn(&font, print, read);
            by_height(&Line { dy, ..line }, &font, &hits)
        };
        // Its height is not always found exactly.
        for dy in [0, -1] {
            assert_eq!(read("Uh", "Un", dy).as_deref(), Some("Uh"), "{dy}");
            assert_eq!(read("Un", "Un", dy), None, "{dy}");
            // The arm of an f reaches over the next letter.
            assert_eq!(read("fh", "fn", dy), None, "{dy}");
        }
    }

    #[test]
    fn a_b_has_two_bowls() {
        let font = Font::without_prices(printed(&prose_fonts()[0], 0.35, 1.0));
        let read = |print: &str, read: &str| {
            let (mut line, hits) = drawn(&font, print, read);
            // Dark print
            line.ink.iter_mut().for_each(|v| *v *= 3.0);
            by_shape(&line, &font, &hits, read)
        };
        assert_eq!((read("BIN", "SIN"), read("SIN", "SIN")), ("BIN".into(), "SIN".into()));
        assert_eq!((read("BIN", "8IN"), read("RIN", "RIN")), ("BIN".into(), "RIN".into()));
        assert_eq!(read("B8", "88"), "88");
    }

    #[test]
    fn a_capital_alone_divides_no_word() {
        assert!(is_same_word("Wintersun", ["Winter", "Sun"]));
        assert!(!is_same_word("WinterSun", ["Winter", "Sun"]) && !is_same_word("Winterllat", ["Winter", "Hat"]));
    }

    #[test]
    fn compounds_have_no_capital_within() {
        let known = Known::prose();
        assert!(known.is_compound("Himmelengel") && !known.is_compound("HimmelEngel"));
    }

    #[test]
    fn abbreviations_have_any_letters() {
        let bonus = |text: &str, abbreviated: bool| bonus_of(text, 0.2, abbreviated);
        // In a line with small letters, "FIND" can be an abbreviation that only looks like the word.
        assert_eq!(bonus("FIND", true), Known::PART);
        assert!(bonus("FIND", false) > Known::PART);
        assert!(
            ["find", "FINDS", "NIGHT"]
                .iter()
                .all(|t| bonus(t, true) == bonus(t, false))
        );
    }

    #[test]
    fn letters_can_stand_behind_a_figure_that_counts() {
        assert!(
            ["1st", "2nd", "3rd", "4th", "11th", "12th", "21st", "113th"]
                .into_iter()
                .all(is_ordinal)
        );
        assert!(
            ["1nd", "2rd", "11st", "02nd", "nd", "2", "1234th", "2ND"]
                .into_iter()
                .all(|t| !is_ordinal(t))
        );
        let bonus = |text: &str| bonus_of(text, 0.0, false);
        assert!(bonus("2nd") > bonus("end") && bonus("2nb") < 0.0);
    }

    #[test]
    fn a_j_goes_below_the_line() {
        let font = Font::without_prices(printed(&prose_fonts()[0], 0.35, 1.0));
        let read = |print: &str, read: &str| {
            let (line, hits) = drawn(&font, print, read);
            by_shape(&line, &font, &hits, read)
        };
        assert_eq!(
            (read("naja", "naia"), read("naia", "naia")),
            ("naja".into(), "naia".into())
        );
        // The tails of others reach to the left only.
        assert_eq!((read("iyi", "iyi"), read("igi", "igi")), ("iyi".into(), "igi".into()));
    }

    #[test]
    fn letters_look_like_those_of_certain_words() {
        let font = Font::without_prices(printed(&crate::letters::fonts()[0], 0.35, 1.0));
        let words: Vec<(Line, Vec<Hit>)> = ["ten", "not", "toe"].iter().map(|t| drawn(&font, t, t)).collect();
        let seen = |count: usize| Seen {
            letters: (0..count)
                .flat_map(|k| words[k % 3].1.iter().map(move |h| (k % 3, *h)))
                .collect(),
            lines: words.iter().map(|w| w.0.clone()).collect(),
        };
        let read = |print: &str, texts: [&'static str; 2], count: usize| {
            let line = drawn(&font, print, print).0;
            let results = texts.map(|t| (0.0, 0.0, t, drawn(&font, print, t).1));
            let better = seen(count).better(&line, &font, &Known::new(), &results, |_| false);
            texts[better.unwrap_or(0)]
        };
        assert_eq!(read("wine,", ["wino,", "wine,"], 9), "wine,");
        assert_eq!(read("wino,", ["wino,", "wine,"], 9), "wino,");
        // Each letter has to occur often enough.
        assert_eq!(read("wine,", ["wino,", "wine,"], 3), "wino,");
        // A known word does not become an unknown one, and short ones have too few letters.
        assert_eq!(read("ene", ["one", "ene"], 9), "one");
        assert_eq!(read("te", ["to", "te"], 9), "to");
    }

    #[test]
    fn a_letter_unlike_its_kind_is_another_one() {
        let font = Font::without_prices(printed(&crate::letters::fonts()[0], 0.35, 1.0));
        let words: Vec<(Line, Vec<Hit>)> = ["ten", "see", "toe"].iter().map(|t| drawn(&font, t, t)).collect();
        // The first result explains a bit more.
        let read_damaged = |print: &str, texts: [&'static str; 2], count: usize, less: f32, hole: [Range<usize>; 2]| {
            let all = (0..count).flat_map(|k| words[k % 3].1.iter().map(move |h| (k % 3, *h)));
            let seen = Seen {
                letters: all.collect(),
                lines: words.iter().map(|w| w.0.clone()).collect(),
            };
            let mut line = drawn(&font, print, print).0;
            let [rows, columns] = hole;
            let holes = rows.flat_map(|y| columns.clone().map(move |x| (y, x)));
            holes.for_each(|(y, x)| line.ink[(line.baseline as usize - y) * line.width + x] = 0.0);
            let results = [(20.0, texts[0]), (20.0 - less, texts[1])];
            let results = results.map(|r| (r.0, r.0, r.1, drawn(&font, print, r.1).1));
            let better = seen.unlike(&line, &font, &Known::new(), &results, |_| false);
            texts[better.unwrap_or(0)]
        };
        let read = |print, texts, count, less| read_damaged(print, texts, count, less, [0..0, 0..0]);
        assert_eq!(read("car", ["ear", "car"], 6, 1.5), "car");
        assert_eq!(read("ear", ["ear", "car"], 6, 1.5), "ear");
        // It explains much less, or the page has too few of these letters.
        assert_eq!(read("car", ["ear", "car"], 6, 2.5), "ear");
        assert_eq!(read("car", ["ear", "car"], 2, 1.5), "ear");
        // The page has letters of the other kind, see `better`.
        assert_eq!(read("nor", ["eor", "nor"], 9, 1.5), "eor");
        // An "e" without its left side, or without a part of its bar
        for hole in [[0..12, 5..9], [5..9, 9..11]] {
            assert_eq!(read_damaged("ear", ["ear", "car"], 6, 1.5, hole), "ear");
        }
    }

    #[test]
    fn an_i_has_a_gap_below_its_dot() {
        let font = Font::without_prices(printed(&crate::letters::fonts()[0], 0.35, 1.0));
        let read = |print: &str, texts: [&'static str; 2], gain: f32| {
            let line = drawn(&font, print, print).0;
            let results =
                [(1.0, 10.0, texts[0]), (0.0, gain, texts[1])].map(|r| (r.0, r.1, r.2, drawn(&font, print, r.2).1));
            texts[without_dot(&line, &font, &Known::new(), &results).unwrap_or(0)]
        };
        assert_eq!(read("hell", ["heil", "hell"], 9.5), "hell");
        assert_eq!(read("heil", ["heil", "hell"], 9.5), "heil");
        // Much less ink, or no known word
        assert_eq!(read("hell", ["heil", "hell"], 8.5), "heil");
        assert_eq!(read("wlnd", ["wind", "wlnd"], 9.5), "wind");
    }

    #[test]
    fn stem_between_two_dots_makes_an_i() {
        let font = Font::without_prices(printed(&crate::letters::fonts()[0], 0.35, 1.0));
        let read = |print: &str| {
            let line = drawn(&font, print, print).0;
            let results = [(1.0, "ne:"), (0.0, "nei"), (0.0, "ne")].map(|(total, text)| {
                let hits = drawn(&font, print, text).1;
                (total, explained(&line, &font, &hits), text, hits)
            });
            with_stem(&results).map(|k| results[k].2)
        };
        assert_eq!((read("nei"), read("ne:")), (Some("nei"), None));
    }

    #[test]
    fn a_v_has_no_tail() {
        let tails = |font: usize, print: &str, read: &str| -> Vec<Option<char>> {
            let font = Font::without_prices(printed(&crate::letters::fonts()[font], 0.35, 1.0));
            let (line, hits) = drawn(&font, print, read);
            hits.iter().map(|h| with_stroke(&line, &font, h)).collect()
        };
        for font in [0, 3] {
            assert_eq!(tails(font, "yes", "ves"), [Some('y'), None, None]);
            assert_eq!(tails(font, "vivo", "vivo"), [None; 4]);
            // The bar of an "e"
            assert_eq!(tails(font, "neon", "noon"), [None, Some('e'), None, None]);
            assert_eq!(tails(font, "noon", "noon"), [None; 4]);
        }
        // Without serifs, a "g" is a "u" with a tail.
        const SANS: usize = 4;
        assert_eq!(tails(SANS, "gun", "uun"), [Some('g'), None, None]);
    }

    #[test]
    fn a_word_that_is_ruled_out_raises_no_doubt() {
        let left = |other: usize| {
            let result = |total: f32, text: &'static str| (total, 1.0, text, Vec::new());
            let mut results = vec![
                result(9.0, "yen"),
                result(8.0, "yea"),
                result(4.0, "yes"),
                result(3.0, "you"),
            ];
            replace_first(&mut results, other, 0.5);
            results.iter().map(|r| (r.0, r.2)).collect::<Vec<_>>()
        };
        assert_eq!(left(1), [(9.5, "yea"), (4.0, "yes"), (3.0, "you")]);
        assert_eq!(left(3), [(9.5, "you"), (8.0, "yea"), (4.0, "yes")]);
    }

    #[test]
    fn closed_letters_are_told_from_open_ones() {
        let font = Font::without_prices(printed(&crate::letters::fonts()[0], 0.35, 1.0));
        let read = |print: &str, texts: [&'static str; 2], gain: f32| {
            let mut line = drawn(&font, print, print).0;
            // Dark print
            line.ink.iter_mut().for_each(|v| *v *= 3.0);
            let results =
                [(1.0, 10.0, texts[0]), (0.0, gain, texts[1])].map(|r| (r.0, r.1, r.2, drawn(&font, print, r.2).1));
            texts[better_closed(&line, &font, &Known::new(), &results).unwrap_or(0)]
        };
        assert_eq!(read("Gax", ["Oax", "Gax"], 9.0), "Gax");
        assert_eq!(read("Oax", ["Gax", "Oax"], 9.0), "Oax");
        assert_eq!(read("Oax", ["Oax", "Gax"], 9.0), "Oax");
        assert_eq!(read("Gax", ["Oax", "Gax"], 5.0), "Oax");
        // An "n" is never closed, but an "a" can be broken.
        assert_eq!(read("yax", ["ynx", "yax"], 9.0), "yax");
        assert_eq!(read("ynx", ["ynx", "yax"], 9.0), "ynx");
        assert_eq!(read("ynx", ["yax", "ynx"], 9.0), "yax");
        // Between known words, the ink decides, and none becomes an unknown one.
        assert_eq!(read("be", ["he", "be"], 10.5), "be");
        assert_eq!(read("be", ["he", "be"], 9.5), "he");
        assert_eq!(read("Gone", ["One", "Gne"], 10.5), "One");
        // But no "B" is open twice.
        assert_eq!(read("Ein", ["Bin", "Ein"], 9.0), "Ein");
        assert_eq!(read("Bin", ["Bin", "Ein"], 9.0), "Bin");
        // The white in an "e" is closed above its middle, and a broken one proves nothing.
        assert_eq!(read("eins", ["cins", "eins"], 9.0), "eins");
        assert_eq!(read("cins", ["cins", "eins"], 9.0), "cins");
        assert_eq!(read("oins", ["cins", "eins"], 9.0), "cins");
        assert_eq!(read("cins", ["eins", "cins"], 9.0), "eins");
    }

    #[test]
    fn clear_print_beats_less_common_words() {
        let known = Known::new();
        let bonus = |text: &str, part: bool| known.bonus(text, (part, false));
        // "the", and "ther" as in "fa-ther" with and without its hyphen
        assert_eq!(bonus("the", false), Known::BONUS);
        assert_eq!(bonus("ther", true), Known::BONUS);
        assert_eq!(bonus("ther", false), Known::ENDING);
        // "hap-py" without its hyphen
        assert_eq!(bonus("hap", false), Known::BEGINNING);
        // Less common words only decide between letters that look nearly alike.
        let rare = known.all.iter().filter(|(_, kind)| !kind.common);
        assert!(rare.clone().count() > 1000);
        assert!(rare.map(|(text, _)| bonus(text, false)).all(|b| b <= Known::VOCABULARY));
        assert!(bonus("xqz", false) < 0.0);
    }

    #[test]
    fn lines_are_no_periods() {
        let known = Known::new();
        let bonus = |text: &str| known.bonus(text, (false, false));
        assert!(bonus("day.") > bonus("day") && bonus("day") > bonus("day..") && bonus("day..") > bonus("day..."));
    }

    #[test]
    fn words_of_the_language_of_the_page_are_more_likely() {
        let mut known = Known::new();
        assert_eq!(known.bonus("led", (false, false)), Known::BONUS);
        let page = |known: &mut Known, text: &str| {
            known.find_languages(text.split(' '));
            known.page
        };
        // Too few words, German, and both
        assert_eq!(page(&mut known, "nicht wenn"), 0);
        assert_eq!(page(&mut known, "nicht wenn auch der Mond und das Herz ist"), 1);
        assert_eq!(known.bonus("led", (false, false)), Known::PART);
        assert_eq!(known.bonus("Lied", (false, false)), Known::BONUS);
        assert_eq!(
            page(&mut known, "nicht wenn auch und ist when night should they would"),
            3
        );
        assert_eq!(known.bonus("led", (false, false)), Known::BONUS);
    }

    #[test]
    fn known_words_whose_letters_fit_are_rather_certain() {
        let sure = |known: bool, worst: f32| {
            let evidence = Evidence {
                margin: 0.5,
                own: -2.0,
                known,
                worst,
                echo: false,
            };
            evidence.probability(0.7)
        };
        assert!(sure(true, 0.86) > 0.3 && sure(true, 0.75) < 0.3 && sure(false, 0.86) < 0.3);
    }

    #[test]
    fn only_fonts_that_are_about_equally_good_are_compared() {
        let kept = |scores: &[f32]| -> Vec<f32> {
            let one = |(f, &score): (usize, &f32)| (score, (f, 1.0, 0.7, 1.3, 20.0));
            let close = close_ones(scores.iter().enumerate().map(one).collect());
            close.iter().map(|c| c.0).collect()
        };
        // The first one stays unless another one is clearly better.
        assert_eq!(kept(&[5.0, 4.0, 5.1, 4.9]), [5.0, 5.1, 4.9]);
        assert_eq!(kept(&[5.0, 4.0, 5.4, 5.2]), [5.4, 5.2]);
    }

    #[test]
    fn syllables_of_known_words_follow_one_another() {
        let known = Known::new();
        let pair = |a: &str, b: &str| known.pairs.contains(&(a.to_string(), b.to_string()));
        assert!(pair("lu", "ia") && pair("weih", "nacht"));
        // The other way round, and across two words
        assert!(!pair("ia", "lu") && !pair("the", "night"));
        // Unknown ones, of which only the first one can have a capital
        let last = |t: &str| known.bonus(t, (true, true));
        assert!(last("Tolth") < last("folth") && last("TOLTH") == last("folth"));
        assert!(known.bonus("Tolth", (true, false)) == last("folth"));
        // No colon stands within a word.
        assert!(known.bonus("Lo:", (true, false)) < known.bonus("Lo", (true, false)));
        assert_eq!(known.bonus("Lo:", (false, false)), known.bonus("Lo!", (false, false)));
        // An apostrophe stands for the vowel.
        assert!(pair("ev", "’ry") && !pair("ev", "’ty"));
        assert_eq!(known.bonus("’ry", (true, false)), Known::BONUS);
    }

    #[test]
    fn syllables_repeat_on_the_page() {
        let texts = ["voi", "ces", "vol"].map(String::from);
        let [first, second, other] = &texts;
        let words = [(0, first, second), (2, first, second), (4, other, second)];
        // Not because of itself
        assert!(repeated(&words, 0, "voi", "ces") && !repeated(&words, 4, "vol", "ces"));
        assert!(repeated(&words, 4, "voi", "ces") && !repeated(&words, 4, "ces", "voi"));
    }

    #[test]
    fn nothing_follows_a_comma() {
        assert_eq!(["day,,", "day,.", "day,;"].map(up_to_comma), ["day,"; 3]);
        assert_eq!(
            ["day,", "day...", "day,”"].map(up_to_comma),
            ["day,", "day...", "day,”"]
        );
    }

    #[test]
    fn german_nouns_have_a_capital() {
        let known = Known::new();
        assert!(known.bonus("Nacht", (false, false)) > known.bonus("nacht", (false, false)));
        assert_eq!(known.bonus("Mund", (false, false)), Known::BONUS);
        assert_eq!(known.bonus("mund", (false, false)), Known::PART);
        // A word that begins with an "I" has no "l" there.
        assert!(known.bonus("In", (false, false)) > known.bonus("in", (false, false)));
        // No word ends with "him" after another syllable, but "him-self" begins with it.
        assert!(known.bonus("him", (true, true)) < known.bonus("him", (true, false)));
        assert_eq!(known.bonus("him", (false, false)), Known::BONUS);
        // As in "Weih-nacht"
        assert_eq!(known.bonus("nacht", (true, false)), Known::BONUS);
    }

    #[test]
    fn words_of_titles_are_known_in_capitals() {
        let (words, sung) = (Known::prose(), Known::new());
        let place = (false, false);
        assert!(words.bonus("NIGHT!", place) > words.bonus("NIOHT!", place) + 2.0);
        assert!(words.contains("NIGHT") && !words.contains("NIgHT") && !words.contains("IN"));
        assert!(sung.contains("Night") && !sung.contains("NIGHT"));
    }

    #[test]
    fn known_words_can_look_like_unknown_ones() {
        let known = Known::new();
        assert!(look_alikes("seern", false, &known).contains(&"seem".to_string()));
        assert!(look_alikes("Ghrist", false, &known).contains(&"Christ".to_string()));
        assert!(look_alikes("konirnst", false, &known).contains(&"kommst".to_string()));
        assert!(look_alikes("seem", false, &known).is_empty());
        // "an-dern" has a hyphen.
        assert_eq!(look_alikes("dern", false, &known), ["dem"]);
        assert!(look_alikes("dern", true, &known).is_empty());
    }

    #[test]
    fn another_font_has_to_explain_more_ink_and_more_words() {
        assert!(is_better((0.7, 0.72), (0.65, 0.7)));
        assert!(!is_better((0.7, 0.68), (0.65, 0.7)));
        // Many more known words, or a few
        assert!(is_better((0.64, 0.9), (0.65, 0.65)) && !is_better((0.64, 0.75), (0.65, 0.65)));
    }

    #[test]
    fn a_mark_like_an_apostrophe_speaks_for_shortened_words() {
        let known = Known::new();
        assert!(known.is_shortened("I’m") && known.is_shortened("don’t,"));
        assert!(!known.is_shortened("Fin") && !known.is_shortened("F’n"));
        // Part of "beau-ty’s"
        assert!(known.contains("y’s") && !known.is_shortened("y’s"));
    }

    #[test]
    fn a_forgotten_apostrophe_makes_no_other_word() {
        let known = Known::new();
        assert!(is_same("dont,", "don’t", &known) && is_same("llark", "Hark", &known));
        assert!(!is_same("done", "don’t", &known) && !is_same("xqz", "xq’z", &known));
    }

    #[test]
    fn known_words_that_look_the_same_can_differ() {
        let voter = |weight: f32, verse: bool| Voter {
            chunk: 0,
            weight,
            aligned: false,
            verse,
        };
        let known = Known::new();
        let differ = |v: Voter, a: &str, b: &str| can_differ(&v, [a, b], &known);
        assert!(differ(voter(1.0, false), "now,", "how"));
        assert!(!differ(voter(1.0, false), "nqx", "how"));
        assert!(differ(voter(1.0, true), "nqx", "how") && differ(voter(0.5, false), "nqx", "how"));
    }
}

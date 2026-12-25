//! Printed words that tell how to play, such as "Allegro", "poco rit." or "cresc.": the paper above and below the staves
//! is compared with the usual terms. Other words are left out, because a wrong one is worse than a missing one.

use crate::barlines::{Barline, measure_index};
use crate::letters::{Fits, Font, Hit, Letter, Texts, fonts, printed, read, read_as};
use crate::margin::{Blob, Margin};
use crate::recognize::Page;
use crate::staff::Staff;
use crate::symbols::CleanStaff;
use crate::words::{Size, Words, cut, slanted};
use image::GrayImage;
use serde::{Deserialize, Serialize};

/// Words for the musicians, with the center and half the size of their box on the page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Direction {
    /// The staff that is closest.
    pub staff: usize,
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub half_width: f32,
    pub half_height: f32,
    pub score: f32,
    /// Set by hand, see [`crate::corrections`].
    pub manual: bool,
}

impl Direction {
    /// Number of the measure in which it begins. That is where it is valid.
    pub fn measure(&self, staves: &[Staff], barlines: &[Barline]) -> usize {
        measure_index(barlines, self.staff, self.start(staves))
    }

    /// Middle of its first letter
    pub(crate) fn start(&self, staves: &[Staff]) -> f32 {
        let letter = 0.5 * staves[self.staff].spacing_at(self.x);
        self.x - self.half_width + letter.min(self.half_width)
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        (x - self.x).abs() <= self.half_width && (y - self.y).abs() <= self.half_height
    }
}

/// Terms that can stand alone, also with a capital
const TERMS: &str = "allegro allegretto andante andantino adagio larghetto largo lento grave moderato presto prestissimo \
    vivace vivo maestoso giocoso grazioso cantabile dolce espressivo espress. espr. legato leggiero leggero marcato marc. \
    sostenuto sost. staccato stacc. tenuto semplice simile sim. sempre cresc. cres. crescendo decresc. decrescendo dim. \
    diminuendo morendo calando smorzando allargando rit. riten. ritard. ritardando ritenuto rall. rallentando accel. \
    accelerando stringendo tutti unis. div. gliss. pizz. arco ped. slowly calm fade langsam ruhig bewegt lebhaft";
/// Those that only stand beside another one
const SMALL: &str = "a poco molto meno mosso piu assai non troppo ma con moto brio senza sotto voce mezza primo e in \
    gradual subito zart sehr nicht to nothing tempo";
/// Words that often stand together. Each of them makes the other one more likely.
const PAIRS: &str = "sotto voce|mezza voce|a tempo|tempo primo|molto rit.|poco rit.|senza rit.|un poco|poco a|a poco|\
    gradual cresc.|sempre cresc.|sempre dim.|poco cresc.|molto cresc.|con moto|con brio|piu mosso|meno mosso|\
    non troppo|ma non|andante maestoso|to nothing";

/// Letters of one font that the terms need, and the terms as a tree
struct Print {
    font: Font,
    terms: Texts,
    comma: Option<usize>,
}

impl Print {
    fn new(letters: &[Letter], terms: &[String]) -> Print {
        const EDGE: f32 = 0.35;
        const BOLD: f32 = 1.2;
        let used = |l: &&Letter| l.char.is_ascii_alphabetic() || ".,".contains(l.char);
        let letters: Vec<Letter> = letters.iter().filter(used).cloned().collect();
        let place = |c: char| letters.iter().position(|l| l.char == c);
        let all = terms.iter().filter_map(|t| t.chars().map(place).collect()).collect();
        Print {
            terms: Texts::new(all),
            comma: place(','),
            font: Font::without_prices(printed(&letters, EDGE, BOLD)),
        }
    }

    fn text(&self, hits: &[Hit]) -> String {
        hits.iter().map(|h| self.font.letters[h.letter].char).collect()
    }
}

/// What a word looks like.
#[derive(Clone, Debug)]
struct Reading {
    text: String,
    /// Share of the ink that its letters explain
    score: f32,
    /// The same for the second best term, and for the best row of any letters
    other: f32,
    free: f32,
    print: usize,
    size: Size,
}

impl Reading {
    fn plain(&self) -> String {
        self.text.trim_end_matches(',').to_lowercase()
    }

    /// Share of what any letters explain
    fn share(&self) -> f32 {
        self.score / self.free.max(0.01)
    }

    fn quality(&self) -> f32 {
        self.score * self.share().min(1.0).powi(2)
    }

    /// Another word is explained better by other letters, and one that is hardly explained can be anything.
    fn is_clear(&self) -> bool {
        // Anything is explained by one letter.
        let least = if self.plain().chars().count() == 1 { 0.4 } else { 0.24 };
        self.score >= least && self.share() >= 0.88 && self.other <= 0.88 * self.score
    }

    /// The same for words that are expected, because they stand between others or in the other staves as well
    fn is_likely(&self) -> bool {
        self.score >= 0.2 && self.share() >= 0.72 && self.other <= 0.97 * self.score
    }

    fn is_small(&self) -> bool {
        let text = self.plain();
        SMALL.split_whitespace().any(|t| t == text)
    }

    /// Do the two words often stand together?
    fn goes_before(&self, next: &Reading) -> bool {
        let both = format!("{} {}", self.plain(), next.plain());
        PAIRS.split('|').any(|p| p == both)
    }
}

struct Reader {
    prints: Vec<Print>,
}

impl Reader {
    fn new() -> Reader {
        let capital = |t: &str| {
            let mut out = t.to_string();
            out[..1].make_ascii_uppercase();
            out
        };
        let all = TERMS.split_whitespace().chain(SMALL.split_whitespace());
        let terms: Vec<String> = all.flat_map(|t| [t.to_string(), capital(t)]).collect();
        let fonts = fonts();
        // Such words are often slanted.
        let slant = |a: f32| {
            fonts
                .iter()
                .map(move |f| f.iter().map(|l| slanted(l, a)).collect::<Vec<Letter>>())
        };
        let prints = [0.0, 0.2].into_iter().flat_map(slant);
        Reader {
            prints: prints.map(|l| Print::new(&l, &terms)).collect(),
        }
    }

    fn read(&self, m: &Margin, words: &Words) -> Option<Reading> {
        /// These are tried first. If they explain nearly nothing, neither do the others.
        const COMMON: [usize; 4] = [1, 3, 9, 11];
        const HOPELESS: f32 = 0.2;
        const HOPELESS_SHARE: f32 = 0.48;
        /// So many fonts are compared more exactly.
        const PRINTS: usize = 3;
        /// Height of the highest letter compared with an `x`: words like "senza", with a `t`, with a tall letter, and with
        /// one that reaches below the line as well
        const SIZES: [f32; 5] = [1.0, 1.25, 1.45, 1.65, 1.95];
        let words = &words.clone().straight();
        let usual = |capital: f32| Size {
            capital,
            wide: 1.0,
            raised: 0.0,
        };
        let mut first = self.best(m, words, &SIZES.map(usual), |f| COMMON.contains(&f))?;
        first.free = self.free(m, words, &first);
        if first.score < HOPELESS || first.share() < HOPELESS_SHARE {
            return None;
        }
        let mut found = self.all(m, words, &[first.size], |_| true);
        found.push(first);
        found.sort_by(|a, b| b.score.total_cmp(&a.score));
        let text = found[0].plain();
        // The font of the page is hardly one of these. In a wrong one, the term is less certain.
        let mut prints: Vec<Reading> = Vec::new();
        for r in found.into_iter().filter(|r| r.plain() == text) {
            if prints.len() < PRINTS && prints.iter().all(|p| p.print != r.print) {
                prints.push(r);
            }
        }
        let better = |a: &Reading, b: &Reading| a.quality().total_cmp(&b.quality());
        prints.iter().filter_map(|p| self.refined(m, words, p)).max_by(better)
    }

    /// The same print in nearly the same size
    fn refined(&self, m: &Margin, words: &Words, first: &Reading) -> Option<Reading> {
        /// Changes the size by so much.
        type Step = (f32, fn(&mut Size, f32));
        let mut size = first.size;
        let mut best = None;
        let steps: [Step; 3] = [
            (0.08, |s, d| s.capital += d),
            (0.08, |s, d| s.wide += d),
            (0.7, |s, d| s.raised += d),
        ];
        for (step, change) in steps {
            let near = [-step, 0.0, step].map(|d| {
                let mut near = size;
                change(&mut near, d);
                near
            });
            let found = self.best(m, words, &near, |f| f == first.print)?;
            size = found.size;
            best = Some(found);
        }
        let mut best = best?;
        best.free = self.free(m, words, &best);
        Some(best)
    }

    /// Share of the ink that any letters explain
    fn free(&self, m: &Margin, words: &Words, r: &Reading) -> f32 {
        let font = &self.prints[r.print].font;
        let mut line = cut(m, words, r.size);
        line.sharpen();
        read(&line, font, &Fits::new(&line, font, 0)).0 / line.energy().max(1.0)
    }

    /// The best reading, compared with the best other term
    fn best(&self, m: &Margin, words: &Words, sizes: &[Size], prints: impl Fn(usize) -> bool) -> Option<Reading> {
        let mut found = self.all(m, words, sizes, prints);
        found.sort_by(|a, b| b.score.total_cmp(&a.score));
        let own = found.first()?.plain();
        // An l is as high as an L. Headings begin with a capital.
        let capital = |r: &Reading| r.text.starts_with(char::is_uppercase);
        let least = 0.97 * found[0].score;
        let first = found
            .iter()
            .position(|r| r.score >= least && r.plain() == own && capital(r));
        let other = found.iter().find(|r| r.plain() != own).map_or(0.0, |r| r.score);
        let mut best = found.swap_remove(first.unwrap_or(0));
        best.other = other;
        Some(best)
    }

    fn all(&self, m: &Margin, words: &Words, sizes: &[Size], prints: impl Fn(usize) -> bool) -> Vec<Reading> {
        let mut found: Vec<Reading> = Vec::new();
        for &size in sizes {
            let mut line = cut(m, words, size);
            line.sharpen();
            let energy = line.energy().max(1.0);
            for (k, p) in self.prints.iter().enumerate().filter(|p| prints(p.0)) {
                let fits = Fits::new(&line, &p.font, 0);
                let least = 0.1 * energy;
                for (gain, hits) in read_as(&line, &p.font, &fits, &p.terms, p.comma, 3, least) {
                    found.push(Reading {
                        text: p.text(&hits),
                        score: gain / energy,
                        other: 0.0,
                        free: 0.0,
                        print: k,
                        size,
                    });
                }
            }
        }
        found
    }
}

/// The words on the paper around the staves. `page`: everything else that was found there
pub(crate) fn detect_directions(level: &GrayImage, views: &[CleanStaff], page: &Page) -> Vec<Direction> {
    // Handwriting has no fixed shapes.
    if views.is_empty() || views.iter().any(|v| v.written) {
        return Vec::new();
    }
    let systems = &page.systems;
    let mut margins: Vec<Margin> = (0..views.len())
        .filter_map(|i| Margin::above(level, views, i))
        .collect();
    // The next staff is usually so close that all of the paper between them is above it.
    let covers = |i: usize| margins.iter().any(|m| m.staff == i + 1 && !m.is_cut);
    let last = systems.iter().map(|s| s.staves.end - 1).filter(|&i| !covers(i));
    let below: Vec<(usize, Margin)> = last
        .filter_map(|i| Some((i + 1, Margin::below(level, views, i)?)))
        .collect();
    let above: Vec<(usize, Margin)> = margins.drain(..).map(|m| (m.staff, m)).collect();
    let reader = Reader::new();
    let margins: Vec<&(usize, Margin)> = above.iter().chain(&below).collect();
    let mut found: Vec<TextLine> = Vec::new();
    for (k, (lower, m)) in margins.iter().enumerate() {
        let s = m.spacing;
        let blobs = m.blobs().into_iter().filter(|b| {
            let (x, y) = m.to_page(views, (b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0);
            let size = b.height().max(b.width());
            b.height() < 3.0 * s && b.width() < 8.0 * s && size > 0.12 * s && !is_known(page, x, y)
        });
        let system = systems.iter().position(|y| y.staves.contains(lower));
        for line in lines(&blobs.collect::<Vec<_>>(), s) {
            found.push(TextLine {
                margin: k,
                system: system.unwrap_or(systems.len()),
                parts: parts(&reader, m, &line),
            });
        }
    }
    // In a choir, all voices have the same words at the same place.
    let clear: Vec<(usize, usize, String, f32)> = found
        .iter()
        .flat_map(|l| l.parts.iter().map(move |p| (l, p)))
        .filter(|(_, p)| p.clear)
        .filter_map(|(l, p)| Some((l.system, l.margin, p.reading.as_ref()?.plain(), p.words.all.x0 as f32)))
        .collect();
    for l in &mut found {
        let s = margins[l.margin].1.spacing;
        for p in l.parts.iter_mut().filter(|p| !p.clear) {
            let same = |r: &Reading| {
                clear.iter().any(|(system, margin, text, x)| {
                    let near = (x - p.words.all.x0 as f32).abs() < 1.5 * s;
                    *system == l.system && *margin != l.margin && near && *text == r.plain()
                })
            };
            p.clear = p.reading.as_ref().is_some_and(|r| r.is_likely() && same(r));
        }
        let pair = |a: &Part, b: &Part| match (&a.reading, &b.reading) {
            (Some(a), Some(b)) => a.goes_before(b),
            _ => false,
        };
        for k in 0..l.parts.len() {
            let before = k > 0 && l.parts[k - 1].clear;
            let after = l.parts.get(k + 1).is_some_and(|p| p.clear);
            let expected = before && after
                || before && pair(&l.parts[k - 1], &l.parts[k])
                || after && pair(&l.parts[k], &l.parts[k + 1]);
            if expected {
                l.parts[k].clear |= l.parts[k].reading.as_ref().is_some_and(Reading::is_likely);
            }
        }
    }
    let mut out: Vec<Direction> = Vec::new();
    for l in &found {
        // `lower`: the staff below this paper
        let (lower, m) = margins[l.margin];
        for (text, all, score) in phrases(l, m.spacing) {
            let (x0, y0) = m.to_page(views, all.x0 as f32, all.y0 as f32);
            let (x1, y1) = m.to_page(views, all.x1 as f32, all.y1 as f32);
            let (x, y) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
            let distance = |i: usize, t: f32| {
                let staff = &views[i].staff;
                (y - staff.y_at(t, x)).abs() / staff.spacing_at(x)
            };
            let from_top = (*lower < views.len()).then(|| distance(*lower, -2.0));
            let from_bottom = lower.checked_sub(1).map(|i| distance(i, 2.0));
            let is_below = match (from_bottom, from_top) {
                (Some(a), Some(b)) => a < b,
                (_, b) => b.is_none(),
            };
            let new = Direction {
                staff: if is_below { lower - 1 } else { *lower },
                text,
                x,
                y,
                half_width: (x1 - x0) / 2.0,
                half_height: (y1 - y0) / 2.0,
                score,
                manual: false,
            };
            // It was also seen from the other staff.
            match out.iter_mut().find(|o| o.contains(x, y) || new.contains(o.x, o.y)) {
                Some(o) if o.text.len() < new.text.len() => *o = new,
                Some(_) => {}
                None => out.push(new),
            }
        }
    }
    out.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.x.total_cmp(&b.x)));
    out
}

/// Line of text on the paper of a margin
struct TextLine {
    margin: usize,
    system: usize,
    parts: Vec<Part>,
}

struct Part {
    words: Words,
    reading: Option<Reading>,
    /// Is it one of the terms?
    clear: bool,
}

/// Does the ink at this place belong to something else?
fn is_known(page: &Page, x: f32, y: f32) -> bool {
    let within = |u: f32, v: f32, w: f32, h: f32| (x - u).abs() < w && (y - v).abs() < h;
    let on_head = |h: &crate::heads::NoteHead| {
        let s = page.staves[h.staff].spacing_at(h.x);
        h.stem.is_some() && within(h.x, h.y, 0.7 * s, 0.6 * s)
    };
    let mut syllables = page.lyrics.iter().filter(|l| l.is_certain());
    syllables.any(|l| within(l.x, l.y, l.half_width + 1.0, 1.6 * l.half_height))
        || page.chords.iter().any(|c| c.contains(x, y))
        || page.jumps.iter().any(|j| j.contains(x, y))
        || page.dynamics.iter().any(|d| d.contains(x, y))
        || page.heads.iter().any(on_head)
}

/// Reads the words of a line.
fn parts(reader: &Reader, m: &Margin, line: &[Words]) -> Vec<Part> {
    const LETTERS: usize = 24;
    let s = m.spacing;
    let fits = |w: &Words| {
        let (width, height) = (w.all.width() / s, w.height() / s);
        (1.2..18.0).contains(&width) && (0.55..3.0).contains(&height) && w.letters.len() < LETTERS
    };
    // Headings are larger.
    let small = |w: &Words, r: &Reading| (0.6..1.4).contains(&(w.height() / s / r.size.capital));
    let read = |w: &Words| reader.read(m, w).filter(|r| small(w, r));
    let new = |words: Words, reading: Option<Reading>| Part {
        clear: reading.as_ref().is_some_and(Reading::is_clear),
        words,
        reading,
    };
    // Words can stand so close together that they look like one.
    let mut out: Vec<Part> = Vec::new();
    for w in line {
        let own = if fits(w) { read(w) } else { None };
        // The "a" can be close to the "tempo".
        let whole = own.as_ref().is_some_and(|r| r.is_clear() && r.plain() != "tempo");
        if whole || !fits(w) {
            out.push(new(w.clone(), own));
            continue;
        }
        // A line with several others is a sentence or a name.
        if out.iter().all(|p| !p.clear) && out.iter().filter(|p| p.words.all.width() > 1.2 * s).count() >= 3 {
            break;
        }
        let split = halves(w, s).into_iter().find_map(|(a, b)| {
            let clear = |w: &Words| read(w).filter(Reading::is_clear);
            let (first, second) = (clear(&a)?, clear(&b)?);
            first
                .goes_before(&second)
                .then(|| [new(a, Some(first)), new(b, Some(second))])
        });
        match split {
            Some(both) => out.extend(both),
            None => out.push(new(w.clone(), own)),
        }
    }
    // Or a letter stands so far from the others that it looks like two.
    let mut k = 1;
    while k < out.len() {
        let (a, b) = (&out[k - 1], &out[k]);
        let narrow = a.words.all.width().min(b.words.all.width()) < 3.0 * s;
        let near = narrow && (b.words.all.x0 as f32 - a.words.all.x1 as f32) < 0.7 * s;
        let letters: Vec<Blob> = a.words.letters.iter().chain(&b.words.letters).copied().collect();
        let both = Words::new(&letters).filter(|w| near && !(a.clear && b.clear) && fits(w));
        let joined = both.and_then(|w| Some((read(&w).filter(Reading::is_clear)?, w)));
        let quality = |p: &Part| p.reading.as_ref().filter(|_| p.clear).map_or(0.0, Reading::quality);
        match joined.filter(|(r, _)| r.quality() > 0.9 * quality(a).max(quality(b))) {
            Some((reading, words)) => {
                out[k - 1] = new(words, Some(reading));
                out.remove(k);
            }
            None => k += 1,
        }
    }
    // The "a" of "a tempo"
    for k in 1..out.len() {
        let after = out[k].clear && out[k].reading.as_ref().is_some_and(|r| r.plain() == "tempo");
        if after && out[k - 1].reading.is_none() && out[k - 1].words.height() > 0.55 * s {
            let words = out[k - 1].words.clone();
            let reading = read(&words);
            out[k - 1] = new(words, reading);
        }
    }
    out
}

impl Part {
    /// Is it a term that can stand alone?
    fn is_strong(&self) -> bool {
        self.clear && !self.reading.as_ref().is_some_and(Reading::is_small)
    }
}

/// Terms beside each other, with the box around them and their score
fn phrases(line: &TextLine, s: f32) -> Vec<(String, Blob, f32)> {
    let parts = &line.parts;
    let mut out = Vec::new();
    let mut k = 0;
    while k < parts.len() {
        let end = k + parts[k..].iter().take_while(|p| p.clear).count();
        let run = &parts[k..end];
        let readings: Vec<&Reading> = run.iter().filter_map(|p| p.reading.as_ref()).collect();
        let text: Vec<&str> = readings.iter().map(|r| r.text.as_str()).collect();
        // Beside other words, it is more likely part of a sentence. Only the speed often stands behind it.
        let is_word = |p: &&Part| {
            let w = &p.words;
            !p.clear && w.letters.len() > 1 && w.all.width() > 1.2 * s && w.height() > 0.6 * s
        };
        let sure = readings
            .iter()
            .any(|r| r.score > 0.5 && r.share() > 0.95 && !r.is_small());
        let heading = text.first().is_some_and(|t| t.starts_with(char::is_uppercase));
        let most = match (sure, heading) {
            (false, _) => 0,
            (true, false) => 1,
            (true, true) => 2,
        };
        let before = parts[..k].iter().filter(is_word).count();
        // A note among the words stands for the speed.
        let after = parts[end..].iter().take_while(|p| p.words.height() < 2.2 * s);
        let others = before + after.filter(is_word).count();
        // Without the word between them, two terms can have another meaning.
        let gap = |from: usize| parts[from..].iter().position(|p| p.clear);
        let incomplete = gap(end).is_some_and(|n| parts[end..end + n].iter().any(|p| is_word(&p)))
            || k > 0 && parts[k - 1..k].iter().any(|p| is_word(&p)) && parts[..k].iter().any(|p| p.clear);
        // Two small words can make a term, such as "a tempo", but not "a poco".
        let long = |a: &Reading, b: &Reading| a.text.len() + b.text.len() > 6 || b.plain() == "tempo";
        let known = readings.windows(2).any(|r| r[0].goes_before(r[1]) && long(r[0], r[1]));
        if (known || run.iter().any(Part::is_strong)) && others <= most && before <= sure as usize && !incomplete {
            let all = run.iter().map(|p| p.words.all).reduce(Blob::with).expect("not empty");
            // The fonts here have no ù.
            let text = text.join(" ").replace("piu", "più");
            let score = readings.iter().map(|r| r.score).fold(1.0, f32::min);
            out.push((text.trim_end_matches(',').to_string(), all, score));
        }
        k = end.max(k + 1);
    }
    out
}

/// A word divided at one of its largest gaps
fn halves(w: &Words, s: f32) -> Vec<(Words, Words)> {
    const MIN_GAP: f32 = 0.12;
    let mut gaps: Vec<(f32, usize)> = Vec::new();
    let mut end = 0;
    for (k, b) in w.letters.iter().enumerate() {
        if k > 0 && b.x0 as f32 - end as f32 > MIN_GAP * s {
            gaps.push((b.x0 as f32 - end as f32, k));
        }
        end = end.max(b.x1);
    }
    gaps.sort_by(|a, b| b.0.total_cmp(&a.0));
    let split = |&(_, k): &(f32, usize)| Some((Words::new(&w.letters[..k])?, Words::new(&w.letters[k..])?));
    gaps.iter().take(2).filter_map(split).collect()
}

/// Words side by side in lines of text
fn lines(blobs: &[Blob], s: f32) -> Vec<Vec<Words>> {
    /// Largest gap between two words, and between two letters
    const WORDS: f32 = 1.5;
    const LETTERS: f32 = 0.32;
    /// Dots are smaller, and that of an i is at most so far above the letters.
    const DOT: f32 = 0.5;
    const ABOVE: f32 = 0.7;
    let (dots, letters): (Vec<Blob>, Vec<Blob>) = blobs.iter().partition(|b| b.height().max(b.width()) < DOT * s);
    let mut open: Vec<Vec<Blob>> = Vec::new();
    for b in letters {
        // How much of it is beside the line?
        let beside = |o: &Vec<Blob>| {
            let last = o.iter().rev().take(4).copied().reduce(Blob::with).expect("not empty");
            let end = o.iter().map(|l| l.x1).max().unwrap_or(0);
            let both = last.y1.min(b.y1) as f32 - last.y0.max(b.y0) as f32;
            let near = (b.x0 as f32) < end as f32 + WORDS * s && last.with(b).height() < 3.0 * s;
            (near && both > 0.5 * b.height().min(last.height())).then_some(both)
        };
        let lines = open.iter_mut().filter_map(|o| Some((beside(o)?, o)));
        match lines.max_by(|a, b| a.0.total_cmp(&b.0)) {
            Some((_, o)) => o.push(b),
            None => open.push(vec![b]),
        }
    }
    for d in dots {
        let near = |o: &&mut Vec<Blob>| {
            let all = o.iter().copied().reduce(Blob::with).expect("not empty");
            let (x, y) = ((d.x0 + d.x1) as f32 / 2.0, (d.y0 + d.y1) as f32 / 2.0);
            let within = x > all.x0 as f32 && x < all.x1 as f32 + LETTERS * s + d.width();
            within && y > all.y0 as f32 - ABOVE * s && y < all.y1 as f32
        };
        if let Some(o) = open.iter_mut().find(near) {
            o.push(d);
        }
    }
    open.iter_mut().for_each(|o| o.sort_by_key(|b| b.x0));
    let words = |line: Vec<Blob>| {
        let mut out: Vec<Vec<Blob>> = Vec::new();
        let mut end = 0;
        for b in line {
            match out.last_mut() {
                Some(w) if (b.x0 as f32) < end as f32 + LETTERS * s => w.push(b),
                _ => out.push(vec![b]),
            }
            end = end.max(b.x1);
        }
        out.iter().filter_map(|w| Words::new(w)).collect()
    };
    open.into_iter().map(words).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Prints a line of text at a staff spacing as large as an `x`, and reads it.
    fn read_line(font: usize, text: &str) -> Vec<String> {
        const SPACING: usize = 12;
        const BASELINE: i32 = 30;
        let (width, height) = (1200, 42);
        let mut ink = vec![0.0f32; width * height];
        let letters = &fonts()[font];
        let mut x = 6;
        for c in text.chars() {
            let Some(l) = letters.iter().find(|l| l.char == c) else {
                x += SPACING / 2;
                continue;
            };
            for (i, v) in l.ink.iter().enumerate() {
                let y = BASELINE - l.top + (i / l.width) as i32;
                ink[y as usize * width + x + i % l.width] = *v;
            }
            x += l.width + 1;
        }
        let m = Margin {
            staff: 0,
            top: 0.0,
            width,
            height,
            ink,
            spacing: SPACING as f32,
            is_cut: false,
        };
        let reader = Reader::new();
        let lines = lines(&m.blobs(), m.spacing);
        let read = lines.iter().flat_map(|l| {
            let line = TextLine {
                margin: 0,
                system: 0,
                parts: parts(&reader, &m, l),
            };
            phrases(&line, m.spacing)
        });
        read.map(|(text, ..)| text).collect()
    }

    #[test]
    fn reads_terms() {
        for font in [2, 3, 5] {
            for text in [
                "Allegro",
                "dim. senza rit.",
                "a tempo",
                "sempre cresc.",
                "Andante maestoso",
            ] {
                assert_eq!(read_line(font, text), [text], "font {font}");
            }
        }
    }

    #[test]
    fn leaves_out_other_words() {
        for text in [
            "dinner",
            "Reeds",
            "tender",
            "come",
            "in",
            "old man river",
            "to sing in tempo that day",
        ] {
            assert_eq!(read_line(2, text), [""; 0], "{text}");
        }
    }

    #[test]
    fn dots_belong_to_their_letters() {
        let blob = |x0, x1, y0, y1| Blob { x0, x1, y0, y1 };
        // An r, an i, its dot, a t and a period, at a spacing of 12
        let word = [
            blob(0, 8, 10, 22),
            blob(9, 12, 10, 22),
            blob(9, 12, 4, 7),
            blob(13, 19, 6, 22),
            blob(20, 23, 19, 22),
        ];
        let found = lines(&word, 12.0);
        assert!(found.len() == 1 && found[0].len() == 1);
        assert_eq!(found[0][0].letters.len(), 5);
    }
}

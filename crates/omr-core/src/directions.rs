//! Printed words that tell how to play, such as "Allegro", "poco rit." or "cresc.": the paper above and below the staves
//! is compared with the usual terms. Other words are left out, because a wrong one is worse than a missing one.

use crate::barlines::{Barline, measure_index};
use crate::chords::ChordSymbol;
use crate::letters::{Fits, Font, Hit, Letter, Texts, fonts, old_italic, printed, prose_fonts, read, read_as};
use crate::lyrics::Syllable;
use crate::margin::{Blob, INK, Margin, Margins};
use crate::recognize::Page;
use crate::rehearsals::{Rehearsal, bare_letters, keep_ordered, rehearsals, signs as rehearsal_signs};
use crate::speed::{Signs, Speed, speeds as speeds_on};
use crate::staff::Staff;
use crate::symbols::CleanStaff;
use crate::words::{Size, Words, cut, slanted, smaller};
use image::GrayImage;
use serde::{Deserialize, Serialize};
use std::cell::OnceCell;
use std::rc::Rc;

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
    /// A rehearsal mark, which stands in a frame
    #[serde(default)]
    pub framed: bool,
    /// Set by hand, see [`crate::corrections`].
    pub manual: bool,
}

impl Direction {
    /// Number of the measure in which it begins. That is where it is valid.
    pub fn measure(&self, staves: &[Staff], barlines: &[Barline]) -> usize {
        measure_index(barlines, self.staff, self.start(staves))
    }

    /// Middle of its first letter. A frame stands around the barline or at one side of it.
    pub(crate) fn start(&self, staves: &[Staff]) -> f32 {
        let letter = 0.5 * staves[self.staff].spacing_at(self.x);
        if self.framed {
            return self.x + self.half_width + letter;
        }
        self.x - self.half_width + letter.min(self.half_width)
    }

    /// Are its letters those of the other texts?
    pub(crate) fn is_plain(&self) -> bool {
        let text = self.text.to_lowercase();
        !self.framed && PLAIN_TERMS.split_whitespace().any(|w| w == text)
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
    accelerando stringendo tutti unis. div. gliss. pizz. arco ped. slowly calm fade langsam ruhig bewegt lebhaft \
    wiegend innig feierlich heiter munter getragen schnell einige alle \
    gehaucht geflüstert intro refrain glock. tpts. gt. sw. ch. hands.";
/// The same for plain words, which are printed like the other texts
const PLAIN_TERMS: &str = "interlude vorspiel zwischenspiel nachspiel ausklang echo unison melody mel.";
/// Those that only stand beside another one
const SMALL: &str = "a poco molto meno mosso piu assai non troppo ma con moto brio senza sotto voce mezza primo e in \
    gradual un subito zart sehr nicht to nothing tempo and und both with without reeds &";
/// This one looks like "and", so that it is only read right in front of "to".
const ADD: &str = "add";
/// Words that look like a short term, but are none. The term has to explain the ink clearly better than these.
const SIMILAR: &str = "oh ah chr.";
/// Those who sing or play, which are printed in capital letters. They can end with a period.
const VOICES: &str = "solo soli chorus choir soprano sopranos alto altos tenor tenors bass basses";
/// The same voices with their initials, from the highest to the lowest one
const INITIALS: &str = "S. A. T. B. S.A. A.B. T.B. S.A.B. S.A.T.B.";
/// What stands between them
const BETWEEN: &str = "and or und oder";
/// Words that often stand together. Each of them makes the other one more likely.
const PAIRS: &str = "sotto voce|mezza voce|a tempo|tempo primo|molto rit.|poco rit.|senza rit.|un poco|poco a|a poco|\
    gradual cresc.|sempre cresc.|sempre dim.|poco cresc.|molto cresc.|con moto|con brio|piu mosso|meno mosso|\
    non troppo|ma non|andante maestoso|to nothing|with reeds|without reeds";

/// The words that tell how to play without their periods. Remarks about the music contain them as well.
pub(crate) fn terms() -> impl Iterator<Item = &'static str> {
    const LETTERS: usize = 3;
    let all = [TERMS, SMALL, VOICES].into_iter().flat_map(str::split_whitespace);
    all.map(|w| w.trim_end_matches('.'))
        .filter(|w| w.chars().count() >= LETTERS)
}

/// Letters of one font, and the terms as a tree
struct Print {
    /// The letters that the terms need
    font: Font,
    /// All letters, prepared when they are needed first
    letters: Vec<Letter>,
    any: OnceCell<Font>,
    terms: Texts,
    /// What can stand behind a term
    end: Option<usize>,
}

impl Print {
    fn new(letters: &[Letter], terms: &[String], end: char, edge: f32) -> Print {
        const BOLD: f32 = 1.2;
        let known = |c: char| terms.iter().any(|t| t.contains(c));
        let used = |l: &&Letter| l.char.is_ascii_alphabetic() || ".,ü".contains(l.char) || known(l.char);
        let letters: Vec<Letter> = letters.iter().filter(used).cloned().collect();
        let letters = printed(&letters, edge, BOLD);
        let needed = |l: &&Letter| l.char == end || known(l.char);
        let own: Vec<Letter> = letters.iter().filter(needed).cloned().collect();
        let place = |c: char| own.iter().position(|l| l.char == c);
        let all = terms.iter().filter_map(|t| t.chars().map(place).collect()).collect();
        Print {
            terms: Texts::new(all),
            end: place(end),
            font: Font::without_prices(own),
            letters,
            any: OnceCell::new(),
        }
    }

    /// Any letters, not only those of the terms
    fn any(&self) -> &Font {
        let letters = || self.letters.iter().filter(|l| l.char != '&').cloned().collect();
        self.any.get_or_init(|| Font::without_prices(letters()))
    }

    fn text(&self, hits: &[Hit]) -> String {
        hits.iter().map(|h| self.font.letters[h.letter].char).collect()
    }
}

/// What a word looks like.
#[derive(Clone, Debug)]
pub(crate) struct Reading {
    pub text: String,
    /// Share of the ink that its letters explain
    pub score: f32,
    /// The same for the second best term, and for the best row of any letters
    other: f32,
    free: f32,
    /// The second best term
    second: String,
    print: usize,
    pub size: Size,
}

impl Reading {
    fn plain(&self) -> String {
        let text = self.text.trim_matches(['(', ')', ',']).to_lowercase();
        let voice = text.trim_end_matches('.');
        let mut known = VOICES.split_whitespace().chain(BETWEEN.split_whitespace());
        if known.any(|v| v == voice) {
            voice.to_string()
        } else {
            text
        }
    }

    /// Share of what any letters explain
    pub fn share(&self) -> f32 {
        self.score / self.free.max(0.01)
    }

    pub fn quality(&self) -> f32 {
        self.score * self.share().min(1.0).powi(2)
    }

    /// Terms that differ in a letter explain nearly as much. Those with the same meaning are compared less strictly.
    fn is_distinct(&self, most: f32) -> bool {
        const SAME_MEANING: [&str; 2] = ["leggiero", "leggero"];
        let own = self.plain();
        let is_voice = |t: &str| VOICES.split_whitespace().any(|v| v == t);
        // One or several of the same voice
        let several = is_voice(&own) && is_voice(&self.second) && own[..3] == self.second[..3];
        let known = SAME_MEANING.contains(&own.as_str()) && SAME_MEANING.contains(&self.second.as_str()) || several;
        // The same in two languages
        let between = |t: &str| BETWEEN.split_whitespace().any(|b| b == t);
        let most = if known {
            0.98
        } else if between(&own) && between(&self.second) {
            0.99
        } else {
            most
        };
        self.other <= most * self.score
    }

    /// Another word is explained better by other letters, and one that is hardly explained can be anything.
    pub fn is_clear(&self) -> bool {
        self.is_clear_with(0.88)
    }

    /// `most`: see [`Self::is_distinct`]
    fn is_clear_with(&self, most: f32) -> bool {
        if self.initials().is_some() || self.is_other() {
            return false;
        }
        // Anything is explained by one letter.
        let least = if self.plain().chars().count() == 1 { 0.4 } else { 0.24 };
        self.score >= least && self.share() >= 0.88 && self.is_distinct(most)
    }

    /// Names of voices and instruments are about the same in several languages, such as "Violine" and "Violino".
    pub fn is_clear_name(&self) -> bool {
        const LETTERS: usize = 4;
        const MOST: f32 = 0.95;
        let own = self.plain();
        let own = own.trim_end_matches('.');
        let same = own.chars().zip(self.second.chars()).take_while(|(a, b)| a == b).count();
        let ends = |t: &str| t.trim_end_matches('.').chars().count() - same;
        let related = same >= LETTERS && ends(own) <= 1 && ends(&self.second) <= 1;
        self.is_clear_with(if related { MOST } else { 0.88 })
    }

    /// The same for words that are expected, because they stand between others or in the other staves as well
    pub fn is_likely(&self) -> bool {
        self.score >= 0.2 && self.share() >= 0.72 && self.is_distinct(0.97) && !self.is_other()
    }

    /// Is it a word that only looks like a term?
    fn is_other(&self) -> bool {
        let text = self.plain();
        SIMILAR.split_whitespace().any(|t| t == text)
    }

    fn is_voice(&self) -> bool {
        let text = self.plain();
        VOICES.split_whitespace().any(|v| v == text)
    }

    pub fn is_between(&self) -> bool {
        let text = self.plain();
        BETWEEN.split_whitespace().any(|v| v == text)
    }

    fn is_small(&self) -> bool {
        let text = self.plain();
        self.is_between() || text == ADD || SMALL.split_whitespace().any(|t| t == text)
    }

    /// The voices if these are only initials, as numbers from the highest one on. They are only right beside others: on
    /// another staff at the same place, those of higher or lower voices.
    fn initials(&self) -> Option<(usize, usize)> {
        let text = self.plain().to_uppercase();
        let number = |c: char| "SATB".find(c);
        let known = INITIALS.split_whitespace().any(|t| t == text);
        let mut voices = text.chars().filter(|c| *c != '.').filter_map(number);
        let first = voices.next().filter(|_| known)?;
        Some((first, voices.next_back().unwrap_or(first)))
    }

    /// Is it the first word of a pair?
    fn begins_pair(&self) -> bool {
        let own = self.plain();
        PAIRS.split('|').any(|p| p.split(' ').next() == Some(own.as_str()))
    }

    /// Do the two words often stand together?
    fn goes_before(&self, next: &Reading) -> bool {
        let both = format!("{} {}", self.plain(), next.plain());
        PAIRS.split('|').any(|p| p == both)
    }
}

/// The word with a capital letter
fn capital(word: &str) -> String {
    let mut out = word.to_string();
    out[..1].make_ascii_uppercase();
    out
}

/// Which readings are needed. All of them have to explain at least this share of the ink.
#[derive(Clone, Copy)]
enum Wanted {
    Best(f32),
    All(f32),
}

/// How a font can be used: the letters as they are, slanted, or only capitals, of which all but the first one can be
/// smaller. The last style is for the initials of voices.
const STYLES: usize = 5;
const CAPITALS: usize = 2;
const LETTERS: usize = 4;
/// Numbers of the fonts that are compared first: with serifs, and without
const BOOK: [usize; 2] = [1, 3];
const PLAIN: [usize; 2] = [4, 2];

pub(crate) struct Reader {
    fonts: Vec<Vec<Letter>>,
    terms: Rc<Terms>,
    /// Each font in all styles, prepared when it is needed first
    prints: Vec<OnceCell<Print>>,
    /// Weight of the neighbors of a pixel, see [`printed`]
    edge: f32,
    /// The same with softer letters, for blurred words
    soft: OnceCell<Box<Reader>>,
    /// Knows [`ADD`].
    add: OnceCell<Box<Reader>>,
}

/// What a [`Reader`] knows, in small letters: words, those that can also be printed in capitals, what stands between these,
/// and the initials
pub(crate) struct Terms {
    pub words: Vec<String>,
    pub capitals: Vec<&'static str>,
    pub between: Vec<&'static str>,
    pub initials: Vec<String>,
}

impl Reader {
    fn new() -> Reader {
        let words = |text: &'static str| text.split_whitespace();
        Reader::with(Terms {
            words: [TERMS, PLAIN_TERMS, SMALL, SIMILAR]
                .into_iter()
                .flat_map(words)
                .map(str::to_string)
                .collect(),
            capitals: words(VOICES).collect(),
            between: words(BETWEEN).collect(),
            initials: words(INITIALS).map(str::to_string).collect(),
        })
    }

    pub fn with(terms: Terms) -> Reader {
        const EDGE: f32 = 0.35;
        Reader::of(EDGE, Rc::new(terms))
    }

    fn of(edge: f32, terms: Rc<Terms>) -> Reader {
        // With the "&"
        let mut fonts: Vec<Vec<Letter>> = prose_fonts().into_iter().take(fonts().len()).collect();
        fonts.push(old_italic());
        Reader {
            terms,
            prints: (0..STYLES * fonts.len()).map(|_| OnceCell::new()).collect(),
            fonts,
            edge,
            soft: OnceCell::new(),
            add: OnceCell::new(),
        }
    }

    /// [`ADD`], if the word is no "and"
    fn read_add(&self, m: &Margin, words: &Words) -> Option<Reading> {
        let new = || {
            Reader::with(Terms {
                words: [ADD, "and"].map(str::to_string).to_vec(),
                capitals: Vec::new(),
                between: Vec::new(),
                initials: Vec::new(),
            })
        };
        let own = self.add.get_or_init(|| Box::new(new())).read(m, words);
        own.filter(|r| r.plain() == ADD && r.is_clear())
    }

    fn print(&self, k: usize) -> &Print {
        // Such words are often slanted.
        const SLANT: f32 = 0.2;
        const SMALLER: f32 = 0.7;
        self.prints[k].get_or_init(|| {
            let letters = &self.fonts[k % self.fonts.len()];
            let style = k / self.fonts.len();
            if style < CAPITALS {
                let slant = if style == 0 { 0.0 } else { SLANT };
                let letters: Vec<Letter> = letters.iter().map(|l| slanted(l, slant)).collect();
                let words = self.terms.words.iter();
                let words: Vec<String> = words.flat_map(|t| [t.clone(), capital(t)]).collect();
                return Print::new(&letters, &words, ',', self.edge);
            }
            let (voices, between) = (self.terms.capitals.iter(), self.terms.between.iter());
            let large = letters.iter().filter(|l| !l.char.is_lowercase()).cloned();
            if style == LETTERS {
                return Print::new(&large.collect::<Vec<_>>(), &self.terms.initials, ',', self.edge);
            }
            if style > CAPITALS {
                let terms: Vec<String> = voices.chain(between).map(|t| t.to_uppercase()).collect();
                return Print::new(&large.collect::<Vec<_>>(), &terms, '.', self.edge);
            }
            let small = letters.iter().filter(|l| l.char.is_ascii_uppercase());
            let small = small.map(|l| Letter {
                char: l.char.to_ascii_lowercase(),
                ..smaller(l, SMALLER)
            });
            let terms: Vec<String> = voices
                .map(|t| capital(t))
                .chain(between.map(|t| t.to_string()))
                .collect();
            Print::new(&large.chain(small).collect::<Vec<_>>(), &terms, '.', self.edge)
        })
    }

    /// Reads a word of capital letters, or only initials. `wide`: how wide they can be printed
    fn read_capitals(&self, m: &Margin, words: &Words, initials: bool, wide: &[f32]) -> Option<Reading> {
        const SIZES: [f32; 2] = [1.5, 1.65];
        const WORTH_IT: f32 = 0.15;
        let words = &level(m, words);
        let size = |capital: f32| {
            wide.iter().map(move |&wide| Size {
                capital,
                wide,
                raised: 0.0,
            })
        };
        let sizes: Vec<Size> = SIZES.into_iter().flat_map(size).collect();
        let fonts = self.fonts.len();
        let own = if initials {
            LETTERS * fonts..STYLES * fonts
        } else {
            CAPITALS * fonts..LETTERS * fonts
        };
        let found = self.all(m, words, &sizes, |f| own.contains(&f), Wanted::Best(WORTH_IT));
        self.refined(m, words, &best(found)?)
    }

    /// The same, also if they are narrow, or blurred as in [`Self::read`]
    pub fn read_all_capitals(&self, m: &Margin, words: &Words) -> Option<Reading> {
        const WIDE: [f32; 5] = [0.8, 0.9, 1.0, 1.15, 1.3];
        let own = self.read_capitals(m, words, false, &WIDE);
        if own.as_ref().is_some_and(Reading::is_likely) || !is_blurred(m, words) {
            return own;
        }
        let soft = self.soft().read_capitals(m, words, false, &WIDE);
        soft.filter(Reading::is_likely).or(own)
    }

    /// Reads a word. Sharp letters explain nothing of a blurred one. If they do, soft ones are less certain, because they all
    /// look more alike.
    pub fn read(&self, m: &Margin, words: &Words) -> Option<Reading> {
        self.read_from(m, words, BOOK)
    }

    /// The same for words that can also be printed without serifs
    pub fn read_any(&self, m: &Margin, words: &Words) -> Option<Reading> {
        let own = self.read(m, words);
        if own.as_ref().is_some_and(Reading::is_likely) {
            return own;
        }
        let other = self.read_from(m, words, PLAIN);
        let quality = |r: &Option<Reading>| r.as_ref().map_or(0.0, Reading::quality);
        if quality(&other) > quality(&own) { other } else { own }
    }

    fn read_from(&self, m: &Margin, words: &Words, first: [usize; 2]) -> Option<Reading> {
        let own = self.read_with_edge(m, words, first);
        if own.as_ref().is_some_and(Reading::is_likely) || !is_blurred(m, words) {
            return own;
        }
        let soft = self.soft().read_with_edge(m, words, first);
        soft.filter(Reading::is_clear).or(own)
    }

    fn soft(&self) -> &Reader {
        const SOFT: f32 = 1.0;
        const { assert!(SOFT < crate::letters::BLURRED) };
        self.soft.get_or_init(|| Box::new(Reader::of(SOFT, self.terms.clone())))
    }

    fn read_with_edge(&self, m: &Margin, words: &Words, first: [usize; 2]) -> Option<Reading> {
        // These are tried first. If they explain nearly nothing, neither do the others.
        let slanted = self.fonts.len();
        let common = [first[0], first[0] + slanted, first[1], first[1] + slanted];
        const WORTH_IT: f32 = 0.13;
        const HOPELESS: f32 = 0.2;
        const HOPELESS_SHARE: f32 = 0.48;
        /// So many fonts are compared more exactly.
        const PRINTS: usize = 3;
        /// Height of the highest letter compared with an `x`: words like "senza", with a `t`, with a tall letter, and with
        /// one that reaches below the line as well
        const SIZES: [f32; 5] = [1.0, 1.25, 1.45, 1.65, 1.95];
        /// A slanted f is even higher.
        const HIGHEST: f32 = 2.2;
        let words = &level(m, words);
        let usual = |capital: f32| Size {
            capital,
            wide: 1.0,
            raised: 0.0,
        };
        let mut sizes = SIZES.map(usual).to_vec();
        if words.height() > 1.7 * m.spacing && words.letters.len() > 2 {
            sizes.push(usual(HIGHEST));
        }
        // An upright one and a slanted one show whether it is worth it.
        let mut read = self.all(m, words, &sizes, |f| common[..2].contains(&f), Wanted::Best(WORTH_IT));
        // The old italics are of another height and less common.
        let old = self.all(m, words, &sizes, |f| f == slanted - 1, Wanted::Best(WORTH_IT));
        let size = best(read.clone()).or_else(|| best(old.clone()))?.size.capital;
        read.extend(old);
        sizes.retain(|s| (s.capital - size).abs() < 0.35);
        read.extend(self.all(m, words, &sizes, |f| common[2..].contains(&f), Wanted::Best(WORTH_IT)));
        let mut first = best(read)?;
        first.free = self.free(m, words, &first);
        if first.score < HOPELESS || first.share() < HOPELESS_SHARE {
            return None;
        }
        let least = 0.6 * first.score;
        let usual = |f: usize| f < CAPITALS * self.fonts.len();
        let mut found = self.all(m, words, &[first.size], usual, Wanted::All(least));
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
        let mut chosen: Option<Reading> = None;
        for p in &prints {
            let Some(new) = self.refined(m, words, p) else { continue };
            // Others are hardly better, or it is another word.
            let enough = new.share() > 0.97 && new.score > 0.3 && new.is_clear() || new.share() < 0.55;
            if chosen.as_ref().is_none_or(|c| new.quality() > c.quality()) {
                chosen = Some(new);
            }
            if enough {
                break;
            }
        }
        chosen
    }

    /// The same print in nearly the same size
    fn refined(&self, m: &Margin, words: &Words, first: &Reading) -> Option<Reading> {
        /// Changes the size by so much.
        type Step = (f32, fn(&mut Size, f32));
        let least = 0.5 * first.score;
        let read = |size: Size| self.all(m, words, &[size], |f| f == first.print, Wanted::All(least));
        let mut size = first.size;
        let mut same = read(size);
        let mut chosen = None;
        let steps: [Step; 3] = [
            (0.08, |s, d| s.capital += d),
            (0.08, |s, d| s.wide += d),
            (0.7, |s, d| s.raised += d),
        ];
        for (step, change) in steps {
            let near = |d: f32| {
                let mut near = size;
                change(&mut near, d);
                (near, read(near))
            };
            let mut all = [near(-step), (size, same), near(step)];
            let found = best(all.iter().flat_map(|a| &a.1).cloned().collect())?;
            let own = all.iter_mut().find(|a| a.0 == found.size).expect("one of these");
            (size, same) = (own.0, std::mem::take(&mut own.1));
            chosen = Some(found);
        }
        let mut chosen = chosen?;
        chosen.free = self.free(m, words, &chosen);
        Some(chosen)
    }

    /// Share of the ink that any letters explain
    fn free(&self, m: &Margin, words: &Words, r: &Reading) -> f32 {
        let font = self.print(r.print).any();
        let mut line = cut(m, words, r.size);
        line.sharpen();
        read(&line, font, &Fits::new(&line, font, 0)).0 / line.energy().max(1.0)
    }

    /// The terms that explain most in each size and print
    fn all(
        &self,
        m: &Margin,
        words: &Words,
        sizes: &[Size],
        prints: impl Fn(usize) -> bool,
        wanted: Wanted,
    ) -> Vec<Reading> {
        let mut found: Vec<Reading> = Vec::new();
        let (mut least, count) = match wanted {
            Wanted::Best(least) => (least, 1),
            Wanted::All(least) => (least, 3),
        };
        for &size in sizes {
            let mut line = cut(m, words, size);
            line.sharpen();
            let energy = line.energy().max(1.0);
            for k in (0..self.prints.len()).filter(|k| prints(*k)) {
                let p = self.print(k);
                let fits = Fits::new(&line, &p.font, 0);
                if fits.most() <= least * energy {
                    continue;
                }
                for (gain, hits) in read_as(&line, &p.font, &fits, &p.terms, p.end, count, least * energy) {
                    let score = gain / energy;
                    if let Wanted::Best(_) = wanted {
                        least = least.max(score);
                    }
                    found.push(Reading {
                        text: p.text(&hits),
                        score,
                        other: 0.0,
                        free: 0.0,
                        second: String::new(),
                        print: k,
                        size,
                    });
                }
            }
        }
        found
    }
}

/// Are the edges of the letters so soft that they hardly differ from their surroundings?
fn is_blurred(m: &Margin, words: &Words) -> bool {
    const MIN_CONTRAST: f32 = 0.2;
    let size = Size {
        capital: 1.25,
        wide: 1.0,
        raised: 0.0,
    };
    let mut line = cut(m, words, size);
    let before = line.energy();
    line.sharpen();
    line.energy() < MIN_CONTRAST * before
}

/// A word with its baseline. Letters that touch each other are divided, so that there are enough of them to see its slope.
fn level(m: &Margin, words: &Words) -> Words {
    let height = words.height();
    let divided = |b: &Blob| {
        let n = (b.width() / (0.9 * height)).round().max(1.0) as usize;
        let column = |k: usize| b.x0 + (b.x1 - b.x0) * k / n;
        let piece = |k: usize| {
            let (x0, x1) = (column(k), column(k + 1));
            let ink = |y: &usize| (x0..x1).any(|x| m.at(x as i32, *y as i32) >= INK);
            let y0 = (b.y0..b.y1).find(ink)?;
            let y1 = (b.y0..b.y1).rfind(ink)? + 1;
            Some(Blob { x0, x1, y0, y1 })
        };
        let pieces: Vec<Blob> = (0..n).filter_map(piece).collect();
        if n > 2 { pieces } else { vec![*b] }
    };
    let letters: Vec<Blob> = words.letters.iter().flat_map(divided).collect();
    Words::new(&letters).unwrap_or_else(|| words.clone()).straight()
}

/// Terms that explain so much of what the best one does are as good.
const SAME: f32 = 0.97;

/// The best reading, compared with the best other term
fn best(mut found: Vec<Reading>) -> Option<Reading> {
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    let own = found.first()?.plain();
    // A period behind it is hardly to be seen.
    let own = own.trim_end_matches('.').to_string();
    // An l is as high as an L. Headings begin with a capital.
    let capital = |r: &Reading| r.text.starts_with(char::is_uppercase);
    let least = SAME * found[0].score;
    let first = found
        .iter()
        .position(|r| r.score >= least && r.plain().trim_end_matches('.') == own && capital(r));
    let other = found.iter().find(|r| r.plain().trim_end_matches('.') != own);
    let (other, second) = other.map_or((0.0, String::new()), |r| (r.score, r.plain()));
    let mut best = found.swap_remove(first.unwrap_or(0));
    (best.other, best.second) = (other, second);
    Some(best)
}

/// The words on the paper around the staves. `page`: everything else that was found there; `paper`: what was already cut out
pub(crate) fn detect_directions(
    level: &GrayImage,
    views: &[CleanStaff],
    page: &Page,
    paper: Option<Margins>,
) -> Vec<Direction> {
    // Handwriting has no fixed shapes.
    if views.is_empty() || views.iter().any(|v| v.written) {
        return Vec::new();
    }
    let systems = &page.systems;
    let paper = Margins::new(level, views, systems, paper);
    // Each one with the staff below it
    let above = paper.above.iter().map(|m| (m.staff, m));
    let margins: Vec<(usize, &Margin)> = above.chain(paper.below.iter().map(|m| (m.staff + 1, m))).collect();
    let reader = Reader::new();
    let mut found: Vec<TextLine> = Vec::new();
    let mut blobs: Vec<Vec<Blob>> = Vec::new();
    let mut speeds: Vec<(usize, Speed)> = Vec::new();
    let mut frames: Vec<(usize, Rehearsal)> = Vec::new();
    let (signs, in_frames) = (OnceCell::new(), OnceCell::new());
    let stray = stray(&page.lyrics, &page.staves);
    let lyrics = page.lyrics.iter().zip(&stray);
    let lyrics: Vec<&Syllable> = lyrics
        .filter(|(l, stray)| l.is_certain() && !**stray)
        .map(|l| l.0)
        .collect();
    for (k, (lower, m)) in margins.iter().enumerate() {
        let s = m.spacing;
        let all = m.blobs();
        let own = speeds_on(m, &all, || signs.get_or_init(Signs::new));
        let mut framed = rehearsals(m, &all, || in_frames.get_or_init(rehearsal_signs));
        let opens_part = systems.iter().flat_map(|y| &y.parts).any(|p| p.start == *lower);
        // Beside chord symbols, a letter is rather one of them.
        if opens_part && m.staff == *lower && page.chords.is_empty() {
            let free: Vec<Blob> = all
                .iter()
                .filter(|b| {
                    let (x, y) = m.to_page(views, (b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0);
                    !is_known(page, &lyrics, x, y)
                })
                .copied()
                .collect();
            let is_barline = |b: &Blob| {
                let end = |x: usize| m.to_page(views, x as f32, m.height as f32).0;
                let (from, to) = (end(b.x0), end(b.x1));
                (page.barlines.iter()).any(|l| l.staff == *lower && (from..to).contains(&l.x))
            };
            framed.extend(bare_letters(
                m,
                &free,
                || in_frames.get_or_init(rehearsal_signs),
                is_barline,
            ));
        }
        // The number is not a word that makes a sentence of the others.
        let speeds_and_frames = || own.iter().map(|p| &p.all).chain(framed.iter().map(|f| &f.all));
        let in_speed = |b: &Blob| speeds_and_frames().any(|p| p.with(*b) == *p);
        let left = all.into_iter().filter(|b| {
            let (x, y) = m.to_page(views, (b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0);
            let size = b.height().max(b.width());
            b.height() < 3.0 * s
                && b.width() < 8.0 * s
                && size > 0.12 * s
                && !is_known(page, &lyrics, x, y)
                && !in_speed(b)
        });
        let system = systems.iter().position(|y| y.staves.contains(lower));
        blobs.push(left.collect());
        speeds.extend(own.into_iter().map(|p| (k, p)));
        frames.extend(framed.into_iter().map(|f| (k, f)));
        for line in lines(&blobs[k], s) {
            found.push(TextLine {
                margin: k,
                system: system.unwrap_or(systems.len()),
                parts: parts(&reader, m, &line),
            });
        }
    }
    let system = |k: usize| systems.iter().position(|y| y.staves.contains(&margins[k].0));
    frames.sort_by_key(|(k, f)| (system(*k), f.all.x0));
    keep_ordered(&mut frames, |k| system(k).unwrap_or(systems.len()));
    // In a choir, all voices have the same words at the same place.
    let clear: Vec<(usize, usize, String, f32)> = found
        .iter()
        .flat_map(|l| l.parts.iter().map(move |p| (l, p)))
        .filter(|(_, p)| p.clear)
        .filter_map(|(l, p)| Some((l.system, l.margin, p.reading.as_ref()?.plain(), p.words.all.x0 as f32)))
        .collect();
    // The initials of the voices stand at all of their staves.
    let initials = |l: &TextLine, p: &Part| {
        let r = p.reading.as_ref().filter(|r| r.is_likely() && r.score > 0.35)?;
        Some(Initials {
            system: l.system,
            margin: l.margin,
            voices: r.initials()?,
            x: p.words.all.x0 as f32,
        })
    };
    let voices: Vec<Vec<Option<Initials>>> = found
        .iter()
        .map(|l| l.parts.iter().map(|p| initials(l, p)).collect())
        .collect();
    for (l, own) in found.iter_mut().zip(&voices) {
        let s = margins[l.margin].1.spacing;
        for (p, own) in l.parts.iter_mut().zip(own) {
            let others = || voices.iter().flatten().flatten();
            p.clear |= own.as_ref().is_some_and(|i| others().any(|o| i.goes_with(o, s)));
        }
        for p in l.parts.iter_mut().filter(|p| !p.clear) {
            let same = |r: &Reading| {
                clear.iter().any(|(system, margin, text, x)| {
                    let near = (x - p.words.all.x0 as f32).abs() < 1.5 * s;
                    *system == l.system && *margin != l.margin && near && *text == r.plain()
                })
            };
            p.clear = p.reading.as_ref().is_some_and(|r| r.is_likely() && same(r));
        }
        let voice = |p: &Part| p.clear && p.reading.as_ref().is_some_and(Reading::is_voice);
        let pair = |a: &Part, b: &Part| match (&a.reading, &b.reading) {
            (Some(a), Some(b)) => a.goes_before(b),
            _ => false,
        };
        for k in 0..l.parts.len() {
            let before = k > 0 && l.parts[k - 1].clear;
            let after = l.parts.get(k + 1).is_some_and(|p| p.clear);
            let expected = before && after
                // "and Altos" can stand alone in the second line.
                || l.parts.get(k + 1).is_some_and(voice) && l.parts[k].reading.as_ref().is_some_and(Reading::is_between)
                || before && pair(&l.parts[k - 1], &l.parts[k])
                || after && pair(&l.parts[k], &l.parts[k + 1]);
            if expected {
                l.parts[k].clear |= l.parts[k].reading.as_ref().is_some_and(Reading::is_likely);
            }
        }
    }
    let mut read: Vec<(usize, Phrase)> = Vec::new();
    for l in &found {
        read.extend(
            phrases(l, margins[l.margin].1.spacing)
                .into_iter()
                .map(|p| (l.margin, p)),
        );
    }
    let paper: Vec<(&Margin, &[Blob])> = margins
        .iter()
        .map(|m| m.1)
        .zip(blobs.iter().map(Vec::as_slice))
        .collect();
    join_lines(&mut read);
    const LIKE: f32 = 0.78;
    read.extend(repeated(&read, &found, &paper, LIKE));
    read.extend(frequent(&read, &found, &paper));
    for (k, speed) in speeds {
        // "Adagio (♩ = 60)"
        let before = |p: &&mut (usize, Phrase)| {
            let near = p.1.1.x0 < speed.all.x0 && beside(&p.1.1, &speed.all) < 3.5 * paper[k].0.spacing;
            p.0 == k && near
        };
        match read.iter_mut().find(before) {
            Some((_, (text, all, _))) => {
                *text = format!("{text} {}", speed.text);
                *all = all.with(speed.all);
            }
            None => read.push((k, (speed.text, speed.all, speed.score))),
        }
    }
    let mut out: Vec<Direction> = Vec::new();
    let read = read.into_iter().map(|(margin, words)| (margin, words, false));
    let frames = frames
        .into_iter()
        .map(|(margin, f)| (margin, (f.text, f.all, f.score), true));
    for (margin, (text, all, score), framed) in read.chain(frames) {
        // `lower`: the staff below this paper
        let (lower, m) = margins[margin];
        let (x0, y0) = m.to_page(views, all.x0 as f32, all.y0 as f32);
        let (x1, y1) = m.to_page(views, all.x1 as f32, all.y1 as f32);
        let (x, y) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let distance = |i: usize, t: f32| {
            let staff = &views[i].staff;
            (y - staff.y_at(t, x)).abs() / staff.spacing_at(x)
        };
        let from_top = (lower < views.len()).then(|| distance(lower, -2.0));
        let from_bottom = lower.checked_sub(1).map(|i| distance(i, 2.0));
        let is_below = match (from_bottom, from_top) {
            (Some(a), Some(b)) => a < b,
            (_, b) => b.is_none(),
        };
        let new = Direction {
            staff: if is_below { lower - 1 } else { lower },
            text,
            x,
            y,
            half_width: (x1 - x0) / 2.0,
            half_height: (y1 - y0) / 2.0,
            score,
            framed,
            manual: false,
        };
        // A word of the lyrics can look a little like a term.
        let sung = || (page.lyrics.iter().zip(&stray)).any(|(l, s)| *s && l.is_certain() && new.contains(l.x, l.y));
        if new.score < MIN_CERTAIN && sung() {
            continue;
        }
        // It was also seen from the other staff.
        match out.iter_mut().find(|o| o.contains(x, y) || new.contains(o.x, o.y)) {
            Some(o) if o.text.len() < new.text.len() => *o = new,
            Some(_) => {}
            None => out.push(new),
        }
    }
    out.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.x.total_cmp(&b.x)));
    out
}

/// Initials of voices at a staff
struct Initials {
    system: usize,
    margin: usize,
    voices: (usize, usize),
    x: f32,
}

impl Initials {
    /// Are the others at the same place of another staff? Each staff has its own voices, the higher ones above.
    fn goes_with(&self, other: &Initials, s: f32) -> bool {
        let (upper, lower) = if self.margin < other.margin {
            (self, other)
        } else {
            (other, self)
        };
        let ordered = upper.margin < lower.margin && upper.voices.1 < lower.voices.0;
        ordered && self.system == other.system && (self.x - other.x).abs() < 1.5 * s
    }
}

/// Line of text on the paper of a margin
#[derive(Clone)]
struct TextLine {
    margin: usize,
    system: usize,
    parts: Vec<Part>,
}

#[derive(Clone)]
struct Part {
    words: Words,
    reading: Option<Reading>,
    /// Is it one of the terms?
    clear: bool,
    /// So little ink in such a large box is rather a slur.
    is_curve: bool,
}

/// Words on the other side of a staff than its lyrics, one or two syllables at most, may be instructions such as "Tutti".
/// Tells for each syllable whether it is one of them.
fn stray(lyrics: &[Syllable], staves: &[Staff]) -> Vec<bool> {
    const MAX_OWN: usize = 2;
    const MIN_OTHERS: usize = 4;
    let above = |l: &Syllable| l.y < staves[l.staff].center_y(l.x);
    let count = |l: &Syllable, side: bool| {
        let same = lyrics.iter().filter(|o| o.staff == l.staff && above(o) == side);
        same.count()
    };
    let is_stray = |l: &Syllable| {
        let side = above(l);
        !l.manual && count(l, side) <= MAX_OWN && count(l, !side) >= MIN_OTHERS
    };
    lyrics.iter().map(is_stray).collect()
}

/// Least score of a term at the place of such a syllable
const MIN_CERTAIN: f32 = 0.4;

/// Removes such syllables where a term was read.
pub(crate) fn without_terms(lyrics: &mut Vec<Syllable>, directions: &[Direction], staves: &[Staff]) {
    let mut stray = stray(lyrics, staves).into_iter();
    lyrics.retain(|l| !stray.next().unwrap_or(false) || !directions.iter().any(|d| d.contains(l.x, l.y)));
}

/// Removes chord symbols that are the letter of a rehearsal mark.
pub(crate) fn without_marks(chords: &mut Vec<ChordSymbol>, directions: &[Direction]) {
    let mark = |c: &ChordSymbol| directions.iter().any(|d| d.framed && d.contains(c.x, c.y));
    chords.retain(|c| c.added || c.on.is_some() || !mark(c));
}

/// Does the ink at this place belong to something else? `lyrics`: those that are certain
fn is_known(page: &Page, lyrics: &[&Syllable], x: f32, y: f32) -> bool {
    let within = |u: f32, v: f32, w: f32, h: f32| (x - u).abs() < w && (y - v).abs() < h;
    let on_head = |h: &crate::heads::NoteHead| {
        let s = page.staves[h.staff].spacing_at(h.x);
        h.stem.is_some() && within(h.x, h.y, 0.7 * s, 0.6 * s)
    };
    lyrics
        .iter()
        .any(|l| within(l.x, l.y, l.half_width + 1.0, 1.6 * l.half_height))
        || page.chords.iter().any(|c| c.contains(x, y))
        || page.jumps.iter().any(|j| j.contains(x, y))
        || page.dynamics.iter().any(|d| d.contains(x, y))
        || page.heads.iter().any(on_head)
}

/// Reads the words of a line.
fn parts(reader: &Reader, m: &Margin, line: &[Words]) -> Vec<Part> {
    let widest_gap = |w: &Words| {
        let gaps = w.letters.windows(2).map(|p| p[1].x0 as f32 - p[0].x1 as f32);
        gaps.fold(0.0, f32::max)
    };
    const LETTERS: usize = 24;
    let s = m.spacing;
    let fits = |w: &Words| {
        let (width, height) = (w.all.width() / s, w.height() / s);
        (1.2..18.0).contains(&width) && (0.55..3.0).contains(&height) && w.letters.len() < LETTERS
    };
    /// Capital letters are all rather similar.
    const CAPITALS_LEAST: f32 = 0.3;
    /// They are often printed wide.
    const WIDE: [f32; 3] = [1.0, 1.15, 1.3];
    // Headings are larger, and words beside small staves are smaller. These have to be clear.
    let small = |w: &Words, r: &Reading| {
        let least = if r.is_clear() && !r.is_small() { 0.5 } else { 0.6 };
        (least..1.4).contains(&(w.height() / s / r.size.capital))
    };
    let plain = |w: &Words| reader.read(m, w).filter(|r| small(w, r));
    // `voices`: can it also be one of those? Then all fonts are compared once more.
    let one = |w: &Words, voices: bool| {
        if w.has_initials() {
            let initials = reader.read_capitals(m, w, true, &WIDE);
            return initials.filter(|r| r.is_likely() && small(w, r)).or_else(|| plain(w));
        }
        let own = plain(w);
        if !voices || own.as_ref().is_some_and(Reading::is_clear) || !w.is_even() {
            return own;
        }
        let capitals = reader
            .read_capitals(m, w, false, &WIDE)
            .filter(|r| r.is_clear() && (r.is_between() || r.score > CAPITALS_LEAST) && small(w, r));
        capitals.or(own)
    };
    let read_as = |w: &Words, voices: bool| {
        let own = one(w, voices);
        let within = w.without_parentheses().and_then(|(open, inner, close)| {
            let mut found = one(&inner, voices).filter(Reading::is_likely)?;
            // The lower end of a parenthesis is no period.
            let dot = inner.letters.last().is_some_and(|b| b.height() < 0.4 * inner.height());
            if close {
                let end = if dot { "." } else { "" };
                found.text = format!("{}{end}", found.text.trim_end_matches(['.', ',']));
            }
            let sign = |on: bool, sign: &'static str| if on { sign } else { "" };
            found.text = format!("{}{}{}", sign(open, "("), found.text, sign(close, ")"));
            Some(found)
        });
        // Nor is a comma all of it.
        let whole = |r: &&Reading| r.is_clear() && !r.text.ends_with(',');
        let quality = own.as_ref().filter(whole).map_or(0.0, Reading::quality);
        within.filter(|r| r.quality() > quality).or(own)
    };
    let read = |w: &Words| read_as(w, true);
    let is_curve = |w: &Words| {
        const LONG: f32 = 4.0;
        const HEIGHT: f32 = 1.6;
        const INK: f32 = 0.35;
        let largest = w.letters.iter().max_by_key(|b| b.x1 - b.x0);
        let flat = |b: &&Blob| b.width() > LONG * s && b.height() < HEIGHT * s;
        let curve = largest.filter(flat).filter(|b| b.width() > 0.8 * w.all.width());
        curve.is_some_and(|b| {
            let ink = |y: usize| (b.x0..b.x1).map(move |x| m.at(x as i32, y as i32)).sum::<f32>();
            (b.y0..b.y1).map(ink).sum::<f32>() < INK * b.width() * b.height()
        })
    };
    let new = |words: Words, reading: Option<Reading>| Part {
        is_curve: is_curve(&words),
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
            // The voices are no part of a pair.
            let clear = |w: &Words| read_as(w, false).filter(Reading::is_clear);
            let first = clear(&a).filter(Reading::begins_pair)?;
            let second = clear(&b)?;
            first
                .goes_before(&second)
                .then(|| [new(a, Some(first)), new(b, Some(second))])
        });
        match split {
            Some(both) => out.extend(both),
            None => out.push(new(w.clone(), own)),
        }
    }
    /// Gap between two letters of a word at least, compared with the gap between both parts of it
    const SPACED: f32 = 0.5;
    // Or a letter stands so far from the others that it looks like two.
    let mut k = 1;
    while k < out.len() {
        let (a, b) = (&out[k - 1], &out[k]);
        let narrow = a.words.all.width().min(b.words.all.width()) < 3.0 * s;
        let gap = b.words.all.x0 as f32 - a.words.all.x1 as f32;
        // The letters of headings can all stand apart.
        let spaced = || widest_gap(&a.words).min(widest_gap(&b.words)) > SPACED * gap;
        let near = gap < 0.7 * s && (narrow || spaced());
        let letters: Vec<Blob> = a.words.letters.iter().chain(&b.words.letters).copied().collect();
        let both = Words::new(&letters).filter(|w| near && !(a.clear && b.clear) && fits(w));
        let joined = both.and_then(|w| Some((read(&w).filter(Reading::is_clear)?, w)));
        // Anything is explained by one letter.
        let quality = |p: &Part| {
            let word = p.reading.as_ref().filter(|r| p.clear && r.plain().chars().count() > 1);
            word.map_or(0.0, Reading::quality)
        };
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
    for k in 1..out.len() {
        let to = out[k]
            .reading
            .as_ref()
            .is_some_and(|r| r.is_likely() && r.plain() == "to");
        let words = &out[k - 1].words;
        if to
            && fits(words)
            && let Some(add) = reader.read_add(m, words).filter(|r| small(words, r))
        {
            out[k - 1] = new(words.clone(), Some(add));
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
type Phrase = (String, Blob, f32);

/// "Sopranos / and Altos" in two lines is one text.
fn join_lines(read: &mut Vec<(usize, Phrase)>) {
    let is_rest = |text: &str| {
        let first = text.split(' ').next().unwrap_or("").to_lowercase();
        text.contains(' ') && BETWEEN.split_whitespace().any(|b| b == first)
    };
    let mut k = 0;
    while k < read.len() {
        let (margin, (text, all, score)) = read[k].clone();
        let above = |(m, (_, a, _)): &(usize, Phrase)| {
            let gap = all.y0 as f32 - a.y1 as f32;
            let near = (-0.2..1.0).contains(&(gap / a.height())) && a.x0 < all.x1 && all.x0 < a.x1;
            *m == margin && near
        };
        match read.iter().position(above).filter(|_| is_rest(&text)) {
            Some(i) => {
                let (_, (before, a, own)) = &mut read[i];
                (*before, *a, *own) = (format!("{before} {text}"), a.with(all), own.min(score));
                read.remove(k);
            }
            None => k += 1,
        }
    }
}

/// The same words are printed in the same way everywhere on a page. Some of them are hard to read, but they look like
/// those that were read. `paper`: each margin with the ink that belongs to nothing else
///
/// `least`: how much they have to look like each other.
fn repeated(
    read: &[(usize, Phrase)],
    lines: &[TextLine],
    paper: &[(&Margin, &[Blob])],
    least: f32,
) -> Vec<(usize, Phrase)> {
    /// So many different prints of the same words are compared.
    const PRINTS: usize = 2;
    const MIN_WIDTH: f32 = 2.2;
    /// Only a part of the words is on this paper, so that part has to be more similar.
    const CUT: f32 = 0.82;
    /// A line that runs across the words changes their picture by about so much.
    const CROSSED: f32 = 0.06;
    let mut best: Vec<&(usize, Phrase)> = read.iter().collect();
    best.sort_by(|a, b| b.1.2.total_cmp(&a.1.2));
    let mut prints: Vec<(&Phrase, Look)> = Vec::new();
    for (k, phrase) in best {
        let m = paper[*k].0;
        let same = prints.iter().filter(|p| p.0.0 == phrase.0).count();
        if same < PRINTS && phrase.1.width() > MIN_WIDTH * m.spacing {
            prints.push((phrase, Look::new(m, &phrase.1)));
        }
    }
    let mut out: Vec<(usize, Phrase)> = Vec::new();
    for (k, (m, blobs)) in paper.iter().enumerate() {
        let s = m.spacing;
        for (phrase, print) in &prints {
            for b in blobs.iter() {
                let places = print.places(m, b);
                let found = places.into_iter().map(|p| print.find(m, p));
                let Some((like, place)) = found.max_by(|a, b| a.0.total_cmp(&b.0)) else {
                    continue;
                };
                let all = print.at(place);
                let crosses = |o: &Blob| {
                    let out = (all.y0 as f32 - o.y0 as f32).max(o.y1 as f32 - all.y1 as f32);
                    o.x0 < all.x1 && o.x1 > all.x0 && o.y0 < all.y1 && o.y1 > all.y0 && out > 0.6 * s
                };
                let least = if blobs.iter().any(crosses) {
                    least - CROSSED
                } else {
                    least
                };
                if like < least || print.hidden(m, place.1) > 0.0 && like < CUT.max(least) {
                    continue;
                }
                let taken = |p: &&(usize, Phrase)| p.0 == k && beside(&p.1.1, &all) < 0.0;
                if read.iter().chain(&out).any(|p| taken(&p)) {
                    continue;
                }
                // Beside other words, it can have another meaning.
                let parts = lines.iter().filter(|l| l.margin == k).flat_map(|l| &l.parts);
                let other = |p: &Part| {
                    let gap = beside(&p.words.all, &all);
                    let w = &p.words;
                    let is_word =
                        !p.clear && !p.is_curve && w.all.width() > 1.2 * s && (0.6..2.2).contains(&(w.height() / s));
                    // It can also be the middle of a longer word.
                    let (left, right) = (all.x0 as f32 - w.all.x0 as f32, w.all.x1 as f32 - all.x1 as f32);
                    let longer = is_word && gap < 0.0 && left.max(right) > s;
                    let near = !p.is_curve && (0.0..0.32 * s).contains(&gap);
                    longer || near || is_word && (0.0..1.5 * s).contains(&gap)
                };
                if !{ parts }.any(other) {
                    out.push((k, (phrase.0.clone(), all, phrase.2 * like)));
                }
            }
        }
    }
    out
}

/// A term that is not certain, but printed several times, or certain at another place of the page: that is no coincidence.
fn frequent(read: &[(usize, Phrase)], lines: &[TextLine], paper: &[(&Margin, &[Blob])]) -> Vec<(usize, Phrase)> {
    /// So many others of them
    const COUNT: usize = 2;
    const LIKE: f32 = 0.74;
    let probable = |p: &&Part| {
        let reading = p.reading.as_ref().filter(|_| !p.clear);
        reading.is_some_and(|r| r.is_likely() && !r.is_small() && r.share() > 0.8 && r.other < 0.7 * r.score)
    };
    let mut out: Vec<(usize, Phrase)> = Vec::new();
    for l in lines {
        for (k, p) in l.parts.iter().enumerate().filter(|p| probable(&p.1)) {
            // It would have to stand alone, not within a sentence.
            let mut line = l.clone();
            line.parts[k].clear = true;
            let alone = phrases(&line, paper[l.margin].0.spacing);
            let Some(own) = alone.into_iter().find(|a| a.1 == p.words.all) else {
                continue;
            };
            if read.iter().any(|r| r.1.0 == own.0) {
                let found = |r: &(usize, Phrase)| r.0 == l.margin && beside(&r.1.1, &own.1) < 0.0;
                if !read.iter().any(found) {
                    out.push((l.margin, own));
                }
                continue;
            }
            let own = (l.margin, own);
            let others = repeated(std::slice::from_ref(&own), lines, paper, LIKE);
            if others.len() >= COUNT {
                out.push(own);
                out.extend(others);
                return out;
            }
        }
    }
    out
}

/// Distance between two boxes on the same line, negative if they overlap. Those on other lines are far away.
fn beside(a: &Blob, b: &Blob) -> f32 {
    let both = a.y1.min(b.y1) as f32 - a.y0.max(b.y0) as f32;
    if both < 0.3 * a.height().min(b.height()) {
        return f32::MAX;
    }
    a.x0.max(b.x0) as f32 - a.x1.min(b.x1) as f32
}

/// What some words look like on the page.
struct Look {
    width: usize,
    height: usize,
    /// Mean 0 and sum of squares 1
    values: Vec<f32>,
    /// From the first letter, its lower left corner, to the upper left one of the picture
    first: (i32, i32),
    /// The same from its upper left corner, and from the lower right one of the last letter
    top: (i32, i32),
    last: (i32, i32),
}

impl Look {
    /// White paper around the ink
    const EDGE: usize = 1;

    fn new(m: &Margin, all: &Blob) -> Look {
        let (x0, y0) = (all.x0 as i32 - Self::EDGE as i32, all.y0 as i32 - Self::EDGE as i32);
        let width = all.x1 - all.x0 + 2 * Self::EDGE;
        let height = all.y1 - all.y0 + 2 * Self::EDGE;
        let pixel = |i: usize| m.at(x0 + (i % width) as i32, y0 + (i / width) as i32);
        let mut values: Vec<f32> = (0..width * height).map(pixel).collect();
        let mean = values.iter().sum::<f32>() / values.len() as f32;
        values.iter_mut().for_each(|v| *v -= mean);
        let norm = values.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
        values.iter_mut().for_each(|v| *v /= norm);
        let mut letters = m.blobs_in(*all);
        letters.retain(|b| b.height() > 0.4 * all.height());
        let (first, last) = (letters.first().unwrap_or(all), letters.last().unwrap_or(all));
        let from = |x: usize, y: usize| (x0 - x as i32, y0 - y as i32);
        Look {
            width,
            height,
            values,
            first: from(first.x0, first.y1),
            top: from(first.x0, first.y0),
            last: from(last.x1, last.y1),
        }
    }

    /// Where the picture can be if this ink is its first letter, or its last one. The other one can be connected with
    /// something else.
    fn places(&self, m: &Margin, b: &Blob) -> Vec<(i32, i32)> {
        let from = |x: usize, y: usize, by: (i32, i32)| (x as i32 + by.0, y as i32 + by.1);
        // The words can reach into the staff, where the paper ends.
        if b.y1 >= m.height {
            return vec![from(b.x0, b.y0, self.top)];
        }
        vec![from(b.x0, b.y1, self.first), from(b.x1, b.y1, self.last)]
    }

    /// Share of the picture that is not on the paper if it begins in this row
    fn hidden(&self, m: &Margin, y: i32) -> f32 {
        let end = y + self.height as i32 - Self::EDGE as i32;
        let missing = (end - m.height as i32).max(0) + (-(y + Self::EDGE as i32)).max(0);
        missing as f32 / self.height as f32
    }

    /// The box around the ink if the picture is here
    fn at(&self, (x, y): (i32, i32)) -> Blob {
        let edge = Self::EDGE as i32;
        let place = |v: i32| v.max(0) as usize;
        Blob {
            x0: place(x + edge),
            x1: place(x + self.width as i32 - edge),
            y0: place(y + edge),
            y1: place(y + self.height as i32 - edge),
        }
    }

    /// 1 if it is the same picture, about 0 for others. `step`: only each second pixel and so on
    fn likeness(&self, m: &Margin, (x, y): (i32, i32), step: usize) -> f32 {
        /// At most so much of it can be hidden.
        const HIDDEN: f32 = 0.4;
        let hidden = self.hidden(m, y);
        if hidden > HIDDEN {
            return 0.0;
        }
        let (mut sum, mut squares, mut both, mut norm, mut n) = (0.0, 0.0, 0.0, 0.0, 0.0);
        let mut all = 0.0;
        for v in (0..self.height).step_by(step) {
            if hidden > 0.0 && !(0..m.height as i32).contains(&(y + v as i32)) {
                continue;
            }
            for u in (0..self.width).step_by(step) {
                let (ink, own) = (m.at(x + u as i32, y + v as i32), self.values[v * self.width + u]);
                sum += ink;
                squares += ink * ink;
                both += ink * own;
                norm += own * own;
                all += own;
                n += 1.0;
            }
        }
        // The mean of all values is 0, but not that of a part.
        if hidden > 0.0 {
            both -= sum * all / n;
            norm -= all * all / n;
        }
        both / ((squares - sum * sum / n).max(1e-6) * norm).sqrt()
    }

    /// The best place near this one, and how much it looks like the picture there
    fn find(&self, m: &Margin, (x, y): (i32, i32)) -> (f32, (i32, i32)) {
        const PROMISING: f32 = 0.4;
        let best = |places: &mut dyn Iterator<Item = (i32, i32)>, step: usize| {
            let all = places.map(|p| (self.likeness(m, p, step), p));
            all.max_by(|a, b| a.0.total_cmp(&b.0)).expect("some places")
        };
        let around = |(x, y): (i32, i32), by: [i32; 3]| by.into_iter().flat_map(move |v| by.map(|u| (x + u, y + v)));
        let rough = best(&mut around((x, y), [-2, 0, 2]), 2);
        if rough.0 < PROMISING {
            return rough;
        }
        let near = best(&mut around(rough.1, [-1, 0, 1]), 1);
        best(&mut around(near.1, [-1, 0, 1]), 1)
    }
}

/// The terms of a line that can stand alone or beside each other
fn phrases(line: &TextLine, s: f32) -> Vec<Phrase> {
    let parts = &line.parts;
    let mut out = Vec::new();
    let mut k = 0;
    while k < parts.len() {
        let end = k + parts[k..].iter().take_while(|p| p.clear).count();
        let run = &parts[k..end];
        let readings: Vec<&Reading> = run.iter().filter_map(|p| p.reading.as_ref()).collect();
        let mut text: Vec<String> = readings.iter().map(|r| r.text.clone()).collect();
        // Small capitals all look the same in a word without a large one.
        if text.iter().any(|t| t.contains(char::is_lowercase)) {
            let between = text.iter_mut().zip(&readings).filter(|(_, r)| r.is_between());
            between.for_each(|(t, _)| *t = t.to_lowercase());
        }
        // Beside other words, it is more likely part of a sentence. Only the speed often stands behind it.
        let is_word = |p: &&Part| {
            let w = &p.words;
            !p.clear && !p.is_curve && w.letters.len() > 1 && w.all.width() > 1.2 * s && w.height() > 0.6 * s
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
        // The rest of what stands in parentheses could not be read.
        let count = |c: char| text.iter().filter(|t| t.contains(c)).count();
        let incomplete = incomplete || count('(') != count(')');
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
pub(crate) fn lines(blobs: &[Blob], s: f32) -> Vec<Vec<Words>> {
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
        // How far it is above the letters, if it belongs to them
        let above = |o: &Vec<Blob>| {
            let all = o.iter().copied().reduce(Blob::with).expect("not empty");
            let (x, y) = ((d.x0 + d.x1) as f32 / 2.0, (d.y0 + d.y1) as f32 / 2.0);
            let within = x > all.x0 as f32 && x < all.x1 as f32 + LETTERS * s + d.width();
            let above = (all.y0 as f32 - y).max(0.0);
            (within && above < ABOVE * s && y < all.y1 as f32).then_some(above)
        };
        // A period is not the dot of an i in the next line.
        let near = open.iter_mut().filter_map(|o| Some((above(o)?, o)));
        if let Some((_, o)) = near.min_by(|a, b| a.0.total_cmp(&b.0)) {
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

    const SPACING: usize = 12;

    /// Paper with lines of text at a staff spacing as large as an `x`
    fn print(font: usize, texts: &[&str]) -> Margin {
        print_with(&fonts()[font], texts)
    }

    fn print_with(letters: &[Letter], texts: &[&str]) -> Margin {
        const HEIGHT: usize = 42;
        const BASELINE: usize = 30;
        let (width, height) = (1200, HEIGHT * texts.len());
        let mut ink = vec![0.0f32; width * height];
        for (n, text) in texts.iter().enumerate() {
            let mut x = 6;
            for c in text.chars() {
                let Some(l) = letters.iter().find(|l| l.char == c) else {
                    x += SPACING / 2;
                    continue;
                };
                for (i, v) in l.ink.iter().enumerate() {
                    let y = (n * HEIGHT + BASELINE) as i32 - l.top + (i / l.width) as i32;
                    ink[y as usize * width + x + i % l.width] = *v;
                }
                x += l.width + 1;
            }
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

    fn text_lines(m: &Margin) -> Vec<TextLine> {
        let reader = Reader::new();
        let all = lines(&m.blobs(), m.spacing);
        let line = |l: &Vec<Words>| TextLine {
            margin: 0,
            system: 0,
            parts: parts(&reader, m, l),
        };
        all.iter().map(line).collect()
    }

    fn read_line(font: usize, text: &str) -> Vec<String> {
        let m = print(font, &[text]);
        let read = text_lines(&m);
        read.iter()
            .flat_map(|l| phrases(l, m.spacing))
            .map(|(text, ..)| text)
            .collect()
    }

    #[test]
    fn terms_on_the_other_side_of_the_lyrics() {
        let staves = [crate::drawing::Drawing::staff().views()[0].staff.clone()];
        let height = |x: f32, above: bool| staves[0].center_y(x) + if above { -80.0 } else { 80.0 };
        let syllable = |x: f32, above: bool| Syllable {
            number: None,
            staff: 0,
            verse: 0,
            text: "la".to_string(),
            syllabic: crate::lyrics::Syllabic::Single,
            hyphen: false,
            hyphens: Vec::new(),
            x,
            y: height(x, above),
            half_width: 15.0,
            half_height: 10.0,
            head: Some(0),
            score: 1.0,
            manual: false,
            added: false,
            held: None,
            extender: None,
        };
        let term = Direction {
            staff: 0,
            text: "Tutti".to_string(),
            framed: false,
            x: 320.0,
            y: height(320.0, true),
            half_width: 40.0,
            half_height: 10.0,
            score: 1.0,
            manual: false,
        };
        // `below`: so many syllables are on the other side
        let left = |below: usize| {
            let lower = (0..below).map(|k| syllable(200.0 + 60.0 * k as f32, false));
            let mut all: Vec<Syllable> = lower.chain([300.0, 340.0].map(|x| syllable(x, true))).collect();
            without_terms(&mut all, std::slice::from_ref(&term), &staves);
            all.len()
        };
        assert_eq!((left(6), left(1)), (6, 3));
    }

    #[test]
    fn letters_of_rehearsal_marks_are_no_chords() {
        let mark = |framed: bool| Direction {
            staff: 0,
            text: "A".to_string(),
            framed,
            x: 100.0,
            y: 50.0,
            half_width: 20.0,
            half_height: 20.0,
            score: 1.0,
            manual: false,
        };
        let chord = |x: f32, added: bool| ChordSymbol {
            staff: 0,
            text: "A".to_string(),
            left: x - 5.0,
            x,
            y: 52.0,
            half_width: 5.0,
            half_height: 8.0,
            score: 1.0,
            on: None,
            added,
        };
        let left = |framed: bool, added: bool| {
            let mut chords = vec![chord(101.0, added), chord(160.0, false)];
            without_marks(&mut chords, &[mark(framed)]);
            chords.len()
        };
        assert_eq!((left(true, false), left(false, false), left(true, true)), (1, 2, 2));
    }

    #[test]
    fn the_same_print_is_the_same_word() {
        let m = print(3, &["cresc.", "cresc.", "dim.", "poco cresc."]);
        let read = text_lines(&m);
        let first = phrases(&read[0], m.spacing).remove(0);
        assert_eq!(first.0, "cresc.");
        let blobs = m.blobs();
        // The other lines were hard to read. Beside an unknown word, it can have another meaning.
        let unknown: Vec<TextLine> = read
            .into_iter()
            .map(|mut l| {
                l.parts.iter_mut().for_each(|p| (p.clear, p.reading) = (false, None));
                l
            })
            .collect();
        let found = repeated(&[(0, first.clone())], &unknown, &[(&m, &blobs)], 0.78);
        assert_eq!(found.len(), 1);
        let (_, (text, all, _)) = &found[0];
        assert!(text == "cresc." && (all.width() - first.1.width()).abs() < 3.0);
        assert!((42..84).contains(&all.y0));
    }

    #[test]
    fn a_probable_word_that_is_certain_elsewhere() {
        let m = print(3, &["cresc.", "cresc."]);
        let mut read = text_lines(&m);
        let all = read.iter().flat_map(|l| phrases(l, m.spacing));
        let cresc: Vec<(usize, Phrase)> = all.map(|p| (0, p)).take(1).collect();
        for l in &mut read[1..2] {
            l.parts[0].clear = false;
            let reading = l.parts[0].reading.as_mut().unwrap();
            (reading.score, reading.other, reading.free) = (0.28, 0.14, 0.33);
        }
        let blobs = m.blobs();
        let found = |known: &[(usize, Phrase)]| frequent(known, &read[1..2], &[(&m, &blobs)]);
        let words = found(&cresc);
        assert!(words.len() == 1 && words[0].1.0 == "cresc." && words[0].1.1.y0 > 42);
        // Already known
        assert!(found(&[cresc, words].concat()).is_empty());
    }

    /// Finds the first word again among the others, which were hard to read.
    fn found_again(m: &Margin) -> Vec<Blob> {
        let all = text_lines(m);
        let first = all
            .iter()
            .flat_map(|l| phrases(l, m.spacing))
            .min_by_key(|p| p.1.y0)
            .unwrap();
        let found = repeated(&[(0, first)], &[], &[(m, &m.blobs())], 0.78);
        found.into_iter().map(|(_, (_, all, _))| all).collect()
    }

    #[test]
    fn a_word_can_touch_a_curve() {
        let mut m = print(3, &["rit.", "rit."]);
        // A slur that ends in the first letter of the second line
        for x in 0..14 {
            (62..64).for_each(|y| m.ink[y * m.width + x] = 1.0);
        }
        let found = found_again(&m);
        assert!(found.len() == 1 && found[0].x0.abs_diff(6) < 3, "{found:?}");
    }

    #[test]
    fn a_line_can_run_across_a_word() {
        let plain = print(3, &["cresc.", "cresc."]);
        let word = found_again(&plain)[0];
        // So wide that hardly enough is left of the word, and only within the word or beyond it
        let found = |width: usize, beyond: usize| {
            let mut m = plain.clone();
            let x = (word.x0 + word.x1) / 2;
            for y in word.y0 - beyond..word.y1 + beyond {
                (x..x + width).for_each(|x| m.ink[y * m.width + x] = 1.0);
            }
            found_again(&m).len()
        };
        let widths: Vec<usize> = (1..12).filter(|&w| found(w, 9) > found(w, 0)).collect();
        assert!(!widths.is_empty());
        assert_eq!(found(20, 9), 0);
    }

    #[test]
    fn a_word_can_reach_into_the_staff() {
        let whole = print(3, &["cresc.", "cresc."]);
        let cut = |rows: usize| Margin {
            height: whole.height - rows,
            ink: whole.ink[..(whole.height - rows) * whole.width].to_vec(),
            ..whole.clone()
        };
        // The baseline is 12 rows above the lower end.
        assert_eq!(found_again(&cut(16)).len(), 1);
        // Too little is left of it.
        assert!(found_again(&cut(21)).is_empty());
    }

    fn read_text(m: &Margin) -> Vec<String> {
        let mut read = Vec::new();
        for l in text_lines(m) {
            read.extend(phrases(&l, m.spacing).into_iter().map(|p| p.0));
        }
        read
    }

    #[test]
    fn voices_in_capitals() {
        assert_eq!(read_text(&print(2, &["TENORS"])), ["TENORS"]);
        // Other words in capitals, and a small one alone
        assert!(read_text(&print(2, &["NIGHT", "HARBOR", "OR"])).is_empty());
        // Small letters with the shape of capitals
        let own = &fonts()[1];
        let small = own.iter().filter(|l| l.char.is_ascii_uppercase()).map(|l| Letter {
            char: l.char.to_ascii_lowercase(),
            ..smaller(l, 0.7)
        });
        let letters: Vec<Letter> = own
            .iter()
            .filter(|l| !l.char.is_lowercase())
            .cloned()
            .chain(small)
            .collect();
        assert_eq!(read_text(&print_with(&letters, &["Chorus."])), ["Chorus."]);
        assert_eq!(
            read_text(&print_with(&letters, &["Alto  (or  Bass)  Solo."])),
            ["Alto (or Bass) Solo."]
        );
    }

    #[test]
    fn words_can_be_small_beside_the_staff() {
        let read = |size: f32| {
            let m = print(1, &["dolce"]);
            read_text(&Margin {
                spacing: m.spacing / size,
                ..m
            })
        };
        assert_eq!(read(0.55), ["dolce"]);
        assert!(read(0.45).is_empty());
    }

    #[test]
    fn half_a_parenthesis_is_incomplete() {
        assert_eq!(read_text(&print(1, &["(dolce)"])), ["(dolce)"]);
        assert!(read_text(&print(1, &["(dolce"])).is_empty());
    }

    #[test]
    fn initials_stand_at_several_staves() {
        let m = print(1, &["S.", "B."]);
        let parts: Vec<Part> = text_lines(&m).into_iter().flat_map(|l| l.parts).collect();
        let voices: Vec<_> = parts
            .iter()
            .map(|p| p.reading.as_ref().unwrap().initials().unwrap())
            .collect();
        assert_eq!(voices, [(0, 0), (3, 3)]);
        // One of them alone could be anything.
        assert!(parts.iter().all(|p| !p.clear));
        let place = |margin: usize, voice: usize, x: f32| Initials {
            system: 0,
            margin,
            voices: (voices[voice].0, voices[voice].1),
            x,
        };
        let (high, low) = (place(1, 0, 50.0), place(2, 1, 55.0));
        assert!(high.goes_with(&low, 12.0) && low.goes_with(&high, 12.0));
        assert!(!place(2, 0, 50.0).goes_with(&place(1, 1, 50.0), 12.0));
        assert!(!high.goes_with(&place(2, 1, 300.0), 12.0));
    }

    #[test]
    fn a_second_line_continues_the_first_one() {
        let at = |y0: usize| Blob {
            x0: 10,
            x1: 90,
            y0,
            y1: y0 + 20,
        };
        let one = |text: &str, y: usize| (0, (text.to_string(), at(y), 0.5));
        let mut read = vec![one("SOPRANOS", 0), one("and ALTOS", 30)];
        join_lines(&mut read);
        assert!(read.len() == 1 && read[0].1.0 == "SOPRANOS and ALTOS" && read[0].1.1.y1 == 50);
        let mut read = vec![one("SOPRANOS", 0), one("and ALTOS", 80)];
        join_lines(&mut read);
        assert_eq!(read.len(), 2);
    }

    #[test]
    fn organ() {
        assert_eq!(read_line(1, "Ch."), ["Ch."]);
        assert_eq!(read_line(1, "Gt. both hands."), ["Gt. both hands."]);
        // In italics whose "w" has a closed bowl
        assert_eq!(read_text(&print_with(&old_italic(), &["Sw."])), ["Sw."]);
        for other in ["Chr.", "Oh,", "On.", "both"] {
            assert_eq!(read_line(1, other), Vec::<String>::new(), "{other}");
        }
    }

    /// Twice the mean of each pixel and its neighbors, and more contrast again
    fn blurred(mut m: Margin, contrast: f32) -> Margin {
        for _ in 0..2 {
            let sharp = m.clone();
            let pixel = |i: usize| {
                let (x, y) = ((i % m.width) as i32, (i / m.width) as i32);
                let around = (-1..=1).flat_map(|v| (-1..=1).map(move |u| (u, v)));
                around.map(|(u, v)| sharp.at(x + u, y + v)).sum::<f32>() / 9.0
            };
            m.ink = (0..m.ink.len()).map(pixel).collect();
        }
        m.ink.iter_mut().for_each(|v| *v = (contrast * *v).min(1.0));
        m
    }

    #[test]
    fn reads_blurred_words() {
        for font in [1, 3] {
            let word = |m: &Margin| Words::new(&m.blobs()).unwrap();
            let sharp = print(font, &["cresc."]);
            assert!(!is_blurred(&sharp, &word(&sharp)));
            let m = blurred(sharp, 1.5);
            assert!(is_blurred(&m, &word(&m)));
            // Sharp letters explain nothing of it.
            assert!(Reader::new().read_with_edge(&m, &word(&m), BOOK).is_none());
            assert_eq!(read_text(&m), ["cresc."]);
        }
    }

    #[test]
    fn keeps_what_sharp_letters_read() {
        let m = blurred(print(3, &["cresc."]), 2.0);
        let words = Words::new(&m.blobs()).unwrap();
        assert!(is_blurred(&m, &words));
        let reader = Reader::new();
        let own = reader.read(&m, &words);
        assert!(own.is_some_and(|r| r.is_likely() && r.plain() == "cresc."));
        assert!(reader.soft.get().is_none());
    }

    #[test]
    fn a_letter_alone_is_no_word() {
        // The gap after the first letter is wider than usual.
        let m = print(3, &["A ndante"]);
        let read: Vec<Phrase> = text_lines(&m).iter().flat_map(|l| phrases(l, m.spacing)).collect();
        assert!(read.len() == 1 && read[0].0 == "Andante", "{read:?}");
    }

    #[test]
    fn slope_of_joined_letters() {
        // A long bar that falls by one pixel in ten
        let (width, height) = (120, 60);
        let mut ink = vec![0.0; width * height];
        for x in 6..100 {
            (20 + x / 10..32 + x / 10).for_each(|y| ink[y * width + x] = 1.0);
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
        let one = Words::new(&m.blobs()).unwrap();
        assert_eq!(one.letters.len(), 1);
        assert!(level(&m, &one).height() < 0.8 * one.height());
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
                "unison",
                "melody",
                "mel.",
                "Echo",
                "Nachspiel",
                "Ausklang",
            ] {
                assert_eq!(read_line(font, text), [text], "font {font}");
            }
        }
    }

    #[test]
    fn stops_of_an_organ() {
        let letters = &prose_fonts()[3];
        for text in ["add to Ch. & Sw.", "(Gt. without Reeds.)"] {
            assert_eq!(read_text(&print_with(letters, &[text])), [text]);
        }
        let other = read_text(&print_with(letters, &["and to Ch. & Sw."]));
        assert!(other.len() == 1 && !other[0].contains("add"), "{other:?}");
        // Alone, these are no instructions.
        for text in ["&", "add", "with", "Reeds"] {
            assert!(read_text(&print_with(letters, &[text])).is_empty(), "{text}");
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
    fn letters_of_headings_can_stand_apart() {
        let m = print(0, &["Moderato"]);
        let line = lines(&m.blobs(), m.spacing).remove(0);
        assert_eq!(line.len(), 1);
        // Both halves are wide, and their gap is not much wider than those within them.
        let halves = line[0].letters.split_at(line[0].letters.len() / 2);
        let line = [halves.0, halves.1].map(|l| Words::new(l).expect("four letters"));
        assert!(line.iter().all(|w| w.all.width() > 3.0 * m.spacing));
        let read = parts(&Reader::new(), &m, &line);
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].reading.as_ref().map(|r| r.text.as_str()), Some("Moderato"));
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
        // A line close below it that begins farther to the left
        let mut both = word.to_vec();
        both.insert(0, blob(0, 30, 26, 38));
        let found = lines(&both, 12.0);
        assert_eq!(found.iter().map(|l| l[0].letters.len()).collect::<Vec<_>>(), [1, 5]);
    }
}

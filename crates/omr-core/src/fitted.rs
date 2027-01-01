//! Reads words whose letters have other proportions than those of the font of the page: figures, capitals and names in
//! another type. The ink is cut into pieces of letters, and each group of neighboring pieces is compared with the letters of
//! all fonts, stretched to its own box. The best row of letters is then searched among all these possibilities.

use crate::letters::{Fits, Font, HALO, Hit, Letter, Line, OVERLAP, dot, pair_price, print_one, shared};
use crate::reading::is_mixed;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

/// Columns and rows of the small images that are compared first
const GRID: (usize, usize) = (9, 12);

/// A letter of one of the fonts, and a small image of it that fills its box
struct Template {
    letter: Letter,
    grid: Vec<f32>,
}

/// The letters of all fonts
pub(crate) struct Templates(Vec<Template>);

/// The letters of all fonts as they are printed on a page
pub(crate) struct Printer {
    templates: &'static Templates,
    look: Look,
    /// By number, width and height. The same sizes come again and again.
    done: RefCell<HashMap<(usize, usize, usize), Rc<Printed>>>,
}

/// With the ink of the letter, see [`Letter::energy`]
struct Printed {
    letter: Letter,
    energy: f32,
}

impl Printer {
    pub(crate) fn new(templates: &'static Templates, look: Look) -> Printer {
        let done = RefCell::default();
        Printer { templates, look, done }
    }

    /// With the bottom at the baseline
    fn print(&self, template: usize, width: usize, height: usize) -> Rc<Printed> {
        let print = || {
            let letter = &self.templates.0[template].letter;
            let image = Image {
                width: letter.width,
                ink: &letter.ink,
            };
            let stretched = Letter {
                top: height as i32,
                width,
                height,
                ink: image.scaled((0, letter.width), (0, letter.height), (width, height)),
                ..letter.clone()
            };
            let letter = print_one(&stretched, self.look.edge, self.look.bold);
            let energy = letter.energy();
            Rc::new(Printed { letter, energy })
        };
        let mut done = self.done.borrow_mut();
        done.entry((template, width, height)).or_insert_with(print).clone()
    }
}

impl Templates {
    pub(crate) fn new(fonts: &[Vec<Letter>]) -> Templates {
        let all = fonts.iter().flatten().map(|l| {
            let image = Image {
                width: l.width,
                ink: &l.ink,
            };
            Template {
                letter: l.clone(),
                grid: image.grid((0, l.width), (0, l.height)),
            }
        });
        Templates(all.collect())
    }
}

/// Ink with its width
#[derive(Clone, Copy)]
struct Image<'a> {
    width: usize,
    ink: &'a [f32],
}

impl Image<'_> {
    /// The part between these columns and rows with another size
    fn scaled(&self, (x0, x1): (usize, usize), (y0, y1): (usize, usize), (w, h): (usize, usize)) -> Vec<f32> {
        let spans = |from: usize, to: usize, count: usize| {
            let step = (to - from) as f32 / count as f32;
            let span = move |i: usize| (from as f32 + i as f32 * step, from as f32 + (i + 1) as f32 * step);
            (0..count).map(span).collect::<Vec<_>>()
        };
        let weights = |(a, b): (f32, f32)| {
            let last = (b.ceil() as usize).max(a as usize + 1);
            (a as usize..last).map(move |k| (k, (b.min(k as f32 + 1.0) - a.max(k as f32)).max(0.0) / (b - a)))
        };
        let columns: Vec<Vec<(usize, f32)>> = spans(x0, x1, w).into_iter().map(|s| weights(s).collect()).collect();
        let mut out = Vec::with_capacity(w * h);
        for row in spans(y0, y1, h) {
            let rows: Vec<(usize, f32)> = weights(row).filter(|r| r.0 < y1).collect();
            for c in &columns {
                let one = |&(y, v): &(usize, f32)| {
                    let line = &self.ink[y * self.width..][..self.width];
                    v * c.iter().filter(|c| c.0 < x1).map(|&(x, u)| u * line[x]).sum::<f32>()
                };
                out.push(rows.iter().map(one).sum());
            }
        }
        out
    }

    /// Small image without its mean, of length 1
    fn grid(&self, columns: (usize, usize), rows: (usize, usize)) -> Vec<f32> {
        let mut out = blurred(&self.scaled(columns, rows, GRID));
        let mean = out.iter().sum::<f32>() / out.len() as f32;
        out.iter_mut().for_each(|v| *v -= mean);
        let length = out.iter().map(|v| v * v).sum::<f32>().sqrt().max(0.01);
        out.iter_mut().for_each(|v| *v /= length);
        out
    }
}

/// Small shifts of the strokes matter less.
fn blurred(ink: &[f32]) -> Vec<f32> {
    let (w, h) = (GRID.0 as i32, GRID.1 as i32);
    let at = |x: i32, y: i32| ink[(y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize];
    let one = |i: i32| {
        let (x, y) = (i % w, i / w);
        let beside = at(x - 1, y) + at(x + 1, y) + at(x, y - 1) + at(x, y + 1);
        (2.0 * at(x, y) + beside) / 6.0
    };
    (0..w * h).map(one).collect()
}

/// A part of a word that no letter has only a part of
#[derive(Clone, Debug)]
pub(crate) struct Atom {
    /// Columns
    x0: usize,
    x1: usize,
    /// Its ink in the line, which other atoms can stand above or below
    ink: Vec<f32>,
}

const INK: f32 = 0.3;

fn columns_of(ink: &[f32], width: usize) -> Option<(usize, usize)> {
    let dark = |x: &usize| ink.iter().skip(*x).step_by(width).any(|v| *v > INK);
    Some(((0..width).find(dark)?, (0..width).rev().find(dark)? + 1))
}

/// Cuts connected pieces at their thinnest columns. `pieces`: the ink of each one in the line
pub(crate) fn atoms(pieces: Vec<Vec<f32>>, width: usize) -> Vec<Atom> {
    /// Narrower ones are one letter at most.
    const NARROW: usize = 9;
    /// Narrowest part of a letter
    const PART: usize = 3;
    // Dots belong to what stands below them.
    let mut whole: Vec<Atom> = Vec::new();
    let mut all: Vec<Atom> = pieces
        .into_iter()
        .filter_map(|ink| {
            let (x0, x1) = columns_of(&ink, width)?;
            Some(Atom { x0, x1, ink })
        })
        .collect();
    all.sort_by_key(|a| (a.x0, a.x1));
    for a in all {
        let same = whole.last_mut().filter(|b| {
            let common = b.x1.min(a.x1).saturating_sub(a.x0);
            2 * common > (a.x1 - a.x0).min(b.x1 - b.x0)
        });
        match same {
            Some(b) => {
                b.ink.iter_mut().zip(&a.ink).for_each(|(p, q)| *p = p.max(*q));
                b.x1 = b.x1.max(a.x1);
            }
            None => whole.push(a),
        }
    }
    let mut out = Vec::new();
    for a in whole {
        if a.x1 - a.x0 <= NARROW {
            out.push(a);
            continue;
        }
        let column = |x: usize| a.ink.iter().skip(x).step_by(width).sum::<f32>();
        let ink: Vec<f32> = (a.x0..a.x1).map(column).collect();
        let usual = ink.iter().sum::<f32>() / ink.len() as f32;
        // Local minima, the thinnest first
        let mut cuts: Vec<usize> = (PART..ink.len() - PART + 1)
            .filter(|&i| {
                let near = &ink[i.saturating_sub(2)..(i + 2).min(ink.len())];
                let least = near.iter().copied().fold(f32::MAX, f32::min);
                ink[i - 1].min(ink[i]) <= least + 0.01 && ink[i - 1] + ink[i] < 1.7 * usual
            })
            .collect();
        cuts.sort_by(|&p, &q| (ink[p - 1] + ink[p]).total_cmp(&(ink[q - 1] + ink[q])));
        let mut kept: Vec<usize> = Vec::new();
        for c in cuts {
            if kept.iter().all(|k| k.abs_diff(c) >= PART) {
                kept.push(c);
            }
        }
        kept.sort_unstable();
        kept.push(ink.len());
        let mut from = 0;
        for to in kept {
            let (x0, x1) = (a.x0 + from, a.x0 + to);
            let own = |(i, v): (usize, &f32)| if (x0..x1).contains(&(i % width)) { *v } else { 0.0 };
            out.push(Atom {
                x0,
                x1,
                ink: a.ink.iter().enumerate().map(own).collect(),
            });
            from = to;
        }
    }
    out
}

/// A letter in its place
#[derive(Clone)]
pub(crate) struct Arc {
    letter: Letter,
    x: usize,
    gain: f32,
    /// Was it stretched to the box of its ink?
    stretched: bool,
}

/// How the letters of a page are printed: weight of the neighbors of a pixel, thickness, and width compared with the fonts
#[derive(Clone, Copy, Debug)]
pub(crate) struct Look {
    pub(crate) edge: f32,
    pub(crate) bold: f32,
    pub(crate) width: f32,
}

/// A possible text of a word with its letters
pub(crate) struct Fitted {
    pub(crate) text: String,
    pub(crate) letters: Vec<Letter>,
    pub(crate) hits: Vec<Hit>,
    /// So many letters were stretched to the box of their ink.
    pub(crate) stretched: usize,
}

/// Highest price of a letter whose box is unusual, see [`shape_price`]
const MAX_PRICE: f32 = 14.0;

/// How unusual the box of a letter is. All in pixels, with the baseline at 0
fn shape_price(l: &Letter, (top, bottom): (i32, i32), width: usize, look: Look) -> f32 {
    let (a, b) = ((top - l.top) as f32, (bottom - l.top + l.height as i32) as f32);
    // Capitals and figures differ in height from font to font, but small letters do not.
    let free = if l.char.is_uppercase() || l.char.is_ascii_digit() {
        2.5
    } else {
        1.3
    };
    let usual = l.width as f32 * look.width;
    let wide = (width as f32 + 1.0) / (usual + 1.0);
    0.8 * ((a / free).powi(2) + (b / 1.3).powi(2)) + 14.0 * wide.ln().powi(2)
}

/// The most likely letters for each group of neighboring atoms
fn arcs(line: &Line, atoms: &[Atom], printer: &Printer) -> Vec<Arc> {
    /// Largest number of atoms in a letter, and widest letter
    const MOST: usize = 4;
    const WIDE: usize = 27;
    /// Letters of the first comparison, and those that are kept
    const TRIED: usize = 14;
    const FITTED: usize = 7;
    /// Difference to the best one in the first comparison
    const CLOSE: f32 = 0.3;
    let base = line.baseline + line.dy;
    let mut out: Vec<Arc> = Vec::new();
    for from in 0..atoms.len() {
        let mut ink = vec![0.0f32; line.ink.len()];
        for to in from + 1..=(from + MOST).min(atoms.len()) {
            let atom = &atoms[to - 1];
            ink.iter_mut().zip(&atom.ink).for_each(|(p, q)| *p = p.max(*q));
            let Some((x0, x1)) = columns_of(&ink, line.width) else {
                continue;
            };
            if x1 - x0 > WIDE {
                break;
            }
            let dark = |y: &usize| ink[y * line.width + x0..y * line.width + x1].iter().any(|v| *v > INK);
            let Some(y0) = (0..line.height).find(dark) else {
                continue;
            };
            let y1 = (0..line.height).rev().find(dark).unwrap_or(y0) + 1;
            let (top, bottom) = (base - y0 as i32, base - y1 as i32);
            let image = Image {
                width: line.width,
                ink: &ink,
            };
            let grid = image.grid((x0, x1), (y0, y1));
            let mut tried: Vec<(f32, usize)> = Vec::new();
            for (i, t) in printer.templates.0.iter().enumerate() {
                let price = shape_price(&t.letter, (top, bottom), x1 - x0, printer.look);
                if price > MAX_PRICE {
                    continue;
                }
                let same = dot(&t.grid, &grid);
                tried.push((same - 0.03 * price, i));
            }
            tried.sort_by(|a, b| b.0.total_cmp(&a.0));
            let least = tried.first().map_or(0.0, |t| t.0 - CLOSE);
            let shape = Shape {
                line,
                columns: (x0, x1),
                rows: (top, bottom),
                printer,
            };
            // Many others look like an "I", which stands in words of capitals, and the first comparison says little about
            // plain strokes.
            let stroke = |t: &(f32, usize)| printer.templates.0[t.1].letter.char == 'I';
            let capital = tried
                .iter()
                .position(stroke)
                .filter(|i| *i >= TRIED || tried[*i].0 <= least);
            let capital = capital.map(|i| tried[i]);
            // The first try of each letter, and then the best ones with other sizes
            let tried = tried.into_iter().take(TRIED).take_while(|t| t.0 > least);
            let tried = tried.chain(capital);
            let mut first: Vec<(f32, usize)> = tried.map(|(_, t)| (shape.first(t).0, t)).collect();
            first.sort_by(|a, b| b.0.total_cmp(&a.0));
            let capital = first.iter().skip(FITTED).copied().find(stroke);
            let mut found: Vec<Arc> = Vec::new();
            for (_, t) in first.into_iter().take(FITTED).chain(capital) {
                let (gain, letter, x) = shape.fitted(t);
                match found.iter_mut().find(|a| a.letter.char == letter.char) {
                    Some(a) if a.gain >= gain => (),
                    Some(a) => (a.gain, a.letter, a.x) = (gain, letter, x),
                    None => found.push(Arc {
                        letter,
                        x,
                        gain,
                        stretched: true,
                    }),
                }
            }
            found.retain(|a| a.gain > 0.0);
            found.sort_by(|a, b| b.gain.total_cmp(&a.gain));
            out.extend(found);
        }
    }
    out
}

/// Place of a letter, judging by its ink
struct Shape<'a> {
    line: &'a Line,
    columns: (usize, usize),
    /// Heights of its top and its bottom above the baseline
    rows: (i32, i32),
    printer: &'a Printer,
}

impl Shape<'_> {
    /// The letter with this width and these heights at the best one of some columns: the ink that it explains minus the price
    /// of its shape, and the column
    fn at(
        &self,
        template: usize,
        width: usize,
        rows: (i32, i32),
        columns: std::ops::RangeInclusive<i32>,
    ) -> (f32, Rc<Printed>, i32, usize) {
        let printed = self.printer.print(template, width, (rows.0 - rows.1).max(1) as usize);
        let first = self.columns.0 as i32 - HALO as i32;
        let places = columns.filter_map(|d| usize::try_from(first + d).ok());
        let places = places.filter(|x| x + printed.letter.width <= self.line.width);
        let gains = places.map(|x| (printed.letter.explains(printed.energy, self.line, x, rows.1), x));
        let (gain, x) = gains.max_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or((f32::MIN, 0));
        let letter = &self.printer.templates.0[template].letter;
        let price = shape_price(letter, rows, width, self.printer.look);
        (gain - price, printed, rows.1, x)
    }

    fn first(&self, template: usize) -> (f32, Rc<Printed>, i32, usize) {
        self.at(template, self.columns.1 - self.columns.0, self.rows, -1..=1)
    }

    /// The same with the best size near the box
    fn fitted(&self, letter: usize) -> (f32, Letter, usize) {
        let width = self.columns.1 - self.columns.0;
        let (top, bottom) = self.rows;
        let all = [
            self.first(letter),
            self.at(letter, width + 1, self.rows, -1..=0),
            self.at(letter, (width - 1).max(1), self.rows, 0..=1),
            self.at(letter, width, (top - 1, bottom), 0..=0),
            self.at(letter, width, (top, bottom + 1), 0..=0),
        ];
        let [mut best, others @ ..] = all;
        for other in others {
            if other.0 > best.0 {
                best = other;
            }
        }
        let (gain, printed, raised, x) = best;
        let letter = Letter {
            top: printed.letter.top + raised,
            ..printed.letter.clone()
        };
        (gain, letter, x)
    }
}

/// The letters of a font where they fit best
fn arcs_of_font(line: &Line, font: &Font, fits: &Fits) -> Vec<Arc> {
    /// So many begin at each column at most.
    const KEPT: usize = 6;
    /// Share of its ink that a letter has to explain
    const LEAST: f32 = 0.15;
    let mut at: Vec<Vec<(f32, usize)>> = vec![Vec::new(); line.width + 1];
    for (i, l) in font.letters.iter().enumerate() {
        let gains = fits.of(i);
        let least = LEAST * l.energy();
        for (x, &g) in gains.iter().enumerate().filter(|g| *g.1 > least) {
            let beside = |x: Option<usize>| x.and_then(|x| gains.get(x)).is_none_or(|o| *o <= g);
            if beside(x.checked_sub(1)) && beside(Some(x + 1)) {
                at[x].push((g, i));
            }
        }
    }
    let mut out = Vec::new();
    for (x, mut all) in at.into_iter().enumerate() {
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        out.extend(all.into_iter().take(KEPT).map(|(gain, i)| Arc {
            letter: font.letters[i].clone(),
            x,
            gain,
            stretched: false,
        }));
    }
    out
}

/// The most likely texts of a word, and the most likely ones that consist of known `words`. `font`: the letters of the page
pub(crate) fn read_fitted(line: &Line, atoms: &[Atom], printer: &Printer, font: &Font, words: &Lexicon) -> Vec<Fitted> {
    let fits = Fits::new(line, font, line.dy);
    read_arcs(line.width, &all_arcs(line, atoms, printer, (font, &fits)), words)
}

/// All letters that a word can have. They are the same whatever is known, and take most of the time. `font`: the letters of
/// the page and the places where they fit
pub(crate) fn all_arcs(line: &Line, atoms: &[Atom], printer: &Printer, (font, fits): (&Font, &Fits)) -> Vec<Arc> {
    let mut arcs = arcs(line, atoms, printer);
    arcs.extend(arcs_of_font(line, font, fits));
    arcs.sort_by_key(|a| a.x + a.letter.width);
    arcs
}

/// See [`read_fitted`]
pub(crate) fn read_arcs(width: usize, arcs: &[Arc], words: &Lexicon) -> Vec<Fitted> {
    let mut out = search(width, arcs, None);
    for f in search(width, arcs, Some(words)) {
        if out.iter().all(|o| o.text != f.text) {
            out.push(f);
        }
    }
    out
}

/// Known words as a tree, in small letters
pub(crate) struct Lexicon(Vec<(BTreeMap<char, u32>, bool)>);

/// Which letters can follow in a word
#[derive(Clone, Copy, PartialEq)]
enum Case {
    /// None yet, or signs before the word
    Start,
    /// A capital, which can be followed by any letter
    Capital,
    Small,
    Capitals,
    /// Signs behind the word
    End,
}

type State = (u32, Case);

impl Lexicon {
    pub(crate) fn new<'a>(words: impl Iterator<Item = &'a str>) -> Lexicon {
        let mut nodes = vec![(BTreeMap::new(), false)];
        for word in words {
            let mut at = 0;
            for c in word.chars().flat_map(char::to_lowercase) {
                let new = nodes.len() as u32;
                at = *nodes[at].0.entry(c).or_insert(new) as usize;
                if at == new as usize {
                    nodes.push((BTreeMap::new(), false));
                }
            }
            nodes[at].1 = true;
        }
        Lexicon(nodes)
    }

    fn can_end(&self, (node, case): State) -> bool {
        case == Case::End || self.0[node as usize].1
    }

    /// The word goes on with this letter.
    fn next(&self, state: State, c: char) -> Option<State> {
        let (node, case) = state;
        if !c.is_alphabetic() && c != '’' {
            let before = case == Case::Start && "(„“\"".contains(c);
            let behind = case != Case::Start && self.can_end(state) && ".,;:!?)”“\"".contains(c);
            let another = case != Case::End && case != Case::Start && self.can_end(state) && "-–/".contains(c);
            return match () {
                () if before || another => Some((0, Case::Start)),
                () if behind => Some((0, Case::End)),
                () => None,
            };
        }
        let new = match (case, c.is_uppercase()) {
            (Case::Start, true) => Case::Capital,
            (Case::Capital | Case::Capitals, true) => Case::Capitals,
            (Case::Start | Case::Capital | Case::Small, false) => Case::Small,
            _ if c == '’' => case,
            _ => return None,
        };
        let small = c.to_lowercase().next()?;
        Some((*self.0[node as usize].0.get(&small)?, new))
    }
}

/// The best rows of letters. `words`: if only these are allowed
fn search(width: usize, arcs: &[Arc], words: Option<&Lexicon>) -> Vec<Fitted> {
    /// So many texts are kept for each letter and each column, and returned.
    const PER_LETTER: usize = 3;
    const PER_COLUMN: usize = 10;
    /// The best beginnings of known words are not always the most likely ones.
    const KNOWN_PER_COLUMN: usize = 30;
    const TEXTS: usize = 8;
    /// Price of a letter that is stretched, because many small ones can explain anything
    const STRETCHED: f32 = 1.0;
    /// Price of a small letter behind several capitals
    const MIXED: f32 = 3.0;
    struct Node {
        total: f32,
        /// Number of its text
        text: usize,
        arc: usize,
        before: Option<usize>,
        state: State,
    }
    let start = (0, Case::Start);
    let after = |state: State, c: char| words.map_or(Some(start), |w| w.next(state, c));
    let per_column = if words.is_some() { KNOWN_PER_COLUMN } else { PER_COLUMN };
    let price = pair_price;
    let mut nodes: Vec<Node> = Vec::new();
    // Each text once, so that numbers are compared instead of letters, and where a text goes on with a letter
    let mut texts: Vec<String> = vec![String::new()];
    let mut longer: HashMap<(usize, char), usize> = HashMap::new();
    // The nodes that end exactly at a column, and the best ones that end there or before
    let mut ending: Vec<Vec<usize>> = vec![Vec::new(); width + 1];
    let mut open: Vec<Vec<usize>> = vec![Vec::new(); width + 1];
    let mut next = 0;
    let best_of = |nodes: &[Node], mut all: Vec<usize>, count: usize| {
        all.sort_by(|&a, &b| nodes[b].total.total_cmp(&nodes[a].total));
        let mut kept: Vec<usize> = Vec::new();
        for k in all {
            if kept.len() < count && kept.iter().all(|&o| nodes[o].text != nodes[k].text) {
                kept.push(k);
            }
        }
        kept
    };
    for end in 1..=width {
        while let Some(arc) = arcs.get(next).filter(|a| a.x + a.letter.width == end) {
            let own = arc.gain - if arc.stretched { STRETCHED } else { 0.0 };
            let c = arc.letter.char;
            let mut new: Vec<(f32, Option<usize>, State)> = Vec::new();
            // Many nodes end with the same letter: the ink that it shares with this one if they overlap, and the price
            let mut twice: Vec<(usize, usize, f32)> = Vec::new();
            let mut prices: Vec<(usize, f32)> = Vec::new();
            new.extend(after(start, c).map(|state| (own - price(None, Some(c)), None, state)));
            if !arc.letter.initial {
                let far = open[arc.x].iter().map(|&k| (k, 0));
                let near = (1..=OVERLAP.min(arc.letter.width - 1)).flat_map(|o| {
                    let all = ending.get(arc.x + o).into_iter().flatten();
                    all.map(move |&k| (k, o))
                });
                for (k, o) in far.chain(near) {
                    let before = &nodes[k];
                    let Some(state) = after(before.state, c) else {
                        continue;
                    };
                    let last = &arcs[before.arc].letter;
                    let known = twice.iter().find(|t| (t.0, t.1) == (before.arc, o));
                    let twice = known.map(|t| t.2).unwrap_or_else(|| {
                        let sum = if o == 0 { 0.0 } else { shared(last, &arc.letter, o) };
                        twice.push((before.arc, o, sum));
                        sum
                    });
                    let known = prices.iter().find(|p| p.0 == before.arc);
                    let price = known.map(|p| p.1).unwrap_or_else(|| {
                        let price = price(Some(last.char), Some(c));
                        prices.push((before.arc, price));
                        price
                    });
                    let mixed = if is_mixed(&texts[before.text], c) { MIXED } else { 0.0 };
                    let total = before.total + own - twice - mixed - price;
                    new.push((total, Some(k), state));
                }
            }
            new.retain(|n| n.0 > 0.0);
            new.sort_by(|a, b| b.0.total_cmp(&a.0));
            new.truncate(if words.is_some() { per_column } else { PER_LETTER });
            for (total, before, state) in new {
                let start = before.map_or(0, |k| nodes[k].text);
                let text = *longer.entry((start, c)).or_insert_with(|| {
                    texts.push(format!("{}{c}", texts[start]));
                    texts.len() - 1
                });
                ending[end].push(nodes.len());
                nodes.push(Node {
                    total,
                    text,
                    arc: next,
                    before,
                    state,
                });
            }
            next += 1;
        }
        ending[end] = best_of(&nodes, std::mem::take(&mut ending[end]), per_column);
        let all = open[end - 1].iter().chain(&ending[end]).copied().collect();
        open[end] = best_of(&nodes, all, per_column);
    }
    let total = |k: usize| nodes[k].total - price(Some(arcs[nodes[k].arc].letter.char), None);
    let mut last = open.pop().unwrap_or_default();
    last.retain(|&k| words.is_none_or(|w| w.can_end(nodes[k].state)));
    last.sort_by(|&a, &b| total(b).total_cmp(&total(a)));
    let one = |&k: &usize| {
        let mut path: Vec<&Arc> = Vec::new();
        let mut next = Some(k);
        while let Some(k) = next {
            path.push(&arcs[nodes[k].arc]);
            next = nodes[k].before;
        }
        path.reverse();
        let hit = |(letter, a): (usize, &&Arc)| Hit {
            letter,
            x: a.x,
            gain: a.gain,
        };
        Fitted {
            text: texts[nodes[k].text].clone(),
            hits: path.iter().enumerate().map(hit).collect(),
            stretched: path.iter().filter(|a| a.stretched).count(),
            letters: path.into_iter().map(|a| a.letter.clone()).collect(),
        }
    };
    last.iter().take(TEXTS).map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::letters::{prose_fonts, sharpened};

    const BASE: usize = 24;
    const ROWS: usize = 32;

    /// A word of letters with their widths and heights above the baseline, and the ink of each one
    fn word(letters: &[(char, usize, usize)]) -> (Line, Vec<Vec<f32>>) {
        word_of(&prose_fonts()[0], letters)
    }

    fn word_of(font: &[Letter], letters: &[(char, usize, usize)]) -> (Line, Vec<Vec<f32>>) {
        let width = letters.iter().map(|l| l.1 + 1).sum::<usize>() + 5;
        let mut pieces = Vec::new();
        let mut x = 3;
        for &(char, w, h) in letters {
            let l = font.iter().find(|l| l.char == char).unwrap();
            let image = Image {
                width: l.width,
                ink: &l.ink,
            };
            let mut ink = vec![0.0; width * ROWS];
            for (row, y) in image
                .scaled((0, l.width), (0, l.height), (w, h))
                .chunks(w)
                .zip(BASE - h..)
            {
                ink[y * width + x..][..w].copy_from_slice(row);
            }
            pieces.push(ink);
            x += w + 1;
        }
        let sum = |i: usize| pieces.iter().map(|p| p[i]).sum();
        let ink = sharpened(&(0..width * ROWS).map(sum).collect::<Vec<f32>>(), width);
        let line = Line {
            width,
            height: ROWS,
            baseline: BASE as i32,
            dy: 0,
            faint: ink.clone(),
            ink,
        };
        (line, pieces)
    }

    fn texts(line: &Line, atoms: &[Atom]) -> Vec<String> {
        static TEMPLATES: std::sync::LazyLock<Templates> = std::sync::LazyLock::new(|| Templates::new(&prose_fonts()));
        let look = Look {
            edge: 0.0,
            bold: 1.0,
            width: 1.0,
        };
        let fitted = read_fitted(
            line,
            atoms,
            &Printer::new(&TEMPLATES, look),
            &Font::without_prices(Vec::new()),
            &Lexicon::new([].into_iter()),
        );
        fitted.into_iter().map(|f| f.text).collect()
    }

    #[test]
    fn figures_are_read_at_any_height() {
        // Those of the fonts are 16 to 18 pixels high.
        for h in [15, 17, 20] {
            let (line, pieces) = word(&[('1', 6, h), ('8', 9, h), ('7', 9, h), ('5', 9, h)]);
            let atoms = atoms(pieces, line.width);
            assert_eq!(texts(&line, &atoms).first().map(String::as_str), Some("1875"), "{h}");
        }
    }

    #[test]
    fn bold_letters_without_serifs_are_read() {
        let bold = &prose_fonts()[crate::letters::fonts().len()];
        for text in ["GARDEN", "Waltz"] {
            let size = |c: char| {
                bold.iter()
                    .find(|l| l.char == c)
                    .map(|l| (c, l.width, l.height))
                    .unwrap()
            };
            let (line, pieces) = word_of(bold, &text.chars().map(size).collect::<Vec<_>>());
            let atoms = atoms(pieces, line.width);
            assert_eq!(texts(&line, &atoms).first().map(String::as_str), Some(text));
        }
    }

    #[test]
    fn words_go_on_in_capitals() {
        // A lamp over narrow letters without serifs: the arms of the last one are hardly seen.
        let bold = &prose_fonts()[crate::letters::fonts().len()];
        let read = |text: &str, narrow: usize| {
            let size = |c: char| {
                let l = bold.iter().find(|l| l.char == c).unwrap();
                (c, l.width - narrow.min(l.width / 3), l.height)
            };
            let (line, pieces) = word_of(bold, &text.chars().map(size).collect::<Vec<_>>());
            texts(&line, &atoms(pieces, line.width))
                .first()
                .cloned()
                .unwrap_or_default()
        };
        for text in ["SHILLING", "SATB", "WINDMILL"] {
            for narrow in 0..4 {
                assert_eq!(read(text, narrow), text, "{narrow}");
            }
        }
    }

    #[test]
    fn small_letters_behind_capitals_have_to_fit_better() {
        let font = &prose_fonts()[0];
        // The last letter can be a "B", or a "b" that fits better.
        let text = |start: &str, better: f32| {
            let mut x = 0;
            let mut arcs: Vec<Arc> = Vec::new();
            for (char, gain) in start
                .chars()
                .map(|c| (c, 10.0))
                .chain([('B', 10.0), ('b', 10.0 + better)])
            {
                let letter = font.iter().find(|l| l.char == char).unwrap().clone();
                let width = letter.width;
                let stretched = false;
                arcs.push(Arc {
                    letter,
                    x,
                    gain,
                    stretched,
                });
                x += if char == 'B' { 0 } else { width };
            }
            arcs.sort_by_key(|a| a.x + a.letter.width);
            search(80, &arcs, None)[0].text.clone()
        };
        assert_eq!((text("SAT", 2.0), text("SAT", 5.0)), ("SATB".into(), "SATb".into()));
        assert_eq!(text("Sat", 2.0), "Satb");
    }

    #[test]
    fn known_words_go_on_as_they_begin() {
        let words = Lexicon::new(["river", "rive", "Hill", "it’s"].into_iter());
        let is_word = |text: &str| {
            let state = text.chars().try_fold((0, Case::Start), |state, c| words.next(state, c));
            state.is_some_and(|s| words.can_end(s))
        };
        for text in ["river", "River,", "RIVER", "(hill)", "Hill-River.", "rive", "It’s"] {
            assert!(is_word(text), "{text}");
        }
        for text in ["rivet", "riv", "RIver", "riVer", "riv.er", "river)a", "hill–", ""] {
            assert!(!is_word(text), "{text}");
        }
    }

    #[test]
    fn letters_that_touch_are_cut_at_the_thinnest_columns() {
        const WIDTH: usize = 34;
        // Two blocks with a thin bridge between them
        let mut ink = vec![0.0; WIDTH * ROWS];
        for y in 12..24 {
            for x in (4..14).chain(16..26) {
                ink[y * WIDTH + x] = 1.0;
            }
        }
        ink[20 * WIDTH + 14..20 * WIDTH + 16].fill(1.0);
        let atoms = atoms(vec![ink.clone()], WIDTH);
        assert!(atoms.iter().any(|a| (14..=16).contains(&a.x0)), "{atoms:?}");
        // Nothing is lost.
        let sum: f32 = atoms.iter().flat_map(|a| &a.ink).sum();
        assert_eq!(sum, ink.iter().sum::<f32>());
    }

    #[test]
    fn a_dot_belongs_to_the_letter_below_it() {
        const WIDTH: usize = 20;
        let block = |rows: std::ops::Range<usize>| {
            let mut ink = vec![0.0; WIDTH * ROWS];
            rows.for_each(|y| ink[y * WIDTH + 5..][..3].fill(1.0));
            ink
        };
        assert_eq!(atoms(vec![block(6..9), block(12..24)], WIDTH).len(), 1);
    }
}

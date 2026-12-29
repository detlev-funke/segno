//! Compares symbols with shapes from a music font in the gray image, at the steps of the staff.
//!
//! Rows at the height of staff and ledger lines do not count. The shape is divided into fields and each of them
//! has to fit: on average any stem would look like a flat.

use crate::barlines::Barline;
use crate::dewarp::DewarpOptions;
use crate::glyphs;
use crate::symbols::{CleanStaff, Span, floor, spans};
use std::collections::HashMap;
use std::ops::{Range, RangeInclusive};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

const SIZES: [f32; 4] = [0.88, 0.96, 1.05, 1.15];
/// Minimum quality, first for the coarse search with a single size, then for the best position and size.
const MIN_COARSE: f32 = 0.15;
/// Least score of a block that hangs from the upper edge of its line.
const MIN_HANGING: f32 = 0.78;
/// Minimum ink in each field of the shape.
const MIN_FIELD: f32 = 0.2;
/// Maximum ink where the strokes would go on.
const MAX_CONTINUED: f32 = 0.45;
/// A clef takes up at least this much of the start of the line.
const CLEF_WIDTH: f32 = 2.6;

/// Shape from the font.
#[derive(Clone, Copy)]
pub(crate) struct Symbol {
    /// Row at the height of the step.
    pub origin: f32,
    pub rows: &'static [&'static str],
    /// White in the middle.
    pub open: bool,
    /// Nothing goes on above and below.
    pub ends: bool,
    /// Minimum quality.
    pub min: f32,
    /// Advantage over overlapping symbols, for shapes that contain another one and fit well.
    pub bonus: f32,
    /// Is the symbol a little higher in some engravings?
    pub floats: bool,
}

/// Place where a symbol fits, in the straightened staff.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Match {
    /// Index of the symbol.
    pub symbol: usize,
    pub step: i32,
    pub x: f32,
    pub y: f32,
    pub half_width: f32,
    pub above: f32,
    pub below: f32,
    pub score: f32,
    /// Mean ink within the shape.
    pub ink: f32,
    /// Of the size of small notes.
    pub small: bool,
}

impl Match {
    /// Maps position and size to the page.
    pub fn to_page(self, staff: &CleanStaff) -> Self {
        let (x, y) = staff.geometry.to_page(self.x, self.y);
        let zoom = staff.staff.spacing_at(x) / staff.spacing;
        Self {
            x,
            y,
            half_width: self.half_width * zoom,
            above: self.above * zoom,
            below: self.below * zoom,
            ..self
        }
    }
}

/// Symbols in all sizes, prepared once for all staves of a page.
pub(crate) struct Shapes {
    symbols: Vec<Symbol>,
    /// First the shape for the coarse search, then all sizes.
    sizes: Vec<(Arc<Shape>, Vec<Arc<Shape>>)>,
    /// Second shape for the coarse search, or nothing.
    second: Vec<Arc<Shape>>,
    /// A slur close to the end of a stroke does not continue it.
    pub slurs: bool,
}

impl Shapes {
    pub fn new(symbols: &[Symbol]) -> Self {
        Self::with_sizes(symbols, 1.0, &SIZES)
    }

    /// `coarse`: size for the coarse search.
    pub fn with_sizes(symbols: &[Symbol], coarse: f32, sizes: &[f32]) -> Self {
        let s = DewarpOptions::default().spacing;
        let sizes = symbols
            .iter()
            .map(|k| {
                let fine = sizes.iter().map(|&size| Shape::shared(k, size, s)).collect();
                (Shape::shared(k, coarse, s), fine)
            })
            .collect();
        Self {
            symbols: symbols.to_vec(),
            sizes,
            slurs: false,
            second: Vec::new(),
        }
    }

    /// Looks for a second size in the coarse search as well, for prints with larger symbols.
    pub fn also_with(mut self, coarse: f32) -> Self {
        let s = DewarpOptions::default().spacing;
        self.second = self.symbols.iter().map(|k| Shape::shared(k, coarse, s)).collect();
        self
    }

    /// Best place of a single symbol at the height of a step, with its center in the given columns.
    pub fn best(&self, staff: &CleanStaff, symbol: usize, step: i32, columns: Range<i32>) -> Option<Match> {
        self.best_above(self.symbols[symbol].min, staff, symbol, step, columns)
    }

    /// The same with another minimum quality, for places where the symbol is expected.
    pub fn best_above(
        &self,
        min: f32,
        staff: &CleanStaff,
        symbol: usize,
        step: i32,
        columns: Range<i32>,
    ) -> Option<Match> {
        let y = staff.step_y(step).round() as i32;
        self.best_in(min, staff, symbol, step, (columns, y - 2..=y + 2))
    }

    /// The same with the center in these columns and rows, whatever the step.
    pub fn best_in(
        &self,
        min: f32,
        staff: &CleanStaff,
        symbol: usize,
        step: i32,
        (columns, rows): (Range<i32>, RangeInclusive<i32>),
    ) -> Option<Match> {
        let mut best: Option<Match> = None;
        for f in &self.sizes[symbol].1 {
            for y in rows.clone() {
                let blank = f.blank(staff, y, min);
                let (mut ink, mut paper) = (f.ink_at(staff, y), f.paper_at(staff, y));
                for x in columns.clone().filter(|&x| !blank(x)) {
                    let ink = ink(x);
                    let score = {
                        let bound = best.map_or(min, |b| b.score);
                        f.score(staff, (x, y), (min, bound), (ink, &mut paper), self.slurs)
                    };
                    if score > best.map_or(min, |b| b.score) {
                        best = Some(Match {
                            symbol,
                            step,
                            x: x as f32,
                            y: y as f32,
                            half_width: f.half_width,
                            above: f.above,
                            below: f.below,
                            score,
                            ink,
                            small: false,
                        });
                    }
                }
            }
        }
        best
    }
}

/// Does the ink right below a line end as abruptly as a block? A short tie gets thinner over nearly its whole length.
fn has_steep_sides(staff: &CleanStaff, x: f32, y: f32) -> bool {
    const REACH: f32 = 0.95;
    const HEIGHT: f32 = 0.45;
    /// Least share of the columns with some ink that have nearly all of it
    const MIN_FULL: f32 = 0.62;
    let s = staff.spacing;
    let rows = y as i32 - 1..(y + HEIGHT * s) as i32 + 1;
    let columns = (x - REACH * s) as i32..=(x + REACH * s) as i32;
    let ink: Vec<f32> = columns.map(|x| staff.cover.mean_in(x..x + 1, rows.clone())).collect();
    let most = ink.iter().copied().fold(0.0, f32::max);
    let count = |share: f32| ink.iter().filter(|&&v| v > share * most).count() as f32;
    count(0.85) >= MIN_FULL * count(0.2)
}

/// Best places of the symbols at the given steps, without overlaps and away from the barlines.
pub(crate) fn find(
    staff: &CleanStaff,
    shapes: &Shapes,
    steps: impl Iterator<Item = i32>,
    bars: &[Barline],
) -> Vec<Match> {
    let s = staff.spacing;
    let symbols = &shapes.symbols;
    let first = ((DewarpOptions::default().margin_x + CLEF_WIDTH) * s) as i32;
    let columns: Vec<i32> = (first..staff.cover.width() as i32).step_by(2).collect();
    let mut hits: Vec<Match> = Vec::new();
    for step in steps {
        let y = staff.step_y(step).round() as i32;
        for (symbol, (coarse, fine)) in shapes.sizes.iter().enumerate() {
            let min = symbols[symbol].min;
            let floats = symbols[symbol].floats;
            let reach: i32 = if floats { 3 } else { 2 };
            let mut scores = vec![0.0f32; columns.len()];
            // A block that hangs from a staff line can begin at the upper edge of it. Then it has to be clear, because the
            // middle of a short tie looks similar.
            let hangs = !floats && coarse.above < 0.1 * s && (-3..=4).contains(&step);
            let mut usual = Vec::new();
            let offsets = || [0, -3].into_iter().take(1 + (floats || hangs) as usize);
            let coarse = std::iter::once(coarse).chain(shapes.second.get(symbol));
            for (coarse, dy) in coarse.flat_map(|c| offsets().map(move |dy| (c, dy))) {
                if hangs && dy < 0 {
                    usual = scores.clone();
                }
                let blank = coarse.blank(staff, y + dy, MIN_COARSE);
                let (mut ink, mut paper) = (coarse.ink_at(staff, y + dy), coarse.paper_at(staff, y + dy));
                for (score, &x) in scores.iter_mut().zip(&columns).filter(|(_, x)| !blank(**x)) {
                    let bounds = (MIN_COARSE, MIN_COARSE);
                    let own = (ink(x), &mut paper);
                    *score = score.max(coarse.score(staff, (x, y + dy), bounds, own, shapes.slurs));
                }
            }
            for (i, &x) in columns.iter().enumerate() {
                let around = &scores[i.saturating_sub(3)..(i + 4).min(scores.len())];
                if scores[i] < MIN_COARSE || around.iter().any(|&v| v > scores[i]) {
                    continue;
                }
                let high = hangs && usual[i] < MIN_COARSE;
                let (least, top) = if high {
                    (min.max(MIN_HANGING), -3)
                } else {
                    (min, -reach)
                };
                let mut best: Option<Match> = None;
                for f in fine {
                    for dy in top..=reach {
                        let (inks, mut paper) = (f.inks(staff, x - 3, y + dy), f.paper_at(staff, y + dy));
                        for dx in -3i32..=3 {
                            let bound = best.map_or(least, |b| b.score);
                            let offset = 0.004 * (dx.abs() + dy.abs()) as f32;
                            let ink = inks[(dx + 3) as usize];
                            let score = f.score(staff, (x + dx, y + dy), (min, bound), (ink, &mut paper), shapes.slurs)
                                - offset;
                            if score >= best.map_or(least, |b| b.score) {
                                best = Some(Match {
                                    symbol,
                                    step,
                                    x: (x + dx) as f32,
                                    y: (y + dy) as f32,
                                    half_width: f.half_width,
                                    above: f.above,
                                    below: f.below,
                                    score,
                                    ink,
                                    small: false,
                                });
                            }
                        }
                    }
                }
                hits.extend(best.filter(|b| !high || has_steep_sides(staff, b.x, b.y)));
            }
        }
    }
    let m = 0.1 * s;
    hits.retain(|h| {
        !bars
            .iter()
            .any(|b| h.x + h.half_width > b.u0 - m && h.x - h.half_width < b.u1 + m)
    });
    let rank = |h: &Match| h.score + if h.score >= 0.5 { symbols[h.symbol].bonus } else { 0.0 };
    hits.sort_by(|a, b| rank(b).total_cmp(&rank(a)));
    let mut kept: Vec<Match> = Vec::new();
    for h in hits {
        let clash = |k: &Match| {
            let vertical = (k.y + k.below).min(h.y + h.below) - (k.y - k.above).max(h.y - h.above);
            (k.x - h.x).abs() < 0.8 * (k.half_width + h.half_width) && vertical > 0.3 * s
        };
        if !kept.iter().any(clash) {
            kept.push(h);
        }
    }
    kept
}

/// Columns that are compared at once.
const BLOCK: usize = 8;

/// The spans within a view of this height. Signs of very high and low notes are cut off at its edge.
fn visible(spans: &[Span], y: i32, height: i32) -> Range<usize> {
    match (spans.first(), spans.last()) {
        (Some(a), Some(b)) if y + a.dy < 0 || y + b.dy >= height => {
            spans.partition_point(|s| y + s.dy < 0)..spans.partition_point(|s| y + s.dy < height)
        }
        _ => 0..spans.len(),
    }
}

/// Mean coverage of the spans at single columns, to be asked for from left to right. Neighboring ones are compared at
/// once, but only when the first of them is needed.
fn mean_at<'a>(staff: &'a CleanStaff, spans: &'a [Span], y: i32) -> impl FnMut(i32) -> f32 + 'a {
    let spans = &spans[visible(spans, y, staff.cover.height() as i32)];
    let mut block = (i32::MIN / 2, [0.0; BLOCK]);
    move |x| {
        if !(block.0..block.0 + BLOCK as i32).contains(&x) {
            block = (x, staff.cover.means(x, y, spans));
        }
        block.1[(x - block.0) as usize]
    }
}

/// Shape in one size, relative to its center at the height of the step.
struct Shape {
    half_width: f32,
    above: f32,
    below: f32,
    ink: Fields,
    /// Paper inside and around the shape.
    paper: Fields,
    /// Paper in the middle: the hole of a flat, the square of a natural or sharp.
    hole: Vec<Span>,
    /// Continuation of the strokes above and below. Stems go on there, signs end.
    ends: [Vec<Span>; 2],
}

/// Pixels of a shape, divided into two columns and four rows.
struct Fields {
    all: Vec<Span>,
    parts: Vec<Vec<Span>>,
}

impl Fields {
    fn new(reach: i32, above: f32, below: f32, contains: impl Fn(f32, f32) -> bool) -> Self {
        let quarter = (above + below) / 4.0;
        let row = |y: f32| ((y + above) / quarter).clamp(0.0, 3.0) as usize;
        let all = spans(reach, contains);
        let mut parts: Vec<Vec<Span>> = vec![Vec::new(); 8];
        for s in &all {
            let sides = [(s.x0, s.x1.min(1)), (s.x0.max(1), s.x1)];
            for (side, (x0, x1)) in sides.into_iter().enumerate().filter(|(_, s)| s.0 < s.1) {
                parts[side + 2 * row(s.dy as f32)].push(Span { x0, x1, ..*s });
            }
        }
        let size = |p: &[Span]| p.iter().map(|s| s.x1 - s.x0).sum::<i32>();
        // Fields with a few pixels only say nothing.
        let min = size(&all) / 25;
        Self {
            parts: parts.into_iter().filter(|p| size(p) > min).collect(),
            all,
        }
    }
}

/// What a shape is made of: address and length of the rows, origin, open, ends, size and spacing.
type ShapeKey = (usize, usize, u32, bool, bool, u32, u32);

impl Shape {
    /// The same shapes are needed on every page.
    fn shared(symbol: &Symbol, size: f32, spacing: f32) -> Arc<Self> {
        static ALL: LazyLock<Mutex<HashMap<ShapeKey, Arc<Shape>>>> = LazyLock::new(Mutex::default);
        let key = (
            symbol.rows.as_ptr() as usize,
            symbol.rows.len(),
            symbol.origin.to_bits(),
            symbol.open,
            symbol.ends,
            size.to_bits(),
            spacing.to_bits(),
        );
        let mut all = ALL.lock().unwrap_or_else(PoisonError::into_inner);
        all.entry(key)
            .or_insert_with(|| Arc::new(Self::new(symbol, size, spacing)))
            .clone()
    }

    fn new(symbol: &Symbol, size: f32, spacing: f32) -> Self {
        let Symbol { origin, rows, open, .. } = *symbol;
        let k = glyphs::PER_SPACE_FINE / (size * spacing);
        let (w, h) = (rows[0].len() as f32, rows.len() as f32);
        let at = |x: f32, y: f32| {
            let (col, row) = (floor(x * k + w / 2.0), floor(y * k + origin));
            let inside = col >= 0 && row >= 0 && (col as f32) < w && (row as f32) < h;
            inside && rows[row as usize].as_bytes()[col as usize] == b'#'
        };
        let (half_width, above, below) = (w / 2.0 / k, origin / k, (h - origin) / k);
        let margin = 0.15 * spacing;
        let reach = (half_width.max(above).max(below) + margin) as i32 + 1;
        // Fonts differ slightly, so pixels right at the outline do not count. The strokes are thin, though.
        let e = 0.07 * spacing;
        let near = |x: f32, y: f32| {
            [(0.0, 0.0), (e, 0.0), (-e, 0.0), (0.0, e), (0.0, -e)]
                .iter()
                .any(|a| at(x + a.0, y + a.1))
        };
        let boxed = |x: f32, y: f32| x.abs() <= half_width + margin && y >= -above - margin && y <= below + margin;
        let hole = |x: f32, y: f32| {
            let e = 0.03 * spacing;
            let free = [(0.0, 0.0), (e, 0.0), (-e, 0.0), (0.0, e), (0.0, -e)]
                .iter()
                .all(|a| !at(x + a.0, y + a.1));
            free && x.abs() < 0.2 * spacing && y.abs() < 0.3 * spacing
        };
        // Columns with ink close to the upper and lower edge.
        let edge = 0.25 * spacing;
        let stroke = |x: f32, from: f32| (0..=(edge as i32)).any(|i| at(x, from + i as f32));
        let far = (0.12 * spacing, 0.6 * spacing);
        let reach_ends = reach + far.1 as i32 + 1;
        Self {
            hole: if open { spans(reach, hole) } else { Vec::new() },
            ends: [
                spans(reach_ends, |x, y| {
                    symbol.ends && (far.0..far.1).contains(&(-above - y)) && stroke(x, -above)
                }),
                spans(reach_ends, |x, y| {
                    symbol.ends && (far.0..far.1).contains(&(y - below)) && stroke(x, below - edge)
                }),
            ],
            half_width,
            above,
            below,
            ink: Fields::new(reach, above, below, at),
            paper: Fields::new(reach, above, below, |x, y| boxed(x, y) && !near(x, y)),
        }
    }

    /// Does a thin line pass by the ends of the strokes on both sides? Then it is a slur.
    fn is_crossed(&self, staff: &CleanStaff, x: i32, y: i32, end: &[Span]) -> bool {
        const MIN_INK: f32 = 0.45;
        let s = staff.spacing;
        let (Some(first), Some(last)) = (end.first(), end.last()) else {
            return false;
        };
        let rows = y + first.dy - (0.3 * s) as i32..y + last.dy + (0.3 * s) as i32 + 1;
        let (near, far) = ((self.half_width + 0.1 * s) as i32, (self.half_width + 0.3 * s) as i32);
        [x - far..x - near, x + near..x + far].into_iter().all(|side| {
            // Not a staff line
            let known = |y: i32| (0..staff.cover.height() as i32).contains(&y) && staff.cover.known(y as usize);
            let dark = |y: &i32| known(*y) && staff.cover.mean_in(side.clone(), *y..*y + 1) >= MIN_INK;
            (1..=(0.35 * s) as usize).contains(&rows.clone().filter(dark).count())
        })
    }

    /// Do the strokes stop a little later than in the font? Then a whole row is white. Lines can only hide this, so the
    /// rows at line height count here.
    fn has_gap(&self, staff: &CleanStaff, x: i32, y: i32, end: &[Span]) -> bool {
        const MAX_INK: f32 = 0.15;
        let h = staff.cover.height() as i32;
        // Farther away it could be the paper behind the head at the end of a stem.
        let reach = (0.4 * staff.spacing) as i32;
        let shape = if end.first().is_some_and(|p| p.dy < 0) {
            -self.above
        } else {
            self.below
        };
        end.chunk_by(|a, b| a.dy == b.dy)
            .filter(|row| (row[0].dy - shape as i32).abs() <= reach && (0..h).contains(&(y + row[0].dy)))
            .any(|row| staff.cover.mean_all(x, y, row) <= MAX_INK)
    }

    /// Tells quickly at which columns there is too little ink around for the shape to reach `min`.
    fn blank<'a>(&'a self, staff: &'a CleanStaff, y: i32, min: f32) -> impl Fn(i32) -> bool + 'a {
        let cover = &staff.cover;
        let shown = |s: &&Span| (0..cover.height() as i32).contains(&(y + s.dy)) && cover.known((y + s.dy) as usize);
        let (mut n, mut x0, mut x1, mut y0, mut y1) = (0, i32::MAX, i32::MIN, i32::MAX, i32::MIN);
        for s in self.ink.all.iter().filter(shown) {
            n += s.x1 - s.x0;
            (x0, x1, y0, y1) = (x0.min(s.x0), x1.max(s.x1), y0.min(y + s.dy), y1.max(y + s.dy + 1));
        }
        move |x| n == 0 || cover.total(x + x0..x + x1, y0..y1) < min * n as f32 - 0.01
    }

    /// Mean ink within the shape at neighboring columns from `x` on.
    fn inks(&self, staff: &CleanStaff, x: i32, y: i32) -> [f32; BLOCK] {
        let all = &self.ink.all;
        staff
            .cover
            .means(x, y, &all[visible(all, y, staff.cover.height() as i32)])
    }

    /// The same for single columns, to be asked for from left to right.
    fn ink_at<'a>(&'a self, staff: &'a CleanStaff, y: i32) -> impl FnMut(i32) -> f32 + 'a {
        mean_at(staff, &self.ink.all, y)
    }

    /// Mean ink on the paper around the shape, also from left to right.
    fn paper_at<'a>(&'a self, staff: &'a CleanStaff, y: i32) -> impl FnMut(i32) -> f32 + 'a {
        mean_at(staff, &self.paper.all, y)
    }

    /// Half average, half the worst fields; 0 if below `min`.
    /// `bound`: lower results do not matter and can be returned as 0. `ink`: see [`Self::inks`], `paper`: see
    /// [`Self::paper_at`].
    fn score(
        &self,
        staff: &CleanStaff,
        (x, y): (i32, i32),
        (min, bound): (f32, f32),
        (ink, paper): (f32, &mut impl FnMut(i32) -> f32),
        slurs: bool,
    ) -> f32 {
        const SLACK: f32 = 1e-4;
        let visible = |p: &[Span]| visible(p, y, staff.cover.height() as i32);
        let mean = |p: &[Span]| staff.cover.mean(x as f32, y as f32, &p[visible(p)]);
        if ink < min {
            return 0.0;
        }
        let average = ink - paper(x);
        if average < min {
            return 0.0;
        }
        // Not even a perfect rest of the shape would be enough.
        if (average + 1.0) / 2.0 < bound - SLACK {
            return 0.0;
        }
        let shown = |p: &&Vec<Span>| visible(p).len() == p.len();
        // Flat symbols have fields entirely at line height.
        let known = |p: &&Vec<Span>| p.iter().any(|s| staff.cover.known((y + s.dy) as usize));
        let mut missing = 1.0f32;
        for p in self.ink.parts.iter().filter(shown).filter(known) {
            missing = missing.min(mean(p));
            if missing < MIN_FIELD || (average + missing) / 2.0 < bound - SLACK {
                return 0.0;
            }
        }
        // Something else can touch the strokes, but not at both ends.
        let excused = |p: &[Span]| self.is_crossed(staff, x, y, p) || self.has_gap(staff, x, y, p);
        match self.ends.each_ref().map(|p| mean(p) > MAX_CONTINUED) {
            [false, false] => {}
            [true, false] if slurs && excused(&self.ends[0]) => {}
            [false, true] if slurs && excused(&self.ends[1]) => {}
            _ => return 0.0,
        }
        let extra = self
            .paper
            .parts
            .iter()
            .map(|p| mean(p))
            .fold(mean(&self.hole), f32::max);
        // What is cut off cannot speak against the sign, so the rest has to fit better.
        let cut = if self.ink.parts.iter().all(|p| shown(&p)) {
            0.0
        } else {
            0.1
        };
        (average + missing - extra) / 2.0 - cut
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_divide_the_shape() {
        let (above, below) = (9.0, 7.0);
        let ring = |x: f32, y: f32| (4.0..7.0).contains(&x.hypot(y)) || x.abs() < 1.5;
        let fields = Fields::new(10, above, below, |x, y| ring(x, y) && (-above..below).contains(&y));
        let pixels = |spans: &[Span]| -> Vec<(i32, i32)> {
            let all = spans.iter().flat_map(|s| (s.x0..s.x1).map(|x| (s.dy, x)));
            all.collect()
        };
        assert_eq!(fields.parts.len(), 8);
        for (i, part) in fields.parts.iter().enumerate() {
            let own = |&(y, x): &(i32, i32)| {
                let row = ((y as f32 + above) / 4.0) as usize;
                2 * row.min(3) + usize::from(x > 0) == i
            };
            let expected: Vec<_> = pixels(&fields.all).into_iter().filter(own).collect();
            assert_eq!(pixels(part), expected, "field {i}");
        }
    }
}

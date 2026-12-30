//! Fingerings: the small digits 1 to 5 above, below or in front of notes.
//!
//! A single digit could be anything. But all fingerings of a page are printed in the same font and size, so clear ones,
//! which touch nothing, tell the [`Style`], and only digits of exactly this style are searched around the notes then. There,
//! stems, staff lines and ledger lines can go through them: what they hide counts neither for nor against a digit.

use crate::barlines::BarlineKind;
use crate::heads::NoteHead;
use crate::letters::{Letter, chord_fonts, fonts};
use crate::margin::{Blob, INK, Picture};
use crate::recognize::Page;
use crate::staff::{LINES, Staff};
use crate::symbols::{CleanStaff, coverage};
use image::GrayImage;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fingering {
    /// The staff of its note
    pub staff: usize,
    /// Index of its note
    pub head: usize,
    /// 1 for the thumb to 5
    pub digit: u8,
    /// Center on the page
    pub x: f32,
    pub y: f32,
    pub half_width: f32,
    pub half_height: f32,
    /// It stands above the note.
    pub above: bool,
    /// The finger that takes over the note from the one before in the list
    pub change: bool,
    /// Quality of the match, 0..1
    pub score: f32,
    /// Set by hand
    pub manual: bool,
}

impl Fingering {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        (x - self.x).abs() <= self.half_width && (y - self.y).abs() <= self.half_height
    }
}

/// A digit on the page that is not assigned to a note yet
#[derive(Clone, Debug)]
pub(crate) struct Digit {
    pub digit: u8,
    pub x: f32,
    pub y: f32,
    pub half_width: f32,
    pub half_height: f32,
    pub score: f32,
}

const DIGITS: std::ops::RangeInclusive<char> = '1'..='5';
/// Fonts among the built-in ones whose digits are slanted, as those of tuplets and measure numbers often are
const SLANTED: [usize; 2] = [3, 12];
/// Size of a digit in staff spacings
const HEIGHT: std::ops::Range<f32> = 0.8..1.65;
const WIDTH: std::ops::Range<f32> = 0.3..1.35;
/// Largest distance from the notes, their stems and the staff in staff spacings: up to three digits above each other
const REACH: f32 = 5.8;
/// How far a digit can stand to the left and to the right of the head
const LEFT: f32 = 2.3;
const RIGHT: f32 = 1.2;
/// Width of a digit at the end of the box of a word
const LAST: f32 = 1.2;

/// Straightened paper around a staff
struct Paper {
    staff: usize,
    /// Height of its top row in the view of the staff
    top: f32,
    width: usize,
    height: usize,
    spacing: f32,
    ink: Vec<f32>,
    /// Pixels of other symbols, which can go through a digit
    hidden: Vec<bool>,
    /// Where digits can stand: left, top, right and bottom edge
    places: Vec<[f32; 4]>,
    /// The same for words and signs that are read already
    taken: Vec<[f32; 4]>,
    /// The same for the last sign in the box of an abbreviation, which can be a digit behind it
    ends: Vec<[f32; 4]>,
}

/// How the fingerings of a page are printed
#[derive(Debug)]
struct Style {
    font: usize,
    /// Pixels in the paper for each of a [`Letter`]
    scale: f32,
    /// How often it has to be softened to look like the page
    soft: usize,
    /// The clear digits that show it: index of the paper, digit and box
    clear: Vec<(usize, u8, Blob)>,
}

/// All digits of the page that could be fingerings
pub(crate) fn detect_digits(level: &GrayImage, views: &[CleanStaff], page: &Page) -> Vec<Digit> {
    if views.iter().any(|v| v.written) || page.heads.is_empty() {
        return Vec::new();
    }
    let papers: Vec<Paper> = (0..views.len())
        .filter_map(|i| Paper::new(level, views, i, page))
        .collect();
    let fonts: Vec<Vec<Letter>> = fonts().into_iter().chain(chord_fonts()).collect();
    let Some(style) = Style::of(&papers, &fonts) else {
        return Vec::new();
    };
    let templates: Vec<Template> = fonts[style.font]
        .iter()
        .filter(|l| DIGITS.contains(&l.char))
        .map(|l| Template::new(l, style.scale, style.soft))
        .collect();
    /// Digits as similar as this to those of the font show how it is printed here.
    const CLEAR: f32 = 0.88;
    /// So many of them are enough.
    const SAMPLES: usize = 8;
    let first: Vec<Vec<Match>> = papers.iter().map(|p| p.matches(&templates)).collect();
    // The clear ones show how the digits look in this print.
    let learned: Vec<Template> = (templates.iter().enumerate())
        .map(|(k, t)| {
            let clear = |m: &&Match| m.template == k && m.score > CLEAR && m.score > m.next + 0.05;
            let own = first
                .iter()
                .zip(&papers)
                .flat_map(|(all, p)| all.iter().filter(clear).map(move |m| (p, m)));
            let mut own: Vec<(&Paper, &Match)> = own.filter(|(p, m)| t.seen(p, m.x, m.y) > 0.98).collect();
            own.sort_by(|a, b| b.1.score.total_cmp(&a.1.score));
            let own = own.iter().map(|(p, m)| (*p, m.x, m.y));
            // A 1 can be a piece of anything if it is not free.
            let free = style.clear.iter().filter(|c| c.1 == t.digit);
            let free = free.filter_map(|(i, _, b)| Some((&papers[*i], t.place(&papers[*i], b)?)));
            let free = free.map(|(p, (x, y))| (p, x, y));
            let samples: Vec<(&Paper, usize, usize)> = if t.digit == 1 {
                free.take(SAMPLES).collect()
            } else {
                own.chain(free).take(SAMPLES).collect()
            };
            t.learned(&samples)
        })
        .collect();
    let mut all: Vec<(Digit, bool)> = Vec::new();
    for p in &papers {
        let g = &views[p.staff].geometry;
        let own = p.matches(&learned);
        // Digits above each other belong to one chord.
        let sure: Vec<(f32, f32)> = (own.iter())
            .map(|m| (m, &learned[m.template]))
            .filter(|(m, t)| t.digit != 1 && is_clear(m, t, p, false))
            .map(|(m, t)| m.center(t))
            .collect();
        for m in own {
            let t = &learned[m.template];
            let (x, y) = m.center(t);
            let page = g.to_page(x, p.top + y);
            let k = views[p.staff].staff.spacing_at(page.0) / p.spacing;
            let next = |side: f32| {
                let height = (t.height - 2 * BORDER) as f32;
                let near = |o: &(f32, f32)| {
                    (o.0 - x).abs() < 0.4 * height && (0.7..1.7).contains(&(side * (o.1 - y) / height))
                };
                sure.iter().any(near)
            };
            let sides = [next(-1.0), next(1.0)];
            if !is_clear(&m, t, p, sides != [false; 2]) || t.digit == 1 && is_part_of_a_line(&m, t, p, sides) {
                continue;
            }
            if p.is_in_word(&m, t) {
                continue;
            }
            let digit = Digit {
                digit: t.digit,
                x: page.0,
                y: page.1,
                half_width: (t.width as f32 / 2.0 - BORDER as f32) * k,
                half_height: (t.height as f32 / 2.0 - BORDER as f32) * k,
                score: m.score,
            };
            all.push((digit, p.is_in_number(&m, t)));
        }
    }
    // Between two staves, both have found them.
    all.sort_by(|a, b| b.0.score.total_cmp(&a.0.score));
    let mut out: Vec<Digit> = Vec::new();
    let mut number: Vec<bool> = Vec::new();
    for (d, part) in all {
        let twice = |o: &Digit| (o.x - d.x).abs() < d.half_width && (o.y - d.y).abs() < d.half_height;
        if !out.iter().any(twice) {
            out.push(d);
            number.push(part);
        }
    }
    let pair = |d: &Digit| out.iter().any(|o| is_number(d, o));
    let number: Vec<bool> = out.iter().zip(number).map(|(d, part)| part || pair(d)).collect();
    let mut number = number.into_iter();
    out.retain(|_| number.next() == Some(false));
    out
}

/// Do two digits form a number? Two fingers for one note stand farther apart.
fn is_number(a: &Digit, b: &Digit) -> bool {
    const GAP: f32 = 0.3;
    let height = a.half_height + b.half_height;
    let dx = (a.x - b.x).abs();
    dx > a.half_width.max(b.half_width)
        && dx - a.half_width - b.half_width < GAP * height
        && (a.y - b.y).abs() < GAP * height
}

/// Middle, half width and half height of all words, numbers and signs that are no digits for the fingers
fn others(page: &Page) -> Vec<[f32; 4]> {
    let mut out = Vec::new();
    out.extend(page.chords.iter().map(|c| [c.x, c.y, c.half_width, c.half_height]));
    out.extend(
        page.lyrics
            .iter()
            .filter(|l| !l.added)
            .map(|l| [l.x, l.y, l.half_width, l.half_height]),
    );
    out.extend(page.directions.iter().map(|d| [d.x, d.y, d.half_width, d.half_height]));
    out.extend(page.dynamics.iter().map(|d| [d.x, d.y, d.half_width, d.half_height]));
    out.extend(page.jumps.iter().map(|j| [j.x, j.y, j.half_width, j.half_height]));
    // Their strokes look like a 1.
    out.extend(page.accidentals.iter().map(|a| {
        let s = page.staves[a.staff].spacing_at(a.x);
        [
            a.x,
            a.y + (a.below - a.above) / 2.0,
            0.65 * s,
            (a.above + a.below) / 2.0 + 0.4 * s,
        ]
    }));
    // The same for thick barlines and the dots of repeats
    let thick = page.barlines.iter().filter(|b| b.kind != BarlineKind::Single);
    out.extend(thick.map(|b| {
        let s = page.staves[b.staff].spacing_at(b.x);
        [b.x, b.y, s, 2.5 * s]
    }));
    // Their numbers stand at the beginning of the line.
    let lines = page.endings.iter().map(|e| (e.staff, e.from));
    for (staff, from) in lines.chain(page.octaves.iter().map(|o| (o.staff, o.from))) {
        let s = page.staves[staff].spacing_at(from.0);
        out.push([from.0 + s, from.1 + 0.7 * s, 1.6 * s, 1.3 * s]);
    }
    out
}

/// Notes of a staff at the same place, from top to bottom
struct Column {
    staff: usize,
    x: f32,
    heads: Vec<usize>,
    /// The highest and the lowest point of its heads, its stems and the staff
    top: f32,
    bottom: f32,
}

fn columns(heads: &[NoteHead], staves: &[Staff]) -> Vec<Column> {
    /// Largest distance between the heads of a chord, in staff spacings
    const TOGETHER: f32 = 0.5;
    let mut order: Vec<usize> = (0..heads.len()).collect();
    order.sort_by(|&a, &b| (heads[a].staff.cmp(&heads[b].staff)).then(heads[a].x.total_cmp(&heads[b].x)));
    let mut out: Vec<Column> = Vec::new();
    for i in order {
        let (h, staff) = (&heads[i], &staves[heads[i].staff]);
        let s = staff.spacing_at(h.x);
        let tip = h.stem_end.map_or(h.y, |e| e.1);
        // Two heads side by side share their stem.
        let shares = |o: &NoteHead| match (o.stem_end, h.stem_end) {
            (Some(a), Some(b)) => (a.0 - b.0).abs() < 0.2 * s,
            _ => false,
        };
        let near = |c: &&mut Column| {
            c.staff == h.staff && ((h.x - c.x).abs() < TOGETHER * s || c.heads.iter().any(|&o| shares(&heads[o])))
        };
        if let Some(c) = out.last_mut().filter(near) {
            c.heads.push(i);
            (c.top, c.bottom) = (c.top.min(h.y).min(tip), c.bottom.max(h.y).max(tip));
        } else {
            out.push(Column {
                staff: h.staff,
                x: h.x,
                heads: vec![i],
                top: staff.y_at(-2.0, h.x).min(h.y).min(tip),
                bottom: staff.y_at(2.0, h.x).max(h.y).max(tip),
            });
        }
    }
    for c in &mut out {
        c.heads.sort_by(|&a, &b| heads[a].y.total_cmp(&heads[b].y));
    }
    out
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Above,
    Below,
    Before,
}

/// Digits above each other belong together, and to the notes that are closest to one of them.
pub(crate) fn assign_digits(digits: &[Digit], heads: &[NoteHead], staves: &[Staff]) -> Vec<Fingering> {
    let columns = columns(heads, staves);
    // Digits above each other
    let mut order: Vec<&Digit> = digits.iter().collect();
    order.sort_by(|a, b| a.y.total_cmp(&b.y));
    let mut stacks: Vec<Vec<&Digit>> = Vec::new();
    for d in order {
        let follows = |s: &&mut Vec<&Digit>| {
            let o = s[s.len() - 1];
            let height = 2.0 * d.half_height;
            (o.x - d.x).abs() < d.half_width.max(o.half_width) && (0.7 * height..1.7 * height).contains(&(d.y - o.y))
        };
        match stacks.iter_mut().find(follows) {
            Some(stack) => stack.push(d),
            None => stacks.push(vec![d]),
        }
    }
    let mut found: Vec<(usize, Side, Vec<&Digit>)> = Vec::new();
    let mut alone: Vec<&Digit> = Vec::new();
    for stack in stacks {
        let place = |(i, c): (usize, &Column)| {
            let all = stack.iter().filter_map(|d| distance(d, c, heads, staves));
            all.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(far, side)| (far, i, side))
        };
        let nearest = columns
            .iter()
            .enumerate()
            .filter_map(place)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, i, side)) = nearest {
            found.push((i, side, stack));
        } else {
            alone.push(stack[0]);
        }
    }
    // Too far from any note, but right behind another digit: a finger that takes over the note
    for d in alone {
        let before = |f: &&mut (usize, Side, Vec<&Digit>)| {
            f.2.iter()
                .any(|o| (0.0..3.5 * d.half_height).contains(&(d.x - o.x)) && (d.y - o.y).abs() < 0.5 * d.half_height)
        };
        if let Some(f) = found.iter_mut().find(before) {
            f.2.push(d);
        }
    }
    let mut out: Vec<Fingering> = Vec::new();
    for (i, column) in columns.iter().enumerate() {
        for side in [Side::Above, Side::Below, Side::Before] {
            // Digits at the same height are different fingers for the same note.
            let own = found.iter().filter(|f| f.0 == i && f.1 == side).flat_map(|f| &f.2);
            let mut own: Vec<&Digit> = own.copied().collect();
            own.sort_by(|a, b| a.y.total_cmp(&b.y));
            let mut rows: Vec<Vec<&Digit>> = Vec::new();
            for d in own {
                match rows.last_mut().filter(|r| d.y - r[0].y < 0.7 * d.half_height) {
                    Some(row) => row.push(d),
                    None => rows.push(vec![d]),
                }
            }
            rows.iter_mut().for_each(|r| r.sort_by(|a, b| a.x.total_cmp(&b.x)));
            let n = column.heads.len();
            // The digits of a chord are in the same order as its notes.
            let first = match side {
                Side::Above => 0,
                Side::Below => n.saturating_sub(rows.len()),
                Side::Before => (0..=n.saturating_sub(rows.len()))
                    .min_by(|&a, &b| {
                        let off = |from: usize| -> f32 {
                            let pairs = rows.iter().zip(&column.heads[from..]);
                            pairs.map(|(r, &h)| (r[0].y - heads[h].y).abs()).sum()
                        };
                        off(a).total_cmp(&off(b))
                    })
                    .unwrap_or(0),
            };
            for (k, row) in rows.iter().enumerate() {
                let head = column.heads[(first + k).min(n - 1)];
                out.extend(row.iter().map(|d| Fingering {
                    staff: column.staff,
                    head,
                    digit: d.digit,
                    x: d.x,
                    y: d.y,
                    half_width: d.half_width,
                    half_height: d.half_height,
                    above: match side {
                        Side::Above => true,
                        Side::Below => false,
                        Side::Before => d.y <= heads[head].y,
                    },
                    change: false,
                    score: d.score,
                    manual: false,
                }));
            }
        }
    }
    in_order(&mut out);
    out
}

/// Sorts them and marks those that take over a note from another finger.
pub(crate) fn in_order(all: &mut [Fingering]) {
    all.sort_by(|a, b| {
        a.staff
            .cmp(&b.staff)
            .then(a.x.total_cmp(&b.x))
            .then(a.y.total_cmp(&b.y))
    });
    for i in 0..all.len() {
        all[i].change = all[..i].iter().any(|o| o.head == all[i].head);
    }
}

/// How far a digit is from its usual places at some notes, or nothing if it cannot belong to them.
fn distance(d: &Digit, c: &Column, heads: &[NoteHead], staves: &[Staff]) -> Option<(f32, Side)> {
    let s = staves[c.staff].spacing_at(d.x);
    let dx = (d.x - c.x) / s;
    if !(-LEFT..RIGHT).contains(&dx) {
        return None;
    }
    let (first, last) = (heads[c.heads[0]].y, heads[c.heads[c.heads.len() - 1]].y);
    let (side, far) = if d.y < first - 0.8 * s {
        (Side::Above, (c.top - d.y) / s)
    } else if d.y > last + 0.8 * s {
        (Side::Below, (d.y - c.bottom) / s)
    } else if dx < -0.8 {
        // Usually a head's width in front of the notes, unless another note is right below or above it
        return Some((2.5 + (dx + 1.4).abs(), Side::Before));
    } else {
        return None;
    };
    (far < REACH).then_some((far.max(0.0) + 2.0 * dx.abs(), side))
}

impl Paper {
    fn new(level: &GrayImage, views: &[CleanStaff], staff: usize, page: &Page) -> Option<Paper> {
        let view = &views[staff];
        let (g, s) = (&view.geometry, view.spacing);
        let own = |h: &&NoteHead| h.staff == staff;
        let place = |p: (f32, f32)| g.from_page(p.0, p.1);
        let mut places: Vec<[f32; 4]> = Vec::new();
        for h in page.heads.iter().filter(own) {
            let (x, y) = place((h.x, h.y));
            let tip = h.stem_end.map_or(y, |t| place(t).1);
            let (top, bottom) = (y.min(tip).min(g.line_y(0)), y.max(tip).max(g.line_y(LINES - 1)));
            places.push([x - LEFT * s, top - REACH * s, x + RIGHT * s, bottom + REACH * s]);
        }
        let top = places.iter().map(|p| p[1]).reduce(f32::min)?.floor();
        let bottom = places.iter().map(|p| p[3]).reduce(f32::max)?;
        // Nothing beyond the edges of the page and in the neighboring staves
        let middle = |o: &Staff, line: f32| {
            let x = (o.x0 + o.x1) / 2.0;
            g.from_page(x, o.y_at(line, x)).1
        };
        let edge = |y: f32| g.from_page((view.staff.x0 + view.staff.x1) / 2.0, y).1;
        let above = staff.checked_sub(1).map(|i| middle(&views[i].staff, 2.0));
        let below = views.get(staff + 1).map(|v| middle(&v.staff, -2.0));
        let top = top.max(above.unwrap_or(f32::MIN)).max(edge(0.0) + 1.0);
        let bottom = bottom
            .min(below.unwrap_or(f32::MAX))
            .min(edge(level.height() as f32) - 1.0);
        let (width, height) = (g.image.width() as usize, (bottom - top).max(0.0) as usize);
        if height == 0 {
            return None;
        }
        places.iter_mut().for_each(|p| (p[1], p[3]) = (p[1] - top, p[3] - top));
        let mut paper = Paper {
            staff,
            top,
            width,
            height,
            spacing: s,
            ink: coverage(&g.part(level, top, height), s),
            hidden: vec![false; width * height],
            places,
            taken: Vec::new(),
            ends: Vec::new(),
        };
        paper.hide_symbols(views, page);
        let area = |[x, y, w, h]: [f32; 4]| {
            let (u, v) = place((x, y));
            let k = s / view.staff.spacing_at(x);
            let inside = v + h * k > top && v - h * k < bottom;
            inside.then_some([u - w * k, v - h * k - top, u + w * k, v + h * k - top])
        };
        paper.taken = others(page).into_iter().filter_map(area).collect();
        let short = page.directions.iter().filter(|d| d.text.ends_with('.'));
        paper.ends = short
            .filter_map(|d| area([d.x, d.y, d.half_width, d.half_height]))
            .map(|[_, top, right, bottom]| [right - LAST * s, top, right, bottom])
            .collect();
        Some(paper)
    }

    /// Marks the pixels of an area in the view of the staff.
    fn hide(&mut self, x: (f32, f32), y: (f32, f32)) {
        let column = |x: f32| (x.max(0.0) as usize).min(self.width);
        let row = |y: f32| ((y - self.top).max(0.0) as usize).min(self.height);
        let (columns, rows) = (column(x.0)..column(x.1 + 1.0), row(y.0)..row(y.1 + 1.0));
        for y in rows {
            self.hidden[y * self.width..][columns.clone()].fill(true);
        }
    }

    /// Is there a vertical line? Those of other systems only stand at the same place by chance.
    fn has_line(&self, x: f32, (top, bottom): (f32, f32)) -> bool {
        const MIN_SHARE: f32 = 0.9;
        let side = 0.2 * self.spacing;
        let columns = (x - side).max(0.0) as usize..((x + side + 1.0).max(0.0) as usize).min(self.width);
        let rows = (top - self.top).max(0.0) as usize..((bottom - self.top).max(0.0) as usize).min(self.height);
        let dark = |y: &usize| columns.clone().any(|x| self.ink[y * self.width + x] > 0.5);
        !rows.is_empty() && rows.clone().filter(dark).count() as f32 >= MIN_SHARE * rows.len() as f32
    }

    fn hide_symbols(&mut self, views: &[CleanStaff], page: &Page) {
        let view = &views[self.staff];
        let (g, s) = (&view.geometry, self.spacing);
        let middle = (view.staff.x0 + view.staff.x1) / 2.0;
        let half = view.staff.thickness * s / view.staff.spacing_at(middle) / 2.0 + 0.06 * s;
        let line = |step: i32| g.line_y(LINES / 2) - step as f32 * s / 2.0;
        for k in -2..=2 {
            self.hide((0.0, self.width as f32), (line(2 * k) - half, line(2 * k) + half));
        }
        let near = self.staff.saturating_sub(1)..self.staff + 2;
        for h in page.heads.iter().filter(|h| near.contains(&h.staff)) {
            let (x, y) = g.from_page(h.x, h.y);
            self.hide((x - 0.7 * s, x + 0.7 * s), (y - 0.5 * s, y + 0.5 * s));
            for k in (6..=h.step.abs()).filter(|k| k % 2 == 0) {
                let own = y + (h.step - k * h.step.signum()) as f32 * s / 2.0;
                self.hide((x - 1.2 * s, x + 1.2 * s), (own - half, own + half));
            }
            if let Some(end) = h.stem_end {
                let (u, v) = g.from_page(end.0, end.1);
                self.hide((u - 0.15 * s, u + 0.15 * s), (y.min(v), y.max(v) + 0.1 * s));
            }
        }
        for b in page.barlines.iter().filter(|b| near.contains(&b.staff)) {
            let (x, y) = g.from_page(b.x, b.y);
            // It can go on to the next staff.
            let ends = page
                .barlines
                .iter()
                .filter(|o| o.staff.abs_diff(b.staff) == 1 && (o.x - b.x).abs() < s);
            let ends = ends.map(|o| g.from_page(o.x, o.y).1);
            let ends = ends.filter(|&v| self.has_line(x, (y.min(v) + 2.2 * s, y.max(v) - 2.2 * s)));
            let (top, bottom) = ends.fold((y, y), |(top, bottom), v| (v.min(top), v.max(bottom)));
            self.hide((x - 0.2 * s, x + 0.2 * s), (top - 2.2 * s, bottom + 2.2 * s));
        }
        let points = page
            .curves
            .iter()
            .filter(|c| near.contains(&c.staff))
            .flat_map(|c| &c.parts);
        for part in points {
            for w in part.windows(2) {
                let (a, b) = (g.from_page(w[0].0, w[0].1), g.from_page(w[1].0, w[1].1));
                let steps = (b.0 - a.0).abs().ceil().max(1.0) as i32;
                for k in 0..=steps {
                    let t = k as f32 / steps as f32;
                    let (x, y) = (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1));
                    self.hide((x, x), (y - 0.12 * s, y + 0.12 * s));
                }
            }
        }
    }

    /// Can a digit stand here?
    fn is_place(&self, x: f32, y: f32) -> bool {
        let inside = |p: &[f32; 4]| (p[0]..p[2]).contains(&x) && (p[1]..p[3]).contains(&y);
        self.places.iter().any(inside) && (!self.taken.iter().any(inside) || self.ends.iter().any(inside))
    }

    /// Is this a letter or the point of an abbreviation? A digit behind it can only be the last sign in its box.
    fn is_in_word(&self, m: &Match, t: &Template) -> bool {
        const OFF: f32 = 0.3;
        let (x, y) = m.center(t);
        let right = (m.x + t.width - BORDER) as f32;
        let inside = |p: &&[f32; 4]| (p[0]..p[2]).contains(&x) && (p[1]..p[3]).contains(&y);
        let mut words = self.ends.iter().filter(inside);
        words.any(|p| t.digit == 1 || (p[2] - right).abs() > OFF * self.spacing)
    }

    /// Is there another sign of the same height right beside this digit? Then both are parts of a number, even if the other
    /// one is no finger or not clear.
    fn is_in_number(&self, m: &Match, t: &Template) -> bool {
        /// Gap and widths in heights of the digit, and how much both heights and places can differ
        const GAP: f32 = 0.25;
        const WIDTH: std::ops::Range<f32> = 0.25..1.0;
        const OFF: f32 = 0.12;
        let (x0, x1) = (m.x + BORDER, m.x + t.width - BORDER);
        let (y0, y1) = (m.y + BORDER, m.y + t.height - BORDER);
        let height = (y1 - y0) as f32;
        let gap = (GAP * height) as usize;
        let mut seen = vec![false; self.width * self.height];
        let mut is_sign = |x: usize, y: usize| {
            let start = y * self.width + x;
            if seen[start] || self.ink[start] < INK {
                return false;
            }
            let (b, touches) = self.connected(start, &mut seen);
            let off = |a: usize, b: usize| (a as f32 - b as f32).abs() < OFF * height;
            let beside = b.x0 + 2 >= x1 || b.x1 <= x0 + 2;
            !touches && beside && off(b.y0, y0) && off(b.y1, y1) && WIDTH.contains(&(b.width() / height))
        };
        let mut columns = (x0.saturating_sub(gap)..x0).chain(x1..(x1 + gap).min(self.width));
        columns.any(|x| (y0..y1).any(|y| is_sign(x, y)))
    }

    fn visible(&self, i: usize) -> f32 {
        if self.hidden[i] { 0.0 } else { self.ink[i] }
    }

    /// Connected ink that touches no other symbol and has paper at both sides
    fn free(&self) -> Vec<Blob> {
        const PAPER: f32 = 0.35;
        let s = self.spacing;
        let mut seen = vec![false; self.width * self.height];
        let mut out = Vec::new();
        for start in 0..self.ink.len() {
            if seen[start] || self.ink[start] < INK {
                continue;
            }
            let (b, touches) = self.connected(start, &mut seen);
            let size = HEIGHT.contains(&(b.height() / s)) && WIDTH.contains(&(b.width() / s));
            let (x, y) = ((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0);
            if touches || !size || !self.is_place(x, y) {
                continue;
            }
            let beside = (PAPER * s) as usize;
            let empty = |mut columns: std::ops::Range<usize>| {
                columns.all(|x| (b.y0..b.y1).all(|y| self.ink[y * self.width + x] < INK))
            };
            if b.x0 >= beside && b.x1 + beside <= self.width && empty(b.x0 - beside..b.x0) && empty(b.x1..b.x1 + beside)
            {
                out.push(b);
            }
        }
        out
    }

    /// The box of the connected ink from a pixel on, and whether another symbol belongs to it
    fn connected(&self, start: usize, seen: &mut [bool]) -> (Blob, bool) {
        let (w, h) = (self.width, self.height);
        let mut open = vec![start];
        seen[start] = true;
        let mut touches = false;
        let one = |x: usize, y: usize| Blob {
            x0: x,
            x1: x + 1,
            y0: y,
            y1: y + 1,
        };
        let mut b = one(start % w, start / w);
        while let Some(i) = open.pop() {
            let (x, y) = (i % w, i / w);
            touches |= self.hidden[i];
            b = b.with(one(x, y));
            for v in y.saturating_sub(1)..(y + 2).min(h) {
                for u in x.saturating_sub(1)..(x + 2).min(w) {
                    let j = v * w + u;
                    if !seen[j] && self.ink[j] >= INK {
                        seen[j] = true;
                        open.push(j);
                    }
                }
            }
        }
        (b, touches)
    }

    fn picture(&self, b: &Blob) -> Picture {
        Picture::new(b.width(), b.height(), |x, y| {
            self.ink[(b.y0 + y) * self.width + b.x0 + x]
        })
    }

    /// Digits of one style around the notes
    fn matches(&self, templates: &[Template]) -> Vec<Match> {
        const STEP: usize = 2;
        const SCORE: f32 = 0.7;
        let (w, h) = (self.width, self.height);
        // Visible ink above and to the left of each pixel
        let mut sums = vec![0.0f64; (w + 1) * (h + 1)];
        for y in 0..h {
            let mut row = 0.0f64;
            for x in 0..w {
                row += self.visible(y * w + x) as f64;
                sums[(y + 1) * (w + 1) + x + 1] = sums[y * (w + 1) + x + 1] + row;
            }
        }
        let total = |x0: usize, x1: usize, y0: usize, y1: usize| {
            let at = |x: usize, y: usize| sums[y * (w + 1) + x];
            (at(x1, y1) - at(x0, y1) - at(x1, y0) + at(x0, y0)) as f32
        };
        let mut found: Vec<Match> = Vec::new();
        for (k, t) in templates.iter().enumerate() {
            if t.width >= w || t.height >= h {
                continue;
            }
            for y in (0..h - t.height).step_by(STEP) {
                for x in (0..w - t.width).step_by(STEP) {
                    let ink = total(x, x + t.width, y, y + t.height);
                    if ink < 0.3 * t.total || ink > 1.8 * t.total {
                        continue;
                    }
                    if !self.is_place((x + t.width / 2) as f32, (y + t.height / 2) as f32) {
                        continue;
                    }
                    if t.likeness(self, x, y, 2) > SCORE - 0.2 {
                        let near = (y.saturating_sub(1)..=y + 1)
                            .flat_map(|v| (x.saturating_sub(1)..=x + 1).map(move |u| (u, v)));
                        let best = near.map(|(u, v)| (t.likeness(self, u, v, 1), u, v));
                        let best = best.max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
                        found.push(Match {
                            template: k,
                            x: best.1,
                            y: best.2,
                            score: best.0,
                            next: 0.0,
                        });
                    }
                }
            }
        }
        found.sort_by(|a, b| b.score.total_cmp(&a.score));
        let mut out: Vec<Match> = Vec::new();
        let near = |a: &Match, b: &Match, x: f32, y: f32| {
            let ((u, v), (p, q)) = (a.center(&templates[a.template]), b.center(&templates[b.template]));
            (u - p).abs() < x && (v - q).abs() < y
        };
        for m in found.iter().filter(|m| m.score >= SCORE) {
            let t = &templates[m.template];
            if out
                .iter()
                .any(|o| near(o, m, 0.8 * t.width as f32, 0.8 * t.height as f32))
            {
                continue;
            }
            let others = found
                .iter()
                .filter(|o| o.template != m.template && near(o, m, 6.0, 6.0));
            out.push(Match {
                next: others.map(|o| o.score).fold(0.0, f32::max),
                ..*m
            });
        }
        out
    }
}

/// Does it look more like this digit than like any other one? `next`: likeness of the next best one. What hardly differs
/// from the shape of the digit can be closer to another one.
fn is_distinct(score: f32, next: f32) -> bool {
    const SURE: f32 = 0.94;
    score > next + if score >= SURE { 0.025 } else { 0.05 }
}

/// Is it certain enough? A 1 is hardly more than a stroke, so it has to be clearer than the others, unless it stands right
/// above or below one of them (`beside`).
fn is_clear(m: &Match, t: &Template, p: &Paper, beside: bool) -> bool {
    /// No other digit is nearly as similar.
    const APART: f32 = 0.1;
    let (least, seen) = match t.digit {
        1 if beside => (0.86, 0.65),
        1 => (0.9, 0.65),
        _ if m.score > m.next + APART => (0.85, 0.4),
        _ => (0.86, 0.4),
    };
    m.score >= least && is_distinct(m.score, m.next) && t.seen(p, m.x, m.y) >= seen
}

/// Is this 1 a piece of a longer stroke, as of a circle drawn with a pencil? That goes on above and below it, or into something
/// that hides it. `sides`: is another digit there?
fn is_part_of_a_line(m: &Match, t: &Template, p: &Paper, sides: [bool; 2]) -> bool {
    /// Rows beyond the digit in heights of it, and how many of them have to be visible
    const REACH: f32 = 0.5;
    const VISIBLE: usize = 3;
    /// So dark it is there, compared with the stroke of the digit
    const DARK: f32 = 0.5;
    /// Half the width in which the stroke stays, and where paper is beside it, in heights of the digit
    const WIDTH: (f32, f32) = (0.25, 0.6);
    let height = (t.height - 2 * BORDER) as f32;
    let x = m.x + t.width / 2;
    let columns = |half: f32| {
        let half = (half * height) as usize;
        x.saturating_sub(half)..(x + half + 1).min(p.width)
    };
    // The darkest pixel of the stroke in a row, nothing if it is hidden
    let stroke = |y: usize| {
        let at = |x: usize| y * p.width + x;
        let own = columns(WIDTH.0);
        let seen = y < p.height && !own.clone().any(|x| p.hidden[at(x)]);
        seen.then(|| {
            let dark = own.map(|x| p.ink[at(x)]).fold(0.0, f32::max);
            let around = columns(WIDTH.1);
            let edges = [around.start, around.end - 1].map(|x| p.ink[at(x)]);
            // A beam or a staff line goes on to the sides.
            if edges.iter().all(|&e| e >= 0.5 * dark) {
                0.0
            } else {
                dark
            }
        })
    };
    let inside: Vec<f32> = (m.y + BORDER..m.y + t.height - BORDER).filter_map(stroke).collect();
    let own = average(inside.into_iter());
    let reach = (REACH * height) as usize;
    let (top, bottom) = (m.y + BORDER, m.y + t.height - BORDER);
    let beyond = [
        top.saturating_sub(reach + 2)..top.saturating_sub(2),
        bottom + 2..bottom + 2 + reach,
    ];
    // Whether the stroke goes on there, or nothing if that is hidden
    let goes_on = beyond.map(|rows| {
        let all: Vec<f32> = rows.filter_map(stroke).collect();
        (all.len() >= VISIBLE).then(|| average(all.into_iter()) >= DARK * own)
    });
    let ends = [0, 1].map(|i| if sides[i] { Some(false) } else { goes_on[i] });
    !ends.contains(&Some(false)) && ends.contains(&Some(true))
}

/// A place in a [`Paper`] that looks like a digit
#[derive(Clone, Copy)]
struct Match {
    template: usize,
    x: usize,
    y: usize,
    score: f32,
    /// Likeness of the next digit
    next: f32,
}

impl Match {
    fn center(&self, t: &Template) -> (f32, f32) {
        (
            self.x as f32 + t.width as f32 / 2.0,
            self.y as f32 + t.height as f32 / 2.0,
        )
    }
}

impl Style {
    fn of(papers: &[Paper], fonts: &[Vec<Letter>]) -> Option<Style> {
        /// So similar are ink and digits at first sight, whatever their thickness is.
        const FIRST: f32 = 0.6;
        /// From sharp to blurred, see [`Template::new`]
        const SOFT: [usize; 5] = [1, 4, 8, 14, BLURRED];
        const BLURRED: usize = 24;
        /// So many pieces of ink are tried for that.
        const TRIED: usize = 10;
        /// So similar are clear digits to those of a font.
        const LIKE: f32 = 0.82;
        /// So similar are digits to one of the fonts at least if they show how the digits look.
        const SAMPLE: f32 = 0.78;
        /// At least so many of them, with at least two different digits
        const COUNT: usize = 3;
        /// Largest difference in size
        const EVEN: f32 = 0.1;
        let pictures: Vec<Picture> = fonts.iter().flat_map(|f| letters(f)).map(Picture::of_letter).collect();
        // Ink that could be a digit, the most similar first
        let mut blobs: Vec<(usize, Blob, f32)> = Vec::new();
        for (i, p) in papers.iter().enumerate() {
            for b in p.free() {
                let own = p.picture(&b);
                let alike = pictures.iter().filter(|o| (0.7..1.4).contains(&(own.ratio / o.ratio)));
                let like = alike.map(|o| own.likeness(o)).fold(0.0, f32::max);
                if like > FIRST {
                    blobs.push((i, b, like));
                }
            }
        }
        blobs.sort_by(|a, b| b.2.total_cmp(&a.2));
        // Some of them tell how sharp the page is.
        let most_alike = |soft: usize| -> f32 {
            let best = |&(i, b, _): &(usize, Blob, f32)| {
                let all = fonts.iter().flat_map(|f| letters(f));
                let all = all.map(|l| Template::new(l, (b.y1 - b.y0) as f32 / l.height as f32, soft));
                all.map(|t| t.around(&papers[i], &b)).fold(0.0, f32::max)
            };
            blobs.iter().take(TRIED).map(best).sum()
        };
        // The sharpest one that is about as good as the best
        let alike = SOFT.map(most_alike);
        let enough = 0.997 * alike.iter().copied().fold(0.0, f32::max);
        let soft = SOFT[alike.iter().position(|&a| a >= enough)?];
        // In blurred images a 2 looks like a 3. Better none than wrong ones.
        if soft == BLURRED {
            return None;
        }
        // All fonts in all sizes, made when they are needed first
        let mut sizes: Vec<Option<Vec<Vec<Template>>>> = Vec::new();
        let mut votes: Vec<Vote> = Vec::new();
        for &(i, b, _) in &blobs {
            let p = &papers[i];
            let height = b.y1 - b.y0;
            sizes.resize_with(sizes.len().max(height + 1), || None);
            let all = sizes[height].get_or_insert_with(|| {
                let scaled = |l: &Letter| Template::new(l, height as f32 / l.height as f32, soft);
                fonts.iter().map(|f| letters(f).map(scaled).collect()).collect()
            });
            let best = |f: &Vec<Template>| {
                let all = f.iter().map(|t| (t.digit, t.around(p, &b)));
                all.max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((0, 0.0))
            };
            let likes: Vec<(u8, f32)> = all.iter().map(best).collect();
            let most = |slanted: bool| {
                let own = likes.iter().enumerate();
                let own = own.filter(|(i, _)| SLANTED.contains(i) == slanted);
                own.map(|v| v.1.1).fold(0.0, f32::max)
            };
            if most(false) >= SAMPLE && most(false) > most(true) {
                votes.push(Vote {
                    paper: i,
                    blob: b,
                    likes,
                });
            }
        }
        // Most of the same size
        let even = |v: &Vote, height: f32| (v.blob.height() / height - 1.0).abs() < EVEN;
        let count = |height: f32| votes.iter().filter(|v| even(v, height)).count();
        let heights = votes.iter().map(|v| v.blob.height());
        let height = heights.max_by(|&a, &b| count(a).cmp(&count(b)).then(b.total_cmp(&a)))?;
        votes.retain(|v| even(v, height));
        let best = |v: &Vote| {
            let own = v.likes.iter().enumerate().filter(|(i, _)| !SLANTED.contains(i));
            own.map(|l| *l.1).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((0, 0.0))
        };
        let clear = votes.iter().map(|v| (v.paper, best(v).0, v.blob)).collect();
        votes.retain(|v| best(v).1 >= LIKE);
        // Each digit counts the same. Otherwise the many 1s decide, which are similar in all fonts.
        let sum = |f: usize| -> f32 {
            let mean = |digit: u8| average(votes.iter().filter(|v| best(v).0 == digit).map(|v| v.likes[f].1));
            (1..=5).map(mean).sum()
        };
        let upright = (0..fonts.len()).filter(|f| !SLANTED.contains(f));
        let font = upright.max_by(|&a, &b| sum(a).total_cmp(&sum(b)))?;
        votes.retain(|v| v.likes[font].1 >= LIKE);
        let digit = |v: &Vote| v.likes[font].0;
        let different = votes.iter().any(|v| digit(v) != digit(&votes[0]));
        let size = |v: &Vote| {
            let own = letters(&fonts[font]).find(|l| l.char as u8 - b'0' == digit(v));
            own.map(|l| v.blob.height() / l.height as f32)
        };
        let mut scales: Vec<f32> = votes.iter().filter_map(size).collect();
        scales.sort_by(f32::total_cmp);
        (votes.len() >= COUNT && different).then(|| Style {
            font,
            scale: scales[scales.len() / 2],
            soft,
            clear,
        })
    }
}

/// The mean, 0 for nothing
fn average(all: impl Iterator<Item = f32>) -> f32 {
    let (sum, n) = all.fold((0.0, 0), |(sum, n), v| (sum + v, n + 1));
    sum / n.max(1) as f32
}

/// A piece of ink that looks like a digit, with the best digit of each font and its likeness
struct Vote {
    paper: usize,
    blob: Blob,
    likes: Vec<(u8, f32)>,
}

fn letters(font: &[Letter]) -> impl Iterator<Item = &Letter> {
    font.iter().filter(|l| DIGITS.contains(&l.char))
}

/// Paper around the digits of a template, in pixels
const BORDER: usize = 3;

/// A digit in the size of the page with a border of paper
struct Template {
    digit: u8,
    width: usize,
    height: usize,
    ink: Vec<f32>,
    total: f32,
}

impl Template {
    /// `soft`: how often it is softened
    fn new(l: &Letter, scale: f32, soft: usize) -> Template {
        let size = |n: usize| (n as f32 * scale).round().max(1.0) as usize;
        let (w, h) = (size(l.width), size(l.height));
        let (width, height) = (w + 2 * BORDER, h + 2 * BORDER);
        let mut ink = vec![0.0; width * height];
        for (y, x) in (0..h).flat_map(|y| (0..w).map(move |x| (y, x))) {
            ink[(y + BORDER) * width + x + BORDER] = mean(l, (x, w), (y, h));
        }
        for _ in 0..soft {
            let at = |x: i32, y: i32| {
                let inside = (0..width as i32).contains(&x) && (0..height as i32).contains(&y);
                if inside {
                    ink[y as usize * width + x as usize]
                } else {
                    0.0
                }
            };
            let around = [(0, 0, 4.0), (1, 0, 1.0), (-1, 0, 1.0), (0, 1, 1.0), (0, -1, 1.0)];
            let softer = |i: usize| {
                let (x, y) = ((i % width) as i32, (i / width) as i32);
                around.iter().map(|&(dx, dy, k)| k * at(x + dx, y + dy)).sum::<f32>() / 8.0
            };
            ink = (0..width * height).map(softer).collect();
        }
        Template {
            digit: l.char as u8 - b'0',
            width,
            height,
            total: ink.iter().sum(),
            ink,
        }
    }

    /// Correlation with the visible pixels, 1 for the same shape. `step`: only every such pixel counts.
    fn likeness(&self, p: &Paper, x: usize, y: usize, step: usize) -> f32 {
        let (mut n, mut a, mut b, mut aa, mut bb, mut ab) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
        for row in (0..self.height).step_by(step) {
            let from = (y + row) * p.width + x;
            let (ink, hidden) = (&p.ink[from..][..self.width], &p.hidden[from..][..self.width]);
            let own = &self.ink[row * self.width..][..self.width];
            for ((&v, &h), &t) in ink.iter().zip(hidden).zip(own).step_by(step) {
                if !h {
                    (n, a, b) = (n + 1.0, a + v, b + t);
                    (aa, bb, ab) = (aa + v * v, bb + t * t, ab + v * t);
                }
            }
        }
        if n * (step * step) as f32 <= 0.4 * self.ink.len() as f32 {
            return 0.0;
        }
        let (va, vb) = (aa - a * a / n, bb - b * b / n);
        (ab - a * b / n) / (va * vb).sqrt().max(1e-3)
    }

    /// The best likeness in the middle of a box
    fn around(&self, p: &Paper, b: &Blob) -> f32 {
        let place = self.place(p, b);
        place.map_or(0.0, |(x, y)| self.likeness(p, x, y, 1))
    }

    /// The best place in the middle of a box
    fn place(&self, p: &Paper, b: &Blob) -> Option<(usize, usize)> {
        let (x, y) = ((b.x0 + b.x1) as i32 / 2, (b.y0 + b.y1) as i32 / 2);
        let (left, top) = (x - self.width as i32 / 2, y - self.height as i32 / 2);
        let near = (-2..=2).flat_map(|dy| (-2..=2).map(move |dx| (left + dx, top + dy)));
        let inside = near.filter(|&(x, y)| {
            x >= 0 && y >= 0 && x as usize + self.width <= p.width && y as usize + self.height <= p.height
        });
        let inside = inside.map(|(x, y)| (x as usize, y as usize));
        let all = inside.map(|(x, y)| (self.likeness(p, x, y, 1), (x, y)));
        all.max_by(|a, b| a.0.total_cmp(&b.0)).map(|a| a.1)
    }

    /// The same digit as it is printed on the page
    fn learned(&self, samples: &[(&Paper, usize, usize)]) -> Template {
        let mean = |i: usize| {
            let own = |(p, x, y): &(&Paper, usize, usize)| p.ink[(y + i / self.width) * p.width + x + i % self.width];
            // The font counts as one more.
            (self.ink[i] + samples.iter().map(own).sum::<f32>()) / (samples.len() + 1) as f32
        };
        let ink: Vec<f32> = (0..self.ink.len()).map(mean).collect();
        Template {
            total: ink.iter().sum(),
            ink,
            ..*self
        }
    }

    /// Share of its ink that nothing hides
    fn seen(&self, p: &Paper, x: usize, y: usize) -> f32 {
        let at = |i: usize| p.hidden[(y + i / self.width) * p.width + x + i % self.width];
        let seen = self.ink.iter().enumerate().filter(|(i, _)| !at(*i));
        seen.map(|(_, v)| v).sum::<f32>() / self.total
    }
}

/// Ink of a letter in one pixel of a picture with another size
fn mean(l: &Letter, (x, w): (usize, usize), (y, h): (usize, usize)) -> f32 {
    let span = |k: usize, n: usize, size: usize| {
        let step = size as f32 / n as f32;
        (k as f32 * step, (k + 1) as f32 * step)
    };
    let ((x0, x1), (y0, y1)) = (span(x, w, l.width), span(y, h, l.height));
    let mut sum = 0.0;
    for v in y0 as usize..(y1.ceil() as usize).min(l.height) {
        let share = y1.min(v as f32 + 1.0) - y0.max(v as f32);
        for u in x0 as usize..(x1.ceil() as usize).min(l.width) {
            sum += share * (x1.min(u as f32 + 1.0) - x0.max(u as f32)) * l.ink[v * l.width + u];
        }
    }
    sum / ((x1 - x0) * (y1 - y0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corrections::{Change, Corrections, FingeringAt};
    use crate::directions::Direction;
    use crate::drawing::Drawing;
    use crate::heads::{Known, detect_heads};
    use crate::recognize::Recognizer;
    use crate::to_musicxml;

    const UPRIGHT: usize = 1;
    const SIZE: f32 = 24.0;

    fn print(page: &mut Drawing, font: usize, digit: char, x: f32, y: f32) {
        let font = &fonts()[font];
        page.print(font.iter().find(|l| l.char == digit).unwrap(), (x, y), SIZE);
    }

    /// Digit and step of its note, from left to right and from top to bottom
    fn found(page: &Page) -> Vec<(u8, i32)> {
        let mut all: Vec<&Fingering> = page.fingerings.iter().collect();
        all.sort_by_key(|f| ((f.x / 40.0) as i32, -page.heads[f.head].step, f.change));
        all.iter().map(|f| (f.digit, page.heads[f.head].step)).collect()
    }

    /// Six notes with fingerings, the last one with the digit of a tuplet
    fn page() -> Drawing {
        let mut page = Drawing::staff();
        for (x, step) in [(200.0, 1), (320.0, 2), (560.0, -1), (560.0, 1), (700.0, -3), (850.0, 1)] {
            page.head(x, step, 1.0);
        }
        for (x, step) in [(200.0, 1), (320.0, 2), (560.0, 1), (850.0, 1)] {
            page.stem(x, step, 1.0, page.y(step - 7));
        }
        page.head(440.0, 0, 1.0);
        page.stem(440.0, 0, 1.0, page.y(7));
        // This stem goes through its digit.
        let stem = page.stem(700.0, -3, 1.0, page.y(9));
        let above = page.y(4) - 25.0;
        for (digit, x, y) in [
            ('3', 200.0, above),
            ('5', 320.0, above),
            ('1', 440.0, above - 20.0),
            ('4', 560.0, above - 28.0),
            ('2', 560.0, above),
            ('5', stem - 5.0, above),
        ] {
            print(&mut page, UPRIGHT, digit, x, y);
        }
        print(&mut page, SLANTED[0], '3', 850.0, above);
        page
    }

    const ALL: [(u8, i32); 6] = [(3, 1), (5, 2), (1, 0), (4, 1), (2, -1), (5, -3)];

    #[test]
    fn sure_digits_can_look_like_another_one() {
        assert!(is_distinct(0.945, 0.913) && !is_distinct(0.945, 0.93));
        assert!(is_distinct(0.9, 0.84) && !is_distinct(0.9, 0.868));
    }

    #[test]
    fn digits_of_one_style_belong_to_notes() {
        let read = Recognizer::new(page().image()).run(&Corrections::default());
        assert_eq!(found(&read), ALL);
        let xml = to_musicxml(&read);
        let fingers = xml.matches("<technical><fingering placement=\"above\">").count();
        assert_eq!((fingers, xml.matches("</technical>").count()), (6, 6));
    }

    #[test]
    fn staccato_dots_right_above_digits() {
        use crate::articulations::ArticulationKind;
        let mut page = page();
        // Below the staff
        page.head(500.0, -2, 1.0);
        page.stem(500.0, -2, 1.0, page.y(5));
        let y = page.y(-4) + 8.0;
        page.line((499.5, y), (500.5, y), 7.0);
        print(&mut page, UPRIGHT, '2', 500.0, y + 20.0);
        let read = Recognizer::new(page.image()).run(&Corrections::default());
        assert_eq!(read.fingerings.len(), ALL.len() + 1);
        let dots: Vec<_> = read.articulations.iter().collect();
        assert!(dots.len() == 1 && dots[0].kind == ArticulationKind::Staccato && !dots[0].above);
        assert_eq!(read.heads[dots[0].head.unwrap()].step, -2);
    }

    #[test]
    fn a_single_kind_of_digit_is_no_fingering() {
        let mut page = Drawing::staff();
        let above = page.y(4) - 25.0;
        for x in [200.0, 400.0, 600.0, 800.0] {
            page.head(x, 1, 1.0);
            page.stem(x, 1, 1.0, page.y(-6));
            print(&mut page, UPRIGHT, '3', x, above);
        }
        let read = Recognizer::new(page.image()).run(&Corrections::default());
        assert_eq!(found(&read), []);
    }

    #[test]
    fn soft_and_blurred_pages() {
        let read = |sigma: f32| {
            let image = image::imageops::blur(page().image(), sigma);
            found(&Recognizer::new(&image).run(&Corrections::default()))
        };
        assert_eq!(read(1.3), ALL);
        assert_eq!(read(3.0), []);
    }

    #[test]
    fn strokes_of_accidentals_are_no_digits() {
        let mut page = page();
        page.head(1000.0, 0, 1.0);
        page.stem(1000.0, 0, 1.0, page.y(-7));
        page.sign(crate::AccidentalKind::Sharp, 970.0, 0, 1.0);
        let read = Recognizer::new(page.image()).run(&Corrections::default());
        assert_eq!(read.accidentals.len(), 1);
        let inside = |x: f32, y: f32| {
            let all = others(&read);
            all.iter().any(|o| (o[0] - x).abs() < o[2] && (o[1] - y).abs() < o[3])
        };
        assert!(inside(967.0, page.y(2)) && inside(973.0, page.y(-2)));
        assert!(!inside(1000.0, page.y(4) - 25.0));
        assert_eq!(found(&read), ALL);
    }

    #[test]
    fn digits_of_a_chord_right_above_each_other() {
        let mut page = page();
        let above = page.y(4) - 25.0;
        page.head(1000.0, 1, 1.0);
        page.head(1000.0, -1, 1.0);
        page.stem(1000.0, 1, 1.0, page.y(-6));
        print(&mut page, UPRIGHT, '4', 1000.0, above - 27.0);
        print(&mut page, UPRIGHT, '1', 1000.0, above);
        let read = Recognizer::new(page.image()).run(&Corrections::default());
        assert_eq!(found(&read)[ALL.len()..], [(4, 1), (1, -1)]);
    }

    #[test]
    fn numbers_are_no_fingerings() {
        // Two digits right beside each other, or two fingers for one note
        let read = |apart: f32| {
            let mut page = page();
            page.head(1000.0, 0, 1.0);
            page.stem(1000.0, 0, 1.0, page.y(-7));
            let above = page.y(4) - 25.0;
            print(&mut page, UPRIGHT, '3', 990.0, above);
            print(&mut page, UPRIGHT, '1', 990.0 + apart, above);
            found(&Recognizer::new(page.image()).run(&Corrections::default()))
        };
        assert_eq!(read(17.0), ALL);
        assert_eq!(read(26.0)[ALL.len()..], [(3, 0), (1, 0)]);
    }

    #[test]
    fn other_digits_make_a_number() {
        let eight = chord_fonts().into_iter().flatten().find(|l| l.char == '8').unwrap();
        let read = |apart: f32| {
            let mut page = page();
            page.head(1000.0, 0, 1.0);
            page.stem(1000.0, 0, 1.0, page.y(-7));
            let above = page.y(4) - 25.0;
            print(&mut page, UPRIGHT, '3', 990.0, above);
            page.print(&eight, (990.0 + apart, above), SIZE);
            found(&Recognizer::new(page.image()).run(&Corrections::default()))
        };
        assert_eq!(read(18.0), ALL);
        assert_eq!(read(30.0)[ALL.len()..], [(3, 0)]);
    }

    #[test]
    fn digit_right_behind_an_abbreviation() {
        let mut page = page();
        page.head(1000.0, 0, 1.0);
        page.stem(1000.0, 0, 1.0, page.y(-7));
        let above = page.y(4) - 25.0;
        print(&mut page, UPRIGHT, '3', 1000.0, above);
        let mut read = Recognizer::new(page.image()).run(&Corrections::default());
        // The box of the word before it reaches to the right edge of the digit, or farther.
        let mut found = |text: &str, right: f32| {
            read.directions = vec![Direction {
                staff: 0,
                text: text.into(),
                x: right - 50.0,
                y: above,
                half_width: 50.0,
                half_height: 14.0,
                score: 1.0,
                framed: false,
                manual: false,
            }];
            let all = detect_digits(&page.level(), &page.views(), &read);
            all.iter().any(|d| d.digit == 3 && (d.x - 1000.0).abs() < 5.0)
        };
        assert!(found("cresc.", 1008.0));
        assert!(!found("dolce", 1008.0) && !found("cresc.", 1020.0));
    }

    #[test]
    fn fingerings_by_hand() {
        let mut recognizer = Recognizer::new(page().image());
        let first = recognizer.run(&Corrections::default());
        let (f, h) = (&first.fingerings, &first.heads);
        let place = |i: usize| (f[i].x, f[i].y);
        let on = |i: usize| (h[f[i].head].x, h[f[i].head].y);
        let new = |i: usize, place, digit| {
            Some(FingeringAt {
                on: on(i),
                place,
                digit,
            })
        };
        let below = (on(1).0, on(1).1 + 90.0);
        let by_hand = Corrections {
            fingerings: vec![
                Change {
                    at: Some(place(0)),
                    new: None,
                },
                Change {
                    at: Some(place(1)),
                    new: new(1, below, 2),
                },
                // A second finger for the same note
                Change {
                    at: None,
                    new: new(2, (place(2).0 + 25.0, place(2).1), 4),
                },
                Change {
                    at: None,
                    new: new(2, place(2), 6),
                },
            ],
            ..Default::default()
        };
        let read = recognizer.run(&by_hand);
        assert_eq!(found(&read), [(2, 2), (1, 0), (4, 0), (4, 1), (2, -1), (5, -3)]);
        let all: Vec<_> = read.fingerings.iter().map(|f| (f.manual, f.above, f.change)).collect();
        assert_eq!(
            all[..3],
            [(true, false, false), (false, true, false), (true, true, true)]
        );
        let both = "<technical><fingering placement=\"above\">1</fingering>\
            <fingering substitution=\"yes\" placement=\"above\">4</fingering></technical>";
        assert!(to_musicxml(&read).contains(both));
        // Without its note, a digit is gone. The others stay with their notes.
        let gone = Corrections {
            notes: vec![Change {
                at: Some(on(0)),
                new: None,
            }],
            ..Default::default()
        };
        assert_eq!(found(&recognizer.run(&gone)), ALL[1..]);
    }

    #[test]
    fn digits_and_their_notes() {
        let mut page = Drawing::staff();
        for (x, step) in [(300.0, 1), (500.0, -3), (500.0, 1)] {
            page.head(x, step, 1.0);
            page.stem(x, step, 1.0, page.y(8));
        }
        let views = page.views();
        let heads = detect_heads(&views, &Known::default());
        let staves = [views[0].staff.clone()];
        let digit = |digit: u8, x: f32, y: f32| Digit {
            digit,
            x,
            y,
            half_width: 8.0,
            half_height: 12.0,
            score: 1.0,
        };
        let own = |digits: &[Digit]| -> Vec<(u8, i32, bool)> {
            let all = assign_digits(digits, &heads, &staves);
            all.iter().map(|f| (f.digit, heads[f.head].step, f.change)).collect()
        };
        let above = page.y(8) - 20.0;
        // Another finger takes over the note. Alone, a digit there belongs to no note.
        let (first, second) = (digit(3, 300.0, above), digit(5, 328.0, above));
        assert_eq!(own(&[second.clone(), first]), [(3, 1, false), (5, 1, true)]);
        assert_eq!(own(&[second]), []);
        // A single digit belongs to the outer note of a chord, one in front of it to the note at its height.
        assert_eq!(own(&[digit(5, 500.0, above)]), [(5, 1, false)]);
        assert_eq!(own(&[digit(1, 500.0, page.y(-4) + 25.0)]), [(1, -3, false)]);
        assert_eq!(own(&[digit(2, 472.0, page.y(-3))]), [(2, -3, false)]);
        let beside = [digit(4, 472.0, page.y(1) + 4.0), digit(1, 472.0, page.y(-3))];
        assert_eq!(own(&beside), [(4, 1, false), (1, -3, false)]);
        // Right above a note, but at the height of the next one
        let mut page = Drawing::staff();
        for (x, step) in [(300.0, 5), (330.0, 9)] {
            page.head(x, step, 1.0);
            page.stem(x, step, 1.0, page.y(-3));
        }
        let views = page.views();
        let heads = detect_heads(&views, &Known::default());
        let all = assign_digits(&[digit(2, 300.0, page.y(8))], &heads, &staves);
        assert_eq!(all.iter().map(|f| heads[f.head].step).collect::<Vec<_>>(), [5]);
    }

    /// Paper with nothing on it but these digits, and the templates for them
    fn paper(digits: &[(char, usize)]) -> (Paper, Vec<Template>) {
        let font = &fonts()[UPRIGHT];
        let template = |digit: char| {
            let letter = font.iter().find(|l| l.char == digit).unwrap();
            Template::new(letter, SIZE / letter.height as f32, 1)
        };
        let all: Vec<Template> = digits.iter().map(|d| template(d.0)).collect();
        let (width, height) = (200, all[0].height);
        let mut paper = Paper {
            staff: 0,
            top: 0.0,
            width,
            height,
            spacing: 20.0,
            ink: vec![0.0; width * height],
            hidden: vec![false; width * height],
            places: Vec::new(),
            taken: Vec::new(),
            ends: Vec::new(),
        };
        for (t, &(_, x)) in all.iter().zip(digits) {
            for (row, u) in (0..height.min(t.height)).flat_map(|row| (0..t.width).map(move |u| (row, u))) {
                paper.ink[row * width + x + u] += t.ink[row * t.width + u];
            }
        }
        (paper, all)
    }

    fn found_at(x: usize) -> Match {
        Match {
            template: 0,
            x,
            y: 0,
            score: 0.95,
            next: 0.7,
        }
    }

    #[test]
    fn digits_beside_others_or_unlike_them_can_be_less_clear() {
        let clear = |digit: char, score: f32, next: f32, beside: bool| {
            let (paper, all) = paper(&[(digit, 100)]);
            let found = Match {
                score,
                next,
                ..found_at(100)
            };
            is_clear(&found, &all[0], &paper, beside)
        };
        assert_eq!([true, false].map(|b| clear('1', 0.88, 0.75, b)), [true, false]);
        assert_eq!([0.7, 0.79].map(|next| clear('4', 0.855, next, false)), [true, false]);
    }

    #[test]
    fn piece_of_a_longer_stroke_is_no_1() {
        // What is above and below the 1: a stroke, a beam or something that hides it
        #[derive(Clone, Copy, PartialEq)]
        enum Beyond {
            Paper,
            Stroke,
            Beam,
            Hidden,
        }
        use Beyond::*;
        let is_part = |beyond: [Beyond; 2]| {
            let (mut paper, all) = paper(&[('1', 100)]);
            let (t, w) = (&all[0], paper.width);
            let high = t.height;
            let empty = vec![0.0; w * high];
            paper.ink = [&empty[..], &paper.ink, &empty].concat();
            (paper.height, paper.hidden) = (3 * high, vec![false; 3 * w * high]);
            for (what, rows) in beyond.into_iter().zip([0..high + BORDER, 2 * high - BORDER..3 * high]) {
                let middle = 100 + t.width / 2;
                let columns = if what == Beam { 0..w } else { middle - 1..middle + 2 };
                for i in rows.flat_map(|y| columns.clone().map(move |x| y * w + x)) {
                    match what {
                        Paper => {}
                        Stroke | Beam => paper.ink[i] = 0.7,
                        Hidden => paper.hidden[i] = true,
                    }
                }
            }
            let found = Match {
                y: high,
                ..found_at(100)
            };
            is_part_of_a_line(&found, t, &paper, [false; 2])
        };
        assert!(is_part([Stroke, Stroke]) && is_part([Hidden, Stroke]) && is_part([Stroke, Hidden]));
        assert!(!is_part([Paper, Paper]) && !is_part([Stroke, Paper]) && !is_part([Hidden, Hidden]));
        assert!(!is_part([Beam, Beam]) && !is_part([Stroke, Beam]));
    }

    #[test]
    fn a_hidden_stroke_is_no_1() {
        let clear = |digit: char, share: f32| {
            let (mut paper, all) = paper(&[(digit, 100)]);
            paper.hide((0.0, paper.width as f32), (0.0, share * paper.height as f32));
            is_clear(&found_at(100), &all[0], &paper, false)
        };
        assert_eq!((clear('1', 0.2), clear('1', 0.5)), (true, false));
        assert_eq!((clear('4', 0.2), clear('4', 0.5)), (true, true));
    }
}

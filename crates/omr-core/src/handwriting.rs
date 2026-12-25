//! Notes written by hand. Their heads are small and round, are not exactly on their step, and the stem starts anywhere
//! near them. So the heads are searched first, wherever they are, and then each stem takes the head at its end.

use super::{HeadKind, Hit, NoteHead, StaffFinder, Stem, StemDirection, Template};
use crate::accidentals::{Accidental, AccidentalKind};
use crate::barlines::{Barline, BarlineKind};
use crate::components::{Component, components};
use crate::dewarp::DewarpOptions;
use crate::symbols::{Cover, Span, spans};
use std::ops::Range;

/// Half axes of the heads in staff spacings: filled ones are smaller than hollow ones.
const FILLED: [(f32, f32); 3] = [(0.36, 0.31), (0.44, 0.37), (0.54, 0.44)];
const HOLLOW: [(f32, f32); 6] = [
    (0.42, 0.38),
    (0.5, 0.42),
    (0.58, 0.46),
    (0.66, 0.5),
    // On ledger lines, they are often upright.
    (0.34, 0.42),
    (0.38, 0.5),
];
const MIN_INSIDE: f32 = 0.8;
const MIN_RING: f32 = 0.72;
const MIN_PART: f32 = 0.45;
/// A ring that is hardly by chance
const CLEAR_RING: f32 = 0.95;
const CLEAR_OUTER_RING: f32 = 0.8;
/// Ink of the smallest head, in squared staff spacings
const MIN_INK: f32 = 0.12;
/// Coverage of the middle of a head: at most that much for hollow ones, at least that much for filled ones.
const MAX_CORE: f32 = 0.4;
const MAX_HOLE: f32 = 0.6;
const MIN_CORE: f32 = 0.6;
const MIN_SCORE: f32 = 0.6;
/// Smallest quality of a whole note.
const MIN_WHOLE: f32 = 0.9;
/// The same on a ledger line, which makes the ring uneven.
const MIN_OUTER_WHOLE: f32 = 0.8;

/// Distance of two heads, 1 = their outlines touch.
const MIN_APART: f32 = 0.77;
/// Largest distance between a head and the end of its stem, and beside its stem.
const MAX_GAP: f32 = 1.0;
/// The same if the stem has a second head at its end.
const MAX_SHARED_GAP: f32 = 1.9;
const MAX_CLEAR_GAP: f32 = 1.3;
const MAX_ASIDE: f32 = 0.95;
/// Smallest quality of a head in the middle of a stroke.
const MIN_INNER: f32 = 0.75;
/// Shortest stem beyond its head.
const MIN_FREE: f32 = 1.8;
/// Clef and key signature at the start of the line.
const SIGNATURE: f32 = 5.0;
/// Steps above and below the middle line up to which there are notes; the lyrics follow.
const STEPS: std::ops::RangeInclusive<i32> = -7..=10;

/// The lowest notes are close to the lyrics.
const MIN_LOWEST: f32 = 0.93;
/// How close to a line or to the middle of a space the ink of a head is if it decides its step, in steps
const CLEAR_STEP: f32 = 0.4;

struct Shape {
    axes: (f32, f32),
    hollow: bool,
    inside: Vec<Span>,
    ring: Vec<Span>,
    /// The ring in four parts: a slur is open on one side.
    parts: [Vec<Span>; 4],
    core: Vec<Span>,
    /// Without the ledger line that may run through the middle
    split: Vec<Span>,
    /// The whole hole, which is tiny in a filled head with a gap in its ink
    hole: Vec<Span>,

    /// Beside the head on the left and right, and the four corners. Above and below there can be stems.
    beside: [Vec<Span>; 2],
    corners: [Vec<Span>; 4],
    template: Template,
}

impl Shape {
    fn new((a, b): (f32, f32), hollow: bool, s: f32) -> Self {
        let (rx, ry) = (a * s, b * s);
        let d = move |x: f32, y: f32| (x / rx).hypot(y / ry);
        let reach = (2.0 * rx) as i32 + 2;
        let around = move |x: f32, y: f32| (1.35..1.75).contains(&d(x, y));
        let beside = |side: f32| {
            spans(reach, move |x, y| {
                around(x, y) && x * side > 0.0 && y.abs() < 0.45 * x.abs()
            })
        };
        let corner = |sx: f32, sy: f32| {
            spans(reach, move |x, y| {
                around(x, y) && x * sx > 0.45 * y.abs() && y * sy >= 0.45 * x.abs()
            })
        };
        Self {
            axes: (rx, ry),
            hollow,
            inside: spans(reach, |x, y| d(x, y) <= 0.95),
            ring: spans(reach, |x, y| (0.8..=1.1).contains(&d(x, y))),
            parts: [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)].map(|(u, v): (f32, f32)| {
                let towards = move |x: f32, y: f32| x / rx * u + y / ry * v > 0.75 * d(x, y);
                spans(reach, move |x, y| (0.8..=1.1).contains(&d(x, y)) && towards(x, y))
            }),
            core: spans(reach, |x, y| d(x, y) <= 0.45),
            hole: spans(reach, |x, y| d(x, y) <= 0.6),
            split: spans(reach, |x, y| d(x, y) <= 0.55 && y.abs() >= 0.15 * s),
            beside: [beside(-1.0), beside(1.0)],
            corners: [
                corner(-1.0, -1.0),
                corner(1.0, -1.0),
                corner(-1.0, 1.0),
                corner(1.0, 1.0),
            ],
            template: Template::new((a, b), 1.0, 10.0, s),
        }
    }
}

/// So many neighboring columns are measured together, which takes hardly longer than a single one.
const COLUMNS: usize = 8;

/// The coverage of an area at the columns where it was needed last
#[derive(Clone, Copy)]
struct Area {
    first: i32,
    means: [f32; COLUMNS],
}

impl Default for Area {
    fn default() -> Self {
        Self {
            first: i32::MIN,
            means: [0.0; COLUMNS],
        }
    }
}

impl Area {
    fn means(&mut self, cover: &Cover, (first, y): (i32, i32), spans: &[Span]) -> &[f32; COLUMNS] {
        if self.first != first {
            *self = Self {
                first,
                means: cover.means(first, y, spans),
            };
        }
        &self.means
    }
}

/// The areas of a [`Shape`] at one height
#[derive(Clone, Copy, Default)]
struct Areas {
    core: Area,
    split: Area,
    hole: Area,
    /// The ring of a hollow head or the inside of a filled one
    outline: Area,
}

/// A head that may belong to a note.
struct Blob {
    hit: Hit,
    /// Index of the best shape
    shape: usize,
    hollow: bool,
}

/// Head, direction and free end of a stem.
type Pair = (usize, StemDirection, (f32, f32));

/// A head to which one end of a stroke can belong.
struct Choice {
    head: usize,
    cost: f32,
    direction: StemDirection,
}

impl StaffFinder<'_> {
    /// Sharps and naturals. Their proportions vary, but not how their strokes lie.
    pub(super) fn written_signs(&self) -> Vec<Accidental> {
        let s = self.s;
        let cover = &self.staff.cover;
        // The two strokes of a sharp can merge.
        let strokes = self.strokes_with(0.3, 0.6);
        let usual = self.strokes();
        let mut found = Vec::new();
        let mut add = |kind: AccidentalKind, x: (f32, f32), y: (f32, f32), center: f32| {
            let half_width = (x.1 - x.0) / 2.0 + 0.45 * s;
            let step = ((self.staff.step_y(0) - center) / (0.5 * s)).round() as i32;
            let middle = (x.0 + x.1) / 2.0;
            let page = self.staff.geometry.to_page(middle, center);
            let scale = self.staff.staff.spacing_at(page.0) / s;
            found.push(Accidental {
                staff: self.index,
                step,
                kind,
                x: page.0,
                y: page.1,
                half_width: half_width * scale,
                above: (center - y.0) * scale,
                below: (y.1 - center) * scale,
                view: [middle - half_width, y.0, middle + half_width, y.1],
                score: 0.5,
                manual: false,
            });
        };
        let short = |m: &Stem| m.bottom - m.top < 3.2 * s;
        for (a, b) in strokes.iter().flat_map(|a| strokes.iter().map(move |b| (a, b))) {
            // The left stroke of a natural begins higher, the right one ends lower.
            let lower = (b.top - a.top).min(b.bottom - a.bottom);
            let height = b.bottom - a.top;
            let beside = (0.4 * s..1.05 * s).contains(&(b.x - a.x));
            if !(beside && short(a) && short(b) && lower > 0.4 * s && (2.4 * s..4.4 * s).contains(&height)) {
                continue;
            }
            let center = (a.bottom + b.top) / 2.0;
            let reach = (0.6 * s) as i32;
            let rows = center as i32 - reach..center as i32 + reach;
            let between = cover.total((a.x + 0.2 * s) as i32..(b.x - 0.2 * s) as i32 + 1, rows);
            if between >= 0.1 * s * s || b.x - a.x < 0.7 * s {
                add(AccidentalKind::Natural, (a.x, b.x), (a.top, b.bottom), center);
            }
        }
        // The stems of two voices one above the other
        let on_stem = |x: (f32, f32), y: (f32, f32)| {
            usual.iter().any(|u| {
                let common = u.bottom.min(y.1) - u.top.max(y.0);
                !short(u) && (x.0 - 0.35 * s..x.1 + 0.35 * s).contains(&u.x) && common > s
            })
        };
        // Ledger lines belong to notes.
        let outside = |y: f32| y < self.staff.step_y(5) || y > self.staff.step_y(-5);
        // The two strokes of a sharp, if they do not look like one.
        let twin = |a: &Stem| {
            let same = |b: &&Stem| {
                (0.1 * s..0.7 * s).contains(&(b.x - a.x))
                    && (b.top - a.top).abs() < 0.6 * s
                    && (b.bottom - a.bottom).abs() < 0.6 * s
            };
            strokes.iter().find(same).map_or(a.x, |b| b.x)
        };
        for m in strokes.iter().filter(|m| short(m)) {
            let right_x = twin(m);
            // Then the bars are hardly visible beside it.
            let merged = right_x > m.x
                || !usual
                    .iter()
                    .any(|u| (u.x - m.x).abs() < 0.3 * s && u.top < m.bottom && u.bottom > m.top);
            let (min_dark, min_height, distance) = if merged { (0.15, 0.45, 0.4) } else { (0.25, 0.4, 0.5) };
            let min_end = if merged && right_x == m.x && outside(m.bottom) {
                -0.1
            } else {
                0.1
            };
            // Both bars of a sharp cross its strokes in the middle; a head is at the end of its stem.
            let side = |sign: f32| -> Option<(f32, f32)> {
                let x = if sign < 0.0 { m.x } else { right_x } + sign * distance * s;
                let x = x as i32;
                let rows = m.top as i32 - (0.3 * s) as i32..m.bottom as i32 + (0.3 * s) as i32;
                let dark = |y: &i32| {
                    *y >= 0
                        && (*y as usize) < cover.height()
                        && (cover.known(*y as usize) || outside(*y as f32))
                        && cover.total(x - 1..x + 2, *y..*y + 1) >= 1.5
                };
                let dark: Vec<i32> = rows.filter(dark).collect();
                let (first, last) = (*dark.first()? as f32, *dark.last()? as f32);
                (dark.len() as f32 >= min_dark * s && (merged || last - first >= min_height * s))
                    .then_some((first, last))
            };
            let (Some(left), Some(right)) = (side(-1.0), side(1.0)) else {
                continue;
            };
            let (first, last) = (left.0.min(right.0), left.1.max(right.1));
            let ends = (first - m.top).min(m.bottom - last);
            let center = (first + last) / 2.0;
            let is_sharp = last - first >= min_height * s
                && ends >= min_end * s
                && (center - (m.top + m.bottom) / 2.0).abs() < 0.5 * s
                && !on_stem((m.x, right_x), (m.top, m.bottom))
                && !self.has_ring((m.x + right_x) / 2.0, center);
            if is_sharp {
                add(AccidentalKind::Sharp, (m.x, right_x), (m.top, m.bottom), center);
            }
        }
        for sharp in self.blotted_sharps() {
            let (x, y) = sharp.center();
            add(AccidentalKind::Sharp, (x, x), (sharp.top, sharp.bottom), y);
        }
        found
    }

    /// Sharps below or above the staff whose strokes have run together: upright, wider in the middle than at both ends,
    /// and in front of a ledger line
    fn blotted_sharps(&self) -> Vec<Component> {
        const HEIGHT: Range<f32> = 2.1..3.0;
        const WIDTH: Range<f32> = 0.95..1.5;
        /// Largest width of the ends
        const MAX_END: f32 = 0.7;
        const MIN_BAR: f32 = 0.8;
        let s = self.s;
        let cover = &self.staff.cover;
        let is_sharp = |c: &Component| {
            if !HEIGHT.contains(&(c.height() / s)) || !WIDTH.contains(&(c.width() / s)) {
                return false;
            }
            // Widths of the rows in this part of the height
            let widths = |part: Range<f32>| {
                let rows = c.top as usize..c.bottom as usize;
                let within = rows.filter(move |&y| part.contains(&((y as f32 - c.top) / c.height())));
                let extents = within.filter_map(|y| c.extent(y));
                extents.map(|(from, to)| (to - from) as f32 / s).collect::<Vec<f32>>()
            };
            let narrow = |part| widths(part).iter().filter(|&&w| w > MAX_END).count() <= 1;
            let wide = widths(0.25..0.8).iter().filter(|&&w| w >= MIN_BAR).count() >= 3;
            let line = |y: f32| {
                let from = (c.right + 0.6 * s) as usize;
                let columns = from..from + (0.6 * s) as usize;
                let dark = |x: usize| x < cover.width() && cover.at(x, y as usize) >= 0.4;
                y > 0.0 && (y as usize) < cover.height() && columns.clone().all(dark)
            };
            let reach = (0.6 * s) as i32;
            narrow(0.0..0.15) && narrow(0.87..1.0) && wide && (-reach..=reach).any(|d| line(c.center().1 + d as f32))
        };
        let below = self.staff.step_y(-4)..self.staff.step_y(-11);
        let above = self.staff.step_y(11)..self.staff.step_y(4);
        let mut found = components(self.staff, below);
        found.extend(components(self.staff, above));
        found.retain(is_sharp);
        found
    }

    /// Barline that is too short or too crooked to be found without the one in the other staff.
    pub(super) fn written_barline(&self, x: f32) -> Option<Barline> {
        const MIN_LENGTH: f32 = 2.6;
        let (s, top, bottom) = (self.s, self.staff.step_y(4), self.staff.step_y(-4));
        let within =
            |m: &Stem| m.top > top - 0.6 * s && m.bottom < bottom + 0.6 * s && m.bottom - m.top >= MIN_LENGTH * s;
        let page = |m: &Stem| self.staff.geometry.to_page(m.x, self.staff.step_y(0));
        let distance = |m: &Stem| (page(m).0 - x).abs() / self.staff.staff.spacing_at(x);
        let strokes = self.strokes().into_iter().filter(|m| within(m) && distance(m) < 0.8);
        let m = strokes.min_by(|a, b| distance(a).total_cmp(&distance(b)))?;
        (!self.has_written_head(m.x)).then(|| Barline {
            staff: self.index,
            x: page(&m).0,
            y: page(&m).1,
            kind: BarlineKind::Single,
            u0: m.x - 0.1 * s,
            u1: m.x + 0.1 * s,
        })
    }

    /// Is this place the middle of a hollow head? Its sides look like the strokes of a sharp.
    fn has_ring(&self, x: f32, y: f32) -> bool {
        const SURE: f32 = 0.9;
        let s = self.s;
        let shapes: Vec<Shape> = HOLLOW.iter().map(|&size| Shape::new(size, true, s)).collect();
        let columns = (x - 0.5 * s).max(0.0) as usize..(x + 0.5 * s) as usize;
        let blobs = self.blobs(&shapes, columns, Vec::new());
        blobs
            .iter()
            .any(|b| b.hit.score >= SURE && (b.hit.y - y).abs() < 0.6 * s)
    }

    /// Is there a filled head on this vertical line?
    pub(super) fn has_written_head(&self, x: f32) -> bool {
        const SURE: f32 = 0.8;
        let shapes: Vec<Shape> = FILLED[1..]
            .iter()
            .map(|&size| Shape::new(size, false, self.s))
            .collect();
        let reach = 0.6 * self.s;
        let blobs = self.blobs(&shapes, (x - reach) as usize..(x + reach) as usize, Vec::new());
        blobs.iter().any(|b| b.hit.score >= SURE && b.hit.step.abs() <= 5)
    }

    pub(super) fn written_heads(&self) -> Vec<NoteHead> {
        let s = self.s;
        let filled = FILLED.iter().map(|&size| Shape::new(size, false, s));
        let hollow = HOLLOW.iter().map(|&size| Shape::new(size, true, s));
        let shapes: Vec<Shape> = filled.chain(hollow).collect();
        let first_x = (DewarpOptions::default().margin_x + SIGNATURE) * s;
        let last_x = self.staff.cover.width().saturating_sub(s as usize);
        let columns = first_x as usize..last_x;
        let blobs = self.blobs(&shapes, columns.clone(), self.pierced(&shapes, &columns));
        let strokes = self.strokes();
        let mut stems = strokes.clone();
        stems.retain(|m| !self.on_barline(m.x) && !self.in_sign(m, self.known));
        // The sides of upright rings
        let in_ring = |m: &Stem| {
            let ring = |b: &Blob| {
                let (up, down) = (b.hit.y - m.top, m.bottom - b.hit.y);
                b.hollow && b.hit.step.abs() > 5 && (b.hit.x - m.x).abs() < 0.6 * s && up < s && down < 1.3 * s
            };
            blobs.iter().any(ring)
        };
        stems.retain(|m| !in_ring(m));
        let mut pairs = self.stems_of(&blobs, &stems);
        // The ledger lines of a whole note with what connects them
        let all = pairs.clone();
        let in_whole = |p: &Pair| {
            let head = &blobs[p.0];
            let whole = |(i, b): (usize, &Blob)| {
                let near = (b.hit.x - head.hit.x).abs() < 0.8 * s && (b.hit.y - head.hit.y).abs() < 1.5 * s;
                let ring = b.hollow && b.hit.score >= CLEAR_OUTER_RING;
                near && ring && (b.hit.y - p.2.1).abs() < s && !all.iter().any(|q| q.0 == i)
            };
            !head.hollow && head.hit.step.abs() > 5 && blobs.iter().enumerate().any(whole)
        };
        pairs.retain(|p| !in_whole(p));
        let head = |b: &Blob, direction: Option<StemDirection>, tip: Option<(f32, f32)>| {
            let mut note = self.note(&b.hit, &shapes[b.shape].template, direction);
            // They are not cue notes.
            note.size = 1.0;
            if direction.is_some() && (note.kind[0].value == HeadKind::Hollow) != shapes[b.shape].hollow {
                note.kind.swap(0, 1);
            }
            NoteHead { tip, ..note }
        };
        let mut out: Vec<NoteHead> = Vec::new();
        for (i, b) in blobs.iter().enumerate() {
            for direction in [StemDirection::Up, StemDirection::Down] {
                // Of several strokes, the longest is the stem.
                let length = |p: &&Pair| (p.2.1 - b.hit.y).abs();
                let own = pairs.iter().filter(|p| p.0 == i && p.1 == direction);
                if let Some(p) = own.max_by(|p, q| length(p).total_cmp(&length(q))) {
                    out.push(head(b, Some(direction), Some(p.2)));
                }
            }
            let min_whole = if b.hit.step.abs() > 5 {
                MIN_OUTER_WHOLE
            } else {
                MIN_WHOLE
            };
            // Not a second time next to the head of a half note
            let beside = |p: &Pair| {
                let o = &blobs[p.0].hit;
                (o.x - b.hit.x).hypot(o.y - b.hit.y) < 0.9 * s
            };
            if shapes[b.shape].hollow && b.hit.score >= min_whole && !pairs.iter().any(beside) {
                // The stem often ends far above the head. Whole notes have nothing there.
                let above = |m: &&Stem| {
                    let gap = b.hit.y - m.bottom;
                    let used = pairs.iter().any(|p| p.2 == (m.x, m.top) || p.2 == (m.x, m.bottom));
                    !used
                        && !in_ring(m)
                        && !self.on_barline(m.x)
                        && (-0.2 * s..0.8 * s).contains(&(m.x - b.hit.x))
                        && (s..3.4 * s).contains(&gap)
                };
                let stem = strokes
                    .iter()
                    .filter(above)
                    .max_by(|a, b| a.bottom.total_cmp(&b.bottom));
                let tip = stem.map(|m| (m.x, m.top));
                out.push(head(b, tip.map(|_| StemDirection::Up), tip));
            }
        }
        for h in &mut out {
            (h.x, h.y) = self.staff.geometry.to_page(h.x, h.y);
            h.stem_end = h.tip.map(|(x, y)| self.staff.geometry.to_page(x, y));
        }
        out
    }

    fn stems_of(&self, blobs: &[Blob], stems: &[Stem]) -> Vec<Pair> {
        let s = self.s;
        let y = |i: usize| blobs[i].hit.y;
        // The free ends of a stroke, one or both of them, each with the heads it can belong to, the best one first
        let mut ends: Vec<((f32, f32), Vec<Choice>)> = Vec::new();
        for m in stems {
            let near = |i: &usize| (blobs[*i].hit.x - m.x).abs() <= MAX_ASIDE * s;
            let own: Vec<usize> = (0..blobs.len()).filter(near).collect();
            let choices = |direction: StemDirection, gap: f32| {
                let up = direction == StemDirection::Up;
                let (end, free) = if up { (m.bottom, m.top) } else { (m.top, m.bottom) };
                let choice = |&head: &usize| {
                    let aside = (blobs[head].hit.x - m.x) * if up { 1.0 } else { -1.0 };
                    let distance = (y(head) - end).abs();
                    // The stem can reach down to the ledger line that the head lies on.
                    let along = blobs[head].hit.step.abs() > 6 && (y(head) - end) * (free - end) > 0.0;
                    let distance = if along && distance <= 1.1 * s {
                        0.3 * distance
                    } else {
                        distance
                    };
                    // The corner of a beam looks like a head as well.
                    let far = if blobs[head].hit.step.abs() > 5 && !blobs[head].hollow {
                        0.5 * s
                    } else {
                        0.0
                    };
                    // A ledger line below a half note can look like a filled head.
                    let blob = &blobs[head];
                    let ring = blob.hollow && blob.hit.step.abs() > 5 && blob.hit.score >= CLEAR_OUTER_RING;
                    let bonus = if ring && distance <= 0.8 * s { 0.8 * s } else { 0.0 };
                    // The corner of a beam or the end of a slur
                    let corner = if self.has_arm(blob) { 0.6 * s } else { 0.0 };
                    let cost = distance + aside.max(0.0) + far + corner + 2.0 * (1.0 - blob.hit.score) * s - bonus;
                    // Only another head can hide the end of the stem of a clear half note.
                    let hidden = own.iter().any(|&o| {
                        let beyond = (y(o) - end) * (free - end).signum();
                        let between = (y(o) - end) * (y(o) - y(head)) < 0.0;
                        // Farther away, it can be a letter below the staff.
                        let sure = between || beyond < s || blobs[o].hit.step.abs() <= 5;
                        o != head && beyond.abs() < distance && sure
                    });
                    let clear = blob.hollow && blob.hit.step.abs() <= 5 && !hidden;
                    let gap = if clear { gap.min(MAX_CLEAR_GAP) } else { gap };
                    let fits = distance <= gap * s && (y(head) - free).abs() >= MIN_FREE * s;
                    fits.then_some(Choice { head, cost, direction })
                };
                let mut all: Vec<Choice> = own.iter().filter_map(choice).collect();
                all.sort_by(|a, b| a.cost.total_cmp(&b.cost));
                all
            };
            // Two voices on one stroke: their heads are in the middle.
            let inner =
                |i: usize| (y(i) - m.top).min(m.bottom - y(i)) >= MIN_FREE * s && blobs[i].hit.score >= MIN_INNER;
            let quality = |all: &mut dyn Iterator<Item = &usize>| all.map(|&i| blobs[i].hit.score).fold(0.0, f32::max);
            let at_end = |i: usize| (y(i) - m.top).abs().min((m.bottom - y(i)).abs()) < 0.9 * s;
            let best_inner = quality(&mut own.iter().filter(|&&i| inner(i)));
            if best_inner > 0.0 && best_inner >= quality(&mut own.iter().filter(|&&i| at_end(i))) - 0.1 {
                for (direction, tip) in [(StemDirection::Up, m.top), (StemDirection::Down, m.bottom)] {
                    let mut all = choices(direction, f32::MAX);
                    all.retain(|c| inner(c.head));
                    let best = all.iter().map(|c| blobs[c.head].hit.score).fold(0.0, f32::max);
                    all.retain(|c| blobs[c.head].hit.score >= best - 0.2);
                    // A dot is on the wrong side.
                    let side = if direction == StemDirection::Up { 1.0 } else { -1.0 };
                    let aside = |c: &Choice| ((blobs[c.head].hit.x - m.x) * side - 0.2 * s).max(0.0);
                    let distance = |c: &Choice| (y(c.head) - tip).abs() + 2.0 * aside(c);
                    all.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
                    if !all.is_empty() {
                        ends.push(((m.x, tip), all));
                    }
                }
                continue;
            }
            let up = choices(StemDirection::Up, MAX_SHARED_GAP);
            let down = choices(StemDirection::Down, MAX_SHARED_GAP);
            let best = |c: &[Choice]| c.first().map_or(f32::MAX, |c| c.cost);
            let outer = up.first().is_some_and(|c| blobs[c.head].hit.step.abs() > 5);
            let limit = if outer { MAX_GAP + 1.1 } else { MAX_GAP + 1.0 };
            if best(&up).min(best(&down)) <= limit * s {
                let upwards = best(&up) <= best(&down);
                let tip = if upwards { m.top } else { m.bottom };
                ends.push(((m.x, tip), if upwards { up } else { down }));
            }
        }
        // Two stems at the same head: one of them belongs to a free head next to it.
        let mut chosen = vec![0; ends.len()];
        for _ in 0..ends.len() {
            let head = |e: usize| ends[e].1[chosen[e]].head;
            let used = |i: usize| (0..ends.len()).filter(|&e| head(e) == i).count();
            let change = (0..ends.len()).filter(|&e| used(head(e)) > 1).find_map(|e| {
                let free = |c: &Choice| used(c.head) == 0 && blobs[c.head].hit.score >= 0.75;
                ends[e].1.iter().position(free).map(|k| (e, k))
            });
            let Some((e, k)) = change else { break };
            chosen[e] = k;
        }
        // The upper head has the stem that goes up.
        for a in 0..ends.len() {
            for b in 0..ends.len() {
                let (up, down) = (&ends[a].1[chosen[a]], &ends[b].1[chosen[b]]);
                let crossed = up.direction == StemDirection::Up
                    && down.direction == StemDirection::Down
                    && y(up.head) > y(down.head)
                    && (ends[a].0.0 - ends[b].0.0).abs() < MAX_ASIDE * s;
                let other = |e: usize, head: usize| ends[e].1.iter().position(|c| c.head == head);
                if let (true, Some(i), Some(j)) = (crossed, other(a, down.head), other(b, up.head)) {
                    (chosen[a], chosen[b]) = (i, j);
                }
            }
        }
        let choice =
            |(tip, choices): &((f32, f32), Vec<Choice>), k: usize| (choices[k].head, choices[k].direction, *tip);
        let mut pairs: Vec<Pair> = ends.iter().zip(chosen).map(|(end, k)| choice(end, k)).collect();
        // The stem of the other voice can prolong a stroke beyond its head.
        let all = pairs.clone();
        pairs.retain(|p| {
            let sign = if p.1 == StemDirection::Down { 1.0 } else { -1.0 };
            let both = all.iter().any(|q| q.0 == p.0 && q.1 != p.1);
            let next = |q: &Pair| {
                let (dx, dy) = (blobs[q.0].hit.x - blobs[p.0].hit.x, y(q.0) - y(p.0));
                q.1 == p.1 && dx.abs() <= MAX_ASIDE * s && (0.3 * s..3.0 * s).contains(&(dy * sign))
            };
            !(both && all.iter().any(next))
        });
        pairs
    }

    /// Does a stroke lead away from the side of this filled head?
    fn has_arm(&self, blob: &Blob) -> bool {
        let s = self.s;
        let cover = &self.staff.cover;
        if blob.hollow || blob.hit.step.abs() > 4 {
            return false;
        }
        let dark = |side: f32, slope: f32| {
            let points = (0..=8).map(|k| (0.6 + 0.09 * k as f32) * s);
            let points = points.map(|d| (blob.hit.x + side * d, blob.hit.y + slope * d));
            let seen: Vec<f32> = points
                .map(|(x, y)| (x as usize, y as usize))
                .filter(|&(x, y)| x < cover.width() && y < cover.height() && cover.known(y))
                .map(|(x, y)| cover.at(x, y))
                .collect();
            seen.len() >= 4 && seen.iter().all(|&c| c >= 0.5)
        };
        (-6..=6).any(|k| dark(-1.0, 0.15 * k as f32) || dark(1.0, 0.15 * k as f32))
    }

    /// Hollow heads on ledger lines, which cut the hole: found by the white areas that are enclosed by ink.
    fn pierced(&self, shapes: &[Shape], columns: &Range<usize>) -> Vec<Blob> {
        const HOLE: Range<f32> = 0.06..0.7;
        const SIZE: Range<f32> = 0.55..1.35;
        const EDGE: f32 = 0.17;
        let s = self.s;
        let cover = &self.staff.cover;
        let (w, h) = (cover.width(), cover.height());
        let white = |x: usize, y: usize| cover.at(x, y) < 0.5;
        let mut seen = vec![false; w * h];
        // Box and area of each hole
        let mut holes: Vec<([f32; 4], f32)> = Vec::new();
        for y in 1..h - 1 {
            if (self.staff.step_y(5)..self.staff.step_y(-5)).contains(&(y as f32)) {
                continue;
            }
            for x in columns.start.max(1)..columns.end.min(w - 1) {
                if seen[y * w + x] || !white(x, y) {
                    continue;
                }
                let mut open = vec![(x, y)];
                seen[y * w + x] = true;
                let mut area = 0;
                let mut b = [x, y, x, y];
                while let Some((x, y)) = open.pop() {
                    area += 1;
                    b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
                    if x == 0 || y == 0 || x + 1 == w || y + 1 == h {
                        area = w * h;
                        continue;
                    }
                    for (x, y) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
                        if white(x, y) && !seen[y * w + x] {
                            seen[y * w + x] = true;
                            open.push((x, y));
                        }
                    }
                }
                let area = area as f32 / (s * s);
                if (0.01..HOLE.end).contains(&area) {
                    holes.push(([b[0] as f32, b[1] as f32, b[2] as f32 + 1.0, b[3] as f32 + 1.0], area));
                }
            }
        }
        // The parts of a hole above and below the line
        let mut merged: Vec<([f32; 4], f32)> = Vec::new();
        for (b, area) in holes {
            let near = |o: &&mut ([f32; 4], f32)| {
                let beside = (o.0[0] + o.0[2] - b[0] - b[2]).abs() / 2.0 < 0.45 * s;
                beside && (b[1] - o.0[3]).max(o.0[1] - b[3]) < 0.45 * s
            };
            match merged.iter_mut().find(near) {
                Some(o) => {
                    let a = o.0;
                    o.0 = [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])];
                    o.1 += area;
                }
                None => merged.push((b, area)),
            }
        }
        let blob = |(b, area): ([f32; 4], f32)| {
            let axes = ((b[2] - b[0]) / 2.0 + EDGE * s, (b[3] - b[1]) / 2.0 + EDGE * s);
            let size = [axes.0, axes.1].map(|a| 2.0 * a / s);
            let off = |k: &usize| (shapes[*k].axes.0 - axes.0).abs() + (shapes[*k].axes.1 - axes.1).abs();
            let hollow = (0..shapes.len()).filter(|&k| shapes[k].hollow);
            let shape = hollow.min_by(|a, b| off(a).total_cmp(&off(b)))?;
            let hit = Hit {
                step: 0,
                x: (b[0] + b[2]) / 2.0,
                y: (b[1] + b[3]) / 2.0,
                // Less than for the lowest notes: letters have holes as well.
                score: 0.9,
            };
            // Gaps in the ink of a black head are scattered. Only a line through the hole leaves two parts far apart.
            let filled = area * s * s / ((b[2] - b[0]) * (b[3] - b[1]));
            let scattered = size[1] < 0.9 && filled < 0.45;
            let fits = HOLE.contains(&area) && size.iter().all(|s| SIZE.contains(s)) && !scattered;
            fits.then_some(Blob {
                hit,
                shape,
                hollow: true,
            })
        };
        // The squares between the bars of a sharp
        let in_sign = |b: &Blob| self.known.on_sign(self.staff.geometry.to_page(b.hit.x, b.hit.y));
        merged.into_iter().filter_map(blob).filter(|b| !in_sign(b)).collect()
    }

    /// Round heads, wherever they are, together with those already `found`.
    fn blobs(&self, shapes: &[Shape], columns: Range<usize>, mut found: Vec<Blob>) -> Vec<Blob> {
        let s = self.s;
        let cover = &self.staff.cover;
        let h = cover.height();
        let near_bar = |x: f32| self.bars.iter().any(|b| (b.u0 - 0.5 * s..b.u1 + 0.5 * s).contains(&x));

        // The areas of all shapes at each height
        let mut all = vec![Areas::default(); h * shapes.len()];
        for (i, x) in columns.enumerate() {
            let column = i % COLUMNS;
            let first = (x - column) as i32;
            let x = x as f32;
            if near_bar(x) {
                continue;
            }
            for y in s as usize..h.saturating_sub(s as usize) {
                let y = y as f32;
                // Most of the page is empty.
                let around = |c: f32| (c - 0.7 * s).max(0.0) as i32..(c + 0.7 * s) as i32 + 1;
                if cover.total(around(x), around(y)) < MIN_INK * s * s {
                    continue;
                }
                // Beyond the staff, a ledger line runs through the head or beside it.
                let outside = y < self.staff.step_y(5) || y > self.staff.step_y(-5);
                for (k, shape) in shapes.iter().enumerate() {
                    if shape.axes.1 > shape.axes.0 && !outside {
                        continue;
                    }
                    let areas = &mut all[y as usize * shapes.len() + k];
                    let mean = |area: &mut Area, spans: &[Span]| area.means(cover, (first, y as i32), spans)[column];
                    let mut core = mean(&mut areas.core, &shape.core);
                    if outside && shape.hollow {
                        core = core.min(mean(&mut areas.split, &shape.split));
                    }
                    let body = if shape.hollow {
                        if core > MAX_CORE || !outside && mean(&mut areas.hole, &shape.hole) > MAX_HOLE {
                            continue;
                        }
                        // As good as a filled head if the ring is closed except for a small gap
                        let ring = mean(&mut areas.outline, &shape.ring);
                        let closed = || shape.parts.iter().all(|p| cover.mean(x, y, p) >= MIN_PART);
                        if ring >= MIN_RING && closed() { ring + 0.1 } else { 0.0 }
                    } else {
                        if core < MIN_CORE {
                            continue;
                        }
                        mean(&mut areas.outline, &shape.inside)
                    };
                    if body < MIN_INSIDE {
                        continue;
                    }
                    let mean = |areas: &[Vec<Span>]| {
                        areas.iter().map(|a| cover.mean(x, y, a)).sum::<f32>() / areas.len() as f32
                    };
                    let corners = mean(&shape.corners);
                    let beside = if outside { corners } else { mean(&shape.beside) };
                    // Of several sizes that fit, the largest one is right.
                    let score = body - 0.3 * beside - 0.4 * corners + 0.05 * shape.axes.0 / s;
                    if score >= MIN_SCORE {
                        let hit = Hit { step: 0, x, y, score };
                        found.push(Blob {
                            hit,
                            shape: k,
                            hollow: shape.hollow,
                        });
                    }
                }
            }
        }
        // The dots of a repeat sign
        let dots = |b: &Blob| {
            let near = |x: f32| self.bars.iter().any(|m| (m.u0 - 2.0 * s..m.u1 + 2.0 * s).contains(&x));
            let other = |o: &Blob| {
                let apart = b.hit.y.max(o.hit.y) - b.hit.y.min(o.hit.y);
                (o.hit.x - b.hit.x).abs() < 0.25 * s && (0.8 * s..1.25 * s).contains(&apart)
            };
            let middle = (b.hit.y - self.staff.step_y(0)).abs() < 0.8 * s;
            !b.hollow && middle && near(b.hit.x) && found.iter().any(|o| !o.hollow && other(o))
        };
        let dots: Vec<bool> = found.iter().map(dots).collect();
        let mut dots = dots.into_iter();
        found.retain(|_| dots.next() != Some(true));
        // Where the stem meets the ring, there is often a small black spot.
        let clear = |b: &Blob| {
            let outside = b.hit.y < self.staff.step_y(5) || b.hit.y > self.staff.step_y(-5);
            let least = if outside { CLEAR_OUTER_RING } else { CLEAR_RING };
            shapes[b.shape].hollow && b.hit.score >= least
        };
        let quality = |b: &Blob| b.hit.score + clear(b) as u8 as f32;
        found.sort_by(|a, b| quality(b).total_cmp(&quality(a)));
        let mut kept: Vec<Blob> = Vec::new();
        for mut b in found {
            let (rx, ry) = shapes[b.shape].axes;
            let apart = |k: &Blob, b: &Blob| {
                let (kx, ky) = shapes[k.shape].axes;
                let (dx, dy) = ((k.hit.x - b.hit.x) / (rx + kx), (k.hit.y - b.hit.y) / (ry + ky));
                let (across, along) = ((k.hit.x - b.hit.x).abs() / s, (k.hit.y - b.hit.y).abs() / s);
                // The end of a ledger line next to the ring
                let dash = k.hit.step.abs() > 5 && along < 0.4 && across < 1.1;
                let reach = if k.hit.step.abs() > 5 { 1.0 } else { 0.85 };
                let spot = k.hollow && !b.hollow && (across < 0.6 && along < reach || dash);
                dx.hypot(dy) >= MIN_APART && !spot
            };
            if !kept.iter().all(|k| apart(k, &b)) {
                continue;
            }
            if let Some((step, y)) = self
                .written_step(b.hit.x, b.hit.y, !b.hollow)
                .filter(|(k, _)| STEPS.contains(k) && (*k > *STEPS.start() || b.hit.score >= MIN_LOWEST))
            {
                (b.hit.step, b.hit.y) = (step, y);
                if kept.iter().all(|k| apart(k, &b)) {
                    kept.push(b);
                }
            }
        }
        // Where the stem meets a ledger line, there seems to be a second head above the one on the line.
        let on_line: Vec<Hit> = kept
            .iter()
            .filter(|b| !b.hollow && b.hit.step.abs() == 6)
            .map(|b| b.hit)
            .collect();
        kept.retain(|b| {
            let below = |o: &Hit| {
                let near = (o.x - b.hit.x).abs() < 0.7 * s && (o.y - b.hit.y).abs() < 1.1 * s;
                near && b.hit.step == o.step + o.step.signum()
            };
            b.hollow || self.width_at(b.hit.x, b.hit.y) >= 0.75 * s || !on_line.iter().any(below)
        });
        kept
    }

    /// Width of what is black at this height
    fn width_at(&self, x: f32, y: f32) -> f32 {
        let dark = |x: f32| self.is_dark(x, y);
        let reach = |side: f32| {
            (0..2 * self.s as i32)
                .take_while(|&d| dark(x + side * d as f32))
                .count() as f32
        };
        reach(-1.0) + reach(1.0) - 1.0
    }

    fn is_dark(&self, x: f32, y: f32) -> bool {
        let cover = &self.staff.cover;
        let within = x >= 0.0 && (x as usize) < cover.width() && y >= 0.0 && (y as usize) < cover.height();
        within && cover.at(x as usize, y as usize) >= 0.4
    }

    /// Height of the middle of a filled head, from the columns that are as high as a head. A stem is higher.
    fn ink_center(&self, x: f32, y: f32) -> Option<f32> {
        let s = self.s;
        let end = |x: f32, side: f32| {
            let rows = (0..(1.2 * s) as i32).map(|d| y + side * d as f32);
            // Paper shines through some heads.
            let ink = |y: &f32| (0..3).any(|d| self.is_dark(x, y + side * d as f32));
            rows.take_while(ink).last()
        };
        let mut centers: Vec<f32> = (-5..=5)
            .map(|k| x + 0.1 * s * k as f32)
            .filter_map(|x| end(x, -1.0).zip(end(x, 1.0)))
            .filter(|(top, bottom)| (0.45 * s..=1.2 * s).contains(&(bottom - top)))
            .map(|(top, bottom)| (top + bottom) / 2.0)
            .collect();
        centers.sort_by(f32::total_cmp);
        (centers.len() >= 4).then(|| centers[centers.len() / 2])
    }

    /// Step of a head. Ledger lines are drawn freely as well, so what counts is where they cross the head.
    /// Its height is corrected if it is beside such a line.
    fn written_step(&self, x: f32, y: f32, filled: bool) -> Option<(i32, f32)> {
        let s = self.s;
        let exact = (self.staff.step_y(0) - y) / (0.5 * s);
        if exact.abs() < 4.8 {
            // Beside a stem or a flag, the shape matches a bit off the head. The ink shows where it really is.
            let ink = self.ink_center(x, y).map(|y| (self.staff.step_y(0) - y) / (0.5 * s));
            let step = ink.filter(|k| filled && (k - k.round()).abs() < CLEAR_STEP);
            return Some((step.unwrap_or(exact).round() as i32, y));
        }
        let dark = |x: f32, y: f32| self.is_dark(x, y);
        // Towards the staff
        let inwards = exact.signum();
        let at = |a: f32| (a * s) as i32;
        let share = |dy: f32, columns: Range<i32>| {
            let n = columns.len() as f32;
            let black = |d: &i32| (-1..=1).any(|k| dark(x + *d as f32, y + dy + k as f32));
            columns.filter(black).count() as f32 / n
        };
        let both = |dy: f32, a: f32, b: f32| share(dy, at(-b)..at(-a)) >= 0.6 && share(dy, at(a)..at(b)) >= 0.6;
        // Through the head, it may reach much farther on one side.
        let sides = |dy: f32| {
            let through = filled && dy.abs() <= 0.3 * s && both(dy, 0.45, 0.65);
            both(dy, 0.55, 0.85) || through && (1.6 * s..2.6 * s).contains(&self.width_at(x, y + dy))
        };
        let dash = |dy: f32| {
            // Below the head, the whole line can be seen, even if it is short.
            dy.abs() > 0.5 * s && share(dy, at(-0.5)..at(0.5)) >= 0.85 || sides(dy)
        };
        let margin = (0.3 * s) as i32;
        let rows = (-margin..=(1.15 * s) as i32).map(|d| d as f32);
        // The outer line of the staff is none.
        let ledger_line = |d: &f32| exact.abs() - 2.0 * d / s >= 5.0 && dash(d * inwards);
        let distance = rows.filter(ledger_line).min_by(|a, b| a.abs().total_cmp(&b.abs()));
        let Some(distance) = distance else {
            return (exact.abs() < 5.5).then_some((exact.round().clamp(-5.0, 5.0) as i32, y));
        };
        // The further ones as well, except for the last one, which is often left out
        let count = ((exact.abs() - 4.0) / 2.0).round() as i32;
        let further = |n: i32| (-margin..=margin).any(|d| dash((distance + n as f32 * s + d as f32) * inwards));
        if !(1..count - 1).all(further) {
            return None;
        }
        // Through the head: a line, below it: a space
        let ledger = y + distance * inwards;
        // Black rows of a column at the height of the line
        let run = |x: f32| {
            let start = (-2..=2).map(|k| ledger + k as f32).find(|&y| dark(x, y))?;
            let end = |side: f32| {
                let next = (1..=s as i32).map(|d| start + side * d as f32);
                next.take_while(|&y| dark(x, y)).last().unwrap_or(start)
            };
            Some((end(-1.0), end(1.0)))
        };
        // Where it is thinnest, there is no head. That shows how much of the head is above and below it.
        let columns = (0.5 * s) as i32..(1.5 * s) as i32;
        let dash = columns
            .flat_map(|d| [-d, d])
            .filter_map(|d| run(x + d as f32))
            .min_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)));
        // A stem is thinner than a head.
        let mut runs: Vec<(f32, f32)> = (-2..=2).filter_map(|k| run(x + k as f32 * 0.12 * s)).collect();
        let mut middle = |end: fn(&(f32, f32)) -> f32| {
            runs.sort_by(|a, b| end(a).total_cmp(&end(b)));
            runs.get(runs.len() / 2).map(end)
        };
        let head = middle(|r| r.0).zip(middle(|r| r.1));
        let (above, below) = match (dash, head) {
            (Some(dash), Some(head)) => {
                let (above, below) = (dash.0 - head.0, head.1 - dash.1);
                let part = |a: f32, b: f32| a >= 0.17 * s && 3.0 * a >= b;
                (part(above, below), part(below, above))
            }
            _ => (true, true),
        };
        let (out, inside) = if inwards > 0.0 { (above, below) } else { (below, above) };
        if filled && distance <= 0.3 * s && !out && !inside {
            return None;
        }
        let beyond = filled && distance <= 0.3 * s && out && !inside;
        let line = distance <= 0.3 * s && !beyond;
        let y = if beyond { ledger - 0.5 * s * inwards } else { y };
        let exact = (self.staff.step_y(0) - y) / (0.5 * s);
        // Wider than a head that lies there
        let ledger_step = |d: f32| exact.abs() - 2.0 * d / s;
        let second = (-margin..=margin)
            .map(|d| distance + s + d as f32)
            .filter(|&d| ledger_step(d) >= 5.0)
            .map(|d| d * inwards);
        let ends = [at(-1.0)..at(-0.75), at(0.75)..at(1.0)];
        let second = second
            .into_iter()
            .any(|dy| ends.iter().all(|e| share(dy, e.clone()) >= 0.6));
        let low = exact.floor() as i32;
        let off = |k: &i32| (*k as f32 - exact).abs();
        (low - 1..=low + 2)
            .filter(|k| (k % 2 == 0) == line && k.abs() >= 6)
            .min_by(|a, b| off(a).total_cmp(&off(b)))
            // Without a second line, a crooked one is the first.
            .map(|k| {
                let first = ledger_step(distance) < 7.35 && !second;
                if line && k.abs() == 8 && (exact.abs() < 7.2 || exact.abs() < 7.35 && !second)
                    || !line && k.abs() == 9 && first
                {
                    k - 2 * k.signum()
                } else {
                    k
                }
            })
            .map(|k| (k, y))
    }
}

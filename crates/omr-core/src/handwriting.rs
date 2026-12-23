//! Notes written by hand. Their heads are small and round, are not exactly on their step, and the stem starts anywhere
//! near them. So the heads are searched first, wherever they are, and then each stem takes the head at its end.

use super::{HeadKind, Hit, NoteHead, StaffFinder, Stem, StemDirection, Template};
use crate::accidentals::{Accidental, AccidentalKind};
use crate::barlines::{Barline, BarlineKind};
use crate::dewarp::DewarpOptions;
use crate::symbols::{Span, spans};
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
        let blobs = self.blobs(&shapes, columns);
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
        let blobs = self.blobs(&shapes, (x - reach) as usize..(x + reach) as usize);
        blobs.iter().any(|b| b.hit.score >= SURE && b.hit.step.abs() <= 5)
    }

    pub(super) fn written_heads(&self) -> Vec<NoteHead> {
        let s = self.s;
        let filled = FILLED.iter().map(|&size| Shape::new(size, false, s));
        let hollow = HOLLOW.iter().map(|&size| Shape::new(size, true, s));
        let shapes: Vec<Shape> = filled.chain(hollow).collect();
        let first_x = (DewarpOptions::default().margin_x + SIGNATURE) * s;
        let last_x = self.staff.cover.width().saturating_sub(s as usize);
        let blobs = self.blobs(&shapes, first_x as usize..last_x);
        let strokes = self.strokes();
        let mut stems = strokes.clone();
        stems.retain(|m| !self.on_barline(m.x) && !self.in_sign(m, self.known));
        let mut pairs = self.stems_of(&blobs, &stems);
        // The ledger lines of a whole note with what connects them
        let all = pairs.clone();
        let in_whole = |p: &Pair| {
            let head = &blobs[p.0];
            let whole = |(i, b): (usize, &Blob)| {
                let near = (b.hit.x - head.hit.x).abs() < 0.5 * s && (b.hit.y - head.hit.y).abs() < 1.5 * s;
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
                    // The corner of a beam looks like a head as well.
                    let far = if blobs[head].hit.step.abs() > 5 && !blobs[head].hollow {
                        0.5 * s
                    } else {
                        0.0
                    };
                    // A ledger line below a half note can look like a filled head.
                    let blob = &blobs[head];
                    let ring = blob.hollow && blob.hit.step.abs() > 5 && blob.hit.score >= CLEAR_OUTER_RING;
                    let bonus = if ring { 0.8 * s } else { 0.0 };
                    let cost = distance + aside.max(0.0) + far + 2.0 * (1.0 - blob.hit.score) * s - bonus;
                    // Only another head can hide the end of the stem of a clear half note.
                    let hidden = own.iter().any(|&o| o != head && (y(o) - end).abs() < distance);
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
            if best(&up).min(best(&down)) <= (MAX_GAP + 1.0) * s {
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

    /// Round heads, wherever they are.
    fn blobs(&self, shapes: &[Shape], columns: Range<usize>) -> Vec<Blob> {
        let s = self.s;
        let cover = &self.staff.cover;
        let h = cover.height();
        let near_bar = |x: f32| self.bars.iter().any(|b| (b.u0 - 0.5 * s..b.u1 + 0.5 * s).contains(&x));

        let mut found: Vec<Blob> = Vec::new();
        for x in columns {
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
                    let mut core = cover.mean(x, y, &shape.core);
                    if outside && shape.hollow {
                        core = core.min(cover.mean(x, y, &shape.split));
                    }
                    let body = if shape.hollow {
                        if core > MAX_CORE || !outside && cover.mean(x, y, &shape.hole) > MAX_HOLE {
                            continue;
                        }
                        // As good as a filled head if the ring is closed except for a small gap
                        let ring = cover.mean(x, y, &shape.ring);
                        let closed = || shape.parts.iter().all(|p| cover.mean(x, y, p) >= MIN_PART);
                        if ring >= MIN_RING && closed() { ring + 0.1 } else { 0.0 }
                    } else {
                        if core < MIN_CORE {
                            continue;
                        }
                        cover.mean(x, y, &shape.inside)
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
            let apart = |k: &Blob| {
                let (kx, ky) = shapes[k.shape].axes;
                let (dx, dy) = ((k.hit.x - b.hit.x) / (rx + kx), (k.hit.y - b.hit.y) / (ry + ky));
                let spot = shapes[k.shape].hollow
                    && !shapes[b.shape].hollow
                    && (k.hit.x - b.hit.x).abs() < 0.6 * s
                    && (k.hit.y - b.hit.y).abs() < 0.85 * s;
                dx.hypot(dy) >= MIN_APART && !spot
            };
            if !kept.iter().all(apart) {
                continue;
            }
            if let Some(step) = self
                .written_step(b.hit.x, b.hit.y)
                .filter(|k| STEPS.contains(k) && (*k > *STEPS.start() || b.hit.score >= MIN_LOWEST))
            {
                b.hit.step = step;
                kept.push(b);
            }
        }
        kept
    }

    /// Step of a head. Ledger lines are drawn freely as well, so what counts is where they cross the head.
    fn written_step(&self, x: f32, y: f32) -> Option<i32> {
        let s = self.s;
        let exact = (self.staff.step_y(0) - y) / (0.5 * s);
        if exact.abs() < 5.5 {
            return Some(exact.round() as i32);
        }
        let cover = &self.staff.cover;
        let dark = |x: f32, y: f32| {
            let within = x >= 0.0 && (x as usize) < cover.width() && y >= 0.0 && (y as usize) < cover.height();
            within && cover.at(x as usize, y as usize) >= 0.4
        };
        // Towards the staff
        let inwards = exact.signum();
        let dash = |dy: f32| {
            let share = |side: f32| {
                let columns = (0.55 * s) as i32..(0.85 * s) as i32;
                let n = columns.len() as f32;
                let black = |d: &i32| (-1..=1).any(|k| dark(x + side * *d as f32, y + dy + k as f32));
                columns.filter(black).count() as f32 / n
            };
            share(-1.0) >= 0.6 && share(1.0) >= 0.6
        };
        let margin = (0.3 * s) as i32;
        let rows = (-margin..=(1.15 * s) as i32).map(|d| d as f32);
        let distance = rows
            .filter(|&d| dash(d * inwards))
            .min_by(|a, b| a.abs().total_cmp(&b.abs()))?;
        // The further ones as well, except for the last one, which is often left out
        let count = ((exact.abs() - 4.0) / 2.0).round() as i32;
        let further = |n: i32| (-margin..=margin).any(|d| dash((distance + n as f32 * s + d as f32) * inwards));
        if !(1..count - 1).all(further) {
            return None;
        }
        // Through the head: a line, below it: a space
        let line = distance <= 0.3 * s;
        let low = exact.floor() as i32;
        let off = |k: &i32| (*k as f32 - exact).abs();
        (low - 1..=low + 2)
            .filter(|k| (k % 2 == 0) == line && k.abs() >= 6)
            .min_by(|a, b| off(a).total_cmp(&off(b)))
    }
}

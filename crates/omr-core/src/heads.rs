//! Noteheads and their step in the staff.
//!
//! Heads with a stem are searched starting from the stem. It fixes the x position and the side (stem up:
//! head on the left, stem down: head on the right), and the staff lines fix the possible heights. What is left
//! is to check for each step whether a head fits there. Whole notes have no stem and are searched separately.

use crate::barlines::{Barline, measure_index};
use crate::dewarp::DewarpOptions;
use crate::symbols::{CleanStaff, Span, spans};

/// Possible value with its probability; decisions are left to the rhythm solver.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate<T> {
    pub value: T,
    pub p: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadKind {
    /// Quarter and shorter.
    Filled,
    /// Half.
    Hollow,
    Whole,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StemDirection {
    Up,
    Down,
}

#[derive(Clone, Debug)]
pub struct NoteHead {
    /// Index of the staff.
    pub staff: usize,
    /// Measure within the staff, from 0 (number of barlines to the left).
    pub measure: usize,
    /// Half staff spacings above the middle line.
    pub step: i32,
    /// Center of the head on the page.
    pub x: f32,
    pub y: f32,
    /// Size relative to a normal head (1.0 or cue size).
    pub size: f32,
    /// By descending probability.
    pub kind: Vec<Candidate<HeadKind>>,
    pub stem: Option<StemDirection>,
    /// Quality of the match, 0..1.
    pub score: f32,
}

/// Half axes of a normal head in staff spacings.
const HEAD: (f32, f32) = (0.62, 0.46);
const WHOLE: (f32, f32) = (0.85, 0.48);
const CUE_SIZE: f32 = 0.75;
/// Clef at the start of the line; no note can come before it.
const CLEF_WIDTH: f32 = 3.0;

/// Searches the heads between the barlines, which are already known.
pub fn detect_heads(staves: &[CleanStaff], barlines: &[Barline]) -> Vec<NoteHead> {
    let mut all = Vec::new();
    for (i, staff) in staves.iter().enumerate() {
        let bars = barlines.iter().filter(|b| b.staff == i).copied().collect();
        all.extend(StaffFinder::new(staff, i, bars).find());
    }
    let mut heads = resolve_neighbours(all, staves);
    for h in &mut heads {
        h.measure = measure_index(barlines, h.staff, h.x);
    }
    heads
}

/// Notes between two staves show up in both staff images; the one with fewer ledger lines wins.
fn resolve_neighbours(mut heads: Vec<NoteHead>, staves: &[CleanStaff]) -> Vec<NoteHead> {
    heads.sort_by_key(|h| h.step.abs());
    let mut kept: Vec<NoteHead> = Vec::new();
    for h in heads {
        let s = staves[h.staff].staff.spacing_at(h.x);
        if !kept
            .iter()
            .any(|k| k.staff != h.staff && (k.x - h.x).abs() < 0.8 * s && (k.y - h.y).abs() < 0.8 * s)
        {
            kept.push(h);
        }
    }
    kept.sort_by(|a, b| {
        a.staff
            .cmp(&b.staff)
            .then(a.x.total_cmp(&b.x))
            .then(a.step.cmp(&b.step))
    });
    kept
}

/// Vertical stroke in the normalized image.
#[derive(Clone, Copy, Debug)]
struct Stem {
    x: f32,
    top: f32,
    bottom: f32,
}

/// Areas of a head and its surroundings as rows of pixels.
pub(crate) struct Template {
    size: f32,
    pub inside: Vec<Span>,
    core: Vec<Span>,
    /// To the left and right of the head.
    pub left: Vec<Span>,
    pub right: Vec<Span>,
    /// Corners of the bounding box that an oval leaves empty.
    left_corners: Vec<Span>,
    right_corners: Vec<Span>,
}

impl Template {
    pub fn normal(spacing: f32) -> Self {
        Self::new(HEAD, 1.0, 22.0, spacing)
    }

    fn new((a, b): (f32, f32), size: f32, tilt: f32, spacing: f32) -> Self {
        let (rx, ry) = (a * size * spacing, b * size * spacing);
        let (sin, cos) = tilt.to_radians().sin_cos();
        // Image y points down: heads rise to the right.
        let d = move |x: f32, y: f32| ((x * cos - y * sin) / rx).hypot((x * sin + y * cos) / ry);
        let side = move |x: f32, y: f32| (1.25 * rx..1.65 * rx).contains(&x) && y.abs() <= 0.8 * ry;
        let corner = move |x: f32, y: f32| d(x, y) > 1.25 && (0.3 * rx..rx).contains(&x.abs()) && y.abs() <= 1.05 * ry;
        let reach = (1.8 * rx) as i32 + 1;
        Self {
            size,
            inside: spans(reach, |x, y| d(x, y) <= 0.9),
            core: spans(reach, |x, y| d(x, y) <= 0.65),
            left: spans(reach, |x, y| side(-x, y)),
            right: spans(reach, side),
            left_corners: spans(reach, |x, y| x < 0.0 && corner(x, y)),
            right_corners: spans(reach, |x, y| x > 0.0 && corner(x, y)),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Hit {
    step: i32,
    x: f32,
    y: f32,
    score: f32,
}

struct StaffFinder<'a> {
    staff: &'a CleanStaff,
    bars: Vec<Barline>,
    index: usize,
    s: f32,
    normal: Template,
    cue: Template,
    whole: Template,
    steps: std::ops::RangeInclusive<i32>,
    first_x: f32,
}

/// Minimum quality of a head on a stem and of a whole note.
const MIN_SCORE: f32 = 0.72;
const MIN_WHOLE: f32 = 0.8;
/// Cue size is rare and easily confused with parts of other symbols.
const MIN_CUE: f32 = 0.86;

impl<'a> StaffFinder<'a> {
    fn new(staff: &'a CleanStaff, index: usize, bars: Vec<Barline>) -> Self {
        let s = staff.spacing;
        let reach = (staff.ink.height() as f32 / s) as i32 - 1;
        let first_x = (DewarpOptions::default().margin_x + CLEF_WIDTH) * s;
        Self {
            normal: Template::normal(s),
            cue: Template::new(HEAD, CUE_SIZE, 22.0, s),
            whole: Template::new(WHOLE, 1.0, 0.0, s),
            steps: -reach..=reach,
            staff,
            bars,
            index,
            s,
            first_x,
        }
    }

    fn find(&self) -> Vec<NoteHead> {
        let mut found: Vec<NoteHead> = Vec::new();
        let mut stems = self.stems();
        stems.retain(|m| !self.on_barline(m.x));
        for stem in &stems {
            for head in self.heads_on(stem) {
                self.merge(&mut found, head);
            }
        }
        for head in self.whole_notes(&stems) {
            self.merge(&mut found, head);
        }
        found.retain(|h| !self.on_barline(h.x));
        // Map back to the page only at the end; up to here the coordinates belong to the staff image.
        for h in &mut found {
            (h.x, h.y) = self.staff.geometry.to_page(h.x, h.y);
        }
        found
    }

    fn on_barline(&self, u: f32) -> bool {
        let m = 0.2 * self.s;
        self.bars.iter().any(|b| (b.u0 - m..b.u1 + m).contains(&u))
    }

    /// Adds a head unless there already is a better one in the same place.
    fn merge(&self, found: &mut Vec<NoteHead>, head: NoteHead) {
        let s = self.s;
        let clash = |k: &NoteHead| {
            let close = (k.x - head.x).abs() < 0.7 * s;
            close && (k.step - head.step).abs() <= 1
        };
        if found.iter().any(|k| clash(k) && k.score >= head.score) {
            return;
        }
        found.retain(|k| !clash(k));
        found.push(head);
    }

    /// Long, thin vertical strokes, usually stems.
    fn stems(&self) -> Vec<Stem> {
        const MIN_STROKE: f32 = 1.6;
        const MAX_WIDTH: f32 = 0.32;
        const MAX_GAP: usize = 4;
        let img = &self.staff.ink;
        let (w, h) = (img.width(), img.height());
        // Width of the horizontal run at each position
        let mut width = vec![0u16; w * h];
        for y in 0..h {
            let mut x = 0;
            while x < w {
                let start = x;
                while x < w && img.get(x, y) {
                    x += 1;
                }
                (start..x).for_each(|i| width[y * w + i] = (x - start) as u16);
                x += 1;
            }
        }
        let thin = |x: usize, y: usize| {
            let n = width[y * w + x] as f32;
            n > 0.0 && n <= (MAX_WIDTH * self.s).max(3.0)
        };
        struct Column {
            stem: Stem,
            weight: usize,
        }
        let mut columns: Vec<Column> = Vec::new();
        for x in 1..w - 1 {
            // Slightly slanted stems: neighboring columns count too.
            let black = |y: usize| img.get(x - 1, y) || img.get(x, y) || img.get(x + 1, y);
            let mut y = 0;
            while y < h {
                if !black(y) {
                    y += 1;
                    continue;
                }
                let (start, mut end) = (y, y);
                while y < h && y - end <= MAX_GAP {
                    if black(y) {
                        end = y;
                    }
                    y += 1;
                }
                let thin_rows = (start..=end).filter(|&y| (x - 1..=x + 1).any(|x| thin(x, y))).count();
                if (end - start) as f32 >= MIN_STROKE * self.s && thin_rows as f32 >= 1.4 * self.s {
                    let weight = (start..=end).filter(|&y| thin(x, y)).count();
                    columns.push(Column {
                        stem: Stem {
                            x: x as f32 + 0.5,
                            top: start as f32,
                            bottom: end as f32 + 1.0,
                        },
                        weight,
                    });
                }
            }
        }
        // Adjacent columns belong to the same stroke; the one with the most ink represents it.
        columns.sort_by_key(|c| std::cmp::Reverse(c.weight));
        let mut stems: Vec<Stem> = Vec::new();
        for Column { stem: c, .. } in columns {
            let same = |s: &Stem| (s.x - c.x).abs() < 0.35 * self.s && s.top < c.bottom && c.top < s.bottom;
            if !stems.iter().any(same) {
                stems.push(c);
            }
        }
        stems.sort_by(|a, b| a.x.total_cmp(&b.x));
        // Sharps and naturals: two short strokes close together.
        let twins = |a: &Stem, b: &Stem| {
            let overlap = a.bottom.min(b.bottom) - a.top.max(b.top);
            let short = |s: &Stem| s.bottom - s.top < 3.2 * self.s;
            (0.3 * self.s..0.8 * self.s).contains(&(a.x - b.x).abs()) && overlap > 1.2 * self.s && short(a) && short(b)
        };
        stems
            .iter()
            .filter(|a| !stems.iter().any(|b| twins(a, b)))
            .copied()
            .collect()
    }

    /// Best head on a step near `x`. `far_left`: the left side has to be white.
    fn match_step(&self, t: &Template, step: i32, x: f32, far_left: bool) -> Hit {
        let y0 = self.staff.step_y(step);
        let mut best = Hit {
            step,
            x,
            y: y0,
            score: -1.0,
        };
        let (jx, jy) = ((0.18 * self.s) as i32, (0.12 * self.s) as i32);
        for dy in -jy..=jy {
            for dx in -jx..=jx {
                let (x, y) = (x + dx as f32, y0 + dy as f32);
                let inside = self.staff.cover_solid.mean(x, y, &t.inside);
                if inside < 0.6 {
                    continue;
                }
                let (far, corners) = if far_left {
                    (&t.left, &t.left_corners)
                } else {
                    (&t.right, &t.right_corners)
                };
                let far = self.staff.cover_solid.mean(x, y, far);
                // Beams and thick strokes also fill the corners next to the oval.
                let corners = self.staff.cover_solid.mean(x, y, corners);
                let score = inside - 0.6 * far - 0.7 * corners - 0.004 * (dx.abs() + dy.abs()) as f32;
                if score > best.score {
                    best = Hit { step, x, y, score };
                }
            }
        }
        best
    }

    fn heads_on(&self, stem: &Stem) -> Vec<NoteHead> {
        let mut best: (f32, Vec<NoteHead>) = (0.0, Vec::new());
        for direction in [StemDirection::Up, StemDirection::Down] {
            for t in [&self.normal, &self.cue] {
                let hits = self.chord(stem, direction, t);
                if hits.is_empty() {
                    continue;
                }
                let mean = hits.iter().map(|h| h.score).sum::<f32>() / hits.len() as f32;
                if mean > best.0 {
                    best = (mean, hits.iter().map(|h| self.note(h, t, Some(direction))).collect());
                }
            }
        }
        best.1
    }

    /// Heads of a chord on a stem with the given direction.
    fn chord(&self, stem: &Stem, direction: StemDirection, t: &Template) -> Vec<Hit> {
        const END_TOLERANCE: f32 = 0.7;
        let s = self.s;
        let up = direction == StemDirection::Up;
        // Cue notes have shorter stems, but have to match better in return.
        let (min_score, min_length, min_free) = if t.size < 1.0 {
            (MIN_CUE, 1.6, 1.1)
        } else {
            (MIN_SCORE, 2.3, 1.6)
        };
        if stem.bottom - stem.top < min_length * s {
            return Vec::new();
        }
        let offset = 0.55 * t.size * s;
        let (main_x, other_x) = if up {
            (stem.x - offset, stem.x + offset)
        } else {
            (stem.x + offset, stem.x - offset)
        };
        if main_x < self.first_x {
            return Vec::new();
        }
        // The first head sits at the end of the stem, further ones follow towards the free end.
        let (end, free) = if up {
            (stem.bottom, stem.top)
        } else {
            (stem.top, stem.bottom)
        };
        let usable = |step: i32| {
            let y = self.staff.step_y(step);
            y > stem.top - 0.7 * s && y < stem.bottom + 0.7 * s && (y - free).abs() >= min_free * s
        };
        let steps: Vec<i32> = self.steps.clone().filter(|&k| usable(k)).collect();
        let score = |x: f32, far_left: bool| -> Vec<Option<Hit>> {
            steps
                .iter()
                .map(|&k| {
                    Some(self.match_step(t, k, x, far_left)).filter(|h| h.score >= min_score && self.has_ledgers(h, t))
                })
                .collect()
        };
        let main = independent(&score(main_x, up));
        if !main.iter().any(|h| (h.y - end).abs() <= END_TOLERANCE * s) {
            return Vec::new();
        }
        // Seconds: the neighboring head is on the other side of the stem.
        let mut hits = main.clone();
        for h in score(other_x, !up).into_iter().flatten() {
            if main.iter().any(|m| (m.step - h.step).abs() == 1) && !main.iter().any(|m| m.step == h.step) {
                hits.push(h);
            }
        }
        hits
    }

    /// Outside the staff there has to be a ledger line at every line position up to the head.
    fn has_ledgers(&self, h: &Hit, t: &Template) -> bool {
        const MIN_SHARE: f32 = 0.75;
        let half = (0.75 * t.size * self.s) as i32;
        let sign = h.step.signum();
        (6..=h.step.abs()).step_by(2).all(|k| {
            let y = self.staff.step_y(k * sign);
            let on_head = k == h.step.abs();
            let covered = (-half..=half)
                // If the head is on the line, only the protruding ends count.
                .filter(|dx| !on_head || dx.abs() as f32 > 0.62 * t.size * self.s)
                .map(|dx| {
                    let x = (h.x as i32 + dx).clamp(0, self.staff.ink.width() as i32 - 1) as usize;
                    let reach = (0.16 * self.s) as i32;
                    (-reach..=reach).any(|dy| {
                        let y = y as i32 + dy;
                        y >= 0 && (y as usize) < self.staff.ink.height() && self.staff.ink.get(x, y as usize)
                    })
                })
                .collect::<Vec<_>>();
            covered.iter().filter(|&&c| c).count() as f32 >= MIN_SHARE * covered.len() as f32
        })
    }

    fn note(&self, h: &Hit, t: &Template, stem: Option<StemDirection>) -> NoteHead {
        let white = 1.0 - self.staff.cover.mean(h.x, h.y, &t.core);
        // Filled heads have a few white pixels at most, hollow ones a clear hole.
        let hollow = 1.0 / (1.0 + (-(white - 0.10) / 0.025).exp());
        let mut kind = match stem {
            Some(_) => vec![
                Candidate {
                    value: HeadKind::Hollow,
                    p: hollow,
                },
                Candidate {
                    value: HeadKind::Filled,
                    p: 1.0 - hollow,
                },
            ],
            None => vec![Candidate {
                value: HeadKind::Whole,
                p: 1.0,
            }],
        };
        kind.sort_by(|a, b| b.p.total_cmp(&a.p));
        NoteHead {
            staff: self.index,
            measure: 0,
            step: h.step,
            x: h.x,
            y: h.y,
            size: t.size,
            kind,
            stem,
            score: h.score.clamp(0.0, 1.0),
        }
    }

    /// Ovals with a hole, without a stem and with free space around them.
    fn whole_notes(&self, stems: &[Stem]) -> Vec<NoteHead> {
        let t = &self.whole;
        let s = self.s;
        let mut out: Vec<NoteHead> = Vec::new();
        for step in self.steps.clone() {
            let y = self.staff.step_y(step);
            if y < s || y > self.staff.ink.height() as f32 - s {
                continue;
            }
            let mut x = self.first_x;
            while x < self.staff.ink.width() as f32 - s {
                let inside = self.staff.cover_solid.mean(x, y, &t.inside);
                if inside < MIN_WHOLE {
                    x += 1.0;
                    continue;
                }
                let sides = self
                    .staff
                    .cover
                    .mean(x, y, &t.left)
                    .max(self.staff.cover.mean(x, y, &t.right));
                let corners = [&t.left_corners, &t.right_corners].map(|c| self.staff.cover_solid.mean(x, y, c));
                let score = inside - 0.6 * sides - 0.4 * corners[0].max(corners[1]);
                let white = 1.0 - self.staff.cover.mean(x, y, &t.core);
                if score >= MIN_WHOLE && (0.12..0.8).contains(&white) {
                    let h = Hit { step, x, y, score };
                    let stemmed = stems
                        .iter()
                        .any(|m| (m.x - x).abs() < 1.1 * s && m.top - 0.5 * s < y && m.bottom + 0.5 * s > y);
                    if !stemmed && self.has_ledgers(&h, t) {
                        self.merge(&mut out, self.note(&h, t, None));
                    }
                }
                x += 1.0;
            }
        }
        out
    }
}

/// Best selection without two heads on neighboring steps (they would overlap).
fn independent(hits: &[Option<Hit>]) -> Vec<Hit> {
    const BONUS: f32 = 0.1;
    let gain = |h: &Option<Hit>| h.map_or(0.0, |h| h.score - MIN_SCORE + BONUS);
    let mut best = vec![0.0f32; hits.len() + 2];
    for i in (0..hits.len()).rev() {
        best[i] = best[i + 1].max(gain(&hits[i]) + best[i + 2]);
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i < hits.len() {
        match hits[i] {
            Some(h) if gain(&hits[i]) + best[i + 2] >= best[i + 1] => {
                out.push(h);
                i += 2;
            }
            _ => i += 1,
        }
    }
    out
}

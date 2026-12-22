//! Noteheads and their step in the staff.
//!
//! Heads with a stem are searched starting from the stem. It fixes the x position and the side (stem up:
//! head on the left, stem down: head on the right), and the staff lines fix the possible heights. What is left
//! is to check for each step whether a head fits there. Whole notes have no stem and are searched separately.

use crate::accidentals::{Accidental, AccidentalKind};
use crate::barlines::{Barline, measure_index};
use crate::dewarp::DewarpOptions;
use crate::dynamics::Dynamic;
use crate::rests::Rest;
use crate::signatures::Meter;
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
    /// Printed accidental, see [`crate::accidentals::assign_accidentals`].
    pub accidental: Option<AccidentalKind>,
    /// Note value (4 = quarter), dots and whether a beam leads to the next note,
    /// see [`crate::durations::detect_durations`].
    pub value: u32,
    pub dots: u32,
    pub beam: bool,
    /// Value that is possible as well, for the rhythm check: if the note belonged to the beams that pass over it,
    /// or if its blurred flags were counted wrongly.
    pub alternative: Option<u32>,
    /// Center and free end of the stem in the straightened staff.
    pub(crate) view: (f32, f32),
    pub(crate) tip: Option<(f32, f32)>,
    /// Quality of the match, 0..1.
    pub score: f32,
    /// Set by hand, so its value is not measured, see [`crate::corrections`].
    pub manual: bool,
}

/// Half axes of a normal head in staff spacings.
const HEAD: (f32, f32) = (0.62, 0.46);
const WHOLE: (f32, f32) = (0.85, 0.48);
const CUE_SIZE: f32 = 0.75;
/// Share of white pixels in the core from which a head counts as hollow.
const MIN_HOLE: f32 = 0.1;
/// Clef at the start of the line; no note can come before it.
const CLEF_WIDTH: f32 = 3.6;

/// Symbols that are detected before the heads. No head is searched inside of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Known {
    pub barlines: Vec<Barline>,
    pub dynamics: Vec<Dynamic>,
    pub accidentals: Vec<Accidental>,
    pub rests: Vec<Rest>,
    pub meter: Option<Meter>,
}

impl Known {
    /// Symbols that can be in the view of a staff, which includes a part of its neighbors.
    pub(crate) fn around(&self, staff: usize) -> Known {
        let near = |i: usize| i.abs_diff(staff) <= 1;
        Known {
            barlines: self.barlines.iter().filter(|b| b.staff == staff).copied().collect(),
            dynamics: self.dynamics.iter().filter(|d| near(d.staff)).cloned().collect(),
            accidentals: self.accidentals.iter().filter(|a| near(a.staff)).copied().collect(),
            rests: self.rests.iter().filter(|r| near(r.staff)).copied().collect(),
            meter: self.meter.clone(),
        }
    }

    /// Is the point on an accidental, a rest or the time signature?
    fn on_sign(&self, (x, y): (f32, f32)) -> bool {
        self.accidentals.iter().any(|a| a.contains(x, y))
            || self.rests.iter().any(|r| r.contains(x, y))
            || self.meter.iter().any(|m| m.contains(x, y))
    }
}

/// Searches the heads between the symbols that are already known.
pub fn detect_heads(staves: &[CleanStaff], known: &Known) -> Vec<NoteHead> {
    let found = (0..staves.len()).map(|i| heads_on_staff(staves, i, &known.around(i)));
    merge_heads(found.collect(), staves, &known.barlines)
}

/// Heads in the view of one staff. `known`: see [`Known::around`].
pub(crate) fn heads_on_staff(staves: &[CleanStaff], i: usize, known: &Known) -> Vec<NoteHead> {
    let bars = known.barlines.iter().filter(|b| b.staff == i).copied().collect();
    let mut found = StaffFinder::new(&staves[i], i, bars, &known.dynamics).find(known);
    found.retain(|h| !known.on_sign((h.x, h.y)) && !known.dynamics.iter().any(|d| d.contains(h.x, h.y)));
    found
}

pub(crate) fn merge_heads(found: Vec<Vec<NoteHead>>, staves: &[CleanStaff], barlines: &[Barline]) -> Vec<NoteHead> {
    let all = found.into_iter().flatten().collect();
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
    rim: Vec<Span>,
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
            rim: spans(reach, |x, y| (0.75..=1.0).contains(&d(x, y))),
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
    /// Width of the dark horizontal run at each pixel, 0 on paper.
    runs: Vec<u16>,
}

/// Minimum quality of a head on a stem and of a whole note.
const MIN_SCORE: f32 = 0.72;
const MIN_WHOLE: f32 = 0.8;
/// Cue size is rare and easily confused with parts of other symbols.
const MIN_CUE: f32 = 0.86;
/// Minimum ink coverage of the rim around the hole of half and whole notes.
const MIN_RIM: f32 = 0.7;
/// Coverage from which a pixel can belong to a stem. Thin strokes are pale in blurred photos.
const MIN_INK: f32 = 0.3;

impl<'a> StaffFinder<'a> {
    fn new(staff: &'a CleanStaff, index: usize, bars: Vec<Barline>, dynamics: &[Dynamic]) -> Self {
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
            runs: run_widths(staff, dynamics),
        }
    }

    fn find(&self, known: &Known) -> Vec<NoteHead> {
        let mut found: Vec<NoteHead> = Vec::new();
        let strokes = self.strokes();
        let mut stems = without_accidentals(&strokes, self.s);
        stems.retain(|m| !self.on_barline(m.x) && !self.in_sign(m, known));
        for stem in &stems {
            for head in self.heads_on(stem) {
                self.merge(&mut found, head);
            }
        }
        for head in self.whole_notes(&strokes) {
            self.merge(&mut found, head);
        }
        found.retain(|h| !self.on_barline(h.x));
        let flags: Vec<bool> = found
            .iter()
            .map(|h| found.iter().any(|n| self.between_flags(h, n)))
            .collect();
        let mut flags = flags.into_iter();
        found.retain(|_| flags.next() != Some(true));
        // Map back to the page only at the end; up to here the coordinates belong to the staff image.
        for h in &mut found {
            (h.x, h.y) = self.staff.geometry.to_page(h.x, h.y);
        }
        found
    }

    /// Is the head really the gap between two flags of the note? The curve of the flag passes for its stem.
    fn between_flags(&self, head: &NoteHead, note: &NoteHead) -> bool {
        let (Some((_, own)), Some((x, tip))) = (head.tip, note.tip) else {
            return false;
        };
        let (hy, ny) = (head.view.1, note.view.1);
        let kinds = head.kind[0].value == HeadKind::Hollow && note.kind[0].value == HeadKind::Filled;
        let shorter = (own - hy).abs() < (tip - ny).abs();
        let beside = (0.0..1.3 * self.s).contains(&(head.view.0 - x));
        let between = (hy - tip) * (hy - ny) < 0.0 && (hy - ny).abs() > 0.9 * self.s;
        kinds && shorter && beside && between
    }

    /// Stroke of an accidental or rest: hardly longer than the sign itself.
    fn in_sign(&self, stem: &Stem, known: &Known) -> bool {
        // Generous, because the edge of a neighboring head can prolong the stroke.
        let margin = 0.9 * self.s;
        let on_sign = |y: f32| known.on_sign(self.staff.geometry.to_page(stem.x, y));
        on_sign((stem.top + margin).min(stem.bottom)) && on_sign((stem.bottom - margin).max(stem.top))
    }

    fn on_barline(&self, u: f32) -> bool {
        let m = 0.2 * self.s;
        self.bars.iter().any(|b| (b.u0 - m..b.u1 + m).contains(&u))
    }

    /// Adds a head unless there already is a better one in the same place.
    fn merge(&self, found: &mut Vec<NoteHead>, head: NoteHead) {
        let s = self.s;
        let clash = |k: &NoteHead| {
            // Two heads on the same step do not overlap; a head and its dot can look like a second, hollow one.
            let reach = if k.step == head.step { 1.0 } else { 0.7 };
            (k.x - head.x).abs() < reach * s * k.size.min(head.size) && (k.step - head.step).abs() <= 1
        };
        if found.iter().any(|k| clash(k) && k.score >= head.score) {
            return;
        }
        found.retain(|k| !clash(k));
        found.push(head);
    }

    /// Long, thin vertical strokes, usually stems.
    fn strokes(&self) -> Vec<Stem> {
        const MIN_STROKE: f32 = 1.6;
        const MAX_GAP: usize = 4;
        /// Thin part of the stroke. Two flags leave little of a stem.
        const MIN_THIN: f32 = 0.6;
        let cover = &self.staff.cover;
        let (w, h) = (cover.width(), cover.height());
        struct Column {
            stem: Stem,
            weight: usize,
        }
        let mut columns: Vec<Column> = Vec::new();
        for x in 1..w - 1 {
            // Slightly slanted stems: neighboring columns count too.
            let black = |y: usize| self.runs[y * w + x - 1..=y * w + x + 1].iter().any(|&n| n > 0);
            let mut y = 0;
            while y < h {
                if !black(y) || !cover.known(y) {
                    y += 1;
                    continue;
                }
                // At line height it is always dark, so a stroke can neither start, end nor break there.
                let (start, mut end, mut gap) = (y, y, 0);
                while y < h && gap <= MAX_GAP {
                    if cover.known(y) {
                        if black(y) {
                            (end, gap) = (y, 0);
                        } else {
                            gap += 1;
                        }
                    }
                    y += 1;
                }
                // Strokes ending at a line reach at least into it.
                let band = (0.15 * self.s) as usize;
                let (mut start, mut end) = (start, end);
                if start > band && !cover.known(start - 1) {
                    start -= band;
                }
                if end + band < h - 1 && !cover.known(end + 1) {
                    end += band;
                }
                let thin_rows = (start..=end)
                    .filter(|&y| (x - 1..=x + 1).any(|x| self.thin(x, y)))
                    .count();
                if (end - start) as f32 >= MIN_STROKE * self.s && thin_rows as f32 >= MIN_THIN * self.s {
                    let weight = (start..=end).filter(|&y| self.thin(x, y)).count();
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
        stems
    }

    /// Is the dark run at this pixel narrow enough for a stem?
    fn thin(&self, x: usize, y: usize) -> bool {
        const MAX_WIDTH: f32 = 0.32;
        let n = self.runs[y * self.staff.cover.width() + x] as f32;
        n > 0.0 && n <= (MAX_WIDTH * self.s).max(3.0)
    }

    /// Next to the last head, a stem is a thin line. Rests and letters are thick there.
    fn leaves_head_thin(&self, stem: &Stem, y: f32, size: f32, up: bool) -> bool {
        const CLEARANCE: f32 = 0.7;
        const LENGTH: f32 = 0.6;
        const MIN_THIN: f32 = 0.6;
        let s = self.s;
        let sign = if up { -1.0 } else { 1.0 };
        let x = stem.x as usize;
        let (mut thin, mut n) = (0, 0);
        for d in 0..(LENGTH * s) as i32 {
            let y = y + sign * (CLEARANCE * size * s + d as f32);
            if y < 0.0 || y as usize >= self.staff.cover.height() || !self.staff.cover.known(y as usize) {
                continue;
            }
            n += 1;
            thin += (x - 1..=x + 1).any(|x| self.thin(x, y as usize)) as i32;
        }
        thin as f32 >= MIN_THIN * n as f32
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
                let mut inside = self.staff.cover_solid.mean(x, y, &t.inside);
                // Small gaps in the rim let the hole leak, so that it is not filled. Then the rim alone counts.
                if 1.0 - self.staff.cover.mean(x, y, &t.core) > 0.35 {
                    let rim = self.staff.cover.mean(x, y, &t.rim);
                    inside = inside.max(rim + 0.1);
                    // Gaps between other symbols can be filled as well, but have no rim.
                    if rim < MIN_RIM {
                        continue;
                    }
                }
                if inside < 0.6 {
                    continue;
                }
                let (far, corners) = if far_left {
                    (&t.left, &t.left_corners)
                } else {
                    (&t.right, &t.right_corners)
                };
                // Not `cover_solid`: the gap between a head and an accidental can be filled like a hole.
                let far = self.staff.cover.mean(x, y, far);
                // Beams and thick strokes also fill the corners next to the oval.
                let corners = self.staff.cover.mean(x, y, corners);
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
                    let tip = match direction {
                        StemDirection::Up => stem.top,
                        StemDirection::Down => stem.bottom,
                    };
                    let note = |h: &Hit| NoteHead {
                        tip: Some((stem.x, tip)),
                        ..self.note(h, t, Some(direction))
                    };
                    best = (mean, hits.iter().map(note).collect());
                }
            }
        }
        best.1
    }

    /// Heads of a chord on a stem with the given direction.
    fn chord(&self, stem: &Stem, direction: StemDirection, t: &Template) -> Vec<Hit> {
        const END_TOLERANCE: f32 = 0.85;
        let s = self.s;
        let up = direction == StemDirection::Up;
        // Cue notes have shorter stems, but have to match better in return.
        let (min_score, min_length, min_free) = if t.size < 1.0 {
            (MIN_CUE, 1.6, 1.1)
        } else {
            (MIN_SCORE, 1.6, 1.3)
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
        let mut main = independent(&score(main_x, up));
        // The gap between two flags looks like a hollow head at the wrong end of the stem.
        let white = |h: &Hit| 1.0 - self.staff.cover.mean(h.x, h.y, &t.core);
        let far = |h: &&Hit| (h.y - end).abs();
        let filled = main
            .iter()
            .min_by(|a, b| far(a).total_cmp(&far(b)))
            .is_some_and(|h| white(h) <= MIN_HOLE);
        main.retain(|h| !filled || white(h) <= MIN_HOLE);
        if !main.iter().any(|h| (h.y - end).abs() <= END_TOLERANCE * s) {
            return Vec::new();
        }
        let short = |h: &Hit| stem.bottom - stem.top < 2.3 * s || (h.y - free).abs() < 1.6 * s;
        // A broken or cramped stem is only trusted next to a head that clearly is one.
        let clear = |h: &Hit| h.score >= 0.8 && white(h) > 0.3;
        if t.size == 1.0 && main.iter().any(|h| short(h) && !clear(h)) {
            return Vec::new();
        }
        // Seconds: the neighboring head is on the other side of the stem.
        let mut hits = main.clone();
        for h in score(other_x, !up)
            .into_iter()
            .flatten()
            .filter(|h| !filled || white(h) <= MIN_HOLE)
        {
            if main.iter().any(|m| (m.step - h.step).abs() == 1) && !main.iter().any(|m| m.step == h.step) {
                hits.push(h);
            }
        }
        let last = hits
            .iter()
            .min_by(|a, b| (a.y - free).abs().total_cmp(&(b.y - free).abs()));
        let long = stem.bottom - stem.top >= 3.0 * s;
        if !long && !last.is_some_and(|h| self.leaves_head_thin(stem, h.y, t.size, up)) {
            return Vec::new();
        }
        hits
    }

    /// Outside the staff there has to be a ledger line at every line position up to the head.
    fn has_ledgers(&self, h: &Hit, t: &Template) -> bool {
        const MIN_SHARE: f32 = 0.75;
        /// Thin lines are pale in blurred photos; this much ink counts as a complete line.
        const FULL: f32 = 0.4;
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
                    (-reach..=reach)
                        .map(|dy| y as i32 + dy)
                        .filter(|&y| y >= 0 && (y as usize) < self.staff.cover.height())
                        .fold(0.0f32, |m, y| m.max(self.staff.cover.at(x, y as usize)))
                        .min(1.0)
                })
                .collect::<Vec<_>>();
            covered.iter().map(|c| (c / FULL).min(1.0)).sum::<f32>() >= MIN_SHARE * covered.len() as f32
        })
    }

    fn note(&self, h: &Hit, t: &Template, stem: Option<StemDirection>) -> NoteHead {
        let white = 1.0 - self.staff.cover.mean(h.x, h.y, &t.core);
        // Filled heads have a few white pixels at most, hollow ones a clear hole.
        let hollow = 1.0 / (1.0 + (-(white - MIN_HOLE) / 0.025).exp());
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
            accidental: None,
            value: 4,
            dots: 0,
            beam: false,
            alternative: None,
            view: (h.x, h.y),
            tip: None,
            score: h.score.clamp(0.0, 1.0),
            manual: false,
        }
    }

    /// Ovals with a hole, without a stem and with free space around them.
    fn whole_notes(&self, strokes: &[Stem]) -> Vec<NoteHead> {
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
                let rim = self.staff.cover.mean(x, y, &t.rim);
                if score >= MIN_WHOLE && (0.12..0.8).contains(&white) && rim >= MIN_RIM {
                    let h = Hit { step, x, y, score };
                    let stemmed = strokes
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

/// Drops the strokes of sharps and naturals: two short ones close together.
fn without_accidentals(strokes: &[Stem], s: f32) -> Vec<Stem> {
    let twins = |a: &Stem, b: &Stem| {
        let overlap = a.bottom.min(b.bottom) - a.top.max(b.top);
        let short = |m: &Stem| m.bottom - m.top < 3.2 * s;
        // A stem and its flag run side by side too, but are not equally long.
        let shift = (a.top - b.top).abs().max((a.bottom - b.bottom).abs());
        (0.3 * s..0.8 * s).contains(&(a.x - b.x).abs()) && overlap > 1.2 * s && shift < 0.8 * s && short(a) && short(b)
    };
    strokes
        .iter()
        .filter(|a| !strokes.iter().any(|b| twins(a, b)))
        .copied()
        .collect()
}

/// For each pixel, the width of the dark horizontal run it belongs to.
/// Dynamics count as paper: right below a head they would make its stem longer.
fn run_widths(staff: &CleanStaff, dynamics: &[Dynamic]) -> Vec<u16> {
    let cover = &staff.cover;
    let (w, h) = (cover.width(), cover.height());
    let mut out = vec![0u16; w * h];
    for y in 0..h {
        let mut x = 0;
        while x < w {
            let start = x;
            while x < w && cover.at(x, y) >= MIN_INK {
                x += 1;
            }
            (start..x).for_each(|i| out[y * w + i] = (x - start) as u16);
            x += 1;
        }
        if !dynamics.is_empty() {
            for x in (0..w)
                .filter(|&x| cover.known(y) && out[y * w + x] > 0)
                .collect::<Vec<_>>()
            {
                let (px, py) = staff.geometry.to_page(x as f32 + 0.5, y as f32 + 0.5);
                if dynamics.iter().any(|d| d.contains(px, py)) {
                    out[y * w + x] = 0;
                }
            }
        }
    }
    out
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

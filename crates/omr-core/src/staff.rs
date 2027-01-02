//! Local detection of the staves (five lines each).
//!
//! 1. The page is divided into narrow vertical strips. In each strip, groups of five equidistant
//!    lines are searched ([`Comb`]), for several possible slopes.
//! 2. Matches in neighboring strips are linked into tracks ([`Track`]).
//! 3. Each track becomes a smooth curve model ([`Model`]), which is repeatedly refined on the line pixels
//!    and extended to the left and right up to the actual end of the lines.
//!
//! Coordinates are continuous: pixel i covers [i, i+1), its center is at i + 0.5.

use crate::binarize::BinaryImage;
use crate::corrections::{StaffFrame, straight};
use crate::runs::{ColumnRuns, Run, Scale, estimate_scale, estimate_scale_where};
use serde::{Deserialize, Serialize};
use std::ops::Range;

pub const LINES: usize = 5;

/// Minimum number of strips with a match for a track to be considered a staff.
const MIN_HITS: usize = 4;

/// Polyline with ascending x values.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Polyline {
    pub points: Vec<(f32, f32)>,
}

impl Polyline {
    /// Linear interpolation, continued linearly outside.
    pub fn y_at(&self, x: f32) -> f32 {
        let p = &self.points;
        match p.len() {
            0 => return f32::NAN,
            1 => return p[0].1,
            _ => {}
        }
        let i = p.partition_point(|q| q.0 <= x).clamp(1, p.len() - 1);
        let ((xa, ya), (xb, yb)) = (p[i - 1], p[i]);
        ya + (yb - ya) * (x - xa) / (xb - xa)
    }
}

/// A detected staff.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Staff {
    /// Lines from top to bottom.
    pub lines: [Polyline; LINES],
    /// Local staff spacing s(x), measured vertically, as knots (x, s).
    pub spacing: Vec<(f32, f32)>,
    pub x0: f32,
    pub x1: f32,
    /// Estimated line thickness in pixels.
    pub thickness: f32,
    /// Share of columns × lines where there actually is ink (0..1).
    pub confidence: f32,
    /// Only the middle line is printed, see [`crate::single_lines`].
    #[serde(default)]
    pub single: bool,
}

impl Staff {
    /// Height of the middle line.
    pub fn center_y(&self, x: f32) -> f32 {
        self.lines[LINES / 2].y_at(x)
    }

    pub fn spacing_at(&self, x: f32) -> f32 {
        (self.lines[LINES - 1].y_at(x) - self.lines[0].y_at(x)) / (LINES - 1) as f32
    }

    /// Slope dy/dx, averaged over about one staff spacing.
    pub fn slope_at(&self, x: f32) -> f32 {
        let h = self.spacing_at(x).max(1.0);
        (self.center_y(x + h) - self.center_y(x - h)) / (2.0 * h)
    }

    /// Page height for position `t` in staff spacings below the middle line (−2..2 = on the lines).
    pub fn y_at(&self, t: f32, x: f32) -> f32 {
        let pos = t + (LINES / 2) as f32;
        let k = (pos as usize).min(LINES - 2);
        if (0.0..=(LINES - 1) as f32).contains(&pos) {
            let (a, b) = (self.lines[k].y_at(x), self.lines[k + 1].y_at(x));
            a + (b - a) * (pos - k as f32)
        } else if pos < 0.0 {
            self.lines[0].y_at(x) + pos * self.spacing_at(x)
        } else {
            self.lines[LINES - 1].y_at(x) + (pos - (LINES - 1) as f32) * self.spacing_at(x)
        }
    }
}

/// How much the spacing of a staff may differ from the page average (perspective, small staves).
const USUAL: Range<f32> = 0.6..1.6;

/// Finds all staves, sorted from top to bottom.
pub fn detect_staves(img: &BinaryImage) -> Vec<Staff> {
    let mut staves = staves_with_spacings(img, USUAL);
    without_next_page(&mut staves, img.width() as f32);
    staves
}

/// At the edge of a copied book, the ends of the staves of the next page can be seen.
fn without_next_page(staves: &mut Vec<Staff>, width: f32) {
    const MAX_LENGTH: f32 = 0.25;
    const AT_EDGE: f32 = 3.0;
    const MIN_GAP: f32 = 6.0;
    let longest = staves.iter().map(|s| s.x1 - s.x0).fold(0.0, f32::max);
    let long = staves.iter().filter(|s| s.x1 - s.x0 > MIN_SHARE * longest);
    let (from, to) = long.fold((width, 0.0f32), |(from, to), s| (from.min(s.x0), to.max(s.x1)));
    staves.retain(|s| {
        let k = s.spacing_at(s.x0);
        let left = s.x0 < AT_EDGE * k && s.x1 + MIN_GAP * k < from;
        let right = s.x1 > width - AT_EDGE * k && s.x0 - MIN_GAP * k > to;
        s.x1 - s.x0 > MAX_LENGTH * longest || !left && !right
    });
}

/// The same for the small image of a whole photo, where the staves of the sizes in between can be missing. For reading, the
/// lines of a page would be a little less exact.
pub(crate) fn detect_staves_of_photo(img: &BinaryImage) -> Vec<Staff> {
    staves_with_spacings(img, 0.5..1.9)
}

/// `near`: how much the spacing of a staff may differ from the page average
fn staves_with_spacings(img: &BinaryImage, near: Range<f32>) -> Vec<Staff> {
    let runs = ColumnRuns::new(img);
    let Some(scale) = estimate_scale(&runs) else {
        return Vec::new();
    };
    let mut dark = Vec::new();
    let mut kept = staves_of_size(&runs, scale, &near, img.height(), Vec::new(), &mut dark);
    // In chamber music, the staves of the other instruments are much smaller than those of the piano.
    if let Some(other) = other_size(&runs, scale, &kept, &dark) {
        let length = |s: &Staff| s.x1 - s.x0;
        let longest = kept.iter().map(length).fold(0.0, f32::max);
        let first = kept.len();
        kept = staves_of_size(&runs, other, &near, img.height(), kept, &mut dark);
        let more = kept.split_off(first);
        kept.extend(more.into_iter().filter(|s| length(s) > MIN_SHARE * longest));
    }
    let mid = |s: &Staff| s.center_y((s.x0 + s.x1) / 2.0);
    kept.sort_by(|a, b| mid(a).total_cmp(&mid(b)));
    kept
}

/// Staves of a second size differ at least by this factor, see [`Detector::combs_from_peaks`].
const DIFFERENT: f32 = 1.4;

/// Staves of a second size are at least this long, compared with the longest one.
const MIN_SHARE: f32 = 0.5;

/// The size of further staves between those that were found: most of what is left there has another spacing, which is so
/// different that no comb was looked for. `dark`: see [`staves_of_size`]
fn other_size(runs: &ColumnRuns, scale: Scale, found: &[Staff], dark: &[Staff]) -> Option<Scale> {
    /// From the middle line to the end of the staff
    const HALF: f32 = 2.5;
    /// Each staff has four gaps in every column, which are measured at both edges of the lines. Notes hide some.
    const SAMPLES: f32 = 4.0;
    let longest = found.iter().map(|s| s.x1 - s.x0).fold(0.0, f32::max);
    let bands: Vec<Vec<(f32, f32)>> = (0..runs.width())
        .map(|x| {
            let x = x as f32 + 0.5;
            let here = found.iter().chain(dark).filter(|s| (s.x0..=s.x1).contains(&x));
            let band = |s: &Staff| (s.center_y(x), HALF * s.spacing_at(x));
            here.map(band).collect()
        })
        .collect();
    let left = |x: usize, y: f32| bands[x].iter().all(|b| (y - b.0).abs() > b.1);
    let (other, count) = estimate_scale_where(runs, left)?;
    let ratio = other.spacing / scale.spacing;
    let differs = !(1.0 / DIFFERENT..=DIFFERENT).contains(&ratio);
    (differs && count as f32 > SAMPLES * MIN_SHARE * longest).then_some(other)
}

/// Adds the staves with about this spacing to `kept`, unless they are in the same place. The dots of a dark area form lines
/// everywhere, which get into `dark`.
fn staves_of_size(
    runs: &ColumnRuns,
    scale: Scale,
    near: &Range<f32>,
    height: usize,
    mut kept: Vec<Staff>,
    dark: &mut Vec<Staff>,
) -> Vec<Staff> {
    let detector = Detector::new(runs, scale, near, height);
    let combs: Vec<Vec<Comb>> = (0..detector.strips()).map(|i| detector.find_combs(i)).collect();
    // Best tracks first. While being extended they grow over their own fragments, which are then
    // dropped without expensive refinement.
    let mut tracks = track(&combs);
    let score = |t: &Track| t.iter().map(|(_, c)| c.score).sum::<f32>();
    while let Some(best) = (0..tracks.len()).max_by(|&a, &b| score(&tracks[a]).total_cmp(&score(&tracks[b]))) {
        let t = tracks.swap_remove(best);
        if kept.iter().chain(dark.iter()).any(|k| detector.belongs_to(&t, k)) {
            continue;
        }
        let Some(staff) = detector.refine(&t) else {
            continue;
        };
        if detector.is_dark(&staff) {
            dark.push(staff);
            continue;
        }
        // If the staff ends before a gap in the track, the rest is checked as a staff of its own.
        let all = t.len();
        let (left, rest): (Track, Track) = t.into_iter().partition(|(i, _)| detector.strip_center(*i) < staff.x0);
        let right: Track = rest
            .into_iter()
            .filter(|(i, _)| detector.strip_center(*i) > staff.x1)
            .collect();
        // All of it can be in the gray edge of a copy, where no staff remains.
        let rests = [left, right].into_iter().filter(|t| (MIN_HITS..all).contains(&t.len()));
        tracks.extend(rests);
        let mut others = kept.iter_mut().filter(|k| collides(k, &staff));
        match (others.next(), others.next()) {
            (None, _) => kept.push(staff),
            // A track that starts one line too low ends early.
            (Some(part), None) if is_part_of(part, &staff) => *part = staff,
            _ => {}
        }
    }
    kept
}

/// Exact lines of a staff that is only known roughly, if there are any.
pub(crate) fn snap_staff(img: &BinaryImage, frame: &StaffFrame) -> Option<Staff> {
    let rough = straight(frame);
    let runs = ColumnRuns::new(img);
    let spacing = rough.spacing_at((rough.x0 + rough.x1) / 2.0);
    let thickness = estimate_scale(&runs).map_or(0.12 * spacing, |s| s.thickness);
    let detector = Detector::new(&runs, Scale { spacing, thickness }, &USUAL, img.height());
    let near = |s: &Comb, x: f32| {
        (s.center - rough.center_y(x)).abs() < 1.2 * spacing && (s.spacing / rough.spacing_at(x) - 1.0).abs() < 0.3
    };
    let track: Track = (0..detector.strips())
        .filter(|&i| (rough.x0..=rough.x1).contains(&detector.strip_center(i)))
        .filter_map(|i| {
            let x = detector.strip_center(i);
            Some((i, detector.find_combs(i).into_iter().find(|c| near(c, x))?))
        })
        .collect();
    let staff = (track.len() >= MIN_HITS).then(|| detector.refine(&track)).flatten()?;
    let x = (rough.x0 + rough.x1) / 2.0;
    let fits = (staff.center_y(x) - rough.center_y(x)).abs() < 1.5 * spacing;
    fits.then_some(staff)
}

/// Do the two staves overlap on the page, or are they implausibly close together?
/// The latter happens with dense ledger lines that form a false staff together with the outermost staff line.
fn collides(a: &Staff, b: &Staff) -> bool {
    const MIN_DISTANCE: f32 = 5.5; // Center to center, in staff spacings; 4 = shared line
    let (lo, hi) = (a.x0.max(b.x0), a.x1.min(b.x1));
    if lo >= hi {
        return false;
    }
    let x = (lo + hi) / 2.0;
    (a.center_y(x) - b.center_y(x)).abs() < MIN_DISTANCE * a.spacing_at(x).max(b.spacing_at(x))
}

/// Are these the same lines, but followed much further in the second staff?
fn is_part_of(part: &Staff, whole: &Staff) -> bool {
    let s = part.spacing_at(part.x0);
    let same = |x: f32| (part.center_y(x) - whole.center_y(x)).abs() < 0.3 * s;
    let within = whole.x0 < part.x0 + s && whole.x1 > part.x1 - s;
    within && same(part.x0) && same(part.x1) && whole.x1 - whole.x0 > part.x1 - part.x0 + 4.0 * s
}

/// Five equidistant lines in a strip.
#[derive(Clone, Copy, Debug)]
struct Comb {
    center: f32,
    spacing: f32,
    slope: f32,
    /// Sum of the line coverages (at most 5) minus a penalty for uneven distances.
    score: f32,
}

/// Linked matches: (strip number, match).
type Track = Vec<(usize, Comb)>;

struct Detector<'a> {
    runs: &'a ColumnRuns,
    scale: Scale,
    /// Of the staves to look for
    spacings: Range<f32>,
    height: usize,
    strip_width: usize,
    /// Longer runs belong to symbols, not to a staff line.
    max_line_run: u32,
}

impl<'a> Detector<'a> {
    fn new(runs: &'a ColumnRuns, scale: Scale, near: &Range<f32>, height: usize) -> Self {
        Self {
            runs,
            scale,
            spacings: near.start * scale.spacing..near.end * scale.spacing,
            height,
            strip_width: ((2.0 * scale.spacing).round() as usize).max(8),
            max_line_run: (1.8 * scale.thickness + 1.0).ceil() as u32,
        }
    }

    fn strips(&self) -> usize {
        self.runs.width() / self.strip_width
    }

    fn strip_center(&self, strip: usize) -> f32 {
        (strip as f32 + 0.5) * self.strip_width as f32
    }

    /// Is most of the track on a staff that has already been detected?
    fn belongs_to(&self, track: &Track, staff: &Staff) -> bool {
        let inside = track
            .iter()
            .filter(|(i, c)| {
                let x = self.strip_center(*i);
                (staff.x0..=staff.x1).contains(&x) && (staff.center_y(x) - c.center).abs() < 4.0 * c.spacing
            })
            .count();
        2 * inside > track.len()
    }

    fn find_combs(&self, strip: usize) -> Vec<Comb> {
        const MAX_SLOPE: f32 = 0.2;
        // Within a strip, a line may smear by half its thickness at most.
        let step = (self.scale.thickness / self.strip_width as f32).clamp(0.02, 0.1);
        let n = (MAX_SLOPE / step).ceil() as i32;
        let mut all: Vec<Comb> = (-n..=n)
            .flat_map(|i| {
                let slope = i as f32 * step;
                self.combs_from_peaks(&self.line_peaks(strip, slope), slope)
            })
            .collect();
        // On a tie, prefer the flatter slope.
        all.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then(a.slope.abs().total_cmp(&b.slope.abs()))
        });
        let mut best: Vec<Comb> = Vec::new();
        for c in all {
            if best.iter().all(|b| (b.center - c.center).abs() > 0.5 * c.spacing) {
                best.push(c);
            }
        }
        best
    }

    /// Projection profile of thin runs along `slope`; returns (y, coverage) of the peaks.
    fn line_peaks(&self, strip: usize, slope: f32) -> Vec<(f32, f32)> {
        const MIN_COVERAGE: f32 = 0.3;
        let x0 = strip * self.strip_width;
        let xc = self.strip_center(strip);
        let mut hist = vec![0u32; self.height + 1];
        for x in x0..x0 + self.strip_width {
            let shift = slope * (x as f32 + 0.5 - xc);
            for run in self.runs.column(x).iter().filter(|r| r.len <= self.max_line_run) {
                let y = run.center() - shift;
                if y >= 0.0 && y < hist.len() as f32 {
                    hist[y as usize] += 1;
                }
            }
        }
        let r = (self.scale.thickness / 2.0).round().max(1.0) as usize;
        let window = |y: usize| y.saturating_sub(r)..(y + r + 1).min(hist.len());
        let smooth: Vec<u32> = (0..hist.len()).map(|y| hist[window(y)].iter().sum()).collect();
        let reach = ((0.25 * self.scale.spacing) as usize).max(2);
        let min = MIN_COVERAGE * self.strip_width as f32;
        let mut peaks = Vec::new();
        for y in 0..smooth.len() {
            let v = smooth[y];
            if (v as f32) < min {
                continue;
            }
            let before = &smooth[y.saturating_sub(reach)..y];
            let after = &smooth[y + 1..(y + reach + 1).min(smooth.len())];
            if before.iter().any(|&b| b >= v) || after.iter().any(|&a| a > v) {
                continue;
            }
            // Bins are rounded down to whole pixels, hence + 0.5.
            let mean = window(y).map(|i| (i as f32 + 0.5) * hist[i] as f32).sum::<f32>() / v as f32;
            peaks.push((mean, (v as f32 / self.strip_width as f32).min(1.0)));
        }
        peaks
    }

    fn combs_from_peaks(&self, peaks: &[(f32, f32)], slope: f32) -> Vec<Comb> {
        let (min_s, max_s) = (self.spacings.start, self.spacings.end);
        const MIN_SCORE: f32 = 2.5;
        let mut combs = Vec::new();
        for (i, top) in peaks.iter().enumerate() {
            for bottom in &peaks[i + 1..] {
                let s = (bottom.0 - top.0) / (LINES - 1) as f32;
                if s < min_s {
                    continue;
                }
                if s > max_s {
                    break;
                }
                let tol = (0.12 * s).max(1.0);
                let (mut score, mut missing, mut error) = (top.1 + bottom.1, 0, 0.0);
                for k in 1..LINES - 1 {
                    let want = top.0 + k as f32 * s;
                    let from = peaks.partition_point(|p| p.0 < want - tol);
                    let hit = peaks[from..]
                        .iter()
                        .take_while(|p| p.0 <= want + tol)
                        .min_by(|a, b| (a.0 - want).abs().total_cmp(&(b.0 - want).abs()));
                    match hit {
                        Some(p) => {
                            score += p.1;
                            error += (p.0 - want).abs() / s;
                        }
                        None => missing += 1,
                    }
                }
                score -= error;
                if missing <= 1 && score >= MIN_SCORE {
                    combs.push(Comb {
                        center: (top.0 + bottom.0) / 2.0,
                        spacing: s,
                        slope,
                        score,
                    });
                }
            }
        }
        combs
    }

    /// Turns a track into a measured staff or rejects it.
    fn refine(&self, track: &Track) -> Option<Staff> {
        const MIN_LENGTH: f32 = 8.0; // in staff spacings
        const MIN_CONFIDENCE: f32 = 0.8;
        let mut model = Model::from_track(track, |i| self.strip_center(i));
        model = self.fit(&model);
        // Measure outwards from the most reliable position: the track may have skipped real gaps.
        let anchor = track.iter().max_by(|a, b| a.1.score.total_cmp(&b.1.score))?.0;
        let anchor = self.strip_center(anchor);
        let mut x0 = self.walk(&model, anchor, model.x[0], -1.0);
        let mut x1 = self.walk(&model, anchor, *model.x.last()?, 1.0);
        // Extend step by step and measure again after each piece, so that no error builds up.
        let mut shifts = 0;
        for _ in 0..200 {
            // Start a bit further inside, so that ends guessed too long get shortened too.
            let left = self.walk(&model, x0 + 2.0 * model.at(x0).1, x0, -1.0);
            let right = self.walk(&model, x1 - 2.0 * model.at(x1).1, x1, 1.0);
            let done = (left - x0).abs() < 0.5 && (right - x1).abs() < 0.5;
            (x0, x1) = (left, right);
            if x1 - x0 < MIN_LENGTH * model.at(x0).1 {
                return None;
            }
            model = self.fit(&model.resample(x0, x1, self.strip_width as f32));
            if done {
                let shift = self.line_shift(&model, x0, x1);
                if shift == 0.0 || shifts == LINES {
                    break;
                }
                shifts += 1;
                for (c, s) in model.center.iter_mut().zip(&model.spacing) {
                    *c += shift * s;
                }
                model = self.fit(&model);
            }
        }
        let clear = (self.leave_gray(&model, x0, 1.0), self.leave_gray(&model, x1, -1.0));
        if clear != (x0, x1) {
            (x0, x1) = clear;
            if x1 - x0 < MIN_LENGTH * model.at(x0).1 {
                return None;
            }
            model = self.fit(&model.resample(x0, x1, self.strip_width as f32));
        }
        let staff = model.into_staff(x0, x1, self.scale.thickness);
        let confidence = self.coverage(&staff);
        (confidence >= MIN_CONFIDENCE).then_some(Staff { confidence, ..staff })
    }

    /// Dense ledger lines can pass for a staff line, which puts the staff one line too high or too low.
    /// Real lines run through, though: if the next line beyond one edge has more ink than the outermost
    /// line at the other edge, the model has to be shifted by one spacing.
    fn line_shift(&self, model: &Model, x0: f32, x1: f32) -> f32 {
        const MARGIN: f32 = 0.05;
        let coverage = |line: f32| {
            let columns = x0.max(0.0) as usize..(x1 as usize).min(self.runs.width());
            let n = columns.len().max(1);
            let hits = columns.filter(|&col| {
                let x = col as f32 + 0.5;
                let (c, s) = model.at(x);
                self.ink_near(col, c + (line - 2.0) * s, self.ink_tolerance(s))
            });
            hits.count() as f32 / n as f32
        };
        let last = (LINES - 1) as f32;
        if coverage(-1.0) > coverage(last) + MARGIN {
            -1.0
        } else if coverage(last + 1.0) > coverage(0.0) + MARGIN {
            1.0
        } else {
            0.0
        }
    }

    /// Is there ink in column `x` near height `y` (no matter whether line or symbol)?
    fn ink_near(&self, x: usize, y: f32, tol: f32) -> bool {
        let runs = self.runs.column(x);
        let below = runs.partition_point(|r| ((r.start + r.len) as f32) < y - tol);
        runs.get(below).is_some_and(|r| r.start as f32 <= y + tol)
    }

    /// Does a single black run reach from `top` to `bottom`?
    fn is_solid(&self, x: f32, top: f32, bottom: f32) -> bool {
        let runs = self.runs.column(x as usize);
        let below = runs.partition_point(|r| ((r.start + r.len) as f32) < bottom - 1.0);
        runs.get(below).is_some_and(|r| r.start as f32 <= top + 1.0)
    }

    fn ink_tolerance(&self, spacing: f32) -> f32 {
        (0.1 * spacing).max(1.0)
    }

    fn lines_hit(&self, x: f32, y: impl Fn(usize) -> f32, spacing: f32) -> usize {
        let tol = self.ink_tolerance(spacing);
        (0..LINES).filter(|&k| self.ink_near(x as usize, y(k), tol)).count()
    }

    /// Walks outwards from `from` as long as the lines continue, at most slightly beyond the previous end
    /// `known`, and returns the new end.
    fn walk(&self, model: &Model, from: f32, known: f32, dir: f32) -> f32 {
        const MAX_GAP: f32 = 1.0; // in staff spacings
        const MAX_STEP: f32 = 4.0;
        const MAX_BLANK: f32 = 0.15;
        const MAX_SOLID: f32 = 1.0;
        let s = model.at(from).1;
        let mut x = from.clamp(0.5, self.runs.width() as f32 - 0.5);
        let mut end = x;
        let (mut blank, mut solid) = (0.0, 0.0);
        while (0.0..self.runs.width() as f32).contains(&x)
            && (x - end).abs() <= MAX_GAP * s
            && (x - known) * dir <= MAX_STEP * s
        {
            let (lines, _) = model.lines(x);
            let hits = self.lines_hit(x, |k| lines[k], s);
            // Solid black is a thick final barline at most, otherwise it is the table next to the sheet.
            solid = if self.is_solid(x, lines[0], lines[LINES - 1]) {
                solid + 1.0
            } else {
                0.0
            };
            if solid > MAX_SOLID * s {
                end = x - dir * solid;
                break;
            }
            if hits >= LINES - 1 {
                end = x;
            }
            // Printing defects interrupt single lines. If almost all are missing at once, the staff has
            // ended, even if a brace follows that touches all five heights.
            blank = if hits <= 1 { blank + 1.0 } else { 0.0 };
            if blank > (MAX_BLANK * s).max(1.0) {
                break;
            }
            x += dir;
        }
        // From the column center to the outer edge.
        end + dir * 0.5
    }

    /// At the edge of a copy, the lines seem to go on in an area full of dots. The staff only begins where they are darker than
    /// what is between them. `dir`: from this end into the staff
    fn leave_gray(&self, model: &Model, end: f32, dir: f32) -> f32 {
        const MIN_INK: f32 = 0.25;
        /// Black pieces in a column. A brace or a clef has fewer of them.
        const MIN_PIECES: f32 = 6.0;
        const MIN_CLEARER: f32 = 0.35;
        /// Nor do the lines themselves have gaps there.
        const MAX_LINES: f32 = 0.9;
        const ROWS: [f32; 5] = [0.3, 0.4, 0.5, 0.6, 0.7];
        /// So far the dots pull the lines that were measured here away from the real ones, in staff spacings.
        const SHIFTS: [f32; 5] = [0.0, -0.08, 0.08, -0.16, 0.16];
        let n = model.at(end).1.round().max(1.0) as usize;
        let in_columns = |k: usize, value: &dyn Fn(usize, [f32; LINES]) -> f32| {
            let places = (k..k + n).map(|k| end + dir * (k as f32 + 0.5));
            let inside = places.filter(|x| (0.0..self.runs.width() as f32).contains(x));
            inside.map(|x| value(x as usize, model.lines(x).0)).sum::<f32>() / n as f32
        };
        let on = |k: usize| {
            let shifted = |shift: f32| {
                in_columns(k, &|x, lines| {
                    let s = lines[1] - lines[0];
                    let dark = lines.iter().filter(|&&y| self.ink_near(x, y + shift * s, 0.0));
                    dark.count() as f32 / LINES as f32
                })
            };
            SHIFTS.into_iter().map(shifted).fold(0.0, f32::max)
        };
        let between = |k: usize| {
            in_columns(k, &|x, lines| {
                let gaps = lines.windows(2).flat_map(|l| ROWS.map(|t| l[0] + t * (l[1] - l[0])));
                let dark = gaps.filter(|&y| self.ink_near(x, y, 0.0)).count();
                dark as f32 / (ROWS.len() * (LINES - 1)) as f32
            })
        };
        let pieces = in_columns(0, &|x, lines| {
            let inside = |r: &&Run| (r.start as f32) < lines[LINES - 1] && (r.start + r.len) as f32 > lines[0];
            self.runs.column(x).iter().filter(inside).count() as f32
        });
        let hidden = |k: usize| on(k) - between(k) < MIN_CLEARER;
        if pieces < MIN_PIECES || between(0) < MIN_INK || on(0) > MAX_LINES || !hidden(0) {
            return end;
        }
        let from = (1..self.runs.width()).find(|&k| !hidden(k)).unwrap_or(0);
        end + dir * (from + n / 2) as f32
    }

    /// Is there more ink than paper between the lines? Not even many notes make a staff that dark, but the dots of a gray area
    /// do, like the edges of a copy.
    fn is_dark(&self, staff: &Staff) -> bool {
        const MAX_INK: f32 = 0.5;
        let places = self.columns(staff).flat_map(|x| {
            let gap = move |k: usize| (staff.lines[k].y_at(x) + staff.lines[k + 1].y_at(x)) / 2.0;
            (0..LINES - 1).map(move |k| self.ink_near(x as usize, gap(k), 0.0))
        });
        let (ink, all) = places.fold((0, 0), |(ink, all), dark| (ink + dark as usize, all + 1));
        ink as f32 > MAX_INK * all as f32
    }

    /// Centers of the columns with the staff
    fn columns(&self, staff: &Staff) -> impl ExactSizeIterator<Item = f32> + use<> {
        (staff.x0.max(0.0) as usize..(staff.x1 as usize).min(self.runs.width())).map(|x| x as f32 + 0.5)
    }

    fn coverage(&self, staff: &Staff) -> f32 {
        let columns = self.columns(staff);
        let n = columns.len().max(1);
        let hits: usize = columns
            .map(|x| self.lines_hit(x, |k| staff.lines[k].y_at(x), staff.spacing_at(x)))
            .sum();
        hits as f32 / (n * LINES) as f32
    }

    /// Refines the lines around the model and smooths the result.
    fn fit(&self, model: &Model) -> Model {
        const REACH: f32 = 5.0; // Smoothing window in knots
        let step = self.strip_width as f32;
        let mut center = Vec::new();
        let mut spacing = Vec::new();
        let mut measured = Vec::new();
        for (i, &x) in model.x.iter().enumerate() {
            let lines = self.measure(model, x);
            // Best-fit line through the detected lines: y = c + (k − 2) · s
            let pts: Vec<(f32, f32, f32)> = (0..LINES)
                .filter_map(|k| lines[k].map(|(y, w)| (k as f32 - 2.0, y, w)))
                .collect();
            let w: f32 = pts.iter().map(|p| p.2).sum();
            if pts.len() >= 3
                && let Some([c, s, _]) = weighted_poly(&pts, 1)
            {
                center.push((x, c, w));
                spacing.push((x, s, w));
            }
            measured.push((i, lines));
        }
        if center.len() < 3 {
            return model.clone();
        }
        let c: Vec<f32> = model
            .x
            .iter()
            .map(|&x| local_regression(&center, x, REACH * step, 2))
            .collect();
        let s: Vec<f32> = model
            .x
            .iter()
            .map(|&x| local_regression(&spacing, x, 2.0 * REACH * step, 1))
            .collect();
        // Remaining systematic deviation of single lines from equal spacing (e.g. perspective).
        let deviation = std::array::from_fn(|k| {
            let pts: Vec<(f32, f32, f32)> = measured
                .iter()
                .filter_map(|(i, l)| l[k].map(|(y, w)| (model.x[*i], y - (c[*i] + (k as f32 - 2.0) * s[*i]), w)))
                .collect();
            (0..model.x.len())
                .map(|i| match pts.len() {
                    0..3 => 0.0,
                    _ => {
                        // Far from all measured places, the spacing can come out negative.
                        let most = 0.15 * s[i].max(0.0);
                        local_regression(&pts, model.x[i], 2.0 * REACH * step, 0).clamp(-most, most)
                    }
                })
                .collect()
        });
        Model {
            x: model.x.clone(),
            center: c,
            spacing: s,
            deviation,
        }
    }

    /// Median position of each line around `x` with its weight (share of columns with ink).
    fn measure(&self, model: &Model, x: f32) -> [Option<(f32, f32)>; LINES] {
        const MIN_COVERAGE: f32 = 0.25;
        let half = self.strip_width as f32 / 2.0;
        let from = (x - half).max(0.0) as usize;
        let to = ((x + half) as usize).min(self.runs.width());
        let mut residuals: [Vec<f32>; LINES] = Default::default();
        for col in from..to {
            let xc = col as f32 + 0.5;
            let runs = self.runs.column(col);
            let (lines, s) = model.lines(xc);
            for (want, res) in lines.into_iter().zip(&mut residuals) {
                let reach = 0.3 * s;
                let first = runs.partition_point(|r| r.center() <= want - reach);
                let nearest = runs[first..]
                    .iter()
                    .take_while(|r| r.center() < want + reach)
                    .filter(|r| r.len <= self.max_line_run)
                    .map(|r| r.center() - want)
                    .min_by(|a, b| a.abs().total_cmp(&b.abs()));
                res.extend(nearest);
            }
        }
        std::array::from_fn(|k| {
            let res = &mut residuals[k];
            let coverage = res.len() as f32 / (to.saturating_sub(from)).max(1) as f32;
            (coverage >= MIN_COVERAGE).then(|| {
                res.sort_by(f32::total_cmp);
                // Trimmed mean: as robust as the median, but with subpixel resolution.
                let cut = res.len() / 4;
                let core = &res[cut..res.len() - cut];
                (
                    model.line(k, x) + core.iter().sum::<f32>() / core.len() as f32,
                    coverage,
                )
            })
        })
    }
}

/// Links matches of neighboring strips by continuous position and staff spacing.
fn track(combs: &[Vec<Comb>]) -> Vec<Track> {
    const MAX_GAP: usize = 5;
    const STRIP: f32 = 2.0; // Strip width in staff spacings
    let mut active: Vec<Track> = Vec::new();
    let mut done: Vec<Track> = Vec::new();
    for (strip, found) in combs.iter().enumerate() {
        let mut pairs = Vec::new();
        for (ti, t) in active.iter().enumerate() {
            let (last_strip, last) = *t.last().unwrap();
            let gap = (strip - last_strip) as f32;
            // Slope from the last matches, at first from the slope of the match itself.
            let (ref_strip, r) = t[t.len().saturating_sub(5)];
            let per_strip = if strip > ref_strip + 3 && last_strip > ref_strip {
                (last.center - r.center) / (last_strip - ref_strip) as f32
            } else {
                last.slope * STRIP * last.spacing
            };
            for (ci, c) in found.iter().enumerate() {
                let dy = (last.center + per_strip * gap - c.center).abs() / last.spacing;
                let ds = (c.spacing / last.spacing).ln().abs();
                if dy < 0.35 + 0.05 * gap && ds < 0.12 {
                    pairs.push((dy + 2.0 * ds - 0.05 * c.score, ti, ci));
                }
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut track_used = vec![false; active.len()];
        let mut comb_used = vec![false; found.len()];
        for (_, ti, ci) in pairs {
            if !track_used[ti] && !comb_used[ci] {
                (track_used[ti], comb_used[ci]) = (true, true);
                active[ti].push((strip, found[ci]));
            }
        }
        for (c, used) in found.iter().zip(comb_used) {
            if !used {
                active.push(vec![(strip, *c)]);
            }
        }
        let (keep, finished): (Vec<_>, Vec<_>) =
            active.into_iter().partition(|t| strip - t.last().unwrap().0 < MAX_GAP);
        active = keep;
        done.extend(finished);
    }
    done.extend(active);
    done.retain(|t| t.len() >= MIN_HITS);
    done
}

/// Curve model of a staff at evenly distributed knots.
#[derive(Clone)]
struct Model {
    x: Vec<f32>,
    center: Vec<f32>,
    spacing: Vec<f32>,
    deviation: [Vec<f32>; LINES],
}

impl Model {
    fn from_track(track: &Track, strip_center: impl Fn(usize) -> f32) -> Self {
        let pick = |f: fn(&Comb) -> f32| Polyline {
            points: track.iter().map(|(i, c)| (strip_center(*i), f(c))).collect(),
        };
        let (center, spacing) = (pick(|c| c.center), pick(|c| c.spacing));
        let x: Vec<f32> = (track[0].0..=track[track.len() - 1].0).map(strip_center).collect();
        Self {
            center: x.iter().map(|&x| center.y_at(x)).collect(),
            spacing: x.iter().map(|&x| spacing.y_at(x)).collect(),
            deviation: std::array::from_fn(|_| vec![0.0; x.len()]),
            x,
        }
    }

    /// Index and fraction for linear interpolation or continuation.
    fn locate(&self, x: f32) -> (usize, f32) {
        let i = self.x.partition_point(|&q| q <= x).clamp(1, self.x.len() - 1);
        (i - 1, (x - self.x[i - 1]) / (self.x[i] - self.x[i - 1]))
    }

    /// (center, staff spacing) at `x`. Outside, the spacing is kept constant.
    fn at(&self, x: f32) -> (f32, f32) {
        let (i, f) = self.locate(x);
        let g = f.clamp(0.0, 1.0);
        (
            self.center[i] + (self.center[i + 1] - self.center[i]) * f,
            self.spacing[i] + (self.spacing[i + 1] - self.spacing[i]) * g,
        )
    }

    fn deviation_at(&self, k: usize, x: f32) -> f32 {
        let (i, f) = self.locate(x);
        let d = &self.deviation[k];
        d[i] + (d[i + 1] - d[i]) * f.clamp(0.0, 1.0)
    }

    fn line(&self, k: usize, x: f32) -> f32 {
        self.lines(x).0[k]
    }

    /// Heights of all lines at `x` and the staff spacing there.
    fn lines(&self, x: f32) -> ([f32; LINES], f32) {
        let (i, f) = self.locate(x);
        let g = f.clamp(0.0, 1.0);
        let center = self.center[i] + (self.center[i + 1] - self.center[i]) * f;
        let spacing = self.spacing[i] + (self.spacing[i + 1] - self.spacing[i]) * g;
        let line = |k: usize| {
            let d = &self.deviation[k];
            center + (k as f32 - 2.0) * spacing + (d[i] + (d[i + 1] - d[i]) * g)
        };
        (std::array::from_fn(line), spacing)
    }

    fn resample(&self, x0: f32, x1: f32, step: f32) -> Self {
        let n = ((x1 - x0) / step).ceil().max(2.0) as usize;
        let x: Vec<f32> = (0..=n).map(|i| x0 + (x1 - x0) * i as f32 / n as f32).collect();
        Self {
            center: x.iter().map(|&x| self.at(x).0).collect(),
            spacing: x.iter().map(|&x| self.at(x).1).collect(),
            deviation: std::array::from_fn(|k| x.iter().map(|&x| self.deviation_at(k, x)).collect()),
            x,
        }
    }

    fn into_staff(self, x0: f32, x1: f32, thickness: f32) -> Staff {
        Staff {
            lines: std::array::from_fn(|k| Polyline {
                points: self.x.iter().map(|&x| (x, self.line(k, x))).collect(),
            }),
            spacing: self.x.iter().copied().zip(self.spacing.iter().copied()).collect(),
            x0,
            x1,
            thickness,
            confidence: 0.0,
            single: false,
        }
    }
}

/// Local polynomial regression at `x`; outliers are gradually given less weight.
/// Points are (x, y, weight). If the window is not sufficient, it is enlarged.
fn local_regression(points: &[(f32, f32, f32)], x: f32, reach: f32, degree: usize) -> f32 {
    let mut reach = reach;
    let mut near: Vec<(f32, f32, f32)>;
    loop {
        near = points
            .iter()
            .filter_map(|&(px, py, w)| {
                let u = (px - x) / reach;
                (u.abs() < 1.0).then(|| (u, py, w * (1.0 - u.abs().powi(3)).powi(3)))
            })
            .collect();
        if near.len() > degree + 2 || near.len() == points.len() {
            break;
        }
        reach *= 1.5;
    }
    let degree = degree.min(near.len().saturating_sub(1));
    let Some(first) = weighted_poly(&near, degree) else {
        return near.first().map_or(0.0, |p| p.1);
    };
    let mut fit = first;
    for _ in 0..3 {
        let residual = |p: &(f32, f32, f32)| (p.1 - (fit[0] + fit[1] * p.0 + fit[2] * p.0 * p.0)).abs();
        let mut abs: Vec<f32> = near.iter().map(residual).collect();
        abs.sort_by(f32::total_cmp);
        let limit = (6.0 * abs[abs.len() / 2]).max(0.2);
        let weighted: Vec<_> = near
            .iter()
            .map(|p| {
                let r = (residual(p) / limit).min(1.0);
                (p.0, p.1, p.2 * (1.0 - r * r).powi(2))
            })
            .collect();
        match weighted_poly(&weighted, degree) {
            Some(better) => fit = better,
            None => break,
        }
    }
    fit[0]
}

/// Weighted least squares for a polynomial up to degree 2; `None` if the system is singular.
fn weighted_poly(points: &[(f32, f32, f32)], degree: usize) -> Option<[f32; 3]> {
    let n = degree + 1;
    let mut a = [[0.0f64; 4]; 3];
    for &(x, y, w) in points {
        let p = [1.0, x as f64, (x * x) as f64];
        for i in 0..n {
            for j in 0..n {
                a[i][j] += w as f64 * p[i] * p[j];
            }
            a[i][3] += w as f64 * p[i] * y as f64;
        }
    }
    for i in 0..n {
        let pivot = (i..n).max_by(|&r, &s| a[r][i].abs().total_cmp(&a[s][i].abs()))?;
        a.swap(i, pivot);
        if a[i][i].abs() < 1e-9 {
            return None;
        }
        for r in 0..n {
            if r != i {
                let f = a[r][i] / a[i][i];
                let pivot_row = a[i];
                a[r].iter_mut().zip(pivot_row).for_each(|(v, p)| *v -= f * p);
            }
        }
    }
    let mut out = [0.0; 3];
    for i in 0..n {
        out[i] = (a[i][3] / a[i][i]) as f32;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_regression_ignores_outlier() {
        let mut pts: Vec<_> = (0..20).map(|i| (i as f32, 3.0 + 0.5 * i as f32, 1.0)).collect();
        pts[10].1 += 8.0;
        assert!((local_regression(&pts, 10.0, 6.0, 2) - 8.0).abs() < 0.05);
    }

    #[test]
    fn empty_and_random_pages_have_no_staves() {
        assert!(detect_staves(&BinaryImage::from_fn(400, 400, |_, _| false)).is_empty());
        let mut seed = 1u32;
        let noise = BinaryImage::from_fn(600, 600, |_, _| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed >> 30 == 0
        });
        assert!(detect_staves(&noise).is_empty());
    }

    #[test]
    fn staves_of_two_sizes() {
        // Two small staves above two large ones, and a short one of a third size
        let staves = [
            (60, 600, 11),
            (150, 600, 11),
            (260, 600, 20),
            (400, 600, 20),
            (540, 150, 32),
        ];
        let sizes = |staves: &[(usize, usize, usize)]| {
            let on_line = |&(top, right, s): &(usize, usize, usize), x: usize, y: usize| {
                (20..right).contains(&x) && (top..=top + 4 * s + 1).contains(&y) && (y - top) % s < 2
            };
            let page = BinaryImage::from_fn(640, 720, |x, y| staves.iter().any(|s| on_line(s, x, y)));
            let found = detect_staves(&page);
            found
                .iter()
                .map(|s| s.spacing_at(300.0).round() as usize)
                .collect::<Vec<_>>()
        };
        assert_eq!(sizes(&staves), [11, 11, 20, 20]);
        assert_eq!(sizes(&staves[1..3]), [11, 20]);
    }

    #[test]
    fn dotted_edges_of_a_copy_are_no_staves() {
        let real = |y: usize| y >= 200 && (y - 200) % 11 < 2 && (y - 200) / 11 < LINES;
        // Lines with many dots between them
        let dots = |x: usize, y: usize| y % 7 < 2 || !(x + 2 * y).is_multiple_of(3);
        let page = |edges: bool| {
            BinaryImage::from_fn(800, 400, |x, y| {
                real(y) || edges && !(120..320).contains(&y) && dots(x, y)
            })
        };
        for edges in [false, true] {
            let found: Vec<f32> = detect_staves(&page(edges)).iter().map(|s| s.center_y(400.0)).collect();
            assert!(found.len() == 1 && (found[0] - 223.0).abs() < 1.0, "{found:?}");
        }
    }

    #[test]
    fn staff_ends_at_the_gray_edge_of_a_copy() {
        // Dots without any order
        let dot = |x: usize, y: usize, share: usize| (x * 7919 + y * 104_729 + x * y * 31) % 101 < share;
        let ends = |left: usize, share: usize, brace: bool| {
            let page = BinaryImage::from_fn(1000, 450, |x, y| {
                let (inside, second) = (y >= 50 && (y - 50) % 100 < 50, (125..225).contains(&y));
                let line = inside && (y - 50) % 100 % 12 < 2 && (x >= left || !second);
                let edge = second && x < left && dot(x / 2, y / 2, share);
                let brace = brace && second && inside && (left..left + 10).contains(&x);
                x < 950 && (line || edge || brace)
            });
            let staves = detect_staves(&page);
            assert_eq!(staves.len(), 4);
            (staves[1].x0.round(), staves[1].x1.round())
        };
        for (left, share) in [(90, 50), (90, 65), (250, 50)] {
            let (x0, x1) = ends(left, share, false);
            assert!((x0 - left as f32).abs() <= 6.0 && x1 == 950.0, "{x0} {x1}");
        }
        // Without an edge, neither the lines nor a thick bracket are cut.
        assert_eq!(ends(90, 0, false), (90.0, 950.0));
        assert_eq!(ends(90, 0, true), (90.0, 950.0));
    }

    #[test]
    fn ends_of_staves_of_the_next_page() {
        let starts = |left: usize, from: usize| {
            let on_line = |x: usize, y: usize| {
                let inside = (left..left + 120).contains(&x) || (from..980).contains(&x);
                inside && y >= 60 && (y - 60) % 90 < 46 && (y - 60) % 90 % 11 < 2
            };
            let found = detect_staves(&BinaryImage::from_fn(1000, 400, on_line));
            found.iter().filter(|s| s.x0 < from as f32 - 20.0).count()
        };
        // At the edge, inside the page, right before the staff
        assert_eq!([starts(10, 300), starts(90, 300), starts(10, 160)], [0, 4, 4]);
    }

    #[test]
    fn four_lines_are_not_a_staff() {
        let img = BinaryImage::from_fn(500, 200, |_, y| (50..98).contains(&y) && (y - 50) % 12 < 2);
        assert!(detect_staves(&img).is_empty());
    }

    #[test]
    fn staves_of_two_sizes_are_on_the_same_page() {
        // The small staves of the soloists above those of the piano: first line and distance of the lines
        let staves: Vec<(usize, usize)> = (0..3)
            .flat_map(|i| [(60, 11), (170, 11), (300, 20), (480, 20)].map(|(y, s)| (y + 640 * i, s)))
            .collect();
        let is_line = |y: usize| {
            staves
                .iter()
                .any(|&(top, s)| y >= top && y < top + 4 * s + 2 && (y - top) % s < 2)
        };
        let page = BinaryImage::from_fn(1400, 1960, |x, y| (100..1300).contains(&x) && is_line(y));
        let found: Vec<f32> = detect_staves_of_photo(&page)
            .iter()
            .map(|s| s.spacing_at(700.0).round())
            .collect();
        assert_eq!(found, staves.iter().map(|&(_, s)| s as f32).collect::<Vec<_>>());
    }
}

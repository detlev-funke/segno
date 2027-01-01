//! Views of a straightened staff, the basis for symbol recognition.

use crate::binarize::{BinaryImage, INK_LEVEL};
use crate::components::Components;
use crate::dewarp::{DewarpOptions, StaffImage, dewarp};
use crate::heads::{COARSE, head_size};
use crate::staff::{LINES, Staff};
use crate::verticals::Verticals;
use image::GrayImage;
use std::ops::Range;
use std::sync::OnceLock;

/// Straightened staff. All dimensions are relative to [`CleanStaff::spacing`].
#[derive(Clone)]
pub struct CleanStaff {
    pub staff: Staff,
    pub geometry: StaffImage,
    /// Ink without staff lines.
    pub ink: BinaryImage,
    pub spacing: f32,
    /// Ink coverage in shades of gray, staff lines included.
    pub cover: Cover,
    /// Like `cover`, with small holes filled, but without [`Cover::total`] and [`Cover::mean_in`].
    pub cover_solid: Cover,
    /// How much closer to the staff than usual its ledger lines are, compared with the staff spacing.
    pub ledger_offset: f32,
    /// Apparent thickness of the staff lines at a coverage of 0.3 and 0.45. Blur widens stems and barlines just as much.
    pub line_widths: [f32; 2],
    /// Size of the noteheads compared with the usual one, the same on the whole page.
    pub head_size: f32,
    /// The notes of the page are written by hand.
    pub written: bool,
    /// What [`crate::components`] found in `cover`
    pub(crate) components: Components,
    /// Width of the dark horizontal run at each pixel of `cover`, when it is needed first
    pub(crate) runs: OnceLock<Vec<u16>>,
}

impl CleanStaff {
    /// The same with fewer hidden rows: the edges of a staff line are as gray as beside it nearly everywhere, so that
    /// other ink shows on them. Not for lines that are too uneven.
    pub(crate) fn beside_lines(&self) -> Option<Self> {
        /// Darkest edge, and how much darker it can be in a quarter of the columns
        const DARKEST: f32 = 0.55;
        const UNEVEN: f32 = 0.15;
        /// Half the width of the part of a line that tells how gray it is, in staff spacings
        const NEAR: f32 = 4.0;
        let (w, h, s) = (self.cover.width, self.cover.height, self.spacing);
        let mut known = self.cover.known.clone();
        let mut gray: Vec<Option<Vec<f32>>> = vec![None; h];
        let share = |values: &mut Vec<f32>, k: f32| {
            values.sort_by(f32::total_cmp);
            values.get((k * values.len() as f32) as usize).copied().unwrap_or(1.0)
        };
        let (top, bottom) = (self.geometry.line_y(0) - 0.5 * s, self.geometry.line_y(4) + 0.5 * s);
        for y in (0..h).filter(|&y| !self.cover.known[y] && (top..bottom).contains(&(y as f32))) {
            let mut row: Vec<f32> = (0..w).map(|x| self.cover.at(x, y)).collect();
            let middle = share(&mut row, 0.5);
            if middle > DARKEST || share(&mut row, 0.75) - middle > UNEVEN {
                continue;
            }
            let step = s as usize;
            let near = |k: usize| {
                let from = (k * step).saturating_sub((NEAR * s) as usize);
                let mut part: Vec<f32> = (from..((k * step) + (NEAR * s) as usize).min(w))
                    .map(|x| self.cover.at(x, y))
                    .collect();
                share(&mut part, 0.5).min(middle + UNEVEN)
            };
            let parts: Vec<f32> = (0..=w / step + 1).map(near).collect();
            gray[y] = Some(
                (0..w)
                    .map(|x| {
                        let t = x as f32 / step as f32;
                        let k = t as usize;
                        parts[k] + (parts[k + 1] - parts[k]) * (t - k as f32)
                    })
                    .collect(),
            );
            known[y] = true;
        }
        let value = |cover: &Cover, x: usize, y: usize| match &gray[y] {
            Some(g) => ((cover.at(x, y) - g[x]) / (1.0 - g[x])).max(0.0),
            None => cover.at(x, y),
        };
        gray.iter().any(Option::is_some).then(|| Self {
            staff: self.staff.clone(),
            geometry: self.geometry.clone(),
            ink: self.ink.clone(),
            cover: Cover::new(w, h, known.clone(), |x, y| value(&self.cover, x, y)),
            cover_solid: Cover::without_area(w, h, known, |x, y| value(&self.cover_solid, x, y)),
            components: self.components.clone(),
            runs: OnceLock::new(),
            ..*self
        })
    }

    /// The same without the ink in some areas: left, top, right and bottom edge each.
    pub(crate) fn without(&self, areas: &[[f32; 4]]) -> Self {
        let (w, h) = (self.cover.width, self.cover.height);
        let mut white = vec![false; w * h];
        for a in areas {
            // The pixels whose center is inside
            let inside = |from: f32, to: f32, size: usize| {
                let near = (from.max(0.0) as usize).min(size)..(to.max(0.0) as usize).saturating_add(1).min(size);
                near.filter(move |i| (from..to).contains(&(*i as f32 + 0.5)))
            };
            for y in inside(a[1], a[3], h) {
                inside(a[0], a[2], w).for_each(|x| white[y * w + x] = true);
            }
        }
        let value = |cover: &Cover, x: usize, y: usize| if white[y * w + x] { 0.0 } else { cover.at(x, y) };
        let known = &self.cover.known;
        Self {
            staff: self.staff.clone(),
            geometry: self.geometry.clone(),
            ink: BinaryImage::from_fn(w, h, |x, y| self.ink.get(x, y) && !white[y * w + x]),
            cover: Cover::new(w, h, known.clone(), |x, y| value(&self.cover, x, y)),
            cover_solid: Cover::without_area(w, h, known.clone(), |x, y| value(&self.cover_solid, x, y)),
            components: Components::default(),
            runs: OnceLock::new(),
            ..*self
        }
    }
}

/// Share of ink per pixel (0 = paper, 1 = full ink), queried by horizontal spans.
///
/// Rows at the height of staff and ledger lines count as unknown: it is always dark there, whether or not a
/// symbol lies on top.
#[derive(Clone)]
pub struct Cover {
    width: usize,
    height: usize,
    /// `width + 1` cumulative values per row.
    sums: Vec<f32>,
    /// Sum of all known rows above and pixels to the left, `width + 1` per row. Takes twice the memory of `sums`.
    area: Vec<f64>,
    known: Vec<bool>,
}

/// Horizontal span relative to a reference point, `x1` exclusive.
#[derive(Clone, Copy, Debug)]
pub struct Span {
    pub dy: i32,
    pub x0: i32,
    pub x1: i32,
}

impl Cover {
    fn new(width: usize, height: usize, known: Vec<bool>, value: impl Fn(usize, usize) -> f32) -> Self {
        let mut cover = Self::without_area(width, height, known, value);
        let sums = &cover.sums;
        let mut area = vec![0.0f64; (width + 1) * (height + 1)];
        for (y, &known) in cover.known.iter().enumerate() {
            let row = y * (width + 1);
            let (above, below) = area[row..].split_at_mut(width + 1);
            for ((below, above), &sum) in below.iter_mut().zip(above).zip(&sums[row..]) {
                *below = *above + if known { sum as f64 } else { 0.0 };
            }
        }
        cover.area = area;
        cover
    }

    /// Not for [`Self::total`].
    fn without_area(width: usize, height: usize, known: Vec<bool>, value: impl Fn(usize, usize) -> f32) -> Self {
        let mut sums = Vec::with_capacity((width + 1) * height);
        for y in 0..height {
            let mut sum = 0.0;
            sums.push(0.0);
            for x in 0..width {
                sum += value(x, y);
                sums.push(sum);
            }
        }
        Self {
            width,
            height,
            sums,
            area: Vec::new(),
            known,
        }
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    /// `false` at the height of staff and ledger lines, and outside the image, where nothing can be seen.
    pub fn known(&self, y: usize) -> bool {
        self.known.get(y).is_some_and(|&known| known)
    }

    pub fn at(&self, x: usize, y: usize) -> f32 {
        let row = y * (self.width + 1);
        self.sums[row + x + 1] - self.sums[row + x]
    }

    /// The coverage of several pixels of a row, `step` columns apart
    pub(crate) fn at_each<const N: usize>(&self, x: usize, step: usize, y: usize) -> [f32; N] {
        let start = y * (self.width + 1) + x;
        let row = &self.sums[start..start + (N - 1) * step + 2];
        std::array::from_fn(|k| row[k * step + 1] - row[k * step])
    }

    /// Is there a thin, vertical stroke at this pixel? `limit`: coverage that is enough by itself. Pale strokes have
    /// to be darker than both sides instead.
    pub fn stroke(&self, x: usize, y: usize, limit: f32, reach: usize) -> bool {
        const MIN_CONTRAST: f32 = 0.16;
        let c = self.at(x, y);
        c >= limit
            || (c >= MIN_CONTRAST && x >= reach && x + reach < self.width && {
                c - self.at(x - reach, y).max(self.at(x + reach, y)) >= MIN_CONTRAST
            })
    }

    /// Mean coverage over the known rows; outside the image is paper.
    pub fn mean(&self, x: f32, y: f32, spans: &[Span]) -> f32 {
        self.sums::<1>(floor(x), floor(y), spans, |y| self.known[y])[0]
    }

    /// The same at neighboring columns from `x` on, which takes hardly longer than a single one.
    pub fn means<const N: usize>(&self, x: i32, y: i32, spans: &[Span]) -> [f32; N] {
        self.sums(x, y, spans, |y| self.known[y])
    }

    /// Mean coverage including the rows at line height; outside the image is paper.
    pub fn mean_all(&self, x: i32, y: i32, spans: &[Span]) -> f32 {
        self.sums::<1>(x, y, spans, |_| true)[0]
    }

    /// The same at neighboring columns from `x` on.
    pub fn means_all<const N: usize>(&self, x: i32, y: i32, spans: &[Span]) -> [f32; N] {
        self.sums(x, y, spans, |_| true)
    }

    /// Mean coverage of the known rows in a rectangle, ends exclusive; 0 if there are none.
    pub fn mean_in(&self, x: Range<i32>, y: Range<i32>) -> f32 {
        let known = |y: &i32| (0..self.height as i32).contains(y) && self.known(*y as usize);
        let pixels = y.clone().filter(known).count() as i32 * (x.end - x.start);
        if pixels > 0 {
            self.total(x, y) / pixels as f32
        } else {
            0.0
        }
    }

    /// Total coverage of the known rows in a rectangle, ends exclusive.
    pub fn total(&self, x: Range<i32>, y: Range<i32>) -> f32 {
        let column = |x: i32| x.clamp(0, self.width as i32) as usize;
        let row = |y: i32| y.clamp(0, self.height as i32) as usize * (self.width + 1);
        let (x0, x1, y0, y1) = (column(x.start), column(x.end), row(y.start), row(y.end));
        (self.area[y1 + x1] - self.area[y0 + x1] - self.area[y1 + x0] + self.area[y0 + x0]) as f32
    }

    #[inline]
    fn sums<const N: usize>(&self, x: i32, y: i32, spans: &[Span], counts: impl Fn(usize) -> bool) -> [f32; N] {
        let (mut sums, mut n) = ([0.0; N], 0);
        let (w, h) = (self.width as i32, self.height as i32);
        for s in spans {
            let y = y + s.dy;
            if y < 0 || y >= h {
                n += s.x1 - s.x0;
                continue;
            }
            if !counts(y as usize) {
                continue;
            }
            n += s.x1 - s.x0;
            let start = y as usize * (self.width + 1);
            let row = &self.sums[start..=start + self.width];
            let (from, to) = (x + s.x0, x + s.x1);
            if from >= 0 && to + (N as i32) <= w + 1 {
                let (from, to) = (&row[from as usize..][..N], &row[to as usize..][..N]);
                for ((sum, to), from) in sums.iter_mut().zip(to).zip(from) {
                    *sum += to - from;
                }
            } else {
                for (sum, i) in sums.iter_mut().zip(0..) {
                    *sum += row[(to + i).clamp(0, w) as usize] - row[(from + i).clamp(0, w) as usize];
                }
            }
        }
        if n == 0 {
            [0.0; N]
        } else {
            sums.map(|sum| sum / n as f32)
        }
    }
}

/// Rounds down; `f32::floor` is a slow library call on some targets.
#[inline]
pub(crate) fn floor(v: f32) -> i32 {
    v as i32 - (v < v as i32 as f32) as i32
}

/// Rows of pixels of an area around the origin, described by `contains`.
pub fn spans(reach: i32, contains: impl Fn(f32, f32) -> bool) -> Vec<Span> {
    let mut out = Vec::new();
    for dy in -reach..=reach {
        let mut start = None;
        for dx in -reach..=reach + 1 {
            let on = dx <= reach && contains(dx as f32, dy as f32);
            match (on, start) {
                (true, None) => start = Some(dx),
                (false, Some(x0)) => {
                    out.push(Span { dy, x0, x1: dx });
                    start = None;
                }
                _ => {}
            }
        }
    }
    out
}

/// Straightens all staves of a page. `level`: leveled gray image, see [`crate::binarize::level`].
pub fn clean_staves(level: &GrayImage, staves: &[Staff]) -> Vec<CleanStaff> {
    let verticals = Verticals::estimate(&BinaryImage::from_level(level), staves);
    let mut views: Vec<CleanStaff> = staves.iter().map(|s| CleanStaff::new(level, s, &verticals)).collect();
    for group in of_same_size(&views) {
        for (&i, offset) in group.iter().zip(ledgers(group.iter().map(|&i| &views[i]))) {
            if offset > 0.0 {
                views[i].move_ledgers(offset);
            }
        }
    }
    let (head_size, written) = head_size(&views);
    for view in &mut views {
        view.head_size = head_size;
        view.written = written;
    }
    views
}

/// The staves in groups of about the same size, in most cases a single one.
pub(crate) fn of_same_size(views: &[CleanStaff]) -> Vec<Vec<usize>> {
    const DIFFERENT: f32 = 1.25;
    let size = |i: usize| views[i].staff.spacing_at(views[i].staff.x0);
    let mut order: Vec<usize> = (0..views.len()).collect();
    order.sort_by(|&a, &b| size(a).total_cmp(&size(b)));
    let groups = order.chunk_by(|&a, &b| size(b) < DIFFERENT * size(a));
    let sorted = groups.map(|g| {
        let mut group = g.to_vec();
        group.sort_unstable();
        group
    });
    sorted.collect()
}

/// Space above and below a staff with notes on many ledger lines, in staff spacings
pub(crate) const TALLER: f32 = 8.0;

impl CleanStaff {
    /// Photo in which everything is blurred.
    pub(crate) fn is_small(&self) -> bool {
        const SMALL: f32 = 12.0;
        self.staff.spacing_at((self.staff.x0 + self.staff.x1) / 2.0) < SMALL
    }

    /// Small photo, where thin lines are often broken.
    pub(crate) fn is_coarse(&self) -> bool {
        self.staff.spacing_at((self.staff.x0 + self.staff.x1) / 2.0) < COARSE
    }

    /// `level`: leveled gray image of the page, see [`crate::binarize::level`].
    pub fn new(level: &GrayImage, staff: &Staff, verticals: &Verticals) -> Self {
        Self::with_options(level, staff, verticals, &DewarpOptions::default())
    }

    /// The same staff with more space above and below, in staff spacings.
    pub(crate) fn taller(&self, level: &GrayImage, margin_y: f32) -> Self {
        let options = DewarpOptions {
            margin_y,
            ..DewarpOptions::default()
        };
        let mut out = Self {
            head_size: self.head_size,
            written: self.written,
            ..Self::with_options(level, &self.staff, &self.geometry.verticals, &options)
        };
        if self.ledger_offset > 0.0 {
            out.move_ledgers(self.ledger_offset);
        }
        out
    }

    fn with_options(level: &GrayImage, staff: &Staff, verticals: &Verticals, options: &DewarpOptions) -> Self {
        let mut geometry = dewarp(level, staff, verticals, options);
        let unchanged = sharpen(&mut geometry);
        let raw = BinaryImage::from_level(&geometry.image);
        let (w, h) = (raw.width(), raw.height());
        let spacing = geometry.spacing;
        let mid = (staff.x0 + staff.x1) / 2.0;
        let thickness = staff.thickness * spacing / staff.spacing_at(mid);
        let gray = unchanged.unwrap_or_else(|| coverage(&geometry.image, spacing));
        // Fill holes first: the thin edge of half noteheads often coincides with a staff line and would
        // disappear along with it. Pale edges count here too, otherwise the hole would leak.
        let closed = BinaryImage::from_fn(w, h, |x, y| raw.get(x, y) || gray[y * w + x] >= 0.3);
        let (a, b) = (fill_holes(&raw, spacing), fill_holes(&closed, spacing));
        let filled = BinaryImage::from_fn(w, h, |x, y| a.get(x, y) || (b.get(x, y) && !closed.get(x, y)));
        let line_y = |k: usize| geometry.line_y(if staff.single { LINES / 2 } else { k });
        let solid = remove_lines(&filled, std::array::from_fn(line_y), thickness, spacing);
        let ink = BinaryImage::from_fn(w, h, |x, y| solid.get(x, y) && raw.get(x, y));
        let known = known_rows(staff, &geometry, 0.0);
        let cover = Cover::new(w, h, known.clone(), |x, y| gray[y * w + x]);
        let cover_solid = Cover::without_area(w, h, known, |x, y| {
            if filled.get(x, y) && !raw.get(x, y) {
                1.0
            } else {
                gray[y * w + x]
            }
        });
        let line_widths = [0.3, 0.45].map(|limit| line_width(&cover, line_y, limit));
        Self {
            line_widths,
            staff: staff.clone(),
            geometry,
            ink,
            spacing,
            cover,
            cover_solid,
            ledger_offset: 0.0,
            head_size: 1.0,
            written: false,
            components: Components::default(),
            runs: OnceLock::new(),
        }
    }

    /// Height of a step (half staff spacings above the middle line) in the normalized image.
    pub fn step_y(&self, step: i32) -> f32 {
        let outside = (step.abs() - LINES as i32 + 1).max(0) as f32 / 2.0;
        let closer = step.signum() as f32 * moved_by(self.ledger_offset, outside);
        self.geometry.line_y(LINES / 2) - (step as f32 / 2.0 - closer) * self.spacing
    }

    fn move_ledgers(&mut self, offset: f32) {
        self.ledger_offset = offset;
        let known = known_rows(&self.staff, &self.geometry, offset);
        let (w, h) = (self.cover.width, self.cover.height);
        self.cover = Cover::new(w, h, known.clone(), |x, y| self.cover.at(x, y));
        self.cover_solid = Cover::without_area(w, h, known, |x, y| self.cover_solid.at(x, y));
    }
}

/// Rows between the lines. Outside the staff too: there can be ledger lines.
fn known_rows(staff: &Staff, geometry: &StaffImage, ledger_offset: f32) -> Vec<bool> {
    let spacing = geometry.spacing;
    let thickness = staff.thickness * spacing / staff.spacing_at((staff.x0 + staff.x1) / 2.0);
    let half = thickness / 2.0 + 0.06 * spacing;
    let last = LINES as f32 - 1.0;
    let known = |y: usize| {
        let t = (y as f32 + 0.5 - geometry.line_y(0)) / spacing;
        let outside = (-t).max(t - last);
        if staff.single {
            return (t - last / 2.0).abs() * spacing > half;
        }
        if ledger_offset == 0.0 || outside * spacing <= half {
            return (t - t.round()).abs() * spacing > half;
        }
        let next = outside.ceil();
        let mut lines = [next, next + 1.0].into_iter().map(|n| n - moved_by(ledger_offset, n));
        lines.all(|line| (outside - line).abs() * spacing > half)
    };
    (0..geometry.image.height() as usize).map(known).collect()
}

/// How much closer something is that should be so many staff spacings away from the staff. Only the first two ledger lines
/// have the whole offset.
fn moved_by(ledger_offset: f32, outside: f32) -> f32 {
    ledger_offset * outside.min(1.0) * (1.0 - (outside - 2.0).clamp(0.0, 1.0) / 2.0)
}

/// In some prints, the ledger lines are closer to the staff than its lines are to each other. How much in each of these staves,
/// or 0 if they are where they should be, or if there are only a few.
fn ledgers<'a>(views: impl Iterator<Item = &'a CleanStaff>) -> Vec<f32> {
    /// Less does no harm.
    const MIN_OFFSET: f32 = 0.15;
    const MIN_LINES: usize = 6;
    /// Enough to use the offset of a single staff instead
    const MIN_OWN: usize = 2;
    const SAME: f32 = 0.08;
    /// Ends of slurs look like ledger lines, too, but are at any height.
    const MIN_SHARE: f32 = 0.45;
    // How many have about the same offset, and which one
    let usual = |all: &[f32]| {
        let same = |offset: f32| all.iter().filter(move |&&o| (o - offset).abs() <= SAME);
        let count = |&&o: &&f32| same(o).count();
        let most = all.iter().max_by_key(count);
        most.map_or((0, 0.0), |o| (count(&o), same(*o).sum::<f32>() / count(&o) as f32))
    };
    let own: Vec<Vec<f32>> = views.map(ledger_offsets).collect();
    let all = own.concat();
    let (count, offset) = usual(&all);
    if count < MIN_LINES || (count as f32) < MIN_SHARE * all.len() as f32 || offset < MIN_OFFSET {
        return vec![0.0; own.len()];
    }
    let of_staff = |own: &Vec<f32>| {
        let near: Vec<f32> = own.iter().copied().filter(|&o| o > 0.0).collect();
        let (count, own) = usual(&near);
        let offset = if count >= MIN_OWN { own } else { offset };
        if offset >= MIN_OFFSET { offset } else { 0.0 }
    };
    own.iter().map(of_staff).collect()
}

/// Offset of each first ledger line of a staff: short, thin, and with nothing above and below its ends.
fn ledger_offsets(view: &CleanStaff) -> Vec<f32> {
    const LENGTH: Range<f32> = 1.6..3.0;
    const MIN_INK: f32 = 0.4;
    /// A flag or a slur can be close to one end.
    const MAX_BESIDE: f32 = 1.3;
    /// Above and below
    const BESIDE: f32 = 0.22;
    const REACH: f32 = 0.4;
    if view.staff.single {
        return Vec::new();
    }
    let (s, cover) = (view.spacing, &view.cover);
    let (w, h) = (cover.width as i32, cover.height as i32);
    let dark = |x: i32, y: i32| (0..h).contains(&y) && cover.at(x as usize, y as usize) >= MIN_INK;
    let mut out = Vec::new();
    for (line, away) in [(0, -1.0), (LINES - 1, 1.0)] {
        let usual = view.geometry.line_y(line) + away * s;
        let mut runs: Vec<(f32, i32, i32, i32)> = Vec::new();
        for d in -(REACH * s) as i32..=(REACH * s) as i32 {
            let y = (usual - away * d as f32).round() as i32;
            let columns: Vec<i32> = (0..w).filter(|&x| dark(x, y)).collect();
            for run in columns.chunk_by(|a, b| b - a <= 2) {
                let (x0, x1) = (run[0], run[run.len() - 1] + 1);
                if !LENGTH.contains(&((x1 - x0) as f32 / s)) {
                    continue;
                }
                let end = (0.2 * s) as i32;
                let ink = |x: i32, side: f32| {
                    let y = y + (side * BESIDE * s).round() as i32;
                    (x..x + end).filter(|&x| dark(x, y)).count() as f32 / end as f32
                };
                let beside: f32 = [x0, x1 - end].iter().map(|&x| ink(x, -1.0) + ink(x, 1.0)).sum();
                if beside <= MAX_BESIDE {
                    runs.push((beside, x0, x1, d));
                }
            }
        }
        // Heads that touch each other are as wide, but round. All rows of a line are equally good.
        runs.sort_by(|a, b| a.0.total_cmp(&b.0));
        while let Some(&(beside, x0, x1, _)) = runs.first() {
            let (own, others) = runs.iter().partition(|r| r.1 < x1 && r.2 > x0);
            let own: Vec<(f32, i32, i32, i32)> = own;
            let rows: Vec<f32> = own.iter().filter(|r| r.0 <= beside).map(|r| r.3 as f32 / s).collect();
            out.push(rows.iter().sum::<f32>() / rows.len() as f32);
            runs = others;
        }
    }
    out
}

/// Gray value of solid areas such as filled heads and beams in each section. Some scans show them paler than lines.
fn solid_levels(img: &GrayImage, block: usize, inside: usize) -> Vec<Option<f32>> {
    const MIN_PIXELS: usize = 60;
    const SHARE: f32 = 0.4;
    let (w, h) = (img.width() as usize, img.height() as usize);
    let raw = img.as_raw();
    let dark = |x: usize, y: usize| raw[y * w + x] < INK_LEVEL;
    let mut sections = vec![Vec::new(); w.div_ceil(block)];
    for y in inside..h.saturating_sub(inside) {
        for x in inside..w.saturating_sub(inside) {
            let around = [
                (x, y),
                (x - inside, y),
                (x + inside, y),
                (x, y - inside),
                (x, y + inside),
            ];
            if around.into_iter().all(|(x, y)| dark(x, y)) {
                sections[x / block].push(raw[y * w + x]);
            }
        }
    }
    let level = |mut values: Vec<u8>| {
        values.sort_unstable();
        (values.len() >= MIN_PIXELS).then(|| values[(SHARE * values.len() as f32) as usize] as f32)
    };
    let all = level(sections.concat());
    sections.into_iter().map(|s| level(s).or(all)).collect()
}

/// Converts gray values to ink coverage. The brightness of paper and ink is measured section by section.
pub(crate) fn coverage(img: &GrayImage, spacing: f32) -> Vec<f32> {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let raw = img.as_raw();
    let block = ((15.0 * spacing) as usize).max(1);
    let solid = solid_levels(img, block, (0.22 * spacing) as usize);
    let mut levels = Vec::new();
    for from in (0..w).step_by(block) {
        let mut hist = [0usize; 256];
        for y in 0..h {
            raw[y * w + from..y * w + (from + block).min(w)]
                .iter()
                .for_each(|&v| hist[v as usize] += 1);
        }
        let quantile = |range: std::ops::Range<usize>, q: f32| {
            let total: usize = hist[range.clone()].iter().sum();
            let mut acc = 0;
            range.clone().find(|&v| {
                acc += hist[v];
                acc as f32 >= q * total as f32 && acc > 0
            })
        };
        let paper = quantile(INK_LEVEL as usize..256, 0.5).unwrap_or(255) as f32;
        let ink = quantile(0..INK_LEVEL as usize, 0.25).unwrap_or(0) as f32;
        levels.push((
            paper,
            ink.max(solid.get(levels.len()).copied().flatten().unwrap_or(0.0)),
        ));
    }
    let mut out = vec![0.0; w * h];
    for (out, raw) in out.chunks_exact_mut(w.max(1)).zip(raw.chunks_exact(w.max(1))) {
        for ((out, raw), &(paper, ink)) in out.chunks_mut(block).zip(raw.chunks(block)).zip(&levels) {
            for (o, &v) in out.iter_mut().zip(raw) {
                *o = ((paper - v as f32) / (paper - ink)).clamp(0.0, 1.0);
            }
        }
    }
    out
}

/// Undoes the blur of photos and enlarged scans, as far as the staff lines show it. Returns the [`coverage`] if nothing was
/// changed, which is the usual case.
fn sharpen(staff: &mut StaffImage) -> Option<Vec<f32>> {
    /// Thickness of the lines in clean scans, in staff spacings.
    const SHARP: f32 = 0.24;
    const STRENGTH: f32 = 12.0;
    const MAX_AMOUNT: f32 = 2.0;
    let (w, h) = (staff.image.width() as usize, staff.image.height() as usize);
    let gray = coverage(&staff.image, staff.spacing);
    let cover = Cover::without_area(w, h, vec![true; h], |x, y| gray[y * w + x]);
    let width = line_width(&cover, |k| staff.line_y(k), 0.45) / staff.spacing;
    let amount = (STRENGTH * (width - SHARP)).clamp(0.0, MAX_AMOUNT);
    if amount == 0.0 {
        return Some(gray);
    }
    // Two box filters in each direction come close to a Gaussian.
    let radius = (0.45 * width * staff.spacing).round().max(1.0) as usize;
    let mut soft: Vec<f32> = staff.image.as_raw().iter().map(|&v| v as f32).collect();
    for _ in 0..2 {
        box_filter(&mut soft, w, h, radius);
    }
    for (v, soft) in staff.image.iter_mut().zip(soft) {
        *v = (*v as f32 + amount * (*v as f32 - soft)).clamp(0.0, 255.0) as u8;
    }
    None
}

/// Mean over a square with the given radius.
fn box_filter(values: &mut [f32], w: usize, h: usize, radius: usize) {
    let mut line = |start: usize, step: usize, len: usize| {
        let old: Vec<f32> = (0..len).map(|i| values[start + i * step]).collect();
        let mut sums = Vec::with_capacity(len + 1);
        sums.push(0.0);
        old.iter().for_each(|v| sums.push(sums[sums.len() - 1] + v));
        for i in 0..len {
            let (a, b) = (i.saturating_sub(radius), (i + radius + 1).min(len));
            values[start + i * step] = (sums[b] - sums[a]) / (b - a) as f32;
        }
    };
    (0..h).for_each(|y| line(y * w, 1, w));
    (0..w).for_each(|x| line(x, w, h));
}

/// Usual thickness of the staff lines, up to a share of their darkness.
fn line_width(cover: &Cover, line_y: impl Fn(usize) -> f32, share: f32) -> f32 {
    let mut runs = Vec::new();
    for k in 0..LINES {
        let y = line_y(k) as usize;
        for x in (0..cover.width()).step_by(3) {
            let at = |y: usize| cover.at(x, y);
            let center = (y - 2..=y + 2).max_by(|&a, &b| at(a).total_cmp(&at(b))).unwrap();
            // Fine subdivision between the pixels
            let limit = share * at(center);
            if limit < 0.05 {
                continue;
            }
            let side = |step: i32| {
                let (mut y, mut n) = (center as i32, 0.0);
                loop {
                    let next = y + step;
                    if next < 0 || next as usize >= cover.height() {
                        return n;
                    }
                    let (here, there) = (at(y as usize), at(next as usize));
                    if there < limit {
                        return n + (here - limit) / (here - there);
                    }
                    (y, n) = (next, n + 1.0);
                }
            };
            runs.push(side(-1) + side(1));
        }
    }
    runs.sort_unstable_by(f32::total_cmp);
    // Symbols on the lines only make them thicker.
    runs.get(runs.len() * 2 / 5).copied().unwrap_or(0.0)
}

/// Deletes only short vertical runs at line height; symbols crossing a line stay intact.
fn remove_lines(img: &BinaryImage, lines: [f32; LINES], thickness: f32, spacing: f32) -> BinaryImage {
    let max_run = (1.6 * thickness + 1.0).round() as usize;
    let reach = 0.15 * spacing + thickness / 2.0;
    let mut out = img.clone();
    for x in 0..img.width() {
        let mut y = 0;
        while y < img.height() {
            if !img.get(x, y) {
                y += 1;
                continue;
            }
            let start = y;
            while y < img.height() && img.get(x, y) {
                y += 1;
            }
            let center = (start + y) as f32 / 2.0;
            if y - start <= max_run && lines.iter().any(|l| (l - center).abs() <= reach) {
                (start..y).for_each(|y| out.set(x, y, false));
            }
        }
    }
    out
}

/// Fills white, completely enclosed areas with the size and shape of a notehead hole. Cells between two staff
/// lines and two strokes are just as small, but rectangular; they stay open.
fn fill_holes(img: &BinaryImage, spacing: f32) -> BinaryImage {
    let fits = |w: usize, h: usize| {
        let (w, h) = (w as f32 / spacing, h as f32 / spacing);
        (w < 1.25 && h <= 0.8) || (w < 0.7 && h < 1.0)
    };
    let (w, h) = (img.width(), img.height());
    let mut out = img.clone();
    // With a border of ink, so that the edges need no checks.
    let stride = w + 2;
    let mut free = vec![false; stride * (h + 2)];
    for y in 0..h {
        for (free, x) in free[(y + 1) * stride + 1..].iter_mut().zip(0..w) {
            *free = !img.get(x, y);
        }
    }
    // More pixels than in the box of any hole
    let too_large = (1.25 * spacing * spacing) as usize + 1;
    let mut stack = Vec::new();
    let mut area = Vec::new();
    for start in 0..free.len() {
        if !free[start] {
            continue;
        }
        area.clear();
        stack.push(start);
        free[start] = false;
        while let Some(i) = stack.pop() {
            if area.len() <= too_large {
                area.push(i);
            }
            for j in [i - 1, i + 1, i - stride, i + stride] {
                if free[j] {
                    free[j] = false;
                    stack.push(j);
                }
            }
        }
        if area.len() > too_large {
            continue;
        }
        let (mut x0, mut x1, mut y0, mut y1) = (w, 0, h, 0);
        for i in &mut area {
            let (x, y) = (*i % stride - 1, *i / stride - 1);
            (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y));
            *i = y * w + x;
        }
        let inside = x0 > 0 && y0 > 0 && x1 + 1 < w && y1 + 1 < h;
        let (hole_w, hole_h) = (x1.saturating_sub(x0) + 1, y1.saturating_sub(y0) + 1);
        // Cells between staff lines reach from line to line; shallower holes certainly belong to a symbol.
        let round = (hole_h as f32) < 0.6 * spacing || {
            let has = |fx: f32, fy: f32| {
                let at = |from: usize, n: usize, f: f32| from + ((n - 1) as f32 * f).round() as usize;
                let i = at(y0, hole_h, fy) * w + at(x0, hole_w, fx);
                area.contains(&i)
            };
            // Ovals leave at least one corner free on each side, cells between strokes do not.
            let square = |fx: f32| has(fx, 0.05) && has(fx, 0.95);
            inside && fits(hole_w, hole_h) && !square(0.05) && !square(0.95)
        };
        if inside && round && fits(hole_w, hole_h) {
            area.iter().for_each(|&i| out.set(i % w, i / w, true));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::{Drawing, SPACING};

    #[test]
    fn nothing_is_known_outside_the_image() {
        let cover = Cover::new(2, 2, vec![true, false], |_, _| 1.0);
        assert_eq!([0, 1, 2, 3].map(|y| cover.known(y)), [true, false, false, false]);
    }

    #[test]
    fn other_ink_shows_on_the_edge_of_a_staff_line() {
        let mut page = Drawing::staff();
        let y = page.y(0) - 3.0;
        page.line((500.0, y), (540.0, y), 3.0);
        let views = page.views_with(0.93 * SPACING);
        let (old, new) = (&views[0], views[0].beside_lines().unwrap());
        let line = old.geometry.line_y(2);
        let at = |x: f32| old.geometry.from_page(x * 0.93, page.y(0) * 0.93).0 as usize;
        let rows = |v: &CleanStaff| {
            let near = |y: &usize| (*y as f32 - line).abs() < 0.3 * v.spacing;
            (0..v.cover.height())
                .filter(near)
                .filter(|&y| v.cover.known(y))
                .collect::<Vec<_>>()
        };
        let (before, after) = (rows(old), rows(&new));
        let more: Vec<usize> = after.into_iter().filter(|y| !before.contains(y)).collect();
        assert!(!more.is_empty());
        let darkest = |x: f32| more.iter().map(|&y| new.cover.at(at(x), y)).fold(0.0, f32::max);
        assert!(darkest(520.0) > 0.5, "{}", darkest(520.0));
        assert!(darkest(450.0) < 0.2 && darkest(700.0) < 0.2);
        // The middle of the line stays hidden.
        assert!(!new.cover.known(line as usize));
    }

    #[test]
    fn line_removal_keeps_crossing_symbols() {
        // A line at y = 20..22 and a vertical stroke at x = 10.
        let img = BinaryImage::from_fn(30, 40, |x, y| (20..22).contains(&y) || x == 10);
        let out = remove_lines(&img, [21.0, 100.0, 100.0, 100.0, 100.0], 2.0, 20.0);
        assert!((0..40).all(|y| out.get(10, y)));
        assert!((0..30).filter(|&x| x != 10).all(|x| !out.get(x, 20)));
    }

    #[test]
    fn staves_are_compared_with_those_of_their_size() {
        let page = Drawing::staff();
        let views = [page.views(), page.small_views(), page.views()].concat();
        assert_eq!(of_same_size(&views), [vec![1], vec![0, 2]]);
        assert_eq!(of_same_size(&views[..1]), [[0]]);
    }

    #[test]
    fn ledger_lines_close_to_the_staff() {
        let view = |closer: f32| {
            let mut page = Drawing::staff();
            for (k, step) in [6, 6, 8, 8, 6, 8, 6, 8].into_iter().enumerate() {
                let (x, down) = (300.0 + 100.0 * k as f32, closer * SPACING);
                page.blot(x, page.y(step) + down);
                for line in (6..=step).step_by(2) {
                    let y = page.y(line) + down;
                    page.line((x - 1.1 * SPACING, y), (x + 1.1 * SPACING, y), 2.0);
                }
            }
            page.views().remove(0)
        };
        let usual = view(0.0);
        assert_eq!(usual.ledger_offset, 0.0);
        let close = view(0.25);
        assert!((close.ledger_offset - 0.25).abs() < 0.06, "{}", close.ledger_offset);
        let moved = |step: i32| (close.step_y(step) - usual.step_y(step)) / SPACING;
        assert_eq!([moved(4), moved(-4)], [0.0, 0.0]);
        assert!(
            [6, 8]
                .iter()
                .all(|&step| (moved(step) - close.ledger_offset).abs() < 0.01)
        );
        assert!((moved(-6) + close.ledger_offset).abs() < 0.01);
        // The staff lines and the ledger lines are not known, but the rows between them are.
        let known = |step: i32| close.cover.known(close.step_y(step) as usize);
        assert!([4, 6, 8].iter().all(|&step| !known(step)) && known(7));
    }

    #[test]
    fn only_small_closed_holes_are_filled() {
        // Oval ring, small rectangular frame, large ring
        let oval = |x: usize, y: usize, cx: f32, r: f32| {
            let d = (x as f32 - cx).hypot(y as f32 - 20.0);
            (r..r + 2.0).contains(&d)
        };
        let frame = |x: usize, y: usize| {
            (30..=40).contains(&x) && (13..=26).contains(&y) && (x == 30 || x == 40 || y == 13 || y == 26)
        };
        let img = BinaryImage::from_fn(90, 40, |x, y| {
            oval(x, y, 12.0, 5.0) || frame(x, y) || oval(x, y, 65.0, 14.0)
        });
        let out = fill_holes(&img, 16.0);
        assert!(out.get(12, 20));
        assert!(!out.get(35, 20) && !out.get(65, 20) && !out.get(1, 1));
    }
}

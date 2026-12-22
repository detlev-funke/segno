//! Views of a straightened staff, the basis for symbol recognition.

use crate::binarize::{BinaryImage, INK_LEVEL};
use crate::dewarp::{DewarpOptions, StaffImage, dewarp};
use crate::staff::{LINES, Staff};
use crate::verticals::Verticals;
use image::GrayImage;

/// Straightened staff. All dimensions are relative to [`CleanStaff::spacing`].
pub struct CleanStaff {
    pub staff: Staff,
    pub geometry: StaffImage,
    /// Ink without staff lines.
    pub ink: BinaryImage,
    /// Like `ink`, but with small holes filled: half and whole noteheads become solid blobs.
    pub solid: BinaryImage,
    pub spacing: f32,
    /// Ink coverage in shades of gray, staff lines included.
    pub cover: Cover,
    /// Like `cover`, with small holes filled.
    pub cover_solid: Cover,
}

/// Share of ink per pixel (0 = paper, 1 = full ink), queried by horizontal spans.
///
/// Rows at the height of staff and ledger lines count as unknown: it is always dark there, whether or not a
/// symbol lies on top.
pub struct Cover {
    width: usize,
    height: usize,
    /// `width + 1` cumulative values per row.
    sums: Vec<f32>,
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
            known,
        }
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    /// `false` at the height of staff and ledger lines.
    pub fn known(&self, y: usize) -> bool {
        self.known[y]
    }

    pub fn at(&self, x: usize, y: usize) -> f32 {
        let row = y * (self.width + 1);
        self.sums[row + x + 1] - self.sums[row + x]
    }

    /// Mean coverage over the known rows; outside the image is paper.
    pub fn mean(&self, x: f32, y: f32, spans: &[Span]) -> f32 {
        let (cx, cy) = (x.floor() as i32, y.floor() as i32);
        let (mut sum, mut n) = (0.0, 0);
        for s in spans {
            let y = cy + s.dy;
            if y < 0 || y >= self.height as i32 {
                n += s.x1 - s.x0;
                continue;
            }
            if !self.known[y as usize] {
                continue;
            }
            n += s.x1 - s.x0;
            let at = |x: i32| self.sums[y as usize * (self.width + 1) + x.clamp(0, self.width as i32) as usize];
            sum += at(cx + s.x1) - at(cx + s.x0);
        }
        if n == 0 { 0.0 } else { sum / n as f32 }
    }
}

impl Cover {
    /// Mean coverage including the rows at line height; outside the image is paper.
    pub fn mean_all(&self, x: i32, y: i32, spans: &[Span]) -> f32 {
        let (mut sum, mut n) = (0.0, 0);
        for s in spans {
            n += s.x1 - s.x0;
            let y = y + s.dy;
            if y < 0 || y >= self.height as i32 {
                continue;
            }
            let at = |x: i32| self.sums[y as usize * (self.width + 1) + x.clamp(0, self.width as i32) as usize];
            sum += at(x + s.x1) - at(x + s.x0);
        }
        if n == 0 { 0.0 } else { sum / n as f32 }
    }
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
    staves.iter().map(|s| CleanStaff::new(level, s, &verticals)).collect()
}

impl CleanStaff {
    /// `level`: leveled gray image of the page, see [`crate::binarize::level`].
    pub fn new(level: &GrayImage, staff: &Staff, verticals: &Verticals) -> Self {
        let geometry = dewarp(level, staff, verticals, &DewarpOptions::default());
        let raw = BinaryImage::from_level(&geometry.image);
        let (w, h) = (raw.width(), raw.height());
        let spacing = geometry.spacing;
        let mid = (staff.x0 + staff.x1) / 2.0;
        let thickness = staff.thickness * spacing / staff.spacing_at(mid);
        let gray = coverage(&geometry.image, spacing);
        // Fill holes first: the thin edge of half noteheads often coincides with a staff line and would
        // disappear along with it. Pale edges count here too, otherwise the hole would leak.
        let closed = BinaryImage::from_fn(w, h, |x, y| raw.get(x, y) || gray[y * w + x] >= 0.3);
        let (a, b) = (fill_holes(&raw, spacing), fill_holes(&closed, spacing));
        let filled = BinaryImage::from_fn(w, h, |x, y| a.get(x, y) || (b.get(x, y) && !closed.get(x, y)));
        let solid = remove_lines(&filled, std::array::from_fn(|k| geometry.line_y(k)), thickness, spacing);
        let ink = BinaryImage::from_fn(w, h, |x, y| solid.get(x, y) && raw.get(x, y));
        // Outside the staff too: there can be ledger lines.
        let half = thickness / 2.0 + 0.06 * spacing;
        let known: Vec<bool> = (0..h)
            .map(|y| {
                let t = (y as f32 + 0.5 - geometry.line_y(0)) / spacing;
                (t - t.round()).abs() * spacing > half
            })
            .collect();
        let cover = Cover::new(w, h, known.clone(), |x, y| gray[y * w + x]);
        let cover_solid = Cover::new(w, h, known, |x, y| {
            if filled.get(x, y) && !raw.get(x, y) {
                1.0
            } else {
                gray[y * w + x]
            }
        });
        Self {
            staff: staff.clone(),
            geometry,
            ink,
            solid,
            spacing,
            cover,
            cover_solid,
        }
    }

    /// Height of a step (half staff spacings above the middle line) in the normalized image.
    pub fn step_y(&self, step: i32) -> f32 {
        self.geometry.line_y(LINES / 2) - step as f32 * self.spacing / 2.0
    }
}

/// Converts gray values to ink coverage. The brightness of paper and ink is measured section by section.
fn coverage(img: &GrayImage, spacing: f32) -> Vec<f32> {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let raw = img.as_raw();
    let block = ((15.0 * spacing) as usize).max(1);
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
        levels.push((paper, ink));
    }
    let mut out = vec![0.0; w * h];
    for (i, o) in out.iter_mut().enumerate() {
        let (paper, ink) = levels[(i % w) / block];
        *o = ((paper - raw[i] as f32) / (paper - ink)).clamp(0.0, 1.0);
    }
    out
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
    let mut seen = vec![false; w * h];
    let mut stack = Vec::new();
    let mut area = Vec::new();
    for start in 0..w * h {
        if seen[start] || img.get(start % w, start / w) {
            continue;
        }
        area.clear();
        stack.push(start);
        seen[start] = true;
        let (mut x0, mut x1, mut y0, mut y1) = (w, 0, h, 0);
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            area.push(i);
            (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y));
            let mut visit = |x: usize, y: usize| {
                let j = y * w + x;
                if !seen[j] && !img.get(x, y) {
                    seen[j] = true;
                    stack.push(j);
                }
            };
            if x > 0 {
                visit(x - 1, y);
            }
            if x + 1 < w {
                visit(x + 1, y);
            }
            if y > 0 {
                visit(x, y - 1);
            }
            if y + 1 < h {
                visit(x, y + 1);
            }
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

    #[test]
    fn line_removal_keeps_crossing_symbols() {
        // A line at y = 20..22 and a vertical stroke at x = 10.
        let img = BinaryImage::from_fn(30, 40, |x, y| (20..22).contains(&y) || x == 10);
        let out = remove_lines(&img, [21.0, 100.0, 100.0, 100.0, 100.0], 2.0, 20.0);
        assert!((0..40).all(|y| out.get(10, y)));
        assert!((0..30).filter(|&x| x != 10).all(|x| !out.get(x, 20)));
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

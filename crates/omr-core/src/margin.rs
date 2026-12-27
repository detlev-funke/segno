//! The paper above or below the staves, where brackets, signs and words for repeats are printed.

use crate::letters::Letter;
use crate::staff::LINES;
use crate::symbols::{CleanStaff, coverage};
use crate::systems::System;
use image::GrayImage;

/// Straightened piece of paper beside a staff, as ink coverage.
#[derive(Clone)]
pub(crate) struct Margin {
    pub staff: usize,
    /// Height of its top row in the view of the staff.
    pub top: f32,
    pub width: usize,
    pub height: usize,
    pub ink: Vec<f32>,
    pub spacing: f32,
    /// There is more paper up to the next staff.
    pub is_cut: bool,
}

/// Connected ink: a box with the columns x0..x1 and the rows y0..y1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Blob {
    pub x0: usize,
    pub x1: usize,
    pub y0: usize,
    pub y1: usize,
}

impl Blob {
    pub fn width(&self) -> f32 {
        (self.x1 - self.x0) as f32
    }

    pub fn height(&self) -> f32 {
        (self.y1 - self.y0) as f32
    }

    pub fn with(self, other: Blob) -> Blob {
        Blob {
            x0: self.x0.min(other.x0),
            x1: self.x1.max(other.x1),
            y0: self.y0.min(other.y0),
            y1: self.y1.max(other.y1),
        }
    }
}

/// At least so much ink belongs to a stroke.
pub(crate) const INK: f32 = 0.35;

impl Margin {
    /// Symbols are at most so far from the staff, in staff spacings.
    const REACH: f32 = 14.0;

    /// The paper above a staff, up to the next one.
    pub fn above(level: &GrayImage, views: &[CleanStaff], staff: usize) -> Option<Margin> {
        let (g, s) = (&views[staff].geometry, views[staff].spacing);
        let end = g.line_y(0) - 0.2 * s;
        let bottom = |i: usize| {
            let o = &views[i].staff;
            let y = |x: f32| g.from_page(x, o.y_at((LINES - 1) as f32 / 2.0, x)).1;
            [o.x0, (o.x0 + o.x1) / 2.0, o.x1]
                .map(y)
                .into_iter()
                .fold(f32::MIN, f32::max)
        };
        let from = staff.checked_sub(1).map_or(f32::MIN, bottom) + 0.2 * s;
        let reach = end - Self::REACH * s;
        let edge = Self::edge(&views[staff], 0.0).into_iter().fold(f32::MAX, f32::min);
        let mut margin = Self::between(level, &views[staff], staff, from.max(reach).max(edge), end)?;
        margin.is_cut = from < reach;
        Some(margin)
    }

    /// The paper below a staff, up to the next one.
    pub fn below(level: &GrayImage, views: &[CleanStaff], staff: usize) -> Option<Margin> {
        let (g, s) = (&views[staff].geometry, views[staff].spacing);
        let top = g.line_y(LINES - 1) + 0.2 * s;
        let next = views.get(staff + 1).map_or(f32::MAX, |v| {
            let o = &v.staff;
            let y = |x: f32| g.from_page(x, o.y_at((1 - LINES as i32) as f32 / 2.0, x)).1;
            [o.x0, (o.x0 + o.x1) / 2.0, o.x1]
                .map(y)
                .into_iter()
                .fold(f32::MAX, f32::min)
        });
        let edge = Self::edge(&views[staff], level.height() as f32);
        let edge = edge.into_iter().fold(f32::MIN, f32::max);
        let to = (next - 0.2 * s).min(top + Self::REACH * s).min(edge);
        Self::between(level, &views[staff], staff, top, to)
    }

    /// Height of a row of the page in the view of a staff: at its left end, in the middle and at its right end. Beyond the
    /// edge of the page, there is no paper that could be compared with the ink.
    fn edge(view: &CleanStaff, y: f32) -> [f32; 3] {
        let o = &view.staff;
        [o.x0, (o.x0 + o.x1) / 2.0, o.x1].map(|x| view.geometry.from_page(x, y).1)
    }

    fn between(level: &GrayImage, view: &CleanStaff, staff: usize, top: f32, end: f32) -> Option<Margin> {
        let (g, s) = (&view.geometry, view.spacing);
        if end <= top + s {
            return None;
        }
        let (width, height) = (g.image.width() as usize, (end - top) as usize);
        let image = g.part(level, top, height);
        Some(Margin {
            staff,
            top,
            width,
            height,
            ink: coverage(&image, s),
            spacing: s,
            is_cut: false,
        })
    }

    pub fn at(&self, x: i32, y: i32) -> f32 {
        let inside = (0..self.width as i32).contains(&x) && (0..self.height as i32).contains(&y);
        if inside {
            self.ink[y as usize * self.width + x as usize]
        } else {
            0.0
        }
    }

    /// Place on the page.
    pub fn to_page(&self, views: &[CleanStaff], x: f32, y: f32) -> (f32, f32) {
        views[self.staff].geometry.to_page(x, self.top + y)
    }

    /// All connected ink, sorted from left to right.
    pub fn blobs(&self) -> Vec<Blob> {
        self.blobs_in(Blob {
            x0: 0,
            x1: self.width,
            y0: 0,
            y1: self.height,
        })
    }

    /// The same for the ink in a window, whatever it is connected with outside.
    pub fn blobs_in(&self, window: Blob) -> Vec<Blob> {
        let (w, h) = (self.width, self.height);
        let window = Blob {
            x1: window.x1.min(w),
            y1: window.y1.min(h),
            ..window
        };
        let mut seen = vec![false; w * h];
        let mut out = Vec::new();
        for start in (window.y0..window.y1).flat_map(|y| (window.x0..window.x1).map(move |x| y * w + x)) {
            if seen[start] || self.ink[start] < INK {
                continue;
            }
            seen[start] = true;
            let mut open = vec![start];
            let mut b = Blob {
                x0: w,
                x1: 0,
                y0: h,
                y1: 0,
            };
            while let Some(i) = open.pop() {
                let (x, y) = (i % w, i / w);
                b = b.with(Blob {
                    x0: x,
                    x1: x + 1,
                    y0: y,
                    y1: y + 1,
                });
                for v in y.saturating_sub(1).max(window.y0)..(y + 2).min(window.y1) {
                    for u in x.saturating_sub(1).max(window.x0)..(x + 2).min(window.x1) {
                        let j = v * w + u;
                        if !seen[j] && self.ink[j] >= INK {
                            seen[j] = true;
                            open.push(j);
                        }
                    }
                }
            }
            out.push(b);
        }
        out.sort_by_key(|b| (b.x0, b.y0));
        out
    }

    /// Mean ink in a box
    pub fn mean(&self, b: &Blob) -> f32 {
        let row = |y: usize| -> f32 { self.ink[y * self.width..][b.x0..b.x1].iter().sum() };
        (b.y0..b.y1).map(row).sum::<f32>() / (b.width() * b.height())
    }

    /// The same paper, `k` times smaller.
    pub fn reduced(&self, k: usize) -> Margin {
        let (width, height) = (self.width / k, self.height / k);
        let mean = |i: usize| {
            let rows = (i / width * k..).take(k);
            let row = |y: usize| -> f32 { self.ink[y * self.width + i % width * k..][..k].iter().sum() };
            rows.map(row).sum::<f32>() / (k * k) as f32
        };
        Margin {
            top: self.top / k as f32,
            width,
            height,
            ink: (0..width * height).map(mean).collect(),
            spacing: self.spacing / k as f32,
            ..*self
        }
    }

    /// What is in the box, stretched to the size of a [`Picture`].
    pub fn picture(&self, b: &Blob) -> Picture {
        Picture::new(b.width(), b.height(), |x, y| {
            self.at(b.x0 as i32 + x as i32, b.y0 as i32 + y as i32)
        })
    }
}

/// The paper above all staves, and below the last ones of the systems if it does not belong to the next staff.
#[derive(Clone, Default)]
pub(crate) struct Margins {
    pub above: Vec<Margin>,
    pub below: Vec<Margin>,
}

impl Margins {
    /// `before`: those that were already cut out, perhaps for other systems
    pub fn new(level: &GrayImage, views: &[CleanStaff], systems: &[System], before: Option<Margins>) -> Margins {
        let all = || (0..views.len()).filter_map(|i| Margin::above(level, views, i));
        let (above, mut known) = before.map_or_else(|| (all().collect(), Vec::new()), |b| (b.above, b.below));
        // The next staff is usually so close that all of the paper between them is above it.
        let covers = |i: usize| above.iter().any(|m| m.staff == i + 1 && !m.is_cut);
        let last = systems.iter().map(|s| s.staves.end - 1).filter(|&i| !covers(i));
        let below = last.filter_map(|i| match known.iter().position(|m| m.staff == i) {
            Some(k) => Some(known.swap_remove(k)),
            None => Margin::below(level, views, i),
        });
        Margins {
            below: below.collect(),
            above,
        }
    }
}

/// Small image of a symbol that fills its box.
pub(crate) struct Picture {
    /// Width compared with the height.
    pub ratio: f32,
    /// Mean 0 and sum of squares 1
    values: [f32; PIXELS * PIXELS],
}

const PIXELS: usize = 14;

impl Picture {
    pub fn new(width: f32, height: f32, ink: impl Fn(usize, usize) -> f32) -> Self {
        let mut values = [0.0; PIXELS * PIXELS];
        for (i, value) in values.iter_mut().enumerate() {
            let span = |k: usize, size: f32| (k as f32 * size / PIXELS as f32, (k + 1) as f32 * size / PIXELS as f32);
            let ((x0, x1), (y0, y1)) = (span(i % PIXELS, width), span(i / PIXELS, height));
            let mut sum = 0.0;
            for y in y0 as usize..y1.ceil() as usize {
                let share = y1.min(y as f32 + 1.0) - y0.max(y as f32);
                for x in x0 as usize..x1.ceil() as usize {
                    sum += share * (x1.min(x as f32 + 1.0) - x0.max(x as f32)) * ink(x, y);
                }
            }
            *value = sum / ((x1 - x0) * (y1 - y0));
        }
        let mean = values.iter().sum::<f32>() / values.len() as f32;
        values.iter_mut().for_each(|v| *v -= mean);
        let norm = values.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
        values.iter_mut().for_each(|v| *v /= norm);
        Self {
            ratio: width / height,
            values,
        }
    }

    pub fn of_rows(rows: &[&str]) -> Self {
        let ink = |x: usize, y: usize| (rows[y].as_bytes()[x] == b'#') as u8 as f32;
        Self::new(rows[0].len() as f32, rows.len() as f32, ink)
    }

    /// The pixels of a letter without the empty ones around it.
    pub fn of_letter(letter: &Letter) -> Self {
        let ink = |x: usize, y: usize| letter.ink[y * letter.width + x];
        Self::new(letter.width as f32, letter.height as f32, ink)
    }

    /// 1 for the same shape, about 0 for others.
    pub fn likeness(&self, other: &Picture) -> f32 {
        self.values.iter().zip(&other.values).map(|(a, b)| a * b).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binarize::BinaryImage;
    use crate::drawing::{Drawing, SPACING};
    use crate::staff::detect_staves;
    use crate::symbols::clean_staves;

    /// The first staff of a page can stand close to its edge.
    #[test]
    fn paper_ends_at_the_edge_of_the_page() {
        let page = Drawing::staff();
        let above = 5.0 * SPACING;
        let from = (page.y(4) - above) as u32;
        let mut level = page.level();
        let height = level.height() - 2 * from;
        // The paper is not completely white.
        level.pixels_mut().for_each(|p| p.0[0] = p.0[0].min(248));
        let level = image::imageops::crop_imm(&level, 0, from, level.width(), height).to_image();
        let views = clean_staves(&level, &detect_staves(&BinaryImage::from_level(&level)));
        for m in [Margin::above(&level, &views, 0), Margin::below(&level, &views, 0)] {
            let m = m.unwrap();
            assert!((m.height as f32) < above, "{}", m.height);
            assert!(m.ink.iter().all(|v| *v < 0.1));
        }
    }
}

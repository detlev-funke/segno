//! A staff with a few symbols, drawn for tests.

use crate::accidentals::{self, AccidentalKind};
use crate::glyphs;
use crate::letters::Letter;
use crate::symbols::{CleanStaff, clean_staves};
use crate::{Binarization, BinaryImage, detect_staves, level};
use image::imageops::{FilterType, resize};
use image::{GrayImage, Luma};

pub(crate) const SPACING: f32 = 20.0;
const LEFT: u32 = 40;
const RIGHT: u32 = 1360;
/// Middle of the third line
const MIDDLE: f32 = 301.0;

pub(crate) struct Drawing(GrayImage);

impl Drawing {
    pub fn staff() -> Self {
        let mut page = Self(GrayImage::from_pixel(1400, 600, Luma([255])));
        for k in -2..=2 {
            page.line((LEFT as f32, page.y(2 * k)), (RIGHT as f32, page.y(2 * k)), 2.0);
        }
        page
    }

    pub fn y(&self, step: i32) -> f32 {
        MIDDLE - step as f32 * SPACING / 2.0
    }

    /// Fills everything for which `inside` holds, relative to a center.
    fn fill(&mut self, (x, y): (f32, f32), reach: f32, inside: impl Fn(f32, f32) -> bool) {
        for py in (y - reach) as u32..=(y + reach) as u32 {
            for px in (x - reach) as u32..=(x + reach) as u32 {
                if inside(px as f32 + 0.5 - x, py as f32 + 0.5 - y) {
                    self.0.put_pixel(px, py, Luma([0]));
                }
            }
        }
    }

    pub fn line(&mut self, a: (f32, f32), b: (f32, f32), width: f32) {
        let n = (a.0 - b.0).abs().max((a.1 - b.1).abs()).ceil().max(1.0);
        for i in 0..=n as i32 {
            let t = i as f32 / n;
            let half = width / 2.0;
            let place = (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1));
            self.fill(place, half + 1.0, |dx, dy| dx.abs() <= half && dy.abs() <= half);
        }
    }

    /// Black head at any height
    pub fn blot(&mut self, x: f32, y: f32) {
        self.tilted((x, y), 1.0, 0.0);
    }

    /// Hollow head at any height
    pub fn ring(&mut self, x: f32, y: f32) {
        self.tilted((x, y), 1.0, 0.62);
    }

    /// Black head with its ledger lines
    pub fn head(&mut self, x: f32, step: i32, size: f32) {
        self.oval(x, step, size, 0.0);
    }

    /// Small black head at any height, without ledger lines
    pub fn small_blot(&mut self, x: f32, y: f32, size: f32) {
        self.tilted((x, y), size, 0.0);
    }

    /// Small hollow head at any height
    pub fn small_ring(&mut self, x: f32, y: f32, size: f32) {
        self.tilted((x, y), size, 0.62);
    }

    pub fn hollow_head(&mut self, x: f32, step: i32) {
        self.oval(x, step, 1.0, 0.62);
    }

    /// Black head with a white pore, as in a copy of a copy
    pub fn worn_head(&mut self, x: f32, step: i32) {
        self.oval(x, step, 1.0, 0.15);
    }

    /// Shape like `symbol` in gray
    pub fn pale_symbol(&mut self, shape: (f32, &[&str]), x: f32, step: i32, size: f32, gray: u8) {
        self.pale(gray, |page| page.symbol(shape, x, step, size));
    }

    /// Everything that is drawn in it gets gray.
    pub fn pale(&mut self, gray: u8, draw: impl Fn(&mut Self)) {
        let before = self.0.clone();
        draw(self);
        for (new, old) in self.0.pixels_mut().zip(before.pixels()) {
            if new != old {
                *new = Luma([gray]);
            }
        }
    }

    fn oval(&mut self, x: f32, step: i32, size: f32, hole: f32) {
        self.tilted((x, self.y(step)), size, hole);
        let beyond = (6..=step.abs()).filter(|k| k % 2 == 0);
        for k in beyond.map(|k| k * step.signum()) {
            let (y, half) = (self.y(k), 0.85 * size * SPACING);
            self.line((x - half, y), (x + half, y), 2.0);
        }
    }

    fn tilted(&mut self, center: (f32, f32), size: f32, hole: f32) {
        let (sin, cos) = 22f32.to_radians().sin_cos();
        let (a, b) = (0.62 * size * SPACING, 0.46 * size * SPACING);
        self.fill(center, SPACING, |dx, dy| {
            let (u, v) = (dx * cos - dy * sin, dx * sin + dy * cos);
            (u / a).hypot(v / b) <= 1.0 && (hole == 0.0 || (u / a).hypot(v / b / hole) >= 0.86)
        });
    }

    /// Stem at the right or left side of a head, up to a height. Returns its column.
    pub fn stem(&mut self, x: f32, step: i32, size: f32, end: f32) -> f32 {
        let y = self.y(step);
        let stem = x + 0.55 * size * SPACING * if end < y { 1.0 } else { -1.0 };
        self.line((stem, y), (stem, end), 3.0);
        stem
    }

    pub fn sign(&mut self, kind: AccidentalKind, x: f32, step: i32, size: f32) {
        self.symbol(accidentals::drawing(kind), x, step, size);
    }

    /// One of the finely drawn shapes with its origin at a step
    pub fn symbol(&mut self, (origin, rows): (f32, &[&str]), x: f32, step: i32, size: f32) {
        let k = glyphs::PER_SPACE_FINE / (size * SPACING);
        self.glyph(rows, k, (x, self.y(step) - origin / k));
    }

    /// Whole note whose hole is only closed by the lines above and below it
    pub fn open_whole(&mut self, x: f32, step: i32) {
        let center = (x, self.y(step));
        self.fill(center, SPACING, |dx, dy| {
            let r = (dx / (0.8 * SPACING)).hypot(dy / (0.5 * SPACING));
            r <= 1.0 && (dx / (0.42 * SPACING)).hypot(dy / (0.5 * SPACING)) >= 1.0
        });
    }

    /// Whole note with these half axes of its outline and of its hole, in staff spacings
    pub fn whole(&mut self, x: f32, step: i32, outline: (f32, f32), hole: (f32, f32)) {
        let center = (x, self.y(step));
        self.fill(center, 1.2 * SPACING, |dx, dy| {
            let d = |(a, b): (f32, f32)| (dx / (a * SPACING)).hypot(dy / (b * SPACING));
            d(outline) <= 1.0 && d(hole) >= 1.0
        });
    }

    /// Head between two ovals, each with its half axes in staff spacings and how far it rises to the right in degrees
    pub fn leaning(&mut self, x: f32, step: i32, outline: (f32, f32, f32), hole: (f32, f32, f32)) {
        self.fill((x, self.y(step)), SPACING, |dx, dy| {
            let d = |(a, b, tilt): (f32, f32, f32)| {
                let (sin, cos) = tilt.to_radians().sin_cos();
                ((dx * cos - dy * sin) / (a * SPACING)).hypot((dx * sin + dy * cos) / (b * SPACING))
            };
            d(outline) <= 1.0 && d(hole) >= 1.0
        });
    }

    /// Letter of a dynamic mark around a point
    pub fn letter(&mut self, rows: &[&str], (x, y): (f32, f32)) {
        let k = glyphs::PER_SPACE / SPACING;
        self.glyph(rows, k, (x, y - rows.len() as f32 / k / 2.0));
    }

    /// `k`: rows per pixel, `(x, top)`: middle of the upper edge
    fn glyph(&mut self, rows: &[&str], k: f32, (x, top): (f32, f32)) {
        let (w, h) = (rows[0].len() as f32 / k, rows.len() as f32 / k);
        let left = x - w / 2.0;
        for (dx, dy) in (0..h as u32).flat_map(|dy| (0..w as u32).map(move |dx| (dx, dy))) {
            let (col, row) = ((dx as f32 * k) as usize, (dy as f32 * k) as usize);
            if rows[row].as_bytes()[col] == b'#' {
                self.0.put_pixel(left as u32 + dx, top as u32 + dy, Luma([0]));
            }
        }
    }

    /// Printed letter of this height around a point
    pub fn print(&mut self, letter: &Letter, (x, y): (f32, f32), height: f32) {
        let k = letter.height as f32 / height;
        let (w, h) = (letter.width as f32 / k, height);
        for (dx, dy) in (0..h as u32).flat_map(|dy| (0..w as u32).map(move |dx| (dx, dy))) {
            let (col, row) = (((dx as f32 + 0.5) * k) as usize, ((dy as f32 + 0.5) * k) as usize);
            let place = ((x - w / 2.0) as u32 + dx, (y - h / 2.0) as u32 + dy);
            let paper = self.0.get_pixel(place.0, place.1).0[0] as f32;
            let ink = letter.ink[row * letter.width + col].clamp(0.0, 1.0);
            self.0.put_pixel(place.0, place.1, Luma([(paper * (1.0 - ink)) as u8]));
        }
    }

    /// Without so many rows at the top
    pub fn cut_off(&mut self, rows: u32) {
        let (w, h) = self.0.dimensions();
        self.0 = image::imageops::crop_imm(&self.0, 0, rows, w, h - rows).to_image();
    }

    pub fn image(&self) -> &GrayImage {
        &self.0
    }

    pub fn level(&self) -> GrayImage {
        level(&self.0, Binarization::Auto)
    }

    /// The page after it was copied several times: everything thick has white pores.
    pub fn worn(&self) -> GrayImage {
        GrayImage::from_fn(self.0.width(), self.0.height(), |x, y| {
            let near =
                |x: u32, y: u32| (-3..=3).all(|d| [(d, 0), (0, d)].iter().all(|&(dx, dy)| self.is_ink(x, y, dx, dy)));
            let pore = x % 5 < 2 && y % 5 < 2 && near(x, y);
            Luma([if pore { 255 } else { self.0.get_pixel(x, y)[0] }])
        })
    }

    fn is_ink(&self, x: u32, y: u32, dx: i32, dy: i32) -> bool {
        let (x, y) = (x.saturating_add_signed(dx), y.saturating_add_signed(dy));
        self.0.get_pixel_checked(x, y).is_some_and(|p| p[0] < 128)
    }

    pub fn views(&self) -> Vec<CleanStaff> {
        Self::views_of(&self.0)
    }

    /// The same page in a small photo, see [`CleanStaff::is_coarse`].
    pub fn small_views(&self) -> Vec<CleanStaff> {
        self.views_with(6.8)
    }

    /// The same page with another staff spacing
    pub fn views_with(&self, spacing: f32) -> Vec<CleanStaff> {
        let size = |n: u32| (n as f32 * spacing / SPACING) as u32;
        let (w, h) = self.0.dimensions();
        Self::views_of(&resize(&self.0, size(w), size(h), FilterType::Triangle))
    }

    fn views_of(page: &GrayImage) -> Vec<CleanStaff> {
        let leveled = level(page, Binarization::Auto);
        let staves = detect_staves(&BinaryImage::from_level(&leveled));
        assert_eq!(staves.len(), 1);
        clean_staves(&leveled, &staves)
    }
}

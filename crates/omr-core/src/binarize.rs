//! Separates black from white: Otsu for scans, Sauvola for unevenly lit photos.

use image::{GrayImage, Luma};
use std::collections::HashSet;

/// Binary image; `true` = ink.
#[derive(Clone)]
pub struct BinaryImage {
    width: usize,
    height: usize,
    data: Vec<bool>,
}

impl BinaryImage {
    pub fn from_fn(width: usize, height: usize, mut f: impl FnMut(usize, usize) -> bool) -> Self {
        let mut data = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                data.push(f(x, y));
            }
        }
        Self { width, height, data }
    }

    /// Splits a leveled gray image (see [`level`]) at the threshold.
    pub fn from_level(img: &GrayImage) -> Self {
        let data = img.as_raw().iter().map(|&v| v < INK_LEVEL).collect();
        Self {
            width: img.width() as usize,
            height: img.height() as usize,
            data,
        }
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    #[inline]
    pub fn get(&self, x: usize, y: usize) -> bool {
        self.data[y * self.width + x]
    }

    #[inline]
    pub fn set(&mut self, x: usize, y: usize, ink: bool) {
        self.data[y * self.width + x] = ink;
    }

    pub fn to_gray(&self) -> GrayImage {
        GrayImage::from_fn(self.width as u32, self.height as u32, |x, y| {
            image::Luma([if self.get(x as usize, y as usize) { 0 } else { 255 }])
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Binarization {
    /// Otsu if the background is even, Sauvola otherwise.
    #[default]
    Auto,
    Otsu,
    Sauvola,
}

/// Gray values below this limit are ink in the leveled image.
pub const INK_LEVEL: u8 = 128;

pub fn binarize(img: &GrayImage, method: Binarization) -> BinaryImage {
    BinaryImage::from_level(&level(img, method))
}

/// Shifts the gray values so that the (local) threshold is at [`INK_LEVEL`] everywhere.
///
/// Unlike the binary image, the result keeps its soft edges. Straightening and enlarging it first and
/// applying the threshold afterwards gives smooth contours instead of enlarged pixel steps.
pub fn level(img: &GrayImage, method: Binarization) -> GrayImage {
    match method {
        Binarization::Otsu => otsu(img),
        Binarization::Sauvola => sauvola(img),
        Binarization::Auto if background_is_uneven(img) => sauvola(img),
        Binarization::Auto => otsu(img),
    }
}

fn otsu(img: &GrayImage) -> GrayImage {
    let first_paper = otsu_threshold(img) as i32 + 1;
    let raw = img
        .as_raw()
        .iter()
        .map(|&v| (v as i32 - first_paper + INK_LEVEL as i32).clamp(0, 255) as u8);
    GrayImage::from_raw(img.width(), img.height(), raw.collect()).expect("same size")
}

/// Largest gray value that still counts as ink.
fn otsu_threshold(img: &GrayImage) -> u8 {
    let mut hist = [0u64; 256];
    for &v in img.as_raw() {
        hist[v as usize] += 1;
    }
    let total: u64 = hist.iter().sum();
    let sum: f64 = hist.iter().enumerate().map(|(v, &n)| v as f64 * n as f64).sum();
    let (mut n0, mut sum0) = (0u64, 0.0);
    // With clearly separated classes the variance is constant over a plateau; its center is the most robust choice.
    let (mut best, mut first, mut last) = (0.0, 0usize, 0usize);
    for (t, &n) in hist.iter().enumerate() {
        n0 += n;
        sum0 += t as f64 * n as f64;
        let n1 = total - n0;
        if n0 == 0 || n1 == 0 {
            continue;
        }
        let d = sum0 / n0 as f64 - (sum - sum0) / n1 as f64;
        let between = n0 as f64 * n1 as f64 * d * d;
        if between > best * (1.0 + 1e-9) {
            (best, first, last) = (between, t, t);
        } else if between >= best * (1.0 - 1e-9) {
            last = t;
        }
    }
    ((first + last) / 2) as u8
}

/// Brightness at each of these shares of the pixels, for the tiles of a coarse grid. Nothing for tiny images.
fn levels_of_tiles<const N: usize>(img: &GrayImage, shares: [f32; N]) -> Vec<[usize; N]> {
    const TILES: usize = 12;
    let (w, h) = (img.width() as usize, img.height() as usize);
    if w < TILES * 4 || h < TILES * 4 {
        return Vec::new();
    }
    let raw = img.as_raw();
    let mut levels = Vec::with_capacity(TILES * TILES);
    for ty in 0..TILES {
        for tx in 0..TILES {
            let mut hist = [0usize; 256];
            let mut n = 0;
            for y in ty * h / TILES..(ty + 1) * h / TILES {
                for x in tx * w / TILES..(tx + 1) * w / TILES {
                    hist[raw[y * w + x] as usize] += 1;
                    n += 1;
                }
            }
            levels.push(shares.map(|share| {
                let mut acc = 0;
                let reached = hist.iter().position(|&c| {
                    acc += c;
                    acc as f32 >= share * n as f32
                });
                reached.unwrap_or(255)
            }));
        }
    }
    levels
}

/// Compares the paper brightness over a coarse grid of tiles.
fn background_is_uneven(img: &GrayImage) -> bool {
    const MAX_SPREAD: usize = 30;
    let mut levels = levels_of_tiles(img, [0.9]);
    levels.sort_unstable();
    let at = |p: usize| levels[(levels.len() - 1) * p / 100][0];
    !levels.is_empty() && at(95) - at(5) > MAX_SPREAD
}

/// How much darker is the ink than the paper around it, as a share of the brightness of the paper?
fn contrast(img: &GrayImage) -> Option<f32> {
    /// Tiles with less have no ink.
    const MIN_CONTRAST: f32 = 0.15;
    let tiles = levels_of_tiles(img, [0.015, 0.7]);
    let share = |[ink, paper]: [usize; 2]| 1.0 - ink as f32 / paper.max(1) as f32;
    let mut found: Vec<f32> = tiles.into_iter().map(share).filter(|c| *c >= MIN_CONTRAST).collect();
    found.sort_unstable_by(f32::total_cmp);
    found.get(found.len() / 2).copied()
}

/// Adaptive threshold T = m · (1 + k · (σ/R − 1)) over a square window. The usual k and R are made for black ink. On pale
/// pages, the threshold would be so close to it that thin strokes get lost, so both follow the contrast of the page.
fn sauvola(img: &GrayImage) -> GrayImage {
    const K: f64 = 0.2;
    const R: f64 = 128.0;
    /// Pages with at least this contrast stay as they are.
    const USUAL_CONTRAST: f32 = 0.6;
    let pale = f64::from(contrast(img).map_or(1.0, |c| (c / USUAL_CONTRAST).min(1.0)));
    let (w, h) = (img.width() as usize, img.height() as usize);
    let raw = img.as_raw();
    // The window has to be much larger than a notehead, otherwise filled heads become hollow.
    let radius = (w.max(h) / 60).max(8);

    let stride = w + 1;
    let mut sum = vec![0u64; stride * (h + 1)];
    let mut sq = vec![0u64; stride * (h + 1)];
    for y in 0..h {
        let (mut row, mut row_sq) = (0u64, 0u64);
        for x in 0..w {
            let v = raw[y * w + x] as u64;
            row += v;
            row_sq += v * v;
            let i = (y + 1) * stride + x + 1;
            sum[i] = sum[i - stride] + row;
            sq[i] = sq[i - stride] + row_sq;
        }
    }
    GrayImage::from_fn(w as u32, h as u32, |x, y| {
        let (x, y) = (x as usize, y as usize);
        let (x0, x1) = (x.saturating_sub(radius), (x + radius + 1).min(w));
        let (y0, y1) = (y.saturating_sub(radius), (y + radius + 1).min(h));
        let area =
            |t: &[u64]| (t[y1 * stride + x1] + t[y0 * stride + x0] - t[y0 * stride + x1] - t[y1 * stride + x0]) as f64;
        let n = ((x1 - x0) * (y1 - y0)) as f64;
        let mean = area(&sum) / n;
        let std = (area(&sq) / n - mean * mean).max(0.0).sqrt();
        let threshold = mean * (1.0 + K * pale * (std / (R * pale) - 1.0));
        Luma([((raw[y * w + x] as f64 - threshold) / pale + INK_LEVEL as f64)
            .floor()
            .clamp(0.0, 255.0) as u8])
    })
}

/// Closes the white dots in the heads of old prints. In smaller images they are blurred away, and only the holes of half notes
/// are that small. `spacing`: of the staves.
pub(crate) fn without_dots(level: &GrayImage, spacing: f32) -> GrayImage {
    const MIN_SPACING: f32 = 11.0;
    if spacing < MIN_SPACING {
        return level.clone();
    }
    fill_dots(&fill_dots(level))
}

/// Closes white dots that are mostly surrounded by ink.
fn fill_dots(level: &GrayImage) -> GrayImage {
    const MIN_INK: u8 = 6;
    let (w, h) = (level.width() as usize, level.height() as usize);
    let raw = level.as_raw();
    let mut out = raw.clone();
    // Number of dark pixels in each column of the three rows
    let mut dark = vec![0u8; w];
    for y in 1..h.saturating_sub(1) {
        dark.fill(0);
        for row in raw[(y - 1) * w..(y + 2) * w].chunks_exact(w) {
            dark.iter_mut().zip(row).for_each(|(n, &v)| *n += u8::from(v < 128));
        }
        let own = &mut out[y * w + 1..(y + 1) * w];
        for (v, around) in own.iter_mut().zip(dark.windows(3)) {
            if *v >= 128 && around.iter().sum::<u8>() >= MIN_INK {
                *v = 0;
            }
        }
    }
    GrayImage::from_raw(level.width(), level.height(), out).expect("same size")
}

/// Blackens what lies within porous areas of ink, like the heads and beams of worn copies. The hole of a half note stays,
/// because there is more paper around its middle, and so does the narrow gap between two beams, which is longer than any head.
/// `spacing`: of the staves.
pub(crate) fn fill_pores(level: &GrayImage, spacing: f32) -> GrayImage {
    /// Half the size of the area around a pixel, in staff spacings, and how much of it has to be ink
    const REACH: f32 = 0.3;
    const MIN_INK: f32 = 0.6;
    /// Length of a gap, how far above and below it there is ink, and the height of this ink. Heads are shorter even with their
    /// ledger lines, ties and staff lines are thinner.
    const GAP: f32 = 1.9;
    const BESIDE: f32 = 0.35;
    const THICK: f32 = 0.25;
    let (w, h) = (level.width() as usize, level.height() as usize);
    let raw = level.as_raw();
    let is_dark = |x: usize, y: usize| y >= h || raw[y * w + x] < 128;
    let beside = (BESIDE * spacing).round().max(1.0) as usize;
    let in_gap = |x: usize, y: usize| {
        let thick = (THICK * spacing).round() as usize;
        let ink = |x: usize, y: usize| {
            let below = (1..=beside).find(|d| is_dark(x, y + d));
            let above = (1..=beside).find(|&d| d > y || is_dark(x, y - d));
            below.is_some_and(|d| (d..d + thick).all(|d| is_dark(x, y + d)))
                && above.is_some_and(|d| (d..d + thick).all(|d| d > y || is_dark(x, y - d)))
        };
        let long = (GAP * spacing) as usize;
        // Slanted ones go on in the next row.
        let side = |left: bool| {
            let (mut u, mut v, mut n) = (x, y, 0);
            while n < long && if left { u > 0 } else { u + 1 < w } {
                u = if left { u - 1 } else { u + 1 };
                let next = [v, v + 1, v.saturating_sub(1)];
                let Some(&row) = next.iter().find(|&&v| !is_dark(u, v) && ink(u, v)) else {
                    break;
                };
                (v, n) = (row, n + 1);
            }
            n
        };
        ink(x, y) && side(true) + side(false) >= long
    };
    // Number of dark pixels above and to the left
    let stride = w + 1;
    let mut sum = vec![0u32; stride * (h + 1)];
    for (y, row) in raw.chunks_exact(w.max(1)).enumerate() {
        let (above, own) = sum[y * stride..(y + 2) * stride].split_at_mut(stride);
        let mut dark = 0;
        for (x, &v) in row.iter().enumerate() {
            dark += u32::from(v < 128);
            own[x + 1] = above[x + 1] + dark;
        }
    }
    let long = (REACH * spacing).round() as usize;
    let short = (0.6 * long as f32).round() as usize;
    let ink = |x: usize, y: usize, rx: usize, ry: usize| {
        let (x0, x1) = (x.saturating_sub(rx), (x + rx + 1).min(w));
        let (y0, y1) = (y.saturating_sub(ry), (y + ry + 1).min(h));
        let dark = sum[y1 * stride + x1] + sum[y0 * stride + x0] - sum[y0 * stride + x1] - sum[y1 * stride + x0];
        dark as f32 / ((x1 - x0) * (y1 - y0)) as f32
    };
    GrayImage::from_fn(level.width(), level.height(), |x, y| {
        let v = level.get_pixel(x, y)[0];
        let (x, y) = (x as usize, y as usize);
        // A wide and a tall rectangle together are nearly round.
        let within = v >= 128 && (ink(x, y, long, short) + ink(x, y, short, long)) / 2.0 >= MIN_INK && !in_gap(x, y);
        Luma([if within { 0 } else { v }])
    })
}

/// How uneven the middle of these black heads is, given as `(x, y, staff spacing)`: the spread of its gray, from 0 to 1. The
/// pores of a blurred copy are no longer white, but still brighter than the ink around them.
pub(crate) fn unevenness(level: &GrayImage, heads: impl Iterator<Item = (f32, f32, f32)>) -> f32 {
    let spread = |(x, y, s): (f32, f32, f32)| {
        let (a, b) = (0.35 * s, 0.25 * s);
        let range = |c: f32, r: f32, end: u32| (c - r).max(0.0) as u32..((c + r) as u32 + 1).min(end);
        let (mut n, mut sum, mut squares) = (0.0, 0.0, 0.0);
        for v in range(y, b, level.height()) {
            for u in range(x, a, level.width()) {
                if ((u as f32 - x) / a).powi(2) + ((v as f32 - y) / b).powi(2) < 1.0 {
                    let gray = level.get_pixel(u, v)[0] as f32 / 255.0;
                    (n, sum, squares) = (n + 1.0, sum + gray, squares + gray * gray);
                }
            }
        }
        let n = f32::max(n, 1.0);
        (squares / n - (sum / n).powi(2)).max(0.0).sqrt()
    };
    let mut all: Vec<f32> = heads.map(spread).collect();
    all.sort_by(f32::total_cmp);
    all.get(all.len() / 2).copied().unwrap_or(0.0)
}

/// Length of the longest connected white spot within a head, in staff spacings. Pores are short; the hole of a half note is
/// long, even if it is narrow or crossed by a line.
pub(crate) fn longest_hole(level: &GrayImage, (x, y): (f32, f32), s: f32) -> f32 {
    const SIZE: (f32, f32) = (0.58, 0.42);
    let (sin, cos) = 27f32.to_radians().sin_cos();
    let along = |u: i32, v: i32| (u as f32 * cos - v as f32 * sin) / s;
    let white = |u: i32, v: i32| {
        let across = (u as f32 * sin + v as f32 * cos) / s;
        let (px, py) = (x as i32 + u, y as i32 + v);
        let dark = || level.get_pixel_checked(px as u32, py as u32).is_none_or(|p| p[0] < 128);
        (along(u, v) / SIZE.0).hypot(across / SIZE.1) < 1.0 && px >= 0 && py >= 0 && !dark()
    };
    let reach = (0.65 * s) as i32 + 1;
    let all = (-reach..=reach).flat_map(|v| (-reach..=reach).map(move |u| (u, v)));
    let mut left: HashSet<(i32, i32)> = all.filter(|&(u, v)| white(u, v)).collect();
    let mut longest = 0.0;
    while let Some(&first) = left.iter().next() {
        left.remove(&first);
        let mut spot = vec![first];
        let mut done = 0;
        while let Some(&(u, v)) = spot.get(done) {
            done += 1;
            let beside = [(u - 1, v), (u + 1, v), (u, v - 1), (u, v + 1)];
            spot.extend(beside.into_iter().filter(|p| left.remove(p)));
        }
        let (from, to) = spot
            .iter()
            .map(|&(u, v)| along(u, v))
            .fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p), b.max(p)));
        longest = f32::max(longest, to - from + 1.0 / s);
    }
    longest
}

/// Takes the filling back around a hollow head.
pub(crate) fn keep_hole(level: &GrayImage, filled: &mut GrayImage, (x, y): (f32, f32), s: f32) {
    let range = |c: f32, r: f32, end: u32| (c - r).max(0.0) as u32..((c + r) as u32 + 1).min(end);
    for y in range(y, 0.55 * s, level.height()) {
        for x in range(x, 0.7 * s, level.width()) {
            filled.put_pixel(x, y, *level.get_pixel(x, y));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pores_of_a_black_head_are_filled_and_the_hole_of_a_half_note_is_not() {
        const S: f32 = 16.0;
        // A porous head on the left, a hollow one on the right, both wide ovals
        let inside = |x: f32, y: f32, a: f32, b: f32| (x / a).powi(2) + (y / b).powi(2) < 1.0;
        let img = GrayImage::from_fn(60, 30, |x, y| {
            let (u, v) = (x as f32 - 15.0, y as f32 - 15.0);
            let black = inside(u, v, 10.0, 7.0) && !(x % 5 < 2 && y % 4 < 2);
            let hollow = inside(u - 30.0, v, 10.0, 7.0) && !inside(u - 30.0, v, 6.5, 3.5);
            Luma([if black || hollow { 30 } else { 220 }])
        });
        let filled = fill_pores(&img, S);
        assert!((10..=20).all(|x| (12..=18).all(|y| filled.get_pixel(x, y)[0] < 128)));
        assert_eq!(filled.get_pixel(45, 15)[0], 220);
        let uneven = |img: &GrayImage| unevenness(img, [(15.0, 15.0, S)].into_iter());
        assert!(uneven(&img) > 0.2, "{}", uneven(&img));
        assert!(uneven(&filled) < 0.05, "{}", uneven(&filled));
    }

    #[test]
    fn hole_of_a_half_note_is_longer_than_a_pore() {
        const S: f32 = 16.0;
        let (sin, cos) = 27f32.to_radians().sin_cos();
        let longest = |white: &dyn Fn(f32, f32) -> bool| {
            let img = GrayImage::from_fn(40, 40, |x, y| {
                let (u, v) = (x as f32 - 20.0, y as f32 - 20.0);
                let (along, across) = (u * cos - v * sin, u * sin + v * cos);
                let ink = (along / 10.0).hypot(across / 7.0) < 1.0 && !white(along, across);
                Luma([if ink { 30 } else { 220 }])
            });
            longest_hole(&img, (20.0, 20.0), S)
        };
        let narrow = |u: f32, v: f32| u.abs() < 7.0 && v.abs() < 1.5;
        assert!(longest(&narrow) > 0.7);
        // A staff line through its middle
        let crossed = |u: f32, v: f32| narrow(u, v) && (v * cos - u * sin).abs() > 1.0;
        assert!((0.3..0.5).contains(&longest(&crossed)));
        let pores = |u: f32, v: f32| (u + 20.0) % 5.0 < 2.0 && (v + 20.0) % 4.0 < 2.0;
        assert!(longest(&pores) < 0.25);
        assert_eq!(longest(&|_, _| false), 0.0);
    }

    #[test]
    fn gap_between_two_beams_is_no_pore() {
        const S: f32 = 10.0;
        // Two beams with a pore in the upper one, and a head with one
        for slope in [0.0, 0.17, -0.3] {
            let white = |x: u32, y: u32| {
                let (u, v) = (x as f32 - 50.0, y as f32 - 50.0);
                let beam = (v - slope * u).round() as i32;
                let pore = (beam == -5 || beam == -4) && (40..42).contains(&x);
                let head = (u - 40.0).hypot(v - 30.0) < 5.0 && !((89..91).contains(&x) && (79..81).contains(&y));
                !(u.abs() < 25.0 && ((-6..0).contains(&beam) || (2..8).contains(&beam)) && !pore || head)
            };
            let page = GrayImage::from_fn(110, 110, |x, y| Luma([if white(x, y) { 220 } else { 30 }]));
            let filled = fill_pores(&page, S);
            let at =
                |x: u32, beam: f32| filled.get_pixel(x, (50.0 + slope * (x as f32 - 50.0) + beam).round() as u32)[0];
            for x in 30..=70 {
                assert_eq!(at(x, 0.0), 220, "{slope} {x}");
            }
            assert_eq!([at(40, -4.0), filled.get_pixel(89, 79)[0]], [0, 0], "{slope}");
        }
    }

    #[test]
    fn otsu_separates_two_levels() {
        let img = GrayImage::from_fn(20, 20, |x, _| Luma([if x < 5 { 40 } else { 200 }]));
        let bin = binarize(&img, Binarization::Otsu);
        assert!(bin.get(4, 10) && !bin.get(5, 10));
    }

    #[test]
    fn only_dots_within_ink_are_filled() {
        // A black square with white dots in the middle, at its edge and at its corner
        let white = |x: u32, y: u32| [(6, 6), (3, 6), (3, 3)].contains(&(x, y));
        let inside = |x: u32, y: u32| (3..10).contains(&x) && (3..10).contains(&y);
        let img = GrayImage::from_fn(12, 12, |x, y| {
            Luma([if inside(x, y) && !white(x, y) { 40 } else { 200 }])
        });
        let filled = fill_dots(&img);
        assert_eq!(filled.get_pixel(6, 6)[0], 0);
        for (x, y, p) in filled.enumerate_pixels().filter(|p| (p.0, p.1) != (6, 6)) {
            assert_eq!(p, img.get_pixel(x, y), "({x}, {y})");
        }
        // The hole of a half note in a small image
        assert_eq!(without_dots(&img, 10.0), img);
        assert_eq!(without_dots(&img, 12.0).get_pixel(6, 6)[0], 0);
    }

    #[test]
    fn blank_page_has_no_ink() {
        let img = GrayImage::from_pixel(100, 100, Luma([255]));
        for m in [Binarization::Otsu, Binarization::Sauvola, Binarization::Auto] {
            let bin = binarize(&img, m);
            assert!((0..100).all(|y| (0..100).all(|x| !bin.get(x, y))), "{m:?}");
        }
    }

    #[test]
    fn auto_handles_strong_shadow() {
        // The paper falls from 240 to 70, the ink is 40 % of the paper brightness everywhere.
        let ink = |x: u32, y: u32| y % 20 < 2 && !x.is_multiple_of(7);
        let img = GrayImage::from_fn(600, 400, |x, y| {
            let paper = 240.0 - 170.0 * x as f32 / 600.0;
            Luma([(paper * if ink(x, y) { 0.4 } else { 1.0 }) as u8])
        });
        let bin = binarize(&img, Binarization::Auto);
        for y in 0..400 {
            for x in 0..600 {
                assert_eq!(bin.get(x as usize, y as usize), ink(x, y), "({x}, {y})");
            }
        }
    }

    #[test]
    fn thin_strokes_of_pale_pages_are_ink() {
        // Heads and between them thin strokes, which are blurred to less than half of the contrast
        let share = |x: u32, y: u32| match (x % 50, y % 40) {
            (0..14, 0..10) => 1.0,
            (30..32, _) => 0.42,
            _ => 0.0,
        };
        // At the corners of the heads, a few pixels are always wrong.
        let wrong = |contrast: f32| {
            let img = GrayImage::from_fn(600, 400, |x, y| {
                let paper = 230.0 - 110.0 * x as f32 / 600.0;
                Luma([(paper * (1.0 - contrast * share(x, y))) as u8])
            });
            let bin = binarize(&img, Binarization::Auto);
            let pixels = (0..400).flat_map(|y| (0..600).map(move |x| (x, y)));
            let is_wrong = |&(x, y): &(u32, u32)| bin.get(x as usize, y as usize) != (share(x, y) > 0.0);
            pixels.filter(is_wrong).count()
        };
        let all = [0.8, 0.6, 0.45, 0.35].map(wrong);
        assert!(all.iter().all(|n| *n < 10), "{all:?}");
    }
}

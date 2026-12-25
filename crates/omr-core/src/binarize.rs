//! Separates black from white: Otsu for scans, Sauvola for unevenly lit photos.

use image::{GrayImage, Luma};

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

/// Compares the paper brightness (90th percentile) over a coarse grid of tiles.
fn background_is_uneven(img: &GrayImage) -> bool {
    const TILES: usize = 12;
    const MAX_SPREAD: usize = 30;
    let (w, h) = (img.width() as usize, img.height() as usize);
    if w < TILES * 4 || h < TILES * 4 {
        return false;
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
            let mut acc = 0;
            levels.push(
                hist.iter()
                    .position(|&c| {
                        acc += c;
                        acc * 10 >= n * 9
                    })
                    .unwrap_or(255),
            );
        }
    }
    levels.sort_unstable();
    let at = |p: usize| levels[(levels.len() - 1) * p / 100];
    at(95) - at(5) > MAX_SPREAD
}

/// Adaptive threshold T = m · (1 + k · (σ/R − 1)) over a square window.
fn sauvola(img: &GrayImage) -> GrayImage {
    const K: f64 = 0.2;
    const R: f64 = 128.0;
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
        let threshold = mean * (1.0 + K * (std / R - 1.0));
        Luma([(raw[y * w + x] as f64 - threshold + INK_LEVEL as f64)
            .floor()
            .clamp(0.0, 255.0) as u8])
    })
}

/// Closes white dots that are mostly surrounded by ink.
pub(crate) fn fill_dots(level: &GrayImage) -> GrayImage {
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

#[cfg(test)]
mod tests {
    use super::*;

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
}

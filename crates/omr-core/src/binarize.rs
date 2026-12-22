//! Schwarz/Weiß-Trennung: Otsu für Scans, Sauvola für ungleichmäßig beleuchtete Fotos.

use image::GrayImage;

/// Binärbild; `true` = Tinte.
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

    pub fn to_gray(&self) -> GrayImage {
        GrayImage::from_fn(self.width as u32, self.height as u32, |x, y| {
            image::Luma([if self.get(x as usize, y as usize) { 0 } else { 255 }])
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Binarization {
    /// Otsu bei gleichmäßigem Hintergrund, sonst Sauvola.
    #[default]
    Auto,
    Otsu,
    Sauvola,
}

pub fn binarize(img: &GrayImage, method: Binarization) -> BinaryImage {
    match method {
        Binarization::Otsu => otsu(img),
        Binarization::Sauvola => sauvola(img),
        Binarization::Auto if background_is_uneven(img) => sauvola(img),
        Binarization::Auto => otsu(img),
    }
}

fn otsu(img: &GrayImage) -> BinaryImage {
    let threshold = otsu_threshold(img);
    let (w, h) = (img.width() as usize, img.height() as usize);
    let raw = img.as_raw();
    BinaryImage::from_fn(w, h, |x, y| raw[y * w + x] <= threshold)
}

/// Größter Grauwert, der noch als Tinte zählt.
fn otsu_threshold(img: &GrayImage) -> u8 {
    let mut hist = [0u64; 256];
    for &v in img.as_raw() {
        hist[v as usize] += 1;
    }
    let total: u64 = hist.iter().sum();
    let sum: f64 = hist.iter().enumerate().map(|(v, &n)| v as f64 * n as f64).sum();
    let (mut n0, mut sum0) = (0u64, 0.0);
    // Bei klar getrennten Klassen ist die Varianz über ein Plateau konstant; dessen Mitte ist am robustesten.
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

/// Vergleicht die Papierhelligkeit (90. Perzentil) über ein grobes Kachelraster.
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

/// Adaptiver Schwellwert T = m · (1 + k · (σ/R − 1)) über ein quadratisches Fenster.
fn sauvola(img: &GrayImage) -> BinaryImage {
    const K: f64 = 0.2;
    const R: f64 = 128.0;
    let (w, h) = (img.width() as usize, img.height() as usize);
    let raw = img.as_raw();
    // Das Fenster muss deutlich größer sein als ein Notenkopf, sonst werden volle Köpfe hohl.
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
    BinaryImage::from_fn(w, h, |x, y| {
        let (x0, x1) = (x.saturating_sub(radius), (x + radius + 1).min(w));
        let (y0, y1) = (y.saturating_sub(radius), (y + radius + 1).min(h));
        let area = |t: &[u64]| {
            (t[y1 * stride + x1] + t[y0 * stride + x0] - t[y0 * stride + x1] - t[y1 * stride + x0]) as f64
        };
        let n = ((x1 - x0) * (y1 - y0)) as f64;
        let mean = area(&sum) / n;
        let std = (area(&sq) / n - mean * mean).max(0.0).sqrt();
        (raw[y * w + x] as f64) < mean * (1.0 + K * (std / R - 1.0))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Luma;

    #[test]
    fn otsu_separates_two_levels() {
        let img = GrayImage::from_fn(20, 20, |x, _| Luma([if x < 5 { 40 } else { 200 }]));
        let bin = binarize(&img, Binarization::Otsu);
        assert!(bin.get(4, 10) && !bin.get(5, 10));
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
        // Papier fällt von 240 auf 70 ab, Tinte ist überall 40 % der Papierhelligkeit.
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

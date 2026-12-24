//! Sharpens photos that are out of focus. In them, stems and lines get wide and pale, so that the values of the
//! notes are lost long before their heads.

use crate::staff::Staff;
use image::imageops::{FilterType, resize};
use image::{GrayImage, Luma};

/// Smaller blur does no harm. In pixels: finer details than this cannot be restored.
const MIN_WIDTH: f32 = 3.7;
/// In staff spacings
const MIN_SHARE: f32 = 0.27;
const STEPS: usize = 20;

/// The sharpened image, if the page is blurred.
pub(crate) fn sharpened(image: &GrayImage, staves: &[Staff]) -> Option<GrayImage> {
    /// Width of the edge that a Gaussian blur of size 1 turns a step into
    const EDGE: f32 = 2.6;
    /// Sharp images have some blur as well.
    const SHARP: f32 = 0.5;
    let mut spacings: Vec<f32> = staves.iter().map(|s| s.spacing_at((s.x0 + s.x1) / 2.0)).collect();
    spacings.sort_unstable_by(f32::total_cmp);
    let spacing = *spacings.get(spacings.len() / 2)?;
    let width = edge_width(image, staves)?;
    if width < MIN_WIDTH.max(MIN_SHARE * spacing) {
        return None;
    }
    // Large blurred images contain nothing that is not in a smaller one, which takes much less time.
    let factor = (width / MIN_WIDTH) as u32;
    let blur = ((width / factor as f32 / EDGE).powi(2) - SHARP * SHARP).sqrt();
    if factor == 1 {
        return Some(deconvolve(image, blur));
    }
    let (w, h) = image.dimensions();
    let small = resize(image, w.div_ceil(factor), h.div_ceil(factor), FilterType::Triangle);
    Some(resize(&deconvolve(&small, blur), w, h, FilterType::CatmullRom))
}

/// Typical width of the edges of heads, beams and other large symbols in pixels.
fn edge_width(image: &GrayImage, staves: &[Staff]) -> Option<f32> {
    /// So much of the window around an edge counts.
    const STEEPEST: usize = 25;
    const MIN_WINDOWS: usize = 12;
    /// Staff lines and stems alone get paler. Compared with the strongest contrast of the page.
    const MIN_CONTRAST: f32 = 0.8;
    let (w, h) = image.dimensions();
    let at = |x: i32, y: i32| image.get_pixel(x as u32, y as u32)[0] as f32;
    // Contrast and steepness
    let mut windows: Vec<(f32, f32)> = Vec::new();
    for staff in staves {
        let s = staff.spacing_at((staff.x0 + staff.x1) / 2.0);
        let reach = (0.9 * s) as i32;
        let columns = ((staff.x1 - staff.x0) / s) as usize;
        for (i, row) in (0..columns).flat_map(|i| [-2.0, 0.0, 2.0].map(|r| (i, r))) {
            let x = staff.x0 + (i as f32 + 0.5) * s;
            let (x, y) = (x as i32, (staff.center_y(x) + row * s) as i32);
            if x <= reach || y <= reach || x + reach + 1 >= w as i32 || y + reach + 1 >= h as i32 {
                continue;
            }
            let around = (y - reach..=y + reach).flat_map(|y| (x - reach..=x + reach).map(move |x| (x, y)));
            let mut values: Vec<f32> = around.clone().map(|(x, y)| at(x, y)).collect();
            values.sort_unstable_by(f32::total_cmp);
            let contrast = values[values.len() * 92 / 100] - values[values.len() * 8 / 100];
            let slope = |(x, y)| (at(x + 1, y) - at(x - 1, y)).hypot(at(x, y + 1) - at(x, y - 1)) / 2.0;
            let mut slopes: Vec<f32> = around.map(slope).collect();
            slopes.sort_unstable_by(|a, b| b.total_cmp(a));
            slopes.truncate((slopes.len() / STEEPEST).max(1));
            windows.push((contrast, slopes.iter().sum::<f32>() / slopes.len() as f32));
        }
    }
    let mut contrasts: Vec<f32> = windows.iter().map(|w| w.0).collect();
    contrasts.sort_unstable_by(f32::total_cmp);
    let strong = MIN_CONTRAST * contrasts.get(contrasts.len() * 98 / 100)?;
    let clear = windows.iter().filter(|w| w.0 >= strong && w.1 > 0.0);
    let mut widths: Vec<f32> = clear.map(|w| w.0 / w.1).collect();
    widths.sort_unstable_by(f32::total_cmp);
    (widths.len() >= MIN_WINDOWS).then(|| widths[widths.len() / 2])
}

/// Richardson-Lucy: looks for the image that becomes the given one when it is blurred.
fn deconvolve(image: &GrayImage, blur: f32) -> GrayImage {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let reach = (3.0 * blur).ceil() as i32;
    let mut kernel: Vec<f32> = (-reach..=reach)
        .map(|d| (-(d * d) as f32 / (2.0 * blur * blur)).exp())
        .collect();
    let sum: f32 = kernel.iter().sum();
    kernel.iter_mut().for_each(|k| *k /= sum);
    let ink: Vec<f32> = image.as_raw().iter().map(|&v| 256.0 - v as f32).collect();
    let mut sharp = ink.clone();
    let mut ratio = vec![0.0; ink.len()];
    let (mut blurred, mut between) = (ratio.clone(), ratio.clone());
    for _ in 0..STEPS {
        convolve(&sharp, &mut between, &mut blurred, (w, h), &kernel);
        for ((r, i), b) in ratio.iter_mut().zip(&ink).zip(&blurred) {
            *r = i / b.max(0.5);
        }
        convolve(&ratio, &mut between, &mut blurred, (w, h), &kernel);
        sharp.iter_mut().zip(&blurred).for_each(|(s, b)| *s *= b);
    }
    GrayImage::from_fn(w as u32, h as u32, |x, y| {
        Luma([(256.0 - sharp[y as usize * w + x as usize]).clamp(0.0, 255.0) as u8])
    })
}

/// Row by row, then column by column; the border goes on outside.
fn convolve(from: &[f32], between: &mut [f32], to: &mut [f32], (w, h): (usize, usize), kernel: &[f32]) {
    let reach = kernel.len() / 2;
    let mut wide = vec![0.0; w + 2 * reach];
    for (row, out) in from.chunks_exact(w).zip(between.chunks_exact_mut(w)) {
        wide[..reach].fill(row[0]);
        wide[reach..reach + w].copy_from_slice(row);
        wide[reach + w..].fill(row[w - 1]);
        out.fill(0.0);
        for (i, k) in kernel.iter().enumerate() {
            out.iter_mut().zip(&wide[i..]).for_each(|(o, v)| *o += k * v);
        }
    }
    for (y, out) in to.chunks_exact_mut(w).enumerate() {
        out.fill(0.0);
        for (i, k) in kernel.iter().enumerate() {
            let row = (y + i).saturating_sub(reach).min(h - 1);
            let row = &between[row * w..][..w];
            out.iter_mut().zip(row).for_each(|(o, v)| *o += k * v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blurred_line_gets_dark_again() {
        let line = |x: u32| if (30..32).contains(&x) { 0.0 } else { 240.0 };
        // Blurred by the mean of five pixels, twice
        let once = |x: u32| (x.saturating_sub(2)..=x + 2).map(line).sum::<f32>() / 5.0;
        let twice = |x: u32| (x.saturating_sub(2)..=x + 2).map(once).sum::<f32>() / 5.0;
        let image = GrayImage::from_fn(60, 40, |x, _| Luma([twice(x) as u8]));
        let sharp = deconvolve(&image, 2.0);
        let dark = |i: &GrayImage| (0..60).filter(|&x| i.get_pixel(x, 20)[0] < 200).count();
        assert!(sharp.get_pixel(30, 20)[0] + 50 < image.get_pixel(30, 20)[0]);
        assert!(dark(&sharp) < dark(&image));
        assert!(sharp.get_pixel(10, 20)[0].abs_diff(240) <= 2);
    }

    #[test]
    fn pages_without_staves_stay_as_they_are() {
        assert!(sharpened(&GrayImage::from_pixel(50, 50, Luma([255])), &[]).is_none());
    }
}

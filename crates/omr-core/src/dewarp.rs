//! Rechnet ein erkanntes Notensystem in ein gerades Bild mit konstantem Linienabstand um.

use crate::staff::Staff;
use image::{GrayImage, Luma};

#[derive(Clone, Copy, Debug)]
pub struct DewarpOptions {
    /// Linienabstand im Ergebnis, in Pixeln.
    pub spacing: f32,
    /// Rand über der obersten und unter der untersten Linie, in Linienabständen.
    pub margin_y: f32,
    /// Rand links und rechts, in Linienabständen.
    pub margin_x: f32,
}

impl Default for DewarpOptions {
    fn default() -> Self {
        Self { spacing: 20.0, margin_y: 6.0, margin_x: 1.0 }
    }
}

/// Normiertes Bild eines Systems. Linie k (0 = oben) liegt exakt auf [`StaffImage::line_y`].
pub struct StaffImage {
    pub image: GrayImage,
    pub spacing: f32,
    margin_y: f32,
    staff: Staff,
    /// Seiten-x der Mittellinie für jede Spalte.
    page_x: Vec<f32>,
}

impl StaffImage {
    pub fn line_y(&self, k: usize) -> f32 {
        (self.margin_y + k as f32) * self.spacing
    }

    /// Rechnet einen Punkt des normierten Bildes auf die Originalseite zurück.
    pub fn to_page(&self, u: f32, v: f32) -> (f32, f32) {
        let pos = (u - 0.5).clamp(0.0, (self.page_x.len() - 1) as f32);
        let i = (pos as usize).min(self.page_x.len().saturating_sub(2));
        let next = self.page_x[(i + 1).min(self.page_x.len() - 1)];
        let x = self.page_x[i] + (next - self.page_x[i]) * (pos - i as f32);
        let t = v / self.spacing - self.margin_y - 2.0;
        page_point(&self.staff, x, t)
    }
}

/// Punkt `t` Linienabstände unter der Mittellinie, senkrecht zur lokalen Linienrichtung.
fn page_point(staff: &Staff, xc: f32, t: f32) -> (f32, f32) {
    let m = staff.slope_at(xc);
    let x = xc - t * staff.spacing_at(xc) * m / (1.0 + m * m);
    (x, staff.y_at(t, x))
}

pub fn dewarp(page: &GrayImage, staff: &Staff, opts: &DewarpOptions) -> StaffImage {
    // Auch waagerecht mit dem lokalen Abstand skalieren, damit Symbole ihre Proportionen behalten.
    let margin = |x: f32| opts.margin_x * staff.spacing_at(x);
    let end = staff.x1 + margin(staff.x1);
    let mut x = staff.x0 - margin(staff.x0);
    let mut page_x = Vec::new();
    while x < end {
        page_x.push(x);
        let m = staff.slope_at(x);
        x += staff.spacing_at(x) / (opts.spacing * (1.0 + m * m));
    }

    let height = ((4.0 + 2.0 * opts.margin_y) * opts.spacing).ceil() as u32;
    let mut out = StaffImage {
        image: GrayImage::new(page_x.len() as u32, height),
        spacing: opts.spacing,
        margin_y: opts.margin_y,
        staff: staff.clone(),
        page_x,
    };
    // Beim Verkleinern mehrere Punkte pro Pixel mitteln, sonst verschwinden dünne Linien.
    let shrink = staff.spacing.iter().map(|p| p.1).fold(0.0, f32::max) / opts.spacing;
    let n = shrink.ceil().clamp(1.0, 8.0) as u32;
    let image = GrayImage::from_fn(out.image.width(), height, |u, v| {
        let mut sum = 0.0;
        for j in 0..n {
            for i in 0..n {
                let sub = |p: u32, q: u32| p as f32 + (q as f32 + 0.5) / n as f32;
                let (x, y) = out.to_page(sub(u, i), sub(v, j));
                sum += sample(page, x, y);
            }
        }
        Luma([(sum / (n * n) as f32).round() as u8])
    });
    out.image = image;
    out
}

/// Bilinear; außerhalb der Seite weiß.
fn sample(img: &GrayImage, x: f32, y: f32) -> f32 {
    let (x, y) = (x - 0.5, y - 0.5);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let at = |x: f32, y: f32| {
        if x < 0.0 || y < 0.0 || x >= img.width() as f32 || y >= img.height() as f32 {
            255.0
        } else {
            img.get_pixel(x as u32, y as u32)[0] as f32
        }
    };
    let top = at(x0, y0) * (1.0 - fx) + at(x0 + 1.0, y0) * fx;
    let bottom = at(x0, y0 + 1.0) * (1.0 - fx) + at(x0 + 1.0, y0 + 1.0) * fx;
    top * (1.0 - fy) + bottom * fy
}

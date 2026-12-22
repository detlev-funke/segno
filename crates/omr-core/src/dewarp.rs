//! Converts a detected staff into a straight image with constant staff spacing.

use crate::staff::Staff;
use crate::verticals::Verticals;
use image::GrayImage;

#[derive(Clone, Copy, Debug)]
pub struct DewarpOptions {
    /// Staff spacing in the result, in pixels.
    pub spacing: f32,
    /// Margin above the top line and below the bottom line, in staff spacings.
    pub margin_y: f32,
    /// Margin to the left and right, in staff spacings.
    pub margin_x: f32,
}

impl Default for DewarpOptions {
    fn default() -> Self {
        Self {
            spacing: 20.0,
            margin_y: 6.0,
            margin_x: 1.0,
        }
    }
}

/// Normalized image of a staff. Line k (0 = top) lies exactly at [`StaffImage::line_y`].
pub struct StaffImage {
    pub image: GrayImage,
    pub spacing: f32,
    margin_y: f32,
    staff: Staff,
    verticals: Verticals,
    /// Page x of the middle line for each column.
    page_x: Vec<f32>,
}

impl StaffImage {
    pub fn line_y(&self, k: usize) -> f32 {
        (self.margin_y + k as f32) * self.spacing
    }

    /// Column where the staff lines begin.
    pub fn left_edge(&self) -> f32 {
        self.page_x.partition_point(|&x| x < self.staff.x0) as f32
    }

    /// Maps a point of the normalized image back to the original page.
    pub fn to_page(&self, u: f32, v: f32) -> (f32, f32) {
        let pos = (u - 0.5).clamp(0.0, (self.page_x.len() - 1) as f32);
        let i = (pos as usize).min(self.page_x.len().saturating_sub(2));
        let next = self.page_x[(i + 1).min(self.page_x.len() - 1)];
        let x = self.page_x[i] + (next - self.page_x[i]) * (pos - i as f32);
        let t = v / self.spacing - self.margin_y - 2.0;
        page_point(&self.staff, &self.verticals, x, t)
    }
}

/// Point `t` staff spacings below the middle line, along the direction of the vertical strokes.
fn page_point(staff: &Staff, verticals: &Verticals, xc: f32, t: f32) -> (f32, f32) {
    let m = staff.slope_at(xc);
    let q = verticals.slope_at(xc, staff.center_y(xc));
    let x = xc + q * t * staff.spacing_at(xc) / (1.0 - m * q);
    (x, staff.y_at(t, x))
}

pub fn dewarp(page: &GrayImage, staff: &Staff, verticals: &Verticals, opts: &DewarpOptions) -> StaffImage {
    // Scale horizontally by the local spacing too, so that symbols keep their proportions.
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
        verticals: *verticals,
        page_x,
    };
    // When shrinking, average several points per pixel, otherwise thin lines disappear.
    let shrink = staff.spacing.iter().map(|p| p.1).fold(0.0, f32::max) / opts.spacing;
    let n = shrink.ceil().clamp(1.0, 8.0) as u32;
    // Between the lines the mapping is (almost) linear: compute it only at a few knots per subcolumn.
    let knots = (height as f32 / opts.spacing).ceil() as usize + 1;
    let (w, h) = (out.image.width() as usize, height as usize);
    let mut sums = vec![0.0f32; w * h];
    let mut column = Vec::with_capacity(knots);
    for i in 0..w * n as usize {
        let u = (i as f32 + 0.5) / n as f32;
        column.clear();
        column.extend((0..knots).map(|k| out.to_page(u, k as f32 * opts.spacing)));
        for j in 0..h * n as usize {
            let pos = (j as f32 + 0.5) / n as f32 / opts.spacing;
            let k = (pos as usize).min(knots - 2);
            let f = pos - k as f32;
            let ((xa, ya), (xb, yb)) = (column[k], column[k + 1]);
            sums[(j / n as usize) * w + i / n as usize] += sample(page, xa + (xb - xa) * f, ya + (yb - ya) * f);
        }
    }
    let pixels = sums.iter().map(|s| (s / (n * n) as f32).round() as u8).collect();
    out.image = GrayImage::from_raw(w as u32, height, pixels).expect("same size");
    out
}

/// Bilinear; white outside the page.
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

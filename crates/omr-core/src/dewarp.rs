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
#[derive(Clone)]
pub struct StaffImage {
    pub image: GrayImage,
    pub spacing: f32,
    margin_y: f32,
    staff: Staff,
    pub(crate) verticals: Verticals,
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
        self.column_to_page(u)(v)
    }

    /// The same for several points above each other
    fn column_to_page(&self, u: f32) -> impl Fn(f32) -> (f32, f32) {
        let pos = (u - 0.5).clamp(0.0, (self.page_x.len() - 1) as f32);
        let i = (pos as usize).min(self.page_x.len().saturating_sub(2));
        let next = self.page_x[(i + 1).min(self.page_x.len() - 1)];
        let x = self.page_x[i] + (next - self.page_x[i]) * (pos - i as f32);
        // Along the direction of the vertical strokes
        let slope = self.staff.slope_at(x);
        let across = self.verticals.slope_at(x, self.staff.center_y(x));
        let spacing = self.staff.spacing_at(x);
        move |v| {
            // Staff spacings below the middle line
            let t = v / self.spacing - self.margin_y - 2.0;
            let x = x + across * t * spacing / (1.0 - slope * across);
            (x, self.staff.y_at(t, x))
        }
    }

    /// Straight image of a part of the page, over the whole width: `height` rows below `top`.
    pub(crate) fn part(&self, page: &GrayImage, top: f32, height: usize) -> GrayImage {
        let (width, s) = (self.image.width() as usize, self.spacing);
        // Between a few knots, the page is (almost) even.
        let knots = (height as f32 / s).ceil() as usize + 1;
        // Much larger pictures lose thin strokes if only one of their pixels counts.
        let shrink = self.staff.spacing.iter().map(|p| p.1).fold(0.0, f32::max) / s;
        let n = shrink.round().clamp(1.0, 8.0) as usize;
        let mut sums = vec![0.0f32; width * height];
        for i in 0..width * n {
            let place = |k: usize| self.to_page((i as f32 + 0.5) / n as f32, top + k as f32 * s);
            let column: Vec<(f32, f32)> = (0..=knots).map(place).collect();
            for j in 0..height * n {
                let t = (j as f32 + 0.5) / n as f32 / s;
                let (a, b, f) = (column[t as usize], column[t as usize + 1], t.fract());
                sums[j / n * width + i / n] += sample(page, a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f);
            }
        }
        let pixels = sums.iter().map(|v| (v / (n * n) as f32).round() as u8).collect();
        GrayImage::from_raw(width as u32, height as u32, pixels).expect("same size")
    }

    /// Inverse of [`Self::to_page`].
    pub fn from_page(&self, x: f32, y: f32) -> (f32, f32) {
        let zoom = self.staff.spacing_at(x) / self.spacing;
        let mut u = self.page_x.partition_point(|&p| p < x) as f32;
        let mut v = self.line_y(2) + (y - self.staff.center_y(x)) / zoom;
        for _ in 0..4 {
            let (px, py) = self.to_page(u, v);
            u += (x - px) / zoom;
            v += (y - py) / zoom;
        }
        (u, v)
    }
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
    // The knot above each point of a subcolumn, and how far it is from there to the next one
    let points: Vec<(usize, f32)> = (0..h * n as usize)
        .map(|j| {
            let pos = (j as f32 + 0.5) / n as f32 / opts.spacing;
            let k = (pos as usize).min(knots - 2);
            (k, pos - k as f32)
        })
        .collect();
    let mut pixels = vec![0; w * h];
    let mut column = Vec::with_capacity(knots);
    let mut sums = vec![0.0f32; h];
    for x in 0..w {
        sums.fill(0.0);
        for i in x * n as usize..(x + 1) * n as usize {
            let u = (i as f32 + 0.5) / n as f32;
            column.clear();
            let to_page = out.column_to_page(u);
            column.extend((0..knots).map(|k| to_page(k as f32 * opts.spacing)));
            for (sum, points) in sums.iter_mut().zip(points.chunks(n as usize)) {
                for &(k, f) in points {
                    let ((xa, ya), (xb, yb)) = (column[k], column[k + 1]);
                    *sum += sample(page, xa + (xb - xa) * f, ya + (yb - ya) * f);
                }
            }
        }
        for (y, sum) in sums.iter().enumerate() {
            pixels[y * w + x] = rounded(sum / (n * n) as f32);
        }
    }
    out.image = GrayImage::from_raw(w as u32, height, pixels).expect("same size");
    out
}

/// Like `round`, which is a slow library call on some targets, for the values of a pixel.
fn rounded(v: f32) -> u8 {
    let down = v as u8;
    down + u8::from(v - down as f32 >= 0.5)
}

/// Bilinear; white outside the page.
#[inline]
pub(crate) fn sample(img: &GrayImage, x: f32, y: f32) -> f32 {
    // Shifted by one so that the cast rounds down; `floor` is a slow library call on some targets.
    let (x, y) = ((x + 0.5).max(0.0), (y + 0.5).max(0.0));
    let (x1, y1) = (x as usize, y as usize);
    let (fx, fy) = (x - x1 as f32, y - y1 as f32);
    let (w, h) = (img.width() as usize, img.height() as usize);
    let raw = img.as_raw();
    let mix = |a: f32, b: f32, f: f32| a + (b - a) * f;
    // Pixels x1 - 1 and x1, rows y1 - 1 and y1
    if x1 >= 1 && y1 >= 1 && x1 < w && y1 < h {
        let i = y1 * w + x1;
        let (above, below) = (&raw[i - w - 1..=i - w], &raw[i - 1..=i]);
        let row = |r: &[u8]| mix(r[0] as f32, r[1] as f32, fx);
        return mix(row(above), row(below), fy);
    }
    let at = |x: usize, y: usize| {
        if x == 0 || y == 0 || x > w || y > h {
            255.0
        } else {
            raw[(y - 1) * w + x - 1] as f32
        }
    };
    mix(
        mix(at(x1, y1), at(x1 + 1, y1), fx),
        mix(at(x1, y1 + 1), at(x1 + 1, y1 + 1), fx),
        fy,
    )
}

#[cfg(test)]
mod tests {
    use super::rounded;

    #[test]
    fn rounds_like_the_library() {
        for k in 0..=255 * 64 {
            let v = k as f32 / 64.0;
            for v in [v.next_down().max(0.0), v, v.next_up().min(255.0)] {
                assert_eq!(rounded(v), v.round() as u8, "{v}");
            }
        }
    }
}

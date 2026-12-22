//! Overlay-Bilder zur Sichtkontrolle.

use crate::staff::Staff;
use image::{GrayImage, Rgb, RgbImage};

const LINE_COLORS: [[u8; 3]; 2] = [[230, 30, 60], [20, 110, 230]];
const END_COLOR: [u8; 3] = [0, 160, 70];

/// Zeichnet erkannte Linien (Systeme abwechselnd rot/blau) und Systemenden (grün) auf die Seite.
pub fn draw_staves(page: &GrayImage, staves: &[Staff]) -> RgbImage {
    let mut out = RgbImage::from_fn(page.width(), page.height(), |x, y| {
        // Aufgehellt, damit die Farben auch auf schwarzer Tinte sichtbar sind.
        Rgb([128 + page.get_pixel(x, y)[0] / 2; 3])
    });
    let mut put = |x: f32, y: f32, c: [u8; 3]| {
        if x >= 0.0 && y >= 0.0 && x < page.width() as f32 && y < page.height() as f32 {
            out.put_pixel(x as u32, y as u32, Rgb(c));
        }
    };
    for (i, staff) in staves.iter().enumerate() {
        for x in staff.x0.max(0.0) as u32..=staff.x1 as u32 {
            let x = x as f32 + 0.5;
            for line in &staff.lines {
                put(x, line.y_at(x), LINE_COLORS[i % 2]);
            }
        }
        for x in [staff.x0, staff.x1] {
            let s = staff.spacing_at(x);
            let (top, bottom) = (staff.y_at(-3.0, x), staff.y_at(3.0, x));
            let steps = (6.0 * s) as u32;
            for j in 0..=steps {
                let y = top + (bottom - top) * j as f32 / steps as f32;
                put(x - 0.5, y, END_COLOR);
                put(x + 0.5, y, END_COLOR);
            }
        }
    }
    out
}

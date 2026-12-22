//! Testseiten mit bekannter Lösung. Verzerrungen wirken auf Bild und Ground Truth zugleich,
//! deshalb genügt es, die unverzerrten Seiten einzuchecken.

use image::{GrayImage, Luma};
use serde::Deserialize;
use std::path::PathBuf;

pub const FIXTURES: [&str; 4] = ["melody", "lyrics", "piano", "ledger"];

/// Benannte Verzerrungen für die Genauigkeitstests.
pub const CASES: [(&str, fn(Page) -> Page); 12] = [
    ("sauber", |p| p),
    ("150dpi", |p| p.scale(0.75)),
    ("400dpi", |p| p.scale(2.0)),
    ("drehung-5", |p| p.rotate(-5.0)),
    ("drehung-1", |p| p.rotate(-1.0)),
    ("drehung+2", |p| p.rotate(2.0)),
    ("drehung+5", |p| p.rotate(5.0)),
    ("woelbung+30", |p| p.curl(30.0)),
    ("woelbung-60", |p| p.curl(-60.0)),
    ("perspektive", |p| p.perspective(0.25, 0.1, 255)),
    ("scan", |p| p.rotate(0.7).blur(1).noise(12.0, 0.004, 7)),
    ("foto", |p| {
        p.scale(1.5).curl(35.0).perspective(0.15, -0.08, 70).blur(1).shadow(235.0, 90.0).noise(5.0, 0.0, 3)
    }),
];

/// Seite mit den wahren Notenlinien.
#[derive(Clone)]
pub struct Page {
    pub image: GrayImage,
    pub staves: Vec<TruthStaff>,
}

/// Fünf Linien von oben nach unten, je als dichte Punktfolge von links nach rechts.
#[derive(Clone)]
pub struct TruthStaff {
    pub lines: Vec<Vec<(f32, f32)>>,
}

#[derive(Deserialize)]
struct Json {
    staves: Vec<JsonStaff>,
}

#[derive(Deserialize)]
struct JsonStaff {
    x0: f32,
    x1: f32,
    ys: [f32; 5],
}

pub fn fixture_path(name: &str, ext: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../testdata/fixtures/{name}.{ext}"))
}

pub fn load(name: &str) -> Page {
    let image = image::open(fixture_path(name, "png")).expect("Fixture-Bild").into_luma8();
    let json = std::fs::read_to_string(fixture_path(name, "json")).expect("Fixture-JSON");
    let truth: Json = serde_json::from_str(&json).expect("gültiges JSON");
    let staves = truth
        .staves
        .iter()
        .map(|s| {
            let n = ((s.x1 - s.x0) / 5.0).ceil() as usize;
            let line = |y: f32| (0..=n).map(|i| (s.x0 + (s.x1 - s.x0) * i as f32 / n as f32, y)).collect();
            TruthStaff { lines: s.ys.iter().map(|&y| line(y)).collect() }
        })
        .collect();
    Page { image, staves }
}

/// Zufallsgenerator für reproduzierbares Rauschen (xorshift).
struct Rng(u64);

impl Rng {
    fn uniform(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Näherungsweise normalverteilt, σ = 1.
    fn normal(&mut self) -> f32 {
        ((0..12).map(|_| self.uniform()).sum::<f32>()) - 6.0
    }
}

impl Page {
    /// Tastet die Seite neu ab. `source` bildet Zielpunkte auf Quellpunkte ab und muss glatt und
    /// umkehrbar sein; `background` füllt alles außerhalb der Seite.
    pub fn warp(&self, width: u32, height: u32, background: u8, source: impl Fn(f32, f32) -> (f32, f32)) -> Page {
        let image = GrayImage::from_fn(width, height, |x, y| {
            let (sx, sy) = source(x as f32 + 0.5, y as f32 + 0.5);
            Luma([sample(&self.image, sx, sy, background as f32).round() as u8])
        });
        let map = |&(x, y): &(f32, f32)| invert(&source, x, y, width, height);
        let staves = self
            .staves
            .iter()
            .map(|s| TruthStaff { lines: s.lines.iter().map(|l| l.iter().map(map).collect()).collect() })
            .collect();
        Page { image, staves }
    }

    pub fn scale(&self, factor: f32) -> Page {
        let (w, h) = self.image.dimensions();
        self.warp((w as f32 * factor) as u32, (h as f32 * factor) as u32, 255, |x, y| (x / factor, y / factor))
    }

    /// Drehung um die Seitenmitte auf vergrößerter Fläche.
    pub fn rotate(&self, degrees: f32) -> Page {
        let (w, h) = (self.image.width() as f32, self.image.height() as f32);
        let (sin, cos) = degrees.to_radians().sin_cos();
        let (nw, nh) = (w * cos + h * sin.abs(), h * cos + w * sin.abs());
        self.warp(nw as u32, nh as u32, 255, move |x, y| {
            let (dx, dy) = (x - nw / 2.0, y - nh / 2.0);
            (cos * dx + sin * dy + w / 2.0, -sin * dx + cos * dy + h / 2.0)
        })
    }

    /// Schräg von unten fotografiert: Der obere Rand erscheint um `strength` schmaler. `tilt` kippt seitlich.
    pub fn perspective(&self, strength: f32, tilt: f32, background: u8) -> Page {
        let (w, h) = (self.image.width() as f32, self.image.height() as f32);
        self.warp(w as u32, h as u32, background, move |x, y| {
            let (u, v) = (x / w - 0.5, y / h - 0.5);
            let d = 1.0 + strength * v + tilt * u;
            // 1,08: etwas Rand, damit nichts aus dem Bild ragt.
            (((1.08 + strength / 2.0) * u / d + 0.5) * w, ((1.08 + strength / 2.0) * v / d + 0.5) * h)
        })
    }

    /// Gewölbte Buchseite: Zeilen biegen sich um bis zu `amplitude` Pixel, unten stärker als oben.
    pub fn curl(&self, amplitude: f32) -> Page {
        let (w, h) = (self.image.width() as f32, self.image.height() as f32);
        let pad = amplitude.abs() * 1.5;
        self.warp(w as u32, (h + 2.0 * pad) as u32, 255, move |x, y| {
            let bend = (std::f32::consts::PI * (x / w).powf(1.6)).sin();
            (x, y - pad - amplitude * bend * (0.4 + 0.6 * y / h))
        })
    }

    pub fn blur(&self, radius: i32) -> Page {
        let (w, h) = (self.image.width() as i32, self.image.height() as i32);
        let pass = |img: &GrayImage, dx: i32, dy: i32| {
            GrayImage::from_fn(w as u32, h as u32, |x, y| {
                let sum: u32 = (-radius..=radius)
                    .map(|i| {
                        let px = (x as i32 + i * dx).clamp(0, w - 1) as u32;
                        let py = (y as i32 + i * dy).clamp(0, h - 1) as u32;
                        img.get_pixel(px, py)[0] as u32
                    })
                    .sum();
                Luma([(sum / (2 * radius + 1) as u32) as u8])
            })
        };
        Page { image: pass(&pass(&self.image, 1, 0), 0, 1), staves: self.staves.clone() }
    }

    /// Gauß-Rauschen plus vereinzelte schwarze und weiße Störpixel.
    pub fn noise(&self, sigma: f32, speckle: f32, seed: u64) -> Page {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut out = self.clone();
        for p in out.image.pixels_mut() {
            let r = rng.uniform();
            p[0] = if r < speckle / 2.0 {
                0
            } else if r < speckle {
                255
            } else {
                (p[0] as f32 + sigma * rng.normal()).clamp(0.0, 255.0) as u8
            };
        }
        out
    }

    /// Papierhelligkeit fällt diagonal von `bright` auf `dark` ab; Tinte wird grau statt schwarz.
    pub fn shadow(&self, bright: f32, dark: f32) -> Page {
        let (w, h) = (self.image.width() as f32, self.image.height() as f32);
        let mut out = self.clone();
        for (x, y, p) in out.image.enumerate_pixels_mut() {
            let light = bright + (dark - bright) * (x as f32 / w + y as f32 / h) / 2.0;
            p[0] = (light * (0.25 + 0.75 * p[0] as f32 / 255.0)) as u8;
        }
        out
    }
}

/// Newton-Verfahren mit numerischer Ableitung: findet p mit source(p) = (x, y).
fn invert(source: &impl Fn(f32, f32) -> (f32, f32), x: f32, y: f32, w: u32, h: u32) -> (f32, f32) {
    let (mut px, mut py) = (w as f32 / 2.0, h as f32 / 2.0);
    for _ in 0..30 {
        let (sx, sy) = source(px, py);
        let (ex, ey) = (sx - x, sy - y);
        if ex.abs() + ey.abs() < 1e-3 {
            break;
        }
        const D: f32 = 1.0;
        let (ax, ay) = source(px + D, py);
        let (bx, by) = source(px, py + D);
        let (a, b, c, d) = ((ax - sx) / D, (bx - sx) / D, (ay - sy) / D, (by - sy) / D);
        let det = a * d - b * c;
        px -= (d * ex - b * ey) / det;
        py -= (a * ey - c * ex) / det;
    }
    (px, py)
}

fn sample(img: &GrayImage, x: f32, y: f32, outside: f32) -> f32 {
    let (x, y) = (x - 0.5, y - 0.5);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let at = |x: f32, y: f32| {
        if x < 0.0 || y < 0.0 || x >= img.width() as f32 || y >= img.height() as f32 {
            outside
        } else {
            img.get_pixel(x as u32, y as u32)[0] as f32
        }
    };
    (at(x0, y0) * (1.0 - fx) + at(x0 + 1.0, y0) * fx) * (1.0 - fy)
        + (at(x0, y0 + 1.0) * (1.0 - fx) + at(x0 + 1.0, y0 + 1.0) * fx) * fy
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Die Wahrheit muss nach jeder Verzerrung noch auf Tinte liegen, sonst messen die Tests Unsinn.
    #[test]
    fn truth_follows_the_image() {
        let page = load("melody");
        let cases = [
            page.clone(),
            page.scale(1.5),
            page.rotate(-4.0),
            page.perspective(0.2, 0.1, 60),
            page.curl(40.0),
        ];
        for (i, page) in cases.iter().enumerate() {
            let points: Vec<_> = page.staves.iter().flat_map(|s| s.lines.iter().flatten()).collect();
            let dark = points
                .iter()
                .filter(|p| sample(&page.image, p.0, p.1, 255.0) < 140.0)
                .count();
            assert!(dark as f32 > 0.97 * points.len() as f32, "Fall {i}: {dark}/{}", points.len());
        }
    }
}

//! Test pages with a known solution. Distortions apply to the image and the ground truth alike,
//! so it is enough to check in the undistorted pages.

pub mod parallel;
pub mod score;

use image::{GrayImage, Luma, imageops};
use serde::Deserialize;
use std::path::{Path, PathBuf};

pub const FIXTURES: [&str; 13] = [
    "melody",
    "lyrics",
    "chords",
    "piano",
    "ledger",
    "rhythm",
    "trio",
    "sonata",
    "slurs",
    "graces",
    "marks",
    "fingers",
    "ornaments",
];

pub type Distortion = fn(Page) -> Page;

/// Named distortions for the accuracy tests.
pub const CASES: [(&str, Distortion); 12] = [
    ("clean", |p| p),
    ("150dpi", |p| p.scale(0.75)),
    ("400dpi", |p| p.scale(2.0)),
    ("rotation-5", |p| p.rotate(-5.0)),
    ("rotation-1", |p| p.rotate(-1.0)),
    ("rotation+2", |p| p.rotate(2.0)),
    ("rotation+5", |p| p.rotate(5.0)),
    ("curl+30", |p| p.curl(30.0)),
    ("curl-60", |p| p.curl(-60.0)),
    ("perspective", |p| p.perspective(0.25, 0.1, 255)),
    ("scan", |p| p.rotate(0.7).blur(1).noise(12.0, 0.004, 7)),
    ("photo", |p| {
        p.scale(1.5)
            .curl(35.0)
            .perspective(0.15, -0.08, 70)
            .blur(1)
            .shadow(235.0, 90.0)
            .noise(5.0, 0.0, 3)
    }),
];

/// Harder ones, to see where the recognition breaks down first. The accuracy tests do not use them.
pub const HARDER: [(&str, Distortion); 10] = [
    ("100dpi", |p| p.scale(0.5)),
    ("blur-2", |p| p.blur(2)),
    ("blur-3", |p| p.blur(3)),
    ("dim", |p| p.blur(1).shadow(150.0, 40.0).noise(4.0, 0.0, 5)),
    ("cast-shadow", |p| p.blur(1).cast_shadow(0.45, 0.02).noise(4.0, 0.0, 5)),
    ("curl+90", |p| p.curl(90.0)),
    ("tilted", |p| p.scale(1.2).rotate(3.0).perspective(0.35, 0.25, 90)),
    ("jpeg", |p| p.scale(0.75).jpeg(25)),
    ("messenger", |p| {
        p.curl(25.0)
            .perspective(0.12, 0.08, 80)
            .scale(0.65)
            .shadow(225.0, 110.0)
            .noise(4.0, 0.0, 9)
            .jpeg(50)
    }),
    ("bad-messenger", |p| {
        p.rotate(-1.5)
            .curl(-40.0)
            .perspective(0.2, -0.1, 60)
            .blur(1)
            .scale(0.6)
            .cast_shadow(0.5, 0.05)
            .shadow(220.0, 100.0)
            .noise(5.0, 0.0, 9)
            .jpeg(40)
    }),
];

/// Page with its true staff lines, notes, rests, barlines, accidentals and dynamics.
#[derive(Clone)]
pub struct Page {
    pub image: GrayImage,
    pub staves: Vec<TruthStaff>,
    pub heads: Vec<TruthHead>,
    pub barlines: Vec<TruthBarline>,
    /// Those of `musicxml` that are on the page. One that goes on in the next line counts twice.
    pub measures: usize,
    pub accidentals: Vec<TruthAccidental>,
    pub rests: Vec<TruthRest>,
    pub dynamics: Vec<TruthDynamic>,
    pub hairpins: Vec<TruthHairpin>,
    pub curves: Vec<TruthCurve>,
    pub articulations: Vec<TruthArticulation>,
    pub signature: Signature,
    /// The original score as MusicXML; it can go on after the page.
    pub musicxml: String,
    /// `false`: accidentals and dynamics have the position of the notes they belong to.
    pub exact: bool,
}

/// Tie or slur between two heads, given by their indices; `None` if that end is not on the page.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct TruthCurve {
    pub kind: TruthCurveKind,
    pub from: Option<usize>,
    pub to: Option<usize>,
    /// `None` if the side is not known.
    pub above: Option<bool>,
    #[serde(default)]
    pub dashed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TruthCurveKind {
    Tie,
    Slur,
}

/// Clefs, key and time signature; they stay the same on the whole page.
#[derive(Clone, Debug, Deserialize)]
pub struct Signature {
    /// Of the staves of a system from top to bottom: "G", "F" or "C".
    pub clefs: Vec<String>,
    /// Number of sharps, negative for flats.
    pub fifths: i32,
    pub beats: u32,
    pub beat_type: u32,
}

/// Center of a rest.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct TruthRest {
    pub staff: usize,
    /// 1 = whole, 4 = quarter, ...
    pub value: u32,
    pub dots: u32,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TruthSign {
    Flat,
    Natural,
    Sharp,
}

/// Accidental of a note or a key signature; `y` is the height of the pitch.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct TruthAccidental {
    pub staff: usize,
    pub step: i32,
    pub kind: TruthSign,
    pub x: f32,
    pub y: f32,
}

/// Crescendo or diminuendo, with both ends of the line in its middle.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct TruthHairpin {
    /// It is a crescendo.
    pub opens: bool,
    pub from: (f32, f32),
    pub to: (f32, f32),
}

/// Center of an accent, a staccato dot and the like. `kind`: "accent", "staccato", "tenuto", "marcato" or "fermata".
#[derive(Clone, Debug, Deserialize)]
pub struct TruthArticulation {
    pub kind: String,
    pub x: f32,
    pub y: f32,
}

/// Center of a dynamic mark such as "mf".
#[derive(Clone, Debug, Deserialize)]
pub struct TruthDynamic {
    pub mark: String,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TruthBar {
    Single,
    Double,
    Final,
    RepeatStart,
    RepeatEnd,
}

/// Center of a barline on the middle line of its staff.
#[derive(Clone, Copy, Debug)]
pub struct TruthBarline {
    pub staff: usize,
    pub kind: TruthBar,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TruthKind {
    Filled,
    Hollow,
    Whole,
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub struct TruthHead {
    /// Index of the staff, counted from the top.
    pub staff: usize,
    /// Half staff spacings above the middle line.
    pub step: i32,
    pub kind: TruthKind,
    /// Note value, 4 = quarter, and number of dots.
    pub value: u32,
    pub dots: u32,
    /// Only for grace notes.
    #[serde(default)]
    pub grace: Option<TruthGrace>,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TruthGrace {
    Plain,
    Slash,
}

/// Five lines from top to bottom, each as a dense point sequence from left to right.
#[derive(Clone, Deserialize)]
pub struct TruthStaff {
    pub lines: Vec<Vec<(f32, f32)>>,
}

#[derive(Deserialize)]
struct Json {
    signature: Signature,
    staves: Vec<JsonStaff>,
    heads: Vec<TruthHead>,
    barlines: Vec<JsonBarline>,
    accidentals: Vec<TruthAccidental>,
    rests: Vec<TruthRest>,
    dynamics: Vec<TruthDynamic>,
    hairpins: Vec<TruthHairpin>,
    curves: Vec<TruthCurve>,
    /// Only on pages that have some.
    #[serde(default)]
    articulations: Vec<TruthArticulation>,
}

#[derive(Deserialize)]
struct JsonBarline {
    staff: usize,
    kind: TruthBar,
    x: f32,
}

#[derive(Deserialize)]
struct RealMeasure {
    system: usize,
    /// "open": the measure goes on in the next system.
    bar: String,
    x1: f32,
    /// Repeat sign after the clef
    start: Option<f32>,
}

#[derive(Deserialize)]
struct RealStaves {
    /// Quarter turns clockwise until the photo is upright.
    #[serde(default)]
    turn: u32,
    staves: Vec<TruthStaff>,
}

#[derive(Deserialize)]
struct RealPositions {
    signature: Signature,
    measures: Vec<RealMeasure>,
    heads: Vec<RealHead>,
    accidentals: Vec<TruthAccidental>,
    rests: Vec<TruthRest>,
    dynamics: Vec<TruthDynamic>,
    curves: Vec<TruthCurve>,
}

#[derive(Deserialize)]
struct RealHead {
    #[serde(rename = "staffIndex")]
    staff: usize,
    step: i32,
    kind: TruthKind,
    value: u32,
    dots: u32,
    x: f32,
    y: f32,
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

/// The pages of the piece in which staves come and go, and its score.
pub fn load_document() -> (Vec<GrayImage>, String) {
    let page = |name| {
        image::open(fixture_path(name, "png"))
            .expect("fixture image")
            .into_luma8()
    };
    let score = std::fs::read_to_string(fixture_path("duet", "musicxml")).expect("fixture score");
    (["duet-1", "duet-2"].map(page).to_vec(), score)
}

pub fn load(name: &str) -> Page {
    let image = image::open(fixture_path(name, "png"))
        .expect("fixture image")
        .into_luma8();
    let json = std::fs::read_to_string(fixture_path(name, "json")).expect("Fixture-JSON");
    let truth: Json = serde_json::from_str(&json).expect("valid JSON");
    let staves = truth
        .staves
        .iter()
        .map(|s| {
            let n = ((s.x1 - s.x0) / 5.0).ceil() as usize;
            let line = |y: f32| {
                (0..=n)
                    .map(|i| (s.x0 + (s.x1 - s.x0) * i as f32 / n as f32, y))
                    .collect()
            };
            TruthStaff {
                lines: s.ys.iter().map(|&y| line(y)).collect(),
            }
        })
        .collect();
    let barlines: Vec<TruthBarline> = truth
        .barlines
        .iter()
        .map(|b| {
            let ys = &truth.staves[b.staff].ys;
            TruthBarline {
                staff: b.staff,
                kind: b.kind,
                x: b.x,
                y: ys[2],
            }
        })
        .collect();
    Page {
        image,
        staves,
        heads: truth.heads,
        measures: barlines.len() / truth.signature.clefs.len(),
        barlines,
        accidentals: truth.accidentals,
        rests: truth.rests,
        dynamics: truth.dynamics,
        hairpins: truth.hairpins,
        curves: truth.curves,
        articulations: truth.articulations,
        signature: truth.signature,
        musicxml: std::fs::read_to_string(fixture_path(name, "musicxml")).expect("fixture MusicXML"),
        exact: true,
    }
}

/// Manually verified real pages from `testdata/private` (a separate, private repo). Empty without access.
pub fn load_real() -> Vec<(String, Page)> {
    load_private(|dir| Some(dir.join("staves.json")).filter(|f| f.exists()))
}

/// Real pages whose transcription nobody has verified yet, as last built by `build-truth.mjs`.
pub fn load_drafts() -> Vec<(String, Page)> {
    load_private(|dir| Some(dir.join("build/staves.json")).filter(|f| f.exists() && !dir.join("staves.json").exists()))
}

/// `lines` tells the file with the staves of a page, if it is wanted.
fn load_private(lines: impl Fn(&Path) -> Option<PathBuf>) -> Vec<(String, Page)> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/private");
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut pages: Vec<(String, Page)> = entries
        .filter_map(|e| Some(e.ok()?.path()))
        .filter_map(|dir| Some((lines(&dir)?, dir)))
        .map(|(lines, dir)| {
            let read = |file: &str| std::fs::read_to_string(dir.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
            let staves: RealStaves = serde_json::from_str(&read(lines.to_str().unwrap())).expect("staves.json");
            let positions: RealPositions = serde_json::from_str(&read("positions.json")).expect("positions.json");
            let heads = positions
                .heads
                .iter()
                .map(|h| TruthHead {
                    staff: h.staff,
                    step: h.step,
                    kind: h.kind,
                    value: h.value,
                    dots: h.dots,
                    grace: None,
                    x: h.x,
                    y: h.y,
                })
                .collect();
            // Barlines run through all staves of a system.
            let systems = positions.measures.iter().map(|m| m.system + 1).max().unwrap_or(1);
            let per_system = staves.staves.len() / systems;
            let barlines = positions
                .measures
                .iter()
                .flat_map(|m| {
                    let kind = serde_json::from_value(m.bar.clone().into()).ok();
                    let start = m.start.map(|x| (TruthBar::RepeatStart, x));
                    start
                        .into_iter()
                        .chain(kind.map(|k| (k, m.x1)))
                        .map(move |b| (m.system, b))
                })
                .flat_map(|(system, b)| (0..per_system).map(move |i| (system * per_system + i, b)))
                .map(|(staff, (kind, x))| {
                    let middle = &staves.staves[staff].lines[2];
                    let near = middle.iter().min_by(|a, b| (a.0 - x).abs().total_cmp(&(b.0 - x).abs()));
                    TruthBarline {
                        staff,
                        kind,
                        x,
                        y: near.expect("line").1,
                    }
                })
                .collect();
            let image = image::open(dir.join("page.jpg")).expect("page.jpg").into_luma8();
            let image = match staves.turn {
                0 => image,
                1 => imageops::rotate90(&image),
                2 => imageops::rotate180(&image),
                _ => imageops::rotate270(&image),
            };
            let name = dir.file_name().unwrap().to_string_lossy().into_owned();
            (
                name,
                Page {
                    image,
                    staves: staves.staves,
                    heads,
                    barlines,
                    measures: positions.measures.len(),
                    accidentals: positions.accidentals,
                    rests: positions.rests,
                    dynamics: positions.dynamics,
                    hairpins: Vec::new(),
                    curves: positions.curves,
                    articulations: Vec::new(),
                    signature: positions.signature,
                    musicxml: read("truth.musicxml"),
                    exact: false,
                },
            )
        })
        .collect();
    pages.sort_by(|a, b| a.0.cmp(&b.0));
    pages
}

/// Random generator for reproducible noise (xorshift).
struct Rng(u64);

impl Rng {
    fn uniform(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Approximately normally distributed, σ = 1.
    fn normal(&mut self) -> f32 {
        ((0..12).map(|_| self.uniform()).sum::<f32>()) - 6.0
    }
}

impl Page {
    /// Resamples the page. `source` maps target points to source points and has to be smooth and
    /// invertible; `background` fills everything outside the page.
    pub fn warp(&self, width: u32, height: u32, background: u8, source: impl Fn(f32, f32) -> (f32, f32)) -> Page {
        let image = GrayImage::from_fn(width, height, |x, y| {
            let (sx, sy) = source(x as f32 + 0.5, y as f32 + 0.5);
            Luma([sample(&self.image, sx, sy, background as f32).round() as u8])
        });
        let map = |&(x, y): &(f32, f32)| invert(&source, x, y, width, height);
        let staves = self
            .staves
            .iter()
            .map(|s| TruthStaff {
                lines: s.lines.iter().map(|l| l.iter().map(map).collect()).collect(),
            })
            .collect();
        let heads = self
            .heads
            .iter()
            .map(|h| {
                let (x, y) = map(&(h.x, h.y));
                TruthHead { x, y, ..*h }
            })
            .collect();
        let barlines = self
            .barlines
            .iter()
            .map(|b| {
                let (x, y) = map(&(b.x, b.y));
                TruthBarline { x, y, ..*b }
            })
            .collect();
        let accidentals = self
            .accidentals
            .iter()
            .map(|a| {
                let (x, y) = map(&(a.x, a.y));
                TruthAccidental { x, y, ..*a }
            })
            .collect();
        let rests = self
            .rests
            .iter()
            .map(|r| {
                let (x, y) = map(&(r.x, r.y));
                TruthRest { x, y, ..*r }
            })
            .collect();
        let hairpins = self.hairpins.iter().map(|h| TruthHairpin {
            from: map(&h.from),
            to: map(&h.to),
            ..*h
        });
        let hairpins = hairpins.collect();
        let dynamics = self
            .dynamics
            .iter()
            .map(|d| {
                let (x, y) = map(&(d.x, d.y));
                TruthDynamic {
                    x,
                    y,
                    mark: d.mark.clone(),
                }
            })
            .collect();
        Page {
            image,
            staves,
            heads,
            barlines,
            measures: self.measures,
            accidentals,
            rests,
            dynamics,
            hairpins,
            curves: self.curves.clone(),
            articulations: self
                .articulations
                .iter()
                .map(|a| {
                    let (x, y) = map(&(a.x, a.y));
                    TruthArticulation {
                        x,
                        y,
                        kind: a.kind.clone(),
                    }
                })
                .collect(),
            signature: self.signature.clone(),
            musicxml: self.musicxml.clone(),
            exact: self.exact,
        }
    }

    pub fn scale(&self, factor: f32) -> Page {
        let (w, h) = self.image.dimensions();
        self.warp((w as f32 * factor) as u32, (h as f32 * factor) as u32, 255, |x, y| {
            (x / factor, y / factor)
        })
    }

    /// Rotation around the page center on an enlarged canvas.
    pub fn rotate(&self, degrees: f32) -> Page {
        let (w, h) = (self.image.width() as f32, self.image.height() as f32);
        let (sin, cos) = degrees.to_radians().sin_cos();
        let (nw, nh) = (w * cos + h * sin.abs(), h * cos + w * sin.abs());
        self.warp(nw as u32, nh as u32, 255, move |x, y| {
            let (dx, dy) = (x - nw / 2.0, y - nh / 2.0);
            (cos * dx + sin * dy + w / 2.0, -sin * dx + cos * dy + h / 2.0)
        })
    }

    /// Photographed at an angle from below: the top edge appears narrower by `strength`. `tilt` tips it sideways.
    pub fn perspective(&self, strength: f32, tilt: f32, background: u8) -> Page {
        let (w, h) = (self.image.width() as f32, self.image.height() as f32);
        self.warp(w as u32, h as u32, background, move |x, y| {
            let (u, v) = (x / w - 0.5, y / h - 0.5);
            let d = 1.0 + strength * v + tilt * u;
            // 1.08: a bit of margin, so that nothing sticks out of the image.
            (
                ((1.08 + strength / 2.0) * u / d + 0.5) * w,
                ((1.08 + strength / 2.0) * v / d + 0.5) * h,
            )
        })
    }

    /// Curved book page: rows bend by up to `amplitude` pixels, more at the bottom than at the top.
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
        Page {
            image: pass(&pass(&self.image, 1, 0), 0, 1),
            ..self.clone()
        }
    }

    /// Gaussian noise plus occasional black and white specks.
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

    /// The paper brightness falls diagonally from `bright` to `dark`; ink turns gray instead of black.
    pub fn shadow(&self, bright: f32, dark: f32) -> Page {
        let (w, h) = (self.image.width() as f32, self.image.height() as f32);
        let mut out = self.clone();
        for (x, y, p) in out.image.enumerate_pixels_mut() {
            let light = bright + (dark - bright) * (x as f32 / w + y as f32 / h) / 2.0;
            p[0] = (light * (0.25 + 0.75 * p[0] as f32 / 255.0)) as u8;
        }
        out
    }

    /// The shadow of a hand or a phone lies across the page. `light`: what is left of the light within it, `edge`: width
    /// of its soft edge in relation to the page.
    pub fn cast_shadow(&self, light: f32, edge: f32) -> Page {
        let (w, h) = (self.image.width() as f32, self.image.height() as f32);
        let mut out = self.clone();
        for (x, y, p) in out.image.enumerate_pixels_mut() {
            let (u, v) = (x as f32 / w, y as f32 / h);
            let across = v - 0.35 - 0.3 * u + 0.03 * (9.0 * u).sin();
            let inside = (across / edge).clamp(0.0, 1.0) * ((0.4 - across) / edge).clamp(0.0, 1.0);
            p[0] = (p[0] as f32 * (1.0 - (1.0 - light) * inside)) as u8;
        }
        out
    }

    /// Saved with losses, as messengers do.
    pub fn jpeg(&self, quality: u8) -> Page {
        let mut file = Vec::new();
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut file, quality);
        self.image.write_with_encoder(encoder).expect("encode");
        let image = image::load_from_memory(&file).expect("decode").to_luma8();
        Page { image, ..self.clone() }
    }
}

/// Newton's method with a numerical derivative: finds p with source(p) = (x, y).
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

    /// After every distortion the truth still has to lie on ink, otherwise the tests measure nonsense.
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
            assert!(
                dark as f32 > 0.97 * points.len() as f32,
                "Case {i}: {dark}/{}",
                points.len()
            );
        }
    }
}

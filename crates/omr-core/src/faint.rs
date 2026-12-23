//! Staves of small or pale images. Their lines are thinner than a pixel and hardly darker than the paper, so that no
//! threshold separates them. Here a line is what is darker than the paper right above and below it.

use crate::binarize::{Binarization, BinaryImage, level};
use crate::corrections::Corrections;
use crate::recognize::Recognizer;
use crate::rhythm::{Fit, MeasureCheck};
use crate::runs::{ColumnRuns, estimate_scale};
use crate::signatures::detect_clefs;
use crate::staff::{Polyline, Staff, detect_staves};
use crate::symbols::clean_staves;
use crate::systems::System;
use image::GrayImage;
use image::imageops::{FilterType, resize, rotate90, rotate180, rotate270};

/// Staff spacing that is enough to detect lines reliably.
const GOOD_SPACING: f32 = 11.0;

/// All staves of an upright page. `level`: see [`crate::binarize::level`].
pub fn find_staves(image: &GrayImage, level: &GrayImage) -> Vec<Staff> {
    let bin = BinaryImage::from_level(level);
    let plain = joined(detect_staves(&bin));
    if is_complete(&plain) {
        return plain;
    }
    let Some(scale) = estimate_scale(&ColumnRuns::new(&bin)) else {
        return plain;
    };
    let zoom = (GOOD_SPACING / scale.spacing).ceil().clamp(1.0, 4.0);
    let found = detect_staves(&thin_lines(image, level, scale.spacing, zoom as u32));
    let found = joined(found.into_iter().map(|s| shrunk(s, zoom)).collect());
    if length(&found) > 1.02 * length(&plain) {
        found
    } else {
        plain
    }
}

/// Total length of the staves, as far as there is ink.
pub(crate) fn length(staves: &[Staff]) -> f32 {
    staves.iter().map(|s| (s.x1 - s.x0) * s.confidence).sum()
}

/// Are there several staves of the same length without gaps? Then nothing is missing.
fn is_complete(staves: &[Staff]) -> bool {
    let longest = staves.iter().map(|s| s.x1 - s.x0).fold(0.0, f32::max);
    staves.len() > 1
        && staves
            .iter()
            .all(|s| s.confidence > 0.97 && s.x1 - s.x0 > 0.85 * longest)
}

/// Joins staves that continue each other after a short gap.
fn joined(mut staves: Vec<Staff>) -> Vec<Staff> {
    const MAX_GAP: f32 = 4.0;
    let continues = |a: &Staff, b: &Staff| {
        let s = a.spacing_at(a.x1);
        let x = (a.x1 + b.x0) / 2.0;
        (-0.5 * s..MAX_GAP * s).contains(&(b.x0 - a.x1))
            && (a.center_y(x) - b.center_y(x)).abs() < 0.6 * s
            && (b.spacing_at(b.x0) / s - 1.0).abs() < 0.15
    };
    let pair = |all: &[Staff]| {
        let pairs = (0..all.len()).flat_map(|i| (0..all.len()).map(move |j| (i, j)));
        pairs.into_iter().find(|&(i, j)| i != j && continues(&all[i], &all[j]))
    };
    while let Some((i, j)) = pair(&staves) {
        let b = staves[j].clone();
        let a = &mut staves[i];
        let (la, lb) = (a.x1 - a.x0, b.x1 - b.x0);
        for (l, m) in a.lines.iter_mut().zip(b.lines) {
            let end = l.points.last().map_or(0.0, |p| p.0);
            l.points.extend(m.points.into_iter().filter(|p| p.0 > end + 0.1));
        }
        let end = a.spacing.last().map_or(0.0, |p| p.0);
        a.spacing.extend(b.spacing.into_iter().filter(|p| p.0 > end + 0.1));
        a.confidence = (la * a.confidence + lb * b.confidence) / (la + lb);
        a.x1 = b.x1;
        staves.remove(j);
    }
    staves
}

/// How often the page has to be turned clockwise by 90 degrees to be upright (0..4).
pub fn turns(image: &GrayImage) -> u32 {
    /// Clefs that decide on their own are this much better than those of the page upside down.
    const MIN_RATIO: f32 = 2.0;
    /// So many measures do not add up by chance.
    const CLEAR_FIT: usize = 8;
    let staves = |image: &GrayImage| {
        let level = level(image, Binarization::Auto);
        let staves = joined(detect_staves(&BinaryImage::from_level(&level)));
        (level, staves)
    };
    let (_, across) = staves(image);
    // The staves of a normal page cover several times its width.
    if length(&across) > 1.2 * image.width() as f32 {
        return 0;
    }
    let turned = rotate90(image);
    let (level, up) = staves(&turned);
    if length(&up) < 1.5 * length(&across) || length(&up) < 0.5 * turned.width() as f32 {
        return 0;
    }
    // Staves look the same upside down, but the clefs do not.
    let clefs = |level: &GrayImage, staves: &[Staff]| -> f32 {
        let views = clean_staves(level, staves);
        #[allow(clippy::single_range_in_vec_init)] // each staff is a part of its own
        let single: Vec<System> = (0..views.len())
            .map(|i| System {
                staves: i..i + 1,
                parts: vec![i..i + 1],
            })
            .collect();
        detect_clefs(&views, &single).iter().map(|c| c.score).sum()
    };
    let (w, h) = (turned.width() as f32, turned.height() as f32);
    let flipped: Vec<Staff> = up.iter().rev().map(|s| flipped(s, w, h)).collect();
    let (a, b) = (clefs(&level, &up), clefs(&rotate180(&level), &flipped));
    let upright = if a.max(b) > MIN_RATIO * a.min(b) {
        a > b
    } else {
        // The clefs are not legible. Upside down, there are hardly any measures that add up. That takes the whole
        // page: parts of it can fit better upside down.
        let fitting = |upright: bool| {
            let page = if upright {
                Recognizer::new(&turned).run(&Corrections::default())
            } else {
                Recognizer::new(&rotate180(&turned)).run(&Corrections::default())
            };
            let fits = |m: &&MeasureCheck| matches!(m.fit, Fit::Exact | Fit::Corrected);
            let fit = page.rhythm.measures.iter().filter(fits).count();
            (fit, page.rhythm.measures.len())
        };
        // If nearly all of them add up the way that is more likely, there is no need to try the other one.
        let likely = a >= b;
        let (fit, all) = fitting(likely);
        if fit >= CLEAR_FIT && 5 * fit >= 4 * all {
            likely
        } else {
            let (other, _) = fitting(!likely);
            fit == other || (fit > other) == likely
        }
    };
    if upright { 1 } else { 3 }
}

/// Turns an image clockwise by 90 degrees, several times.
pub fn turned(image: &GrayImage, turns: u32) -> GrayImage {
    match turns % 4 {
        0 => image.clone(),
        1 => rotate90(image),
        2 => rotate180(image),
        _ => rotate270(image),
    }
}

/// The staff after turning the page upside down.
fn flipped(staff: &Staff, width: f32, height: f32) -> Staff {
    let mut lines = staff.lines.each_ref().map(|l| Polyline {
        points: l.points.iter().rev().map(|p| (width - p.0, height - p.1)).collect(),
    });
    lines.reverse();
    Staff {
        lines,
        spacing: staff.spacing.iter().rev().map(|p| (width - p.0, p.1)).collect(),
        x0: width - staff.x1,
        x1: width - staff.x0,
        ..staff.clone()
    }
}

/// Ink together with everything that is darker than its surroundings above and below, enlarged.
fn thin_lines(image: &GrayImage, leveled: &GrayImage, spacing: f32, zoom: u32) -> BinaryImage {
    const MIN_CONTRAST: f32 = 4.0;
    let size = (image.width() * zoom, image.height() * zoom);
    let enlarge = |i: &GrayImage| {
        if zoom == 1 {
            i.clone()
        } else {
            resize(i, size.0, size.1, FilterType::CatmullRom)
        }
    };
    let (gray, ink) = (enlarge(image), BinaryImage::from_level(&enlarge(leveled)));
    let s = spacing * zoom as f32;
    let (w, h) = (size.0 as usize, size.1 as usize);
    // Along the line, noise cancels out.
    let half = (0.5 * s) as usize;
    let mut smooth = vec![0.0f32; w * h];
    let raw = gray.as_raw();
    let mut sums = vec![0u32; w + 1];
    for y in 0..h {
        for x in 0..w {
            sums[x + 1] = sums[x] + raw[y * w + x] as u32;
        }
        for x in 0..w {
            let (a, b) = (x.saturating_sub(half), (x + half + 1).min(w));
            smooth[y * w + x] = (sums[b] - sums[a]) as f32 / (b - a) as f32;
        }
    }
    let d = (0.3 * s).round().max(2.0) as usize;
    let mut contrast = vec![0.0f32; w * h];
    for y in d..h.saturating_sub(d) {
        for x in 0..w {
            let i = y * w + x;
            contrast[i] = smooth[i - d * w].min(smooth[i + d * w]) - smooth[i];
        }
    }
    // Most of the page is paper, so the usual contrast is noise.
    let mut some: Vec<f32> = contrast.iter().step_by(37).map(|c| c.abs()).collect();
    some.sort_unstable_by(f32::total_cmp);
    let noise = some[some.len() / 2];
    let min = (4.0 * noise).max(MIN_CONTRAST);
    BinaryImage::from_fn(w, h, |x, y| {
        let i = y * w + x;
        // The center of a line has at least half the contrast of its darkest row.
        let peak = || {
            (y.saturating_sub(d / 2)..(y + d / 2 + 1).min(h))
                .map(|v| contrast[v * w + x])
                .fold(0.0, f32::max)
        };
        ink.get(x, y) || (contrast[i] >= min && contrast[i] >= 0.5 * peak())
    })
}

fn shrunk(staff: Staff, zoom: f32) -> Staff {
    let points = |p: &[(f32, f32)]| p.iter().map(|q| (q.0 / zoom, q.1 / zoom)).collect::<Vec<_>>();
    Staff {
        lines: staff.lines.each_ref().map(|l| Polyline {
            points: points(&l.points),
        }),
        spacing: points(&staff.spacing),
        x0: staff.x0 / zoom,
        x1: staff.x1 / zoom,
        thickness: staff.thickness / zoom,
        ..staff
    }
}

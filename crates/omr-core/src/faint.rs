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
    let complete = is_complete(&plain);
    if complete && !plain.iter().any(|s| is_shorter(s, &plain)) {
        return plain;
    }
    let Some(scale) = estimate_scale(&ColumnRuns::new(&bin)) else {
        return plain;
    };
    let zoom = (GOOD_SPACING / scale.spacing).ceil().clamp(1.0, 4.0);
    let found = detect_staves(&thin_lines(image, level, scale.spacing, zoom as u32));
    let found = joined(found.into_iter().map(|s| shrunk(s, zoom)).collect());
    if !complete && length(&found) > 1.02 * length(&plain) {
        found
    } else {
        lengthened(plain, &found)
    }
}

/// How much later a staff begins than others, or how much earlier it ends, if a part may be missing. In staff spacings.
const SHORTER: f32 = 3.0;

fn is_shorter(staff: &Staff, all: &[Staff]) -> bool {
    let far = SHORTER * staff.spacing_at(staff.x0);
    all.iter().any(|o| o.x0 < staff.x0 - far || o.x1 > staff.x1 + far)
}

/// Puts longer ones from `found` in the place of staves whose lines get pale towards an end.
fn lengthened(staves: Vec<Staff>, found: &[Staff]) -> Vec<Staff> {
    const MIN_CONFIDENCE: f32 = 0.9;
    let ends = staves
        .iter()
        .fold((f32::MAX, 0.0f32), |(a, b), s| (a.min(s.x0), b.max(s.x1)));
    let longer = |staff: &Staff| {
        let s = staff.spacing_at(staff.x0);
        let x = (staff.x0 + staff.x1) / 2.0;
        let same = |f: &&Staff| {
            let covers = f.x0 < staff.x0 + s && f.x1 > staff.x1 - s;
            let within = f.x0 > ends.0 - 2.0 * s && f.x1 < ends.1 + 2.0 * s;
            let more = (f.x1 - f.x0) - (staff.x1 - staff.x0) > SHORTER * s;
            covers && within && more && (f.center_y(x) - staff.center_y(x)).abs() < 0.3 * s
        };
        found.iter().filter(same).find(|f| f.confidence >= MIN_CONFIDENCE)
    };
    let one = |s: &Staff| longer(s).filter(|_| is_shorter(s, &staves)).unwrap_or(s).clone();
    staves.iter().map(one).collect()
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
        let is_center = || {
            let mut rows = y.saturating_sub(d / 2)..(y + d / 2 + 1).min(h);
            rows.all(|v| contrast[i] >= 0.5 * contrast[v * w + x])
        };
        ink.get(x, y) || (contrast[i] >= min && is_center())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corrections::{StaffFrame, straight};

    #[test]
    fn staff_whose_lines_get_pale() {
        // Black lines from here on, and pale ones before. The first line of the page is indented.
        let page = |dark_from: u32, pale_from: u32| {
            GrayImage::from_fn(1000, 700, |x, y| {
                let on_line = |top: u32| y >= top && y < top + 50 && (y - top) % 12 < 2;
                image::Luma([match x {
                    ..980 if x >= 100 && on_line(100) => 0,
                    ..980 if x >= dark_from && on_line(300) => 0,
                    ..980 if x >= pale_from && on_line(300) => 205,
                    ..980 if x >= 50 && on_line(500) => 0,
                    _ => 240,
                }])
            })
        };
        let starts_at = |image: &GrayImage, expected: [f32; 3]| {
            let level = level(image, Binarization::Auto);
            let starts: Vec<f32> = find_staves(image, &level).iter().map(|s| s.x0).collect();
            let near = starts.iter().zip(expected).all(|(a, b)| (a - b).abs() < 12.0);
            assert!(starts.len() == 3 && near, "{starts:?} instead of {expected:?}");
        };
        starts_at(&page(160, 50), [100.0, 50.0, 50.0]);
        starts_at(&page(160, 160), [100.0, 160.0, 50.0]);
        // Only the clef is on pale lines.
        starts_at(&page(92, 50), [100.0, 50.0, 50.0]);
    }

    #[test]
    fn longer_staves_replace_only_shorter_ones() {
        let staff = |x0: f32, x1: f32, y: f32| {
            straight(&StaffFrame {
                left: (x0, y, y + 48.0),
                right: (x1, y, y + 48.0),
                single: None,
            })
        };
        let all = vec![
            staff(50.0, 900.0, 100.0),
            staff(200.0, 900.0, 300.0),
            staff(50.0, 900.0, 500.0),
        ];
        let start = |found: Staff| lengthened(all.clone(), &[found])[1].x0;
        assert_eq!(start(staff(52.0, 900.0, 301.0)), 52.0);
        // Another staff, one that ends earlier, and one that is longer than all others
        assert_eq!(start(staff(52.0, 900.0, 310.0)), 200.0);
        assert_eq!(start(staff(52.0, 800.0, 301.0)), 200.0);
        assert_eq!(start(staff(10.0, 900.0, 301.0)), 200.0);
    }
}

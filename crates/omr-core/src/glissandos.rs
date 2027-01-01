//! Words along the slanted line of a glissando, which goes from one note to the next

use std::cell::OnceCell;

use image::{GrayImage, Luma};

use crate::dewarp::sample;
use crate::directions::{Direction, Reader, Reading, Terms, lines};
use crate::heads::NoteHead;
use crate::margin::{Blob, Margin};
use crate::symbols::{CleanStaff, coverage};
use crate::words::Words;

type Point = (f32, f32);

const WORDS: [&str; 4] = ["gliss.", "glissando", "port.", "portamento"];

/// Between two heads of a staff, close to both of them
fn slides(level: &GrayImage, view: &CleanStaff, a: &NoteHead, b: &NoteHead) -> Vec<[Point; 2]> {
    /// Distance of the notes, and of the ends of the line from them
    const WIDTH: (f32, f32) = (3.0, 14.0);
    const BESIDE: f32 = 1.4;
    const REACH: f32 = 1.3;
    /// A flat one is a staff line, a hairpin or a slur, a steep one a stem.
    const SLOPE: (f32, f32) = (0.15, 3.0);
    const THICK: f32 = 0.45;
    const DARK: f32 = 0.35;
    const STEP: f32 = 0.1;
    /// Part of the line that has to be there, and part of it with paper on both sides
    const WHOLE: f32 = 0.95;
    const ALONE: f32 = 0.75;
    let s = view.staff.spacing_at(a.x);
    if !(WIDTH.0 * s..WIDTH.1 * s).contains(&(b.x - a.x)) {
        return Vec::new();
    }
    let dark = |x: f32, y: f32| ink(level, (x, y)) >= DARK;
    // Middles of the thin strokes in a column
    let strokes = |x: f32| {
        let (top, bottom) = (a.y.min(b.y) - s, a.y.max(b.y) + s);
        let (mut out, mut start) = (Vec::new(), None);
        for i in 0..=(bottom - top) as usize {
            let y = top + i as f32;
            match (dark(x, y), start) {
                (true, None) => start = Some(y),
                (false, Some(from)) => {
                    if y - from < 2.0 * THICK * s {
                        out.push((x, (from + y - 1.0) / 2.0));
                    }
                    start = None;
                }
                _ => {}
            }
        }
        out
    };
    let mut out = Vec::new();
    let ends = strokes(b.x - BESIDE * s);
    for p in strokes(a.x + BESIDE * s) {
        for &q in &ends {
            let slope = (q.1 - p.1) / (q.0 - p.0).max(1.0);
            let at = |x: f32| p.1 + slope * (x - p.0);
            let near = |h: &NoteHead| (at(h.x) - h.y).abs() < REACH * s;
            if !(SLOPE.0..SLOPE.1).contains(&slope.abs()) || !near(a) || !near(b) {
                continue;
            }
            let long = (q.0 - p.0).hypot(q.1 - p.1);
            let side = ((p.1 - q.1) / long * THICK * s, (q.0 - p.0) / long * THICK * s);
            let n = (long / (STEP * s)) as usize + 1;
            let place = |i: usize| {
                let x = p.0 + (q.0 - p.0) * i as f32 / n as f32;
                (x, at(x))
            };
            let on = (0..=n).filter(|&i| dark(place(i).0, place(i).1)).count();
            let alone = |i: &usize| {
                let (x, y) = place(*i);
                !dark(x + side.0, y + side.1) && !dark(x - side.0, y - side.1)
            };
            let alone = (0..=n).filter(alone).count();
            if on as f32 >= WHOLE * (n + 1) as f32 && alone as f32 >= ALONE * (n + 1) as f32 {
                out.push([(a.x, at(a.x)), (b.x, at(b.x))]);
            }
        }
    }
    out
}

/// How dark the page is at a place, 0 to 1
fn ink(level: &GrayImage, (x, y): Point) -> f32 {
    1.0 - sample(level, x, y) / 255.0
}

/// The words beside all slanted lines between two notes, turned upright
pub(crate) fn detect_glissandos(level: &GrayImage, views: &[CleanStaff], heads: &[NoteHead]) -> Vec<Direction> {
    /// Height of the paper above or below the line
    const HEIGHT: f32 = 2.6;
    const GAP: f32 = 0.12;
    /// So many pieces at its ends can be something else.
    const OTHERS: usize = 1;
    let reader = OnceCell::new();
    let mut out: Vec<Direction> = Vec::new();
    for (staff, view) in views.iter().enumerate().filter(|v| !v.1.written) {
        let mut own: Vec<&NoteHead> = heads.iter().filter(|h| h.staff == staff).collect();
        own.sort_by(|a, b| a.x.total_cmp(&b.x));
        let mut found: Vec<[Point; 2]> = Vec::new();
        for (i, a) in own.iter().enumerate() {
            for b in &own[i + 1..] {
                for line in slides(level, view, a, b) {
                    let same =
                        |o: &[Point; 2]| (0..2).all(|k| (o[k].0 - line[k].0).hypot(o[k].1 - line[k].1) < view.spacing);
                    if !found.iter().any(same) {
                        found.push(line);
                    }
                }
            }
        }
        for [p, q] in found {
            let (zoom, s) = (view.spacing / view.staff.spacing_at(p.0), view.spacing);
            let long = (q.0 - p.0).hypot(q.1 - p.1);
            let along = ((q.0 - p.0) / long / zoom, (q.1 - p.1) / long / zoom);
            for top in [-GAP - HEIGHT, GAP] {
                let to_page = |x: f32, y: f32| {
                    let y = top * s + y;
                    (p.0 + x * along.0 - y * along.1, p.1 + x * along.1 + y * along.0)
                };
                let (width, height) = ((long * zoom) as u32, (HEIGHT * s) as u32);
                let strip = GrayImage::from_fn(width, height, |x, y| {
                    let (x, y) = to_page(x as f32, y as f32);
                    Luma([sample(level, x, y) as u8])
                });
                let m = Margin {
                    staff,
                    top: 0.0,
                    width: width as usize,
                    height: height as usize,
                    ink: coverage(&strip, s),
                    spacing: s,
                    is_cut: false,
                };
                let reader = reader.get_or_init(|| {
                    Reader::with(Terms {
                        words: WORDS.map(str::to_string).to_vec(),
                        capitals: Vec::new(),
                        between: Vec::new(),
                        initials: Vec::new(),
                    })
                });
                // What touches an edge away from the line goes on outside, such as another word.
                let mut pieces = m.blobs();
                let inside = |b: &Blob| if top < 0.0 { b.y0 > 0 } else { b.y1 < m.height };
                pieces.retain(|b| b.x0 > 0 && b.x1 < m.width && inside(b));
                for w in lines(&pieces, s).iter().flatten() {
                    // The stem of a note beside it can look like its first or last letter.
                    let n = w.letters.len();
                    let parts = (0..=OTHERS).flat_map(|k| (0..=OTHERS).map(move |l| (k, l)));
                    let read = parts.filter(|(k, l)| k + l + 3 <= n).filter_map(|(k, l)| {
                        let w = Words::new(&w.letters[k..n - l])?;
                        let r = reader.read(&m, &w).filter(Reading::is_clear)?;
                        Some((w, r))
                    });
                    let Some((w, r)) = read.max_by(|a, b| a.1.quality().total_cmp(&b.1.quality())) else {
                        continue;
                    };
                    let b = w.all;
                    let corners = [(b.x0, b.y0), (b.x1, b.y0), (b.x0, b.y1), (b.x1, b.y1)]
                        .map(|c| to_page(c.0 as f32, c.1 as f32));
                    let edge =
                        |f: fn(f32, f32) -> f32, k: fn(&Point) -> f32| corners.iter().map(k).reduce(f).unwrap_or(0.0);
                    let (x0, x1) = (edge(f32::min, |c| c.0), edge(f32::max, |c| c.0));
                    let (y0, y1) = (edge(f32::min, |c| c.1), edge(f32::max, |c| c.1));
                    out.push(Direction {
                        staff,
                        text: r.text.clone(),
                        x: (x0 + x1) / 2.0,
                        y: (y0 + y1) / 2.0,
                        half_width: (x1 - x0) / 2.0,
                        half_height: (y1 - y0) / 2.0,
                        score: r.score,
                        framed: false,
                        manual: false,
                    });
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::Drawing;
    use crate::heads::Known;
    use crate::heads::detect_heads;
    use crate::letters::fonts;

    /// "gliss." above a line from one note to the next, all of it slanted
    fn read(line: bool, text: &str, beside: bool) -> Vec<Direction> {
        let mut page = Drawing::staff();
        let (a, b) = ((400.0, page.y(6)), (570.0, page.y(11)));
        page.head(a.0, 6, 1.0);
        page.head(b.0, 11, 1.0);
        page.stem(a.0, 6, 1.0, a.1 + 60.0);
        page.stem(b.0, 11, 1.0, b.1 - 50.0);
        if line {
            page.line((a.0 + 20.0, a.1 - 9.0), (b.0 - 20.0, b.1 + 9.0), 2.5);
        }
        // The end of another word above it
        if beside {
            for x in [20.0, 28.0] {
                page.line((a.0 + x, a.1 - 110.0), (a.0 + x, a.1 - 26.0), 3.0);
            }
        }
        let mut level = page.level();
        let long = (b.0 - a.0).hypot(b.1 - a.1);
        let along = ((b.0 - a.0) / long, (b.1 - a.1) / long);
        let font = &fonts()[1];
        let mut left = 40.0;
        for c in text.chars() {
            const ZOOM: f32 = 1.5;
            let l = font.iter().find(|l| l.char == c).expect("a letter of the font");
            let shape = GrayImage::from_fn(l.width as u32, (l.ink.len() / l.width) as u32, |x, y| {
                Luma([255 - (255.0 * l.ink[y as usize * l.width + x as usize]) as u8])
            });
            for (x, y, pixel) in level.enumerate_pixels_mut() {
                let (dx, dy) = (x as f32 - a.0, y as f32 - a.1);
                let (u, v) = (dx * along.0 + dy * along.1 - left, dy * along.0 - dx * along.1 + 14.0);
                let gray = sample(&shape, u / ZOOM, v / ZOOM + l.top as f32);
                pixel[0] = pixel[0].min(gray as u8);
            }
            left += ZOOM * (l.width + 1) as f32;
        }
        let views = page.views();
        let heads = detect_heads(&views, &Known::default());
        detect_glissandos(&level, &views, &heads)
    }

    #[test]
    fn slanted_word_at_a_glissando() {
        let found = read(true, "gliss.", false);
        assert_eq!(found.iter().map(|d| &d.text[..]).collect::<Vec<_>>(), ["gliss."]);
        let d = &found[0];
        assert!((430.0..560.0).contains(&d.x) && d.half_height > 15.0, "{d:?}");
        let beside = &read(true, "gliss.", true)[0];
        assert!(
            (beside.y - d.y).abs() < 1.0 && (beside.half_height - d.half_height).abs() < 1.0,
            "{beside:?}"
        );
        // Without the line, and other words
        assert!(read(false, "gliss.", false).is_empty());
        assert!(read(true, "sempre", false).is_empty());
    }
}

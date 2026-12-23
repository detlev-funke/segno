//! Dynamics (p, mf, ff, ...), detected before the noteheads: the bowl of a "p" looks much like a whole note.
//!
//! The letters p, m and f are compared with their shapes from a music font, in several sizes. A mark has to
//! explain all the ink of the spots it is made of: words, or heads with their stems, leave too much over.

use crate::dewarp::DewarpOptions;
use crate::glyphs;
use crate::symbols::{CleanStaff, Cover, Span};

/// Dynamic mark, e.g. "mf".
#[derive(Clone, Debug, PartialEq)]
pub struct Dynamic {
    pub mark: String,
    /// Staff in whose view it was found best.
    pub staff: usize,
    /// Center on the page.
    pub x: f32,
    pub y: f32,
    /// Half the width and height, in pixels of the page.
    pub half_width: f32,
    pub half_height: f32,
    /// Quality of the match, 0..1.
    pub score: f32,
}

impl Dynamic {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        (x - self.x).abs() <= self.half_width && (y - self.y).abs() <= self.half_height
    }
}

const MARKS: [&str; 8] = ["p", "pp", "ppp", "mp", "mf", "f", "ff", "fff"];
const SIZES: [f32; 7] = [0.8, 0.88, 0.96, 1.05, 1.15, 1.25, 1.35];
/// Minimum quality of a single letter and of a whole mark.
const MIN_LETTER: f32 = 0.45;
const MIN_MARK: f32 = 0.55;
/// Broken heads can look like a single letter, but hardly like two.
const MIN_SINGLE: f32 = 0.66;
/// A clef takes up at least this much of the start of the line.
const CLEF_WIDTH: f32 = 2.6;

/// Letter shape in one size, relative to its center.
struct Letter {
    name: char,
    size: f32,
    half: (f32, f32),
    ink: Vec<Span>,
    /// Paper inside and around the letter.
    paper: Vec<Span>,
}

impl Letter {
    fn new(name: char, rows: &[&str], size: f32, spacing: f32) -> Self {
        let k = glyphs::PER_SPACE / (size * spacing);
        let (w, h) = (rows[0].len() as f32, rows.len() as f32);
        let at = |x: f32, y: f32| {
            let (col, row) = ((x * k + w / 2.0).floor(), (y * k + h / 2.0).floor());
            col >= 0.0 && row >= 0.0 && col < w && row < h && rows[row as usize].as_bytes()[col as usize] == b'#'
        };
        let half = (w / 2.0 / k, h / 2.0 / k);
        let margin = 0.15 * spacing;
        let reach = (half.0.max(half.1) + margin) as i32 + 1;
        // Fonts differ slightly, so pixels right at the outline do not count.
        let e = 0.07 * spacing;
        let around = [(0.0, 0.0), (e, 0.0), (-e, 0.0), (0.0, e), (0.0, -e)];
        let boxed = |x: f32, y: f32| x.abs() <= half.0 + margin && y.abs() <= half.1 + margin;
        Self {
            name,
            size,
            half,
            ink: crate::symbols::spans(reach, |x, y| around.iter().all(|a| at(x + a.0, y + a.1))),
            paper: crate::symbols::spans(reach, |x, y| {
                boxed(x, y) && !around.iter().any(|a| at(x + a.0, y + a.1))
            }),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Hit {
    name: char,
    size: f32,
    x: f32,
    y: f32,
    half: (f32, f32),
    score: f32,
}

/// Dynamics of all staves, sorted from top to bottom and left to right.
pub fn detect_dynamics(staves: &[CleanStaff]) -> Vec<Dynamic> {
    let letters: Vec<Letter> = SIZES
        .iter()
        .flat_map(|&size| {
            [('p', &glyphs::P[..]), ('m', &glyphs::M[..]), ('f', &glyphs::F[..])]
                .map(|(name, rows)| Letter::new(name, rows, size, DewarpOptions::default().spacing))
        })
        .collect();
    let on_staves = staves.iter().enumerate();
    let mut all: Vec<Dynamic> = on_staves.flat_map(|(i, s)| on_staff(s, &letters, i)).collect();
    // Marks between two staves show up in both views.
    all.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Dynamic> = Vec::new();
    for d in all {
        if !kept.iter().any(|k| k.contains(d.x, d.y) || d.contains(k.x, k.y)) {
            kept.push(d);
        }
    }
    kept.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.x.total_cmp(&b.x)));
    kept
}

fn on_staff(staff: &CleanStaff, letters: &[Letter], index: usize) -> Vec<Dynamic> {
    let s = staff.spacing;
    clusters(blobs(staff), s)
        .iter()
        .filter_map(|blob| {
            let (w, h) = ((blob.x1 - blob.x0) / s, (blob.y1 - blob.y0) / s);
            // Cut off at the edge of the view; the neighboring staff sees it completely.
            let whole = blob.y0 > 0.0 && blob.y1 < staff.ink.height() as f32;
            if !whole || !(0.9..6.5).contains(&w) || !(1.0..4.2).contains(&h) {
                return None;
            }
            // To the left of the staff there are the names of the instruments, and above the clef measure numbers.
            if (blob.x0 + blob.x1) / 2.0 < (DewarpOptions::default().margin_x + CLEF_WIDTH) * s {
                return None;
            }
            let hits: Vec<Hit> = letters.iter().flat_map(|l| find(&staff.cover, blob, l, s)).collect();
            let (mark, score) = best_mark(&hits, blob, s)?;
            let (x, y) = staff
                .geometry
                .to_page((blob.x0 + blob.x1) / 2.0, (blob.y0 + blob.y1) / 2.0);
            let zoom = staff.staff.spacing_at(x) / 2.0;
            Some(Dynamic {
                mark,
                staff: index,
                x,
                y,
                half_width: w * zoom,
                half_height: h * zoom,
                score,
            })
        })
        .collect()
}

/// Connected ink with its bounding box, `x1` and `y1` exclusive.
#[derive(Clone, Debug)]
struct Blob {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    pixels: Vec<(u32, u32)>,
}

/// Connected ink outside the staff, without specks and long symbols.
fn blobs(staff: &CleanStaff) -> Vec<Blob> {
    let img = &staff.ink;
    let s = staff.spacing;
    let (w, h) = (img.width(), img.height());
    // A head on the outermost line with its stem looks like a p.
    let margin = 0.8 * s;
    let (top, bottom) = (staff.step_y(4) - margin, staff.step_y(-4) + margin);
    let mut seen = vec![false; w * h];
    let mut stack = Vec::new();
    let mut out = Vec::new();
    for start in 0..w * h {
        if seen[start] || !img.get(start % w, start / w) {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let (mut x0, mut x1, mut y0, mut y1) = (w, 0, h, 0);
        let mut pixels = Vec::new();
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            pixels.push((x as u32, y as u32));
            (x0, x1, y0, y1) = (x0.min(x), x1.max(x + 1), y0.min(y), y1.max(y + 1));
            for ny in y.saturating_sub(1)..(y + 2).min(h) {
                for nx in x.saturating_sub(1)..(x + 2).min(w) {
                    let j = ny * w + nx;
                    if !seen[j] && img.get(nx, ny) {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
        // Letters may touch the staff, but not lie on it.
        let middle = (y0 + y1) as f32 / 2.0;
        let size = |a: usize, b: usize| (b - a) as f32 / s;
        if pixels.len() as f32 >= 0.05 * s * s
            && size(x0, x1) < 6.5
            && size(y0, y1) < 4.2
            && !(top..=bottom).contains(&middle)
        {
            out.push(Blob {
                x0: x0 as f32,
                y0: y0 as f32,
                x1: x1 as f32,
                y1: y1 as f32,
                pixels,
            });
        }
    }
    out
}

/// Joins blobs standing side by side, such as the letters of a mark or a word.
fn clusters(mut blobs: Vec<Blob>, s: f32) -> Vec<Blob> {
    let near = |a: &Blob, b: &Blob| {
        let gap = b.x0.max(a.x0) - a.x1.min(b.x1);
        let overlap = a.y1.min(b.y1) - a.y0.max(b.y0);
        gap < 0.35 * s && overlap > 0.3 * s
    };
    let mut i = 0;
    while i < blobs.len() {
        match (i + 1..blobs.len()).find(|&j| near(&blobs[i], &blobs[j])) {
            Some(j) => {
                let b = blobs.swap_remove(j);
                let a = &mut blobs[i];
                (a.x0, a.x1) = (a.x0.min(b.x0), a.x1.max(b.x1));
                (a.y0, a.y1) = (a.y0.min(b.y0), a.y1.max(b.y1));
                a.pixels.extend(b.pixels);
                // The larger box may reach earlier blobs now.
                i = 0;
            }
            None => i += 1,
        }
    }
    blobs
}

/// Places in the blob where the letter fits.
fn find(cover: &Cover, blob: &Blob, l: &Letter, s: f32) -> Vec<Hit> {
    let slack = 0.3 * s;
    let range = |a: f32, b: f32, half: f32| {
        let (from, to) = (a + half - slack, b - half + slack);
        from.ceil() as i32..=to.floor() as i32
    };
    let mut out: Vec<Hit> = Vec::new();
    for y in range(blob.y0, blob.y1, l.half.1) {
        for x in range(blob.x0, blob.x1, l.half.0) {
            let ink = cover.mean_all(x, y, &l.ink);
            if ink < MIN_LETTER {
                continue;
            }
            let score = ink - cover.mean_all(x, y, &l.paper);
            if score < MIN_LETTER {
                continue;
            }
            let hit = Hit {
                name: l.name,
                size: l.size,
                x: x as f32,
                y: y as f32,
                half: l.half,
                score,
            };
            let close = |k: &Hit| (k.x - hit.x).abs() < 0.5 * s && (k.y - hit.y).abs() < 0.5 * s;
            match out.iter_mut().find(|k| close(k)) {
                Some(k) if k.score < hit.score => *k = hit,
                Some(_) => {}
                None => out.push(hit),
            }
        }
    }
    out
}

/// The mark that explains the ink best, with its quality.
fn best_mark(hits: &[Hit], blob: &Blob, s: f32) -> Option<(String, f32)> {
    let follows = |a: &Hit, b: &Hit| {
        let gap = (b.x - b.half.0) - (a.x + a.half.0);
        let same_size = (a.size / b.size).max(b.size / a.size) < 1.2;
        (-s..0.5 * s).contains(&gap) && b.x - a.x > 0.6 * s && (a.y - b.y).abs() < 0.9 * s && same_size
    };
    let quality = |g: &[Hit]| {
        let margin = 0.1 * s;
        let inside = |&&(x, y): &&(u32, u32)| {
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            g.iter()
                .any(|l| (x - l.x).abs() <= l.half.0 + margin && (y - l.y).abs() <= l.half.1 + margin)
        };
        let explained = blob.pixels.iter().filter(inside).count() as f32 / blob.pixels.len() as f32;
        g.iter().map(|l| l.score).sum::<f32>() / g.len() as f32 - 1.5 * (1.0 - explained)
    };
    let mut best: Option<(String, f32)> = None;
    let mut groups: Vec<Vec<Hit>> = hits.iter().map(|h| vec![*h]).collect();
    for _ in 0..3 {
        for g in &groups {
            let mark: String = g.iter().map(|l| l.name).collect();
            if MARKS.contains(&mark.as_str()) {
                let q = quality(g);
                let min = if g.len() == 1 { MIN_SINGLE } else { MIN_MARK };
                if q >= min && best.as_ref().is_none_or(|b| q > b.1) {
                    best = Some((mark, q));
                }
            }
        }
        groups = groups
            .iter()
            .flat_map(|g| {
                let next = hits.iter().filter(|h| follows(g.last().unwrap(), h));
                next.map(|h| [g.as_slice(), &[*h]].concat())
            })
            .filter(|g| {
                MARKS
                    .iter()
                    .any(|m| m.starts_with(&g.iter().map(|l| l.name).collect::<String>()))
            })
            .collect();
    }
    best
}

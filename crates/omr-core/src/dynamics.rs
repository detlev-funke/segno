//! Dynamics (p, mf, ff, ...), detected before the noteheads: the bowl of a "p" looks much like a whole note.
//!
//! The letters p, m and f are compared with their shapes from a music font, in several sizes. A mark has to
//! explain all the ink of the spots it is made of: words, or heads with their stems, leave too much over.

use crate::binarize::BinaryImage;
use crate::components::{Component, components};
use crate::dewarp::DewarpOptions;
use crate::glyphs;
use crate::symbols::{CleanStaff, Cover, Span};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Dynamic mark, e.g. "mf".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
const MIN_SINGLE: f32 = 0.675;
/// The same for an f that also has the outline of one.
const MIN_SLANTED: f32 = 0.56;
/// The same for every mark that touches a stem.
const MIN_TOUCHING: f32 = 0.6;
/// The same for two letters in the staff.
const MIN_INSIDE: f32 = 0.45;
/// The same for a mark that is cut off from the notes above it.
const MIN_CUT: f32 = 0.68;
/// A mark that ends closer than this to the highest line can go on inside of the staff, in staff spaces.
const MAX_CUT: f32 = 0.3;
/// The same for several letters without an f in small photos and in very small ones, where two heads look like them.
const MIN_SMALL: f32 = 0.585;
const MIN_COARSE: f32 = 0.68;
/// A clef takes up at least this much of the start of the line.
const CLEF_WIDTH: f32 = 2.6;
/// Stands for something that only looks like a mark.
const NO_MARK: &str = "";
/// No heads look that much like letters.
const CLEAR: f32 = 0.75;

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

fn letters() -> Vec<Letter> {
    let in_size = |&size: &f32| {
        [('p', &glyphs::P[..]), ('m', &glyphs::M[..]), ('f', &glyphs::F[..])]
            .map(|(name, rows)| Letter::new(name, rows, size, DewarpOptions::default().spacing))
    };
    SIZES.iter().flat_map(in_size).collect()
}

/// Where to look for marks
#[derive(Clone, Copy, PartialEq)]
enum Search {
    Outside,
    /// The same without the stems.
    Stemless,
    Inside,
}

/// Dynamics of all staves, sorted from top to bottom and left to right.
/// `old`: see [`crate::clefs::Clef::old`].
pub fn detect_dynamics<'a>(staves: impl Iterator<Item = (usize, &'a CleanStaff)>, old: bool) -> Vec<Dynamic> {
    let letters = letters();
    let find = |(i, staff): (usize, &CleanStaff)| {
        if staff.written {
            circled(staff, i)
        } else {
            let mut found = on_staff(staff, &staff.ink, &letters, i, Search::Outside);
            if staff.is_small() {
                let min = if staff.is_coarse() { MIN_COARSE } else { MIN_SMALL };
                found.retain(|d| d.mark == NO_MARK || d.mark == "p" || d.mark.contains('f') || d.score >= min);
                let outside = on_staff(staff, &without_staff(staff), &letters, i, Search::Outside);
                // Above the staff, an f whose tail is cut off looks like a p.
                let is_cut = |d: &Dynamic| {
                    let top = staff.staff.y_at(-2.0, d.x);
                    d.y < top && d.y + d.half_height > top - MAX_CUT * staff.staff.spacing_at(d.x)
                };
                let certain = |d: &Dynamic| d.mark.len() > 1 && d.score >= MIN_CUT;
                let more = outside
                    .into_iter()
                    .filter(|d| certain(d) && !(d.mark.contains('p') && is_cut(d)));
                found.extend(more);
            }
            if !old && !staff.is_coarse() {
                // Stems often touch an f. Heads look like a p.
                let single = on_staff(
                    staff,
                    &without_stems(&staff.ink, staff.spacing),
                    &letters,
                    i,
                    Search::Stemless,
                );
                found.extend(
                    single
                        .into_iter()
                        .filter(|d| d.mark.ends_with('f') && d.score >= MIN_TOUCHING),
                );
            }
            found
        }
    };
    let mut all: Vec<Dynamic> = staves.flat_map(find).collect();
    // Marks between two staves show up in both views.
    all.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Dynamic> = Vec::new();
    for d in all {
        if !kept.iter().any(|k| k.contains(d.x, d.y) || d.contains(k.x, k.y)) {
            kept.push(d);
        }
    }
    kept.retain(|d| d.mark != NO_MARK);
    kept.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.x.total_cmp(&b.x)));
    kept
}

/// Marks that lie in the staff, which old prints have where there is no room above it. Only what no other symbol explains
/// can be one. `taken`: areas of the other symbols of each staff.
pub(crate) fn detect_inside(staves: &[CleanStaff], taken: &[Vec<[f32; 4]>]) -> Vec<Dynamic> {
    let letters = letters();
    let find = |(i, (staff, taken)): (usize, (&CleanStaff, &Vec<[f32; 4]>))| {
        let rest = staff.without(taken);
        on_staff(&rest, &rest.ink, &letters, i, Search::Inside)
    };
    staves.iter().zip(taken).enumerate().flat_map(find).collect()
}

/// Marks written by hand with a circle around them. Their letters vary too much for a comparison with fixed shapes:
/// a wide mark has an "m", and a "p" has a loop.
fn circled(staff: &CleanStaff, index: usize) -> Vec<Dynamic> {
    const SIZE: std::ops::Range<f32> = 2.6..5.5;
    const RAYS: usize = 48;
    const MIN_CLOSED: f32 = 0.95;
    /// Radius within which the letters are.
    const INSIDE: f32 = 0.72;
    const WIDE: f32 = 2.1;
    let s = staff.spacing;
    let cover = &staff.cover;
    let dark = |x: f32, y: f32| {
        let within = x >= 0.0 && y >= 0.0 && (x as usize) < cover.width() && (y as usize) < cover.height();
        within && cover.at(x as usize, y as usize) >= 0.5
    };
    let read = |c: &Component| {
        let ((x, y), a, b) = (c.center(), c.width() / 2.0, c.height() / 2.0);
        let outside = (y - staff.step_y(0)).abs() > 3.5 * s;
        if !outside || !SIZE.contains(&(2.0 * a / s)) || !SIZE.contains(&(2.0 * b / s)) || c.filled() > 0.5 {
            return None;
        }
        let closed = |k: &usize| {
            let (sin, cos) = (*k as f32 / RAYS as f32 * std::f32::consts::TAU).sin_cos();
            (0..=14).any(|r| {
                let r = 0.77 + 0.02 * r as f32;
                dark(x + r * a * cos, y + r * b * sin)
            })
        };
        if ((0..RAYS).filter(closed).count() as f32) < MIN_CLOSED * RAYS as f32 {
            return None;
        }
        let (columns, rows) = ((x - a) as usize..(x + a) as usize, (y - b) as usize..(y + b) as usize);
        let inner = |i: usize, j: usize| ((i as f32 - x) / a).hypot((j as f32 - y) / b) <= INSIDE;
        let ink: Vec<usize> = columns
            .clone()
            .filter(|&i| rows.clone().any(|j| inner(i, j) && dark(i as f32, j as f32)))
            .collect();
        let width = (ink.last()? - ink.first()?) as f32 / s;
        // Paper that cannot be reached from the edge of the circle is in a loop.
        let (w, h) = (columns.len(), rows.len());
        let paper = |i: usize, j: usize| {
            inner(columns.start + i, rows.start + j) && !dark((columns.start + i) as f32, (rows.start + j) as f32)
        };
        let mut seen = vec![false; w * h];
        let mut areas: Vec<usize> = Vec::new();
        for start in 0..w * h {
            if seen[start] || !paper(start % w, start / w) {
                continue;
            }
            (seen[start], areas) = (true, [areas, vec![0]].concat());
            let mut open = vec![start];
            while let Some(k) = open.pop() {
                *areas.last_mut()? += 1;
                let (i, j) = (k % w, k / w);
                let next = [
                    (i > 0, k.wrapping_sub(1)),
                    (i + 1 < w, k + 1),
                    (j > 0, k.wrapping_sub(w)),
                    (j + 1 < h, k + w),
                ];
                for (_, n) in next.into_iter().filter(|n| n.0) {
                    if !seen[n] && paper(n % w, n / w) {
                        seen[n] = true;
                        open.push(n);
                    }
                }
            }
        }
        areas.sort_unstable();
        let loops = areas
            .iter()
            .rev()
            .skip(1)
            .filter(|&&n| (0.05..0.8).contains(&(n as f32 / (s * s))))
            .count();
        let mark = format!(
            "{}{}",
            if width >= WIDE { "m" } else { "" },
            if loops > 0 { "p" } else { "f" }
        );
        let page = staff.geometry.to_page(x, y);
        let zoom = staff.staff.spacing_at(page.0) / s;
        Some(Dynamic {
            mark,
            staff: index,
            x: page.0,
            y: page.1,
            half_width: a * zoom,
            half_height: b * zoom,
            score: 0.62,
        })
    };
    components(staff, 0.0..cover.height() as f32)
        .iter()
        .filter_map(read)
        .collect()
}

/// Removes thin vertical lines, but not where they cross something wider.
fn without_stems(ink: &BinaryImage, s: f32) -> BinaryImage {
    const MIN_STEM: f32 = 1.8;
    const MAX_WIDTH: f32 = 0.27;
    let (w, h) = (ink.width(), ink.height());
    let mut out = ink.clone();
    for x in 0..w {
        let mut y = 0;
        while y < h {
            let start = y;
            while y < h && ink.get(x, y) {
                y += 1;
            }
            if (y - start) as f32 >= MIN_STEM * s {
                for y in start..y {
                    let left = (0..x).rev().take_while(|&x| ink.get(x, y)).count();
                    let right = (x + 1..w).take_while(|&x| ink.get(x, y)).count();
                    if (left + right + 1) as f32 <= MAX_WIDTH * s {
                        out.set(x, y, false);
                    }
                }
            }
            y += 1;
        }
    }
    out
}

/// The ink above and below the staff alone. In small photos, a mark right below it is often connected with the notes.
fn without_staff(staff: &CleanStaff) -> BinaryImage {
    let mut out = staff.ink.clone();
    let edge = 0.1 * staff.spacing;
    let (top, bottom) = (staff.step_y(4) - edge, staff.step_y(-4) + edge);
    for y in top.max(0.0) as usize..=(bottom as usize).min(out.height() - 1) {
        (0..out.width()).for_each(|x| out.set(x, y, false));
    }
    out
}

/// Two heads whose stems are broken look like letters. Do two thin lines go on above or below them?
fn has_stems(staff: &CleanStaff, blob: &Blob) -> bool {
    const LENGTH: f32 = 1.6;
    const MIN_INK: f32 = 0.25;
    /// The view may end there.
    const MIN_ROWS: f32 = 0.2;
    let s = staff.spacing;
    let cover = &staff.cover;
    let stems = |from: f32, to: f32| {
        let rows: Vec<usize> = (from.max(0.0) as usize..(to.max(0.0) as usize).min(cover.height()))
            .filter(|&y| cover.known(y))
            .collect();
        if (rows.len() as f32) < MIN_ROWS * s {
            return 0;
        }
        let ink = |x: i32| {
            let inside = x >= 0 && (x as usize) < cover.width();
            let sum: f32 = rows.iter().filter(|_| inside).map(|&y| cover.at(x as usize, y)).sum();
            sum / rows.len() as f32
        };
        let gap = (0.35 * s) as i32;
        let columns = (blob.x0 - 0.2 * s) as i32..=(blob.x1 + 0.2 * s) as i32;
        let is_stem = |x: &i32| {
            let own = ink(*x);
            own >= MIN_INK && ink(x - gap).max(ink(x + gap)) < 0.4 * own
        };
        let (mut count, mut last) = (0, i32::MIN / 2);
        for x in columns.filter(is_stem) {
            if x - last > gap {
                count += 1;
            }
            last = x;
        }
        count
    };
    // Letters have holes or gaps everywhere.
    const HEAD: (f32, f32) = (0.8, 0.5);
    const BLACK: f32 = 0.88;
    let (w, h) = ((HEAD.0 * s) as i32, (HEAD.1 * s) as i32);
    let black = |from: f32, to: f32| {
        let mut places =
            (blob.y0 as i32..=blob.y1 as i32 - h).flat_map(|y| (from as i32..=to as i32 - w).map(move |x| (x, y)));
        places.any(|(x, y)| cover.mean_in(x..x + w, y..y + h) >= BLACK)
    };
    let middle = (blob.x0 + blob.x1) / 2.0;
    if !black(blob.x0, middle) || !black(middle, blob.x1) {
        return false;
    }
    let (up, down) = (blob.y0 - 0.1 * s, blob.y1 + 0.1 * s);
    stems(up - LENGTH * s, up) >= 2 || stems(down, down + LENGTH * s) >= 2
}

fn on_staff(staff: &CleanStaff, ink: &BinaryImage, letters: &[Letter], index: usize, search: Search) -> Vec<Dynamic> {
    let s = staff.spacing;
    let stemless = search == Search::Stemless;
    let all = blobs(staff, ink, search == Search::Inside);
    let mut parts = all.clone();
    if stemless {
        // Stems that are cut off at the edge of the view or by a line are too short to be removed from the ink.
        parts.retain(|b| b.x1 - b.x0 > 0.3 * s || b.y1 - b.y0 < 1.0 * s);
    }
    let read = |blob: &Blob| {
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
        let (mark, score) = best_mark(&hits, blob, s, search == Search::Inside)?;
        // In the staff, only two letters are certain: flags and rests can look like one.
        if mark == "p" && (search == Search::Inside || is_abbreviation(blob, &all, s)) {
            return None;
        }
        // The neighboring view may end right below the heads, so it has to know about them.
        let doubtful = search != Search::Inside && score < CLEAR && mark.len() > 1 && !mark.contains('f');
        let (mark, score) = if doubtful && has_stems(staff, blob) {
            (NO_MARK.to_string(), f32::MAX)
        } else {
            (mark, score)
        };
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
    };
    let first_part = |word: &Blob| {
        let inside = |b: &&Blob| b.x0 >= word.x0 && b.x1 <= word.x1 && b.y0 >= word.y0 && b.y1 <= word.y1;
        let mut own: Vec<&Blob> = parts.iter().filter(inside).collect();
        own.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        // An f alone can also be the first letter of a word.
        let accent = |b: &Blob| {
            let (w, h) = (b.x1 - b.x0, b.y1 - b.y0);
            w > 1.2 * h && w > 0.9 * s && h < 1.2 * s
        };
        // The letters of a mark can be connected.
        (1..own.len().min(3)).find_map(|n| {
            let mut mark = own[0].clone();
            own[1..n].iter().for_each(|b| mark.add(b));
            let lone = own.len() == n + 1 && accent(own[n]);
            let clear = |d: &Dynamic| d.score >= MIN_SINGLE || lone && is_slanted(&mark, s, false);
            // Only a p alone looks like the first letter of a word.
            let sure = |d: &Dynamic| d.mark.ends_with('f') && (d.mark.len() > 1 || lone) || d.mark == "mp";
            read(&mark).filter(|d| clear(d) && sure(d))
        })
    };
    // A word or an accent can stand close behind a mark.
    let find = |word: &Blob| read(word).or_else(|| if stemless { None } else { first_part(word) });
    clusters(parts.clone(), s).iter().filter_map(find).collect()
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

impl Blob {
    fn add(&mut self, other: &Blob) {
        (self.x0, self.x1) = (self.x0.min(other.x0), self.x1.max(other.x1));
        (self.y0, self.y1) = (self.y0.min(other.y0), self.y1.max(other.y1));
        self.pixels.extend_from_slice(&other.pixels);
    }
}

/// Connected ink outside the staff (or inside of it), without specks and long symbols.
fn blobs(staff: &CleanStaff, img: &BinaryImage, inside: bool) -> Vec<Blob> {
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
            && (top..=bottom).contains(&middle) == inside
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
                blobs[i].add(&b);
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
        let columns = range(blob.x0, blob.x1, l.half.0);
        let mut inks = [0.0; 8];
        for (i, x) in columns.enumerate() {
            if i % inks.len() == 0 {
                inks = cover.means_all(x, y, &l.ink);
            }
            let ink = inks[i % inks.len()];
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

/// The letter of a page number, as in "p. 12": a period on the line of the text, and more text after it.
fn is_abbreviation(p: &Blob, all: &[Blob], s: f32) -> bool {
    let height = p.y1 - p.y0;
    // The p goes below the line of the text.
    let line = p.y0 + 0.5 * height..p.y0 + 0.95 * height;
    let is_period = |b: &&Blob| {
        let sizes = [b.x1 - b.x0, b.y1 - b.y0];
        let small = sizes.iter().all(|a| (0.15 * s..0.55 * s).contains(a));
        small && line.contains(&b.y0) && line.contains(&b.y1) && (-0.2 * s..0.9 * s).contains(&(b.x0 - p.x1))
    };
    all.iter().filter(is_period).any(|period| {
        all.iter().any(|b| {
            let on_line = (b.y1 - period.y1).abs() < 0.45 * s && b.y1 - b.y0 > 0.9 * s;
            on_line && (0.2 * s..2.5 * s).contains(&(b.x0 - period.x1))
        })
    })
}

/// Words like "rit." and "play" and measure numbers resemble marks as a whole, but not in every letter.
fn is_word(g: &[Hit], s: f32) -> bool {
    /// A second "p" has at least this quality.
    const MIN_P: f32 = 0.63;
    /// Two digits resemble small letters.
    const MIN_FF: f32 = 0.85;
    let Some((first, others)) = g.split_first().filter(|(_, o)| !o.is_empty()) else {
        return false;
    };
    others.iter().any(|l| match (first.name, l.name) {
        (_, 'p') => l.score < MIN_P,
        ('m', 'f') => (l.y - first.y).abs() > 0.4 * s,
        _ => first.size < MIN_FF && l.size < MIN_FF,
    })
}

/// Does the blob have the outline of an f: tall, from the lower left to the upper right corner?
fn is_slanted(blob: &Blob, s: f32, inside: bool) -> bool {
    let (w, h) = (blob.x1 - blob.x0, blob.y1 - blob.y0);
    // Mean position of the ink of a third of the height, 0..1.
    let place = |k: f32| {
        let rows = blob.y0 + k * h / 3.0..blob.y0 + (k + 1.0) * h / 3.0;
        let xs: Vec<f32> = blob
            .pixels
            .iter()
            .filter(|p| rows.contains(&(p.1 as f32)))
            .map(|p| p.0 as f32)
            .collect();
        (xs.iter().sum::<f32>() / xs.len().max(1) as f32 - blob.x0) / w
    };
    let [top, middle, bottom] = [2.0, 1.0, 0.0].map(|k| place(2.0 - k));
    let lowest = if inside { 2.1 } else { 2.3 };
    (lowest..3.1).contains(&(h / s))
        && (1.8..2.6).contains(&(w / s))
        && top - bottom > 0.35
        && (0.35..0.65).contains(&middle)
        && !has_head(blob, s)
}

/// A solid spot wider than the strokes of a letter: a grace note with a slash is as slanted as an f.
fn has_head(blob: &Blob, s: f32) -> bool {
    let size = (0.5 * s) as u32;
    let ink: HashSet<(u32, u32)> = blob.pixels.iter().copied().collect();
    let solid = |&(x, y): &(u32, u32)| (0..size).all(|dy| (0..size).all(|dx| ink.contains(&(x + dx, y + dy))));
    blob.pixels.iter().any(solid)
}

/// The mark that explains the ink best, with its quality.
fn best_mark(hits: &[Hit], blob: &Blob, s: f32, inside: bool) -> Option<(String, f32)> {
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
    let slanted = is_slanted(blob, s, inside);
    let mut best: Option<(String, f32)> = None;
    let mut groups: Vec<Vec<Hit>> = hits.iter().map(|h| vec![*h]).collect();
    for _ in 0..3 {
        for g in &groups {
            let mark: String = g.iter().map(|l| l.name).collect();
            if MARKS.contains(&mark.as_str()) {
                let q = quality(g);
                let min = match mark.as_str() {
                    // Nothing else is as tall and as slanted, so that other fonts are possible.
                    "f" if slanted && inside => MIN_INSIDE,
                    "f" if slanted => MIN_SLANTED,
                    "p" | "f" => MIN_SINGLE,
                    // Short words with a "y" at the end.
                    "mf" => 0.6,
                    // Two letters of their own are certain, even with remains of a barline beside them.
                    "pp" if inside => MIN_INSIDE,
                    _ => MIN_MARK,
                };
                if q >= min && !is_word(g, s) && best.as_ref().is_none_or(|b| q > b.1) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::{Drawing, SPACING};

    #[test]
    fn two_letters_in_the_staff() {
        let mut page = Drawing::staff();
        let y = page.y(3);
        page.letter(&glyphs::P, (400.0, y));
        page.letter(&glyphs::P, (400.0 + 1.3 * SPACING, y));
        // A single one can be a flag or a rest.
        page.letter(&glyphs::P, (800.0, y));
        let views = page.views();
        let marks = |taken: Vec<[f32; 4]>| -> Vec<String> {
            detect_inside(&views, &[taken]).into_iter().map(|d| d.mark).collect()
        };
        assert_eq!(marks(Vec::new()), ["pp"]);
        // What belongs to other symbols is none.
        assert!(marks(vec![[0.0, 0.0, f32::MAX, f32::MAX]]).is_empty());
    }
}

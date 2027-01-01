//! Dynamics (p, mf, ff, ...), detected before the noteheads: the bowl of a "p" looks much like a whole note.
//!
//! The letters p, m and f are compared with their shapes from a music font, in several sizes. A mark has to
//! explain all the ink of the spots it is made of: words, or heads with their stems, leave too much over.

use crate::binarize::BinaryImage;
use crate::components::{Component, components};
use crate::dewarp::DewarpOptions;
use crate::glyphs;
use crate::hairpins::{Hairpin, HairpinKind};
use crate::heads::NoteHead;
use crate::symbols::{CleanStaff, Cover, Span, TALLER, floor};
use crate::systems::System;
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

    /// Two heads with their stems down look a little like "pp", and one on a ledger line, with the beginning of its stem, like
    /// a small "ff" in one piece.
    pub(crate) fn can_be_notes(&self) -> bool {
        const MAX_SCORE: f32 = 0.65;
        const MAX_PIECE: f32 = 1.1;
        let square = self.half_width.max(self.half_height) < MAX_PIECE * self.half_width.min(self.half_height);
        self.score < MAX_SCORE && self.mark.chars().all(|c| c == 'p') || self.mark == "ff" && square
    }
}

const MARKS: [&str; 12] = [
    "p", "pp", "ppp", "mp", "mf", "f", "ff", "fff", "fp", "sf", "sfz", "sffz",
];
const SIZES: [f32; 7] = [0.8, 0.88, 0.96, 1.05, 1.15, 1.25, 1.35];
/// Minimum quality of a single letter and of a whole mark.
const MIN_LETTER: f32 = 0.45;
const MIN_MARK: f32 = 0.55;
/// Broken heads can look like a single letter, but hardly like two.
const MIN_SINGLE: f32 = 0.675;
/// A p counts from here on if another staff of the system confirms it, see [`settle_doubtful`].
const MIN_DOUBTFUL: f32 = 0.6;
/// Stands for the quality of an f that needs another staff in the same way.
const DOUBTFUL_F: f32 = 0.5;
/// The same for a clear f with a little ink beside it that only the "sf" of another staff explains
const TORN_F: f32 = 0.45;
/// The same for a "pp" that touches a stem: two heads look like one.
const DOUBTFUL_PP: f32 = 0.4;
/// The same for an f that also has the outline of one.
const MIN_SLANTED: f32 = 0.56;
/// The same for every mark that touches a stem.
const MIN_TOUCHING: f32 = 0.6;
/// Width of the stems and barlines that are removed for that
const MAX_STEM: f32 = 0.4;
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
/// The same for a mark with an s or a z: so many letters explain other blurred ink as well.
const MIN_WITH_S: f32 = 0.7;
/// The same for an "ff" of a book font in one piece and for two letters
const MIN_LIGATURE: f32 = 0.7;
const MIN_PAIR: f32 = 0.63;
/// The same for two clear letters that are taller than those of any word at the notes, with their height in staff spacings
const MIN_TALL: f32 = 0.58;
const TALL: f32 = 2.6;
/// An f of a book font is tall. Flags, words and heads are not.
const MIN_TEXT_HEIGHT: f32 = 2.0;
/// Width of the shortest mark with an s, in staff spacings
const MIN_SFORZATO: f32 = 2.2;
/// Stands for something that only looks like a mark.
const NO_MARK: &str = "";
/// No heads look that much like letters.
const CLEAR: f32 = 0.75;
/// A p alone in the staff: heads with stems, and digits reach 0.65.
const CLEAR_P: f32 = 0.72;

/// Stands for an "ff" whose letters are one piece of type.
const LIGATURE: char = '\u{fb00}';

/// Letter shape in one size, relative to its center.
struct Letter {
    name: char,
    /// From an italic book font
    text: bool,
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
            let (col, row) = (floor(x * k + w / 2.0), floor(y * k + h / 2.0));
            let inside = col >= 0 && row >= 0 && (col as f32) < w && (row as f32) < h;
            inside && rows[row as usize].as_bytes()[col as usize] == b'#'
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
            text: false,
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
    text: bool,
    size: f32,
    x: f32,
    y: f32,
    half: (f32, f32),
    score: f32,
}

fn letters() -> Vec<Letter> {
    /// Smaller letters of a book font are those of words.
    const MIN_TEXT: f32 = 0.95;
    let music = [('p', &glyphs::P[..]), ('m', &glyphs::M[..]), ('f', &glyphs::F[..])];
    // Many prints have the marks in an italic book font.
    let text = [
        ('f', &glyphs::TEXT_F[..]),
        (LIGATURE, &glyphs::TEXT_FF[..]),
        ('s', &glyphs::TEXT_S[..]),
        ('z', &glyphs::TEXT_Z[..]),
    ];
    let in_size = |size: f32| {
        let own = music
            .into_iter()
            .chain(text.into_iter().filter(move |_| size >= MIN_TEXT));
        own.enumerate().map(move |(i, (name, rows))| Letter {
            text: i >= music.len(),
            ..Letter::new(name, rows, size, DewarpOptions::default().spacing)
        })
    };
    SIZES.into_iter().flat_map(in_size).collect()
}

/// Where to look for marks
#[derive(Clone, Copy, PartialEq)]
enum Search {
    Outside,
    /// The same without the stems.
    Stemless,
    Inside,
}

/// Dynamics of all staves, sorted from top to bottom and left to right, also a doubtful p: see [`settle_doubtful`].
/// `old`: see [`crate::clefs::Clef::old`].
pub fn detect_dynamics<'a>(staves: impl Iterator<Item = (usize, &'a CleanStaff)>, old: bool) -> Vec<Dynamic> {
    let letters = letters();
    let find = |(i, staff): (usize, &CleanStaff)| {
        if staff.written {
            circled(staff, i)
        } else {
            let mut found = on_staff(staff, &staff.ink, &letters, i, Search::Outside, old);
            if staff.is_small() {
                let min = if staff.is_coarse() { MIN_COARSE } else { MIN_SMALL };
                found.retain(|d| d.mark == NO_MARK || d.mark == "p" || d.mark.contains('f') || d.score >= min);
                let outside = on_staff(staff, &without_staff(staff), &letters, i, Search::Outside, old);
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
            if !old {
                // Stems often touch an f. Heads look like a p.
                let single = on_staff(
                    staff,
                    &without_stems(&staff.ink, staff.spacing),
                    &letters,
                    i,
                    Search::Stemless,
                    old,
                );
                // The strokes of coarse letters are lost as well, so that this only completes a mark.
                let rest: Vec<Dynamic> = found.clone();
                let completes =
                    |d: &Dynamic| d.mark == "mf" && rest.iter().any(|k| k.mark == "f" && d.contains(k.x, k.y));
                // An f before a clear p can touch a barline.
                let before_p = |d: &Dynamic| {
                    let clear = |k: &Dynamic| k.mark == "p" && k.score >= MIN_SINGLE && d.contains(k.x, k.y);
                    d.mark == "fp" && d.score >= MIN_MARK && rest.iter().any(clear)
                };
                let soft = |d: &Dynamic| d.mark == "pp" && d.score >= MIN_SINGLE && !staff.is_coarse();
                found.extend(single.into_iter().filter_map(|d| {
                    let clear = d.mark.ends_with('f') && d.score >= MIN_TOUCHING;
                    let sure = clear && (!staff.is_coarse() || completes(&d)) || before_p(&d);
                    let score = if sure { d.score } else { DOUBTFUL_PP };
                    (sure || soft(&d)).then_some(Dynamic { score, ..d })
                }));
            }
            // The views that reach furthest are only there for what the others cut off.
            let usual = TALLER * staff.spacing;
            if staff.geometry.line_y(0) > usual + 1.0 {
                let edge = staff.geometry.line_y(4) + usual;
                found.retain(|d| staff.geometry.from_page(d.x, d.y + d.half_height).1 >= edge);
            }
            found
        }
    };
    let mut all: Vec<Dynamic> = staves.flat_map(find).collect();
    // Marks between two staves show up in both views.
    all.sort_by(|a, b| (is_doubtful(a).cmp(&is_doubtful(b))).then(b.score.total_cmp(&a.score)));
    let mut kept: Vec<Dynamic> = Vec::new();
    for d in all {
        // A letter m that touches a barline is only seen in one of the searches.
        let whole = |k: &Dynamic| matches!((&d.mark[..], &k.mark[..]), ("mf" | "sf", "f") | ("fp", "p"));
        let longer = |k: &Dynamic| whole(k) && d.contains(k.x, k.y);
        match kept.iter_mut().find(|k| k.contains(d.x, d.y) || d.contains(k.x, k.y)) {
            Some(k) if longer(k) => *k = d,
            Some(_) => {}
            None => kept.push(d),
        }
    }
    kept.retain(|d| d.mark != NO_MARK);
    kept.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.x.total_cmp(&b.x)));
    kept
}

fn is_doubtful(d: &Dynamic) -> bool {
    match d.mark.as_str() {
        "p" => d.score < MIN_SINGLE,
        "f" => d.score <= DOUBTFUL_F,
        "pp" => d.score <= DOUBTFUL_PP,
        _ => false,
    }
}

/// All voices often get the same mark at the same time: a doubtful p stays only if another staff of its system has a clear
/// one at the same place. Marks written by hand have another scale.
pub(crate) fn settle_doubtful(dynamics: &mut Vec<Dynamic>, systems: &[System], views: &[CleanStaff]) {
    const REACH: f32 = 1.0;
    /// The same for a wide mark, relative to its width
    const WIDE: f32 = 0.8;
    let system = |d: &Dynamic| systems.iter().position(|s| s.staves.contains(&d.staff));
    let is_certain = |d: &Dynamic| views[d.staff].written || !is_doubtful(d);
    let certain: Vec<Dynamic> = dynamics.iter().filter(|d| is_certain(d)).cloned().collect();
    dynamics.retain(|d| {
        let reach = (REACH * views[d.staff].staff.spacing_at(d.x)).max(WIDE * d.half_width);
        let fits = |mark: &str| mark == d.mark || d.mark == "f" && mark == "sf";
        let same =
            |o: &Dynamic| fits(&o.mark) && o.staff != d.staff && system(o) == system(d) && (o.x - d.x).abs() < reach;
        is_certain(d) || certain.iter().any(same)
    });
    // If only a few dots are left of the s before an f, another staff can tell what they are.
    for d in dynamics.iter_mut().filter(|d| d.mark == "f" && !views[d.staff].written) {
        let torn = |o: &Dynamic| {
            let reach = REACH * views[d.staff].staff.spacing_at(d.x);
            o.mark == "sf" && o.staff != d.staff && system(o) == system(d) && (o.x - d.x).abs() < reach
        };
        if let Some(left) = certain
            .iter()
            .any(torn)
            .then(|| torn_letter(d, &views[d.staff]))
            .flatten()
        {
            let right = d.x + d.half_width;
            (d.x, d.half_width) = ((left + right) / 2.0, (right - left) / 2.0);
            d.mark = "sf".into();
        }
    }
    dynamics.retain(|d| d.mark != "f" || d.score > TORN_F || views[d.staff].written);
}

/// Marks that touch the point of a hairpin, which can be thick or connected with a slur below it. Known are those at `known`.
pub(crate) fn marks_at_hairpins(hairpins: &[Hairpin], known: &[Dynamic], views: &[CleanStaff]) -> Vec<Dynamic> {
    /// Largest size of a mark, in staff spacings
    const WIDTH: f32 = 4.5;
    const HEIGHT: f32 = 2.5;
    const REACH: f32 = 0.6;
    let mut out: Vec<Dynamic> = Vec::new();
    for h in hairpins.iter().filter(|h| h.kind == HairpinKind::Crescendo) {
        let view = &views[h.staff];
        let (s, ink) = (view.spacing, &view.ink);
        let (x, y) = view.geometry.from_page(h.from.0, h.from.1);
        let beside = |d: &Dynamic| {
            let reach = view.staff.spacing_at(d.x);
            (d.y - h.from.1).abs() < 2.0 * reach && (h.from.0 - reach..h.from.0 + reach).contains(&(d.x + d.half_width))
        };
        if view.written || x < WIDTH * s || known.iter().any(beside) {
            continue;
        }
        // Where the hairpin begins is not certain to the pixel.
        for cut in [-0.2, 0.0, 0.2].map(|d| x + d * s) {
            let place = |u: f32, v: f32| (cut - WIDTH * s..cut).contains(&u) && (v - y).abs() < HEIGHT * s;
            let left = BinaryImage::from_fn(ink.width(), ink.height(), |u, v| {
                place(u as f32, v as f32) && ink.get(u, v)
            });
            let touches =
                |d: &Dynamic| beside(d) && view.geometry.from_page(d.x + d.half_width, d.y).0 > cut - REACH * s;
            let found = on_staff(view, &left, &letters(), h.staff, Search::Stemless, true);
            let best = found
                .into_iter()
                .filter(|d| d.score >= CLEAR_P && d.mark != NO_MARK && touches(d));
            if let Some(mark) = best.max_by(|a, b| a.score.total_cmp(&b.score)) {
                out.push(mark);
                break;
            }
        }
    }
    out
}

/// Marks above the first staff whose upper part is beyond the edge of the picture. What is left of one is compared with the
/// lower part of the mark that another staff of the system has at the same place.
pub(crate) fn cut_off_marks(known: &[Dynamic], systems: &[System], views: &[CleanStaff]) -> Vec<Dynamic> {
    /// Largest distance of both marks from each other, beside their own width
    const REACH: f32 = 2.0;
    /// Height of what is left, and the part of the whole mark that it is at most
    const LEFT: f32 = 0.5;
    const MOST: f32 = 0.75;
    const LIKE: f32 = 0.8;
    let (Some(view), Some(system)) = (views.first().filter(|v| !v.written), systems.first()) else {
        return Vec::new();
    };
    let s = view.spacing;
    // Without small differences of the shape
    let soft = |ink: &BinaryImage, x: i32, y: i32| {
        let on = |x: i32, y: i32| {
            x >= 0 && y >= 0 && x < ink.width() as i32 && y < ink.height() as i32 && ink.get(x as usize, y as usize)
        };
        let count = (-1..=1)
            .flat_map(|v| (-1..=1).map(move |u| (u, v)))
            .filter(|(u, v)| on(x + u, y + v))
            .count();
        count as f32 / 9.0
    };
    let mut out: Vec<Dynamic> = Vec::new();
    for other in known
        .iter()
        .filter(|d| d.staff != 0 && system.staves.contains(&d.staff))
    {
        let near = |d: &Dynamic| d.staff == 0 && (d.x - other.x).abs() < d.half_width + other.half_width;
        if known.iter().chain(&out).any(near) {
            continue;
        }
        let from = &views[other.staff];
        let zoom = s / from.staff.spacing_at(other.x);
        let (half, high) = (
            (other.half_width * zoom) as i32,
            (2.0 * other.half_height * zoom) as i32,
        );
        let corner = from
            .geometry
            .from_page(other.x - other.half_width, other.y - other.half_height);
        let middle = view.geometry.from_page(other.x, view.staff.y_at(-2.0, other.x)).0 as i32;
        // The pieces that are left begin in the same row.
        let columns = middle - half - (REACH * s) as i32..middle + half + (REACH * s) as i32;
        let on = |x: i32, y: usize| x >= 0 && x < view.ink.width() as i32 && view.ink.get(x as usize, y);
        let end = (view.geometry.line_y(0) - s).max(0.0) as usize;
        let Some(edge) = (0..end).find(|&y| columns.clone().any(|x| on(x, y))) else {
            continue;
        };
        let pieces = columns
            .clone()
            .filter(|&x| on(x, edge + 1) && !on(x - 1, edge + 1))
            .count();
        if pieces < 2 {
            continue;
        }
        let mut best: Option<(f32, i32, i32)> = None;
        for cut in ((1.0 - MOST) * high as f32) as i32..=high - (LEFT * s) as i32 {
            let rows = high - cut + (0.2 * s) as i32;
            let shape = |u: i32, v: i32| soft(&from.ink, corner.0 as i32 + u, corner.1 as i32 + cut + v);
            let own: Vec<f32> = (0..rows)
                .flat_map(|v| (0..2 * half).map(move |u| (u, v)))
                .map(|(u, v)| shape(u, v))
                .collect();
            for left in columns.start..columns.end - 2 * half {
                let (mut both, mut a, mut b) = (0.0, 0.0, 0.0);
                for (k, p) in own.iter().enumerate() {
                    let (u, v) = (k as i32 % (2 * half), k as i32 / (2 * half));
                    let q = soft(&view.ink, left + u, edge as i32 + v);
                    (both, a, b) = (both + p * q, a + p * p, b + q * q);
                }
                let like = both / (a * b).sqrt().max(0.001);
                if best.is_none_or(|b| like > b.0) {
                    best = Some((like, left, cut));
                }
            }
        }
        let Some((score, left, cut)) = best.filter(|b| b.0 >= LIKE) else {
            continue;
        };
        let (x, y) = view
            .geometry
            .to_page((left + half) as f32, (edge as i32 - cut + high / 2) as f32);
        out.push(Dynamic {
            staff: 0,
            x,
            y: y.max(0.0),
            score,
            ..other.clone()
        });
    }
    out
}

/// Left edge of the remains of a letter right before an f, if there is nothing else
fn torn_letter(f: &Dynamic, view: &CleanStaff) -> Option<f32> {
    const MIN_HEIGHT: f32 = 0.6;
    let (s, zoom) = (view.spacing, view.spacing / view.staff.spacing_at(f.x));
    let (x, y) = view.geometry.from_page(f.x, f.y);
    let left = x - f.half_width * zoom;
    let mut own: Vec<Blob> = pieces(&view.ink);
    own.retain(|b| b.x1 > left - s && b.x0 < left + 0.8 * s && b.y1 > y - s && b.y0 < y + 1.3 * s);
    // Lower than the f, and to the left of it
    let (rest, others): (Vec<Blob>, Vec<Blob>) = own.into_iter().partition(|b| {
        let small = b.x1 - b.x0 < 1.1 * s && b.y1 - b.y0 < 1.3 * s;
        small && b.x0 > left - 1.2 * s && b.x1 < left + s && b.y0 > y - 0.7 * s
    });
    let mut parts = rest.into_iter();
    let mut letter = parts.next()?;
    parts.for_each(|b| letter.add(&b));
    let before = others.iter().any(|b| b.x0 < left - 0.3 * s && b.y1 - b.y0 < 4.0 * s);
    let whole = letter.y1 - letter.y0 >= MIN_HEIGHT * s;
    (whole && !before).then(|| f.x - (x - letter.x0.min(left)) / zoom)
}

/// Marks that lie in the staff, which old prints have where there is no room above it. Only what no other symbol explains
/// can be one. `taken`: areas of the other symbols of the staff. In newer prints, only the foot or the top of a mark reaches
/// into the staff.
pub(crate) fn detect_inside(staff: &CleanStaff, index: usize, taken: &[[f32; 4]], old: bool) -> Vec<Dynamic> {
    let rest = staff.without(taken);
    let mut found = on_staff(&rest, &rest.ink, &letters(), index, Search::Inside, true);
    let beside = |d: &Dynamic| {
        let y = staff.geometry.from_page(d.x, d.y).1;
        !(staff.step_y(4)..staff.step_y(-4)).contains(&y)
    };
    found.retain(|d| match d.mark.as_str() {
        "p" => !old && beside(d),
        mark => old || beside(d) && mark.ends_with('f'),
    });
    found
}

/// In the staff, two flags at the end of a stem have the shape of an f.
pub(crate) fn is_flag(mark: &Dynamic, heads: &[NoteHead], view: &CleanStaff) -> bool {
    const REACH: f32 = 0.4;
    let reach = REACH * view.staff.spacing_at(mark.x);
    let at_end = |h: &NoteHead| {
        let end = h.tip.map(|t| view.geometry.to_page(t.0, t.1));
        end.is_some_and(|(x, y)| {
            (x - mark.x).abs() < mark.half_width + reach && (y - mark.y).abs() < mark.half_height + reach
        })
    };
    mark.mark == "f" && heads.iter().any(|h| h.staff == mark.staff && at_end(h))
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
                    let (left, right) = run_at(ink, x, y);
                    if (right - left + 1) as f32 <= MAX_STEM * s {
                        (left..=right).for_each(|x| out.set(x, y, false));
                    }
                }
            }
            y += 1;
        }
    }
    cut_off_letters(ink, &mut out, s);
    out
}

/// First and last column of the ink around a pixel in its row
fn run_at(ink: &BinaryImage, x: usize, y: usize) -> (usize, usize) {
    let left = (0..x).rev().take_while(|&x| ink.get(x, y)).count();
    let right = (x + 1..ink.width()).take_while(|&x| ink.get(x, y)).count();
    (x - left, x + right)
}

/// A letter that touches a line from one side hides a part of it. If the line goes on in the same place, it is cut off there.
/// `out`: the ink without the visible parts of the lines
fn cut_off_letters(ink: &BinaryImage, out: &mut BinaryImage, s: f32) {
    const MAX_HIDDEN: f32 = 1.5;
    const PLAY: usize = 2;
    let removed = |out: &BinaryImage, x: usize, y: usize| ink.get(x, y) && !out.get(x, y);
    let narrow = |(left, right): (usize, usize)| (right - left + 1) as f32 <= MAX_STEM * s;
    for y in 0..ink.height().saturating_sub(2) {
        let mut x = 0;
        while x < ink.width() {
            if !removed(out, x, y) {
                x += 1;
                continue;
            }
            let (left, right) = run_at(ink, x, y);
            x = right + 1;
            let middle = (left + right) / 2;
            let below = (y + 1..ink.height()).take((MAX_HIDDEN * s) as usize + 1);
            let below: Vec<usize> = below.take_while(|&y| ink.get(middle, y)).collect();
            let hidden = below.iter().take_while(|&&y| !narrow(run_at(ink, middle, y))).count();
            let Some(&next) = below.get(hidden).filter(|&&y| hidden > 0 && removed(out, middle, y)) else {
                continue;
            };
            let (a, b) = run_at(ink, middle, next);
            if !narrow((left, right)) || a.abs_diff(left) > PLAY || b.abs_diff(right) > PLAY {
                continue;
            }
            let (left, right) = (left.min(a), right.max(b));
            for &y in &below[..hidden] {
                let (from, to) = run_at(ink, middle, y);
                if from + PLAY >= left || to <= right + PLAY {
                    (left.max(from)..=right.min(to)).for_each(|x| out.set(x, y, false));
                }
            }
        }
    }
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

/// The letters "tr" with a loop at the t are similar to an "fp" of this quality.
fn is_trill(staff: &CleanStaff, [left, top, right, bottom]: [f32; 4], score: f32) -> bool {
    const SIZES: [f32; 5] = [0.95, 1.05, 1.15, 1.28, 1.4];
    const MIN_SCORE: f32 = 0.73;
    /// An f is higher.
    const MAX_HEIGHT: f32 = 2.1;
    let (s, play) = (staff.spacing, 0.2 * staff.spacing);
    let area = [left - play, top - play, right + play, bottom + play];
    let trill = || best_place(staff, &glyphs::TRILL, &SIZES, area);
    bottom - top < MAX_HEIGHT * s && trill().is_some_and(|t| t.1 >= MIN_SCORE && t.1 > score)
}

fn on_staff(
    staff: &CleanStaff,
    ink: &BinaryImage,
    letters: &[Letter],
    index: usize,
    search: Search,
    old: bool,
) -> Vec<Dynamic> {
    let s = staff.spacing;
    let stemless = search == Search::Stemless;
    let all = blobs(staff, ink, search == Search::Inside, old);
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
        let fitting = |rare: bool| {
            let own = letters.iter().filter(move |l| matches!(l.name, 's' | 'z') == rare);
            // In the staff, an f alone is certain at most.
            let inside = search == Search::Inside;
            let own = own.filter(move |l| !l.text || h >= MIN_TEXT_HEIGHT && (!inside || l.name == 'f'));
            own.flat_map(|l| find(&staff.cover, blob, l, s))
        };
        let mut hits: Vec<Hit> = fitting(false).collect();
        // They only stand beside an f.
        if w >= MIN_SFORZATO && hits.iter().any(|h| h.name == 'f' && h.score >= MIN_MARK) {
            hits.extend(fitting(true));
        }
        let (mark, score) = best_mark(&hits, blob, s, search == Search::Inside)?;
        // In the staff, only two letters are certain: flags and rests can look like one.
        let unclear = search == Search::Inside && score < CLEAR_P;
        if mark == "p" && (unclear || is_abbreviation(blob, &all, s)) {
            return None;
        }
        if mark == "fp" && is_trill(staff, [blob.x0, blob.y0, blob.x1, blob.y1], score) {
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
    let first_part = |word: &Blob, parts: &[Blob]| {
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
            let apart = stands_higher(&own[n..], &mark, s);
            // Below it, there can be the notes it belongs to.
            let notes = |b: &Blob| (b.x1 - b.x0).min(b.y1 - b.y0) > 3.0 * s;
            let behind = &own[n..];
            let curve = behind.iter().any(|b| is_curve(b, s)) && behind.iter().all(|b| is_curve(b, s) || notes(b));
            let clear = |d: &Dynamic| {
                let min = if (lone || apart) && d.mark.len() > 1 {
                    MIN_TOUCHING
                } else {
                    MIN_SINGLE
                };
                d.score >= min || lone && is_slanted(&mark, s, false)
            };
            // Only a p alone looks like the first letter of a word.
            let sure =
                |d: &Dynamic| d.mark.ends_with('f') && (d.mark.len() > 1 || lone) || d.mark == "mp" || apart || curve;
            read(&mark).filter(|d| clear(d) && sure(d))
        })
    };
    // The pieces that are left of an s can hide how slanted an f is.
    let torn = |word: &Blob| {
        let mark = tallest(word, &parts)?;
        read(mark).filter(|d| d.mark == "f" && d.score == TORN_F)
    };
    // A staccato dot can stand close below an "sf".
    let without_dot = |word: &Blob| {
        let rest = without_each_dot(word, &parts, s);
        let marks = rest.iter().filter_map(read).filter(|d| d.mark.contains(['s', 'z']));
        marks.max_by(|a, b| a.score.total_cmp(&b.score))
    };
    // A word or an accent can stand close behind a mark.
    let find = |word: &Blob| {
        let first = || if stemless { None } else { first_part(word, &parts) };
        let whole = read(word);
        let worn = whole.as_ref().is_some_and(|d| d.mark == "f" && d.score <= DOUBTFUL_F);
        let (whole, worn) = if worn { (None, whole) } else { (whole, None) };
        let found = whole.or_else(first).or_else(|| without_dot(word));
        found.or(worn).or_else(|| torn(word))
    };
    let mut found: Vec<Dynamic> = clusters(parts.clone(), s).iter().filter_map(find).collect();
    if search == Search::Outside && !old {
        // Only what stands before the f makes it certain.
        let tails = tails_on_other_ink(staff, ink);
        let mut more = parts.clone();
        more.extend(tails.iter().cloned());
        let has_tail = |b: &&Blob| {
            tails
                .iter()
                .any(|t| b.x0 <= t.x0 && t.x1 <= b.x1 && b.y0 <= t.y0 && t.y1 <= b.y1)
        };
        let sure = |d: &Dynamic| d.mark.len() > 1 && d.mark.ends_with('f') && d.score >= MIN_TOUCHING;
        if !tails.is_empty() {
            let words = clusters(more.clone(), s);
            let find = |word: &Blob| read(word).or_else(|| first_part(word, &more));
            found.extend(words.iter().filter(has_tail).filter_map(find).filter(sure));
        }
        // The point of a hairpin can touch the last letter. Notes with a thin beam also fall into pieces that look like
        // letters, but not like several ones.
        let mut cut = letters_at_lines(staff, ink);
        cut.extend(letters_at_beams(staff, ink));
        if !cut.is_empty() {
            let is_cut = |b: &&Blob| {
                cut.iter()
                    .any(|c| b.x0 <= c.x0 && c.x1 <= b.x1 && b.y0 <= c.y0 && c.y1 <= b.y1)
            };
            let mut more = parts.clone();
            more.extend(cut.iter().cloned());
            let sure = |d: &Dynamic| d.mark.len() > 1 && d.mark.contains('f') && d.score >= MIN_SINGLE;
            let read = |b: &Blob| match read(b) {
                // The f alone, whose upper end the beam hides
                Some(d) if d.mark == "f" && d.score >= MIN_SLANTED => Some(Dynamic { score: DOUBTFUL_F, ..d }),
                other => other.filter(sure),
            };
            found.extend(clusters(more, s).iter().filter(is_cut).filter_map(read));
        }
        let behind = parts.iter().filter_map(|b| behind_accent(b, s));
        found.extend(behind.filter_map(|b| read(&b)).filter(|d| d.score >= CLEAR_P));
    }
    found
}

/// The largest letter of a word
fn tallest<'a>(word: &Blob, parts: &'a [Blob]) -> Option<&'a Blob> {
    let inside = |b: &&Blob| b.x0 >= word.x0 && b.x1 <= word.x1 && b.y0 >= word.y0 && b.y1 <= word.y1;
    let own = parts.iter().filter(inside);
    own.max_by(|a, b| (a.y1 - a.y0).total_cmp(&(b.y1 - b.y0)))
}

/// What remains of a word without one of its dots, for each of them.
fn without_each_dot(word: &Blob, parts: &[Blob], s: f32) -> Vec<Blob> {
    const DOT: f32 = 0.45;
    let inside = |b: &&Blob| b.x0 >= word.x0 && b.x1 <= word.x1 && b.y0 >= word.y0 && b.y1 <= word.y1;
    let own: Vec<&Blob> = parts.iter().filter(inside).collect();
    let dots = (0..own.len()).filter(|&k| (own[k].x1 - own[k].x0).max(own[k].y1 - own[k].y0) <= DOT * s);
    let rest = dots.filter_map(|k| {
        let mut others = own.iter().enumerate().filter(|(i, _)| *i != k).map(|(_, b)| *b);
        let mut mark = others.next()?.clone();
        others.for_each(|b| mark.add(b));
        Some(mark)
    });
    rest.collect()
}

/// Is it a slur that begins right behind a mark? Letters have several strokes above one another.
fn is_curve(b: &Blob, s: f32) -> bool {
    const MIN_WIDTH: f32 = 2.0;
    const MAX_STROKE: f32 = 0.4;
    const MIN_THIN: f32 = 0.95;
    let width = (b.x1 - b.x0) as usize;
    if (width as f32) < MIN_WIDTH * s {
        return false;
    }
    // First and last row of each column
    let mut rows = vec![(u32::MAX, 0); width];
    for &(x, y) in &b.pixels {
        let row = &mut rows[x as usize - b.x0 as usize];
        *row = (row.0.min(y), row.1.max(y));
    }
    let thin = rows
        .iter()
        .filter(|r| r.0 <= r.1 && ((r.1 - r.0 + 1) as f32) <= MAX_STROKE * s);
    thin.count() as f32 >= MIN_THIN * width as f32
}

/// Do these letters stand on a line above that of the mark before them, as in "p Tutti"? Those of the same word do not.
fn stands_higher(letters: &[&Blob], mark: &Blob, s: f32) -> bool {
    /// So many letters are compared.
    const COUNT: f32 = 3.0;
    /// Height and width of letters that are connected, and the width of one of them, in staff spacings
    const HEIGHT: std::ops::Range<f32> = 1.0..2.5;
    const LETTER: f32 = 1.2;
    /// The lowest place where they can end, as a share of the mark. A letter p stands on the line at about 0.7.
    const LOWEST: f32 = 0.55;
    let lowest = mark.y0 + LOWEST * (mark.y1 - mark.y0);
    let count = |b: &Blob| match HEIGHT.contains(&((b.y1 - b.y0) / s)) {
        true => ((b.x1 - b.x0) / (LETTER * s)).round().max(1.0),
        false => 1.0,
    };
    let higher = letters.iter().take_while(|b| b.y1 <= lowest && b.y0 < mark.y0);
    higher.map(|b| count(b)).sum::<f32>() >= COUNT
}

/// An f can stand with its tail on a rest or another sign below: the upper parts of tall pieces, down to the narrowest place.
fn tails_on_other_ink(staff: &CleanStaff, img: &BinaryImage) -> Vec<Blob> {
    /// Height of the whole piece and of the f, and the width of both, in staff spacings
    const HEIGHT: std::ops::Range<f32> = 4.2..8.5;
    const TAIL: std::ops::Range<f32> = 2.0..4.0;
    const MAX_WIDTH: f32 = 3.0;
    const MAX_CONTACT: f32 = 0.35;
    let s = staff.spacing;
    let edge = staff.step_y(4) - 0.8 * s;
    let upper = |b: Blob| {
        let (w, h) = ((b.x1 - b.x0) / s, (b.y1 - b.y0) / s);
        if w > MAX_WIDTH || !HEIGHT.contains(&h) || b.y0 <= 0.0 {
            return None;
        }
        let mut width = vec![0; (b.y1 - b.y0) as usize];
        b.pixels.iter().for_each(|p| width[p.1 as usize - b.y0 as usize] += 1);
        let rows = (TAIL.start * s) as usize..((TAIL.end * s) as usize).min(width.len());
        let row = rows.min_by_key(|&y| width[y])?;
        if width[row] as f32 > MAX_CONTACT * s {
            return None;
        }
        let end = b.y0 + row as f32;
        let pixels: Vec<(u32, u32)> = b.pixels.into_iter().filter(|p| (p.1 as f32) < end).collect();
        let (x0, x1) = (pixels.iter().map(|p| p.0).min()?, pixels.iter().map(|p| p.0).max()?);
        let part = Blob {
            x0: x0 as f32,
            x1: x1 as f32 + 1.0,
            y0: b.y0,
            y1: end,
            pixels,
        };
        ((part.y0 + part.y1) / 2.0 < edge).then_some(part)
    };
    pieces(img).into_iter().filter_map(upper).collect()
}

/// What is left of long symbols as high as a mark without their thin lines, if it is as large as a letter
fn letters_at_lines(staff: &CleanStaff, img: &BinaryImage) -> Vec<Blob> {
    const MIN_WIDTH: f32 = 4.0;
    const HEIGHT: std::ops::Range<f32> = 1.2..4.2;
    const LETTER: std::ops::Range<f32> = 0.8..3.0;
    let s = staff.spacing;
    let margin = 0.8 * s;
    let (top, bottom) = (staff.step_y(4) - margin, staff.step_y(-4) + margin);
    let long = |b: &Blob| {
        let outside = !(top..=bottom).contains(&((b.y0 + b.y1) / 2.0));
        outside && b.x1 - b.x0 >= MIN_WIDTH * s && HEIGHT.contains(&((b.y1 - b.y0) / s))
    };
    let mut rest = BinaryImage::from_fn(img.width(), img.height(), |_, _| false);
    let mut is_empty = true;
    for blob in pieces(img).iter().filter(|b| long(b)) {
        let others = without_curves(blob, s);
        is_empty &= others.is_empty();
        others.iter().for_each(|&(x, y)| rest.set(x as usize, y as usize, true));
    }
    if is_empty {
        return Vec::new();
    }
    let is_letter = |b: &Blob| LETTER.contains(&((b.x1 - b.x0) / s)) && LETTER.contains(&((b.y1 - b.y0) / s));
    pieces(&rest).into_iter().filter(is_letter).collect()
}

/// Letters that touch the end or the edge of a beam: what is left without all wide strokes, where it was connected with one
fn letters_at_beams(staff: &CleanStaff, img: &BinaryImage) -> Vec<Blob> {
    /// No stroke of a letter is that wide.
    const MIN_WIDTH: f32 = 1.8;
    const WIDTH: std::ops::Range<f32> = 0.8..3.0;
    const HEIGHT: std::ops::Range<f32> = 1.6..3.4;
    let s = staff.spacing;
    let margin = 0.8 * s;
    let (top, bottom) = (staff.step_y(4) - margin, staff.step_y(-4) + margin);
    let mut out = Vec::new();
    for blob in pieces(img).iter().filter(|b| b.x1 - b.x0 >= MIN_WIDTH * s) {
        let size = ((blob.x1 - blob.x0) as usize, (blob.y1 - blob.y0) as usize);
        let place = |p: &(u32, u32)| ((p.0 as f32 - blob.x0) as usize, (p.1 as f32 - blob.y0) as usize);
        let mut rest = BinaryImage::from_fn(size.0, size.1, |_, _| false);
        blob.pixels.iter().map(place).for_each(|(x, y)| rest.set(x, y, true));
        let mut wide: Vec<(usize, usize, usize)> = Vec::new();
        for y in 0..size.1 {
            let mut x = 0;
            while x < size.0 {
                let start = x;
                while x < size.0 && rest.get(x, y) {
                    x += 1;
                }
                if (x - start) as f32 >= MIN_WIDTH * s {
                    wide.push((y, start, x));
                }
                x += 1;
            }
        }
        for &(y, from, to) in &wide {
            (from..to).for_each(|x| rest.set(x, y, false));
        }
        let touches = |b: &Blob| {
            wide.iter().any(|&(y, from, to)| {
                let beside = y as f32 + 1.0 == b.y0 || y as f32 == b.y1;
                beside && (from as f32) < b.x1 && to as f32 > b.x0
            })
        };
        let letters = pieces(&rest)
            .into_iter()
            .filter(|b| WIDTH.contains(&((b.x1 - b.x0) / s)) && HEIGHT.contains(&((b.y1 - b.y0) / s)) && touches(b));
        out.extend(letters.map(|b| {
            Blob {
                x0: b.x0 + blob.x0,
                x1: b.x1 + blob.x0,
                y0: b.y0 + blob.y0,
                y1: b.y1 + blob.y0,
                pixels: b
                    .pixels
                    .iter()
                    .map(|p| (p.0 + blob.x0 as u32, p.1 + blob.y0 as u32))
                    .collect(),
            }
        }));
    }
    out.retain(|b| !(top..=bottom).contains(&((b.y0 + b.y1) / 2.0)));
    out
}

/// What is behind the point of an accent that touches it
fn behind_accent(blob: &Blob, s: f32) -> Option<Blob> {
    /// Width of an accent up to its point, in staff spacings
    const ACCENT: f32 = 1.35;
    const WIDTH: std::ops::Range<f32> = 2.2..5.0;
    if !WIDTH.contains(&((blob.x1 - blob.x0) / s)) {
        return None;
    }
    let (left, right): (Vec<_>, Vec<_>) =
        (blob.pixels.iter().copied()).partition(|p| (p.0 as f32) < blob.x0 + ACCENT * s);
    // Two arms that come closer: heights between them near both ends
    let rows = |from: f32, to: f32| -> Vec<u32> {
        let columns = blob.x0 + from * s..blob.x0 + to * s;
        let mut rows: Vec<u32> = left
            .iter()
            .filter(|p| columns.contains(&(p.0 as f32)))
            .map(|p| p.1)
            .collect();
        rows.sort_unstable();
        rows.dedup();
        rows
    };
    let gap = |rows: &[u32]| rows.windows(2).map(|w| (w[1] - w[0]) as f32 / s).fold(0.0, f32::max);
    let height = |rows: &[u32]| Some((rows.last()? - rows.first()?) as f32 / s);
    let (open, closed) = (rows(0.0, 0.3), rows(0.9, 1.1));
    if gap(&open) < 0.3 || height(&open)? > 1.3 || gap(&closed) > 0.15 || height(&closed)? > 0.6 {
        return None;
    }
    let range = |all: Vec<u32>| Some((*all.iter().min()? as f32, *all.iter().max()? as f32 + 1.0));
    let (x0, x1) = range(right.iter().map(|p| p.0).collect())?;
    let (y0, y1) = range(right.iter().map(|p| p.1).collect())?;
    Some(Blob {
        x0,
        y0,
        x1,
        y1,
        pixels: right,
    })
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
fn blobs(staff: &CleanStaff, img: &BinaryImage, inside: bool, old: bool) -> Vec<Blob> {
    /// Largest size of a mark, in staff spacings
    const SIZE: (f32, f32) = (6.5, 4.2);
    /// The same with a slur that touches it
    const MAX_HEIGHT: f32 = 6.0;
    let s = staff.spacing;
    // A head on the outermost line with its stem looks like a p.
    let margin = 0.8 * s;
    let (top, bottom) = (staff.step_y(4) - margin, staff.step_y(-4) + margin);
    // Letters may touch the staff, but not lie on it.
    let placed = |b: &Blob| {
        let middle = (b.y0 + b.y1) / 2.0;
        b.pixels.len() as f32 >= 0.05 * s * s && (top..=bottom).contains(&middle) == inside
    };
    let small = |b: &Blob| b.x1 - b.x0 < SIZE.0 * s && b.y1 - b.y0 < SIZE.1 * s;
    let (mut out, large): (Vec<Blob>, Vec<Blob>) = pieces(img).into_iter().filter(placed).partition(small);
    // Slurs touch marks in old prints. Elsewhere, this would take notes apart whose beam is thin.
    if inside || !old {
        return out;
    }
    let mut rest = BinaryImage::from_fn(img.width(), img.height(), |_, _| false);
    let mut is_empty = true;
    for blob in large.iter().filter(|b| b.y1 - b.y0 < MAX_HEIGHT * s) {
        let others = without_curves(blob, s);
        is_empty &= others.is_empty();
        others.iter().for_each(|&(x, y)| rest.set(x as usize, y as usize, true));
    }
    if !is_empty {
        out.extend(pieces(&rest).into_iter().filter(|b| placed(b) && small(b)));
    }
    out
}

/// The ink of a large blob without long thin lines, if there are any: a slur can touch a mark.
fn without_curves(blob: &Blob, s: f32) -> Vec<(u32, u32)> {
    const THICKNESS: f32 = 0.42;
    const LENGTH: f32 = 2.5;
    const GAP: f32 = 2.0;
    let (w, h) = ((blob.x1 - blob.x0) as usize, (blob.y1 - blob.y0) as usize);
    let place = |&(x, y): &(u32, u32)| (x as usize - blob.x0 as usize, y as usize - blob.y0 as usize);
    let mut ink = BinaryImage::from_fn(w, h, |_, _| false);
    blob.pixels.iter().map(place).for_each(|(x, y)| ink.set(x, y, true));
    let mut thin = BinaryImage::from_fn(w, h, |_, _| false);
    for x in 0..w {
        let mut y = 0;
        while y < h {
            let start = y;
            while y < h && ink.get(x, y) {
                y += 1;
            }
            if y > start && (y - start) as f32 <= THICKNESS * s {
                (start..y).for_each(|y| thin.set(x, y, true));
            }
            y += 1;
        }
    }
    let long: Vec<Blob> = pieces(&thin)
        .into_iter()
        .filter(|b| b.x1 - b.x0 >= LENGTH * s)
        .collect();
    if long.is_empty() {
        return Vec::new();
    }
    let lines = long.iter().flat_map(|b| &b.pixels);
    lines.for_each(|&(x, y)| ink.set(x as usize, y as usize, false));
    // The line goes on where the letters touch it.
    let edge = |b: &Blob, x: f32| {
        let own = b.pixels.iter().filter(|p| p.0 as f32 == x).map(|p| p.1 as f32);
        own.fold((f32::MAX, 0.0f32), |a, y| (a.0.min(y), a.1.max(y)))
    };
    for a in &long {
        for b in long.iter().filter(|b| b.x0 >= a.x1 && b.x0 - a.x1 < GAP * s) {
            let (from, to) = (edge(a, a.x1 - 1.0), edge(b, b.x0));
            for x in a.x1 as usize..b.x0 as usize {
                let t = (x as f32 - a.x1 + 1.0) / (b.x0 - a.x1 + 1.0);
                let (top, bottom) = (from.0 + t * (to.0 - from.0), from.1 + t * (to.1 - from.1));
                let rows = (top.max(1.0) - 1.0) as usize..=(bottom as usize + 1).min(h - 1);
                rows.for_each(|y| ink.set(x, y, false));
            }
        }
    }
    let kept = blob.pixels.iter().filter(|p| {
        let (x, y) = place(p);
        ink.get(x, y)
    });
    kept.copied().collect()
}

/// All connected ink
fn pieces(img: &BinaryImage) -> Vec<Blob> {
    let (w, h) = (img.width(), img.height());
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
        out.push(Blob {
            x0: x0 as f32,
            y0: y0 as f32,
            x1: x1 as f32,
            y1: y1 as f32,
            pixels,
        });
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

/// Best place in an area (left, top, right, bottom) where a shape fits: its box and the quality.
pub(crate) fn best_place(
    staff: &CleanStaff,
    rows: &[&str],
    sizes: &[f32],
    [x0, y0, x1, y1]: [f32; 4],
) -> Option<([f32; 4], f32)> {
    let area = Blob {
        x0,
        y0,
        x1,
        y1,
        pixels: Vec::new(),
    };
    let letters = sizes.iter().map(|&size| Letter::new(' ', rows, size, staff.spacing));
    let hits = letters.flat_map(|l| find(&staff.cover, &area, &l, staff.spacing));
    let best = hits.max_by(|a, b| a.score.total_cmp(&b.score))?;
    let (x, y, half) = (best.x, best.y, best.half);
    Some(([x - half.0, y - half.1, x + half.0, y + half.1], best.score))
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
        // The paper around the letter from this column on. Most places do not need it.
        let mut papers = (i32::MIN / 2, [0.0; 8]);
        for (i, x) in columns.enumerate() {
            if i % inks.len() == 0 {
                inks = cover.means_all(x, y, &l.ink);
            }
            let ink = inks[i % inks.len()];
            if ink < MIN_LETTER {
                continue;
            }
            if x >= papers.0 + papers.1.len() as i32 {
                papers = (x, cover.means_all(x, y, &l.paper));
            }
            let score = ink - papers.1[(x - papers.0) as usize];
            if score < MIN_LETTER {
                continue;
            }
            let hit = Hit {
                name: l.name,
                text: l.text,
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

fn text(letters: &[Hit]) -> String {
    letters
        .iter()
        .map(|l| l.name)
        .collect::<String>()
        .replace(LIGATURE, "ff")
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
        // The upper half of an f resembles a p, but above the other one.
        ('p', 'p') if (l.y - first.y).abs() > 0.4 * s => true,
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
        && (1.8..2.75).contains(&(w / s))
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
        // The p of an "fp" goes below the line of the text. Heads and stems beside an f can look like a higher one.
        let is_low = a.name != 'f' || b.name != 'p' || b.y > a.y - 0.15 * s;
        (-s..0.5 * s).contains(&gap)
            && b.x - a.x > 0.6 * s
            && (a.y - b.y).abs() < 0.9 * s
            && same_size
            && is_low
            && a.text == b.text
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
    let is_tall = blob.y1 - blob.y0 >= TALL * s;
    let slanted = is_slanted(blob, s, inside);
    // The letter is clear, and at most about a quarter of the ink is beside it.
    let torn = |g: &[Hit], q: f32| g[0].score >= MIN_SINGLE && g[0].score - q < 0.4;
    let mut best: Option<(String, f32)> = None;
    let mut doubtful: Option<(String, f32)> = None;
    // Marks of two letters with their quality and that of the letters
    let mut pairs: Vec<(String, f32, [f32; 2])> = Vec::new();
    let mut groups: Vec<Vec<Hit>> = hits.iter().map(|h| vec![*h]).collect();
    for _ in 0..4 {
        for g in &groups {
            let mark = text(g);
            // Two letters of a book font in the staff can be a "pp" as well.
            let allowed = !inside || g.len() == 1 || !g[0].text;
            if allowed && MARKS.contains(&mark.as_str()) {
                let q = quality(g);
                if g.len() == 2 {
                    pairs.push((mark.clone(), q, [g[0].score, g[1].score]));
                }
                let min = match mark.as_str() {
                    // Nothing else is as tall and as slanted, so that other fonts are possible.
                    "f" if slanted && inside => MIN_INSIDE,
                    "f" if slanted => MIN_SLANTED,
                    "p" | "f" => MIN_SINGLE,
                    m if m.contains(['s', 'z']) => MIN_WITH_S,
                    "ff" if g.len() == 1 => MIN_LIGATURE,
                    // Beside an f, an "a" is similar to a second one, but not as much.
                    "ff" if g[0].text && is_tall && g.iter().all(|l| l.score >= MIN_SINGLE) => MIN_TALL,
                    "ff" if g[0].text && g.iter().all(|l| l.score >= MIN_PAIR) => MIN_PAIR,
                    "ff" if g[0].text => MIN_LIGATURE,
                    // Short words with a "y" at the end.
                    "mf" => 0.6,
                    // Two letters of their own are certain, even with remains of a barline beside them.
                    "pp" if inside => MIN_INSIDE,
                    _ => MIN_MARK,
                };
                if q >= min && !is_word(g, s) && best.as_ref().is_none_or(|b| q > b.1) {
                    best = Some((mark, q));
                } else if mark == "p"
                    && q >= MIN_DOUBTFUL
                    && !is_word(g, s)
                    && doubtful.as_ref().is_none_or(|b| q > b.1)
                {
                    doubtful = Some((mark, q));
                } else if mark == "f"
                    && slanted
                    && !inside
                    && q >= DOUBTFUL_F
                    && doubtful.as_ref().is_none_or(|d| d.1 == TORN_F)
                {
                    // Worn, but another staff can have the same mark there.
                    doubtful = Some((mark, DOUBTFUL_F));
                } else if mark == "f" && slanted && !inside && torn(g, q) && doubtful.is_none() {
                    doubtful = Some((mark, TORN_F));
                }
            }
        }
        groups = groups
            .iter()
            .flat_map(|g| {
                let next = hits.iter().filter(|h| follows(g.last().unwrap(), h));
                next.map(|h| [g.as_slice(), &[*h]].concat())
            })
            .filter(|g| MARKS.iter().any(|m| m.starts_with(&text(g))))
            .collect();
    }
    // The f is certain, but nothing explains all of the ink.
    let only_f = best.as_ref().is_none_or(|b| b.0 == "f");
    if let Some(q) = pale_sforzato(&pairs, blob, s).filter(|_| only_f && !inside) {
        return Some(("sf".into(), q));
    }
    best.or(doubtful)
}

/// Quality of an "sf" in the size of a mark whose s is so pale or torn that it is only a bit like one, but still more than
/// like an m
fn pale_sforzato(marks: &[(String, f32, [f32; 2])], blob: &Blob, s: f32) -> Option<f32> {
    const WIDTH: std::ops::Range<f32> = 2.1..3.3;
    const HEIGHT: std::ops::Range<f32> = 2.6..3.8;
    const MIN_LETTERS: [f32; 2] = [0.45, 0.67];
    const MIN_ALL: f32 = 0.42;
    let (w, h) = ((blob.x1 - blob.x0) / s, (blob.y1 - blob.y0) / s);
    if !WIDTH.contains(&w) || !HEIGHT.contains(&h) {
        return None;
    }
    let best = |mark: &str| {
        let own = marks.iter().filter(|m| m.0 == mark);
        own.max_by(|a, b| a.1.total_cmp(&b.1))
    };
    let (_, q, letters) = best("sf")?;
    let clear = letters.iter().zip(MIN_LETTERS).all(|(l, min)| *l >= min);
    (clear && *q >= MIN_ALL && best("mf").is_none_or(|m| m.1 < *q)).then_some(*q)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corrections::Joint;
    use crate::drawing::{Drawing, SPACING};
    use crate::heads::Known;
    use crate::{detect_durations, detect_heads};

    #[test]
    fn a_head_on_a_ledger_line_looks_like_a_small_ff() {
        let can_be_notes = |mark: &str, half_width: f32, score: f32| {
            let mark = Dynamic {
                mark: mark.to_string(),
                staff: 0,
                x: 100.0,
                y: 50.0,
                half_width,
                half_height: 10.0,
                score,
            };
            mark.can_be_notes()
        };
        assert!(can_be_notes("ff", 10.2, 0.8));
        assert!(!can_be_notes("ff", 13.0, 0.8));
        assert!(!can_be_notes("f", 10.2, 0.8));
        assert!(can_be_notes("pp", 20.0, 0.6) && !can_be_notes("pp", 20.0, 0.7));
    }

    #[test]
    fn pale_s_before_a_clear_f() {
        // Quality with an s and with an m, for a mark of this size in staff spacings
        let read = |(w, h): (f32, f32), sf: (f32, [f32; 2]), mf: f32| {
            let blob = Blob {
                x0: 100.0,
                x1: 100.0 + w * SPACING,
                y0: 50.0,
                y1: 50.0 + h * SPACING,
                pixels: Vec::new(),
            };
            let marks = [("sf".to_string(), sf.0, sf.1), ("mf".to_string(), mf, [0.6, 0.8])];
            pale_sforzato(&marks, &blob, SPACING)
        };
        assert_eq!(read((2.6, 3.0), (0.5, [0.5, 0.75]), 0.4), Some(0.5));
        // It is more like an m, or hardly like an s, or the f is unclear as well.
        assert_eq!(read((2.6, 3.0), (0.5, [0.5, 0.75]), 0.55), None);
        assert_eq!(read((2.6, 3.0), (0.5, [0.4, 0.85]), 0.4), None);
        assert_eq!(read((2.6, 3.0), (0.5, [0.6, 0.6]), 0.4), None);
        // A longer word, and a lower one
        assert_eq!(read((3.6, 3.0), (0.5, [0.5, 0.75]), 0.4), None);
        assert_eq!(read((2.6, 2.2), (0.5, [0.5, 0.75]), 0.4), None);
    }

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
            detect_inside(&views[0], 0, &taken, true)
                .into_iter()
                .map(|d| d.mark)
                .collect()
        };
        assert_eq!(marks(Vec::new()), ["pp"]);
        // What belongs to other symbols is none.
        assert!(marks(vec![[0.0, 0.0, f32::MAX, f32::MAX]]).is_empty());
    }

    #[test]
    fn foot_in_the_staff() {
        let mut page = Drawing::staff();
        // The top line runs through its lower third.
        let y = page.y(4) - 0.6 * SPACING;
        page.letter(&glyphs::F, (400.0, y));
        // In the middle of the staff, it can be something else.
        page.letter(&glyphs::F, (800.0, page.y(0)));
        let views = page.views();
        let places = |old: bool| -> Vec<(String, i32)> {
            let found = detect_inside(&views[0], 0, &[], old);
            found
                .into_iter()
                .map(|d| (d.mark, (d.x / 100.0).round() as i32))
                .collect()
        };
        assert_eq!(places(false), [("f".to_string(), 4)]);
        assert_eq!(places(true).len(), 2);
    }

    #[test]
    fn p_on_the_lowest_line() {
        let mut page = Drawing::staff();
        page.letter(&glyphs::P, (400.0, page.y(-4) + 0.1 * SPACING));
        page.letter(&glyphs::P, (800.0, page.y(0)));
        let views = page.views();
        let found = detect_inside(&views[0], 0, &[], false);
        assert!(
            found.len() == 1 && found[0].mark == "p" && (found[0].x - 400.0).abs() < 10.0,
            "{found:?}"
        );
        assert!(detect_inside(&views[0], 0, &[], true).is_empty());
    }

    #[test]
    fn slur_right_behind_a_letter() {
        let marks = |word: bool| {
            let mut page = Drawing::staff();
            let (x, y) = (400.0, page.y(-10));
            page.letter(&glyphs::P, (x, y));
            let place = |k: i32| {
                let t = k as f32 / 12.0;
                (x + (1.1 + 2.8 * t) * SPACING, y - (0.3 + 2.0 * t * (1.0 - t)) * SPACING)
            };
            for k in 0..12 {
                page.line(place(k), place(k + 1), 3.0);
                if word && k % 3 == 0 {
                    page.line(place(k), (place(k).0, y + 0.4 * SPACING), 3.0);
                }
            }
            let found = detect_dynamics(page.views().iter().enumerate(), false);
            found.into_iter().map(|d| d.mark).collect::<Vec<_>>()
        };
        assert_eq!(marks(false), ["p"]);
        assert!(marks(true).is_empty());
    }

    #[test]
    fn hairpin_at_the_last_letter() {
        let marks = |forte: bool, hairpin: bool| {
            let mut page = Drawing::staff();
            let (x, y) = (400.0, page.y(-11));
            if forte {
                page.letter(&glyphs::F, (x, y));
            }
            page.letter(&glyphs::P, (x + 1.45 * SPACING, y + 0.3 * SPACING));
            for side in [-1.0, 1.0] {
                let end = (x + 10.0 * SPACING, y + 0.6 * side * SPACING);
                page.line((x + 2.0 * SPACING, y), end, 3.0);
            }
            let views = page.views();
            let mut found = detect_dynamics(views.iter().enumerate(), false);
            let point = Hairpin {
                staff: 0,
                kind: HairpinKind::Crescendo,
                from: (x + 2.1 * SPACING, y),
                to: (x + 10.0 * SPACING, y),
                opening: 1.2 * SPACING,
                score: 1.0,
                manual: false,
            };
            let hairpins = if hairpin { vec![point] } else { Vec::new() };
            found.extend(marks_at_hairpins(&hairpins, &found, &views));
            found.into_iter().map(|d| d.mark).collect::<Vec<_>>()
        };
        assert_eq!(marks(true, false), ["fp"]);
        // Alone, it could be a note at a thin beam.
        assert!(marks(false, false).is_empty());
        assert_eq!(marks(false, true), ["p"]);
    }

    /// The view that reaches furthest shows only what the others cut off.
    #[test]
    fn marks_far_below_the_staff() {
        let mut page = Drawing::staff();
        page.letter(&glyphs::F, (400.0, page.y(-12)));
        page.letter(&glyphs::F, (700.0, page.y(-20)));
        let view = page.views().remove(0);
        let found = |margin: f32| {
            let view = view.taller(&page.level(), margin);
            let found = detect_dynamics([(0, &view)].into_iter(), false);
            found.iter().map(|d| d.x.round() as i32 / 100).collect::<Vec<_>>()
        };
        assert_eq!((found(TALLER), found(TALLER + 3.0)), (vec![4], vec![7]));
    }

    #[test]
    fn narrow_sforzato() {
        let mut page = Drawing::staff();
        let y = page.y(-10);
        page.letter(&glyphs::TEXT_S, (400.0, y + 0.15 * SPACING));
        page.letter(&glyphs::TEXT_F, (400.0 + 1.15 * SPACING, y));
        let views = page.views();
        let found = detect_dynamics(views.iter().enumerate(), false);
        let marks: Vec<&str> = found.iter().map(|d| &*d.mark).collect();
        assert_eq!(marks, ["sf"]);
    }

    #[test]
    fn marks_without_their_dots() {
        let blob = |x: u32, y: u32, w: u32, h: u32| Blob {
            x0: x as f32,
            y0: y as f32,
            x1: (x + w) as f32,
            y1: (y + h) as f32,
            pixels: (0..w * h).map(|k| (x + k % w, y + k / w)).collect(),
        };
        // Two letters, a dot below the first one, and one outside of the word
        let parts = [
            blob(100, 110, 14, 20),
            blob(118, 95, 20, 44),
            blob(102, 132, 7, 7),
            blob(150, 132, 7, 7),
        ];
        let mut word = parts[0].clone();
        parts[1..3].iter().for_each(|b| word.add(b));
        let rest = without_each_dot(&word, &parts, 20.0);
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0].pixels.len(), 14 * 20 + 20 * 44);
        assert_eq!((rest[0].x0, rest[0].y0, rest[0].y1), (100.0, 95.0, 139.0));
        assert!(without_each_dot(&parts[2], &parts, 20.0).is_empty());
    }

    #[test]
    fn marks_in_a_book_font() {
        let mut page = Drawing::staff();
        let y = page.y(-10);
        page.letter(&glyphs::TEXT_FF, (400.0, y));
        let views = page.views();
        let found = detect_dynamics(views.iter().enumerate(), false);
        let marks: Vec<&str> = found.iter().map(|d| &*d.mark).collect();
        assert_eq!(marks, ["ff"]);
    }

    #[test]
    fn loud_and_soft_at_once() {
        let mut page = Drawing::staff();
        let y = page.y(-10);
        let second = [
            (300.0, &glyphs::P[..], 0.3),
            (700.0, &glyphs::F[..], 0.0),
            (1100.0, &glyphs::P[..], -0.8),
        ];
        for (x, letter, low) in second {
            page.letter(&glyphs::F, (x, y));
            page.letter(letter, (x + 1.4 * SPACING, y + low * SPACING));
        }
        let views = page.views();
        let found = detect_dynamics(views.iter().enumerate(), false);
        let marks: Vec<&str> = found.iter().map(|d| &*d.mark).collect();
        // The last one is no letter behind an f.
        assert_eq!(marks[..2], ["fp", "ff"]);
        assert!(marks[2..].iter().all(|m| *m != "fp"));
    }

    #[test]
    fn mark_on_top_of_a_rest() {
        let mut page = Drawing::staff();
        let y = page.y(9);
        page.letter(&glyphs::M, (400.0 - 1.45 * SPACING, y + 0.1 * SPACING));
        page.letter(&glyphs::F, (400.0, y));
        // An f alone could also be a part of another sign.
        page.letter(&glyphs::F, (800.0, y));
        for x in [390.0, 790.0] {
            page.line((x, y + 1.2 * SPACING), (x + 10.0, y + 2.6 * SPACING), 4.0);
            page.line((x + 10.0, y + 2.6 * SPACING), (x, y + 3.6 * SPACING), 5.0);
            page.line((x, y + 3.6 * SPACING), (x + 10.0, y + 4.6 * SPACING), 4.0);
        }
        let views = page.views();
        let found = detect_dynamics(views.iter().enumerate(), false);
        let marks: Vec<&str> = found.iter().map(|d| &*d.mark).collect();
        assert_eq!(marks, ["mf"]);
    }

    #[test]
    fn a_doubtful_p_needs_another_staff() {
        let views: Vec<CleanStaff> = (0..3).flat_map(|_| Drawing::staff().views()).collect();
        let mark = |staff: usize, x: f32, score: f32| Dynamic {
            mark: "p".into(),
            staff,
            x,
            y: views[staff].staff.y_at(5.0, x),
            half_width: 0.8 * SPACING,
            half_height: 0.8 * SPACING,
            score,
        };
        let all = vec![
            mark(0, 500.0, 0.66),
            mark(0, 700.0, 0.66),
            mark(1, 505.0, 0.8),
            mark(2, 700.0, 0.8),
        ];
        let left = |joints: [Joint; 2]| {
            let mut all = all.clone();
            settle_doubtful(&mut all, &System::from_joints(&joints), &views);
            all.iter().map(|d| (d.staff, d.x)).collect::<Vec<_>>()
        };
        // The one at 700 stands above a clear one of another system.
        assert_eq!(
            left([Joint::System, Joint::Separate]),
            [(0, 500.0), (1, 505.0), (2, 700.0)]
        );
        assert_eq!(left([Joint::Separate; 2]), [(1, 505.0), (2, 700.0)]);
    }

    #[test]
    fn flags_in_the_staff() {
        let mut page = Drawing::staff();
        page.head(400.0, 3, 1.0);
        page.stem(400.0, 3, 1.0, page.y(-4));
        let views = page.views();
        let mut known = Known::default();
        let mut heads = detect_heads(&views, &known);
        detect_durations(&views, &mut known, &mut heads);
        assert_eq!(heads.len(), 1);
        let mark = |mark: &str, x: f32| Dynamic {
            mark: mark.to_string(),
            staff: 0,
            x,
            y: page.y(-3),
            half_width: 0.5 * SPACING,
            half_height: SPACING,
            score: 1.0,
        };
        assert!(is_flag(&mark("f", 395.0), &heads, &views[0]));
        assert!(!is_flag(&mark("f", 500.0), &heads, &views[0]));
        assert!(!is_flag(&mark("pp", 395.0), &heads, &views[0]));
    }

    #[test]
    fn mark_before_a_word_on_a_higher_line() {
        let s = SPACING;
        let height = glyphs::P.len() as f32 / glyphs::PER_SPACE * s;
        let half = glyphs::P[0].len() as f32 / glyphs::PER_SPACE * s / 2.0;
        // `line`: where the letters behind the mark stand, as a share of its height
        let marks = |line: f32, connected: bool| {
            let mut page = Drawing::staff();
            let y = page.y(-11);
            page.letter(&glyphs::P, (400.0, y));
            let bottom = y + (line - 0.5) * height;
            let place = |k: usize| 400.0 + half + 0.4 * s + 0.5 * s * k as f32;
            for k in 0..8 {
                page.line((place(k), bottom - 1.4 * s), (place(k), bottom - 3.0), 5.0);
            }
            if connected {
                page.line((place(0), bottom - s), (place(7), bottom - s), 3.0);
            }
            let views = page.views();
            let found = detect_dynamics(views.iter().enumerate(), false);
            found.into_iter().map(|d| d.mark).collect::<Vec<_>>()
        };
        assert_eq!(marks(0.3, false), ["p"]);
        assert_eq!(marks(0.3, true), ["p"]);
        // The first letter of a word
        assert!(marks(0.7, false).is_empty() && marks(0.7, true).is_empty());
    }

    #[test]
    fn f_on_a_barline_before_a_clear_p() {
        for (width, apart) in [(3.0, 1.3), (5.0, 1.5), (7.0, 1.7)] {
            let mut page = Drawing::staff();
            let y = page.y(-9);
            page.letter(&glyphs::F, (400.0, y));
            page.letter(&glyphs::P, (400.0 + apart * SPACING, y + 0.1 * SPACING));
            let left = 400.0 - 0.7 * SPACING;
            page.line((left, page.y(4)), (left, y + 4.0 * SPACING), width);
            let views = page.views();
            let found = detect_dynamics(views.iter().enumerate(), false);
            let marks: Vec<&str> = found.iter().map(|d| &d.mark[..]).collect();
            assert_eq!(marks, ["fp"]);
        }
    }

    #[test]
    fn mark_that_touches_a_barline() {
        // Width of the barline in a usual and in a small photo
        let read = |width: f32, small: bool| {
            let mut page = Drawing::staff();
            let y = page.y(-11);
            page.letter(&glyphs::M, (400.0 - 1.45 * SPACING, y + 0.1 * SPACING));
            page.letter(&glyphs::F, (400.0, y));
            let left = 400.0 - 1.45 * SPACING - glyphs::M[0].len() as f32 / glyphs::PER_SPACE * SPACING / 2.0;
            page.line((left, page.y(4)), (left, y + 2.0 * SPACING), width);
            let views = if small { page.small_views() } else { page.views() };
            let found = detect_dynamics(views.iter().enumerate(), false);
            found.iter().map(|d| d.mark.clone()).collect::<Vec<_>>()
        };
        for (width, small) in [(3.0, false), (6.0, false), (3.0, true), (5.0, true)] {
            assert_eq!(read(width, small), ["mf"], "{width} {small}");
        }
    }

    #[test]
    fn mark_below_a_beam() {
        let marks = |beam: bool| {
            let mut page = Drawing::staff();
            let y = page.y(-10);
            page.letter(&glyphs::M, (400.0, y + 0.1 * SPACING));
            page.letter(&glyphs::F, (400.0 + 1.45 * SPACING, y));
            if beam {
                let top = y - glyphs::F.len() as f32 / glyphs::PER_SPACE * SPACING / 2.0;
                page.line((425.0, top - 3.0), (600.0, top - 3.0), 10.0);
                page.line((590.0, top - 3.0), (590.0, page.y(0)), 3.0);
            }
            let found = detect_dynamics(page.views().iter().enumerate(), false);
            found.into_iter().map(|d| d.mark).collect::<Vec<_>>()
        };
        assert_eq!([marks(false), marks(true)], [["mf"], ["mf"]]);
    }

    #[test]
    fn another_staff_tells_a_torn_letter() {
        // Dots before the f, and the mark of the other staff
        let read = |dots: bool, other: &str, score: f32| {
            let mut page = Drawing::staff();
            let y = page.y(-10);
            page.letter(&glyphs::F, (500.0, y));
            if dots {
                page.line((479.0, y - 5.0), (481.0, y - 3.0), 4.0);
                page.line((475.0, y + 7.0), (476.0, y + 9.0), 4.0);
            }
            let views: Vec<CleanStaff> = [page.views(), Drawing::staff().views()].concat();
            let mark = |staff: usize, mark: &str| Dynamic {
                mark: mark.into(),
                staff,
                x: 500.0,
                y,
                half_width: SPACING,
                half_height: 1.3 * SPACING,
                score: 0.9,
            };
            let mut all = vec![mark(0, "f"), mark(1, other)];
            all[0].score = score;
            settle_doubtful(&mut all, &System::from_joints(&[Joint::System]), &views);
            all.remove(0).mark
        };
        assert_eq!(read(true, "sf", 0.9), "sf");
        assert_eq!([read(false, "sf", 0.9), read(true, "f", 0.9)], ["f", "f"]);
        // With ink around it, the f stays only as a part of the "sf". Otherwise only the other mark is left.
        assert_eq!(read(true, "sf", TORN_F), "sf");
        assert_eq!([read(false, "sf", TORN_F), read(true, "f", TORN_F)], ["sf", "f"]);
    }

    #[test]
    fn another_staff_tells_a_mark_at_the_edge_of_the_picture() {
        const ABOVE: f32 = 160.0;
        // A mark in both staves, so many rows cut off above the first one
        let read = |marks: [[&[&str]; 2]; 2], rows: u32| {
            let draw = |letters: [&[&str]; 2], x: f32| {
                let mut page = Drawing::staff();
                page.letter(letters[0], (x - 16.0, ABOVE));
                page.letter(letters[1], (x + 12.0, ABOVE));
                page
            };
            let (mut first, second) = (draw(marks[0], 480.0), draw(marks[1], 500.0));
            first.cut_off(rows);
            let views: Vec<CleanStaff> = [first.views(), second.views()].concat();
            let other = Dynamic {
                mark: "mf".into(),
                staff: 1,
                x: 500.0,
                y: ABOVE,
                half_width: 1.6 * SPACING,
                half_height: 1.2 * SPACING,
                score: 0.9,
            };
            cut_off_marks(&[other], &System::from_joints(&[Joint::System]), &views)
        };
        let (mf, pp): ([&[&str]; 2], [&[&str]; 2]) = ([&glyphs::M, &glyphs::F], [&glyphs::P, &glyphs::P]);
        let found = read([mf, mf], ABOVE as u32 + 2);
        assert!(
            found.len() == 1 && found[0].mark == "mf" && found[0].staff == 0,
            "{found:?}"
        );
        assert!((found[0].x - 480.0).abs() < 4.0, "{found:?}");
        // Another mark, and a whole one
        assert!(read([pp, mf], ABOVE as u32 + 2).is_empty());
        assert!(read([mf, mf], 0).is_empty());
    }

    #[test]
    fn covered_f_needs_another_staff() {
        let views = [Drawing::staff().views(), Drawing::staff().views()].concat();
        let read = |score: f32, other: &str| {
            let mark = |staff: usize, mark: &str, score: f32| Dynamic {
                mark: mark.into(),
                staff,
                x: 500.0,
                y: 100.0,
                half_width: SPACING,
                half_height: SPACING,
                score,
            };
            let mut all = vec![mark(0, "f", score), mark(1, other, 0.9)];
            settle_doubtful(&mut all, &System::from_joints(&[Joint::System]), &views);
            all.len() == 2
        };
        assert!(read(DOUBTFUL_F, "sf") && read(DOUBTFUL_F, "f") && read(0.9, "p"));
        assert!(!read(DOUBTFUL_F, "p"));
    }

    #[test]
    fn a_worn_f_is_doubtful() {
        // Thin strokes that rise from left to right, or stand upright, and the share of their height that the letter explains
        let read = |lean: f32, score: f32, height: f32| {
            let (w, h) = (46.0, 54.0);
            let row = |y: u32| {
                let x = (w - 4.0) * (0.5 + lean * (0.5 - y as f32 / h));
                (0..4).map(move |k| (x as u32 + k, y))
            };
            let blob = Blob {
                x0: 0.0,
                y0: 0.0,
                x1: w,
                y1: h,
                pixels: (0..h as u32).flat_map(row).collect(),
            };
            let hit = Hit {
                name: 'f',
                text: true,
                size: 1.0,
                x: w / 2.0,
                y: h / 2.0,
                half: (w / 2.0, height * h / 2.0),
                score,
            };
            best_mark(&[hit], &blob, 20.0, false)
        };
        assert_eq!(read(1.0, 0.6, 1.0), Some(("f".into(), 0.6)));
        assert_eq!(read(1.0, 0.53, 1.0), Some(("f".into(), DOUBTFUL_F)));
        assert_eq!([read(1.0, 0.45, 1.0), read(0.0, 0.53, 1.0)], [None, None]);
        // A clear one beside other ink
        assert_eq!(read(1.0, 0.7, 0.7), Some(("f".into(), TORN_F)));
        assert_eq!([read(1.0, 0.7, 0.5), read(1.0, 0.62, 0.7)], [None, None]);
    }

    #[test]
    fn trills_are_no_dynamics() {
        let read = |rows: &[&str], score: f32| {
            let mut page = Drawing::staff();
            page.letter(rows, (500.0, page.y(9)));
            let view = &page.views()[0];
            let (x, y) = view.geometry.from_page(500.0, page.y(9));
            let half = [rows[0].len(), rows.len()].map(|n| n as f32 / glyphs::PER_SPACE * view.spacing / 2.0);
            is_trill(view, [x - half[0], y - half[1], x + half[0], y + half[1]], score)
        };
        assert!(read(&glyphs::TRILL, 0.6));
        // A mark that is clearer, and another letter
        assert!(!read(&glyphs::TRILL, 1.1) && !read(&glyphs::F, 0.6));
    }

    #[test]
    fn slanted_marks() {
        // A stroke from the lower left to the upper right corner, with size in staff spacings
        let slanted = |w: f32, h: f32| {
            let s = 20.0;
            let (w, h) = (w * s, h * s);
            let row = |y: u32| {
                let x = (w - 4.0) * (1.0 - y as f32 / h);
                (0..4).map(move |k| (x as u32 + k, y))
            };
            let blob = Blob {
                x0: 0.0,
                y0: 0.0,
                x1: w,
                y1: h,
                pixels: (0..h as u32).flat_map(row).collect(),
            };
            is_slanted(&blob, s, false)
        };
        assert!(slanted(2.2, 2.6) && slanted(2.7, 2.6));
        assert!(!slanted(3.0, 2.6) && !slanted(2.2, 2.0));
    }

    #[test]
    fn pieces_hide_a_slanted_letter() {
        let s = 20.0;
        let blob = |at: (f32, f32), size: (f32, f32), left: fn(f32) -> f32, width: u32| Blob {
            x0: at.0,
            y0: at.1,
            x1: at.0 + size.0,
            y1: at.1 + size.1,
            pixels: (0..size.1 as u32)
                .flat_map(|y| {
                    let x = at.0 + left(y as f32 / size.1) * (size.0 - width as f32);
                    (0..width).map(move |k| (x as u32 + k, at.1 as u32 + y))
                })
                .collect(),
        };
        // A stroke from the lower left to the upper right corner, and what is left of a letter beside it
        let letter = blob((100.0, 100.0), (2.6 * s, 2.8 * s), |y| 1.0 - y, 4);
        let pieces = [
            blob((100.0, 119.0), (0.45 * s, 1.1 * s), |_| 0.0, 9),
            blob((110.0, 121.0), (0.3 * s, 0.35 * s), |_| 0.0, 6),
        ];
        let mut word = letter.clone();
        pieces.iter().for_each(|b| word.add(b));
        let parts = [&pieces[..], &[letter]].concat();
        assert!(!is_slanted(&word, s, false) && is_slanted(tallest(&word, &parts).unwrap(), s, false));
    }

    #[test]
    fn pp_at_a_stem_needs_another_staff() {
        let views: Vec<CleanStaff> = (0..2).flat_map(|_| Drawing::staff().views()).collect();
        let mark = |staff: usize, x: f32, score: f32| Dynamic {
            mark: "pp".into(),
            staff,
            x,
            y: views[staff].staff.y_at(5.0, x),
            half_width: 1.8 * SPACING,
            half_height: 0.8 * SPACING,
            score,
        };
        // How far the one of the other staff is shifted, in staff spacings
        let left = |shift: f32| {
            let mut all = vec![mark(0, 500.0, DOUBTFUL_PP), mark(1, 500.0 + shift * SPACING, 0.8)];
            settle_doubtful(&mut all, &System::from_joints(&[Joint::System]), &views);
            all.len()
        };
        assert_eq!([left(0.0), left(1.3), left(2.0)], [2, 2, 1]);
    }

    #[test]
    fn p_that_touches_an_accent() {
        // `apart`: how far the arms are away from each other, in staff spacings
        let marks = |apart: f32| {
            let mut page = Drawing::staff();
            let (x, y) = (500.0, page.y(-9));
            page.letter(&glyphs::P, (x, y));
            // A word right behind it
            page.letter(&glyphs::M, (x + 1.8 * SPACING, y));
            let tip = (x - 0.55 * SPACING, y + 0.3 * SPACING);
            for side in [-0.5, 0.5] {
                page.line((tip.0 - 1.5 * SPACING, tip.1 + side * apart * SPACING), tip, 3.0);
            }
            let found = detect_dynamics(page.views().iter().enumerate(), false);
            found.into_iter().map(|d| d.mark).collect::<Vec<_>>()
        };
        assert_eq!(marks(0.9), ["p"]);
        // This is no accent.
        assert!(marks(2.0).is_empty());
    }

    #[test]
    fn two_letters_f_of_a_book_font() {
        let s = SPACING;
        // Quality of the second letter
        let read = |tall: bool, second: f32| {
            let hit = |x: f32, score: f32| Hit {
                name: 'f',
                text: true,
                size: 1.05,
                x,
                y: 100.0,
                half: (0.8 * s, if tall { 1.15 * s } else { 1.1 * s }),
                score,
            };
            let half = if tall { 1.31 * s } else { s };
            let rows = || (100 - half as u32..100 + half as u32).step_by(2);
            let pixels = rows().flat_map(|y| (90..135).map(move |x| (x, y))).collect();
            let blob = Blob {
                x0: 90.0,
                y0: 100.0 - half,
                x1: 135.0,
                y1: 100.0 + half,
                pixels,
            };
            best_mark(&[hit(100.0, 0.68), hit(100.0 + 1.15 * s, second)], &blob, s, false).map(|b| b.0)
        };
        assert_eq!(read(false, 0.635).as_deref(), Some("ff"));
        assert_ne!(read(false, 0.61).as_deref(), Some("ff"));
        // Large letters with a little ink beside them
        assert_eq!(read(true, 0.68).as_deref(), Some("ff"));
        assert_ne!(read(true, 0.64).as_deref(), Some("ff"));
    }
}

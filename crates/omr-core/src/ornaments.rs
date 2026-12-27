//! Trills (the letters "tr" above a note) and tremolos between two whole notes, whose strokes lie between the heads.

use crate::articulations::{Articulation, ArticulationKind};
use crate::components::{Component, all_components};
use crate::dynamics::best_place;
use crate::glyphs;
use crate::heads::{NoteHead, StemDirection};
use crate::symbols::CleanStaff;

/// Tremolos of all staves. Together, both notes take the time that each of them has the shape of, so their heads get
/// half of their value.
pub(crate) fn detect_tremolos(views: &[CleanStaff], heads: &mut [NoteHead]) -> Vec<Articulation> {
    let mut out: Vec<Articulation> = Vec::new();
    for (i, view) in views.iter().enumerate().filter(|(_, v)| !v.written) {
        let pairs = whole_pairs(i, heads, view.spacing);
        if pairs.is_empty() {
            continue;
        }
        let bars: Vec<Component> = all_components(view)
            .into_iter()
            .filter(|c| is_stroke(c, view.spacing))
            .collect();
        for (a, b) in pairs {
            let Some((edges, strokes)) = strokes_between(&bars, heads[a[0]].view, heads[b[0]].view, view.spacing)
            else {
                continue;
            };
            for &h in a.iter().chain(&b) {
                let head = &mut heads[h];
                if !head.manual {
                    (head.value, head.dots) = (2, 0);
                    head.alternatives.clear();
                }
            }
            let mark = placed(view, i, ArticulationKind::Tremolo, edges, Some(a[0]));
            out.push(Articulation {
                to: Some(b[0]),
                strokes,
                ..mark
            });
        }
    }
    out
}

/// Neighboring notes or chords without stems in the same measure
fn whole_pairs(staff: usize, heads: &[NoteHead], s: f32) -> Vec<(Vec<usize>, Vec<usize>)> {
    let mut own: Vec<usize> = (0..heads.len()).filter(|&h| heads[h].staff == staff).collect();
    own.sort_by(|&a, &b| heads[a].view.0.total_cmp(&heads[b].view.0));
    let mut chords: Vec<Vec<usize>> = Vec::new();
    for h in own {
        match chords.last_mut() {
            Some(c) if heads[h].view.0 - heads[c[0]].view.0 < 0.6 * s => c.push(h),
            _ => chords.push(vec![h]),
        }
    }
    let whole = |c: &[usize]| c.iter().all(|&h| heads[h].stem.is_none() && heads[h].grace.is_none());
    let pairs = chords
        .windows(2)
        .filter(|p| whole(&p[0]) && whole(&p[1]) && heads[p[0][0]].measure == heads[p[1][0]].measure);
    pairs.map(|p| (p[0].clone(), p[1].clone())).collect()
}

/// A straight bar as thick as a beam, level or rising
fn is_stroke(c: &Component, s: f32) -> bool {
    const LENGTH: std::ops::Range<f32> = 0.9..5.0;
    const THICKNESS: std::ops::Range<f32> = 0.22..0.7;
    /// Rise of a bar compared with its length
    const MAX_SLOPE: f32 = 0.8;
    const MAX_ROUGH: f32 = 0.2;
    let (w, h) = (c.width(), c.height());
    if !LENGTH.contains(&(w / s)) || h > w {
        return false;
    }
    // Middle of the ink in the columns at both ends and in the middle
    let level = |at: f32| {
        let x = c.left + at * w;
        let (sum, n) = c
            .rows
            .iter()
            .filter(|r| r.1 as f32 <= x && x < r.2 as f32)
            .fold((0.0, 0), |a, r| (a.0 + r.0 as f32, a.1 + 1));
        (sum / n.max(1) as f32, n as f32 / s)
    };
    let ends = [0.15, 0.5, 0.85].map(level);
    let slope = (ends[2].0 - ends[0].0) / (0.7 * w);
    let straight = (ends[1].0 - (ends[0].0 + ends[2].0) / 2.0).abs() < 0.15 * s;
    let even = ends.iter().all(|e| THICKNESS.contains(&e.1));
    let full = ends[1].1 * s + slope.abs() * w;
    straight && even && slope.abs() <= MAX_SLOPE && (h - full).abs() <= 2.0 * MAX_ROUGH * s
}

/// Box and number of the strokes between two heads.
fn strokes_between(bars: &[Component], a: (f32, f32), b: (f32, f32), s: f32) -> Option<([f32; 4], u32)> {
    const COUNT: std::ops::RangeInclusive<usize> = 2..=4;
    /// Half a whole note
    const HEAD: f32 = 0.7;
    const MAX_SHIFT: f32 = 0.4;
    let (top, bottom) = (a.1.min(b.1) - 3.0 * s, a.1.max(b.1) + 3.0 * s);
    let inside =
        |c: &&Component| c.left >= a.0 + HEAD * s && c.right <= b.0 - HEAD * s && c.top >= top && c.bottom <= bottom;
    let own: Vec<&Component> = bars.iter().filter(inside).collect();
    let first = own.first()?;
    let same = |c: &&Component| (c.left - first.left).abs().max((c.right - first.right).abs()) <= MAX_SHIFT * s;
    if !COUNT.contains(&own.len()) || !own.iter().all(same) {
        return None;
    }
    let edge = |value: fn(&Component) -> f32| own.iter().map(move |c| value(c));
    let edges = [
        edge(|c| c.left).fold(f32::MAX, f32::min),
        edge(|c| c.top).fold(f32::MAX, f32::min),
        edge(|c| c.right).fold(f32::MIN, f32::max),
        edge(|c| c.bottom).fold(f32::MIN, f32::max),
    ];
    Some((edges, own.len() as u32))
}

/// Trills of all staves.
pub(crate) fn detect_trills(views: &[CleanStaff], heads: &[NoteHead]) -> Vec<Articulation> {
    const SIZES: [f32; 5] = [0.95, 1.05, 1.15, 1.28, 1.4];
    const MIN_SCORE: f32 = 0.73;
    const MIN_INK: f32 = 0.5;
    /// Largest distance of the letters from the note, in staff spacings
    const REACH: f32 = 4.5;
    const CLEAR: f32 = 0.8;
    /// Height of a quarter rest
    const HIGH: f32 = 2.4;
    let mut out: Vec<Articulation> = Vec::new();
    for (i, view) in views.iter().enumerate().filter(|(_, v)| !v.written && !v.is_coarse()) {
        let s = view.spacing;
        let mut found: Vec<(f32, Articulation)> = Vec::new();
        let mut parts: Option<Vec<Component>> = None;
        for (k, h) in heads
            .iter()
            .enumerate()
            .filter(|(_, h)| h.staff == i && h.grace.is_none())
        {
            let tip = h
                .tip
                .filter(|_| h.stem == Some(StemDirection::Up))
                .map_or(h.view.1, |t| t.1);
            let bottom = view.step_y(4).min(h.view.1 - 0.5 * s);
            let area = [
                h.view.0 - 1.6 * s,
                tip.min(bottom) - REACH * s,
                h.view.0 + 1.6 * s,
                bottom,
            ];
            // Is there enough ink for two letters at all?
            let [left, top, right, below] = area.map(|v| v as i32);
            let ink = view.cover.mean_in(left..right, top..below) * ((right - left) * (below - top)) as f32;
            if ink < MIN_INK * s * s {
                continue;
            }
            let Some((edges, score)) = best_place(view, &glyphs::TRILL, &SIZES, area) else {
                continue;
            };
            let word = is_word(view, edges, score >= CLEAR) && !(score >= CLEAR && has_wavy_line(view, edges));
            if score < MIN_SCORE || word || is_narrow(view, edges) {
                continue;
            }
            // A quarter rest above the staff is much higher than wide, and goes on above or below the letters.
            let rest = |c: &Component| {
                let within = c.left >= edges[0] - 0.4 * s && c.right <= edges[2] + 0.4 * s;
                let common = c.bottom.min(edges[3]) - c.top.max(edges[1]);
                within && common >= 0.8 * (edges[3] - edges[1]) && c.height() >= HIGH * s
            };
            if parts.get_or_insert_with(|| all_components(view)).iter().any(rest) {
                continue;
            }
            // A head with a ledger line and a stem is similar.
            let trill = placed(view, i, ArticulationKind::Trill, edges, Some(k));
            if heads.iter().any(|h| trill.contains(h.x, h.y)) {
                continue;
            }
            // So are the flag and the stroke at the stem of a grace note. The beam of others can end beside the letters.
            let [left, top, right, bottom] = edges;
            let quarter = 0.25 * (right - left);
            let has_tip =
                |t: (f32, f32)| (left + quarter..right - quarter).contains(&t.0) && (top..bottom).contains(&t.1);
            let grace = |h: &NoteHead| h.staff == i && h.grace.is_some() && h.tip.is_some_and(has_tip);
            if heads.iter().any(grace) {
                continue;
            }
            found.push((score, trill));
        }
        // It belongs to the nearest note below it, and of a chord to the uppermost one.
        let distance = |a: &Articulation| {
            let h = &heads[a.head.unwrap_or_default()];
            ((h.x - a.x).abs() / view.staff.spacing_at(a.x) * 10.0) as i32 * 100 - h.step
        };
        found.sort_by_key(|f| distance(&f.1));
        for (_, a) in found {
            if !out.iter().any(|o| o.contains(a.x, a.y) || a.contains(o.x, o.y)) {
                out.push(a);
            }
        }
    }
    out
}

/// Do other letters follow or precede it? `clear`: a slur may begin beside the lower half.
fn is_word(view: &CleanStaff, [left, top, right, bottom]: [f32; 4], clear: bool) -> bool {
    const MIN_INK: f32 = 0.12;
    let s = view.spacing;
    // The beam of a grace note can touch the lower half on the left.
    let middle = (top + bottom) / 2.0;
    let ink = |from: f32, to: f32, end: f32| view.cover.mean_in(from as i32..to as i32, top as i32..end as i32);
    ink(left - 0.9 * s, left - 0.15 * s, middle) > MIN_INK
        || ink(right + 0.15 * s, right + 0.9 * s, bottom) > MIN_INK
            && !(clear && ink(right + 0.15 * s, right + 0.9 * s, middle) <= MIN_INK)
}

/// Does a wavy line follow the letters of a trill? Nothing else looks like that.
fn has_wavy_line(view: &CleanStaff, [_, top, right, bottom]: [f32; 4]) -> bool {
    /// Part of the line that is looked at behind the letters, in staff spacings
    const LENGTH: std::ops::Range<f32> = 0.3..3.3;
    /// Largest thickness of the stroke, and the height of the waves
    const THICK: f32 = 0.55;
    const HEIGHT: std::ops::Range<f32> = 0.12..0.7;
    /// Share of the columns with a single stroke, and how often it has to go up or down
    const MIN_SHARE: f32 = 0.9;
    const TURNS: usize = 4;
    let s = view.spacing;
    let columns = (right + LENGTH.start * s) as i32..(right + LENGTH.end * s) as i32;
    if columns.end >= view.cover.width() as i32 {
        return false;
    }
    let rows = (top - 0.3 * s) as i32..bottom as i32;
    let middle = |x: i32| {
        let ink: Vec<i32> = (rows.clone())
            .filter(|&y| view.cover.mean_in(x..x + 1, y..y + 1) > 0.5)
            .collect();
        let (first, last) = (*ink.first()?, *ink.last()?);
        ((last - first + 1) as f32 <= THICK * s).then_some((first + last) as f32 / 2.0)
    };
    let count = columns.len();
    let line: Vec<f32> = columns.filter_map(middle).collect();
    let (high, low) = line.iter().fold((f32::MAX, f32::MIN), |a, &y| (a.0.min(y), a.1.max(y)));
    if (line.len() as f32) < MIN_SHARE * count as f32 || !HEIGHT.contains(&((low - high) / s)) {
        return false;
    }
    // How often does it go from its upper part to its lower one or back?
    let (middle, quarter) = ((high + low) / 2.0, (low - high) / 4.0);
    let mut parts: Vec<bool> = line
        .iter()
        .filter(|&&y| (y - middle).abs() >= quarter)
        .map(|&y| y > middle)
        .collect();
    parts.dedup();
    parts.len() > TURNS
}

/// Is there white at one side of the box? Something smaller can fill most of one letter.
fn is_narrow(view: &CleanStaff, [left, top, right, bottom]: [f32; 4]) -> bool {
    const MIN_INK: f32 = 0.05;
    let part = 0.25 * (right - left);
    let ink = |from: f32| {
        view.cover
            .mean_in(from as i32..(from + part) as i32, top as i32..bottom as i32)
    };
    ink(left) < MIN_INK || ink(right - part) < MIN_INK
}

fn placed(
    view: &CleanStaff,
    staff: usize,
    kind: ArticulationKind,
    [left, top, right, bottom]: [f32; 4],
    head: Option<usize>,
) -> Articulation {
    let (x, y) = view.geometry.to_page((left + right) / 2.0, (top + bottom) / 2.0);
    let zoom = view.staff.spacing_at(x) / view.spacing;
    Articulation {
        staff,
        kind,
        x,
        y,
        half_width: (right - left) / 2.0 * zoom,
        half_height: (bottom - top) / 2.0 * zoom,
        above: true,
        head,
        to: None,
        strokes: 0,
        rest: None,
        score: 1.0,
        manual: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::{Drawing, SPACING};
    use crate::heads::Known;
    use crate::{detect_durations, detect_heads};

    fn heads_of(views: &[CleanStaff]) -> Vec<NoteHead> {
        let mut known = Known::default();
        let mut heads = detect_heads(views, &known);
        detect_durations(views, &mut known, &mut heads);
        heads
    }

    #[test]
    fn tremolo_between_two_notes() {
        let mut page = Drawing::staff();
        for x in [300.0, 420.0, 700.0, 820.0] {
            page.head(x, 1, 1.0);
            page.stem(x, 1, 1.0, page.y(8));
        }
        // Three strokes between the first two notes, a single line between the others
        for k in [-1.0, 0.0, 1.0] {
            let y = page.y(1) + k * 0.8 * SPACING;
            page.line((335.0, y + 4.0), (385.0, y - 4.0), 7.0);
        }
        page.line((735.0, page.y(2)), (785.0, page.y(2)), 7.0);
        let views = page.views();
        let mut heads = heads_of(&views);
        assert_eq!(heads.len(), 4);
        for h in &mut heads {
            (h.value, h.stem, h.tip) = (1, None, None);
        }
        let found = detect_tremolos(&views, &mut heads);
        assert_eq!(found.len(), 1);
        let own = |h: Option<usize>| heads[h.unwrap()].x;
        assert_eq!(found[0].strokes, 3);
        assert!((own(found[0].head) - 300.0).abs() < 5.0 && (own(found[0].to) - 420.0).abs() < 5.0);
        let values: Vec<bool> = heads.iter().map(|h| h.value == 2).collect();
        assert_eq!(values.iter().filter(|v| **v).count(), 2);
    }

    #[test]
    fn trill_beside_a_slur_and_a_rest_above_the_staff() {
        let mut page = Drawing::staff();
        let y = page.y(4) - 1.7 * SPACING;
        for x in [300.0, 500.0, 700.0] {
            page.head(x, 1, 1.0);
            page.stem(x, 1, 1.0, page.y(-6));
            page.letter(&glyphs::TRILL, (x, y));
        }
        // A slur begins beside the lower half of the first one and beside the upper half of the second one. The last one is
        // as high as a quarter rest.
        page.line((322.0, y + 9.0), (360.0, y + 4.0), 5.0);
        page.line((514.0, y - 2.0), (560.0, y - 8.0), 3.0);
        page.line((700.0, y), (700.0, y - 2.1 * SPACING), 4.0);
        let views = page.views();
        let heads = heads_of(&views);
        let found = detect_trills(&views, &heads);
        let places: Vec<f32> = found.iter().map(|a| heads[a.head.unwrap()].x).collect();
        let near = |i: usize, x: f32| (places[i] - x).abs() < 5.0;
        assert!(places.len() == 2 && near(0, 300.0) && near(1, 500.0), "{places:?}");
    }

    #[test]
    fn trill_above_a_note() {
        let mut page = Drawing::staff();
        let y = page.y(4) - 1.5 * SPACING;
        for x in [300.0, 600.0, 900.0] {
            page.head(x, 1, 1.0);
            page.stem(x, 1, 1.0, page.y(-6));
        }
        page.letter(&glyphs::TRILL, (300.0, y));
        // One letter, and letters of a word
        page.line((595.0, y - 12.0), (595.0, y + 12.0), 8.0);
        for k in [-1.7, 0.0, 1.7] {
            page.letter(&glyphs::TRILL, (900.0 + k * SPACING, y));
        }
        let views = page.views();
        let heads = heads_of(&views);
        let found = detect_trills(&views, &heads);
        assert_eq!(found.len(), 1);
        let head = &heads[found[0].head.unwrap()];
        assert!((head.x - 300.0).abs() < 5.0 && found[0].kind == ArticulationKind::Trill);
    }
}

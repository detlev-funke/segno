//! Marks for the right pedal of a piano: "Ped." and the star where it is released, which are kept with the dynamics, and
//! brackets below the staff.

use crate::directions::Direction;
use crate::dynamics::Dynamic;
use crate::glyphs;
use crate::margin::{Blob, INK, Margin, Picture};
use crate::staff::Staff;
use crate::symbols::CleanStaff;
use crate::systems::System;
use serde::{Deserialize, Serialize};

/// [`Dynamic::mark`] where the pedal is pressed, and where it is released.
pub const PEDAL: &str = "Ped.";
pub const RELEASE: &str = "*";

pub(crate) fn is_pedal(mark: &str) -> bool {
    mark == PEDAL || mark == RELEASE
}

/// A line below the staff as long as the pedal is pressed. Its ends point up, and so do the tips where the pedal is released
/// for a moment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PedalLine {
    pub staff: usize,
    /// Ends of the line on the page
    pub from: (f32, f32),
    pub to: (f32, f32),
    /// Tips of the line, from the left to the right
    pub changes: Vec<f32>,
    /// The pedal is pressed at its left end. Otherwise the line goes on from the one before.
    pub opens: bool,
    /// The pedal is released at its right end.
    pub closes: bool,
    /// Set by hand
    #[serde(default)]
    pub manual: bool,
}

impl PedalLine {
    pub fn middle(&self) -> (f32, f32) {
        ((self.from.0 + self.to.0) / 2.0, (self.from.1 + self.to.1) / 2.0)
    }
}

/// Takes the word "ped." out of these directions as marks for the pedal. Beside the names of its manuals, it stands for the
/// pedals of an organ.
pub(crate) fn pedals_in_words(directions: &mut Vec<Direction>) -> Vec<Dynamic> {
    const MANUALS: [&str; 4] = ["sw", "gt", "ch", "man"];
    let word = |d: &Direction| d.text.trim_end_matches('.').to_lowercase();
    if directions.iter().any(|d| MANUALS.contains(&word(d).as_str())) {
        return Vec::new();
    }
    let words = directions.extract_if(.., |d| word(d) == "ped" && !d.framed);
    let marks = words.map(|d| Dynamic {
        mark: PEDAL.into(),
        staff: d.staff,
        x: d.x,
        y: d.y,
        half_width: d.half_width,
        half_height: d.half_height,
        score: d.score,
    });
    marks.collect()
}

/// Brackets for the pedal that break off in front of the word "simile": it goes on like that, without being drawn.
/// `hooks`: see [`detect_pedal_lines`]
pub(crate) fn hooks_before_simile<'a>(
    hooks: &'a [PedalLine],
    words: &'a [Direction],
    staves: &'a [Staff],
) -> impl Iterator<Item = PedalLine> + 'a {
    /// Between the line and the word, in staff spacings
    const GAP: std::ops::Range<f32> = -0.5..2.0;
    let word = |d: &Direction| matches!(d.text.trim_end_matches('.').to_lowercase().as_str(), "simile" | "sim");
    let follows = move |d: &Direction, l: &PedalLine| {
        let s = staves[l.staff].spacing_at(l.to.0);
        let gap = (d.x - d.half_width - l.to.0) / s;
        word(d) && GAP.contains(&gap) && (d.y - l.to.1).abs() < d.half_height + 0.5 * s
    };
    let own = hooks.iter().filter(move |l| words.iter().any(|d| follows(d, l)));
    own.cloned()
}

/// Brackets for the pedal below the systems, and short lines that only open and could be anything else. `margins`: the paper
/// beside the staves, with the staff above it
pub(crate) fn detect_pedal_lines(
    margins: &[(&Margin, usize)],
    views: &[CleanStaff],
    systems: &[System],
) -> (Vec<PedalLine>, Vec<PedalLine>) {
    const MIN_LENGTH: f32 = 4.0;
    const MIN_HOOK: f32 = 3.0;
    /// Without a tip, it could be any other bracket.
    const MIN_PLAIN: f32 = 12.0;
    let mut out: Vec<PedalLine> = Vec::new();
    let mut hooks: Vec<PedalLine> = Vec::new();
    for &(m, staff) in margins {
        // The first margin of a page is above the staff.
        let below = m.staff != staff || m.top > views[staff].step_y(0);
        if !below || !systems.iter().any(|s| s.staves.end == staff + 1) {
            continue;
        }
        let s = m.spacing;
        for line in traces(m) {
            let ((x0, y0), (x1, y1)) = (line.from, line.to);
            let length = (x1 - x0) / s;
            let long = length >= if line.tips.is_empty() { MIN_PLAIN } else { MIN_LENGTH };
            let hook = !long && length >= MIN_HOOK && line.tips.is_empty() && line.opens && !line.closes;
            if !(long || hook) || line.tips.is_empty() && !line.opens {
                continue;
            }
            let on_page = |x: f32, y: f32| m.to_page(views, x, y);
            let new = [on_page(x0, y0), on_page(x1, y1)];
            // The paper below a staff can also be above the next one.
            let twin = |o: &PedalLine| {
                let apart = (o.from.1 + o.to.1 - new[0].1 - new[1].1).abs() / 2.0;
                o.staff == staff
                    && o.from.0 < new[1].0
                    && o.to.0 > new[0].0
                    && apart < views[staff].staff.spacing_at(new[0].0)
            };
            let own = if hook { &mut hooks } else { &mut out };
            if own.iter().any(twin) {
                continue;
            }
            own.push(PedalLine {
                staff,
                from: new[0],
                to: new[1],
                changes: line.tips.iter().map(|&x| on_page(x, y0).0).collect(),
                opens: line.opens,
                closes: line.closes,
                manual: false,
            });
        }
    }
    out.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.from.0.total_cmp(&b.from.0)));
    let system = |staff: usize| systems.iter().position(|s| s.staves.contains(&staff)).unwrap_or(0);
    let places = out
        .iter()
        .map(|l| (system(l.staff), l.opens, l.closes))
        .collect::<Vec<_>>();
    let mut begun = begun(&places).into_iter();
    out.retain(|_| begun.next() == Some(true));
    (out, hooks)
}

/// Which lines have a beginning? Ledger lines in a row and the single line of a drum can look like one, but without its hook.
/// `lines`: the system of each and whether it opens and closes, in the order of the music
fn begun(lines: &[(usize, bool, bool)]) -> Vec<bool> {
    // The system of the last line, if that is still open
    let mut open: Option<usize> = None;
    let mut out = Vec::new();
    for &(system, opens, closes) in lines {
        let goes_on = open.is_some_and(|o| system <= o + 1);
        // It can come from the page before.
        let from_before = system == 0 && out.is_empty() && closes;
        let keep = opens || goes_on || from_before;
        if keep {
            open = (!closes).then_some(system);
        }
        out.push(keep);
    }
    out
}

/// A thin line that is nearly level, in the pixels of a margin
struct Trace {
    from: (f32, f32),
    to: (f32, f32),
    tips: Vec<f32>,
    opens: bool,
    closes: bool,
}

fn traces(m: &Margin) -> Vec<Trace> {
    const THIN: f32 = 0.3;
    /// Of a hook or tip above the line
    const HEIGHT: std::ops::Range<f32> = 0.45..1.6;
    const TIP: std::ops::Range<f32> = 0.35..1.3;
    /// Between two pieces of one line
    const MAX_GAP: f32 = 0.8;
    /// Shortest piece of the line
    const PIECE: f32 = 0.8;
    let (s, w) = (m.spacing, m.width as i32);
    // The ink of this column that is connected with a row: its first row and the one after the last
    let run = |x: i32, y: i32| {
        let dark = |y: &i32| m.at(x, *y) >= INK;
        let near = [0, -1, 1, -2, 2].map(|d| y + d).into_iter().find(dark)?;
        let top = (0..=near).rev().take_while(dark).last()?;
        let bottom = (near..).take_while(dark).last()? + 1;
        Some((top, bottom))
    };
    let level = |x: i32, y: f32| {
        let (top, bottom) = run(x, y.round() as i32)?;
        let middle = (top + bottom - 1) as f32 / 2.0;
        ((bottom - top) as f32 <= THIN * s && (middle - y).abs() <= 0.1 * s).then_some(middle)
    };
    // A level piece that begins here: its last column and the height there
    let piece = |x: i32, y: f32| {
        let (mut end, mut y) = ((x, level(x, y)?), y);
        let mut missing = 0;
        for x in x + 1..w {
            match level(x, y) {
                Some(v) => {
                    // The line rises or falls slowly.
                    y += 0.3 * (v - y);
                    (end, missing) = ((x, y), 0);
                }
                None => {
                    missing += 1;
                    if missing > 2 {
                        break;
                    }
                }
            }
        }
        ((end.0 - x) as f32 >= PIECE * s).then_some(end)
    };
    // The highest ink above the line in these columns that is connected with it, and its middle
    let above = |columns: std::ops::Range<i32>, y: f32| {
        let mut open: Vec<(i32, i32)> = columns
            .clone()
            .flat_map(|x| (-2..=2).map(move |d| (x, y as i32 + d)))
            .filter(|&(x, y)| m.at(x, y) >= INK)
            .collect();
        let mut seen: std::collections::HashSet<(i32, i32)> = open.iter().copied().collect();
        while let Some((x, v)) = open.pop() {
            for (a, b) in (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (x + dx, v + dy))) {
                let inside = columns.contains(&a) && y - b as f32 <= 1.2 * HEIGHT.end * s && b as f32 - y < 0.3 * s;
                if inside && m.at(a, b) >= INK && seen.insert((a, b)) {
                    open.push((a, b));
                }
            }
        }
        let top = seen.iter().map(|p| p.1).min()?;
        let peak: Vec<i32> = seen.iter().filter(|p| p.1 <= top + 1).map(|p| p.0).collect();
        let height = (y - top as f32) / s;
        let middle = peak.iter().sum::<i32>() as f32 / peak.len() as f32;
        HEIGHT.contains(&height).then_some(middle)
    };
    let hook = |x: i32, y: f32, side: i32| {
        // It stands alone at the end of the line.
        let reach = (0.25 * s) as i32;
        let stroke = |d: i32| {
            let rows = (y - 0.45 * s) as i32..(y - 0.1 * s) as i32;
            rows.clone().filter(|&v| m.at(x + d, v) >= INK).count() >= rows.len()
        };
        let beyond = (y - 0.4 * s) as i32..(y + 0.4 * s) as i32;
        let clear = |d: i32| beyond.clone().filter(|&v| m.at(x + side * d, v) >= INK).count() <= 1;
        let below = |d: i32| m.at(x + d, (y + 0.4 * s) as i32) < INK;
        (-reach..=reach).any(stroke)
            && clear((0.45 * s) as i32)
            && (-reach..=reach).all(below)
            && above(x - reach..x + reach + 1, y).is_some()
    };
    let mut out: Vec<Trace> = Vec::new();
    for x in 0..w {
        for y in 1..m.height as i32 {
            // Only at the upper edge of ink
            if m.at(x, y) < INK || m.at(x, y - 1) >= INK {
                continue;
            }
            let start = match level(x, y as f32 + 1.0) {
                Some(v) => (x, v),
                None => continue,
            };
            let on = |t: &Trace| {
                let along = (start.0 as f32 - t.from.0) / (t.to.0 - t.from.0);
                (0.0..=1.0).contains(&along) && (t.from.1 + along * (t.to.1 - t.from.1) - start.1).abs() < 0.5 * s
            };
            if out.iter().any(on) {
                continue;
            }
            let Some(mut end) = piece(start.0, start.1) else {
                continue;
            };
            let mut tips = Vec::new();
            loop {
                let next = |d: i32| Some((end.0 + d, piece(end.0 + d, end.1)?));
                let Some((x, far)) = (1..(TIP.end * s) as i32).find_map(next) else {
                    break;
                };
                let gap = (x - end.0) as f32;
                // The strokes of a tip leave the line between them empty.
                let hollow = (end.0..x).filter(|&x| level(x, end.1).is_none()).count() as f32;
                let tip = above(end.0 - 2..x + 3, end.1);
                match tip.filter(|t| hollow >= 0.3 * TIP.start * s && gap >= TIP.start * s && *t < x as f32) {
                    Some(tip) => tips.push(tip),
                    None if gap <= MAX_GAP * s => (),
                    None => break,
                }
                end = far;
            }
            let trace = Trace {
                opens: hook(start.0, start.1, -1),
                closes: hook(end.0, end.1, 1),
                from: (start.0 as f32, start.1),
                to: (end.0 as f32, end.1),
                tips,
            };
            out.push(trace);
        }
    }
    out
}

/// Height of the marks in staff spacings
const HEIGHT: std::ops::Range<f32> = 1.2..4.6;
const MIN_LIKENESS: f32 = 0.6;

/// A mark on the paper beside a staff
struct Found<'a> {
    margin: &'a Margin,
    /// It belongs to the staff above it.
    staff: usize,
    mark: &'static str,
    place: Blob,
    look: Picture,
    score: f32,
}

impl Found<'_> {
    fn on_page(&self, views: &[CleanStaff]) -> Dynamic {
        let (m, b) = (self.margin, &self.place);
        let (x0, y0) = m.to_page(views, b.x0 as f32, b.y0 as f32);
        let (x1, y1) = m.to_page(views, b.x1 as f32, b.y1 as f32);
        Dynamic {
            mark: self.mark.into(),
            staff: self.staff,
            x: (x0 + x1) / 2.0,
            y: (y0 + y1) / 2.0,
            half_width: (x1 - x0) / 2.0,
            half_height: (y1 - y0) / 2.0,
            score: self.score,
        }
    }
}

/// `margins`: the paper beside the staves, with the staff above it
pub(crate) fn detect_pedals(margins: &[(&Margin, usize)], views: &[CleanStaff]) -> Vec<Dynamic> {
    let signs = [
        (PEDAL, Picture::of_rows(&glyphs::PEDAL)),
        (PEDAL, Picture::of_rows(&glyphs::OLD_PEDAL)),
        (RELEASE, Picture::of_rows(&glyphs::RELEASE)),
    ];
    let mut found: Vec<Found> = Vec::new();
    for &(m, staff) in margins {
        for place in groups(m) {
            let look = m.picture(&place);
            let like = signs
                .iter()
                .filter(|(_, p)| (0.75..1.35).contains(&(look.ratio / p.ratio)));
            let like = like.map(|(mark, p)| (*mark, look.likeness(p)));
            let Some((mark, score)) = like.max_by(|a, b| a.1.total_cmp(&b.1)) else {
                continue;
            };
            if score >= MIN_LIKENESS {
                found.push(Found {
                    margin: m,
                    staff,
                    mark,
                    place,
                    look,
                    score,
                });
            }
        }
    }
    let mut out = Vec::new();
    add(&mut out, &found, views);
    let more: Vec<Found> = [PEDAL, RELEASE]
        .iter()
        .flat_map(|mark| touching(margins, views, found.iter().filter(|f| f.mark == *mark)))
        .collect();
    add(&mut out, &more, views);
    out
}

/// Keeps the best ones of those at the same place.
fn add(out: &mut Vec<Dynamic>, found: &[Found], views: &[CleanStaff]) {
    let mut all: Vec<Dynamic> = found.iter().map(|f| f.on_page(views)).collect();
    all.sort_by(|a, b| b.score.total_cmp(&a.score));
    for d in all {
        if !out.iter().any(|o| o.contains(d.x, d.y) || d.contains(o.x, o.y)) {
            out.push(d);
        }
    }
}

/// Marks that touch notes or other signs look the same as the best one of their page, `known`.
fn touching<'a>(
    margins: &[(&'a Margin, usize)],
    views: &[CleanStaff],
    known: impl Iterator<Item = &'a Found<'a>>,
) -> Vec<Found<'a>> {
    const MIN_SAME: f32 = 0.65;
    /// It is searched on smaller paper first, where some of the likeness is lost.
    const SMALLER: usize = 4;
    const MIN_THERE: f32 = 0.4;
    /// Ink compared with the best one. Other signs add some.
    const INK: std::ops::Range<f32> = 0.7..2.0;
    let Some(best) = known.max_by(|a, b| a.score.total_cmp(&b.score)) else {
        return Vec::new();
    };
    let size = best.on_page(views);
    let usual = best.margin.mean(&best.place);
    let mut out = Vec::new();
    for &(m, staff) in margins {
        let zoom = m.spacing / views[m.staff].staff.spacing_at(size.x);
        let (w, h) = (2.0 * size.half_width * zoom, 2.0 * size.half_height * zoom);
        let window = |x: usize, y: usize, k: usize| Blob {
            x0: x,
            x1: x + (w / k as f32).round() as usize,
            y0: y,
            y1: y + (h / k as f32).round() as usize,
        };
        let small = m.reduced(SMALLER);
        let all = window(0, 0, SMALLER);
        let rows = 0..small.height.saturating_sub(all.y1);
        for (x, y) in rows.flat_map(|y| (0..small.width.saturating_sub(all.x1)).map(move |x| (x, y))) {
            let place = window(x, y, SMALLER);
            let there = INK.contains(&(small.mean(&place) / usual));
            if !there || small.picture(&place).likeness(&best.look) < MIN_THERE {
                continue;
            }
            let near = |i: usize| (i * SMALLER).saturating_sub(SMALLER / 2)..=i * SMALLER + SMALLER / 2;
            let places = near(y).flat_map(|v| near(x).map(move |u| window(u, v, 1)));
            let looks = places.map(|place| {
                let look = m.picture(&place);
                (look.likeness(&best.look), place, look)
            });
            let closest = looks.max_by(|a, b| a.0.total_cmp(&b.0));
            out.extend(closest.filter(|c| c.0 >= MIN_SAME).map(|(score, place, look)| Found {
                margin: m,
                staff,
                mark: best.mark,
                place,
                look,
                score,
            }));
        }
    }
    out
}

/// Pieces of ink next to each other that are as high as a mark together: its letters can be connected or in pieces.
fn groups(m: &Margin) -> Vec<Blob> {
    const GAP: f32 = 0.5;
    const MAX_PIECES: usize = 9;
    let s = m.spacing;
    let mut blobs = m.blobs();
    blobs.retain(|b| b.height() < HEIGHT.end * s && b.width() < 1.5 * HEIGHT.end * s);
    let mut out = Vec::new();
    for (i, first) in blobs.iter().enumerate() {
        let mut all = *first;
        for (k, next) in std::iter::once(first).chain(&blobs[i + 1..]).enumerate() {
            let level = next.y0 < all.y1 + (0.3 * s) as usize && all.y0 < next.y1 + (0.3 * s) as usize;
            if next.x0 as f32 > all.x1 as f32 + GAP * s || k > 4 * MAX_PIECES {
                break;
            }
            if !level {
                continue;
            }
            all = all.with(*next);
            if all.height() >= HEIGHT.end * s {
                break;
            }
            if all.height() >= HEIGHT.start * s {
                out.push(all);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::Drawing;
    use crate::letters::fonts;
    use crate::recognize::Page;
    use crate::{recognize, to_musicxml};

    const PLACES: [(&str, f32); 4] = [(PEDAL, 440.0), (RELEASE, 610.0), (PEDAL, 840.0), (RELEASE, 1130.0)];

    /// Four quarters with two pairs of marks below the staff, the second one of which touches other ink, if `touching`
    fn read(pedal: &[&str], touching: bool) -> Page {
        const Y: f32 = 420.0;
        let mut page = Drawing::staff();
        for x in [400.0, 600.0, 800.0, 1000.0] {
            page.head(x, 1, 1.0);
            page.stem(x, 1, 1.0, page.y(8));
        }
        page.line((1200.0, page.y(4)), (1200.0, page.y(-4)), 4.0);
        for (mark, x) in PLACES {
            page.letter(if mark == PEDAL { pedal } else { &glyphs::RELEASE }, (x, Y));
        }
        if touching {
            page.blot(825.0, Y - 1.15 * crate::drawing::SPACING);
            page.line((1140.0, Y - 60.0), (1140.0, Y - 10.0), 4.0);
        }
        recognize(page.image())
    }

    #[test]
    fn marks_below_the_staff() {
        for (pedal, touching) in [&glyphs::PEDAL[..], &glyphs::OLD_PEDAL]
            .iter()
            .flat_map(|p| [(p, false), (p, true)])
        {
            let page = read(pedal, touching);
            let marks: Vec<(&str, f32)> = page.dynamics.iter().map(|d| (d.mark.as_str(), d.x)).collect();
            assert_eq!(marks.len(), PLACES.len(), "{touching} {marks:?}");
            for (found, place) in marks.iter().zip(PLACES) {
                assert!(
                    found.0 == place.0 && (found.1 - place.1).abs() < 8.0,
                    "{touching} {marks:?}"
                );
            }
        }
    }

    #[test]
    fn marks_in_musicxml() {
        let xml = to_musicxml(&read(&glyphs::PEDAL, false));
        let places: Vec<usize> = ["start", "stop"]
            .iter()
            .flat_map(|t| {
                xml.match_indices(&format!("<pedal type=\"{t}\" "))
                    .map(|m| m.0)
                    .collect::<Vec<_>>()
            })
            .collect();
        assert_eq!(places.len(), 4, "{xml}");
        assert!(places[0] < places[2] && places[2] < places[1] && places[1] < places[3]);
    }

    #[test]
    fn line_for_the_pedal_goes_on_only_from_an_open_one() {
        let (first, middle, last, single) = ((true, false), (false, false), (false, true), (true, true));
        let read = |lines: &[(usize, (bool, bool))]| {
            let lines: Vec<_> = lines.iter().map(|&(k, (opens, closes))| (k, opens, closes)).collect();
            begun(&lines)
        };
        assert_eq!(read(&[(1, first), (2, middle), (3, middle), (4, last)]), [true; 4]);
        assert_eq!(read(&[(0, middle), (1, middle), (1, last)]), [false; 3]);
        assert_eq!(read(&[(0, single), (1, middle), (2, last)]), [true, false, false]);
        // A system without a line is between them.
        assert_eq!(read(&[(0, first), (2, middle)]), [true, false]);
    }

    #[test]
    fn brackets_below_the_staff() {
        // `ends`: hooks at both ends, `tips`: places where the pedal is released for a moment
        let read = |ends: [bool; 2], tips: &[f32], to: f32, down: bool| {
            let mut page = Drawing::staff();
            for x in [400.0, 600.0, 800.0, 1000.0] {
                page.head(x, 1, 1.0);
                page.stem(x, 1, 1.0, page.y(8));
            }
            page.line((1200.0, page.y(4)), (1200.0, page.y(-4)), 4.0);
            let (y, up) = (420.0, if down { -20.0 } else { 20.0 });
            let mut x = 395.0;
            for tip in tips {
                page.line((x, y), (tip - 8.0, y), 3.0);
                page.line((tip - 8.0, y), (*tip, y - up), 3.0);
                page.line((*tip, y - up), (tip + 8.0, y), 3.0);
                x = tip + 8.0;
            }
            page.line((x, y), (to, y), 3.0);
            for (hook, x) in ends.into_iter().zip([395.0, to]) {
                if hook {
                    page.line((x, y), (x, y - up), 3.0);
                }
            }
            recognize(page.image())
        };
        let page = read([true, true], &[600.0, 1000.0], 1100.0, false);
        let [line] = &page.pedal_lines[..] else {
            panic!("{:?}", page.pedal_lines);
        };
        assert!(line.opens && line.closes);
        assert!((line.from.0 - 395.0).abs() < 6.0 && (line.to.0 - 1100.0).abs() < 6.0);
        assert!(
            line.changes.len() == 2 && (line.changes[0] - 600.0).abs() < 6.0 && (line.changes[1] - 1000.0).abs() < 6.0
        );
        let xml = to_musicxml(&page);
        let kinds = xml
            .split("<pedal type=\"")
            .skip(1)
            .map(|t| t.split('"').next().unwrap());
        assert_eq!(kinds.collect::<Vec<_>>(), ["start", "change", "change", "stop"]);
        // One that goes on in the next line, a mere line and the bracket of an ending
        let page = read([true, false], &[600.0], 1100.0, false);
        assert!(page.pedal_lines.len() == 1 && !page.pedal_lines[0].closes);
        assert_eq!(read([false, false], &[], 1100.0, false).pedal_lines, []);
        assert_eq!(read([true, true], &[], 1100.0, true).pedal_lines, []);
        // From the page before, and the line of a drum
        assert_eq!(read([false, true], &[600.0], 1100.0, false).pedal_lines.len(), 1);
        assert_eq!(read([false, false], &[600.0, 1000.0], 1100.0, false).pedal_lines, []);
        // Two ledger lines
        assert_eq!(read([true, false], &[440.0], 500.0, false).pedal_lines.len(), 1);
        assert_eq!(read([false, false], &[440.0], 500.0, false).pedal_lines, []);
    }

    /// A line that breaks off is only one for the pedal in front of this word.
    #[test]
    fn short_hook_before_simile() {
        let read = |word: &str| {
            let mut page = Drawing::staff();
            for x in [300.0, 500.0, 700.0, 900.0] {
                page.head(x, 1, 1.0);
                page.stem(x, 1, 1.0, page.y(8));
            }
            let base = 420.0;
            page.line((295.0, base), (380.0, base), 3.0);
            page.line((295.0, base), (295.0, base - 20.0), 3.0);
            let font = &fonts()[3];
            let mut x = 395.0;
            for c in word.chars() {
                let l = font.iter().find(|l| l.char == c).unwrap();
                let size = |n: i32| 1.3 * n as f32;
                let (w, h) = (size(l.width as i32), size(l.height as i32));
                page.print(l, (x + w / 2.0, base - size(l.top) + h / 2.0), h);
                x += w + 2.0;
            }
            recognize(page.image())
        };
        let page = read("simile");
        assert_eq!(page.directions.iter().map(|d| &d.text).collect::<Vec<_>>(), ["simile"]);
        assert!(
            matches!(&page.pedal_lines[..], [l] if l.opens && !l.closes),
            "{:?}",
            page.pedal_lines
        );
        let page = read("dolce");
        assert_eq!(page.directions.iter().map(|d| &d.text).collect::<Vec<_>>(), ["dolce"]);
        assert_eq!(page.pedal_lines, []);
    }

    #[test]
    fn pedal_of_a_piano_or_an_organ() {
        let marks = |words: &[&str]| {
            let direction = |text: &&str| Direction {
                staff: 0,
                text: text.to_string(),
                x: 500.0,
                y: 420.0,
                half_width: 20.0,
                half_height: 8.0,
                score: 0.9,
                framed: false,
                manual: false,
            };
            let mut directions: Vec<Direction> = words.iter().map(direction).collect();
            (pedals_in_words(&mut directions).len(), directions.len())
        };
        assert_eq!(marks(&["rit.", "ped."]), (1, 1));
        assert_eq!(marks(&["Ped.", "Sw."]), (0, 2));
    }
}

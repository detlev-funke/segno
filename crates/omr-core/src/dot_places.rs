//! Where the dots of dotted notes and rests are printed. A dot beside a note on a line is in the space above it, or below it
//! if it belongs to a lower voice or if the space above is taken by another note of the chord.

use crate::components::{Component, all_components, black_components};
use crate::recognize::Page;
use crate::symbols::CleanStaff;
use crate::{Articulation, BarlineKind, NoteHead, Rest, StemDirection};

/// Width and height of a dot in staff spacings
const SIZE: std::ops::Range<f32> = 0.15..0.8;
/// Least dark share of the box around it
const MIN_FILLED: f32 = 0.55;
/// The same for black ink, which ends in the middle of its edge
const MIN_BLACK: f32 = 0.5;
/// How far it is behind the last head of the chord, and above or below its own one, in staff spacings
const BEHIND: std::ops::Range<f32> = 0.8..2.4;
/// The same if no dot is there
const CLOSE: f32 = 0.7;
const ASIDE: f32 = 1.0;
/// By hand, it is right beside its note, also if other notes of the chord are farther right.
const WRITTEN_ASIDE: f32 = 0.6;
const WRITTEN_BEHIND: f32 = 0.5;
/// Height of the dot of a rest from the middle of the rest: it is in the space above the middle line.
const OF_REST: std::ops::Range<f32> = -0.9..0.3;
/// Dots of one note are at the same height.
const LEVEL: f32 = 0.25;
/// Something else can be so close before a dot, and is so much smaller.
const BEFORE: f32 = 0.8;
const SMALLER: f32 = 1.4;
/// A dot is so far above or below the next note if it does not belong to it.
const NEXT: f32 = 1.5;
/// Notes at the same time, also of two voices or on both sides of a stem
const SAME_TIME: f32 = 1.4;

/// Finds the first dot of each dotted note and rest.
pub(crate) fn find_dot_places(views: &[CleanStaff], page: &mut Page) {
    for (staff, view) in views.iter().enumerate() {
        let s = view.spacing;
        let place = |x: f32, y: f32| view.geometry.from_page(x, y);
        let own = |h: &NoteHead| h.staff == staff;
        let mut heads: Vec<(usize, (f32, f32))> = (page.heads.iter().enumerate())
            .filter(|(_, h)| own(h))
            .map(|(k, h)| (k, place(h.x, h.y)))
            .collect();
        heads.sort_by(|a, b| a.1.0.total_cmp(&b.1.0));
        let rests: Vec<(usize, (f32, f32))> = (page.rests.iter().enumerate())
            .filter(|(_, r)| r.staff == staff)
            .map(|(k, r)| (k, place(r.x, r.y)))
            .collect();
        let dotted = |k: usize| page.heads[k].dots > 0 && page.heads[k].grace.is_none();
        if !heads.iter().any(|h| dotted(h.0)) && !rests.iter().any(|r| page.rests[r.0].dots > 0) {
            continue;
        }
        let [dots, touched] = free_dots(view, staff, page, &heads, &rests);
        let mut found: Vec<(usize, (f32, f32))> = Vec::new();
        let mut from = 0;
        while from < heads.len() {
            let first = heads[from].1.0;
            let same = |h: &&(usize, (f32, f32))| h.1.0 - first < SAME_TIME * s;
            let to = from + heads[from..].iter().take_while(same).count();
            let column: Vec<(usize, (f32, f32))> = heads[from..to].iter().filter(|h| dotted(h.0)).copied().collect();
            if let Some(last) = column.iter().map(|h| h.1.0).reduce(f32::max) {
                let start = if view.written { WRITTEN_BEHIND } else { BEHIND.start };
                let behind = |start: f32| last + start * s..last + BEHIND.end * s;
                // The dot of a voice can be above the next note of another one.
                let next: Vec<(usize, (f32, f32))> = heads[to..].iter().filter(|h| dotted(h.0)).copied().collect();
                let free = |all: &[(f32, f32)]| -> Vec<(f32, f32)> {
                    all.iter().filter(|d| !of_next(**d, &next, s)).copied().collect()
                };
                let mut dots = free(&dots);
                let places: Vec<(f32, f32)> = column.iter().map(|h| h.1).collect();
                let aside = if view.written { WRITTEN_ASIDE } else { ASIDE };
                let mut own = assigned(&places, &rows(&dots, behind(start), s), s, aside);
                if own.contains(&None) {
                    dots.extend(free(&touched));
                    own = assigned(&places, &rows(&dots, behind(start.min(CLOSE)), s), s, aside);
                }
                let up = |k: usize| page.heads[k].stem == Some(StemDirection::Up);
                let notes: Vec<((f32, f32), bool)> = column.iter().map(|h| (h.1, up(h.0))).collect();
                one_for_each_voice(&notes, &rows(&dots, behind(start), s), s, aside, &mut own);
                if let ([h], [None]) = (column.as_slice(), own.as_slice()) {
                    own[0] = merged_dot(view, h.1, page.heads[h.0].step % 2 == 0);
                }
                found.extend(column.iter().zip(own).filter_map(|(h, d)| Some((h.0, d?))));
            }
            from = to;
        }
        let of_rests: Vec<(usize, (f32, f32))> = (rests.iter())
            .filter(|(k, _)| page.rests[*k].dots > 0)
            .filter_map(|&(k, (x, y))| {
                let half = page.rests[k].half_width * s / view.staff.spacing_at(page.rests[k].x);
                let behind = x + half + 0.1 * s..x + half + 1.8 * s;
                let near = |d: &&(f32, f32)| OF_REST.contains(&((d.1 - y) / s));
                let first = rows(&dots, behind, s)
                    .iter()
                    .filter(near)
                    .copied()
                    .reduce(|a, b| if b.0 < a.0 { b } else { a });
                Some((k, first?))
            })
            .collect();
        for (k, d) in found {
            page.heads[k].dot = Some(view.geometry.to_page(d.0, d.1));
        }
        for (k, d) in of_rests {
            page.rests[k].dot = Some(view.geometry.to_page(d.0, d.1));
        }
    }
}

/// Small, round and dark, and no part of a known symbol. The second ones touch something that is paler, as the beginning of a
/// slur or another dot.
fn free_dots(
    view: &CleanStaff,
    staff: usize,
    page: &Page,
    heads: &[(usize, (f32, f32))],
    rests: &[(usize, (f32, f32))],
) -> [Vec<(f32, f32)>; 2] {
    let s = view.spacing;
    let zoom = |x: f32| s / view.staff.spacing_at(x);
    let place = |x: f32, y: f32| view.geometry.from_page(x, y);
    let mut taken: Vec<[f32; 4]> = Vec::new();
    let mut take = |(x, y): (f32, f32), w: f32, h: f32| taken.push([x - w, y - h, x + w, y + h]);
    heads.iter().for_each(|h| take(h.1, 0.6 * s, 0.5 * s));
    for &(k, middle) in rests {
        let r: &Rest = &page.rests[k];
        take(middle, r.half_width * zoom(r.x), r.half_height * zoom(r.x));
    }
    let near = |other: usize| other.abs_diff(staff) <= 1;
    for a in page.accidentals.iter().filter(|a| near(a.staff)) {
        let (k, (x, y)) = (zoom(a.x), place(a.x, a.y));
        take(
            (x, y + (a.below - a.above) / 2.0 * k),
            a.half_width * k,
            (a.above + a.below) / 2.0 * k,
        );
    }
    let marks = page.articulations.iter().filter(|a: &&Articulation| near(a.staff));
    for a in marks {
        take(place(a.x, a.y), a.half_width * zoom(a.x), a.half_height * zoom(a.x));
    }
    for l in page.lyrics.iter().filter(|l| near(l.staff) && !l.added) {
        take(place(l.x, l.y), l.half_width * zoom(l.x), l.half_height * zoom(l.x));
    }
    let repeats: Vec<f32> = (page.barlines.iter())
        .filter(|b| b.staff == staff && b.kind != BarlineKind::Single)
        .map(|b| place(b.x, b.y).0)
        .collect();
    let middle = view.step_y(0);
    let is_free = |&(x, y): &(f32, f32)| {
        let inside = |b: &[f32; 4]| (b[0]..=b[2]).contains(&x) && (b[1]..=b[3]).contains(&y);
        let repeat = |b: &f32| (b - x).abs() < 1.5 * s && (y - middle).abs() < s;
        !taken.iter().any(inside) && !repeats.iter().any(repeat)
    };
    let small = |w: f32, h: f32| SIZE.contains(&(w / s)) && h / s < SIZE.end && (0.4..2.5).contains(&(w / h));
    let round = |c: &Component, min: f32| small(c.width(), c.height()) && c.filled() >= min;
    let mut found: Vec<((f32, f32), f32)> = (all_components(view).iter())
        .filter(|c| round(c, MIN_FILLED))
        .map(|c| (c.center(), c.area))
        .filter(|d| is_free(&d.0))
        .collect();
    // The beginning of a slur right before a dot is smaller.
    let all = found.clone();
    found.retain(|&((x, y), area)| {
        let beside =
            |d: &((f32, f32), f32)| (0.0..BEFORE * s).contains(&(d.0.0 - x)) && (d.0.1 - y).abs() < 2.0 * LEVEL * s;
        !all.iter().any(|d| beside(d) && d.1 > SMALLER * area)
    });
    let known = |d: &(f32, f32)| {
        all.iter()
            .any(|o| (o.0.0 - d.0).abs().max((o.0.1 - d.1).abs()) < 0.5 * s)
    };
    let black = black_components(view).into_iter().filter(|c| round(c, MIN_BLACK));
    let touched = black.map(|c| c.center()).filter(|d| is_free(d) && !known(d)).collect();
    [found.into_iter().map(|d| d.0).collect(), touched]
}

/// A dot so close to a slur or a line that they are one shape in the view. Left and right of it, there is paper.
fn merged_dot(view: &CleanStaff, (x, y): (f32, f32), on_line: bool) -> Option<(f32, f32)> {
    const DARK: f32 = 0.85;
    const MAX_BESIDE: f32 = 0.25;
    let (s, cover) = (view.spacing, &view.cover);
    let px = |f: f32| (f * s).round() as i32;
    let middle = (y - if on_line { 0.5 * s } else { 0.0 }).round() as i32;
    let mean = |x: std::ops::Range<i32>, y: i32| cover.mean_in(x, y - px(0.15)..y + px(0.15) + 1);
    let score = |x: i32, y: i32| {
        let inside = mean(x - px(0.15)..x + px(0.15) + 1, y);
        let left = mean(x - px(0.55)..x - px(0.35), y);
        let right = mean(x + px(0.35) + 1..x + px(0.55) + 1, y);
        (inside >= DARK && left.max(right) <= MAX_BESIDE).then_some(inside - left - right)
    };
    let columns = (x + BEHIND.start * s) as i32..(x + BEHIND.end * s) as i32;
    let places = columns.flat_map(|x| (-px(0.15)..=px(0.15)).map(move |d| (x, middle + d)));
    let found = places.filter_map(|(x, y)| Some((score(x, y)?, x, y)));
    let best = found.max_by(|a, b| a.0.total_cmp(&b.0))?;
    Some((best.1 as f32, best.2 as f32))
}

/// Is a dot at one of the next notes? If it is far above or below them, it belongs to another voice.
fn of_next(dot: (f32, f32), next: &[(usize, (f32, f32))], s: f32) -> bool {
    let at = |h: &(usize, (f32, f32))| dot.0 > h.1.0 - 0.5 * s && (dot.1 - h.1.1).abs() < NEXT * s;
    next.iter().take(4).any(at)
}

/// The first dot at each height, from top to bottom
fn rows(dots: &[(f32, f32)], behind: std::ops::Range<f32>, s: f32) -> Vec<(f32, f32)> {
    let mut own: Vec<(f32, f32)> = dots.iter().filter(|d| behind.contains(&d.0)).copied().collect();
    own.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f32, f32)> = Vec::new();
    for d in own {
        if !out.iter().any(|o| (o.1 - d.1).abs() < LEVEL * s) {
            out.push(d);
        }
    }
    out.sort_by(|a, b| a.1.total_cmp(&b.1));
    out
}

/// The dot of each note. Both are in the same order from top to bottom, and two notes only share a dot at the same height.
fn assigned(notes: &[(f32, f32)], dots: &[(f32, f32)], s: f32, aside: f32) -> Vec<Option<(f32, f32)>> {
    /// Cost of a note without a dot, more than any distance
    const MISSING: f32 = 3.0;
    let mut heights: Vec<f32> = notes.iter().map(|n| n.1).collect();
    heights.sort_by(f32::total_cmp);
    heights.dedup_by(|a, b| (*a - *b).abs() < LEVEL * s);
    // Least cost of the first notes with the first dots, and the dots of these notes
    let mut best: Vec<(f32, Vec<Option<usize>>)> = vec![(0.0, Vec::new()); dots.len() + 1];
    for &y in &heights {
        let mut next: Vec<(f32, Vec<Option<usize>>)> = Vec::new();
        for n in 0..=dots.len() {
            let with = |(cost, own): &(f32, Vec<Option<usize>>), more: f32, d: Option<usize>| {
                (cost + more, own.iter().copied().chain([d]).collect::<Vec<_>>())
            };
            let mut least = with(&best[n], MISSING, None);
            if n > 0 {
                let far = (dots[n - 1].1 - y).abs() / s;
                let own = with(&best[n - 1], far, Some(n - 1));
                if far < aside && own.0 < least.0 {
                    least = own;
                }
                if next[n - 1].0 <= least.0 {
                    least = next[n - 1].clone();
                }
            }
            next.push(least);
        }
        best = next;
    }
    let own = &best[dots.len()].1;
    let of = |y: f32| heights.iter().position(|h| (h - y).abs() < LEVEL * s);
    notes.iter().map(|n| Some(dots[own[of(n.1)?]?])).collect()
}

/// If two voices share a head and there is a dot above and below it, the upper one belongs to the stem that goes up. `notes`:
/// places and whether their stem goes up
fn one_for_each_voice(
    notes: &[((f32, f32), bool)],
    dots: &[(f32, f32)],
    s: f32,
    aside: f32,
    own: &mut [Option<(f32, f32)>],
) {
    for (a, b) in (0..notes.len()).flat_map(|a| (0..notes.len()).map(move |b| (a, b))) {
        let ((first, up), (second, other_up)) = (notes[a], notes[b]);
        if !up || other_up || (first.1 - second.1).abs() >= LEVEL * s || own[a].is_none() || own[a] != own[b] {
            continue;
        }
        let height = |d: &(f32, f32)| (first.1 - d.1) / s;
        let other = |d: &&(f32, f32)| !own.contains(&Some(**d)) && height(d).abs() < aside;
        let both = own[a].into_iter().chain(dots.iter().filter(other).copied());
        let both: Vec<(f32, f32)> = both.collect();
        let above = both.iter().find(|d| height(d) > LEVEL);
        let below = both.iter().find(|d| height(d) < -LEVEL);
        if let (Some(&above), Some(&below)) = (above, below) {
            (own[a], own[b]) = (Some(above), Some(below));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::{Drawing, SPACING};
    use crate::{recognize, to_musicxml};

    const X: f32 = 500.0;

    /// Height of the dot of each half note in steps from its note, from top to bottom. `notes`: steps and direction of the stems,
    /// `dots`: steps and distances to the right in staff spacings
    fn read(notes: &[(i32, StemDirection)], dots: &[(i32, f32)]) -> (Page, Vec<Option<f32>>) {
        let mut page = Drawing::staff();
        for x in [250.0, 800.0, 1000.0] {
            page.head(x, 1, 1.0);
            page.stem(x, 1, 1.0, page.y(8));
        }
        for &(step, stem) in notes {
            page.hollow_head(X, step);
            let up = stem == StemDirection::Up;
            page.stem(X, step, 1.0, page.y(if up { step + 7 } else { step - 7 }));
        }
        for &(step, right) in dots {
            page.small_blot(X + right * SPACING, page.y(step), 0.42);
        }
        page.line((1200.0, page.y(4)), (1200.0, page.y(-4)), 4.0);
        let found = recognize(page.image());
        let mut own: Vec<&NoteHead> = found.heads.iter().filter(|h| (h.x - X).abs() < 10.0).collect();
        own.sort_by(|a, b| a.y.total_cmp(&b.y));
        let places = own
            .iter()
            .map(|h| h.dot.map(|d| ((h.y - d.1) / SPACING * 2.0).round()))
            .collect();
        (found, places)
    }

    #[test]
    fn dot_above_or_below_the_line_of_its_note() {
        use StemDirection::{Down, Up};
        let (above, places) = read(&[(0, Up)], &[(1, 1.3)]);
        assert_eq!(places, [Some(1.0)]);
        let dot = above.heads.iter().find_map(|h| h.dot).unwrap();
        assert!((dot.0 - X - 1.3 * SPACING).abs() < 2.0, "{dot:?}");
        assert!(to_musicxml(&above).contains("<dot/>"));
        let (below, places) = read(&[(0, Up)], &[(-1, 1.3)]);
        assert_eq!(places, [Some(-1.0)]);
        assert!(to_musicxml(&below).contains("<dot placement=\"below\"/>"));
        // The beginning of a slur right before it
        let mut page = Drawing::staff();
        page.head(X, 1, 1.0);
        page.stem(X, 1, 1.0, page.y(8));
        page.line((X + 19.0, page.y(1) - 2.0), (X + 23.0, page.y(1) - 4.0), 3.0);
        page.small_blot(X + 1.7 * SPACING, page.y(1), 0.42);
        page.line((1200.0, page.y(4)), (1200.0, page.y(-4)), 4.0);
        let own = recognize(page.image());
        let dot = own.heads[0].dot.unwrap();
        assert!((dot.0 - X - 1.7 * SPACING).abs() < 2.0, "{dot:?}");
        // Two voices
        assert_eq!(
            read(&[(4, Up), (0, Down)], &[(5, 1.3), (-1, 1.3)]).1,
            [Some(1.0), Some(-1.0)]
        );
    }

    /// Place of the dot of a single note after something was drawn
    fn place_with(end: i32, draw: impl Fn(&mut Drawing)) -> Option<(f32, f32)> {
        let mut page = Drawing::staff();
        page.head(X, 0, 1.0);
        page.stem(X, 0, 1.0, page.y(end));
        draw(&mut page);
        let mut found = recognize(page.image());
        let own = found.heads.iter().position(|h| (h.x - X).abs() < 5.0).unwrap();
        found.heads.iter_mut().for_each(|h| (h.dots, h.dot) = (0, None));
        found.heads[own].dots = 1;
        find_dot_places(&page.views(), &mut found);
        found.heads[own].dot
    }

    fn place(draw: impl Fn(&mut Drawing)) -> Option<(f32, f32)> {
        place_with(7, draw)
    }

    #[test]
    fn dot_that_touches_the_beginning_of_a_slur() {
        let (x, y) = (X + 1.3 * SPACING, Drawing::staff().y(1));
        let with = |size: f32| {
            place(|page| {
                page.pale(90, |page| page.line((x + 4.0, y - 3.0), (x + 90.0, y - 30.0), 2.0));
                page.small_blot(x, y, size);
            })
        };
        let dot = with(0.42).unwrap();
        assert!((dot.0 - x).abs() < 2.0 && (dot.1 - y).abs() < 2.0, "{dot:?}");
        // Only the slur
        assert_eq!(with(0.05), None);
    }

    #[test]
    fn worn_dot_that_touches_a_slur() {
        let (x, y) = (X + 1.3 * SPACING, Drawing::staff().y(1) - 5.0);
        let with = |rows: i32, less: f32| {
            place(|page| {
                page.pale(90, |page| page.line((x + 4.0, y + 3.0), (x + 90.0, y - 30.0), 2.0));
                for k in 0..rows {
                    page.line((x, y + k as f32), (x + (k as f32 - less).max(0.0), y + k as f32), 1.0);
                }
            })
        };
        assert!(with(13, 4.0).is_some() && with(0, 0.0).is_none());
    }

    #[test]
    fn large_dot_of_an_old_print() {
        let (x, y) = (X + 1.5 * SPACING, Drawing::staff().y(1));
        assert!(place(|page| page.small_blot(x, y, 0.59)).is_some());
    }

    #[test]
    fn dot_between_a_slur_and_a_line() {
        let (x, page) = (X + 1.5 * SPACING, Drawing::staff());
        let y = page.y(1);
        let with = |dot: bool| {
            place(|page| {
                page.line((x - 9.0, page.y(2) + 4.0), (x + 60.0, page.y(2) + 6.0), 4.0);
                if dot {
                    page.line((x, page.y(2)), (x, page.y(0)), 8.0);
                }
            })
        };
        let dot = with(true).unwrap();
        assert!((dot.0 - x).abs() < 3.0 && (dot.1 - y).abs() < 5.0, "{dot:?}");
        assert_eq!(with(false), None);
    }

    #[test]
    fn dot_close_to_its_note() {
        let (x, y) = (X + 0.68 * SPACING, Drawing::staff().y(1) - 2.0);
        assert!(place_with(-7, |page| page.small_blot(x, y, 0.3)).is_some());
    }

    #[test]
    fn dot_above_the_next_note_without_a_dot() {
        let (next, x, y) = (X + 1.6 * SPACING, X + 1.8 * SPACING, Drawing::staff().y(1));
        let dot = place(|page| {
            page.head(next, -1, 1.0);
            page.stem(next, -1, 1.0, page.y(-8));
            page.small_blot(x, y, 0.42);
        });
        assert!(dot.is_some_and(|d| (d.0 - x).abs() < 2.0), "{dot:?}");
    }

    #[test]
    fn dots_of_a_chord_are_in_the_order_of_its_notes() {
        let s = 20.0;
        let y = |step: i32| -10.0 * step as f32;
        let own = |notes: &[i32], dots: &[i32]| {
            let notes: Vec<(f32, f32)> = notes.iter().map(|&n| (0.0, y(n))).collect();
            let dots: Vec<(f32, f32)> = dots.iter().map(|&d| (26.0, y(d))).collect();
            let found = assigned(&notes, &dots, s, ASIDE);
            found
                .iter()
                .map(|d| d.map(|d| (-d.1 / 10.0) as i32))
                .collect::<Vec<_>>()
        };
        // Three notes, the lower two of which are neighbors
        assert_eq!(own(&[4, 1, 0], &[5, 1, -1]), [Some(5), Some(1), Some(-1)]);
        // Both voices have the same note.
        assert_eq!(own(&[0, 0], &[1]), [Some(1), Some(1)]);
        // One dot is not found, and one is too far away.
        assert_eq!(own(&[4, 0], &[5]), [Some(5), None]);
        assert_eq!(own(&[4], &[1]), [None]);
        assert_eq!(own(&[2, 0], &[]), [None, None]);
    }

    #[test]
    fn each_voice_has_its_own_dot_beside_a_shared_head() {
        let own = |dots: &[f32]| {
            let dots: Vec<(f32, f32)> = dots.iter().map(|&y| (26.0, y)).collect();
            let notes = [((0.0, 0.0), false), ((0.0, 0.0), true)];
            let mut own = assigned(&notes.map(|n| n.0), &dots, 20.0, ASIDE);
            one_for_each_voice(&notes, &dots, 20.0, ASIDE, &mut own);
            own.iter().map(|d| d.map(|d| d.1)).collect::<Vec<_>>()
        };
        assert_eq!(own(&[-10.0, 10.0]), [Some(10.0), Some(-10.0)]);
        // A single dot is for both.
        assert_eq!(own(&[-10.0]), [Some(-10.0), Some(-10.0)]);
        // The dot of a note below them
        assert_eq!(own(&[-10.0, 30.0]), [Some(-10.0), Some(-10.0)]);
    }

    #[test]
    fn dot_above_the_next_note_of_another_voice() {
        let next = |y: f32| of_next((36.0, 0.0), &[(0, (44.0, y))], 20.0);
        assert!(next(20.0));
        assert!(!next(40.0));
        // Before the next note
        assert!(!of_next((26.0, 0.0), &[(0, (44.0, 0.0))], 20.0));
    }

    #[test]
    fn first_of_two_dots() {
        let dots = [(46.0, 0.0), (30.0, 1.0), (30.0, 40.0), (90.0, 41.0), (10.0, 20.0)];
        assert_eq!(rows(&dots, 13.0..48.0, 20.0), [(30.0, 1.0), (30.0, 40.0)]);
    }
}

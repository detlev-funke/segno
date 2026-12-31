//! Rests of a second voice that is printed in small notes within the staff of the large ones.

use crate::NoteHead;
use crate::barlines::{Barline, measure_index};
use crate::breaths::BREATH;
use crate::heads::Known;
use crate::rests::{Rest, free_doubtful};
use crate::samples::Sample;
use crate::shapes::Match;
use crate::symbols::CleanStaff;

/// Compared with a reduced large rest, pieces of other symbols are as similar as many small rests. But a page has several of
/// them, which look alike, and only voices in small notes need them.
pub(crate) fn rests_of_small_voices(staves: &[CleanStaff], heads: &[NoteHead], known: &Known) -> Vec<Rest> {
    const SIZES: [f32; 5] = [0.55, 0.6, 0.65, 0.7, 0.75];
    const MIN_FIRST: f32 = 0.8;
    const MIN_LIKENESS: f32 = 0.86;
    const MIN_COUNT: usize = 3;
    const MAX_SAMPLES: usize = 6;
    let voices = staves_with_small_voices(staves, heads);
    if voices.is_empty() {
        return Vec::new();
    }
    // Small rests can look like breath marks.
    let known = Known {
        dynamics: known.dynamics.iter().filter(|d| d.mark != BREATH).cloned().collect(),
        ..known.clone()
    };
    let mut out: Vec<Rest> = Vec::new();
    for value in [4, 8] {
        let large = known.rests.iter().filter(|r| r.value == value && !r.cue && !r.manual);
        let Some(large) = large.max_by(|a, b| a.score.total_cmp(&b.score)) else {
            continue;
        };
        let find = |sample: &Sample, min: f32| {
            let on_staff = |&i: &usize| rests_on(staves, i, sample, value, min, &known);
            let all = alone(voices.iter().flat_map(on_staff).collect());
            free_doubtful(all, heads, &known, staves)
        };
        let first = find(&sample_of(large, staves, &SIZES), MIN_FIRST);
        let alike = first
            .iter()
            .take(MAX_SAMPLES)
            .map(|r| find(&sample_of(r, staves, &[0.95, 1.0, 1.05]), MIN_LIKENESS));
        out.extend(alike.filter(|all| all.len() >= MIN_COUNT).flatten());
    }
    alone(out)
}

/// A voice in small notes has some right above or below large ones, whose stems have the other direction.
fn staves_with_small_voices(staves: &[CleanStaff], heads: &[NoteHead]) -> Vec<usize> {
    const MIN_TOGETHER: usize = 5;
    const MIN_NOTES: usize = 2;
    let small = |h: &&NoteHead| h.size < 1.0 && h.stem.is_some();
    let together = |h: &&NoteHead| {
        let reach = 0.5 * staves[h.staff].spacing;
        heads.iter().any(|o| {
            let opposite = o.stem.is_some() && o.stem != h.stem;
            o.staff == h.staff && o.size >= 1.0 && opposite && (o.view.0 - h.view.0).abs() < reach
        })
    };
    if heads.iter().filter(small).filter(together).count() < MIN_TOGETHER {
        return Vec::new();
    }
    let has_voice = |&i: &usize| {
        let clean = !staves[i].written && !staves[i].is_coarse();
        clean && heads.iter().filter(small).filter(|h| h.staff == i).count() >= MIN_NOTES
    };
    (0..staves.len()).filter(has_voice).collect()
}

fn sample_of(rest: &Rest, staves: &[CleanStaff], sizes: &[f32]) -> Sample {
    let staff = &staves[rest.staff];
    let half_height = rest.half_height * rest.view_half_width / rest.half_width;
    let lower = rest.view.1 - staff.step_y(rest.step);
    let (above, below) = (half_height - lower, half_height + lower);
    Sample::new(
        staff,
        (rest.view.0, rest.step),
        rest.view_half_width,
        above,
        below,
        sizes,
    )
}

fn rests_on(staves: &[CleanStaff], i: usize, sample: &Sample, value: u32, min: f32, known: &Known) -> Vec<Rest> {
    /// Without the clef
    const START: f32 = 2.6;
    const REACH: i32 = 8;
    let staff = &staves[i];
    let from = staff.geometry.from_page(staff.staff.x0, 0.0).0 + START * staff.spacing;
    let clefs = known.clefs.iter().filter(|c| c.staff == i);
    let from = clefs.map(|c| c.end).fold(from, f32::max);
    let bars: Vec<Barline> = known.barlines.iter().filter(|b| b.staff == i).copied().collect();
    let rest = |m: Match| {
        let view = (m.x, m.y + (m.below - m.above) / 2.0);
        let page = m.to_page(staff);
        let (x, y) = staff.geometry.to_page(view.0, view.1);
        Rest {
            staff: i,
            measure: measure_index(&known.barlines, i, x),
            step: m.step,
            value,
            dots: 0,
            dot: None,
            triplet: false,
            x,
            y,
            half_width: page.half_width,
            half_height: (page.above + page.below) / 2.0,
            view,
            view_half_width: m.half_width,
            score: m.score,
            doubtful: false,
            cue: true,
            manual: false,
        }
    };
    let found = (-REACH..=REACH).flat_map(|step| sample.find(staff, step, from, min, &bars));
    found.map(rest).collect()
}

/// The best ones that do not overlap
fn alone(mut rests: Vec<Rest>) -> Vec<Rest> {
    rests.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Rest> = Vec::new();
    for r in rests {
        let clash = |o: &Rest| {
            let beside = (o.x - r.x).abs() >= 0.8 * (o.half_width + r.half_width);
            o.staff == r.staff && !beside && (o.y - r.y).abs() < o.half_height + r.half_height
        };
        if !kept.iter().any(clash) {
            kept.push(r);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::Drawing;
    use crate::{detect_heads, detect_rests, glyphs};

    #[test]
    fn small_eighth_rests_need_a_small_voice() {
        let read = |notes: usize| {
            let mut page = Drawing::staff();
            let rest = (glyphs::REST_EIGHTH.0, &glyphs::REST_EIGHTH.1[..]);
            page.symbol(rest, 1250.0, 0, 1.0);
            for x in [820.0, 960.0, 1100.0] {
                page.symbol(rest, x, -1, 0.65);
            }
            for x in (0..notes).map(|k| 220.0 + 90.0 * k as f32) {
                page.head(x, 2, 1.0);
                page.stem(x, 2, 1.0, page.y(9));
                page.head(x, -3, 0.75);
                page.stem(x, -3, 0.75, page.y(-9));
            }
            let views = page.views();
            let known = Known {
                rests: detect_rests(&views, &[], false)
                    .into_iter()
                    .filter(|r| !r.doubtful)
                    .collect(),
                ..Known::default()
            };
            let heads = detect_heads(&views, &known);
            let found = rests_of_small_voices(&views, &heads, &known);
            let mut found: Vec<(i32, i32, u32)> = found
                .iter()
                .map(|r| ((r.x / 20.0).round() as i32, r.step, r.value))
                .collect();
            found.sort();
            found
        };
        assert_eq!(read(6), [(41, -1, 8), (48, -1, 8), (55, -1, 8)]);
        assert_eq!(read(2), []);
    }
}

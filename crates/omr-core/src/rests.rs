//! Rests, detected before the noteheads: the hook of a quarter rest looks like a small head on a stem.

use crate::barlines::{Barline, measure_index};
use crate::glyphs;
use crate::shapes::{self, Match, Shapes, Symbol};
use crate::symbols::{CleanStaff, Span};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rest {
    /// Index of the staff.
    pub staff: usize,
    /// Measure within the staff, from 0.
    pub measure: usize,
    /// Half staff spacings above the middle line; not 0 in a staff with two voices.
    pub step: i32,
    /// 1 = whole, 4 = quarter, ... A whole rest can also stand for a whole measure.
    pub value: u32,
    pub dots: u32,
    /// Center on the page.
    pub x: f32,
    pub y: f32,
    pub half_width: f32,
    pub half_height: f32,
    /// Center in the straightened staff.
    pub(crate) view: (f32, f32),
    pub(crate) view_half_width: f32,
    /// Quality of the match, 0..1.
    pub score: f32,
    /// Set by hand, see [`crate::corrections`].
    pub manual: bool,
}

impl Rest {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        (x - self.x).abs() <= self.half_width && (y - self.y).abs() <= self.half_height
    }
}

const VALUES: [u32; 5] = [1, 2, 4, 8, 16];
/// Rests of a second voice move up or down by whole staff spacings.
const REACH: i32 = 6;

/// Whole and half rests are plain rectangles: filled up to the corners, unlike heads, and with nothing
/// beside them, unlike beams.
fn is_block(staff: &CleanStaff, m: &Match) -> bool {
    const MIN_CORNER: f32 = 0.6;
    const MAX_BESIDE: f32 = 0.15;
    const MAX_ROW_BESIDE: f32 = 0.22;
    let s = staff.spacing;
    let mean = |x0: f32, x1: f32, y0: f32, y1: f32| {
        let rows = (y0.round() as i32..y1.round() as i32).map(|dy| Span {
            dy,
            x0: x0.round() as i32,
            x1: x1.round() as i32,
        });
        staff.cover.mean(m.x, m.y, &rows.collect::<Vec<_>>())
    };
    let known = |y0: f32, y1: f32| {
        (y0.round() as i32..y1.round() as i32).any(|dy| staff.cover.known((m.y as i32 + dy).max(0) as usize))
    };
    let (w, top, bottom) = (m.half_width, -m.above, m.below);
    // Slightly inside, because the edges are blurred; rows at line height say nothing.
    let (inset, size) = (0.06 * s, 0.2 * s);
    let filled = [top + inset, bottom - inset - size].iter().all(|&y| {
        !known(y, y + size)
            || [-w + inset, w - inset - size]
                .iter()
                .all(|&x| mean(x, x + size, y, y + size) >= MIN_CORNER)
    });
    // A little higher than the block, so that slanted beams do not slip past.
    let (y0, y1) = (top - 0.3 * s, bottom + 0.3 * s);
    let free = |x0: f32, x1: f32| mean(x0, x1, y0, y1) <= MAX_BESIDE;
    // Short beams end at a stem, which goes on above or below.
    let edge = |side: f32| (-1..=2).map(move |i| side * (w - i as f32 * 0.08 * s));
    let stem = |x: f32| {
        let strip = |y0: f32, y1: f32| mean(x - 0.06 * s, x + 0.06 * s, y0, y1) >= MIN_CORNER;
        strip(top - 1.1 * s, top - 0.2 * s) || strip(bottom + 0.2 * s, bottom + 1.1 * s)
    };
    let beam = edge(-1.0).chain(edge(1.0)).any(stem);
    // The middle of a short tie looks like a block, but its thin ends go on at both sides.
    let goes_on = |x0: f32, x1: f32| {
        let rows = (y0.round() as i32..=y1.round() as i32).map(|dy| dy as f32);
        let mut rows = rows.filter(|&y| known(y, y + 1.0));
        rows.any(|y| mean(x0, x1, y, y + 1.0) > MAX_ROW_BESIDE)
    };
    let tie = goes_on(-w - 0.6 * s, -w - 0.15 * s) && goes_on(w + 0.15 * s, w + 0.6 * s);
    filled && !beam && !tie && free(-w - 0.6 * s, -w - 0.15 * s) && free(w + 0.15 * s, w + 0.6 * s)
}

/// Rests of all staves, sorted by staff and from left to right.
pub fn detect_rests(staves: &[CleanStaff], barlines: &[Barline]) -> Vec<Rest> {
    let symbols = VALUES.map(|v| {
        let (origin, rows) = match v {
            1 => (glyphs::REST_WHOLE.0, &glyphs::REST_WHOLE.1[..]),
            2 => (glyphs::REST_HALF.0, &glyphs::REST_HALF.1[..]),
            4 => (glyphs::REST_QUARTER.0, &glyphs::REST_QUARTER.1[..]),
            8 => (glyphs::REST_EIGHTH.0, &glyphs::REST_EIGHTH.1[..]),
            _ => (glyphs::REST_16TH.0, &glyphs::REST_16TH.1[..]),
        };
        Symbol {
            origin,
            rows,
            open: false,
            ends: true,
            min: if v <= 2 { 0.72 } else { 0.5 },
            // A sixteenth rest contains an eighth rest.
            bonus: if v == 16 { 0.3 } else { 0.0 },
        }
    });
    let shapes = Shapes::new(&symbols);
    let mut out: Vec<Rest> = Vec::new();
    for (i, staff) in staves.iter().enumerate() {
        let bars: Vec<Barline> = barlines.iter().filter(|b| b.staff == i).copied().collect();
        for m in shapes::find(staff, &shapes, (-REACH..=REACH).step_by(2), &bars) {
            if VALUES[m.symbol] <= 2 && !is_block(staff, &m) {
                continue;
            }
            let view = (m.x, m.y + (m.below - m.above) / 2.0);
            let page = m.to_page(staff);
            let (x, y) = staff.geometry.to_page(view.0, view.1);
            out.push(Rest {
                staff: i,
                measure: measure_index(barlines, i, x),
                step: m.step,
                value: VALUES[m.symbol],
                dots: 0,
                x,
                y,
                half_width: page.half_width,
                half_height: (page.above + page.below) / 2.0,
                view,
                view_half_width: m.half_width,
                score: m.score,
                manual: false,
            });
        }
    }
    out.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.x.total_cmp(&b.x)));
    out
}

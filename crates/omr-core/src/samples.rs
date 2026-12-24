//! Symbols of the page itself as templates: every print has its own shapes, and most of them occur several times.

use std::ops::Range;

use crate::barlines::Barline;
use crate::shapes::Match;
use crate::symbols::CleanStaff;

/// Image of a symbol in one or more sizes, to be found again.
pub(crate) struct Sample {
    sizes: Vec<SampleSize>,
}

struct SampleSize {
    /// Offset from the center at the height of the line, and the coverage there.
    points: Vec<(i32, i32, f32)>,
    half_width: f32,
    above: f32,
    below: f32,
}

impl Sample {
    /// Copies the area from the staff: horizontal center, height of the step, half width, and extent above and below.
    pub fn new(staff: &CleanStaff, (x0, step): (f32, i32), half: f32, above: f32, below: f32, sizes: &[f32]) -> Self {
        let cover = &staff.cover;
        let y0 = staff.step_y(step);
        // Rows at line height say nothing, so they take the mean of their neighbors.
        let at = |x: f32, y: f32| {
            let (x, y) = (x.round() as i32, y.round() as i32);
            let known = |y: i32| y >= 0 && y < cover.height() as i32 && cover.known(y as usize);
            let value = |y: i32| {
                if x >= 0 && x < cover.width() as i32 {
                    cover.at(x as usize, y as usize)
                } else {
                    0.0
                }
            };
            let up = (0..8).map(|d| y - d).find(|&y| known(y)).map(value);
            let down = (0..8).map(|d| y + d).find(|&y| known(y)).map(value);
            match (up, down) {
                (Some(a), Some(b)) => (a + b) / 2.0,
                (a, b) => a.or(b).unwrap_or(0.0),
            }
        };
        let margin = 0.2 * staff.spacing;
        let size = |r: f32| {
            let columns = (-(half * r + margin) as i32..=(half * r + margin) as i32).step_by(2);
            let rows = (-(above * r + margin) as i32..=(below * r + margin) as i32).step_by(2);
            let points = rows.flat_map(|dy| columns.clone().map(move |dx| (dx, dy)));
            SampleSize {
                points: points
                    .map(|(dx, dy)| (dx, dy, at(x0 + dx as f32 / r, y0 + dy as f32 / r)))
                    .collect(),
                half_width: half * r,
                above: above * r,
                below: below * r,
            }
        };
        Self {
            sizes: sizes.iter().map(|&r| size(r)).collect(),
        }
    }

    /// Adds copies whose lower part is further right (above 0) or left, by the given share of the height.
    pub fn with_leaning(mut self, shares: &[f32]) -> Self {
        let lean = |size: &SampleSize, share: f32| SampleSize {
            points: size
                .points
                .iter()
                .map(|&(dx, dy, v)| (dx + (share * dy as f32).round() as i32, dy, v))
                .collect(),
            ..*size
        };
        let more: Vec<SampleSize> = shares
            .iter()
            .flat_map(|&share| self.sizes.iter().map(move |size| lean(size, share)))
            .collect();
        self.sizes.extend(more);
        self
    }

    /// Does the symbol at this place look like the sample?
    pub fn is_at(&self, staff: &CleanStaff, (x, y): (f32, f32), min: f32) -> bool {
        let near = (-3..=3).flat_map(|dy| (-3..=3).map(move |dx| (x as i32 + dx, y as i32 + dy)));
        let alike = |(x, y)| self.sizes.iter().any(|size| size.likeness(staff, x, y, 1) >= min);
        near.into_iter().any(alike)
    }

    /// Best place with its center in the given columns, at most `reach` above or below the height of the step.
    pub fn best(&self, staff: &CleanStaff, step: i32, columns: Range<i32>, reach: i32, min: f32) -> Option<Match> {
        let y = staff.step_y(step).round() as i32;
        let places = (y - reach..=y + reach).flat_map(|y| columns.clone().map(move |x| (x, y)));
        let scored = places.flat_map(|(x, y)| self.sizes.iter().map(move |z| (z, x, y, z.likeness(staff, x, y, 1))));
        let (size, x, y, score) = scored.max_by(|a, b| a.3.total_cmp(&b.3)).filter(|b| b.3 >= min)?;
        Some(size.place((x, y), step, score))
    }

    /// Places behind `from` that look like the sample.
    pub fn find(&self, staff: &CleanStaff, step: i32, from: f32, min: f32, bars: &[Barline]) -> Vec<Match> {
        const MIN_COARSE: f32 = 0.45;
        let y = staff.step_y(step).round() as i32;
        let mut hits: Vec<Match> = Vec::new();
        for size in &self.sizes {
            let first = (from + size.half_width) as i32;
            for x in (first..(staff.cover.width() as f32 - size.half_width) as i32).step_by(4) {
                if size.likeness(staff, x, y, 5) < MIN_COARSE {
                    continue;
                }
                let near = (-2..=2).flat_map(|dy| (-4..=4).step_by(2).map(move |dx| (x + dx, y + dy)));
                let scored = near.map(|(x, y)| (x, y, size.likeness(staff, x, y, 1)));
                let Some((x, y, score)) = scored.max_by(|a, b| a.2.total_cmp(&b.2)) else {
                    continue;
                };
                if score >= min {
                    hits.push(size.place((x, y), step, score));
                }
            }
        }
        hits.retain(|h| {
            !bars
                .iter()
                .any(|b| h.x + h.half_width > b.u0 && h.x - h.half_width < b.u1)
        });
        hits.sort_by(|a, b| b.score.total_cmp(&a.score));
        let mut kept: Vec<Match> = Vec::new();
        for h in hits {
            if !kept.iter().any(|k| (k.x - h.x).abs() < k.half_width + h.half_width) {
                kept.push(h);
            }
        }
        kept
    }
}

impl SampleSize {
    fn place(&self, (x, y): (i32, i32), step: i32, score: f32) -> Match {
        Match {
            symbol: 0,
            step,
            x: x as f32,
            y: y as f32,
            half_width: self.half_width,
            above: self.above,
            below: self.below,
            score,
            ink: score,
            small: false,
        }
    }

    /// Correlation between the sample and the staff, using every `skip`th point.
    fn likeness(&self, staff: &CleanStaff, x: i32, y: i32, skip: usize) -> f32 {
        let cover = &staff.cover;
        let (mut n, mut a, mut b, mut aa, mut bb, mut ab) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
        for &(dx, dy, v) in self.points.iter().step_by(skip) {
            let (x, y) = (x + dx, y + dy);
            let inside = x >= 0 && y >= 0 && (x as usize) < cover.width() && (y as usize) < cover.height();
            if !inside || !cover.known(y as usize) {
                continue;
            }
            let w = cover.at(x as usize, y as usize);
            n += 1.0;
            a += v;
            b += w;
            aa += v * v;
            bb += w * w;
            ab += v * w;
        }
        let spread = (aa - a * a / n) * (bb - b * b / n);
        if n < 10.0 || spread <= 0.0 {
            0.0
        } else {
            (ab - a * b / n) / spread.sqrt()
        }
    }
}

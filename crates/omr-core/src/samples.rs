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
    /// The first and the last of these columns
    columns: (i32, i32),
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
            let points = points.map(|(dx, dy)| (dx, dy, at(x0 + dx as f32 / r, y0 + dy as f32 / r)));
            SampleSize::new(points.collect(), half * r, above * r, below * r)
        };
        Self {
            sizes: sizes.iter().map(|&r| size(r)).collect(),
        }
    }

    /// Adds copies whose lower part is further right (above 0) or left, by the given share of the height.
    pub fn with_leaning(mut self, shares: &[f32]) -> Self {
        let lean = |size: &SampleSize, share: f32| {
            let points = size.points.iter();
            let points = points.map(|&(dx, dy, v)| (dx + (share * dy as f32).round() as i32, dy, v));
            SampleSize::new(points.collect(), size.half_width, size.above, size.below)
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
            let mut coarse = [0.0; 8];
            let places = (first..(staff.cover.width() as f32 - size.half_width) as i32).step_by(4);
            for (i, x) in places.enumerate() {
                if i % coarse.len() == 0 {
                    coarse = size.likenesses(staff, (x, 4), y, 5);
                }
                if coarse[i % coarse.len()] < MIN_COARSE {
                    continue;
                }
                let scored = (-2..=2).flat_map(|dy| {
                    let row: [f32; 5] = size.likenesses(staff, (x - 4, 2), y + dy, 1);
                    (-4..=4)
                        .step_by(2)
                        .zip(row)
                        .map(move |(dx, score)| (x + dx, y + dy, score))
                });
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
    fn new(points: Vec<(i32, i32, f32)>, half_width: f32, above: f32, below: f32) -> Self {
        let columns = || points.iter().map(|p| p.0);
        SampleSize {
            columns: (columns().min().unwrap_or(0), columns().max().unwrap_or(0)),
            points,
            half_width,
            above,
            below,
        }
    }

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

    /// The same as [`Self::likeness`] at several places beside each other: the first column and the distance of the others.
    /// The sums of the sample itself are only needed once for all of them.
    fn likenesses<const N: usize>(
        &self,
        staff: &CleanStaff,
        (first, step): (i32, i32),
        y: i32,
        skip: usize,
    ) -> [f32; N] {
        let cover = &staff.cover;
        let last = first + (N as i32 - 1) * step;
        if first + self.columns.0 < 0 || last + self.columns.1 >= cover.width() as i32 {
            return std::array::from_fn(|k| self.likeness(staff, first + k as i32 * step, y, skip));
        }
        let (mut n, mut a, mut aa) = (0.0f32, 0.0f32, 0.0f32);
        let (mut b, mut bb, mut ab) = ([0.0f32; N], [0.0f32; N], [0.0f32; N]);
        for &(dx, dy, v) in self.points.iter().step_by(skip) {
            let y = y + dy;
            if y < 0 || y >= cover.height() as i32 || !cover.known(y as usize) {
                continue;
            }
            n += 1.0;
            a += v;
            aa += v * v;
            let w: [f32; N] = cover.at_each((first + dx) as usize, step as usize, y as usize);
            for (((b, bb), ab), w) in b.iter_mut().zip(&mut bb).zip(&mut ab).zip(w) {
                *b += w;
                *bb += w * w;
                *ab += v * w;
            }
        }
        std::array::from_fn(|k| correlation(n, (a, aa), (b[k], bb[k]), ab[k]))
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
        correlation(n, (a, aa), (b, bb), ab)
    }
}

/// Correlation of `n` pairs of values: the sums of each side and of its squares, and that of the products.
fn correlation(n: f32, (a, aa): (f32, f32), (b, bb): (f32, f32), ab: f32) -> f32 {
    let spread = (aa - a * a / n) * (bb - b * b / n);
    if n < 10.0 || spread <= 0.0 {
        0.0
    } else {
        (ab - a * b / n) / spread.sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::Drawing;

    #[test]
    fn places_beside_each_other_are_measured_together() {
        let mut page = Drawing::staff();
        page.head(400.0, 1, 1.0);
        page.stem(400.0, 1, 1.0, page.y(8));
        let views = page.views();
        let (x, _) = views[0].geometry.from_page(400.0, page.y(1));
        let y = views[0].step_y(1).round() as i32;
        let sample = Sample::new(&views[0], (x, 1), 15.0, 20.0, 20.0, &[1.0]);
        let size = &sample.sizes[0];
        // Also at the edge of the paper
        for first in [x as i32 - 12, 0] {
            for skip in [1, 5] {
                let all: [f32; 8] = size.likenesses(&views[0], (first, 4), y, skip);
                let each = (0..8).map(|k| size.likeness(&views[0], first + 4 * k, y, skip));
                assert_eq!(all.to_vec(), each.collect::<Vec<_>>());
            }
        }
        assert!(size.likeness(&views[0], x as i32, y, 1) > 0.8);
    }
}

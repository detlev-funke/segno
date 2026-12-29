//! Direction of the vertical strokes (stems, barlines) on the page.
//!
//! It does not follow from the staff lines: on curved paper the lines tilt while the verticals stay
//! upright, on rotated scans both tilt. That is why it is measured separately.

use crate::binarize::BinaryImage;
use crate::staff::Staff;

/// Slope dx/dy as a linear function of the page position.
#[derive(Clone, Copy, Debug, Default)]
pub struct Verticals {
    base: f32,
    per_x: f32,
    per_y: f32,
}

impl Verticals {
    pub fn slope_at(&self, x: f32, y: f32) -> f32 {
        self.base + self.per_x * x + self.per_y * y
    }

    pub fn estimate(img: &BinaryImage, staves: &[Staff]) -> Self {
        const WINDOW: f32 = 16.0; // in staff spacings
        let mut samples = Vec::new();
        // Hardly any stroke crosses a single line.
        for staff in staves.iter().filter(|s| !s.single) {
            let s = staff.spacing_at((staff.x0 + staff.x1) / 2.0);
            let mut x = staff.x0;
            while x < staff.x1 {
                let end = (x + WINDOW * s).min(staff.x1);
                if let Some((slope, weight)) = best_slope(img, staff, x, end) {
                    let xc = (x + end) / 2.0;
                    samples.push(Sample {
                        x: xc,
                        y: staff.center_y(xc),
                        slope,
                        weight,
                    });
                }
                x += WINDOW * s / 2.0;
            }
        }
        fit(&samples).unwrap_or_else(|| {
            // Without measurable strokes: perpendicular to the staff lines.
            let n = staves.len().max(1) as f32;
            let tilt: f32 = staves.iter().map(|s| s.slope_at((s.x0 + s.x1) / 2.0)).sum();
            Self {
                base: -tilt / n,
                ..Self::default()
            }
        })
    }
}

struct Sample {
    x: f32,
    y: f32,
    slope: f32,
    weight: f32,
}

/// Slope at which the vertical runs across the staff become longest, with its distinctness.
fn best_slope(img: &BinaryImage, staff: &Staff, from: f32, to: f32) -> Option<(f32, f32)> {
    const MAX_SLOPE: f32 = 0.24;
    const STEPS: i32 = 40;
    const PER_SPACING: i32 = 6;
    const HALF_HEIGHT: i32 = 3;
    let mut columns = Vec::new();
    let mut x = from;
    while x < to {
        let s = staff.spacing_at(x);
        columns.push((x, staff.center_y(x), s));
        x += (s / 12.0).max(1.0);
    }
    let score = |i: i32| {
        let slope = MAX_SLOPE * i as f32 / STEPS as f32;
        let mut score = 0.0;
        for &(x, c, s) in &columns {
            let ink = |j: i32| {
                let dy = s * j as f32 / PER_SPACING as f32;
                let (px, py) = (x + slope * dy, c + dy);
                px >= 0.0
                    && py >= 0.0
                    && (px as usize) < img.width()
                    && (py as usize) < img.height()
                    && img.get(px as usize, py as usize)
            };
            // A run of more than two staff spacings contains one of these points, which lie between the lines.
            if !(ink(-15) || ink(-3) || ink(9)) {
                continue;
            }
            let (mut run, mut longest) = (0, 0);
            for j in -HALF_HEIGHT * PER_SPACING..=HALF_HEIGHT * PER_SPACING {
                run = if ink(j) { run + 1 } else { 0 };
                longest = longest.max(run);
            }
            // Only runs longer than two staff spacings are certain to be strokes and not heads.
            let excess = longest as f32 / PER_SPACING as f32 - 2.0;
            score += excess.max(0.0).powi(2);
        }
        score
    };
    // First coarsely over all slopes, then finely around the best one.
    let mut coarse: Vec<(f32, i32)> = (-STEPS..=STEPS).step_by(2).map(|i| (score(i), i)).collect();
    coarse.sort_by(|a, b| a.0.total_cmp(&b.0));
    let median = coarse[coarse.len() / 2].0;
    let around = coarse.last()?.1;
    let fine: Vec<(f32, i32)> = (around - 5..=around + 5).map(|i| (score(i), i)).collect();
    let best = fine.iter().map(|f| f.0).fold(0.0, f32::max);
    let weight = best - median;
    if weight < 1.0 {
        return None;
    }
    // Centroid of the peak instead of the single maximum
    let floor = best * 0.7;
    let (mut sum, mut total) = (0.0, 0.0);
    for (score, i) in fine {
        let w = (score - floor).max(0.0);
        sum += w * i as f32;
        total += w;
    }
    Some((MAX_SLOPE * sum / total / STEPS as f32, weight))
}

/// Robust plane through the measurements.
fn fit(samples: &[Sample]) -> Option<Verticals> {
    let total: f32 = samples.iter().map(|s| s.weight).sum();
    if samples.is_empty() {
        return None;
    }
    let mean = |f: &dyn Fn(&Sample) -> f32| samples.iter().map(|s| s.weight * f(s)).sum::<f32>() / total;
    let (mx, my) = (mean(&|s| s.x), mean(&|s| s.y));
    let scale = samples
        .iter()
        .map(|s| (s.x - mx).abs().max((s.y - my).abs()))
        .fold(1.0, f32::max);
    // Start at the weighted median, so that outliers do not spoil the first round.
    let mut order: Vec<&Sample> = samples.iter().collect();
    order.sort_by(|a, b| a.slope.total_cmp(&b.slope));
    let mut acc = 0.0;
    let median = order.iter().find(|s| {
        acc += s.weight;
        acc >= total / 2.0
    })?;
    let mut p = [median.slope, 0.0, 0.0];
    for round in 0..8 {
        let limit = if round < 2 { 0.08 } else { 0.03 };
        let mut a = [[0.0f32; 4]; 3];
        for s in samples {
            let v = [1.0, (s.x - mx) / scale, (s.y - my) / scale];
            let r = (s.slope - (p[0] + p[1] * v[1] + p[2] * v[2])).abs() / limit;
            if r >= 1.0 {
                continue;
            }
            let w = s.weight / total * (1.0 - r * r).powi(2);
            for i in 0..3 {
                for j in 0..3 {
                    a[i][j] += w * v[i] * v[j];
                }
                a[i][3] += w * v[i] * s.slope;
            }
        }
        // Slight damping: a gradient across the page only if enough measurements support it.
        a[1][1] += 0.01;
        a[2][2] += 0.01;
        p = solve3(a)?;
    }
    let (per_x, per_y) = (p[1] / scale, p[2] / scale);
    Some(Verticals {
        base: p[0] - per_x * mx - per_y * my,
        per_x,
        per_y,
    })
}

/// Gaussian elimination for the augmented 3×3 matrix.
fn solve3(mut a: [[f32; 4]; 3]) -> Option<[f32; 3]> {
    for i in 0..3 {
        let pivot = (i..3).max_by(|&r, &s| a[r][i].abs().total_cmp(&a[s][i].abs()))?;
        a.swap(i, pivot);
        if a[i][i].abs() < 1e-9 {
            return None;
        }
        let row = a[i];
        for (r, other) in a.iter_mut().enumerate() {
            if r != i {
                let f = other[i] / row[i];
                other.iter_mut().zip(row).for_each(|(o, p)| *o -= f * p);
            }
        }
    }
    Some(std::array::from_fn(|i| a[i][3] / a[i][i]))
}

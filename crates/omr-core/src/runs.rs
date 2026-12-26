//! Vertical run lengths and the basic dimensions of the engraving estimated from them.

use crate::binarize::BinaryImage;

/// Continuous black run in a column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub start: u32,
    pub len: u32,
}

impl Run {
    /// Center of the run; pixel y covers the range [y, y+1).
    pub fn center(&self) -> f32 {
        self.start as f32 + self.len as f32 / 2.0
    }
}

/// All black vertical runs, sorted by column and from top to bottom.
pub struct ColumnRuns {
    runs: Vec<Run>,
    offsets: Vec<usize>,
}

impl ColumnRuns {
    pub fn new(img: &BinaryImage) -> Self {
        let mut columns: Vec<Vec<Run>> = vec![Vec::new(); img.width()];
        let mut open: Vec<Option<u32>> = vec![None; img.width()];
        // Going row by row is much more cache friendly than column by column.
        for y in 0..img.height() {
            for x in 0..img.width() {
                match (img.get(x, y), open[x]) {
                    (true, None) => open[x] = Some(y as u32),
                    (false, Some(start)) => {
                        columns[x].push(Run {
                            start,
                            len: y as u32 - start,
                        });
                        open[x] = None;
                    }
                    _ => {}
                }
            }
        }
        let mut runs = Vec::new();
        let mut offsets = vec![0];
        for (mut column, open) in columns.into_iter().zip(open) {
            if let Some(start) = open {
                column.push(Run {
                    start,
                    len: img.height() as u32 - start,
                });
            }
            runs.extend(column);
            offsets.push(runs.len());
        }
        Self { runs, offsets }
    }

    pub fn width(&self) -> usize {
        self.offsets.len() - 1
    }

    pub fn column(&self, x: usize) -> &[Run] {
        &self.runs[self.offsets[x]..self.offsets[x + 1]]
    }
}

/// Basic dimensions in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    /// Thickness of a staff line.
    pub thickness: f32,
    /// Distance from line center to line center.
    pub spacing: f32,
}

/// Estimates the line thickness and staff spacing of the page.
///
/// Instead of counting black and white runs separately, this looks for the most frequent *sum* of
/// neighboring runs: it stays stable even if the threshold makes the line thickness vary.
/// The value is only a starting point; staff detection measures the spacing locally.
pub fn estimate_scale(runs: &ColumnRuns) -> Option<Scale> {
    estimate_scale_where(runs, |_, _| true).map(|(scale, _)| scale)
}

/// The same for the runs that count, by column and height, and how many support the result.
pub(crate) fn estimate_scale_where(runs: &ColumnRuns, counts: impl Fn(usize, f32) -> bool) -> Option<(Scale, u32)> {
    const MIN_SPACING: usize = 5;
    const MAX_SPACING: usize = 200;
    const MIN_SAMPLES: u32 = 200;
    let mut hist = vec![0u32; MAX_SPACING + 2];
    let pairs = || {
        let counts = &counts;
        (0..runs.width()).flat_map(move |x| {
            let pairs = runs.column(x).windows(2);
            pairs.filter(move |w| counts(x, w[1].start as f32)).flat_map(|w| {
                let period = w[1].start - w[0].start;
                let period_below = w[1].start + w[1].len - w[0].start - w[0].len;
                [(period, w[0].len), (period_below, w[1].len)]
            })
        })
    };
    for (period, _) in pairs() {
        if (MIN_SPACING..=MAX_SPACING).contains(&(period as usize)) {
            hist[period as usize] += 1;
        }
    }
    let smooth = |i: usize| hist[i - 1] + 2 * hist[i] + hist[i + 1];
    let mode = (MIN_SPACING..=MAX_SPACING).max_by_key(|&i| smooth(i))?;
    let near = mode - 1..=mode + 1;
    let count: u32 = hist[near.clone()].iter().sum();
    if count < MIN_SAMPLES {
        return None;
    }
    let spacing = near.clone().map(|i| i as f32 * hist[i] as f32).sum::<f32>() / count as f32;

    let mut thick = vec![0u32; mode + 2];
    for (period, black) in pairs() {
        if near.contains(&(period as usize)) && (black as usize) <= mode / 2 {
            thick[black as usize] += 1;
        }
    }
    let t = (1..=mode / 2).max_by_key(|&i| thick[i])?;
    let lo = t.saturating_sub(1).max(1);
    let n: u32 = thick[lo..=t + 1].iter().sum();
    let thickness = (lo..=t + 1).map(|i| i as f32 * thick[i] as f32).sum::<f32>() / n.max(1) as f32;
    let scale = Scale {
        thickness: thickness.max(1.0),
        spacing,
    };
    Some((scale, count))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_include_image_borders() {
        let img = BinaryImage::from_fn(1, 6, |_, y| matches!(y, 0 | 3 | 4 | 5));
        assert_eq!(
            ColumnRuns::new(&img).column(0),
            &[Run { start: 0, len: 1 }, Run { start: 3, len: 3 }]
        );
    }

    #[test]
    fn scale_of_clean_staff() {
        let img = BinaryImage::from_fn(300, 100, |_, y| (20..80).contains(&y) && (y - 20) % 12 < 2);
        let s = estimate_scale(&ColumnRuns::new(&img)).unwrap();
        assert!(
            (s.spacing - 12.0).abs() < 0.01 && (s.thickness - 2.0).abs() < 0.01,
            "{s:?}"
        );
    }

    #[test]
    fn no_scale_on_empty_page() {
        let img = BinaryImage::from_fn(300, 100, |_, _| false);
        assert!(estimate_scale(&ColumnRuns::new(&img)).is_none());
    }
}

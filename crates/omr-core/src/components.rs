//! Connected black areas of a straightened staff. Staff lines do not connect them, but do not cut them either.

use crate::symbols::CleanStaff;
use std::ops::Range;
use std::sync::OnceLock;

const DARK: f32 = 0.5;
const PALE: f32 = 0.3;
const BLACK: f32 = 0.85;

/// A connected area without the parts that lie on staff lines.
#[derive(Clone)]
pub(crate) struct Component {
    /// Row, first and last column (exclusive) of each stretch of pixels.
    pub rows: Vec<(usize, usize, usize)>,
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
    /// Number of pixels.
    pub area: f32,
}

impl Component {
    pub fn width(&self) -> f32 {
        self.right - self.left
    }

    pub fn height(&self) -> f32 {
        self.bottom - self.top
    }

    pub fn center(&self) -> (f32, f32) {
        ((self.left + self.right) / 2.0, (self.top + self.bottom) / 2.0)
    }

    /// Black part of the box around it, in the rows that are not hidden by staff lines.
    pub fn filled(&self) -> f32 {
        let mut rows: Vec<usize> = self.rows.iter().map(|r| r.0).collect();
        rows.dedup();
        self.area / (self.width() * rows.len() as f32)
    }

    /// Both as one.
    pub fn joined(&self, other: &Component) -> Component {
        let mut rows: Vec<(usize, usize, usize)> = self.rows.iter().chain(&other.rows).copied().collect();
        rows.sort_unstable();
        Component {
            rows,
            left: self.left.min(other.left),
            right: self.right.max(other.right),
            top: self.top.min(other.top),
            bottom: self.bottom.max(other.bottom),
            area: self.area + other.area,
        }
    }

    /// First and last column of all stretches in a row.
    pub fn extent(&self, row: usize) -> Option<(usize, usize)> {
        let own = self.rows.iter().filter(|r| r.0 == row);
        own.map(|r| (r.1, r.2)).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
    }
}

/// Adds the rows at the height of ledger lines. Only useful where there is no such line.
pub(crate) fn with_hidden_rows(staff: &CleanStaff, mut c: Component) -> Component {
    let cover = &staff.cover;
    let dark = |x: usize, y: usize| x < cover.width() && cover.at(x, y) >= DARK;
    // Everything in this row that touches one of the stretches
    let touching = |y: usize, beside: &[(usize, usize, usize)]| {
        let mut own: Vec<(usize, usize, usize)> = Vec::new();
        for &(_, from, to) in beside {
            let mut x = from.saturating_sub(1);
            while x <= to {
                if !dark(x, y) {
                    x += 1;
                    continue;
                }
                let mut start = x;
                while start > 0 && dark(start - 1, y) {
                    start -= 1;
                }
                while dark(x, y) {
                    x += 1;
                }
                if !own.contains(&(y, start, x)) {
                    own.push((y, start, x));
                }
            }
        }
        own
    };
    let row = |c: &Component, y: usize| c.rows.iter().filter(|r| r.0 == y).copied().collect::<Vec<_>>();
    let mut y = c.top as usize + 1;
    while y < cover.height() {
        if row(&c, y).is_empty() {
            let own = touching(y, &row(&c, y - 1));
            if cover.known(y) || own.is_empty() && y as f32 >= c.bottom {
                break;
            }
            c.rows.extend(own);
        }
        y += 1;
    }
    let mut y = c.top as usize;
    while y > 0 && !cover.known(y - 1) {
        let own = touching(y - 1, &row(&c, y));
        if own.is_empty() {
            break;
        }
        c.rows.extend(own);
        y -= 1;
    }
    c.rows.sort();
    let edge = |value: fn(&(usize, usize, usize)) -> usize| c.rows.iter().map(value);
    c.left = edge(|r| r.1).min().unwrap_or(0) as f32;
    c.right = edge(|r| r.2).max().unwrap_or(0) as f32;
    c.top = edge(|r| r.0).min().unwrap_or(0) as f32;
    c.bottom = edge(|r| r.0).max().unwrap_or(0) as f32 + 1.0;
    c.area = edge(|r| r.2 - r.1).sum::<usize>() as f32;
    c
}

/// Which pixels belong to an area
#[derive(Clone, Copy)]
enum Kind {
    Dark,
    /// Across a staff line, a thin tip is not connected to something wide below it.
    Separate,
    /// Outside the staff, the rows at the height of ledger lines count as well.
    All,
    /// The same with pale ink
    Pale,
    /// The same with black ink only
    Black,
}

/// The areas of a view, which several steps look at. Each kind is found when it is needed first.
#[derive(Clone, Default)]
pub(crate) struct Components([OnceLock<Vec<Component>>; 5]);

impl Components {
    fn get(staff: &CleanStaff, kind: Kind) -> &[Component] {
        staff.components.0[kind as usize].get_or_init(|| find(staff, kind))
    }
}

/// All areas that lie completely between the two rows.
pub(crate) fn components(staff: &CleanStaff, between: Range<f32>) -> Vec<Component> {
    inside(Components::get(staff, Kind::Dark), between)
}

/// The same, but across a staff line, a thin tip is not connected to something wide below it.
pub(crate) fn separate_components(staff: &CleanStaff, between: Range<f32>) -> Vec<Component> {
    inside(Components::get(staff, Kind::Separate), between)
}

/// All areas of the view. Outside the staff, the rows at the height of ledger lines count as well.
pub(crate) fn all_components(staff: &CleanStaff) -> Vec<Component> {
    Components::get(staff, Kind::All).to_vec()
}

/// The same with pale ink, for very thin lines.
pub(crate) fn pale_components(staff: &CleanStaff) -> Vec<Component> {
    Components::get(staff, Kind::Pale).to_vec()
}

/// The same with black ink only. A dot is darker than a thin stroke that touches it.
pub(crate) fn black_components(staff: &CleanStaff) -> Vec<Component> {
    Components::get(staff, Kind::Black).to_vec()
}

fn inside(all: &[Component], between: Range<f32>) -> Vec<Component> {
    let inside = |c: &&Component| c.top >= between.start && c.bottom <= between.end;
    all.iter().filter(inside).cloned().collect()
}

fn find(staff: &CleanStaff, kind: Kind) -> Vec<Component> {
    let cover = &staff.cover;
    let limit = match kind {
        Kind::Pale => PALE,
        Kind::Black => BLACK,
        _ => DARK,
    };
    let separate = matches!(kind, Kind::Separate);
    let outside = matches!(kind, Kind::All | Kind::Pale | Kind::Black);
    let known: Vec<usize> = (0..cover.height())
        .filter(|&y| {
            let lines = staff.step_y(5)..staff.step_y(-5);
            cover.known(y) || outside && !lines.contains(&(y as f32))
        })
        .collect();
    // Stretches of all rows, and for each the area it belongs to.
    let mut stretches: Vec<(usize, usize, usize)> = Vec::new();
    let mut parent: Vec<usize> = Vec::new();
    let mut above: Range<usize> = 0..0;
    for (k, &y) in known.iter().enumerate() {
        let start = stretches.len();
        let mut x = 0;
        while x < cover.width() {
            if cover.at(x, y) < limit {
                x += 1;
                continue;
            }
            let from = x;
            while x < cover.width() && cover.at(x, y) >= limit {
                x += 1;
            }
            stretches.push((y, from, x));
            parent.push(parent.len());
        }
        // Across a staff line, slanted strokes move to the side.
        let hidden = if k > 0 { y - known[k - 1] - 1 } else { 0 };
        let slack = 2 * hidden.min(1);
        let thin = |a: (usize, usize, usize)| (a.2 - a.1) as f32 <= 0.35 * staff.spacing;
        for i in start..stretches.len() {
            for j in above.clone() {
                let (a, b) = (stretches[i], stretches[j]);
                let slack = if thin(a) && thin(b) {
                    slack.max(hidden.div_ceil(2))
                } else {
                    slack
                };
                // `b` is the one above.
                let widens = thin(b) && (a.2 - a.1) as f32 > (b.2 - b.1) as f32 + 0.2 * staff.spacing;
                let joined = !(separate && hidden > 0 && widens);
                if joined && a.1 <= b.2 + slack && b.1 <= a.2 + slack {
                    let (a, b) = (root(&parent, i), root(&parent, j));
                    parent[a.max(b)] = a.min(b);
                }
            }
        }
        above = start..stretches.len();
    }
    let mut out: Vec<Option<Component>> = (0..stretches.len()).map(|_| None).collect();
    for (i, &(y, from, to)) in stretches.iter().enumerate() {
        let c = out[root(&parent, i)].get_or_insert(Component {
            rows: Vec::new(),
            left: from as f32,
            right: to as f32,
            top: y as f32,
            bottom: y as f32 + 1.0,
            area: 0.0,
        });
        c.left = c.left.min(from as f32);
        c.right = c.right.max(to as f32);
        c.bottom = c.bottom.max(y as f32 + 1.0);
        c.area += (to - from) as f32;
        c.rows.push((y, from, to));
    }
    out.into_iter().flatten().collect()
}

fn root(parent: &[usize], mut i: usize) -> usize {
    while parent[i] != i {
        i = parent[i];
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::Drawing;

    /// A view without some of the ink must not use what was found with it.
    #[test]
    fn each_view_has_its_own_areas() {
        let mut page = Drawing::staff();
        page.head(400.0, 1, 1.0);
        page.head(800.0, 1, 1.0);
        let view = page.views().remove(0);
        let all = 0.0..view.cover.height() as f32;
        // Only the heads, not the clef area at the edges
        let heads = |view: &CleanStaff| {
            let wide = |c: &Component| (0.8..1.6).contains(&(c.width() / view.spacing));
            components(view, all.clone())
                .into_iter()
                .filter(wide)
                .collect::<Vec<_>>()
        };
        let both = heads(&view);
        assert_eq!(both.len(), 2);
        let first = &both[0];
        let without = view.without(&[[first.left - 2.0, first.top - 2.0, first.right + 2.0, first.bottom + 2.0]]);
        assert_eq!(heads(&without).len(), 1);
        assert_eq!(heads(&view).len(), 2);
        // Those that are not completely between the rows do not count.
        assert!(
            components(&view, first.top + 1.0..first.bottom)
                .iter()
                .all(|c| c.top > first.top)
        );
    }
}

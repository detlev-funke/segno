//! Finds the pages in a photo and cuts them out.
//!
//! The staves are the strongest evidence: a page is a group of staves that share a margin. From there, straight edges are
//! searched outwards on all four sides, where the paper ends or is folded. What has no edge goes on to the border of the
//! image, so that rather too much is taken than too little. In doubt, and for every scan, the whole image is the page.

use crate::binarize::{Binarization, BinaryImage, level};
use crate::faint::turns;
use crate::staff::detect_staves_of_photo;
use image::GrayImage;
use image::imageops::{FilterType, crop_imm, resize, rotate90, rotate270};
use serde::{Deserialize, Serialize};

pub type Point = (f32, f32);

/// Pages that take up more of the image than this are not cut out: there is nothing to gain.
const WHOLE: f32 = 0.8;

/// Where the pages are on an image, in its pixels.
#[derive(Clone, Debug, Default)]
pub struct Sheets {
    /// The corners of up to two pages, as they are read: top left, top right, bottom right, bottom left. Without any,
    /// the image is the page.
    pub pages: Vec<[Point; 4]>,
    pub staves: Vec<Line>,
}

/// The middle line of a staff, or of a part of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub from: Point,
    pub to: Point,
    /// Distance of the staff lines
    pub spacing: f32,
}

impl Line {
    fn length(&self) -> f32 {
        self.to.0 - self.from.0
    }

    fn slope(&self) -> f32 {
        (self.to.1 - self.from.1) / self.length()
    }

    fn y_at(&self, x: f32) -> f32 {
        self.from.1 + (x - self.from.0) * self.slope()
    }

    /// Does the border of the image cut it off?
    fn is_cut_off(&self, width: f32) -> bool {
        [self.from.0, self.to.0]
            .iter()
            .any(|&x| at_border(x, self.spacing, width))
    }

    fn middle(&self) -> Point {
        ((self.from.0 + self.to.0) / 2.0, (self.from.1 + self.to.1) / 2.0)
    }
}

/// Finds the pages of a photo: one, or the two of a double page. An image that is filled by its page has none.
pub fn find_sheets(image: &GrayImage) -> Sheets {
    let level = upright(image);
    let sideways = level.turned.is_some();
    let image = level.turned.as_ref().unwrap_or(image);
    let (width, height) = (image.width() as f32, image.height() as f32);
    let mut pages = pages(image, &level.lines);
    let area: f32 = pages.iter().map(area).sum();
    if pages.len() == 1 && area > WHOLE * width * height {
        pages.clear();
    }
    if sideways && let Some(page) = pages.first() {
        // Staves look the same upside down.
        let (w, h) = natural_size(page);
        let size = (w.round() as u32, h.round() as u32);
        let page = cut::<1>(image.as_raw(), image.width(), page, size);
        let page = GrayImage::from_raw(size.0, size.1, page).expect("same size");
        if turns(&rotate270(&page)) == 3 {
            pages.reverse();
            pages.iter_mut().for_each(|p| p.rotate_left(2));
        }
    }
    if sideways {
        pages = pages.iter().map(|page| page.map(|p| (p.1, width - p.0))).collect();
    }
    Sheets {
        pages,
        staves: level.staves(),
    }
}

/// An image with level staves
struct Level {
    /// The image turned clockwise by a quarter if it needs that
    turned: Option<GrayImage>,
    lines: Vec<Line>,
}

impl Level {
    /// The staves as they are on the image that was not turned
    fn staves(&self) -> Vec<Line> {
        let Some(turned) = &self.turned else {
            return self.lines.clone();
        };
        let back = |p: Point| (p.1, turned.width() as f32 - p.0);
        let line = |l: &Line| Line {
            from: back(l.from),
            to: back(l.to),
            ..*l
        };
        self.lines.iter().map(line).collect()
    }
}

fn upright(image: &GrayImage) -> Level {
    let across = Level {
        lines: lines(image),
        turned: None,
    };
    // The staves of a normal page cover several times its width.
    if total(&across.lines) > 1.2 * image.width() as f32 {
        return across;
    }
    let turned = rotate90(image);
    let up = lines(&turned);
    if total(&up) > 1.5 * total(&across.lines) {
        Level {
            lines: up,
            turned: Some(turned),
        }
    } else {
        across
    }
}

fn lines(image: &GrayImage) -> Vec<Line> {
    let level = level(image, Binarization::Auto);
    let staves = detect_staves_of_photo(&BinaryImage::from_level(&level));
    let line = |s: &crate::staff::Staff| Line {
        from: (s.x0, s.center_y(s.x0)),
        to: (s.x1, s.center_y(s.x1)),
        spacing: s.spacing_at((s.x0 + s.x1) / 2.0),
    };
    joined(staves.iter().map(line).collect())
}

fn total(lines: &[Line]) -> f32 {
    lines.iter().map(Line::length).sum()
}

fn ratio(a: f32, b: f32) -> f32 {
    a.max(b) / a.min(b)
}

/// Joins the parts of staves that were found with gaps.
fn joined(mut lines: Vec<Line>) -> Vec<Line> {
    const MAX_GAP: f32 = 8.0;
    let continues = |a: &Line, b: &Line| {
        let x = (a.to.0 + b.from.0) / 2.0;
        (-a.spacing..MAX_GAP * a.spacing).contains(&(b.from.0 - a.to.0))
            && (a.y_at(x) - b.y_at(x)).abs() < 1.5 * a.spacing
            && ratio(a.spacing, b.spacing) < 1.25
    };
    // Where more staves end than go on, two pages or columns meet.
    let all = lines.clone();
    let is_between_pages = |a: &Line, b: &Line| {
        const MIN_ENDS: usize = 3;
        let (x, y) = ((a.to.0 + b.from.0) / 2.0, (a.to.1 + b.from.1) / 2.0);
        let reach = (b.from.0 - a.to.0) / 2.0 + 2.0 * a.spacing;
        let near = |p: Point| (p.0 - x).abs() < reach + 0.05 * (p.1 - y).abs();
        let count = |is: &dyn Fn(&Line) -> bool| all.iter().filter(|l| is(l)).count();
        let ends = count(&|l| near(l.to)).min(count(&|l| near(l.from)));
        ends >= MIN_ENDS && ends > count(&|l| l.from.0 < x && x < l.to.0 && !near(l.from) && !near(l.to))
    };
    let pair = |all: &[Line]| {
        let mut pairs = (0..all.len()).flat_map(|i| (0..all.len()).map(move |j| (i, j)));
        pairs.find(|&(i, j)| i != j && continues(&all[i], &all[j]) && !is_between_pages(&all[i], &all[j]))
    };
    while let Some((i, j)) = pair(&lines) {
        let b = lines[j];
        let a = &mut lines[i];
        let (la, lb) = (a.length(), b.length());
        a.spacing = (a.spacing * la + b.spacing * lb) / (la + lb);
        a.to = b.to;
        lines.remove(j);
    }
    lines
}

/// The corners of the pages of an image with level staves.
fn pages(image: &GrayImage, lines: &[Line]) -> Vec<[Point; 4]> {
    let width = image.width() as f32;
    let groups = groups(lines, width);
    let Some(main) = groups.first() else {
        return Vec::new();
    };
    let papers = Papers::new(image, median(main.iter().map(|l| l.spacing)));
    let others: Vec<Line> = groups[1..].iter().flatten().copied().collect();
    for partner in &groups[1..] {
        if !are_neighbors(main, partner, width) {
            continue;
        }
        let (left, right) = if main[0].from.0 < partner[0].from.0 {
            (main, partner)
        } else {
            (partner, main)
        };
        let far = |own: &[Line]| -> Vec<Line> { lines.iter().filter(|l| !own.contains(l)).copied().collect() };
        let pages = [
            page(&papers, left, &far(left), right),
            page(&papers, right, &far(right), left),
        ];
        // Two columns of a single page are taller than wide.
        let (a, b) = (natural_size(&pages[0]), natural_size(&pages[1]));
        if a.0 + b.0 > 1.1 * a.1.max(b.1) {
            return pages.to_vec();
        }
    }
    vec![page(&papers, main, &others, &[])]
}

/// Staves that share a margin, the longest ones first.
fn groups(lines: &[Line], width: f32) -> Vec<Vec<Line>> {
    let mut left = lines.to_vec();
    let mut groups = Vec::new();
    while let Some(first) = left.pop() {
        let mut group = vec![first];
        let mut next = 0;
        while let Some(a) = group.get(next).copied() {
            let (own, others): (Vec<Line>, Vec<Line>) = left.into_iter().partition(|b| share_margin(&a, b, width));
            group.extend(own);
            left = others;
            next += 1;
        }
        groups.push(group);
    }
    groups.sort_by(|a, b| total(b).total_cmp(&total(a)));
    groups
}

/// Is this end of a staff at the border of the image?
fn at_border(x: f32, spacing: f32, width: f32) -> bool {
    x < spacing || x > width - spacing
}

/// Do two staves begin or end below each other? What is cut off by the border of the image has no end.
fn share_margin(a: &Line, b: &Line, width: f32) -> bool {
    const MAX_DISTANCE: f32 = 100.0;
    const MAX_TURN: f32 = 0.12;
    let s = a.spacing.max(b.spacing);
    let length = a.length().max(b.length());
    let distance = (a.middle().1 - b.middle().1).abs();
    let reach = 0.05 * length + (0.12 * distance).min(0.05 * length);
    let same = |p: f32, q: f32| at_border(p, s, width) == at_border(q, s, width) && (p - q).abs() < reach;
    distance < MAX_DISTANCE * s
        && ratio(a.spacing, b.spacing) < 2.0
        && (a.slope() - b.slope()).abs() < MAX_TURN
        && (same(a.from.0, b.from.0) || same(a.to.0, b.to.0))
}

/// Can these be the staves of the two halves of a double page? Those of a page that is cut off are not.
fn are_neighbors(a: &[Line], b: &[Line], width: f32) -> bool {
    let range = |g: &[Line], f: fn(&Line) -> [f32; 2]| {
        let all = g.iter().flat_map(f);
        all.fold((f32::MAX, f32::MIN), |r, v| (r.0.min(v), r.1.max(v)))
    };
    let (ax, bx) = (range(a, |l| [l.from.0, l.to.0]), range(b, |l| [l.from.0, l.to.0]));
    let (ay, by) = (range(a, |l| [l.from.1, l.to.1]), range(b, |l| [l.from.1, l.to.1]));
    let mean = |g: &[Line]| total(g) / g.len() as f32;
    (ax.1 < bx.0 || bx.1 < ax.0)
        && ay.1.min(by.1) - ay.0.max(by.0) > 0.4 * (ay.1 - ay.0).min(by.1 - by.0)
        && by.1 - by.0 > 0.3 * (ay.1 - ay.0)
        && ratio(mean(a), mean(b)) < 1.7
        && ratio(median(a.iter().map(|l| l.spacing)), median(b.iter().map(|l| l.spacing))) < 1.5
        && 2 * b.iter().filter(|l| l.is_cut_off(width)).count() < b.len()
}

fn median(values: impl Iterator<Item = f32>) -> f32 {
    let mut all: Vec<f32> = values.collect();
    all.sort_by(f32::total_cmp);
    all.get(all.len() / 2).copied().unwrap_or(0.0)
}

type Side = (Point, Point);

/// What the staves of a page cover, as lines from left to right and from top to bottom. No staff is outside.
struct Hull {
    top: Side,
    bottom: Side,
    left: Side,
    right: Side,
}

impl Hull {
    fn new(group: &[Line]) -> Self {
        /// Above and below the middle line, in staff spacings
        const HALF: f32 = 2.0;
        let by_height = |a: &&Line, b: &&Line| a.middle().1.total_cmp(&b.middle().1);
        let high = group.iter().min_by(by_height).expect("not empty");
        let low = group.iter().max_by(by_height).expect("not empty");
        let margin = |ends: Vec<Point>, sign: f32| {
            let slope = margin_slope(&ends);
            let x = ends.iter().map(|p| sign * (p.0 - slope * p.1)).fold(f32::MIN, f32::max) * sign;
            move |y: f32| (x + slope * y, y)
        };
        let left = margin(group.iter().map(|l| l.from).collect(), -1.0);
        let right = margin(group.iter().map(|l| l.to).collect(), 1.0);
        let crossing = |margin: &dyn Fn(f32) -> Point, line: &Line, dy: f32| {
            let mut p = margin(line.middle().1);
            for _ in 0..3 {
                p = margin(line.y_at(p.0) + dy * line.spacing);
            }
            p
        };
        let (a, b) = (crossing(&left, high, -HALF), crossing(&right, high, -HALF));
        let (c, d) = (crossing(&left, low, HALF), crossing(&right, low, HALF));
        Self {
            top: (a, b),
            bottom: (c, d),
            left: (a, c),
            right: (b, d),
        }
    }
}

/// How much x changes with y along most of the ends of the staves.
fn margin_slope(ends: &[Point]) -> f32 {
    const MAX_SLOPE: f32 = 0.2;
    let height = |f: fn(f32, f32) -> f32| ends.iter().map(|p| p.1).reduce(f).unwrap_or(0.0);
    let far = 0.3 * (height(f32::max) - height(f32::min)).max(1.0);
    let pairs = (0..ends.len()).flat_map(|i| (0..i).map(move |j| (ends[i], ends[j])));
    let slopes = pairs.filter(|(a, b)| (a.1 - b.1).abs() > far);
    median(slopes.map(|(a, b)| (a.0 - b.0) / (a.1 - b.1))).clamp(-MAX_SLOPE, MAX_SLOPE)
}

/// The corners of the page with these staves. `others`: staves that do not belong to it, `partner`: those of them that
/// are on the other half of the double page.
fn page(papers: &Papers, group: &[Line], others: &[Line], partner: &[Line]) -> [Point; 4] {
    let hull = Hull::new(group);
    let s = median(group.iter().map(|l| l.spacing));
    let (width, height) = papers.size;
    let end = |side: Side, sign: f32, start: fn(&Line) -> Point, can_be_fold: bool| {
        let paper = Outside::new(&papers.clean, side, sign);
        // Staves beyond this side
        let first = |lines: &mut dyn Iterator<Item = &Line>| {
            let all = lines.filter_map(|l| paper.distance(start(l)));
            all.fold(f32::MAX, f32::min)
        };
        let next = Beyond {
            staff: first(&mut others.iter()),
            cut_off: first(&mut others.iter().filter(|l| l.is_cut_off(width))),
            partner: first(&mut partner.iter()),
        };
        let edge = paper.paper_end(s);
        let edge_at = edge.map_or(f32::MAX, |e| paper.reach(&e));
        if can_be_fold && let Some(fold) = Outside::new(&papers.ink, side, sign).fold(&paper, s, &next, edge_at) {
            return paper.line(&fold);
        }
        match edge {
            // The other page may reach up to the edge.
            Some(edge) if edge_at < next.cut_off + 6.0 * s => paper.line(&edge),
            _ if next.cut_off < f32::MAX => paper.line(&paper.straight(next.cut_off / 2.0)),
            _ => paper.border(width, height),
        }
    };
    let below = |l: &Line| (l.middle().0, l.middle().1 + 2.0 * l.spacing);
    let above = |l: &Line| (l.middle().0, l.middle().1 - 2.0 * l.spacing);
    let top = end(hull.top, 1.0, below, false);
    let bottom = end(hull.bottom, -1.0, above, false);
    let left = end(hull.left, -1.0, |l| l.to, true);
    let right = end(hull.right, 1.0, |l| l.from, true);
    let corners = [(top, left), (top, right), (bottom, right), (bottom, left)].map(|(a, b)| crossing(a, b));
    corners.map(|p| (p.0.clamp(0.0, width), p.1.clamp(0.0, height)))
}

/// How far away the next staves are on one side of a page: any at all, those that the border of the image cuts off, and those
/// of the other half of a double page.
struct Beyond {
    staff: f32,
    cut_off: f32,
    partner: f32,
}

fn crossing(a: Side, b: Side) -> Point {
    let (d, e) = ((a.1.0 - a.0.0, a.1.1 - a.0.1), (b.1.0 - b.0.0, b.1.1 - b.0.1));
    let t = ((b.0.0 - a.0.0) * e.1 - (b.0.1 - a.0.1) * e.0) / (d.0 * e.1 - d.1 * e.0);
    (a.0.0 + t * d.0, a.0.1 + t * d.1)
}

/// The image, reduced to a fixed staff spacing.
struct Papers {
    ink: Map,
    /// Without thin dark things such as notes
    clean: Map,
    size: (f32, f32),
}

impl Papers {
    fn new(image: &GrayImage, spacing: f32) -> Self {
        /// Staff spacing in the reduced image
        const SPACING: f32 = 3.0;
        let scale = (SPACING / spacing).min(1.0);
        let small = |v: u32| ((v as f32 * scale).round() as u32).max(1);
        let ink = resize(image, small(image.width()), small(image.height()), FilterType::Triangle);
        let ink = Map {
            width: ink.width() as usize,
            scale,
            values: ink.into_raw(),
        };
        Self {
            clean: ink.without_ink((0.8 * spacing * scale).ceil() as usize),
            ink,
            size: (image.width() as f32, image.height() as f32),
        }
    }
}

struct Map {
    width: usize,
    /// Of its size to that of the image
    scale: f32,
    values: Vec<u8>,
}

impl Map {
    fn at(&self, p: Point) -> Option<f32> {
        let (x, y) = ((p.0 * self.scale).floor(), (p.1 * self.scale).floor());
        let inside = x >= 0.0 && y >= 0.0 && x < self.width as f32;
        let value = inside.then(|| self.values.get(y as usize * self.width + x as usize))??;
        Some(f32::from(*value))
    }

    /// Everything dark that is not wider than twice `reach` gets as bright as what is around it.
    fn without_ink(&self, reach: usize) -> Self {
        let bright = filter(&self.values, self.width, reach, u8::max);
        Self {
            values: filter(&bright, self.width, reach, u8::min),
            ..*self
        }
    }
}

/// Brightest or darkest value of a square around each pixel.
fn filter(values: &[u8], width: usize, reach: usize, pick: fn(u8, u8) -> u8) -> Vec<u8> {
    let height = values.len() / width;
    let best = |all: &mut dyn Iterator<Item = u8>| all.reduce(pick).expect("not empty");
    let mut across = Vec::with_capacity(values.len());
    for row in values.chunks(width) {
        across.extend((0..width).map(|x| {
            let near = &row[x.saturating_sub(reach)..(x + reach + 1).min(width)];
            best(&mut near.iter().copied())
        }));
    }
    let at = |i: usize| {
        let (x, y) = (i % width, i / width);
        let rows = y.saturating_sub(reach)..(y + reach + 1).min(height);
        best(&mut rows.map(|y| across[y * width + x]))
    };
    (0..values.len()).map(at).collect()
}

/// What is outside of one side of the staves: brightness along rays that lead away from it.
struct Outside {
    side: Side,
    /// Unit vector
    out: Point,
    /// Distance of two values on a ray
    step: f32,
    rays: Vec<Vec<f32>>,
}

/// A straight edge outside of a side of the staves: its distance at both ends of that side, counted in steps.
#[derive(Clone, Copy, Debug)]
struct Edge {
    at: (f32, f32),
    /// 0 to 1: how much of it is there, and how clearly
    score: f32,
}

const RAYS: usize = 48;

impl Outside {
    /// `sign`: 1 if the outside is to the left when going from the first point of the side to the second one, -1 if not
    fn new(map: &Map, side: Side, sign: f32) -> Self {
        let along = (side.1.0 - side.0.0, side.1.1 - side.0.1);
        let length = along.0.hypot(along.1);
        let out = (sign * along.1 / length, -sign * along.0 / length);
        let step = 1.0 / map.scale;
        let ray = |i: usize| {
            let u = (i as f32 + 0.5) / RAYS as f32;
            let start = (side.0.0 + u * along.0, side.0.1 + u * along.1);
            let points = (0..).map(|t| t as f32 * step);
            points
                .map_while(|t| map.at((start.0 + t * out.0, start.1 + t * out.1)))
                .collect()
        };
        let rays = (0..RAYS).map(ray).collect();
        Self { side, out, step, rays }
    }

    /// Where the paper is folded, between this page and the next one or a part of it. `clean`: the same without ink, `edge`: distance of the end of the paper
    fn fold(&self, clean: &Self, spacing: f32, next: &Beyond, edge: f32) -> Option<Edge> {
        /// Braces, brackets and the names of the voices are not the fold.
        const MIN_DISTANCE: f32 = 4.5;
        const CLEAR: f32 = 0.6;
        /// Enough where a fold has to be
        const WEAK: f32 = 0.45;
        const FAINT: f32 = 0.3;
        let from = MIN_DISTANCE * spacing;
        let best = |all: Vec<Edge>| all.into_iter().max_by(|a, b| a.score.total_cmp(&b.score));
        if next.partner < edge.min(f32::MAX) {
            let margin = from.min(0.3 * next.partner);
            let found = best(self.folds(clean, FAINT, margin, next.partner - margin));
            return Some(found.unwrap_or_else(|| self.straight(next.partner / 2.0)));
        }
        let page = self.next_page(from).min(next.cut_off);
        let found = if page < f32::MAX {
            best(self.folds(clean, WEAK, from, page.min(edge)))
        } else {
            self.folds(clean, CLEAR, from, edge).into_iter().next()
        };
        // A line between two columns of the same page is no fold.
        found.filter(|fold| next.staff == next.cut_off || next.staff < self.reach(fold))
    }

    /// The first edge behind which it is darker. Shadows on the paper have less straight ones, and lie shortly before it.
    fn paper_end(&self, spacing: f32) -> Option<Edge> {
        const NEAR: f32 = 10.0;
        const CLEARLY: f32 = 0.3;
        let edges = self.edges();
        let first = *edges.first()?;
        let is_better =
            |e: &&Edge| e.score > first.score + CLEARLY && self.reach(e) - self.reach(&first) < NEAR * spacing;
        Some(edges.iter().find(is_better).copied().unwrap_or(first))
    }

    /// Edges behind which it is darker, from the inside out
    fn edges(&self) -> Vec<Edge> {
        const WINDOW: usize = 5;
        const MIN_SCORE: f32 = 0.5;
        /// Of the logarithms of the brightness
        const CLEAR: f32 = 0.25;
        let strength = |ray: &Vec<f32>| -> Vec<f32> {
            let mean = |values: &[f32]| values.iter().sum::<f32>() / values.len() as f32 + 8.0;
            let at = |t: usize| {
                if t < 2 || t + 2 >= ray.len() {
                    return 0.0;
                }
                let inside = mean(&ray[t.saturating_sub(WINDOW)..t]);
                let outside = mean(&ray[t + 1..(t + 1 + WINDOW).min(ray.len())]);
                (inside / outside).ln() / CLEAR
            };
            (0..ray.len()).map(at).collect()
        };
        self.search(
            &self.rays.iter().map(strength).collect::<Vec<_>>(),
            MIN_SCORE,
            0.0,
            f32::MAX,
        )
    }

    /// Lines with paper on both sides that are a bit darker, or where the shade of the paper changes.
    fn folds(&self, clean: &Self, min: f32, from: f32, to: f32) -> Vec<Edge> {
        const CLEAR: f32 = 0.08;
        let strength = |(ray, clean): (&Vec<f32>, &Vec<f32>)| -> Vec<f32> {
            let at = |t: usize| {
                if t < 5 || t + 5 >= ray.len() {
                    return 0.0;
                }
                let mean = |values: &[f32]| values.iter().sum::<f32>() / values.len() as f32 + 8.0;
                let sides = |ray: &[f32]| (mean(&ray[t - 4..t - 1]), mean(&ray[t + 2..t + 5]));
                let (a, b) = sides(ray);
                let valley = (a.min(b) / (ray[t] + 8.0)).ln();
                let (a, b) = sides(clean);
                valley.max((a / b).ln().abs()) / CLEAR
            };
            (0..ray.len()).map(at).collect()
        };
        let all = self.search(
            &self.rays.iter().zip(&clean.rays).map(strength).collect::<Vec<_>>(),
            min,
            from,
            to,
        );
        all.into_iter().filter(|e| self.inked(e) < 0.12).collect()
    }

    /// How much of a line is in ink
    fn inked(&self, edge: &Edge) -> f32 {
        const DARK: f32 = 0.3;
        let is_dark = |(i, ray): &(usize, &Vec<f32>)| {
            let t = edge.at(*i);
            if t < 5.0 || t as usize + 5 >= ray.len() {
                return false;
            }
            let t = t as usize;
            let c = ray[t - 1..t + 2].iter().copied().fold(f32::MAX, f32::min) + 8.0;
            (ray[t - 4].min(ray[t + 4]) + 8.0).ln() - c.ln() > DARK
        };
        self.rays.iter().enumerate().filter(is_dark).count() as f32 / RAYS as f32
    }

    /// Where the brackets or barlines of another page begin, whose staves may be too short to be found
    fn next_page(&self, from: f32) -> f32 {
        const MIN_INK: f32 = 0.35;
        let longest = self.rays.iter().map(Vec::len).max().unwrap_or(0);
        let first = (from / self.step) as usize;
        let found = (first..longest).find(|&t| {
            (-8..=8).any(|d| {
                self.inked(&Edge {
                    at: (t as f32 - d as f32 / 2.0, t as f32 + d as f32 / 2.0),
                    score: 0.0,
                }) > MIN_INK
            })
        });
        found.map_or(f32::MAX, |t| t as f32 * self.step)
    }

    /// Straight lines with a high strength, sorted by their distance, which is between `from` and `to`. More than 1
    /// counts as 1, so that a few clear places are not enough.
    fn search(&self, strength: &[Vec<f32>], min: f32, from: f32, to: f32) -> Vec<Edge> {
        /// Paper is never quite flat.
        const TOLERANCE: usize = 2;
        const MAX_TILT: f32 = 0.12;
        /// Shorter distance between two different edges
        const NEAR: usize = 6;
        let length = (self.side.1.0 - self.side.0.0).hypot(self.side.1.1 - self.side.0.1) / self.step;
        let tilt = (MAX_TILT * length) as i32;
        // The best value around each place
        let best = |s: &[f32], t: usize| {
            let near = &s[t.saturating_sub(TOLERANCE)..(t + TOLERANCE + 1).min(s.len())];
            near.iter().copied().fold(0.0, f32::max).min(1.0)
        };
        let wide: Vec<Vec<f32>> = strength
            .iter()
            .map(|s| (0..s.len()).map(|t| best(s, t)).collect())
            .collect();
        let score = |edge: &Edge| {
            let (mut rays, mut sum) = (0, 0.0);
            for (i, values) in wide.iter().enumerate() {
                let t = edge.at(i);
                // Outside of the image, nothing speaks for it or against it.
                if t >= 0.0 && t as usize + 2 < values.len() {
                    rays += 1;
                    sum += values[t as usize];
                }
            }
            if rays < RAYS / 3 { 0.0 } else { sum / rays as f32 }
        };
        let longest = self.rays.iter().map(Vec::len).max().unwrap_or(0);
        let best: Vec<Edge> = (0..longest)
            .map(|middle| {
                let tilted = (-tilt..=tilt).map(|d| {
                    let (m, d) = (middle as f32, d as f32 / 2.0);
                    let edge = Edge {
                        at: (m - d, m + d),
                        score: 0.0,
                    };
                    Edge {
                        score: score(&edge),
                        ..edge
                    }
                });
                tilted.max_by(|a, b| a.score.total_cmp(&b.score)).expect("not empty")
            })
            .collect();
        let is_peak = |i: usize| {
            let near = i.saturating_sub(NEAR)..(i + NEAR + 1).min(best.len());
            near.into_iter()
                .all(|j| best[j].score < best[i].score || j >= i && best[j].score <= best[i].score)
        };
        let within = |i: &usize| (from..to).contains(&(*i as f32 * self.step));
        let peaks = (0..best.len())
            .filter(within)
            .filter(|&i| best[i].score > min && is_peak(i));
        // Next to a clear edge, many lines are equally good. The right one is where the strength itself is highest.
        let exact = |edge: Edge| {
            const REACH: i32 = 2 * NEAR as i32;
            const SAME: f32 = 0.02;
            const MOST: f32 = 4.0;
            let around = (-REACH..=REACH).flat_map(|a| (-REACH..=REACH).map(move |b| (a, b)));
            let lines = around.map(|(a, b)| Edge {
                at: (edge.at.0 + a as f32 / 2.0, edge.at.1 + b as f32 / 2.0),
                ..edge
            });
            let sum = |line: &Edge| -> f32 {
                let values = strength.iter().enumerate();
                let at = |(i, values): (usize, &Vec<f32>)| values.get(line.at(i).round().max(0.0) as usize).copied();
                values.filter_map(at).map(|v| v.clamp(-MOST, MOST)).sum()
            };
            let good = lines.filter(|line| score(line) >= edge.score - SAME);
            good.max_by(|a, b| sum(a).total_cmp(&sum(b))).unwrap_or(edge)
        };
        peaks.map(|i| exact(best[i])).collect()
    }

    fn line(&self, edge: &Edge) -> Side {
        let moved = |p: Point, t: f32| (p.0 + t * self.step * self.out.0, p.1 + t * self.step * self.out.1);
        (moved(self.side.0, edge.at.0), moved(self.side.1, edge.at.1))
    }

    /// Distance of the middle of an edge, in pixels of the image
    fn reach(&self, edge: &Edge) -> f32 {
        (edge.at.0 + edge.at.1) / 2.0 * self.step
    }

    fn straight(&self, distance: f32) -> Edge {
        let t = distance / self.step;
        Edge { at: (t, t), score: 0.0 }
    }

    /// How far a point is outside, if it is and lies beside this side.
    fn distance(&self, p: Point) -> Option<f32> {
        let along = (self.side.1.0 - self.side.0.0, self.side.1.1 - self.side.0.1);
        let d = (p.0 - self.side.0.0, p.1 - self.side.0.1);
        let u = (d.0 * along.0 + d.1 * along.1) / (along.0 * along.0 + along.1 * along.1);
        let t = d.0 * self.out.0 + d.1 * self.out.1;
        (t > 0.0 && (-0.1..1.1).contains(&u)).then_some(t)
    }

    /// The border of the image that is on this side.
    fn border(&self, width: f32, height: f32) -> Side {
        if self.out.0.abs() > self.out.1.abs() {
            let x = if self.out.0 > 0.0 { width } else { 0.0 };
            ((x, 0.0), (x, height))
        } else {
            let y = if self.out.1 > 0.0 { height } else { 0.0 };
            ((0.0, y), (width, y))
        }
    }
}

impl Edge {
    fn at(&self, ray: usize) -> f32 {
        self.at.0 + (self.at.1 - self.at.0) * (ray as f32 + 0.5) / RAYS as f32
    }
}

/// Longer sides are made smaller.
const MAX_SIDE: f32 = 3500.0;
/// The staff spacing in pixels that is read best.
const GOOD_SPACING: f32 = 13.0;
/// Up to this one, an image stays as it is.
const MAX_SPACING: f32 = 15.0;
/// Enough for the small staves of a page with staves of two sizes
const SMALL_SPACING: f32 = 12.0;

/// How a page gets from the original image to the one that is read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cut {
    /// Corners in the original, if the page is only a part of it.
    pub page: Option<[Point; 4]>,
    /// Left, top, width and height of the part of the original that is needed,
    pub region: [u32; 4],
    /// the size to which it is made smaller,
    pub drawn: (u32, u32),
    /// and the corners there.
    pub corners: [Point; 4],
    /// Size of the page that is read. That of the whole image is `drawn`.
    pub size: (u32, u32),
}

impl Cut {
    /// `page`: corners in the original, or the whole image. `original`: its size. The `staves` were found on an image of
    /// the size `searched`. Nothing is ever enlarged.
    pub fn new(page: Option<[Point; 4]>, original: (u32, u32), staves: &[Line], searched: (u32, u32)) -> Self {
        let (width, height) = (original.0 as f32, original.1 as f32);
        let zoom = width / searched.0 as f32;
        let whole = [(0.0, 0.0), (width, 0.0), (width, height), (0.0, height)];
        let corners = page.unwrap_or(whole);
        let inside = |l: &&Line| {
            let (x, y) = l.middle();
            contains(&corners, (x * zoom, y * zoom))
        };
        let staves: Vec<Line> = staves.iter().filter(inside).copied().collect();
        let (w, h) = natural_size(&corners);
        let most = if page.is_some() { GOOD_SPACING } else { MAX_SPACING };
        let mut scale = (f64::from(MAX_SIDE) / f64::from(w.max(h))).min(1.0);
        if let Some((spacing, good)) = spacing(&staves)
            && spacing * zoom * scale as f32 > most
        {
            scale = f64::from(good / (spacing * zoom));
        }
        let small = |v: f64| ((v * scale).round() as u32).max(1);
        if page.is_none() {
            let drawn = (small(f64::from(original.0)), small(f64::from(original.1)));
            let corners = whole.map(|p| (p.0 * drawn.0 as f32 / width, p.1 * drawn.1 as f32 / height));
            return Self {
                page,
                region: [0, 0, original.0, original.1],
                drawn,
                corners,
                size: drawn,
            };
        }
        // A bit more than the page, for soft edges
        let margin = 3.0 / scale as f32;
        let range = |get: fn(&Point) -> f32, end: u32| {
            let low = corners.iter().map(get).fold(f32::MAX, f32::min) - margin;
            let high = corners.iter().map(get).fold(f32::MIN, f32::max) + margin;
            let low = (low.max(0.0) as u32).min(end - 1);
            (low, (high.ceil().max(0.0) as u32).clamp(low + 1, end) - low)
        };
        let ((x, w0), (y, h0)) = (range(|p| p.0, original.0), range(|p| p.1, original.1));
        let drawn = (small(f64::from(w0)), small(f64::from(h0)));
        let (kx, ky) = (drawn.0 as f32 / w0 as f32, drawn.1 as f32 / h0 as f32);
        Self {
            page,
            region: [x, y, w0, h0],
            drawn,
            corners: corners.map(|p| ((p.0 - x as f32) * kx, (p.1 - y as f32) * ky)),
            size: (small(f64::from(w)), small(f64::from(h))),
        }
    }

    /// Takes the page out of the original.
    pub fn apply(&self, original: &GrayImage) -> GrayImage {
        let [x, y, width, height] = self.region;
        let shrunk = |image: &GrayImage| {
            if image.dimensions() == self.drawn {
                image.clone()
            } else {
                resize(image, self.drawn.0, self.drawn.1, FilterType::Triangle)
            }
        };
        if self.page.is_none() {
            return shrunk(original);
        }
        let part = shrunk(&crop_imm(original, x, y, width, height).to_image());
        let page = cut::<1>(part.as_raw(), part.width(), &self.corners, self.size);
        GrayImage::from_raw(self.size.0, self.size.1, page).expect("same size")
    }
}

/// The pages of an image as they are read, not larger than needed. `search` is `false` if the image is a single page.
pub fn cut_pages(original: &GrayImage, search: bool) -> Vec<GrayImage> {
    let (sheets, searched) = {
        let limited = Cut::new(None, original.dimensions(), &[], original.dimensions());
        let image = limited.apply(original);
        let sheets = if search {
            find_sheets(&image)
        } else {
            Sheets::whole(&image)
        };
        (sheets, image.dimensions())
    };
    sheets
        .cuts(original.dimensions(), searched)
        .iter()
        .map(|c| c.apply(original))
        .collect()
}

impl Sheets {
    /// Only searches the staves, for an image whose pages are known.
    pub fn whole(image: &GrayImage) -> Self {
        Self {
            staves: upright(image).staves(),
            pages: Vec::new(),
        }
    }

    /// How to cut the pages out of the original if this was found on an image of the size `searched`.
    pub fn cuts(&self, original: (u32, u32), searched: (u32, u32)) -> Vec<Cut> {
        if self.pages.is_empty() {
            return vec![Cut::new(None, original, &self.staves, searched)];
        }
        let zoom = original.0 as f32 / searched.0 as f32;
        let page = |p: &[Point; 4]| {
            Cut::new(
                Some(p.map(|p| (p.0 * zoom, p.1 * zoom))),
                original,
                &self.staves,
                searched,
            )
        };
        self.pages.iter().map(page).collect()
    }
}

/// The staff spacing that the size of a page depends on, and what it should be. On a page with staves of two sizes, these are
/// the smaller ones.
fn spacing(staves: &[Line]) -> Option<(f32, f32)> {
    const TWO_SIZES: f32 = 1.25;
    let mut all: Vec<(f32, f32)> = staves
        .iter()
        .map(|l| (l.spacing, (l.to.0 - l.from.0).hypot(l.to.1 - l.from.1)))
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Long staves count more than short pieces.
    let share = |all: &[(f32, f32)], share: f32| {
        let mut left = share * all.iter().map(|s| s.1).sum::<f32>();
        all.iter()
            .find(|s| {
                left -= s.1;
                left <= 0.0
            })
            .map(|s| s.0)
    };
    let (small, large) = (share(&all, 0.2)?, share(&all, 0.8)?);
    if large < TWO_SIZES * small {
        return Some((share(&all, 0.5)?, GOOD_SPACING));
    }
    all.retain(|s| s.0 < (small * large).sqrt());
    Some((share(&all, 0.5)?, SMALL_SPACING))
}

/// Is a point within the corners, no matter which of them is the first?
fn contains(corners: &[Point; 4], p: Point) -> bool {
    let side = |i: usize| {
        let (a, b) = (corners[i], corners[(i + 1) % 4]);
        (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
    };
    (0..4).all(|i| side(i) >= 0.0) || (0..4).all(|i| side(i) <= 0.0)
}

fn area(corners: &[Point; 4]) -> f32 {
    let term = |i: usize| {
        let (a, b) = (corners[i], corners[(i + 1) % 4]);
        a.0 * b.1 - b.0 * a.1
    };
    (0..4).map(term).sum::<f32>().abs() / 2.0
}

/// Width and height of a page without losing pixels.
pub fn natural_size(corners: &[Point; 4]) -> (f32, f32) {
    let side = |a: usize, b: usize| (corners[a].0 - corners[b].0).hypot(corners[a].1 - corners[b].1);
    ((side(0, 1) + side(3, 2)) / 2.0, (side(0, 3) + side(1, 2)) / 2.0)
}

/// Cuts a page out of an image and straightens it. `pixels` has `N` values for each pixel, `width` pixels in a row.
/// What is outside of the image gets the color of its border.
pub fn cut<const N: usize>(pixels: &[u8], width: u32, corners: &[Point; 4], size: (u32, u32)) -> Vec<u8> {
    let height = pixels.len() / N / width as usize;
    let last = (width as i32 - 1, height as i32 - 1);
    let place = homography(corners);
    let mut page = Vec::with_capacity(size.0 as usize * size.1 as usize * N);
    for y in 0..size.1 {
        for x in 0..size.0 {
            let (u, v) = ((x as f32 + 0.5) / size.0 as f32, (y as f32 + 0.5) / size.1 as f32);
            let (px, py) = place(u, v);
            let (px, py) = (px - 0.5, py - 0.5);
            let (left, top) = (px.floor(), py.floor());
            let (wx, wy) = (cubic(px - left), cubic(py - top));
            let columns: [usize; 4] =
                std::array::from_fn(|i| (left as i32 - 1 + i as i32).clamp(0, last.0) as usize * N);
            let mut sum = [0.0; N];
            for (j, &wy) in wy.iter().enumerate() {
                let row = (top as i32 - 1 + j as i32).clamp(0, last.1) as usize * width as usize * N;
                for (&column, &wx) in columns.iter().zip(&wx) {
                    let pixel = &pixels[row + column..row + column + N];
                    for (s, &v) in sum.iter_mut().zip(pixel) {
                        *s += wx * wy * f32::from(v);
                    }
                }
            }
            page.extend(sum.map(|v| (v + 0.5) as u8));
        }
    }
    page
}

/// Weights of four neighboring pixels at a place between the second and the third (Catmull-Rom).
fn cubic(t: f32) -> [f32; 4] {
    [
        ((2.0 - t) * t - 1.0) * t / 2.0,
        ((3.0 * t - 5.0) * t * t + 2.0) / 2.0,
        ((4.0 - 3.0 * t) * t + 1.0) * t / 2.0,
        (t - 1.0) * t * t / 2.0,
    ]
}

/// Maps the unit square to four corners, as a camera would.
fn homography(c: &[Point; 4]) -> impl Fn(f32, f32) -> Point {
    let (dx1, dx2, sx) = (c[1].0 - c[2].0, c[3].0 - c[2].0, c[0].0 - c[1].0 + c[2].0 - c[3].0);
    let (dy1, dy2, sy) = (c[1].1 - c[2].1, c[3].1 - c[2].1, c[0].1 - c[1].1 + c[2].1 - c[3].1);
    let d = dx1 * dy2 - dx2 * dy1;
    let (g, h) = ((sx * dy2 - dx2 * sy) / d, (dx1 * sy - sx * dy1) / d);
    let (a, b) = (c[1].0 - c[0].0 + g * c[1].0, c[3].0 - c[0].0 + h * c[3].0);
    let (e, f) = (c[1].1 - c[0].1 + g * c[1].1, c[3].1 - c[0].1 + h * c[3].1);
    let (x, y) = c[0];
    move |u, v| {
        let w = g * u + h * v + 1.0;
        ((a * u + b * v + x) / w, (e * u + f * v + y) / w)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Luma;

    /// Left, top, right, bottom
    type Rect = [u32; 4];

    /// A drawn photo: sheets of paper with staves on a table
    struct Photo(GrayImage);

    const TABLE: u8 = 90;
    const PAPER: u8 = 200;
    /// Staff spacing
    const S: u32 = 10;

    impl Photo {
        fn new(width: u32, height: u32) -> Self {
            Self(GrayImage::from_pixel(width, height, Luma([TABLE])))
        }

        fn fill(mut self, [left, top, right, bottom]: Rect, shade: u8) -> Self {
            for y in top..bottom.min(self.0.height()) {
                for x in left..right.min(self.0.width()) {
                    self.0.put_pixel(x, y, Luma([shade]));
                }
            }
            self
        }

        fn paper(self, rect: Rect) -> Self {
            self.fill(rect, PAPER)
        }

        /// Something from `top` to `bottom` whose sides are at an angle or bent
        fn between(mut self, [top, bottom]: [u32; 2], left: fn(f32) -> f32, right: fn(f32) -> f32, shade: u8) -> Self {
            for y in top..bottom {
                let v = (y - top) as f32 / (bottom - top) as f32;
                self = self.fill([left(v).max(0.0) as u32, y, right(v) as u32, y + 1], shade);
            }
            self
        }

        /// A staff with barlines, whose first line is at `top`
        fn staff(mut self, left: u32, right: u32, top: u32, s: u32) -> Self {
            for line in 0..5 {
                self = self.fill([left, top + line * s, right, top + line * s + 2], 40);
            }
            for x in (left..right).step_by(20 * s as usize).chain([right - 2]) {
                self = self.fill([x, top, x + 2, top + 4 * s], 40);
            }
            self
        }

        /// Staves of the usual distance
        fn staves(mut self, left: u32, right: u32, top: u32, count: u32) -> Self {
            for i in 0..count {
                self = self.staff(left, right, top + 12 * S * i, S);
            }
            self
        }
    }

    fn corners([left, top, right, bottom]: Rect) -> [Point; 4] {
        [(left, top), (right, top), (right, bottom), (left, bottom)].map(|(x, y)| (x as f32, y as f32))
    }

    fn assert_near(found: &[[Point; 4]], wanted: &[[Point; 4]]) {
        const REACH: f32 = 14.0;
        assert_eq!(found.len(), wanted.len(), "{found:?}");
        for (f, w) in found.iter().flatten().zip(wanted.iter().flatten()) {
            assert!((f.0 - w.0).hypot(f.1 - w.1) < REACH, "{found:?} instead of {wanted:?}");
        }
    }

    fn assert_pages(photo: &Photo, wanted: &[Rect]) {
        let wanted: Vec<_> = wanted.iter().map(|&r| corners(r)).collect();
        assert_near(&find_sheets(&photo.0).pages, &wanted);
    }

    #[test]
    fn a_page_on_a_table() {
        let photo = Photo::new(1400, 1800).paper([200, 300, 1200, 1500]);
        assert_pages(&photo.staves(300, 1100, 500, 6), &[[200, 300, 1200, 1500]]);
    }

    #[test]
    fn the_sides_of_the_page_can_have_any_angle() {
        let page = Photo::new(1000, 1300)
            .paper([0, 0, 1000, 1300])
            .staves(100, 900, 200, 7);
        let wanted = [(260.0, 330.0), (1180.0, 280.0), (1260.0, 1600.0), (190.0, 1560.0)];
        // The place on the page for each pixel, found by halving the distance again and again
        let place = homography(&wanted);
        let photo = GrayImage::from_fn(1400, 1800, |x, y| {
            let (mut u, mut v) = (0.5, 0.5);
            for _ in 0..8 {
                let p = place(u, v);
                (u, v) = (u + (x as f32 + 0.5 - p.0) / 1000.0, v + (y as f32 + 0.5 - p.1) / 1300.0);
            }
            let inside = (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v);
            let pixel = || *page.0.get_pixel((u * 1000.0) as u32, (v * 1300.0) as u32);
            if inside { pixel() } else { Luma([TABLE]) }
        });
        let found = find_sheets(&photo);
        assert_near(&found.pages, &[wanted]);
        // Cut out, all staves are level again.
        let [cut] = found
            .cuts(photo.dimensions(), photo.dimensions())
            .try_into()
            .expect("one page");
        let straight = lines(&cut.apply(&photo));
        assert_eq!(straight.len(), 7);
        for line in straight {
            assert!((line.from.1 - line.to.1).abs() < 5.0, "{line:?}");
        }
    }

    #[test]
    fn a_page_that_fills_the_image_is_not_cut() {
        let scan = Photo::new(1000, 1400)
            .paper([0, 0, 1000, 1400])
            .staves(100, 900, 200, 8);
        assert_pages(&scan, &[]);
        let page = &cut_pages(&scan.0, true)[0];
        assert!(*page == scan.0, "the scan has to stay as it is");
        // The dark border of a copy
        let copy = Photo::new(1000, 1400)
            .paper([30, 20, 980, 1390])
            .staves(100, 900, 200, 8);
        assert_pages(&copy, &[]);
        assert_pages(&Photo::new(600, 600), &[]);
    }

    #[test]
    fn a_double_page_has_two_pages() {
        let photo = Photo::new(2200, 1500).paper([100, 100, 2100, 1400]);
        let photo = photo.fill([1098, 100, 1102, 1400], 160);
        let photo = photo.staves(200, 1000, 250, 8).staves(1200, 2000, 250, 7);
        let wanted = [[100, 100, 1100, 1400], [1100, 100, 2100, 1400]];
        assert_pages(&photo, &wanted);
    }

    #[test]
    fn a_double_page_without_a_visible_fold_is_split_in_the_middle() {
        let scan = Photo::new(2000, 1300).paper([0, 0, 2000, 1300]);
        let scan = scan.staves(100, 900, 150, 8).staves(1100, 1900, 150, 8);
        assert_pages(&scan, &[[0, 0, 1000, 1300], [1000, 0, 2000, 1300]]);
    }

    #[test]
    fn staves_of_two_pages_can_be_close_to_each_other() {
        let photo = Photo::new(1900, 1400).paper([50, 50, 1850, 1350]);
        let photo = photo.staves(150, 925, 200, 8).staves(975, 1750, 200, 8);
        assert_pages(&photo, &[[50, 50, 950, 1350], [950, 50, 1850, 1350]]);
    }

    #[test]
    fn two_columns_are_one_page() {
        let scan = Photo::new(1000, 1400).paper([0, 0, 1000, 1400]);
        // Also with a line between them
        let scan = scan.fill([499, 100, 501, 1300], 150);
        assert_pages(&scan.staves(60, 440, 200, 8).staves(560, 940, 200, 8), &[]);
    }

    #[test]
    fn two_sheets_end_at_their_own_edges() {
        let photo = Photo::new(2400, 1500)
            .paper([50, 100, 1050, 1400])
            .paper([1250, 100, 2250, 1400]);
        let photo = photo.staves(150, 950, 250, 8).staves(1350, 2150, 250, 8);
        assert_pages(&photo, &[[50, 100, 1050, 1400], [1250, 100, 2250, 1400]]);
    }

    #[test]
    fn a_page_that_is_cut_off_is_left_out() {
        // The fold is seen, or it is not.
        let photo = || {
            Photo::new(1400, 1800)
                .paper([100, 200, 1400, 1600])
                .staves(200, 1000, 400, 8)
        };
        let photo = |fold: bool| {
            if fold {
                photo().fill([1098, 200, 1102, 1600], 150)
            } else {
                photo()
            }
        };
        assert_pages(&photo(true).staves(1200, 1400, 400, 8), &[[100, 200, 1100, 1600]]);
        assert_pages(&photo(false).staves(1200, 1400, 400, 8), &[[100, 200, 1100, 1600]]);
        // What is seen of it is too short for a staff, but its bracket is there.
        let next = |photo: Photo| (0..5).fold(photo, |p, i| p.fill([1340, 400 + 240 * i, 1346, 560 + 240 * i], 40));
        let faint = photo(false).fill([1098, 200, 1102, 900], 150);
        assert_pages(&next(faint), &[[100, 200, 1100, 1600]]);
    }

    #[test]
    fn music_behind_the_page_is_left_out() {
        let photo = Photo::new(1400, 2000)
            .paper([700, 0, 1400, 520])
            .staves(850, 1400, 60, 3);
        // Its paper goes on to the edge of the page, where there is only a bit of shadow.
        let photo = photo.fill([100, 500, 1300, 520], 120).paper([100, 520, 1300, 1800]);
        assert_pages(&photo.staves(200, 1150, 700, 8), &[[100, 520, 1300, 1800]]);
        // Without any edge, the page ends halfway.
        let photo = Photo::new(1400, 2000)
            .paper([0, 0, 1400, 2000])
            .staves(850, 1400, 60, 3);
        let pages = find_sheets(&photo.staves(200, 1150, 700, 8).0).pages;
        assert_eq!(pages.len(), 1);
        assert!((360.0..690.0).contains(&pages[0][0].1), "{pages:?}");
        // The end of the paper above that music is not the end of this page.
        let photo = Photo::new(1400, 2000)
            .paper([100, 100, 1400, 1800])
            .staves(850, 1400, 160, 3);
        let pages = find_sheets(&photo.staves(200, 1150, 700, 8).0).pages;
        assert!((440.0..690.0).contains(&pages[0][0].1), "{pages:?}");
    }

    #[test]
    fn what_looks_like_a_staff_at_the_edge_does_not_matter() {
        let photo = Photo::new(1400, 2000).paper([100, 300, 1300, 1900]);
        let photo = photo.staves(200, 1200, 700, 8).staff(1160, 1400, 310, S);
        assert_pages(&photo, &[[100, 300, 1300, 1900]]);
    }

    #[test]
    fn the_margin_of_the_staves_can_be_at_an_angle() {
        let row = |i: usize| {
            let (x, y) = (200.0 + 15.0 * i as f32, 200.0 + 100.0 * i as f32);
            Line {
                from: (x, y),
                to: (1000.0 - x, y),
                spacing: 10.0,
            }
        };
        let hull = Hull::new(&(0..8).map(row).collect::<Vec<_>>());
        let near = |side: Side, wanted: Side| {
            let far = |p: Point, q: Point| (p.0 - q.0).hypot(p.1 - q.1);
            far(side.0, wanted.0) < 1.0 && far(side.1, wanted.1) < 1.0
        };
        // From two spacings above the first middle line to two below the last one
        assert!(near(hull.left, ((197.0, 180.0), (308.0, 920.0))), "{:?}", hull.left);
        assert!(near(hull.right, ((803.0, 180.0), (692.0, 920.0))), "{:?}", hull.right);
    }

    #[test]
    fn the_shadow_of_a_hand_is_not_the_end_of_the_page() {
        let photo = Photo::new(1400, 1800)
            .paper([200, 300, 1200, 1500])
            .staves(300, 1100, 500, 7);
        let photo = photo.fill([200, 1420, 850, 1500], 140);
        assert_pages(&photo, &[[200, 300, 1200, 1500]]);
    }

    #[test]
    fn a_short_crease_is_not_the_fold() {
        let photo = Photo::new(1500, 1800)
            .paper([200, 300, 1300, 1500])
            .staves(300, 1050, 500, 6);
        let photo = photo.fill([1200, 500, 1204, 760], 150);
        assert_pages(&photo, &[[200, 300, 1300, 1500]]);
    }

    #[test]
    fn a_light_table_is_not_a_part_of_the_page() {
        let photo = Photo::new(1600, 2000)
            .fill([0, 0, 1600, 2000], 30)
            .fill([50, 100, 1550, 1900], 172);
        let photo = photo.paper([250, 300, 1350, 1700]).staves(350, 1250, 500, 8);
        assert_pages(&photo, &[[250, 300, 1350, 1700]]);
    }

    #[test]
    fn a_hand_on_the_page_is_not_its_end() {
        let photo = Photo::new(1400, 2100)
            .paper([200, 300, 1200, 1900])
            .staves(300, 1100, 500, 6);
        assert_pages(&photo.fill([200, 1350, 620, 1900], 100), &[[200, 300, 1200, 1900]]);
    }

    #[test]
    fn a_bracket_beside_the_staves_is_not_the_fold() {
        let photo = Photo::new(1400, 1800)
            .paper([200, 300, 1200, 1500])
            .staves(300, 1100, 500, 6);
        assert_pages(&photo.fill([244, 500, 246, 1140], 40), &[[200, 300, 1200, 1500]]);
    }

    #[test]
    fn the_paper_can_be_at_another_angle_than_the_staves_or_bent() {
        let photo = Photo::new(1500, 1800).between([300, 1500], |_| 200.0, |v| 1190.0 + 100.0 * v, PAPER);
        let found = find_sheets(&photo.staves(300, 1100, 500, 6).0).pages;
        assert_near(
            &found,
            &[[(200.0, 300.0), (1190.0, 300.0), (1290.0, 1500.0), (200.0, 1500.0)]],
        );
        let photo = Photo::new(1500, 1800).between([300, 1500], |_| 200.0, |v| 1230.0 + 24.0 * (3.0 * v).sin(), PAPER);
        let page = find_sheets(&photo.staves(300, 1100, 500, 6).0).pages[0];
        assert!(
            [page[1], page[2]].iter().all(|p| (1220.0..1265.0).contains(&p.0)),
            "{page:?}"
        );
    }

    #[test]
    fn a_fold_can_be_bent() {
        let photo = Photo::new(1400, 1800).paper([100, 200, 1400, 1600]);
        let bent = |v: f32| 1100.0 + 14.0 * (3.0 * v).sin();
        let photo = photo.between([200, 1600], bent, |v| 1104.0 + 14.0 * (3.0 * v).sin(), 150);
        assert_pages(&photo.staves(200, 1000, 400, 8), &[[100, 200, 1110, 1600]]);
    }

    #[test]
    fn a_side_of_the_paper_can_leave_the_image() {
        let photo = Photo::new(1400, 1800).between([300, 1500], |v| 50.0 - 120.0 * v, |_| 1200.0, PAPER);
        let found = find_sheets(&photo.staves(120, 1100, 500, 6).0).pages;
        assert_near(
            &found,
            &[[(50.0, 300.0), (1200.0, 300.0), (1200.0, 1500.0), (0.0, 1500.0)]],
        );
    }

    /// How many edges there are if ray `i` is `length(i)` long and has an edge at `at(i)`
    fn edges_of(length: impl Fn(usize) -> usize, at: impl Fn(usize) -> usize) -> usize {
        let ray = |i: usize| {
            let mut strength = vec![0.0; length(i)];
            if let Some(s) = strength.get_mut(at(i)) {
                *s = 1.0;
            }
            strength
        };
        let strength: Vec<Vec<f32>> = (0..RAYS).map(ray).collect();
        let outside = Outside {
            side: ((0.0, 0.0), (0.0, 100.0)),
            out: (1.0, 0.0),
            step: 1.0,
            rays: strength.clone(),
        };
        outside.search(&strength, 0.5, 0.0, f32::MAX).len()
    }

    #[test]
    fn an_edge_that_is_seen_in_a_few_places_is_none() {
        // The other rays leave the image at once.
        let edges = |seen| edges_of(|i| if i < seen { 60 } else { 5 }, |_| 30);
        assert_eq!((edges(10), edges(24)), (0, 1));
    }

    #[test]
    fn an_edge_can_be_a_bit_uneven() {
        assert_eq!(edges_of(|_| 60, |i| 28 + i * 3 % 5), 1);
        assert_eq!(edges_of(|_| 60, |i| 15 + i * 7 % 31), 0);
    }

    #[test]
    fn parts_of_a_staff_are_joined() {
        let line = |x0, x1, y, spacing| Line {
            from: (x0, y),
            to: (x1, y),
            spacing,
        };
        let one = joined(vec![line(200.0, 400.0, 102.0, 10.0), line(0.0, 150.0, 100.0, 10.0)]);
        assert_eq!((one.len(), one[0].from.0, one[0].to.0), (1, 0.0, 400.0));
        // Where all staves have a gap, there are two pages.
        let row = |i: usize| 100.0 + 80.0 * i as f32;
        let halves = |i| [line(0.0, 150.0, row(i), 10.0), line(200.0, 400.0, row(i), 10.0)];
        assert_eq!(joined((0..4).flat_map(halves).collect()).len(), 8);
        // Also if they are at different heights
        let shifted = |i| [line(0.0, 150.0, row(i), 10.0), line(200.0, 400.0, row(i) + 25.0, 10.0)];
        assert_eq!(joined((0..4).flat_map(shifted).chain(halves(4)).collect()).len(), 10);
        // Most staves go on there, so that it is only a bad spot.
        let whole = (4..9).map(|i| line(0.0, 400.0, row(i), 10.0));
        assert_eq!(joined((0..4).flat_map(halves).chain(whole).collect()).len(), 9);
        // Two are not enough to know.
        assert_eq!(joined((0..2).flat_map(halves).collect()).len(), 2);
        // Too far away, at another height, or another size
        for other in [
            line(300.0, 500.0, 100.0, 10.0),
            line(200.0, 400.0, 130.0, 10.0),
            line(200.0, 400.0, 100.0, 14.0),
        ] {
            assert_eq!(joined(vec![line(0.0, 150.0, 100.0, 10.0), other]).len(), 2);
        }
    }

    #[test]
    fn staves_of_a_page_share_a_margin() {
        let line = |x0, x1, y| Line {
            from: (x0, y),
            to: (x1, y),
            spacing: 10.0,
        };
        let long = line(100.0, 900.0, 500.0);
        let shares = |b| share_margin(&long, &b, 1200.0);
        assert!(shares(line(100.0, 400.0, 620.0)) && shares(line(300.0, 900.0, 380.0)));
        assert!(!shares(line(300.0, 600.0, 620.0)), "no margin in common");
        assert!(!shares(line(950.0, 1100.0, 500.0)), "beside it");
        assert!(!shares(line(100.0, 900.0, 1700.0)), "far away");
        assert!(
            !shares(Line {
                to: (900.0, 720.0),
                ..line(100.0, 900.0, 620.0)
            }),
            "another direction"
        );
        assert!(
            !shares(Line {
                spacing: 21.0,
                ..line(100.0, 900.0, 620.0)
            }),
            "far too large"
        );
        // At the border of the image, it is not known where a staff ends.
        assert!(!share_margin(&long, &line(400.0, 870.0, 620.0), 905.0));
        assert!(share_margin(&long, &line(400.0, 870.0, 620.0), 1200.0));
    }

    #[test]
    fn halves_of_a_double_page_are_alike() {
        let half = |x0: f32, x1: f32, top: f32, count: usize, spacing: f32| -> Vec<Line> {
            let row = |i: usize| top + 100.0 * i as f32;
            let line = |i| Line {
                from: (x0, row(i)),
                to: (x1, row(i)),
                spacing,
            };
            (0..count).map(line).collect()
        };
        let left = half(100.0, 900.0, 200.0, 8, 10.0);
        let fits = |b: Vec<Line>, width| are_neighbors(&left, &b, width);
        assert!(fits(half(1100.0, 1900.0, 200.0, 8, 10.0), 2000.0));
        assert!(fits(half(1100.0, 1700.0, 300.0, 4, 11.0), 2000.0));
        assert!(!fits(half(850.0, 1650.0, 200.0, 8, 10.0), 2000.0), "not beside it");
        assert!(!fits(half(1100.0, 1900.0, 800.0, 8, 10.0), 2000.0), "too far below");
        assert!(!fits(half(1100.0, 1900.0, 200.0, 3, 10.0), 2000.0), "too few staves");
        assert!(!fits(half(1100.0, 1500.0, 200.0, 8, 10.0), 2000.0), "too short");
        assert!(!fits(half(1100.0, 1900.0, 200.0, 8, 16.0), 2000.0), "too large");
        assert!(!fits(half(1100.0, 1700.0, 200.0, 8, 10.0), 1700.0), "cut off");
    }

    #[test]
    fn a_page_gets_the_size_that_is_read_best() {
        let staves = |spacings: &[f32]| -> Vec<Line> {
            let line = |(i, &spacing): (usize, &f32)| Line {
                from: (100.0, 100.0 + 100.0 * i as f32),
                to: (900.0, 100.0 + 100.0 * i as f32),
                spacing,
            };
            spacings.iter().enumerate().map(line).collect()
        };
        let searched = (1000, 1000);
        let whole = |spacings: &[f32], side| Cut::new(None, (side, side), &staves(spacings), searched).size.0;
        // The whole image stays as it is unless its staves are too large.
        assert_eq!(whole(&[14.9; 4], 1000), 1000);
        assert_eq!(whole(&[26.0; 4], 1000), 500);
        assert_eq!(whole(&[], 1000), 1000);
        assert_eq!(whole(&[2.0; 4], 7000), 3500, "never larger than this");
        // A single staff that was measured wrong does not matter.
        assert_eq!(whole(&[13.0, 13.0, 13.0, 13.0, 13.0, 40.0], 1000), 1000);
        // Pages that are cut out have the best size at once, but are never enlarged.
        let page = |spacings: &[f32], side| {
            let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 0.8), (0.0, 0.8)];
            let corners = corners.map(|p: Point| (p.0 * side as f32, p.1 * side as f32));
            Cut::new(Some(corners), (side, side), &staves(spacings), searched).size
        };
        assert_eq!(page(&[6.5; 4], 4000), (2000, 1600));
        assert_eq!(page(&[6.5; 4], 1000), (1000, 800));
        // Staves of two sizes: the smaller ones have to be large enough.
        assert_eq!(page(&[6.0, 6.0, 9.0, 9.0], 4000), (2000, 1600));
        // Staves of another page do not count.
        let mut others = staves(&[6.5; 4]);
        others.extend([850.0, 900.0, 950.0].map(|y| Line {
            from: (100.0, y),
            to: (900.0, y),
            spacing: 3.0,
        }));
        let corners = [(0.0, 0.0), (4000.0, 0.0), (4000.0, 3200.0), (0.0, 3200.0)];
        assert_eq!(
            Cut::new(Some(corners), (4000, 4000), &others, searched).size,
            (2000, 1600)
        );
    }

    #[test]
    fn cutting_keeps_every_place() {
        let image = GrayImage::from_fn(60, 40, |x, y| Luma([(3 * x + y) as u8]));
        // Upright and without scaling, nothing changes.
        let part = cut::<1>(image.as_raw(), 60, &corners([10, 5, 50, 35]), (40, 30));
        let part = GrayImage::from_raw(40, 30, part).expect("same size");
        assert!(
            part.enumerate_pixels()
                .all(|(x, y, p)| p == image.get_pixel(x + 10, y + 5))
        );
        // On its side: the first corner is the top left one of the page.
        let mut turned = corners([10, 5, 50, 35]);
        turned.rotate_left(1);
        let part = cut::<1>(image.as_raw(), 60, &turned, (30, 40));
        assert_eq!(part[0], image.get_pixel(49, 5)[0]);
        assert_eq!(part[29], image.get_pixel(49, 34)[0]);
        // Several channels stay apart.
        let colors: Vec<u8> = (0..60 * 40).flat_map(|i| [i as u8, 7, 90, 255]).collect();
        let part = cut::<4>(&colors, 60, &corners([10, 5, 50, 35]), (20, 15));
        assert!(part.chunks(4).all(|p| p[1..] == [7, 90, 255]));
    }
}

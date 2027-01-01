//! Articulations and fermatas: small marks of their own above or below a note.

use crate::accidentals::Accidental;
use crate::components::{Component, all_components, black_components};
use crate::curves::Curve;
use crate::dynamics::Dynamic;
use crate::fingerings::Fingering;
use crate::heads::{Known, NoteHead, StemDirection};
use crate::rests::Rest;
use crate::staff::Staff;
use crate::symbols::{CleanStaff, TALLER};
use image::GrayImage;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArticulationKind {
    /// Dot
    Staccato,
    /// Short horizontal line
    Tenuto,
    /// `>`
    Accent,
    /// `^`, or `v` below the note
    Marcato,
    Fermata,
    /// Wavy line in front of a chord, see [`crate::arpeggios`]
    Arpeggio,
    /// The letters "tr", see [`crate::ornaments`]
    Trill,
    /// Strokes between two notes that alternate, or at the stem of one that is repeated
    Tremolo,
    /// Bracket in front of a chord, see [`crate::chord_brackets`]
    Bracket,
}

impl ArticulationKind {
    /// Tells how a note is played. The others are larger and stand for more than that.
    pub(crate) fn is_articulation(self) -> bool {
        matches!(self, Self::Staccato | Self::Tenuto | Self::Accent | Self::Marcato)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Articulation {
    pub staff: usize,
    pub kind: ArticulationKind,
    /// Center on the page.
    pub x: f32,
    pub y: f32,
    pub half_width: f32,
    pub half_height: f32,
    /// It stands above the note.
    pub above: bool,
    /// Index of a head of the chord it belongs to, or of the rest.
    pub head: Option<usize>,
    /// Index of a head of the second chord of a tremolo between two.
    pub to: Option<usize>,
    /// Number of strokes of a tremolo
    pub strokes: u32,
    pub rest: Option<usize>,
    /// How well it is centered at its note, 0..1. Dirt and parts of letters can be anywhere.
    pub score: f32,
    /// Set by hand.
    pub manual: bool,
}

impl Articulation {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        (x - self.x).abs() <= self.half_width && (y - self.y).abs() <= self.half_height
    }
}

/// Largest distance between the centers of a mark and its note sideways, in staff spacings.
const BESIDE: f32 = 0.55;
/// The same for accents, relative to their width. In old prints they are as wide as two heads.
const BESIDE_ACCENT: f32 = 0.35;
/// The same for dots, which stand very close to the head.
const BESIDE_DOT: f32 = 0.35;
/// Dots inside of the staff are at least this far from the lines, in steps.
const OFF_LINE: f32 = 0.6;
/// Marks further inwards touch the head.
const MIN_DISTANCE: f32 = 0.75;

/// A mark in the view of a staff.
#[derive(Clone, Copy, Debug)]
struct Mark {
    kind: ArticulationKind,
    /// Left, top, right and bottom edge.
    edges: [f32; 4],
    /// For marks that are drawn differently above and below notes.
    above: Option<bool>,
    /// A stem or a tie runs into it.
    touched: bool,
    /// A dot that is only a remnant of one
    faint: bool,
}

impl Mark {
    fn center(&self) -> (f32, f32) {
        let [left, top, right, bottom] = self.edges;
        ((left + right) / 2.0, (top + bottom) / 2.0)
    }

    /// Largest distance from the head or from the free end of the stem to the first mark.
    fn reach(&self) -> f32 {
        match self.kind {
            ArticulationKind::Staccato => 1.8,
            ArticulationKind::Tenuto => 2.1,
            ArticulationKind::Accent | ArticulationKind::Marcato => 3.4,
            ArticulationKind::Arpeggio
            | ArticulationKind::Trill
            | ArticulationKind::Tremolo
            | ArticulationKind::Bracket => 0.0,
            ArticulationKind::Fermata => f32::MAX,
        }
    }
}

/// Notes on one stem, or a rest, in the view of the staff.
struct Place {
    head: Option<usize>,
    rest: Option<usize>,
    x: f32,
    /// Heights of the outermost heads.
    top: f32,
    bottom: f32,
    /// Their middles. In a second, one of them stands on the other side of the stem.
    outer: [f32; 2],
    stem: Option<StemDirection>,
    tip: Option<(f32, f32)>,
    /// The stem ends at a beam.
    beam: bool,
}

/// Searches all staves. Pages written by hand are left out.
pub(crate) fn detect_articulations(
    views: &[CleanStaff],
    level: &GrayImage,
    heads: &[NoteHead],
    known: &Known,
) -> Vec<Articulation> {
    let mut out: Vec<(f32, Articulation)> = Vec::new();
    for (i, view) in views.iter().enumerate().filter(|(_, v)| !v.written) {
        out.extend(marks_of_staff(view, i, heads, known));
        if reaches_edge(view, i, heads) {
            out.extend(marks_beyond_edge(view, &view.taller(level, TALLER), i, heads, known));
        }
    }
    // Between two staves, the nearer note wins: on ledger lines it can be far from its staff.
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut kept: Vec<Articulation> = Vec::new();
    for (_, a) in out {
        if !kept.iter().any(|k| k.contains(a.x, a.y)) {
            kept.push(a);
        }
    }
    kept.sort_by(|a, b| a.staff.cmp(&b.staff).then(a.x.total_cmp(&b.x)));
    kept
}

/// Staccato dots between a note and its fingering. Before the digits are known, they look like the dot of an i.
pub(crate) fn dots_at_fingerings(
    views: &[CleanStaff],
    heads: &[NoteHead],
    found: &[Articulation],
    known: &Known,
) -> Vec<Articulation> {
    /// Largest distance of the dot from the digit, in staff spacings
    const BESIDE: f32 = 0.6;
    const REACH: f32 = 2.2;
    let mut out = Vec::new();
    for (i, view) in views.iter().enumerate().filter(|(_, v)| !v.written) {
        let own: Vec<&Fingering> = known.fingerings.iter().filter(|f| f.staff == i).collect();
        if own.is_empty() {
            continue;
        }
        let marks = marks_of_staff(view, i, heads, known).into_iter().map(|m| m.1);
        out.extend(marks.filter(|a| {
            let s = view.staff.spacing_at(a.x);
            let beyond = |f: &&&Fingering| {
                let away = if a.above { a.y - f.y } else { f.y - a.y };
                f.above == a.above && (f.x - a.x).abs() <= BESIDE * s && (0.0..REACH * s).contains(&away)
            };
            let known = |k: &Articulation| k.contains(a.x, a.y) || a.contains(k.x, k.y);
            let finger = own.iter().find(beyond);
            a.kind == ArticulationKind::Staccato
                && finger.is_some_and(|f| !f.contains(a.x, a.y))
                && !found.iter().any(known)
        }));
    }
    out
}

/// The tip of a slur that a staff line cuts off looks like a staccato dot, but it is smaller.
pub(crate) fn without_tips(marks: &mut Vec<Articulation>, curves: &[Curve], staves: &[Staff]) {
    /// Largest half width and height, in staff spacings
    const TIP: f32 = 0.15;
    let is_tip = |a: &Articulation, end: (f32, f32), beyond: f32| {
        let (staff, s) = (&staves[a.staff], staves[a.staff].spacing_at(a.x));
        let (dx, dy) = ((end.0 - a.x) / s, (end.1 - a.y) / s);
        let (low, high) = (a.y.min(end.1), a.y.max(end.1));
        let line = (-2..=2).any(|k| (low..high).contains(&staff.y_at(k as f32, a.x)));
        a.half_width.max(a.half_height) < TIP * s && (-0.2..0.7).contains(&(dx * beyond)) && dy.abs() < 0.8 && line
    };
    marks.retain(|a| {
        let mut ends = curves
            .iter()
            .flat_map(|c| &c.parts)
            .filter_map(|p| p.first().zip(p.last()));
        let on_tip = |(from, to): (&(f32, f32), &(f32, f32))| is_tip(a, *from, 1.0) || is_tip(a, *to, -1.0);
        a.manual || a.kind != ArticulationKind::Staccato || !ends.any(on_tip)
    });
}

/// Does a note on ledger lines or its stem end so close to the edge of the view that its marks are outside?
fn reaches_edge(view: &CleanStaff, staff: usize, heads: &[NoteHead]) -> bool {
    const NEAR: f32 = 2.5;
    let edge = NEAR * view.spacing;
    let inside = edge..view.cover.height() as f32 - edge;
    let own = heads.iter().filter(|h| h.staff == staff);
    own.flat_map(|h| [Some(h.view.1), h.tip.map(|t| t.1)])
        .flatten()
        .any(|y| !inside.contains(&y))
}

/// Marks that the edge of the view cuts off, found in a taller one of the same staff.
fn marks_beyond_edge(
    view: &CleanStaff,
    taller: &CleanStaff,
    staff: usize,
    heads: &[NoteHead],
    known: &Known,
) -> Vec<(f32, Articulation)> {
    const CUT: f32 = 0.75;
    let down = taller.geometry.line_y(0) - view.geometry.line_y(0);
    let mut heads = heads.to_vec();
    for h in heads.iter_mut().filter(|h| h.staff == staff) {
        h.view.1 += down;
        h.tip = h.tip.map(|t| (t.0, t.1 + down));
    }
    let edge = CUT * view.spacing;
    let inside = edge..view.cover.height() as f32 - edge;
    let mut out = marks_of_staff(taller, staff, &heads, known);
    out.retain(|(_, a)| a.kind.is_articulation() && !inside.contains(&view.geometry.from_page(a.x, a.y).1));
    out
}

/// Marks of the notes and rests of a staff, each with its distance to the note.
fn marks_of_staff(view: &CleanStaff, i: usize, heads: &[NoteHead], known: &Known) -> Vec<(f32, Articulation)> {
    let s = view.spacing;
    let all = all_components(view);
    let own: Vec<&NoteHead> = heads.iter().filter(|h| h.staff == i).collect();
    let mut all = with_torn_accents(with_accents_on_edge(all, view, known.old), s, known.old);
    all.extend(dots_on_strokes(view, &all, &own));
    let places = places(view, i, heads, &known.rests);
    let mut marks = marks(view, &all, i, &own, known);
    for m in touching_accents(view, &all, &places, known.old) {
        let same = |o: &Mark| (o.center().0 - m.center().0).abs() < s && (o.center().1 - m.center().1).abs() < 0.5 * s;
        if !marks.iter().any(same) {
            marks.push(m);
        }
    }
    let (faint, clear): (Vec<Mark>, Vec<Mark>) = marks.into_iter().partition(|m| m.faint);
    let mut out = placed(view, i, &places, &clear);
    // A remnant of a dot can also be dirt, unless a note beside it has a clear one.
    let faint = placed(view, i, &places, &faint).into_iter().filter(|(_, a)| {
        let s = view.staff.spacing_at(a.x);
        let same_side = |k: &&(f32, Articulation)| k.1.above == a.above;
        let beside = |k: &(f32, Articulation)| {
            k.1.kind == ArticulationKind::Staccato && (0.8 * s..8.0 * s).contains(&(k.1.x - a.x).abs())
        };
        a.score >= 0.6
            && out.iter().filter(same_side).any(beside)
            && !out.iter().filter(same_side).any(|k| k.1.head == a.head)
    });
    let faint: Vec<_> = faint.collect();
    out.extend(faint);
    out
}

/// The marks at the notes and rests that they belong to, with the distance.
fn placed(view: &CleanStaff, staff: usize, places: &[Place], marks: &[Mark]) -> Vec<(f32, Articulation)> {
    /// Largest distance between the notes of two voices at the same time, in staff spacings
    const SAME_TIME: f32 = 1.5;
    let s = view.spacing;
    let mut out = Vec::new();
    let mut used = vec![false; marks.len()];
    // Above and below each place
    let sides = |place| [true, false].map(|above| stack(place, marks, above, view));
    let stacks: Vec<[Vec<(usize, f32)>; 2]> = places.iter().map(sides).collect();
    // How far outwards a note or rest is. Of two notes at the same height, the one with its stem on that side
    let outwards = |p: &Place, above: bool| {
        let (toward, y) = if above {
            (StemDirection::Up, -p.top)
        } else {
            (StemDirection::Down, p.bottom)
        };
        y + if p.stem == Some(toward) { 0.25 * s } else { 0.0 }
    };
    // Fermatas stand at any distance, so that the notes of all voices reach them. They belong to the closest voice.
    let has_closer = |p: &Place, above: bool, k: usize| {
        marks[k].kind == ArticulationKind::Fermata
            && places.iter().zip(&stacks).any(|(o, sides)| {
                (o.x - p.x).abs() < SAME_TIME * s
                    && outwards(o, above) > outwards(p, above)
                    && sides[!above as usize].iter().any(|m| m.0 == k)
            })
    };
    for (place, sides) in places.iter().zip(&stacks) {
        for (above, own) in [true, false].into_iter().zip(sides) {
            for &(k, distance) in own {
                if has_closer(place, above, k) || std::mem::replace(&mut used[k], true) {
                    continue;
                }
                let [left, top, right, bottom] = marks[k].edges;
                let (x, y) = marks[k].center();
                let (x, y) = view.geometry.to_page(x, y);
                let zoom = view.staff.spacing_at(x) / s;
                let outer = place.outer[!above as usize];
                let middles = [Some(place.x), Some(outer), place.tip.map(|t| t.0)]
                    .into_iter()
                    .flatten();
                let off = middles.map(|m| (marks[k].center().0 - m).abs() / (BESIDE * s));
                let found = Articulation {
                    staff,
                    kind: marks[k].kind,
                    x,
                    y,
                    half_width: (right - left) / 2.0 * zoom,
                    half_height: (bottom - top) / 2.0 * zoom,
                    above,
                    head: place.head,
                    to: None,
                    strokes: 0,
                    rest: place.rest,
                    score: 1.0 - off.fold(1.0, f32::min),
                    manual: false,
                };
                out.push((distance, found));
            }
        }
    }
    out
}

/// The upper stroke of an accent on the highest staff line, or the lower one on the lowest line, crosses that line and loses
/// its middle there. The piece at its open end points to the tip.
fn with_accents_on_edge(mut all: Vec<Component>, view: &CleanStaff, old: bool) -> Vec<Component> {
    let s = view.spacing;
    for (step, side) in [(4, -1.0), (-4, 1.0)] {
        let line = view.step_y(step);
        // Distance of an edge from the line, away from the staff
        let beyond = |y: f32| side * (y - line) / s;
        let is_piece = |o: &Component| {
            let (near, far) = (beyond(o.top).min(beyond(o.bottom)), beyond(o.top).max(beyond(o.bottom)));
            (0.3..1.3).contains(&(o.width() / s)) && (0.0..0.3).contains(&near) && far < 0.7
        };
        let is_rest = |c: &Component| {
            let (near, far) = (beyond(c.top).max(beyond(c.bottom)), beyond(c.top).min(beyond(c.bottom)));
            (1.2..2.5).contains(&(c.width() / s)) && c.height() < 0.9 * s && near < 0.0 && far > -1.2
        };
        let torn = |all: &[Component]| {
            all.iter().enumerate().filter(|(_, c)| is_rest(c)).find_map(|(i, c)| {
                let pieces = all
                    .iter()
                    .enumerate()
                    .filter(|(_, o)| is_piece(o) && (o.left - c.left).abs() < 0.3 * s);
                pieces.into_iter().find_map(|(j, o)| {
                    // The edge of the tip on the side of the line
                    let end = c.rows.iter().filter(|r| r.2 as f32 > c.right - 0.2 * s);
                    let tip = end
                        .map(|r| r.0 as f32)
                        .reduce(|a, b| if beyond(a) > beyond(b) { a } else { b })?;
                    let (from, half) = (o.center(), (0.08 * s).max(1.0));
                    let stroke = (o.right as usize..c.right as usize).flat_map(|x| {
                        let y = from.1 + (tip - from.1) * (x as f32 - from.0) / (c.right - from.0);
                        let rows = (y - half) as usize..(y + half) as usize;
                        rows.filter(|&y| (y as f32 - line).abs() < 0.3 * s)
                            .map(move |y| (y, x, x + 1))
                    });
                    let whole = with_stroke(c.joined(o), stroke.collect());
                    let is_accent = kind(&whole, s, old).is_some_and(|k| k.0 == ArticulationKind::Accent);
                    is_accent.then_some((i, j, whole))
                })
            })
        };
        while let Some((i, j, whole)) = torn(&all) {
            all[i] = whole;
            all.remove(j);
        }
    }
    all
}

/// With more pixels, each of them a row of its own, where there are none yet
fn with_stroke(mut c: Component, pixels: Vec<(usize, usize, usize)>) -> Component {
    let free = |p: &(usize, usize, usize)| !c.rows.iter().any(|r| r.0 == p.0 && (r.1..r.2).contains(&p.1));
    let more: Vec<_> = pixels.into_iter().filter(free).collect();
    c.area += more.len() as f32;
    c.rows.extend(more);
    c.rows.sort_unstable();
    c
}

/// A staff line can cut a small piece off the open end of an accent.
fn with_torn_accents(mut all: Vec<Component>, s: f32, old: bool) -> Vec<Component> {
    const MAX_GAP: f32 = 0.15;
    let is_piece = |o: &Component| o.width() < 0.8 * s && o.height() < 0.4 * s;
    let torn = |c: &Component| {
        let size = (1.0..2.5).contains(&(c.width() / s)) && (0.5..1.35).contains(&(c.height() / s));
        size && c.filled() <= 0.62 && kind(c, s, old).is_none()
    };
    let mut found: Vec<(usize, usize, Component)> = Vec::new();
    for (i, c) in all.iter().enumerate().filter(|(_, c)| torn(c)) {
        for (j, o) in all.iter().enumerate().filter(|&(j, o)| j != i && is_piece(o)) {
            let gap = (o.left - c.right).max(c.left - o.right);
            let level = (o.top - c.bottom).max(c.top - o.bottom);
            if gap.max(level) > MAX_GAP * s || found.iter().any(|f| f.0 == i || f.1 == j) {
                continue;
            }
            let whole = c.joined(o);
            if kind(&whole, s, old).is_some_and(|k| k.0 == ArticulationKind::Accent) {
                found.push((i, j, whole));
            }
        }
    }
    let used: Vec<usize> = found.iter().map(|f| f.1).collect();
    for (i, _, whole) in found {
        all[i] = whole;
    }
    let mut index = 0..;
    all.retain(|_| !used.contains(&index.next().unwrap_or_default()));
    all
}

/// Accents that a stem or the beginning of a tie runs into. Their two strokes are straight and meet at the tip.
fn touching_accents(view: &CleanStaff, all: &[Component], places: &[Place], old: bool) -> Vec<Mark> {
    let s = view.spacing;
    let mut out: Vec<Mark> = Vec::new();
    for c in all.iter().filter(|c| c.width() >= s && kind(c, s, old).is_none()) {
        for place in places.iter().filter(|p| p.rest.is_none()) {
            for (above, end) in [(true, place.top), (false, place.bottom)] {
                let side = if above { -1.0 } else { 1.0 };
                let tip = place.tip.filter(|t| side * (t.1 - end) > 0.0);
                let (x, inner) = tip.map_or((place.x, end + 0.5 * side * s), |t| (t.0, t.1 - 1.1 * side * s));
                // Above the staff if the stem ends in it
                let edge = view.step_y(if above { 4 } else { -4 });
                let outer = side * (side * inner).max(side * edge) + 3.4 * side * s;
                let (top, bottom) = (inner.min(outer), inner.max(outer));
                if c.right < x || c.left > x + 0.5 * s || c.top > bottom || c.bottom < top {
                    continue;
                }
                let area = [x - 1.6 * s, top, x + 2.4 * s, bottom];
                let edges = wedge(view, c, area).filter(|e| {
                    // Within the staff, the lines hide too much.
                    e[3] < view.step_y(4) - 0.1 * s || e[1] > view.step_y(-4) + 0.1 * s
                });
                out.extend(edges.map(|edges| Mark {
                    kind: ArticulationKind::Accent,
                    edges,
                    above: None,
                    touched: true,
                    faint: false,
                }));
            }
        }
    }
    out
}

/// Edges of the accent with which the ink of a component begins at the left side of an area.
fn wedge(view: &CleanStaff, c: &Component, [left, top, right, bottom]: [f32; 4]) -> Option<[f32; 4]> {
    let s = view.spacing;
    let near = |r: &&(usize, usize, usize)| (top..bottom).contains(&(r.0 as f32)) && r.2 as f32 > left;
    let rows: Vec<(usize, usize, usize)> = c.rows.iter().filter(near).copied().collect();
    let first = rows.iter().map(|r| r.1).min()?;
    if (first as f32) <= left || first as f32 > right - s {
        return None;
    }
    // Upper and lower stroke in each column, as long as there is nothing else
    let mut strokes: Vec<(f32, [f32; 2])> = Vec::new();
    for x in first + (0.12 * s) as usize..right as usize {
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for r in rows.iter().filter(|r| (r.1..r.2).contains(&x)) {
            match runs.last_mut() {
                Some(run) if run.1 == r.0 => run.1 += 1,
                _ => runs.push((r.0, r.0 + 1)),
            }
        }
        let thin = runs.iter().all(|r| ((r.1 - r.0) as f32) < 0.36 * s);
        // One of them can begin a little later.
        if runs.len() == 1 && strokes.is_empty() && ((x - first) as f32) < 0.4 * s {
            continue;
        }
        let &[a, b] = &runs[..] else { break };
        if !thin {
            break;
        }
        strokes.push((x as f32 + 0.5, [a, b].map(|r| (r.0 + r.1) as f32 / 2.0)));
    }
    if (strokes.len() as f32) < 0.4 * s {
        return None;
    }
    let n = strokes.len() as f32;
    let middle = strokes.iter().map(|p| p.0).sum::<f32>() / n;
    let spread: f32 = strokes.iter().map(|p| (p.0 - middle).powi(2)).sum();
    let lines = [0, 1].map(|k| {
        let y = strokes.iter().map(|p| p.1[k]).sum::<f32>() / n;
        let slope = strokes.iter().map(|p| (p.0 - middle) * (p.1[k] - y)).sum::<f32>() / spread;
        (y, slope)
    });
    let at = |k: usize, x: f32| lines[k].0 + lines[k].1 * (x - middle);
    let straight = strokes
        .iter()
        .all(|p| [0, 1].iter().all(|&k| (p.1[k] - at(k, p.0)).abs() <= 0.09 * s));
    let (down, up) = (lines[0].1, -lines[1].1);
    if !straight || down.min(up) <= 0.08 * down.max(up) {
        return None;
    }
    let first = first as f32;
    let tip = middle + (lines[1].0 - lines[0].0) / (down + up);
    let open = at(1, first) - at(0, first);
    let inked = |k: usize| {
        let columns = strokes[0].0 as usize..(tip - 0.2 * s) as usize;
        let dark = |x: usize| {
            let y = at(k, x as f32 + 0.5);
            rows.iter()
                .any(|r| (r.0 as f32 + 0.5 - y).abs() <= 0.12 * s && (r.1..r.2).contains(&x))
        };
        columns.clone().filter(|&x| dark(x)).count() as f32 >= 0.9 * columns.len() as f32
    };
    let size = (1.1..2.7).contains(&((tip - first) / s)) && (0.4..1.2).contains(&(open / s));
    let half = 0.1 * s;
    (size && inked(0) && inked(1)).then(|| [first, at(0, first) - half, tip, at(1, first) + half])
}

/// Marks that belong to a note, from the inside to the outside, with the distance to the edge of the note or its stem.
fn stack(place: &Place, marks: &[Mark], above: bool, view: &CleanStaff) -> Vec<(usize, f32)> {
    /// Accents stand outside of the staff, so close to it, even if the stem of their note ends in it.
    const AT_STAFF: f32 = 1.5;
    let (s, side) = (view.spacing, if above { -1.0 } else { 1.0 });
    let line = view.step_y(if above { 4 } else { -4 });
    let toward_stem = match place.stem {
        Some(StemDirection::Up) => above,
        Some(StemDirection::Down) => !above,
        None => false,
    };
    let head = if above { place.top } else { place.bottom };
    let (mut from, half_height) = match place.tip {
        Some(tip) if toward_stem => (tip.1, 0.0),
        _ => (head, 0.5),
    };
    // A stem can seem to go on through a line or a dot right behind its end.
    let through = |m: &&Mark| {
        let near = match m.kind {
            ArticulationKind::Tenuto => 0.1 * s,
            // Behind the beam
            ArticulationKind::Staccato if place.beam => 0.3 * s,
            _ => return false,
        };
        let [left, top, right, bottom] = m.edges;
        let tip = place.tip.filter(|_| toward_stem);
        let inside =
            |(x, y): (f32, f32)| (left - near..right + near).contains(&x) && (top - near..bottom + near).contains(&y);
        side * (m.center().1 - head) >= 2.0 * s && tip.is_some_and(inside)
    };
    if let Some(m) = marks.iter().find(through) {
        from = m.center().1 - side * 0.5 * s;
    }
    let note = from;
    let fits = |m: &Mark| {
        // The dots of small rests are no staccato dots.
        if place.rest.is_some() && m.kind != ArticulationKind::Fermata {
            return false;
        }
        let x = m.center().0;
        let most = match m.kind {
            ArticulationKind::Staccato => BESIDE_DOT,
            ArticulationKind::Accent => BESIDE.max(BESIDE_ACCENT * (m.edges[2] - m.edges[0]) / s),
            _ => BESIDE,
        };
        let stem = place.tip.filter(|_| toward_stem).map(|t| t.0);
        let near = |to: f32| (x - to).abs() <= most * s;
        m.above.is_none_or(|a| a == above)
            && (near(place.x) || near(place.outer[!above as usize]) || stem.is_some_and(near))
    };
    let mut order: Vec<usize> = (0..marks.len())
        .filter(|&k| fits(&marks[k]) && side * (marks[k].center().1 - head) >= MIN_DISTANCE * s)
        .collect();
    order.sort_by(|&a, &b| (side * marks[a].center().1).total_cmp(&(side * marks[b].center().1)));
    let mut out = Vec::new();
    for k in order {
        let distance = side * (marks[k].center().1 - from) / s;
        // An accent can stand beside the end of the stem, above the head.
        let beside_tip = matches!(marks[k].kind, ArticulationKind::Accent | ArticulationKind::Marcato)
            && out.is_empty()
            && distance > -0.6
            && place.tip.filter(|_| toward_stem).is_some_and(|t| {
                let (x, y) = marks[k].center();
                (t.0 - x).abs() >= 0.4 * s && side * (y - head) >= 1.5 * s
            });
        let at_tip = marks[k].touched && out.is_empty() && toward_stem && distance > -0.9;
        if distance < 0.2 && !beside_tip && !at_tip {
            continue;
        }
        let reach = match marks[k].kind {
            // Dots stand closer to a stem than to the center of a head.
            ArticulationKind::Staccato if toward_stem && out.is_empty() => 1.2,
            _ => marks[k].reach(),
        };
        let wedge = matches!(marks[k].kind, ArticulationKind::Accent | ArticulationKind::Marcato);
        let at_staff = wedge && toward_stem && (0.0..AT_STAFF).contains(&(side * (marks[k].center().1 - line) / s));
        if distance > reach && !at_staff {
            continue;
        }
        // The next one stands further outwards than both.
        let y = marks[k].center().1;
        from = if side * (y - from) > 0.0 { y } else { from };
        out.push((k, side * (y - note) / s - half_height));
    }
    out
}

fn places(view: &CleanStaff, staff: usize, heads: &[NoteHead], rests: &[Rest]) -> Vec<Place> {
    let s = view.spacing;
    let mut out: Vec<Place> = Vec::new();
    // The last note of a beam: the one before it tells that the beam goes on.
    let ends_beam = |h: &NoteHead| {
        let before = |o: &&NoteHead| o.staff == staff && o.stem == h.stem && o.view.0 < h.view.0 - 0.8 * s;
        let last = heads.iter().filter(before).max_by(|a, b| a.view.0.total_cmp(&b.view.0));
        last.is_some_and(|o| o.beam)
    };
    for (i, h) in heads.iter().enumerate().filter(|(_, h)| h.staff == staff) {
        let (x, y) = h.view;
        let same = |p: &&mut Place| {
            let stem = match (p.tip, h.tip) {
                (Some(a), Some(b)) => (a.0 - b.0).abs() < 0.2 * s && (a.1 - b.1).abs() < 0.5 * s,
                (None, None) => (p.x - x).abs() < 0.5 * s,
                _ => false,
            };
            p.stem == h.stem && stem
        };
        match out.iter_mut().find(same) {
            Some(p) => {
                for (end, higher) in [(0, y < p.top), (1, y > p.bottom)] {
                    if higher {
                        p.outer[end] = x;
                    }
                }
                p.top = p.top.min(y);
                p.bottom = p.bottom.max(y);
            }
            None => out.push(Place {
                head: Some(i),
                rest: None,
                x,
                top: y,
                bottom: y,
                outer: [x; 2],
                stem: h.stem,
                tip: h.tip,
                beam: h.beam || ends_beam(h),
            }),
        }
    }
    let own = rests.iter().enumerate().filter(|(_, r)| r.staff == staff);
    out.extend(own.map(|(i, r)| {
        let (x, y) = view.geometry.from_page(r.x, r.y);
        Place {
            head: None,
            rest: Some(i),
            x,
            top: y,
            bottom: y,
            outer: [x; 2],
            stem: None,
            tip: None,
            beam: false,
        }
    }));
    out
}

/// Everything that has the shape of a mark and stands alone.
fn marks(view: &CleanStaff, all: &[Component], staff: usize, heads: &[&NoteHead], known: &Known) -> Vec<Mark> {
    let s = view.spacing;
    let edges = |c: &Component| [c.left, c.top, c.right, c.bottom];
    let mut out: Vec<Mark> = Vec::new();
    let mut inside: Vec<usize> = Vec::new();
    for c in all {
        let Some(above) = arch(c, s) else {
            continue;
        };
        let dot = all.iter().position(|d| {
            let ((x, y), (cx, cy)) = (d.center(), c.center());
            let depth = if above { y - cy } else { cy - y };
            let (size, off) = (c.width() / 2.4, (x - cx).abs());
            is_dot_of(d, c) && off < 0.3 * size && (-0.15 * size..0.8 * size).contains(&depth)
        });
        if let Some(d) = dot {
            inside.push(d);
            out.push(Mark {
                kind: ArticulationKind::Fermata,
                edges: edges(c),
                above: Some(above),
                touched: false,
                faint: false,
            });
        }
    }
    // In small photos, a bit of a frame or of a letter looks like a dot with noise.
    let ragged = |c: &Component| view.is_coarse() && is_dot(c, s) && c.filled() < 0.65;
    let kinds: Vec<Option<(ArticulationKind, Option<bool>)>> = all
        .iter()
        .enumerate()
        .map(|(i, c)| {
            if inside.contains(&i) || ragged(c) {
                None
            } else {
                kind(c, s, known.old)
                    .or((known.old && is_heavy_line(c, view)).then_some((ArticulationKind::Tenuto, None)))
                    .or(is_faint_dot(c, s).then_some((ArticulationKind::Staccato, None)))
            }
        })
        .collect();
    // The top of a pale letter can look like a dot in small photos. Below a dot there is nothing or another mark.
    let is_top_of_letter = |i: usize| {
        const MIN_INK: f32 = 0.4;
        let (x, y) = all[i].center();
        let (left, right) = ((x - 0.5 * s) as i32, (x + 0.5 * s) as i32);
        let (from, to) = (y + 0.35 * s, y + 0.9 * s);
        let mark = |(o, k): (&Component, &Option<(ArticulationKind, Option<bool>)>)| {
            let (u, v) = o.center();
            let large = k.is_some_and(|k| matches!(k.0, ArticulationKind::Accent | ArticulationKind::Marcato));
            large && (u - x).abs() < 0.6 * s && v > y + 0.35 * s && v < y + 1.5 * s
        };
        view.is_coarse()
            && y > view.step_y(-5)
            && view.cover.mean_in(left..right, from as i32..to as i32) > MIN_INK
            && !all.iter().zip(&kinds).any(mark)
            && !heads.iter().any(|h| (h.view.0 - x).abs() < s && h.view.1 > y)
    };
    for (i, c) in all.iter().enumerate() {
        let Some((kind, above)) = kinds[i] else {
            continue;
        };
        let is_mark = |c: &Component| {
            let (x, y) = view.geometry.to_page(c.center().0, c.center().1);
            let near = |other: usize| other.abs_diff(staff) <= 1;
            known.dynamics.iter().any(|d| near(d.staff) && d.contains(x, y))
        };
        // Right of the lower end of an "f" there is nothing, so that a dot there is beside it. In old prints it can be a full stop.
        let beside_hook = || {
            const RIGHT: f32 = 0.55;
            const LOW: f32 = 0.6;
            let (x, y) = view.geometry.to_page(c.center().0, c.center().1);
            let hook = |d: &&Dynamic| {
                let at_right = x > d.x + d.half_width - RIGHT * d.half_height;
                d.mark.ends_with('f') && at_right && y > d.y + LOW * d.half_height
            };
            let mut own = known.dynamics.iter().filter(|d| d.contains(x, y));
            !known.old && kind == ArticulationKind::Staccato && own.all(|d| hook(&d))
        };
        // Accidentals are no letters. A staff line can cut them into pieces.
        let is_sign = |c: &Component| {
            let (x, y) = view.geometry.to_page(c.center().0, c.center().1);
            let near = |a: &&Accidental| a.staff.abs_diff(staff) <= 1;
            known.accidentals.iter().filter(near).any(|a| a.contains(x, y))
        };
        let is_digit = |c: &Component| {
            let (x, y) = view.geometry.to_page(c.center().0, c.center().1);
            known.fingerings.iter().any(|f| f.contains(x, y))
        };
        // The hook of a rest, or a small rest as a whole
        let is_rest = |c: &Component| {
            let (x, y) = view.geometry.to_page(c.center().0, c.center().1);
            known
                .rests
                .iter()
                .any(|r| r.staff == staff && r.value > 2 && r.contains(x, y))
        };
        // Parts of letters at the edge of the view
        let cut = c.top < 0.2 * s || c.bottom > view.cover.height() as f32 - 0.2 * s;
        let text = |(j, o): (usize, &Component)| {
            j != i && is_text(c, o, kind, heads, s, known.old) && !is_mark(o) && !is_sign(o) && !is_digit(o)
        };
        let slanted = kind == ArticulationKind::Staccato && is_dot_of_slanted(c, all, heads, s);
        if slanted
            || cut && kind != ArticulationKind::Accent
            || is_mark(c) && !beside_hook()
            || is_rest(c)
            || all.iter().enumerate().any(text)
        {
            continue;
        }
        let (x, y) = c.center();
        let other = match kind {
            // The dot of a dotted note
            ArticulationKind::Staccato => {
                let dotted = |h: &&NoteHead| {
                    let beside = (0.7 * s..2.0 * s).contains(&(x - h.view.0));
                    h.dots > 0 && beside && (y - h.view.1).abs() < 0.75 * s
                };
                // The end of a slur that crosses a line. Dots stand in the middle of a space.
                let step = 2.0 * (view.step_y(0) - y) / s;
                let above_line = step.rem_euclid(2.0);
                let at_line = step.abs() < 4.0 && above_line.min(2.0 - above_line) < OFF_LINE;
                heads.iter().any(dotted) || is_top_of_letter(i) || at_line
            }
            // A ledger line of a head further outwards, or the lowest part of a slur right below a staff line
            ArticulationKind::Tenuto => {
                heads.iter().any(|h| {
                    let near = (x - h.view.0).abs() < 0.9 * s;
                    let above = y < view.step_y(5) && h.view.1 < y + 0.2 * s;
                    near && (above || y > view.step_y(-5) && h.view.1 > y - 0.2 * s)
                }) || (-2..=2).any(|k| (view.step_y(2 * k) - y).abs() < 0.3 * s)
            }
            _ => false,
        };
        if other {
            continue;
        }
        out.push(Mark {
            kind,
            edges: edges(c),
            above,
            touched: false,
            faint: kind == ArticulationKind::Staccato && !is_dot(c, s),
        });
    }
    out
}

/// Do both belong to a word?
fn is_text(c: &Component, o: &Component, kind: ArticulationKind, heads: &[&NoteHead], s: f32, old: bool) -> bool {
    let gap = (o.left - c.right).max(c.left - o.right);
    let level = (o.top - c.bottom).max(c.top - o.bottom);
    if o.height() < 0.35 * s {
        let same_height = (o.center().1 - c.center().1).abs() < 0.15 * s;
        return match kind {
            // The dots of an umlaut
            ArticulationKind::Staccato => is_dot(o, s) && same_height && gap < 0.45 * s,
            // A hyphen
            ArticulationKind::Accent | ArticulationKind::Marcato => {
                level < 0.0 && gap < 1.2 * s && (0.3..1.0).contains(&(o.width() / s))
            }
            _ => false,
        };
    }
    let head = |h: &&NoteHead| {
        let near = |a: f32, from: f32, to: f32| (from - 0.2 * s..to + 0.2 * s).contains(&a);
        near(h.view.0, o.left, o.right) && near(h.view.1, o.top, o.bottom)
    };
    // The dot of an i, in a word whose letters can touch, also a taller one beside it
    let below = kind == ArticulationKind::Staccato && gap < 0.0 && (-0.1 * s..0.6 * s).contains(&(o.top - c.bottom));
    let widest = if below { 5.0 } else { 2.6 };
    if o.height() > 2.6 * s || !(0.12 * s..widest * s).contains(&o.width()) || heads.iter().any(head) {
        return false;
    }
    let other = self::kind(o, s, old).map(|k| k.0);
    let same = other == Some(kind);
    let below = below && other.is_none();
    below || !same && gap < 0.7 * s && gap > -0.2 * s && level < 0.1 * s
}

/// Is it the dot of a slanted i or j? That stands to the right of its letter, which other letters are beside.
fn is_dot_of_slanted(c: &Component, all: &[Component], heads: &[&NoteHead], s: f32) -> bool {
    const HEIGHT: std::ops::Range<f32> = 0.4..1.7;
    const WIDTH: std::ops::Range<f32> = 0.1..2.0;
    /// How far the letter is below the dot
    const BELOW: std::ops::Range<f32> = 0.0..0.6;
    /// How far its right side is from the dot
    const BESIDE: std::ops::RangeInclusive<f32> = -0.5..=0.2;
    /// Other letters in the same row on both sides together
    const REACH: f32 = 3.0;
    const MIN_OTHERS: usize = 3;
    let on_head = |o: &Component| {
        let near = |a: f32, from: f32, to: f32| (from - 0.2 * s..to + 0.2 * s).contains(&a);
        heads
            .iter()
            .any(|h| near(h.view.0, o.left, o.right) && near(h.view.1, o.top, o.bottom))
    };
    let letters = || {
        let sized = |o: &&Component| HEIGHT.contains(&(o.height() / s)) && WIDTH.contains(&(o.width() / s));
        all.iter().filter(sized).filter(|o| !on_head(o))
    };
    let is_i = |o: &&Component| BELOW.contains(&((o.top - c.bottom) / s)) && BESIDE.contains(&((o.right - c.left) / s));
    letters().filter(is_i).any(|i| {
        let beside = |o: &&Component| {
            let gap = (o.left - i.right).max(i.left - o.right) / s;
            let level = (o.bottom - i.bottom).abs().min((o.top - i.top).abs()) < 0.25 * s;
            (0.0..REACH).contains(&gap) && level
        };
        letters().filter(beside).count() >= MIN_OTHERS
    })
}

fn is_dot(c: &Component, s: f32) -> bool {
    let (w, h) = (c.width() / s, c.height() / s);
    (0.24..0.62).contains(&w) && (0.24..0.62).contains(&h) && (0.65..1.55).contains(&(w / h)) && c.filled() >= 0.62
}

/// Dots at the end of a long stroke that touches them, as of a circle drawn with a pencil. They are darker than it.
fn dots_on_strokes(view: &CleanStaff, all: &[Component], heads: &[&NoteHead]) -> Vec<Component> {
    /// Size of the stroke in staff spacings
    const LONG: f32 = 2.6;
    /// Largest distance of the dot from its end
    const AT_END: f32 = 0.3;
    let s = view.spacing;
    if view.is_coarse() {
        return Vec::new();
    }
    let on_stroke = |dot: &Component| {
        let (x, y) = dot.center();
        if (heads.iter()).any(|h| (h.view.0 - x).abs() < 0.9 * s && (h.view.1 - y).abs() < 0.7 * s) {
            return false;
        }
        let has = |r: &(usize, usize, usize)| r.0 == y as usize && (r.1..r.2).contains(&(x as usize));
        let own = |c: &&Component| (c.left..c.right).contains(&x) && c.rows.iter().any(has);
        all.iter().find(own).is_some_and(|c| {
            let long = c.width().max(c.height()) >= LONG * s && c.filled() < 0.5;
            // A beam is as thick as a dark spot in it.
            let thin = [dot.left - 0.25 * s, dot.right + 0.25 * s].into_iter().all(|x| {
                let beside = |r: &&(usize, usize, usize)| {
                    (dot.top..dot.bottom).contains(&(r.0 as f32)) && (r.1 as f32..r.2 as f32).contains(&x)
                };
                (c.rows.iter().filter(beside).count() as f32) < 0.7 * dot.height()
            });
            long && thin && (dot.left - c.left).min(c.right - dot.right) <= AT_END * s
        })
    };
    let black = black_components(view).into_iter().filter(|c| is_dot(c, s));
    black.filter(on_stroke).collect()
}

/// What a scan or a worn print can leave of a dot
fn is_faint_dot(c: &Component, s: f32) -> bool {
    let (w, h) = (c.width() / s, c.height() / s);
    let size = (0.26..0.62).contains(&w) && (0.18..0.62).contains(&h);
    size && (0.8..2.2).contains(&(w / h)) && c.filled() >= 0.55 && !is_dot(c, s)
}

/// Old prints have tenuto lines that are as thick as beams, but outside of the staff.
fn is_heavy_line(c: &Component, view: &CleanStaff) -> bool {
    let (s, y) = (view.spacing, c.center().1);
    let (w, h) = (c.width() / s, c.height() / s);
    let thickness = c.filled() * h;
    let outside = y < view.step_y(4) - 0.4 * s || y > view.step_y(-4) + 0.4 * s;
    outside
        && (1.1..1.7).contains(&w)
        && h < 0.8
        && (0.25..0.55).contains(&thickness)
        && w >= 2.6 * thickness
        && c.filled() >= 0.65
}

/// Is this the dot in the arch of a fermata? Small photos blur it, and it grows with the arch.
fn is_dot_of(c: &Component, arch: &Component) -> bool {
    let (w, h) = (c.width() / arch.width(), c.height() / arch.width());
    (0.1..0.3).contains(&w) && (0.1..0.3).contains(&h) && (0.55..1.8).contains(&(w / h)) && c.filled() >= 0.55
}

/// Kind, and whether it can only stand above (or below) a note.
fn kind(c: &Component, s: f32, old: bool) -> Option<(ArticulationKind, Option<bool>)> {
    let (w, h) = (c.width() / s, c.height() / s);
    if is_dot(c, s) {
        return Some((ArticulationKind::Staccato, None));
    }
    // Single pixels at its edge make a rough one higher.
    let thickness = c.filled() * h;
    if (0.85..1.8).contains(&w)
        && (h < 0.4 && w >= 3.5 * h && c.filled() >= 0.6 || h < 0.45 && w >= 4.0 * thickness && c.filled() >= 0.55)
    {
        return Some((ArticulationKind::Tenuto, None));
    }
    // Extent of the ink in a part of the columns or rows, 0..1 of the box
    let across = |from: f32, to: f32| {
        let range = c.left + from * c.width()..c.left + to * c.width();
        let own = c
            .rows
            .iter()
            .filter(|r| (r.1 as f32) < range.end && r.2 as f32 > range.start);
        let ends = own.fold((f32::MAX, f32::MIN), |a, r| {
            (a.0.min(r.0 as f32), a.1.max(r.0 as f32 + 1.0))
        });
        ((ends.0 - c.top) / c.height(), (ends.1 - c.top) / c.height())
    };
    let along = |from: f32, to: f32| {
        let rows = (c.top + from * c.height()) as usize..(c.top + to * c.height()) as usize + 1;
        let own = rows.filter_map(|y| c.extent(y));
        let ends = own.fold((f32::MAX, f32::MIN), |a, r| (a.0.min(r.0 as f32), a.1.max(r.1 as f32)));
        ((ends.0 - c.left) / c.width(), (ends.1 - c.left) / c.width())
    };
    let wedge = |open: (f32, f32), middle: (f32, f32), tip: (f32, f32)| {
        let size = |r: (f32, f32)| r.1 - r.0;
        let center = (tip.0 + tip.1) / 2.0;
        size(open) >= 0.85
            && size(tip) <= 0.55
            && (0.28..0.72).contains(&center)
            && (0.35..0.85).contains(&size(middle))
    };
    // Is there white between the two strokes?
    let hollow = |x: f32, y: f32| {
        let (x, y) = (c.left + x * c.width(), c.top + y * c.height());
        let rows = c.rows.iter().filter(|r| (r.0 as f32 + 0.5 - y).abs() <= 0.04 * s);
        rows.clone().all(|r| x < r.1 as f32 || x >= r.2 as f32)
    };
    // The right stroke of a marcato sign can be much thicker.
    let open = |y: f32| [0.33, 0.4, 0.5].iter().any(|&x| hollow(x, y));
    // The accents of old prints are larger, and their strokes can be so thick that only the open end is white.
    let (widest, highest, most, white) = if old {
        (2.9, 1.5, 0.75f32, [0.1, 0.1])
    } else {
        (2.5, 1.35, 0.62, [0.1, 0.3])
    };
    if c.filled() <= most.max(0.7) {
        if c.filled() <= most
            && (1.0..widest).contains(&w)
            && (0.55..highest).contains(&h)
            && w >= 1.1 * h
            && white.iter().all(|&x| hollow(x, 0.5))
            && wedge(across(0.0, 0.2), across(0.45, 0.55), across(0.88, 1.0))
        {
            return Some((ArticulationKind::Accent, None));
        }
        if c.filled() <= 0.7 && (0.6..1.5).contains(&w) && (0.75..1.7).contains(&h) {
            if open(0.65) && open(0.9) && wedge(along(0.8, 0.99), along(0.45, 0.55), along(0.0, 0.1)) {
                return Some((ArticulationKind::Marcato, Some(true)));
            }
            if open(0.35) && open(0.1) && wedge(along(0.0, 0.2), along(0.45, 0.55), along(0.9, 0.99)) {
                return Some((ArticulationKind::Marcato, Some(false)));
            }
        }
    }
    None
}

/// The arch of a fermata, and whether it is open below.
fn arch(c: &Component, s: f32) -> Option<bool> {
    let (w, h) = (c.width() / s, c.height() / s);
    // Song books print large fermatas above small staves. A slur of that width is flatter.
    let wide = (3.4..4.4).contains(&w);
    // Drawn by hand, one side of them may be lower than the other.
    let shoulder = if wide { 0.55 } else { 0.45 };
    let size = (1.6..3.4).contains(&w) && (0.7..2.0).contains(&h) || wide && h > 0.3 * w && h < 0.7 * w;
    if !size || c.filled() > 0.6 {
        return None;
    }
    // Upper and lower edge of the ink around a column, 0..1
    let edge = |at: f32| {
        let x = c.left + at * c.width();
        let own = c
            .rows
            .iter()
            .filter(|r| (r.1 as f32) < x + 0.05 * s && r.2 as f32 > x - 0.05 * s);
        let ends = own.fold((f32::MAX, f32::MIN), |a, r| {
            (a.0.min(r.0 as f32), a.1.max(r.0 as f32 + 1.0))
        });
        ((ends.0 - c.top) / c.height(), (ends.1 - c.top) / c.height())
    };
    let (left, middle, right) = (edge(0.05), edge(0.5), edge(0.95));
    let quarter = [edge(0.25), edge(0.75)];
    let upper = middle.0 <= 0.12
        && middle.1 <= 0.5
        && left.1.min(right.1) >= 0.75
        && left.0.min(right.0) >= 0.3
        && quarter.iter().all(|q| q.0 <= shoulder);
    let lower = middle.1 >= 0.88
        && middle.0 >= 0.5
        && left.0.max(right.0) <= 0.25
        && left.1.max(right.1) <= 0.7
        && quarter.iter().all(|q| q.1 >= 1.0 - shoulder);
    (upper || lower).then_some(upper)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::SPACING;

    /// Lower or upper half of a ring, as in a fermata or a slur
    fn half_ring(width: f32, height: f32, line: f32, above: bool) -> Component {
        let (a, w, h) = (width / 2.0, width as usize, height as usize);
        let rows = (0..h).flat_map(|y| {
            let up = if above { height - y as f32 - 0.5 } else { y as f32 + 0.5 };
            let is_ink = move |x: usize| {
                let x = x as f32 + 0.5 - a;
                let inner = (a - 0.6 * line, height - line);
                (x / a).hypot(up / height) <= 1.0 && (x / inner.0).hypot(up / inner.1) > 1.0
            };
            let edges: Vec<usize> = (0..=w)
                .filter(|&x| (x < w && is_ink(x)) != (x > 0 && is_ink(x - 1)))
                .collect();
            edges.chunks(2).map(|e| (y, e[0], e[1])).collect::<Vec<_>>()
        });
        component(rows.collect())
    }

    fn component(rows: Vec<(usize, usize, usize)>) -> Component {
        let area = rows.iter().map(|r| (r.2 - r.1) as f32).sum();
        Component {
            left: rows.iter().map(|r| r.1).min().unwrap() as f32,
            right: rows.iter().map(|r| r.2).max().unwrap() as f32,
            top: rows[0].0 as f32,
            bottom: rows[rows.len() - 1].0 as f32 + 1.0,
            area,
            rows,
        }
    }

    #[test]
    fn small_rest_is_no_mark() {
        use crate::drawing::{Drawing, SPACING};
        let mut page = Drawing::staff();
        page.head(700.0, 3, 1.0);
        page.stem(700.0, 3, 1.0, page.y(-4));
        // An accent above the note
        let (x, y) = (700.0, page.y(7));
        for side in [-0.35, 0.35] {
            page.line((x - 0.7 * SPACING, y + side * SPACING), (x + 0.7 * SPACING, y), 2.5);
        }
        let views = page.views();
        let heads = crate::detect_heads(&views, &Known::default());
        let count = |value: Option<u32>| {
            let rest = |value: u32| Rest {
                staff: 0,
                measure: 0,
                step: 7,
                value,
                dots: 0,
                dot: None,
                triplet: false,
                x,
                y,
                half_width: 0.5 * SPACING,
                half_height: SPACING,
                view: views[0].geometry.from_page(x, y),
                view_half_width: 0.5 * views[0].spacing,
                score: 0.9,
                doubtful: false,
                cue: true,
                manual: false,
            };
            let known = Known {
                rests: value.map(rest).into_iter().collect(),
                ..Known::default()
            };
            detect_articulations(&views, &page.level(), &heads, &known).len()
        };
        assert_eq!([count(None), count(Some(8)), count(Some(1))], [1, 0, 1]);
    }

    #[test]
    fn heavy_lines_are_outside_of_the_staff() {
        let view = &crate::drawing::Drawing::staff().views()[0];
        let s = view.spacing;
        let line = |step: i32, width: f32, height: f32| {
            let top = (view.step_y(step) - height * s / 2.0) as usize;
            component(
                (top..top + (height * s) as usize)
                    .map(|y| (y, 100, 100 + (width * s) as usize))
                    .collect(),
            )
        };
        assert!(is_heavy_line(&line(-7, 1.4, 0.45), view));
        assert!(is_heavy_line(&line(6, 1.4, 0.45), view));
        // Pieces of beams and flags in the staff, ledger lines, heads
        assert!(!is_heavy_line(&line(1, 1.4, 0.45), view));
        assert!(!is_heavy_line(&line(-7, 1.4, 0.1), view));
        assert!(!is_heavy_line(&line(-7, 1.4, 0.9), view));
    }

    #[test]
    fn accents_of_old_prints_are_wide_and_heavy() {
        let accent = |width: f32, line: f32| {
            let (w, h) = (width * 20.0, 22.0f32);
            let rows = (0..h as usize).flat_map(|y| {
                let ink = |x: usize| {
                    let up = (y as f32 + 0.5 - h / 2.0).abs();
                    let stroke = (h / 2.0 - line / 2.0) * (1.0 - x as f32 / w);
                    (up - stroke).abs() <= line / 2.0
                };
                let edges: Vec<usize> = (0..=w as usize)
                    .filter(|&x| (x < w as usize && ink(x)) != (x > 0 && ink(x - 1)))
                    .collect();
                edges.chunks(2).map(|e| (y, e[0], e[1])).collect::<Vec<_>>()
            });
            component(rows.collect())
        };
        let accents = [(1.6, 3.0, true), (2.6, 3.0, false), (2.6, 8.0, false)];
        for (width, line, modern) in accents {
            let c = accent(width, line);
            let found = Some((ArticulationKind::Accent, None));
            assert_eq!(kind(&c, 20.0, true), found, "{width} spacings, {line} pixels");
            assert_eq!(kind(&c, 20.0, false), found.filter(|_| modern));
        }
        // Black throughout
        assert_eq!(kind(&accent(2.6, 22.0), 20.0, true), None);
    }

    #[test]
    fn arches_of_all_sizes() {
        let s = 20.0;
        for width in [1.8, 2.4, 3.3, 4.0] {
            for above in [true, false] {
                let c = half_ring(width * s, 0.55 * width * s, 0.12 * width * s, above);
                assert_eq!(arch(&c, s), Some(above), "{width} spacings");
            }
        }
        for (width, height) in [(4.0, 1.0), (3.6, 0.8), (6.0, 3.0), (1.0, 0.6)] {
            let c = half_ring(width * s, height * s, 0.25 * s, true);
            assert_eq!(arch(&c, s), None, "{width} x {height} spacings");
        }
    }

    #[test]
    fn dots_grow_with_the_arch() {
        let block = |w: usize, h: usize| component((0..h).map(|y| (y, 0, w)).collect());
        let arch = half_ring(80.0, 44.0, 8.0, true);
        assert!(is_dot_of(&block(16, 14), &arch));
        assert!(!is_dot_of(&block(5, 5), &arch));
        assert!(!is_dot_of(&block(30, 30), &arch));
        assert!(!is_dot_of(&block(20, 9), &arch));
    }

    #[test]
    fn dots_stand_between_the_lines() {
        use crate::{detect_durations, detect_heads, drawing::Drawing};
        let mut page = Drawing::staff();
        // The dot of the first note is in a space, the one of the second note on a line.
        for (x, dot) in [(300.0, -1), (600.0, -2)] {
            page.head(x, 2, 1.0);
            page.stem(x, 2, 1.0, page.y(9));
            page.line((x, page.y(dot)), (x, page.y(dot)), 8.0);
        }
        let (views, mut known) = (page.views(), Known::default());
        let mut heads = detect_heads(&views, &known);
        detect_durations(&views, &mut known, &mut heads);
        let found = detect_articulations(&views, &page.level(), &heads, &known);
        assert_eq!(found.len(), 1);
        assert!(found[0].kind == ArticulationKind::Staccato && (found[0].x - 300.0).abs() < 3.0);
    }

    #[test]
    fn accents_beyond_the_edge_of_the_view() {
        use crate::{detect_durations, detect_heads, drawing::Drawing};
        let mut page = Drawing::staff();
        // On ledger lines with their stems up, so that there is not enough space above the second stem.
        for (x, step) in [(300.0, 1), (600.0, 8)] {
            page.head(x, step, 1.0);
            let tip = page.y(step + 7);
            page.stem(x, step, 1.0, tip);
            let (left, right, y) = (x - 14.0, x + 14.0, tip - 24.0);
            page.line((left, y - 8.0), (right, y), 2.5);
            page.line((left, y + 8.0), (right, y), 2.5);
        }
        let (views, mut known) = (page.views(), Known::default());
        let mut heads = detect_heads(&views, &known);
        detect_durations(&views, &mut known, &mut heads);
        assert!(marks_of_staff(&views[0], 0, &heads, &known).len() < 2);
        let found = detect_articulations(&views, &page.level(), &heads, &known);
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|a| a.kind == ArticulationKind::Accent && a.above));
    }

    /// Accents with a level lower stroke stand right above the staff, although their stem ends in it.
    #[test]
    fn accents_far_from_a_low_note() {
        use crate::{detect_durations, detect_heads, drawing::Drawing};
        // The place of the head and of the accent, and does its tip touch a tie?
        let read = |step: i32, edge: i32, lift: f32, tie: bool| {
            let mut page = Drawing::staff();
            let x = 600.0;
            page.head(x, step, 1.0);
            page.stem(x, step, 1.0, page.y(step + 5));
            let y = page.y(edge) - lift * SPACING;
            page.line((x - 16.0, y - 14.0), (x + 22.0, y - 2.0), 3.0);
            page.line((x - 16.0, y + 1.0), (x + 22.0, y - 2.0), 3.0);
            if tie {
                page.line((x + 22.0, y - 2.0), (x + 82.0, y - 6.0), 3.0);
                page.line((x + 82.0, y - 6.0), (x + 112.0, y + 2.0), 3.0);
            }
            let (views, mut known) = (page.views(), Known::default());
            let mut heads = detect_heads(&views, &known);
            detect_durations(&views, &mut known, &mut heads);
            let found = detect_articulations(&views, &page.level(), &heads, &known);
            found
                .iter()
                .filter(|a| a.kind == ArticulationKind::Accent && a.above == (edge > 0))
                .count()
        };
        assert_eq!([0.7, 3.0].map(|lift| read(-6, 4, lift, false)), [1, 0]);
        assert_eq!(read(-6, 4, 0.9, true), 1);
        // On the side of the head, it belongs to another voice.
        assert_eq!(read(4, -4, -0.7, false), 0);
    }

    #[test]
    fn accents_on_the_edge_of_the_staff() {
        use crate::{detect_durations, detect_heads, drawing::Drawing};
        // An accent across the highest or lowest line, and one whose upper left end is missing
        let read = |edge: i32, whole: bool| {
            let mut page = Drawing::staff();
            let (x, up) = (600.0, if edge > 0 { 1.0 } else { -1.0 });
            let step = -7 * edge / 4;
            page.head(x, step, 1.0);
            page.stem(x, step, 1.0, page.y(0));
            let y = page.y(edge);
            let tip = (x + 22.0, y + 5.0 * up);
            if whole {
                page.line((x - 18.0, y - 6.0 * up), tip, 2.5);
            }
            page.line((x - 18.0, y + 12.0 * up), tip, 2.5);
            let (views, mut known) = (page.views(), Known::default());
            let mut heads = detect_heads(&views, &known);
            detect_durations(&views, &mut known, &mut heads);
            let found = detect_articulations(&views, &page.level(), &heads, &known);
            found.iter().filter(|a| a.kind == ArticulationKind::Accent).count()
        };
        assert_eq!([read(4, true), read(-4, true)], [1, 1]);
        assert_eq!([read(4, false), read(-4, false)], [0, 0]);
    }

    #[test]
    fn marks_above_the_other_head_of_a_second() {
        // The outer head stands on either side of the stem, `up`: the stem goes up, and the line is below the heads
        let read = |right: bool, up: bool, shift: f32| {
            let mut page = crate::drawing::Drawing::staff();
            let (x, side) = (500.0, if up { -1 } else { 1 });
            let stem = page.stem(x, 4 * side, 1.0, page.y(-4 * side));
            let beyond = 2.0 * stem - x;
            let (outer, inner) = if right == (beyond > x) {
                (beyond, x)
            } else {
                (x, beyond)
            };
            page.head(outer, 5 * side, 1.0);
            page.head(inner, 4 * side, 1.0);
            let (x, y) = (outer + shift, page.y(9 * side));
            page.line((x - 10.0, y), (x + 10.0, y), 3.0);
            let (views, mut known) = (page.views(), Known::default());
            let mut heads = crate::detect_heads(&views, &known);
            crate::detect_durations(&views, &mut known, &mut heads);
            assert_eq!(heads.len(), 2);
            detect_articulations(&views, &page.level(), &heads, &known).len()
        };
        for (right, up) in [(false, false), (false, true), (true, false), (true, true)] {
            let away = if right { 20.0 } else { -20.0 };
            assert_eq!([read(right, up, 0.0), read(right, up, away)], [1, 0], "{right} {up}");
        }
    }

    #[test]
    fn fermatas_belong_to_the_closest_voice() {
        let view = &crate::drawing::Drawing::staff().views()[0];
        let (s, x) = (view.spacing, 500.0);
        let note = |head: usize, step: i32, stem: StemDirection| {
            let y = view.step_y(step);
            let tip = if stem == StemDirection::Up {
                y - 3.5 * s
            } else {
                y + 3.5 * s
            };
            Place {
                head: Some(head),
                rest: None,
                x,
                top: y,
                bottom: y,
                outer: [x; 2],
                stem: Some(stem),
                tip: Some((x, tip)),
                beam: false,
            }
        };
        let mark = |above: bool| {
            let y = view.step_y(if above { 14 } else { -14 });
            Mark {
                kind: ArticulationKind::Fermata,
                edges: [x - 1.2 * s, y - 0.7 * s, x + 1.2 * s, y + 0.7 * s],
                above: Some(above),
                touched: false,
                faint: false,
            }
        };
        let notes_of = |places: &[Place]| {
            let mut found = placed(view, 0, places, &[mark(true), mark(false)]);
            found.sort_by_key(|a| !a.1.above);
            found.iter().filter_map(|a| a.1.head).collect::<Vec<_>>()
        };
        let (up, down) = (StemDirection::Up, StemDirection::Down);
        // The voices in any order, two of them on one head, and only one
        assert_eq!(notes_of(&[note(1, 2, up), note(2, -2, down)]), [1, 2]);
        assert_eq!(notes_of(&[note(2, -2, down), note(1, 2, up)]), [1, 2]);
        assert_eq!(notes_of(&[note(2, 0, down), note(1, 0, up)]), [1, 2]);
        assert_eq!(notes_of(&[note(1, 0, up)]), [1, 1]);
    }

    #[test]
    fn between_a_stem_and_a_head_the_nearer_edge_counts() {
        let view = &crate::drawing::Drawing::staff().views()[0];
        let (s, x) = (view.spacing, 500.0);
        let place = |y: f32, tip: Option<f32>| Place {
            head: Some(0),
            rest: None,
            x,
            top: y,
            bottom: y,
            outer: [x; 2],
            stem: Some(StemDirection::Down),
            tip: tip.map(|t| (x, t)),
            beam: false,
        };
        // The line stands 1 staff spacing below the end of a stem and 0.7 above the edge of the next head.
        let y = view.step_y(0);
        let mark = Mark {
            kind: ArticulationKind::Tenuto,
            edges: [x - 0.6 * s, y - 0.1 * s, x + 0.6 * s, y + 0.1 * s],
            above: None,
            touched: false,
            faint: false,
        };
        let distance = |place: Place, above: bool| stack(&place, &[mark], above, view)[0].1;
        let stem = distance(place(y - 4.0 * s, Some(y - s)), false);
        let head = distance(place(y + 1.2 * s, Some(y + 4.7 * s)), true);
        assert!(head < stem, "{head} {stem}");
    }

    #[test]
    fn dot_of_an_i() {
        let block = |left: usize, top: usize, width: usize, height: usize| {
            component((top..top + height).map(|y| (y, left, left + width)).collect())
        };
        let (dot, staccato) = (block(130, 100, 8, 8), ArticulationKind::Staccato);
        // Below it, there are letters that touch each other, or something farther away.
        assert!(is_text(&dot, &block(100, 113, 80, 20), staccato, &[], 20.0, false));
        assert!(!is_text(&dot, &block(100, 125, 80, 20), staccato, &[], 20.0, false));
    }

    #[test]
    fn dot_of_a_slanted_i() {
        let block = |left: usize, top: usize, width: usize, height: usize| {
            component((top..top + height).map(|y| (y, left, left + width)).collect())
        };
        // An i with its dot at the upper right and other letters beside it
        let read = |dot: usize, others: usize| {
            let mut all = vec![block(100, 113, 8, 22), block(118, 113, 14, 22), block(80, 113, 14, 22)];
            all.push(block(140, 113, 14, 22));
            all.truncate(1 + others);
            is_dot_of_slanted(&block(dot, 98, 7, 7), &all, &[], 20.0)
        };
        assert!(read(108, 3));
        assert!(!read(108, 1) && !read(125, 0));
        // Far from the letters
        assert!(!read(180, 3));
    }

    #[test]
    fn accents_that_touch_a_stem_or_a_tie() {
        use crate::{detect_durations, detect_heads, drawing::Drawing};
        /// `bend`: how far both strokes are bent. Its tip touches the next curve, or the stem its lower stroke.
        fn read(stem: bool, bend: f32) -> usize {
            let mut page = Drawing::staff();
            let (x, step) = (600.0, if stem { 4 } else { 6 });
            page.head(x, step, 1.0);
            let y = if stem { page.y(11) } else { page.y(9) };
            let (left, right) = (x - 14.0, x + 20.0);
            for side in [-1.0, 1.0] {
                let middle = ((left + right) / 2.0, y + side * (5.0 + bend));
                page.line((left + 2.0 + 2.0 * side, y + side * 10.0), middle, 3.0);
                page.line(middle, (right, y), 3.0);
            }
            if stem {
                page.stem(x, step, 1.0, y + 4.0);
            } else {
                page.line((right, y), (right + 60.0, y - 2.0), 3.0);
                page.line((right + 60.0, y - 2.0), (right + 90.0, y + 14.0), 3.0);
                page.stem(x, step, 1.0, page.y(-1));
            }
            let (views, mut known) = (page.views(), Known::default());
            let mut heads = detect_heads(&views, &known);
            detect_durations(&views, &mut known, &mut heads);
            let found = detect_articulations(&views, &page.level(), &heads, &known);
            found.iter().filter(|a| a.kind == ArticulationKind::Accent).count()
        }
        assert_eq!([read(true, 0.0), read(false, 0.0)], [1, 1]);
        // The opening of a curve
        assert_eq!([read(true, 5.0), read(false, 5.0)], [0, 0]);
    }

    /// Number of staccato dots found above notes with a common beam or with stems that point down, each dot with its width
    /// and height in staff spacings
    fn dots_above(beam: bool, dots: &[Option<(f32, f32)>], y: i32) -> usize {
        use crate::{detect_durations, detect_heads, drawing::Drawing};
        let mut page = Drawing::staff();
        let end = page.y(if beam { 5 } else { -9 });
        let place = |k: usize| 500.0 + 60.0 * k as f32;
        let mut stems = Vec::new();
        for k in 0..dots.len() {
            page.head(place(k), -2, 1.0);
            stems.push(page.stem(place(k), -2, 1.0, end));
        }
        if beam {
            page.line((stems[0], end), (stems[dots.len() - 1], end), 9.0);
        }
        for (k, dot) in dots.iter().enumerate() {
            if let Some((w, h)) = dot {
                let (x, y) = (if beam { stems[k] } else { place(k) }, page.y(y));
                let half = (w - h) / 2.0 * SPACING;
                page.line((x - half.max(0.1), y), (x + half.max(0.1), y), h * SPACING);
            }
        }
        let (views, mut known) = (page.views(), Known::default());
        let mut heads = detect_heads(&views, &known);
        detect_durations(&views, &mut known, &mut heads);
        let found = detect_articulations(&views, &page.level(), &heads, &known);
        found.iter().filter(|a| a.kind == ArticulationKind::Staccato).count()
    }

    #[test]
    fn faint_dots_beside_a_clear_one() {
        let (clear, faint) = (Some((0.4, 0.4)), Some((0.42, 0.2)));
        assert_eq!(dots_above(false, &[clear, clear, faint], 1), 3);
        // Dirt
        assert_eq!(dots_above(false, &[None, None, faint], 1), 0);
    }

    #[test]
    fn dots_right_behind_a_beam() {
        let dot = Some((0.4, 0.4));
        assert_eq!(dots_above(true, &[dot, dot, dot], 6), 3);
    }

    #[test]
    fn dot_at_the_end_of_a_line_drawn_with_a_pencil() {
        use crate::{detect_durations, detect_heads, drawing::Drawing};
        let count = |gray: u8, dot: f32| {
            let mut page = Drawing::staff();
            page.head(500.0, 3, 1.0);
            page.stem(500.0, 3, 1.0, page.y(-4));
            let (x, y) = (500.0, page.y(6));
            page.pale(gray, |page| page.line((x - 3.0, y - 4.0), (x - 60.0, y + 50.0), 4.0));
            page.small_blot(x, y, dot);
            let (views, mut known) = (page.views(), Known::default());
            let mut heads = detect_heads(&views, &known);
            detect_durations(&views, &mut known, &mut heads);
            detect_articulations(&views, &page.level(), &heads, &known).len()
        };
        assert_eq!(count(110, 0.42), 1);
        // Only the end of the line
        assert_eq!(count(110, 0.05), 0);
    }

    #[test]
    fn dark_spot_in_a_pale_beam() {
        use crate::{detect_durations, detect_heads, drawing::Drawing};
        let count = |width: f32| {
            let mut page = Drawing::staff();
            page.head(500.0, 3, 1.0);
            page.stem(500.0, 3, 1.0, page.y(-4));
            let (x, y) = (500.0, page.y(6));
            page.pale(110, |page| {
                page.line((x, y), (x - 60.0, y), width);
                page.line((x - 60.0, y), (x - 60.0, y - 60.0), 3.0);
            });
            page.small_blot(x, y, 0.42);
            let (views, mut known) = (page.views(), Known::default());
            let mut heads = detect_heads(&views, &known);
            detect_durations(&views, &mut known, &mut heads);
            detect_articulations(&views, &page.level(), &heads, &known).len()
        };
        assert_eq!([3.0, 9.0].map(count), [1, 0]);
    }

    #[test]
    fn dots_beside_the_lower_end_of_an_f() {
        use crate::{detect_durations, detect_heads, drawing::Drawing};
        let mut page = Drawing::staff();
        page.head(500.0, 3, 1.0);
        page.stem(500.0, 3, 1.0, page.y(-4));
        let (x, y) = (500.0, page.y(6));
        page.line((x, y), (x + 0.1, y), 0.4 * SPACING);
        let (views, mut known) = (page.views(), Known::default());
        let mut heads = detect_heads(&views, &known);
        detect_durations(&views, &mut known, &mut heads);
        let mut count = |mark: &str, (dx, dy): (f32, f32), old: bool| {
            known.old = old;
            known.dynamics = vec![Dynamic {
                mark: mark.into(),
                staff: 0,
                x: x - dx * SPACING,
                y: y - dy * SPACING,
                half_width: 0.9 * SPACING,
                half_height: 1.3 * SPACING,
                score: 1.0,
            }];
            detect_articulations(&views, &page.level(), &heads, &known).len()
        };
        let corner = (0.7, 1.1);
        assert_eq!([count("f", corner, false), count("mf", corner, false)], [1, 1]);
        // Its hook, the end of a "p", and a full stop of an old print
        assert_eq!([count("f", (-0.5, 1.1), false), count("f", (0.7, 0.0), false)], [0, 0]);
        assert_eq!([count("p", corner, false), count("f", corner, true)], [0, 0]);
    }

    #[test]
    fn tip_of_a_slur_behind_a_staff_line_is_no_dot() {
        use crate::drawing::Drawing;
        let mut page = Drawing::staff();
        page.head(400.0, 0, 1.0);
        page.head(480.0, 0, 1.0);
        let views = page.views();
        let staves: Vec<Staff> = views.iter().map(|v| v.staff.clone()).collect();
        // The slur ends right below the lowest line, the dot stands above it.
        let (x, y) = (400.0, page.y(-4));
        let curve = Curve {
            staff: 0,
            kind: crate::CurveKind::Slur,
            above: false,
            from: 0,
            to: 1,
            parts: vec![vec![
                (x, y + 0.2 * SPACING),
                (440.0, y + 0.8 * SPACING),
                (480.0, y + 0.2 * SPACING),
            ]],
            score: 1.0,
            manual: false,
            dashed: false,
        };
        let count = |half: f32, end: f32| {
            let dot = Articulation {
                staff: 0,
                kind: ArticulationKind::Staccato,
                x: if end > 0.0 { 484.0 } else { 396.0 },
                y: y - 0.4 * SPACING,
                half_width: half * SPACING,
                half_height: half * SPACING,
                above: false,
                head: Some(0),
                to: None,
                strokes: 0,
                rest: None,
                score: 1.0,
                manual: false,
            };
            let mut marks = vec![dot];
            without_tips(&mut marks, std::slice::from_ref(&curve), &staves);
            marks.len()
        };
        assert_eq!([count(0.13, -1.0), count(0.13, 1.0)], [0, 0], "both ends");
        assert_eq!([count(0.2, -1.0), count(0.2, 1.0)], [1, 1], "real dots");
    }
}
